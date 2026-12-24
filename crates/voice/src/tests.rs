use super::*;
use replayed_capture::AudioFormat;

/// A microphone that plays `samples` (mono) as fast as it is read, or paced in real time.
struct Source { samples: Vec<f32>, at: usize, paced: Option<std::time::Instant> }

impl AudioBackend for Source {
    fn start(&mut self) -> Result<()> { Ok(()) }
    fn next_buffer(&mut self, timeout: Duration) -> Result<Option<AudioBuffer>> {
        let hop = self.at / HOP;
        if let Some(start) = self.paced {
            let due = start + Duration::from_millis(10 * hop as u64);
            let now = std::time::Instant::now();
            if due > now + timeout { std::thread::sleep(timeout); return Ok(None); }
            std::thread::sleep(due.saturating_duration_since(now));
        }
        let Some(chunk) = self.samples.get(self.at..self.at + HOP) else { std::thread::sleep(timeout); return Ok(None) };
        self.at += HOP;
        let data = chunk.iter().flat_map(|s| { let [a, b] = ((s * 32_768.0) as i16).to_le_bytes(); [a, b, a, b] }).collect();
        Ok(Some(AudioBuffer { data, frames: HOP, pts: Duration::from_millis(10 * hop as u64), format: MICROPHONE_FORMAT }))
    }
    fn stop(&mut self) -> Result<()> { Ok(()) }
}

fn run(samples: &[f32], controls: &Arc<Controls>) -> Vec<AudioBuffer> {
    // Three hops of tail so the last real hop comes out of the look-ahead.
    let mut samples = samples.to_vec();
    samples.resize(samples.len().next_multiple_of(HOP) + 3 * HOP, 0.0);
    let hops = samples.len() / HOP - 3;
    let paced = Some(std::time::Instant::now());
    let mut mic = process(Box::new(Source { samples, at: 0, paced }), Arc::clone(controls));
    mic.start().unwrap();
    let mut out = Vec::new();
    let mut idle = 0;
    while out.len() < hops && idle < 40 {
        match mic.next_buffer(Duration::from_millis(50)).unwrap() { Some(b) => { out.push(b); idle = 0 } None => idle += 1 }
    }
    out
}

fn mono(blocks: &[AudioBuffer]) -> Vec<f32> {
    blocks.iter().flat_map(|b| b.data.as_chunks::<4>().0.iter().map(|f| f32::from(i16::from_le_bytes([f[0], f[1]])) / 32_768.0)).collect()
}

fn noise(n: usize, level: f32) -> Vec<f32> {
    let mut s = 7u32;
    (0..n).map(|_| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; (s as f32 / u32::MAX as f32 * 2.0 - 1.0) * level }).collect()
}

fn db(x: &[f32]) -> f32 { 10.0 * (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32 + 1e-12).log10() }

fn on(strength: Strength) -> Arc<Controls> { let c = Arc::new(Controls::default()); c.set(true, strength, 1.0); c }

#[test]
fn off_is_bit_exact() {
    let input = noise(HOP * 50, 0.2);
    let out = mono(&run(&input, &Arc::new(Controls::default())));
    assert!(input.iter().zip(&out).all(|(a, b)| ((a * 32_768.0) as i16) == (b * 32_768.0) as i16));
}

#[test]
fn steady_noise_is_removed_more_at_each_strength_and_no_time_is_added_or_lost() {
    let input = noise(HOP * 300, 0.05);
    let levels: Vec<f32> = [Strength::Low, Strength::Medium, Strength::High].iter().map(|s| {
        let controls = on(*s);
        let out = run(&input, &controls);
        assert_eq!(out.len(), 300);
        assert!(out.iter().enumerate().all(|(i, b)| b.pts == Duration::from_millis(10 * i as u64) && b.frames == HOP));
        assert_eq!((controls.state(), controls.late_hops()), (State::Active, 0));
        db(&input[HOP * 150..]) - db(&mono(&out)[HOP * 150..HOP * 299])
    }).collect();
    assert!((10.0..14.0).contains(&levels[0]) && levels[1] > levels[0] + 6.0 && levels[2] > levels[1] + 3.0, "{levels:?}");
}

