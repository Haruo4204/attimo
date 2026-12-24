//! The microphone and system sound tests on the settings screen.

use crate::check::{decibels, peak};
use anyhow::{Context, Result};
use replayed_capture::{AudioBackend, AudioBuffer};
use replayed_voice::{process, Controls, State, Strength};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A sample of the microphone, before and after noise cancellation, as WAV files.
#[derive(Default)]
pub struct Sample {
    pub original: Vec<u8>,
    pub cleaned: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    pub ok: bool,
    pub message: String,
}

fn verdict(ok: bool, message: impl Into<String>) -> Verdict {
    Verdict { ok, message: message.into() }
}

/// Passes a microphone through and keeps a copy of what it said.
struct Tee {
    inner: Box<dyn AudioBackend>,
    copy: Arc<Mutex<Vec<AudioBuffer>>>,
}

impl AudioBackend for Tee {
    fn start(&mut self) -> Result<()> { self.inner.start() }
    fn stop(&mut self) -> Result<()> { self.inner.stop() }
    fn next_buffer(&mut self, timeout: Duration) -> Result<Option<AudioBuffer>> {
        let buffer = self.inner.next_buffer(timeout)?;
        if let Some(b) = &buffer {
            self.copy.lock().unwrap_or_else(|p| p.into_inner()).push(b.clone());
        }
        Ok(buffer)
    }
}

fn samples(buffers: &[AudioBuffer]) -> Vec<i16> {
    buffers.iter().flat_map(|b| b.data.chunks_exact(2)).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
}

