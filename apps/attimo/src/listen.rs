//! Saying "clip that" keeps a clip. The words are found by `attimo-listen`, a small program in
//! `binaries/listen` that runs on this computer while a game is held. No sound is stored and none
//! leaves the computer.

use anyhow::{Context, Result};
use replayed_capture::AudioBackend;
use replayed_media::sidecar_command;
use replayed_voice::{process, Controls};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One spoken phrase keeps one clip.
const REST: Duration = Duration::from_secs(3);

fn helper() -> Result<PathBuf> {
    let name = "binaries/listen/attimo-listen.exe";
    let beside = std::env::current_exe()?.with_file_name(name);
    let found = [beside, #[cfg(test)] PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join(name)].into_iter().find(|p| p.is_file());
    found.context("The part of Attimo that hears \"clip that\" is missing. Reinstall Attimo.")
}

#[derive(Debug, PartialEq)]
enum Word { Ready, Clip }

/// The running helper: sound goes in, words come out. It ends with this value.
struct Ear {
    child: Child,
    sound: Option<ChildStdin>,
    words: Receiver<Word>,
}

impl Ear {
    fn new() -> Result<Self> {
        let mut child = sidecar_command(helper()?).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().context("starting the listener for \"clip that\"")?;
        let sound = child.stdin.take().context("no way to send sound")?;
        let lines = BufReader::new(child.stdout.take().context("no way to read words")?).lines();
        let (say, words) = channel();
        std::thread::Builder::new().name("words".into()).spawn(move || {
            for line in lines.map_while(std::result::Result::ok) {
                let word = match line.as_str() { "ready" => Word::Ready, "clip" => Word::Clip, _ => continue };
                if say.send(word).is_err() { return; }
            }
        })?;
        Ok(Self { child, sound: Some(sound), words })
    }

    fn hear(&mut self, sound: &[u8]) -> std::io::Result<()> {
        self.sound.as_mut().map_or(Ok(()), |pipe| pipe.write_all(sound))
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 48 kHz stereo to 16 kHz mono: a third of the samples, with what they cannot carry filtered out.
struct Thin {
    taps: Vec<f32>,
    past: VecDeque<f32>,
    skip: u8,
}

impl Thin {
    fn new() -> Self {
        const N: usize = 47;
        let taps: Vec<f32> = (0..N).map(|i| {
            let x = (i as f32 - (N / 2) as f32) * std::f32::consts::PI;
            let sinc = if x == 0.0 { 0.3 } else { (x * 0.3).sin() / x };
            sinc * (0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / (N - 1) as f32).cos())
        }).collect();
        Self { taps, past: VecDeque::from(vec![0.0; N]), skip: 0 }
    }

    fn run(&mut self, stereo: &[u8]) -> Vec<i16> {
        let mut out = Vec::with_capacity(stereo.len() / 12 + 1);
        for f in stereo.chunks_exact(4) {
            self.past.pop_front();
            self.past.push_back((f32::from(i16::from_le_bytes([f[0], f[1]])) + f32::from(i16::from_le_bytes([f[2], f[3]]))) / 2.0);
            self.skip = (self.skip + 1) % 3;
            if self.skip == 0 { out.push(self.past.iter().zip(&self.taps).map(|(a, b)| a * b).sum::<f32>() as i16); }
        }
        out
    }
}

/// Listen to a microphone and call `keep` each time the phrase is said, until `wanted` says no.
/// `ready` is called once the helper listens. A microphone that is missing is waited for.
pub fn listen(device: &str, wanted: impl Fn() -> bool, ready: impl FnMut(), keep: impl FnMut()) -> Result<()> {
    let mic = replayed_capture::wasapi_mic::WasapiMicrophone::new(device)?;
    follow(process(Box::new(mic), Arc::new(Controls::default())), wanted, ready, keep)
}

fn follow(mut mic: Box<dyn AudioBackend>, wanted: impl Fn() -> bool, mut ready: impl FnMut(), mut keep: impl FnMut()) -> Result<()> {
    let mut ear = Ear::new()?;
    let mut thin = Thin::new();
    mic.start()?;
    let (mut asked, mut kept) = (Instant::now(), None::<Instant>);
    while asked.elapsed() < Duration::from_millis(500) || { asked = Instant::now(); wanted() } {
        if let Some(b) = mic.next_buffer(Duration::from_millis(100))? {
            let sound: Vec<u8> = thin.run(&b.data).into_iter().flat_map(i16::to_le_bytes).collect();
            ear.hear(&sound).context("the listener for \"clip that\" stopped")?;
        }
        match ear.words.try_recv() {
            Ok(Word::Ready) => ready(),
            Ok(Word::Clip) if kept.is_none_or(|k| k.elapsed() > REST) => {
                tracing::info!("heard \"clip that\"");
                kept = Some(Instant::now());
                keep();
            }
            Ok(Word::Clip) | Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => anyhow::bail!("the listener for \"clip that\" stopped"),
        }
    }
    mic.stop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    use windows::Win32::Media::Speech::*;
    use windows::Win32::System::Com::*;

    const RATE: u32 = 16_000;

    /// COM on this thread, left again when dropped.
    struct Com;

    impl Com {
        fn enter() -> Result<Self> {
            // SAFETY: paired with the drop below, on the same thread, after every object is gone.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().context("starting COM")?;
            Ok(Self)
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: `enter` succeeded on this thread.
            unsafe { CoUninitialize() }
        }
    }

    /// Speech from Windows' own voices, 16 kHz mono, with a second of quiet after it.
    fn speak(voice: usize, rate: i32, text: &str) -> Vec<i16> {
        let file = std::env::temp_dir().join(format!("attimo-say-{}-{:?}.wav", std::process::id(), std::thread::current().id()));
        const WAVE: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);
        let form = WAVEFORMATEX { wFormatTag: 1, nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: COM is entered on this thread by the caller; every pointer is to a live local and
        // every string ends in a zero.
        unsafe {
            let speaker: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).unwrap();
            let kinds: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL).unwrap();
            kinds.SetId(SPCAT_VOICES, false).unwrap();
            let voices = kinds.EnumTokens(PCWSTR::null(), PCWSTR::null()).unwrap();
            let mut token = None;
            for _ in 0..=voice { voices.Next(1, &mut token, None).unwrap(); }
            speaker.SetVoice(token.as_ref().unwrap()).unwrap();
            speaker.SetRate(rate).unwrap();
            let out: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL).unwrap();
            let name = wide(file.to_str().unwrap());
            out.BindToFile(PCWSTR(name.as_ptr()), SPFM_CREATE_ALWAYS, Some(&WAVE), Some(&form), 0).unwrap();
            speaker.SetOutput(&out, true).unwrap();
            let words = wide(text);
            speaker.Speak(PCWSTR(words.as_ptr()), 0, None).unwrap();
            out.Close().unwrap();
        }
        let bytes = std::fs::read(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        bytes[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).chain(std::iter::repeat_n(0, RATE as usize)).collect()
    }

    /// Plays sound as a microphone would: 10 ms at a time, 48 kHz stereo, in real time.
    struct Spoken(Vec<i16>, usize, Instant);

    impl AudioBackend for Spoken {
        fn start(&mut self) -> Result<()> { self.2 = Instant::now(); Ok(()) }
        fn stop(&mut self) -> Result<()> { Ok(()) }
        fn next_buffer(&mut self, _: Duration) -> Result<Option<replayed_capture::AudioBuffer>> {
            let pts = Duration::from_millis(10) * self.1 as u32;
            std::thread::sleep(pts.saturating_sub(self.2.elapsed()));
            let at = self.1 * 160;
            self.1 += 1;
            let data = (at..at + 160).map(|i| self.0.get(i).copied().unwrap_or(0)).flat_map(|s| [s.to_le_bytes(); 6].concat()).collect();
            Ok(Some(replayed_capture::AudioBuffer { data, frames: 480, format: Default::default(), pts }))
        }
    }

    /// How often the helper hears the phrase in some sound, sent as fast as it can take it.
    fn count(parts: &[Vec<i16>]) -> usize {
        let mut ear = Ear::new().unwrap();
        for part in parts {
            let bytes: Vec<u8> = part.iter().flat_map(|s| s.to_le_bytes()).collect();
            ear.hear(&bytes).unwrap();
        }
        // The helper ends, and with it the list of words, once its input does.
        ear.sound = None;
        ear.words.iter().filter(|w| *w == Word::Clip).count()
    }

    #[test]
    fn the_phrase_is_heard_and_lookalikes_are_not() {
        let _com = Com::enter().unwrap();
        for voice in [0, 1] {
            let say = |all: &[&str]| all.iter().map(|t| speak(voice, 0, t)).collect::<Vec<_>>();
            let yes = say(&["oh my god clip that", "yo, clip that", "that was insane, clip that now", "bro clip that please"]);
            assert!(count(&yes) >= 3, "voice {voice}: {} of 4", count(&yes));
            let no = say(&["did you see that", "look at that guy", "skip that one", "I need to drop my clip", "what is that", "give me that",
                "behind you behind you, nice shot man", "stop that, come back here", "reload, my clip is empty", "flip that switch", "nice clip man",
                "equip that helmet", "I will go to the shop and buy that", "let us rob the bank and get out quickly"]);
            assert_eq!(count(&no), 0, "voice {voice}");
        }
    }

    #[test]
    fn a_live_microphone_keeps_once_per_phrase_and_stops_when_told() {
        let _com = Com::enter().unwrap();
        let once = speak(0, 0, "nice one, clip that");
        let gap = vec![0; RATE as usize * 3];
        // The listener takes up to a few seconds to load on a busy computer.
        let lead = vec![0; RATE as usize * 5];
        // `speak` adds a second of quiet, so the phrase itself ends that much earlier.
        let said = |n: usize| Duration::from_secs_f64((lead.len() + (once.len() + gap.len()) * n + once.len()) as f64 / f64::from(RATE) - 1.0);
        let end = said(1) + Duration::from_secs(3);
        let sound = [lead.clone(), once.clone(), gap.clone(), once.clone()].concat();
        let (kept, began, started) = (RefCell::new(Vec::new()), Instant::now(), Cell::new(false));
        follow(Box::new(Spoken(sound, 0, began)), || began.elapsed() < end, || started.set(true), || kept.borrow_mut().push(began.elapsed())).unwrap();
        let kept = kept.into_inner();
        println!("said at {:?} and {:?}, kept at {kept:?}", said(0), said(1));
        assert!(started.get());
        assert_eq!(kept.len(), 2);
        for (n, at) in kept.iter().enumerate() { assert!(*at < said(n) + Duration::from_millis(1_800), "said at {:?}, kept at {at:?}", said(n)); }
        assert!(began.elapsed() < end + Duration::from_secs(2), "stopping took too long");
    }
}
