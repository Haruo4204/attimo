//! Checking a saved clip by reading the file back: streams, decoding, lengths, sound, sync.

use anyhow::{ensure, Context, Result};
use replayed_media::{sidecar_command, AudioLayout, FfmpegBinaries, APPLICATION_TITLE, GAME_AUDIO_TITLE, MICROPHONE_TITLE};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub name: &'static str,
    /// `None` when there was nothing to judge.
    pub passed: Option<bool>,
    pub detail: String,
}

fn check(name: &'static str, passed: impl Into<Option<bool>>, detail: impl Into<String>) -> Check {
    Check { name, passed: passed.into(), detail: detail.into() }
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Every check that could be judged passed, and there was at least one.
    pub passed: bool,
    pub checks: Vec<Check>,
    pub path: Option<String>,
}

impl Report {
    pub fn new(checks: Vec<Check>, path: Option<&Path>) -> Self {
        let mut judged = checks.iter().filter_map(|c| c.passed).peekable();
        let passed = judged.peek().is_some() && judged.all(|p| p);
        Self { passed, checks, path: path.map(|p| p.display().to_string()) }
    }

    pub fn failed(name: &'static str, why: impl Into<String>) -> Self {
        Self::new(vec![check(name, false, why)], None)
    }
}

/// What the clip should contain.
#[derive(Debug, Clone, Copy, Default)]
pub struct Expect {
    pub sound: bool,
    pub mic: bool,
    pub discord: bool,
    /// The clip shows the app's own test pattern, whose flashes and beeps coincide.
    pub pattern: bool,
}

impl Expect {
    /// What a clip says it contains, by the names of its tracks.
    pub fn of(layout: AudioLayout) -> Self {
        Self { sound: layout != AudioLayout::Silent, mic: layout.has_mic(), discord: layout.has_application(), pattern: false }
    }

    /// The tracks a saved clip has: every source, after a mix of them when there are several.
    fn layout(self) -> AudioLayout {
        match (self.sound, self.mic, self.discord) {
            (false, ..) => AudioLayout::Silent,
            (true, false, false) => AudioLayout::Game,
            (true, true, false) => AudioLayout::MixedGameMic,
            (true, false, true) => AudioLayout::MixedGameApp,
            (true, true, true) => AudioLayout::MixedGameMicApp,
        }
    }
}

fn run(program: &Path, args: &[&str], file: &Path, tail: &[&str]) -> Result<std::process::Output> {
    sidecar_command(program).args(args).arg(file).args(tail).stdin(std::process::Stdio::null()).output()
        .with_context(|| format!("starting {}", program.display()))
}

struct Stream {
    kind: String,
    codec: String,
    start: f64,
    duration: f64,
}

fn streams(bin: &FfmpegBinaries, file: &Path) -> Result<Vec<Stream>> {
    let out = run(&bin.ffprobe, &["-v", "error", "-show_entries", "stream=codec_type,codec_name,start_time,duration", "-of", "json"], file, &[])?;
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).context("the file could not be read")?;
    let list = json["streams"].as_array().context("the file has no streams")?;
    ensure!(!list.is_empty(), "the file has no streams");
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    Ok(list.iter().map(|s| Stream {
        kind: text(&s["codec_type"]),
        codec: text(&s["codec_name"]),
        start: text(&s["start_time"]).parse().unwrap_or(0.0),
        duration: text(&s["duration"]).parse().unwrap_or(0.0),
    }).collect())
}