pub fn wav(samples: &[i16], channels: u16) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    out.extend(channels.to_le_bytes());
    out.extend(48_000u32.to_le_bytes());
    out.extend((96_000 * u32::from(channels)).to_le_bytes());
    out.extend((2 * channels).to_le_bytes());
    out.extend(b"\x10\0data");
    out.extend(bytes.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

/// Record the microphone for `seconds` the way a clip would, with noise cancellation on.
pub fn record_mic(device: &str, strength: Strength, volume: f32, seconds: u64, level: &Mutex<f32>, stop: &AtomicBool) -> Result<(Sample, Verdict)> {
    let inner = Box::new(replayed_capture::wasapi_mic::WasapiMicrophone::new(device)?);
    sample(inner, strength, volume, seconds, level, stop)
}

fn sample(inner: Box<dyn AudioBackend>, strength: Strength, volume: f32, seconds: u64, level: &Mutex<f32>, stop: &AtomicBool) -> Result<(Sample, Verdict)> {
    let controls = Arc::new(Controls::default());
    controls.set(true, strength, volume);
    let original = Arc::new(Mutex::new(Vec::new()));
    let mut mic = process(Box::new(Tee { inner, copy: Arc::clone(&original) }), Arc::clone(&controls));
    mic.start()?;
    let mut cleaned: Vec<AudioBuffer> = Vec::new();
    let mut start = Instant::now();
    let mut warm = false;
    while start.elapsed() < Duration::from_secs(seconds) && !stop.load(Relaxed) {
        anyhow::ensure!(!controls.missing(), "The microphone could not be opened. Check that it is plugged in and that Windows allows desktop apps to use it (Settings, Privacy, Microphone).");
        if let Some(b) = mic.next_buffer(Duration::from_millis(50))? {
            cleaned.push(b);
        }
        *level.lock().unwrap_or_else(|p| p.into_inner()) = controls.take_peak();
        // The sample begins once the model is loaded, so all of it is comparable.
        if !warm && (controls.state() != State::Starting || start.elapsed() > Duration::from_secs(3)) {
            warm = true;
            start = Instant::now();
            cleaned.clear();
        }
    }
    let _ = mic.stop();
    let original = std::mem::take(&mut *original.lock().unwrap_or_else(|p| p.into_inner()));
    let from = cleaned.first().map(|b| b.pts).context("The microphone delivered no sound.")?;
    let to = cleaned.last().map_or(from, |b| b.pts);
    let original: Vec<AudioBuffer> = original.into_iter().filter(|b| (from..=to).contains(&b.pts)).collect();
    let (before, after) = (samples(&original), samples(&cleaned));
    let loud = peak(&before);
    let failed = controls.state() == State::Failed;
    let judged = if loud == 0.0 {
        verdict(false, "The microphone is completely silent. It may be muted, or blocked by Windows privacy settings.")
    } else if loud < 0.003 {
        verdict(false, format!("Almost nothing was heard ({}). Speak up, raise its level in Windows, or pick another microphone.", decibels(loud)))
    } else if failed {
        verdict(false, format!("The microphone works ({}), but noise cancellation could not run, so clips would keep the original sound.", decibels(loud)))
    } else if loud > 0.99 {
        verdict(true, "The microphone works but is too loud and distorts. Lower its level in Windows.")
    } else {
        verdict(true, format!("The microphone works ({}).", decibels(loud)))
    };
    Ok((Sample { original: wav(&before, 2), cleaned: wav(&after, 2) }, judged))
}

/// Follow a microphone's level until told to stop.
pub fn monitor_mic(device: &str, volume: f32, level: &Mutex<f32>, stop: &AtomicBool) -> Result<()> {
    let controls = Arc::new(Controls::default());
    controls.set(false, Strength::default(), volume);
    let mut mic = process(Box::new(replayed_capture::wasapi_mic::WasapiMicrophone::new(device)?), Arc::clone(&controls));
    mic.start()?;
    while !stop.load(Relaxed) {
        anyhow::ensure!(!controls.missing(), "The microphone could not be opened.");
        mic.next_buffer(Duration::from_millis(50))?;
        let peak = controls.take_peak();
        let mut level = level.lock().unwrap_or_else(|p| p.into_inner());
        *level = peak.max(*level);
    }
    mic.stop()
}

/// Whether Windows has a device muted or turned right down. An empty id is the default one.
pub fn is_muted(input: bool, id: &str) -> Option<bool> {
    use windows::core::HSTRING;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eCapture, eCommunications, eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
    // SAFETY: COM is entered on this thread, every object is dropped inside the closure, and it is
    // left again only if entering succeeded.
    unsafe {
        let entered = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let ask = || -> windows::core::Result<bool> {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = match (id, input) {
                ("", true) => devices.GetDefaultAudioEndpoint(eCapture, eCommunications)?,
                ("", false) => devices.GetDefaultAudioEndpoint(eRender, eConsole)?,
                (id, _) => devices.GetDevice(&HSTRING::from(id))?,
            };
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            Ok(volume.GetMute()?.as_bool() || volume.GetMasterVolumeLevelScalar()? == 0.0)
        };
        let muted = ask().ok();
        if entered {
            CoUninitialize();
        }
        muted
    }
}

const TONE: f64 = 880.0;

/// Play a short tone and listen for exactly that tone in what the computer plays.
pub fn test_system(level: &Mutex<f32>) -> Result<(Vec<u8>, Verdict)> {
    let mut system = replayed_capture::wasapi::WasapiLoopback::new()?;
    system.start().context("Windows would not let the sound output be recorded")?;
    let tone: Vec<i16> = (0..48_000).map(|i| {
        let fade = (f64::from(i.min(48_000 - i)) / 2_400.0).min(1.0);
        ((f64::from(i) * std::f64::consts::TAU * TONE / 48_000.0).sin() * 3_000.0 * fade) as i16
    }).collect();
    let mut heard = Vec::new();
    let start = Instant::now();
    let mut player = None;
    while start.elapsed() < Duration::from_millis(2_200) {
        if player.is_none() && start.elapsed() > Duration::from_millis(400) {
            player = Some(crate::sound::play(wav(&tone, 1)));
        }
        if let Some(b) = system.next_buffer(Duration::from_millis(50))? {
            let block = samples(std::slice::from_ref(&b));
            *level.lock().unwrap_or_else(|p| p.into_inner()) = peak(&block);
            heard.extend(block);
        }
    }
    let _ = system.stop();
    drop(player);
    let mono: Vec<f64> = heard.chunks_exact(2).map(|c| (f64::from(c[0]) + f64::from(c[1])) / 65_536.0).collect();
    let strongest = mono.chunks_exact(4_800).map(|c| tone_level(c, TONE)).fold(0.0, f64::max);
    let judged = if strongest > 0.002 {
        verdict(true, format!("System sound is recorded: the test tone was found ({}).", decibels(peak(&heard))))
    } else if peak(&heard) > 0.0 {
        verdict(false, "Sound was recorded, but not the test tone. It may have gone to another output device.")
    } else {
        verdict(false, "Nothing was heard from the computer's output. It may be muted, or no speakers or headphones are connected.")
    };
    Ok((wav(&heard, 2), judged))
}

/// The amplitude of one frequency in a block (Goertzel).
fn tone_level(block: &[f64], hz: f64) -> f64 {
    let k = 2.0 * (std::f64::consts::TAU * hz / 48_000.0).cos();
    let (mut a, mut b) = (0.0, 0.0);
    for x in block {
        (a, b) = (x + k * a - b, a);
    }
    2.0 * (a * a + b * b - k * a * b).max(0.0).sqrt() / block.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A microphone that delivers `amplitude` noise in real time.
    struct Fake(f32, u64, Option<Instant>, bool);
    impl AudioBackend for Fake {
        fn start(&mut self) -> Result<()> {
            anyhow::ensure!(!self.3, "gone");
            self.2 = Some(Instant::now());
            Ok(())
        }
        fn stop(&mut self) -> Result<()> { Ok(()) }
        fn next_buffer(&mut self, _: Duration) -> Result<Option<AudioBuffer>> {
            let pts = Duration::from_millis(self.1 * 10);
            if self.2.unwrap().elapsed() < pts {
                std::thread::sleep(Duration::from_millis(2));
                return Ok(None);
            }
            self.1 += 1;
            let mut x = self.1 as u32 * 7919 + 1;
            let data = (0..480).flat_map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let s = (((x >> 16) as f32 / 32768.0 - 1.0) * self.0 * 32767.0) as i16;
                [s.to_le_bytes(), s.to_le_bytes()].concat()
            }).collect();
            Ok(Some(AudioBuffer { data, frames: 480, pts, format: replayed_capture::wasapi_mic::MICROPHONE_FORMAT }))
        }
    }

    fn try_mic(amplitude: f32, gone: bool) -> Result<(Sample, Verdict)> {
        let fake = Box::new(Fake(amplitude, 0, None, gone));
        sample(fake, Strength::High, 1.0, 1, &Mutex::default(), &AtomicBool::new(false))
    }

    #[test]
    fn silent_quiet_missing_and_working_microphones_are_told_apart() {
        assert!(try_mic(0.0, false).unwrap().1.message.contains("completely silent"));
        assert!(!try_mic(0.001, false).unwrap().1.ok);
        assert!(try_mic(0.3, true).is_err());
        let (sample, verdict) = try_mic(0.3, false).unwrap();
        assert!(verdict.ok, "{verdict:?}");
        // The two samples are the same stretch of time, and only one had its noise removed.
        assert_eq!(sample.original.len(), sample.cleaned.len());
        let energy = |w: &[u8]| w[44 + w.len() / 2 / 4 * 4..].chunks_exact(2).map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])).powi(2)).sum::<f64>();
        assert!(energy(&sample.cleaned) < energy(&sample.original) / 20.0);
    }

    #[test]
    fn the_tone_is_told_from_other_sound() {
        let tone = |hz: f64| (0..4800).map(|i| (f64::from(i) * std::f64::consts::TAU * hz / 48_000.0).sin() * 0.1).collect::<Vec<_>>();
        assert!((tone_level(&tone(TONE), TONE) - 0.1).abs() < 0.01);
        assert!(tone_level(&tone(400.0), TONE) < 0.002);
    }
}