#[test]
fn volume_scales_and_saturates_and_the_meter_reads_the_input() {
    let controls = Arc::new(Controls::default());
    controls.set(false, Strength::Low, 2.0);
    let out = mono(&run(&[vec![0.25; HOP], vec![0.9; HOP]].concat(), &controls));
    assert!((out[10] - 0.5).abs() < 0.001 && out[HOP + 10] > 0.99);
    assert!((controls.take_peak() - 0.9).abs() < 0.001);
}

#[test]
fn a_dead_model_falls_back_to_the_original_audio_without_losing_a_hop() {
    let controls = on(Strength::High);
    let input = noise(HOP * 20, 0.2);
    let (jobs, _) = sync_channel(1);
    let (_, done) = sync_channel(1);
    let mut mic = VoiceMicrophone { inner: Box::new(Source { samples: input.clone(), at: 0, paced: None }), controls: Arc::clone(&controls), model: Some(Model { jobs, done }), failed: false, pending: VecDeque::new(), ready: VecDeque::new(), next: 0, late_run: 0, fade_in: true, offline: None };
    let out: Vec<_> = (0..20).map(|_| mic.next_buffer(Duration::from_millis(5)).unwrap().unwrap()).collect();
    assert_eq!(controls.state(), State::Failed);
    assert!(input.iter().zip(mono(&out)).all(|(a, b)| (a - b).abs() < 0.0001));
}

#[test]
fn a_stuck_model_never_blocks_and_every_hop_is_still_delivered_in_order() {
    let controls = on(Strength::High);
    let (jobs, _keep) = sync_channel(1000);
    let (_keep2, done) = sync_channel(1);
    let mut mic = VoiceMicrophone { inner: Box::new(Source { samples: noise(HOP * 400, 0.2), at: 0, paced: None }), controls: Arc::clone(&controls), model: Some(Model { jobs, done }), failed: false, pending: VecDeque::new(), ready: VecDeque::new(), next: 0, late_run: 0, fade_in: true, offline: None };
    for i in 0..400u64 { assert_eq!(mic.next_buffer(Duration::from_millis(20)).unwrap().unwrap().pts, Duration::from_millis(10 * i)); }
    assert_eq!(controls.state(), State::Failed);
}

#[test]
fn the_format_is_the_recorders() { assert_eq!(MICROPHONE_FORMAT, AudioFormat::default()); }

#[test]
fn a_missing_microphone_records_timed_silence_and_comes_back() {
    struct Late(u32, Source);
    impl AudioBackend for Late {
        fn start(&mut self) -> Result<()> { self.0 += 1; anyhow::ensure!(self.0 > 1, "unplugged"); Ok(()) }
        fn next_buffer(&mut self, t: Duration) -> Result<Option<AudioBuffer>> { self.1.next_buffer(t) }
        fn stop(&mut self) -> Result<()> { Ok(()) }
    }
    let controls = Arc::new(Controls::default());
    let source = Source { samples: vec![0.5; HOP * 1000], at: 0, paced: None };
    let mut mic = process(Box::new(Late(0, source)), Arc::clone(&controls));
    mic.start().unwrap();
    assert!(controls.missing());
    let (began, mut silent) = (Instant::now(), 0);
    loop {
        if let Some(b) = mic.next_buffer(Duration::ZERO).unwrap() {
            if b.data.iter().any(|x| *x != 0) { break }
            silent += 1;
        }
    }
    assert!(!controls.missing());
    assert!((began.elapsed().as_millis() as i64 - silent * 10).abs() < 40, "{silent} hops in {:?}", began.elapsed());
}
