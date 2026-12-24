//! Microphone processing between capture and the encoder: noise cancellation, volume, level meter.
//!
//! [`process`] wraps any microphone [`AudioBackend`], so there is one capture stream and the same
//! code serves the recording, the settings test and the tests.
//!
//! The model runs on a thread of its own and the caller never waits for it. Each 10 ms hop is kept
//! unprocessed until its cleaned version arrives; if the model is late, fails to load or dies, the
//! unprocessed hop is recorded instead. Hops are matched by number, which also removes the model's
//! 30 ms look-ahead, so the track keeps its original timing whether or not it was cleaned.

use anyhow::Result;
use df::tract::{DfParams, DfTract, RuntimeParams};
use ndarray::Array2;
use replayed_capture::wasapi_mic::MICROPHONE_FORMAT;
use replayed_capture::{AudioBackend, AudioBuffer};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Samples per model step: 10 ms at 48 kHz.
pub const HOP: usize = 480;
/// The model's output for hop `n` is the cleaned hop `n - DELAY_HOPS` (one hop of overlap-add and
/// two of look-ahead).
const DELAY_HOPS: u64 = 3;
/// How far behind the model may fall before the unprocessed audio is used. Covers its load time.
const MAX_PENDING: usize = 60;
/// This many late hops in a row (2 s) and the model is given up for this stream.
const GIVE_UP_AFTER: u32 = 200;

/// How much noise is removed. The limit is the most that is ever taken off, so a lower strength
/// leaves more of the room and touches the voice less.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Strength {
    Low = 0,
    #[default]
    Medium = 1,
    High = 2,
}

impl Strength {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    fn limit_db(self) -> f32 {
        match self {
            Self::Low => 12.0,
            Self::Medium => 24.0,
            Self::High => 100.0,
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Low,
            2 => Self::High,
            _ => Self::Medium,
        }
    }
}

/// What the noise canceller is doing right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// Off: the microphone is recorded as it is.
    Off = 0,
    /// On, and the model is still loading.
    Starting = 1,
    Active = 2,
    /// On, but the model could not run: the microphone is recorded as it is.
    Failed = 3,
}

/// Live settings and readings, shared with the settings screen. Changes apply within one hop.
#[derive(Debug)]
pub struct Controls {
    enabled: AtomicU8,
    strength: AtomicU8,
    gain: AtomicU32,
    state: AtomicU8,
    peak: AtomicU32,
    late: AtomicU64,
    missing: AtomicU8,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            enabled: AtomicU8::new(0),
            strength: AtomicU8::new(Strength::default() as u8),
            gain: AtomicU32::new(1.0f32.to_bits()),
            state: AtomicU8::new(State::Off as u8),
            peak: AtomicU32::new(0),
            late: AtomicU64::new(0),
            missing: AtomicU8::new(0),
        }
    }
}

impl Controls {
    pub fn set(&self, enabled: bool, strength: Strength, gain: f32) {
        self.enabled.store(enabled.into(), Relaxed);
        self.strength.store(strength as u8, Relaxed);
        self.gain.store(gain.clamp(0.0, 4.0).to_bits(), Relaxed);
    }

    pub fn state(&self) -> State {
        match self.state.load(Relaxed) {
            1 => State::Starting,
            2 => State::Active,
            3 => State::Failed,
            _ => State::Off,
        }
    }

    /// The loudest sample since the last call, 0 to 1, before noise cancellation.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Relaxed))
    }

    /// The microphone could not be opened: silence is recorded while it is retried.
    pub fn missing(&self) -> bool {
        self.missing.load(Relaxed) != 0
    }

    /// Hops recorded unprocessed because the model was late.
    pub fn late_hops(&self) -> u64 {
        self.late.load(Relaxed)
    }
}

/// Wrap a microphone. The output has the same format, block size and timing as the input.
pub fn process(inner: Box<dyn AudioBackend>, controls: Arc<Controls>) -> Box<dyn AudioBackend> {
    Box::new(VoiceMicrophone {
        inner,
        controls,
        model: None,
        failed: false,
        pending: VecDeque::new(),
        ready: VecDeque::new(),
        next: 0,
        late_run: 0,
        fade_in: true,
        offline: None,
    })
}

struct Job {
    hop: u64,
    limit_db: f32,
    samples: [f32; HOP],
}

struct Model {
    jobs: SyncSender<Job>,
    done: Receiver<(u64, [f32; HOP])>,
}

impl Model {
    fn spawn() -> Result<Self> {
        let (jobs, inbox) = sync_channel::<Job>(MAX_PENDING * 2);
        let (out, done) = sync_channel(MAX_PENDING * 4);
        std::thread::Builder::new()
            .name("mic-denoise".into())
            .spawn(move || run_model(&inbox, &out))?;
        Ok(Self { jobs, done })
    }
}

