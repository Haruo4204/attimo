//! `quality <dir>`: runs `<noise>_in.wav` files (48 kHz mono) through the shipping pipeline in
//! real time at every strength, and compares them with the clean speech in `clean_raw.wav`
//! (`clean-q_raw.wav` for the quiet ones, whose names end in `-q`).
use replayed_capture::{wasapi_mic::MICROPHONE_FORMAT, AudioBackend, AudioBuffer};
use replayed_voice::{process, Controls, Strength, HOP};
use std::{path::Path, sync::Arc, time::{Duration, Instant}};

struct File(Vec<i16>, usize, Instant);
impl AudioBackend for File {
    fn start(&mut self) -> anyhow::Result<()> { self.2 = Instant::now(); Ok(()) }
    fn stop(&mut self) -> anyhow::Result<()> { Ok(()) }
    fn next_buffer(&mut self, timeout: Duration) -> anyhow::Result<Option<AudioBuffer>> {
        let pts = Duration::from_millis(10 * self.1 as u64);
        let wait = pts.saturating_sub(self.2.elapsed());
        std::thread::sleep(wait.min(timeout));
        if wait > timeout { return Ok(None); }
        let hop: Vec<i16> = (0..HOP).map(|i| self.0.get(self.1 * HOP + i).copied().unwrap_or(0)).collect();
        self.1 += 1;
        Ok(Some(AudioBuffer { data: hop.iter().flat_map(|s| [s.to_le_bytes(), s.to_le_bytes()].concat()).collect(), frames: HOP, pts, format: MICROPHONE_FORMAT }))
    }
}

fn read(path: &Path) -> Vec<i16> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let at = bytes.windows(4).position(|w| w == b"data").expect("a WAV file") + 8;
    bytes[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
}

fn power(x: &[i16]) -> f64 { x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / x.len().max(1) as f64 }
fn db(x: f64) -> f64 { 10.0 * (x + 1e-9).log10() }

/// Distortion of `y` against the clean speech, in dB (higher is closer).
fn si_sdr(clean: &[i16], y: &[i16]) -> f64 {
    let dot: f64 = clean.iter().zip(y).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum::<f64>() / clean.len() as f64;
    let a = dot / power(clean);
    let error = clean.iter().zip(y).map(|(x, y)| (f64::from(*y) - a * f64::from(*x)).powi(2)).sum::<f64>() / clean.len() as f64;
    db(a * a * power(clean)) - db(error)
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    println!("{:<9}{:<8}{:>8}{:>8}{:>10}{:>9}{:>9}{:>7}{:>6}", "noise", "setting", "SDR in", "SDR out", "pause dB", "voice dB", "worst 5%", "lag", "late");
    let jobs: Vec<_> = ["clean", "clean-q", "hiss", "fan", "fan-q", "keys", "babble", "ref"].iter()
        .flat_map(|n| [None, Some(Strength::Low), Some(Strength::Medium), Some(Strength::High)].map(|s| (*n, s)))
        .map(|(name, strength)| {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let clean = read(&dir.join(if name.ends_with("-q") { "clean-q_raw.wav" } else { "clean_raw.wav" }));
                let mut input = read(&dir.join(format!("{name}_in.wav")));
                let n = input.len().min(clean.len()).min(48_000 * 40);
                input.truncate(n);
                let controls = Arc::new(Controls::default());
                controls.set(strength.is_some(), strength.unwrap_or_default(), 1.0);
                let mut mic = process(Box::new(File(input.clone(), 0, Instant::now())), Arc::clone(&controls));
                mic.start().unwrap();
                let mut out: Vec<i16> = Vec::new();
                while out.len() < n {
                    if let Some(b) = mic.next_buffer(Duration::from_millis(50)).unwrap() {
                        assert_eq!(b.pts, Duration::from_millis((out.len() / HOP * 10) as u64), "no block is lost or moved");
                        out.extend(b.data.chunks_exact(4).map(|f| i16::from_le_bytes([f[0], f[1]])));
                    }
                }
                let (from, to) = (48_000, n - 9_600);
                let (c, i, o) = (&clean[from..to], &input[from..to], &out[from..to]);
                // The shift, in samples, at which the output matches the clean speech best.
                let lag = (-480i64..=480).step_by(4).max_by_key(|d| (0..200_000.min(c.len() - 960)).step_by(3)
                    .map(|k| i64::from(c[k + 480]) * i64::from(o[(k as i64 + 480 + d) as usize])).sum::<i64>()).unwrap();
                let loudest = c.chunks(960).map(power).fold(0.0, f64::max);
                let (mut before, mut after, mut kept) = (0.0, 0.0, Vec::new());
                for ((c, i), o) in c.chunks_exact(960).zip(i.chunks_exact(960)).zip(o.chunks_exact(960)) {
                    if power(c) < loudest / 1e4 { before += power(i); after += power(o); }
                    if power(c) > loudest / 100.0 { kept.push(db(power(o)) - db(power(c))); }
                }
                kept.sort_by(f64::total_cmp);
                format!("{:<9}{:<8}{:>8.1}{:>8.1}{:>10.1}{:>9.1}{:>9.1}{:>7}{:>6}", name,
                    strength.map_or("off".into(), |s| format!("{s:?}")), si_sdr(c, i), si_sdr(c, o), db(after) - db(before),
                    kept[kept.len() / 2], kept[kept.len() / 20], lag, controls.late_hops())
            })
        }).collect();
    for job in jobs { println!("{}", job.join().expect("a run")); }
}