/// One audio track as 48 kHz mono, placed on the clip's clock.
fn track(bin: &FfmpegBinaries, file: &Path, index: usize) -> Result<Vec<i16>> {
    let map = format!("0:a:{index}");
    let out = run(&bin.ffmpeg, &["-v", "error", "-nostdin", "-i"], file,
        &["-map", &map, "-af", "aresample=async=1:first_pts=0", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"])?;
    Ok(out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
}

pub fn peak(samples: &[i16]) -> f32 {
    samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0
}

pub fn decibels(level: f32) -> String {
    if level <= 0.0 { "no signal at all".into() } else { format!("{:.0} dB peak", 20.0 * level.log10()) }
}

pub fn clip(bin: &FfmpegBinaries, file: &Path, expect: Expect) -> Report {
    match inspect(bin, file, expect) {
        Ok(checks) => Report::new(checks, Some(file)),
        Err(err) => Report::new(vec![check("File opens", false, format!("{err:#}"))], Some(file)),
    }
}

fn inspect(bin: &FfmpegBinaries, file: &Path, expect: Expect) -> Result<Vec<Check>> {
    let streams = streams(bin, file)?;
    let mut checks = Vec::new();
    let video = streams.iter().find(|s| s.kind == "video");
    checks.push(check("Video track", video.is_some_and(|v| v.duration > 0.0),
        video.map_or("missing".into(), |v| format!("{}, {:.1} s", v.codec, v.duration))));

    let audio: Vec<&Stream> = streams.iter().filter(|s| s.kind == "audio").collect();
    // The names tell the tracks apart: a clip with three may hold a microphone or Discord.
    let wanted = expect.layout();
    let layout = replayed_media::probe::stream_layout(bin, file)?.labelled_audio_layout();
    checks.push(check("Sound tracks", layout == Some(wanted), match layout {
        Some(l) if l == wanted => audio.len().to_string(),
        Some(l) => format!("{:?} instead of {:?}", l.titles(), wanted.titles()),
        None => format!("{} without usable names", audio.len()),
    }));
    let place = |has: bool, name: &str| layout.filter(|_| has).and_then(|l| l.titles().iter().position(|t| *t == name));

    let decode = run(&bin.ffmpeg, &["-v", "error", "-xerror", "-nostdin", "-i"], file, &["-map", "0", "-fps_mode", "passthrough", "-f", "null", "-"])?;
    let errors = String::from_utf8_lossy(&decode.stderr);
    // The null output's own complaint about close timestamps says nothing about the file.
    let errors: Vec<&str> = errors.lines().filter(|l| !l.contains("non monotonically")).collect();
    checks.push(check("Plays to the end without damage", decode.status.success() && errors.is_empty(),
        errors.first().map_or("every frame decoded".into(), |e| e.to_string())));

    if let Some(v) = video {
        if !audio.is_empty() {
            let off = audio.iter().map(|a| (a.start - v.start).abs().max((a.start + a.duration - v.start - v.duration).abs())).fold(0.0, f64::max);
            checks.push(check("Picture and sound start and end together", off < 0.15, format!("within {:.0} ms", off * 1000.0)));
        }
    }

    let mut game_sound = Vec::new();
    if let Some(game) = place(expect.sound, GAME_AUDIO_TITLE) {
        game_sound = track(bin, file, game)?;
        let level = peak(&game_sound);
        // A quiet moment in a game is not a fault; a silent test pattern is.
        let heard = level > 0.001;
        checks.push(check("Game sound", if heard || expect.pattern { Some(heard) } else { None },
            if heard { decibels(level) } else { "silent".into() }));
    }
    if let Some(mic) = place(expect.mic, MICROPHONE_TITLE) {
        let level = peak(&track(bin, file, mic)?);
        let heard = level > 0.0005;
        // Nobody has to speak in a clip; in the test they are asked to.
        checks.push(check("Microphone", if heard || expect.pattern { Some(heard) } else { None },
            if heard { decibels(level) } else { "nothing was heard: speak during the test, and check that it is not muted".into() }));
    }
    if let Some(discord) = place(expect.discord, APPLICATION_TITLE) {
        let level = peak(&track(bin, file, discord)?);
        let heard = level > 0.0005;
        checks.push(check("Discord", heard.then_some(true), if heard { decibels(level) } else { "nothing was heard".into() }));
    }
    if expect.pattern && !game_sound.is_empty() {
        checks.push(sync(&flashes(bin, file)?, &beeps(&game_sound)));
    }
    Ok(checks)
}

const PICTURE_RATE: u32 = 200;

/// When the test pattern's flashes begin, in seconds.
fn flashes(bin: &FfmpegBinaries, file: &Path) -> Result<Vec<f64>> {
    let rate = PICTURE_RATE.to_string();
    let out = run(&bin.ffmpeg, &["-v", "error", "-nostdin", "-i"], file,
        &["-map", "0:v:0", "-vf", "crop=iw/2:ih/4:iw/4:ih/4,scale=1:1:flags=area,format=gray", "-fps_mode", "cfr", "-r", &rate, "-f", "rawvideo", "-"])?;
    Ok(out.stdout.windows(2).enumerate().filter(|(_, w)| w[0] < 128 && w[1] >= 128)
        .map(|(i, _)| (i + 1) as f64 / f64::from(PICTURE_RATE)).collect())
}

/// When the beeps begin, in seconds.
fn beeps(samples: &[i16]) -> Vec<f64> {
    let threshold = (peak(samples) * 32768.0 * 0.4) as u16;
    let (mut found, mut last) = (Vec::new(), None::<usize>);
    for (i, s) in samples.iter().enumerate() {
        if s.unsigned_abs() > threshold.max(100) {
            if last.is_none_or(|l| i - l > 9_600) { found.push(i as f64 / 48_000.0); }
            last = Some(i);
        }
    }
    found
}

fn sync(flashes: &[f64], beeps: &[f64]) -> Check {
    const NAME: &str = "Picture and sound in sync";
    let mut offsets: Vec<f64> = flashes.iter()
        .filter_map(|f| beeps.iter().map(|b| b - f).min_by(|a, b| a.abs().total_cmp(&b.abs())))
        .filter(|o| o.abs() < 0.5).collect();
    if offsets.len() < 3 {
        return check(NAME, false, format!("only {} flashes had a matching beep", offsets.len()));
    }
    offsets.sort_by(f64::total_cmp);
    let ms = offsets[offsets.len() / 2] * 1000.0;
    // What viewers can notice, from ITU-R BT.1359: sound 45 ms early or 125 ms late.
    check(NAME, (-45.0..=125.0).contains(&ms),
        format!("sound {:.0} ms {} the picture, over {} beats", ms.abs(), if ms < 0.0 { "before" } else { "after" }, offsets.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(name: &str, args: &[&str]) -> std::path::PathBuf {
        let file = std::env::temp_dir().join(format!("attimo-{}-{name}.mp4", std::process::id()));
        let bin = FfmpegBinaries::discover(None).unwrap();
        let ok = sidecar_command(&bin.ffmpeg).args(["-v", "error", "-y"]).args(args).arg(&file).status().unwrap();
        assert!(ok.success());
        file
    }

    /// Six seconds of flashes and beeps, the sound `late` seconds behind.
    fn pattern(name: &str, late: f64) -> std::path::PathBuf {
        let sound = format!("aevalsrc='if(lt(mod(t+1-{late},1),0.1),0.1*sin(6283*t),0)':s=48000:d=6");
        make(name, &["-f", "lavfi", "-i", "color=black:s=320x240:r=60:d=6,geq=lum='if(lt(mod(T,1),0.1),255,16)':cb=128:cr=128",
            "-f", "lavfi", "-i", &sound, "-c:v", "h264_mf", "-pix_fmt", "yuv420p", "-c:a", "aac"])
    }

    #[test]
    fn a_good_clip_passes_and_faults_are_caught() {
        let bin = FfmpegBinaries::discover(None).unwrap();
        let expect = Expect { sound: true, pattern: true, ..Default::default() };
        let good = pattern("good", 0.04);
        let report = clip(&bin, &good, expect);
        assert!(report.passed, "{report:#?}");

        let late = pattern("late", 0.3);
        let report = clip(&bin, &late, expect);
        assert!(!report.passed && report.checks.last().unwrap().passed == Some(false), "{report:#?}");

        // A missing microphone, a silent game and a damaged file are all reported.
        assert!(!clip(&bin, &good, Expect { mic: true, ..expect }).passed);
        // The game's track carries the beeps; every other track is silent.
        let named = |name: &str, layout: AudioLayout| {
            let mut args: Vec<String> = ["-i", good.to_str().unwrap(), "-f", "lavfi", "-i", "anullsrc=d=6", "-map", "0:v"].map(String::from).into();
            for title in layout.titles() {
                args.extend(["-map".into(), if *title == GAME_AUDIO_TITLE { "0:a" } else { "1:a" }.into()]);
            }
            for (i, title) in layout.titles().iter().enumerate() {
                for key in ["title", "handler_name"] { args.extend([format!("-metadata:s:a:{i}"), format!("{key}={title}")]); }
            }
            args.extend(["-c:v", "copy", "-shortest"].map(String::from));
            make(name, &args.iter().map(String::as_str).collect::<Vec<_>>())
        };
        for (name, layout, mic, discord) in [("friends", AudioLayout::MixedGameApp, false, true), ("everyone", AudioLayout::MixedGameMicApp, true, true)] {
            let file = named(name, layout);
            let told = Expect::of(replayed_media::probe::stream_layout(&bin, &file).unwrap().audio_layout().unwrap());
            assert_eq!((told.sound, told.mic, told.discord), (true, mic, discord));
            let report = clip(&bin, &file, told);
            assert!(report.passed, "{report:#?}");
            let find = |n| report.checks.iter().find(|c| c.name == n).map(|c| c.passed);
            assert_eq!((find("Game sound"), find("Microphone"), find("Discord")), (Some(Some(true)), mic.then_some(None), Some(None)));
            // The same number of tracks with another source in them is not the same clip.
            assert!(!clip(&bin, &file, Expect { sound: true, mic: true, ..Default::default() }).passed);
            std::fs::remove_file(file).unwrap();
        }
        let unspoken = named("unspoken", AudioLayout::MixedGameMic);
        assert!(!clip(&bin, &unspoken, Expect { mic: true, ..expect }).passed);
        let saved = clip(&bin, &unspoken, Expect { sound: true, mic: true, ..Default::default() });
        assert!(saved.passed && saved.checks.last().unwrap().passed.is_none(), "{saved:#?}");
        let silent = make("silent", &["-f", "lavfi", "-i", "testsrc=d=2", "-f", "lavfi", "-i", "anullsrc=d=2", "-c:v", "h264_mf", "-pix_fmt", "yuv420p", "-shortest"]);
        assert!(!clip(&bin, &silent, expect).passed);
        let mut bytes = std::fs::read(&good).unwrap();
        let middle = bytes.len() / 3;
        bytes[middle..middle + 4000].fill(0x5a);
        std::fs::write(&late, &bytes).unwrap();
        assert!(!clip(&bin, &late, Expect { pattern: false, ..expect }).passed);
        std::fs::write(&late, b"not a video").unwrap();
        assert!(!clip(&bin, &late, expect).passed);
        for f in [good, late, silent, unspoken] { std::fs::remove_file(f).unwrap(); }
    }

    #[test]
    fn nothing_judged_is_not_a_pass() {
        assert!(!Report::new(vec![], None).passed);
        assert!(!Report::new(vec![check("x", None, "")], None).passed);
    }
}