/// Ends when either side of the channel goes, whether the stream stopped or the model failed.
fn run_model(inbox: &Receiver<Job>, out: &SyncSender<(u64, [f32; HOP])>) {
    // With the stock thresholds the second (deep filtering) stage is skipped on fairly clean
    // speech, and this model's first stage alone turns the voice down by about 10 dB, so words
    // audibly dip. Run both stages whenever either runs.
    let params = RuntimeParams::default_with_ch(1).with_thresholds(-10.0, 35.0, 35.0);
    let mut model = match DfTract::new(DfParams::default(), &params) {
        Ok(model) if model.hop_size == HOP => model,
        Ok(_) => return tracing::error!("the noise model has an unexpected frame size"),
        Err(err) => return tracing::error!("the noise model did not load: {err:#}"),
    };
    let mut noisy = Array2::<f32>::zeros((1, HOP));
    let mut clean = Array2::<f32>::zeros((1, HOP));
    let mut limit = f32::NAN;
    while let Ok(job) = inbox.recv() {
        if job.limit_db != limit {
            limit = job.limit_db;
            model.set_atten_lim(limit);
        }
        for (slot, sample) in noisy.iter_mut().zip(&job.samples) {
            *slot = *sample;
        }
        if let Err(err) = model.process(noisy.view(), clean.view_mut()) {
            return tracing::error!("the noise model stopped: {err:#}");
        }
        let mut samples = [0.0; HOP];
        for (slot, sample) in samples.iter_mut().zip(&clean) {
            *slot = *sample;
        }
        if job.hop >= DELAY_HOPS && out.send((job.hop - DELAY_HOPS, samples)).is_err() {
            return;
        }
    }
}

struct VoiceMicrophone {
    inner: Box<dyn AudioBackend>,
    controls: Arc<Controls>,
    model: Option<Model>,
    failed: bool,
    /// Unprocessed blocks waiting for their cleaned version, oldest first.
    pending: VecDeque<(u64, AudioBuffer)>,
    ready: VecDeque<AudioBuffer>,
    next: u64,
    late_run: u32,
    /// The next cleaned hop follows an unprocessed one: blend into it instead of clicking.
    fade_in: bool,
    offline: Option<Offline>,
}

/// Stands in for a microphone that would not open, so the rest of the recording goes ahead.
struct Offline {
    began: Instant,
    hops: u64,
    retry: Instant,
}

const RETRY_EVERY: Duration = Duration::from_secs(3);

impl Offline {
    /// The next hop of silence once its time has come.
    fn next(&mut self) -> Option<AudioBuffer> {
        let pts = Duration::from_millis(10 * self.hops);
        (self.began.elapsed() >= pts).then(|| {
            self.hops += 1;
            AudioBuffer { data: vec![0; HOP * 4], frames: HOP, pts, format: MICROPHONE_FORMAT }
        })
    }
}

impl VoiceMicrophone {
    fn accept(&mut self, block: AudioBuffer) {
        self.meter(&block);
        let hop = self.next;
        self.next += 1;
        let wanted = self.controls.enabled.load(Relaxed) != 0;
        // The capture backends deliver exactly one hop per block; anything else passes through.
        let usable = block.format == MICROPHONE_FORMAT && block.data.len() == HOP * 4;
        if !wanted || self.failed || !usable {
            self.flush();
            self.model = if wanted { self.model.take() } else { None };
            let state = match (wanted, self.failed) {
                (true, true) => State::Failed,
                (true, false) => self.controls.state(),
                (false, _) => State::Off,
            };
            self.failed &= wanted;
            self.controls.state.store(state as u8, Relaxed);
            self.ready.push_back(block);
            return;
        }
        if self.model.is_none() {
            self.controls.state.store(State::Starting as u8, Relaxed);
            match Model::spawn() {
                Ok(model) => self.model = Some(model),
                Err(err) => {
                    self.fail(&format!("{err:#}"));
                    self.ready.push_back(block);
                    return;
                }
            }
        }
        let mut samples = [0.0; HOP];
        for (slot, frame) in samples.iter_mut().zip(block.data.as_chunks::<4>().0) {
            let [l0, l1, r0, r1] = *frame;
            let sum = i32::from(i16::from_le_bytes([l0, l1])) + i32::from(i16::from_le_bytes([r0, r1]));
            *slot = sum as f32 / 65_536.0;
        }
        let limit_db = Strength::from_u8(self.controls.strength.load(Relaxed)).limit_db();
        self.pending.push_back((hop, block));
        let sent = self.model.as_ref().map(|m| m.jobs.try_send(Job { hop, limit_db, samples }));
        if let Some(Err(TrySendError::Disconnected(_))) = sent {
            self.fail("the model thread ended");
        }
    }

    fn collect(&mut self) {
        while let Some((hop, samples)) = self.model.as_ref().and_then(|m| m.done.try_recv().ok()) {
            // Anything older than the oldest pending hop was already recorded unprocessed.
            while self.pending.front().is_some_and(|(front, _)| *front < hop) {
                self.release_late();
            }
            if self.pending.front().is_some_and(|(front, _)| *front == hop) {
                if let Some((_, mut block)) = self.pending.pop_front() {
                    replace(&mut block, &samples, std::mem::take(&mut self.fade_in));
                    self.ready.push_back(block);
                    self.late_run = 0;
                    self.controls.state.store(State::Active as u8, Relaxed);
                }
            }
        }
        while self.pending.len() > MAX_PENDING {
            self.release_late();
        }
        if self.late_run > GIVE_UP_AFTER {
            self.fail("the computer cannot keep up with it");
        }
    }

