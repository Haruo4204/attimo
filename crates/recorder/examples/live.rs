//! End-to-end check on real hardware: detect a game, record it, save a clip, notice it closing.
//!
//! `live <out dir> <game exe> [vendor=auto] [mic=0|1|nc] [seconds=10] [pre=8] [output=1280x720]`
use replayed_recorder::games::{CustomGame, GameDetector, GameRules};
use replayed_recorder::{config::*, ClipReason, ClipWindow, Recorder, RecorderConfig, RecorderOptions, Sources};
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(std::env::var("RUST_LOG").unwrap_or("warn".into())).init();
    let args: Vec<String> = std::env::args().collect();
    let opt = |key: &str, default: &str| args.iter().find_map(|a| a.strip_prefix(&format!("{key}="))).unwrap_or(default).to_string();
    let number = |key: &str, default: &str| opt(key, default).parse::<u64>().expect("a number");
    let (out, exe) = (std::path::PathBuf::from(&args[1]), args[2].clone());
    let rules = GameRules { custom: vec![CustomGame { name: opt("name", "Test: Game"), path: exe }], disabled: vec![] };
    let detector = GameDetector::new(rules.clone());
    let controls = std::sync::Arc::new(replayed_voice::Controls::default());
    let mic = opt("mic", "0");
    controls.set(mic == "nc", replayed_voice::Strength::Medium, 1.0);
    let pre = number("pre", "8");
    let cfg = RecorderConfig {
        bin: replayed_media::FfmpegBinaries::discover(None)?,
        app_data_dir: out.join("data"),
        buffer: BufferSection { pre_seconds: pre, post_seconds: 1, segment_time: 1, scratch_dir: String::new(), ram_cap_bytes: 1 << 29, max_pre_seconds: 0, max_post_seconds: 0 },
        encode: EncodeSection { codec: "h264".into(), zero_copy: None, adapt_fps: number("adapt", "1") == 1, rate_control: "cbr".into(), preset: String::new(), vendor: opt("vendor", "auto"), fps: number("fps", "60") as u32, bitrate_kbps: number("kbps", "12000") as u32, output_size: opt("output", "") },
        storage: StorageSection { clips_dir: out.join("attimo").display().to_string(), max_total_bytes: 1 << 34, max_age_days: 9, sessions: Default::default() },
        capture: CaptureSection::default(),
        audio_bitrate_kbps: None,
        audio_enabled: Some(true),
        sources: Sources::Platform,
        dev_software_encoder: false,
    };
    let opts = RecorderOptions {
        detector: Some(detector.clone()),
        mic: MicSection { enabled: mic != "0", ..Default::default() },
        mic_controls: Some(controls.clone()),
        ..Default::default()
    };
    let recorder = Recorder::start_with_options(cfg, opts)?;
    println!("armed; recording={}", recorder.status().running);
    let began = Instant::now();
    while !recorder.status().running {
        if let Some(e) = recorder.status().error { println!("error: {e}"); }
        if began.elapsed() > Duration::from_secs(20) { println!("no game after 20 s; detected={:?}", detector.detected()); return Ok(()) }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("recording {:?} after {:?}", recorder.status().game, began.elapsed());
    std::thread::sleep(Duration::from_secs(number("seconds", "10")));
    let window = ClipWindow::new(pre, 1);
    for n in 0..number("clips", "1") {
        let t = Instant::now();
        match recorder.clip_now_in(ClipReason::Manual, window) {
            Ok(c) => println!("clip {n}: {} ({} ms, {} bytes) in {:?}", c.metadata.path.display(), c.metadata.duration_ms, c.metadata.size_bytes, t.elapsed()),
            Err(e) => println!("clip {n} failed: {e:#}"),
        }
    }
    let s = recorder.status();
    println!("encoder={:?} fps={:.1}/{} dropped={} skipped={} dropped_audio={}/{} span={}ms buffer={}B running={} mic={:?} late={}", s.encoder, s.fps, s.effective_fps, s.dropped, s.skipped, s.dropped_audio, s.dropped_mic_audio, s.span_ms, s.bytes, s.running, controls.state(), controls.late_hops());
    if opt("disable", "0") == "1" {
        let mut off = rules; off.disabled = vec![off.custom[0].name.clone()];
        detector.set_rules(off);
    }
    let t = Instant::now();
    while recorder.status().running && t.elapsed() < Duration::from_secs(40) { std::thread::sleep(Duration::from_millis(100)); }
    println!("stopped={} after {:?}; detected={:?} error={:?}", !recorder.status().running, t.elapsed(), detector.detected(), recorder.status().error);
    recorder.stop()
}
