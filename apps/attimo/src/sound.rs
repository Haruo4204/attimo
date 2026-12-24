//! Playing short sounds through Windows.

use windows::core::{w, PCWSTR};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

/// A sound playing from memory. Dropping it stops the sound before its memory goes away.
pub struct Playing(#[allow(dead_code)] Vec<u8>);

pub fn play(wav: Vec<u8>) -> Playing {
    // SAFETY: the buffer is a complete WAV file and outlives the sound: `Playing` owns it, a move
    // of the Vec does not move its bytes, and its drop stops the sound first.
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
    Playing(wav)
}

impl Drop for Playing {
    fn drop(&mut self) {
        // SAFETY: a null sound stops the one playing.
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_ASYNC);
        }
    }
}

/// The sound after the shortcut: one soft tap for a kept clip, Windows' own error sound if not.
/// Returns when the tap has ended.
pub fn announce(saved: bool) {
    if saved {
        let tap: Vec<i16> = (0..5_760).map(|i| {
            let t = f64::from(i) / 48_000.0;
            let rise = (t / 0.002).min(1.0);
            (((t * 2.0 * std::f64::consts::PI * 392.0).sin() + 0.3 * (t * 2.0 * std::f64::consts::PI * 1_046.0).sin()) * (-t * 45.0).exp() * rise * 7_000.0) as i16
        }).collect();
        let playing = play(crate::audio::wav(&tap, 1));
        std::thread::sleep(std::time::Duration::from_millis(400));
        drop(playing);
        return;
    }
    // SAFETY: a static string naming a system sound.
    unsafe {
        let _ = PlaySoundW(w!("SystemHand"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
    }
}