    fn release_late(&mut self) {
        if let Some((_, block)) = self.pending.pop_front() {
            self.ready.push_back(block);
            self.fade_in = true;
            self.late_run += 1;
            self.controls.late.fetch_add(1, Relaxed);
        }
    }

    fn flush(&mut self) {
        self.ready.extend(self.pending.drain(..).map(|(_, block)| block));
        self.fade_in = true;
        self.late_run = 0;
    }

    fn fail(&mut self, why: &str) {
        tracing::warn!("noise cancellation is off for this recording ({why}); the microphone is recorded unprocessed");
        self.failed = true;
        self.model = None;
        self.flush();
        self.controls.state.store(State::Failed as u8, Relaxed);
    }

    fn meter(&self, block: &AudioBuffer) {
        let peak = block.data.as_chunks::<2>().0.iter()
            .map(|s| i16::from_le_bytes(*s).unsigned_abs()).max().unwrap_or(0);
        let peak = f32::from(peak) / 32_768.0;
        if peak > f32::from_bits(self.controls.peak.load(Relaxed)) {
            self.controls.peak.store(peak.to_bits(), Relaxed);
        }
    }
}

/// Write the cleaned mono hop over both channels, blending from the original when `fade_in`.
fn replace(block: &mut AudioBuffer, clean: &[f32; HOP], fade_in: bool) {
    for (i, (frame, clean)) in block.data.as_chunks_mut::<4>().0.iter_mut().zip(clean).enumerate() {
        let [l0, l1, r0, r1] = *frame;
        let wet = if fade_in { i as f32 / HOP as f32 } else { 1.0 };
        let mix = |dry: [u8; 2]| {
            let dry = f32::from(i16::from_le_bytes(dry));
            ((dry + (clean * 32_768.0 - dry) * wet).round() as i16).to_le_bytes()
        };
        let ([a, b], [c, d]) = (mix([l0, l1]), mix([r0, r1]));
        *frame = [a, b, c, d];
    }
}

fn apply_gain(block: &mut AudioBuffer, gain: f32) {
    if gain != 1.0 {
        for sample in block.data.as_chunks_mut::<2>().0 {
            *sample = ((f32::from(i16::from_le_bytes(*sample)) * gain) as i16).to_le_bytes();
        }
    }
}

impl AudioBackend for VoiceMicrophone {
    fn start(&mut self) -> Result<()> {
        let opened = self.inner.start();
        self.controls.missing.store(opened.is_err().into(), Relaxed);
        if let Err(err) = opened {
            tracing::warn!("the microphone did not open; recording silence and retrying: {err:#}");
            let now = Instant::now();
            self.offline = Some(Offline { began: now, hops: 0, retry: now + RETRY_EVERY });
        }
        Ok(())
    }

    fn next_buffer(&mut self, timeout: Duration) -> Result<Option<AudioBuffer>> {
        if let Some(offline) = &mut self.offline {
            if Instant::now() >= offline.retry {
                offline.retry = Instant::now() + RETRY_EVERY;
                if self.inner.start().is_ok() {
                    tracing::info!("the microphone is back");
                    self.controls.missing.store(0, Relaxed);
                    // Silence up to this moment, then the microphone.
                    while let Some(block) = offline.next() {
                        self.ready.push_back(block);
                    }
                    self.offline = None;
                }
            }
        }
        if let Some(offline) = &mut self.offline {
            let block = offline.next();
            if block.is_none() {
                std::thread::sleep(timeout.min(Duration::from_millis(10)));
            }
            return Ok(block);
        }
        let deadline = Instant::now() + timeout;
        loop {
            self.collect();
            if self.ready.is_empty() {
                let wait = deadline.saturating_duration_since(Instant::now());
                // While hops wait for the model, look for its answer again soon.
                let wait = if self.pending.is_empty() { wait } else { wait.min(Duration::from_millis(5)) };
                match self.inner.next_buffer(wait)? {
                    Some(block) => self.accept(block),
                    None if Instant::now() >= deadline => {
                        self.collect();
                        if self.ready.is_empty() {
                            return Ok(None);
                        }
                    }
                    None => {}
                }
            }
            if let Some(mut block) = self.ready.pop_front() {
                apply_gain(&mut block, f32::from_bits(self.controls.gain.load(Relaxed)));
                return Ok(Some(block));
            }
        }
    }

    fn stop(&mut self) -> Result<()> {
        self.model = None;
        self.pending.clear();
        self.controls.state.store(State::Off as u8, Relaxed);
        if self.offline.take().is_some() {
            return Ok(());
        }
        self.inner.stop()
    }
}

#[cfg(test)]
mod tests;
