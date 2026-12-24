//! A stand-in game for end-to-end tests: a window that flashes white and beeps at the same
//! moment, once a second, so a recording's picture and sound can be compared.
#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    use windows::Win32::UI::WindowsAndMessaging::*;
    extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_DESTROY {
            std::process::exit(0)
        }
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    let seconds: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    // 100 ms of quiet 1 kHz at 48 kHz mono.
    let pcm: Vec<u8> = (0..4800).flat_map(|i| ((f64::sin(f64::from(i) * 0.1309) * 2500.0) as i16).to_le_bytes()).collect();
    let mut wav = Vec::from(*b"RIFF");
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(96_000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(pcm);
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("ReplayTestGame"), ..Default::default() };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(WS_EX_NOACTIVATE.0), w!("ReplayTestGame"), w!("Replay test game"), WS_OVERLAPPEDWINDOW, 40, 40, 1296, 759, None, None, None, None).expect("window");
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let (white, dark, bar) = (CreateSolidBrush(COLORREF(0xFFFFFF)), CreateSolidBrush(COLORREF(0x303030)), CreateSolidBrush(COLORREF(0x40C040)));
        let start = Instant::now();
        let mut beat = 0;
        while start.elapsed().as_secs_f64() < seconds {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            let t = start.elapsed().as_secs_f64();
            if t as u32 > beat {
                beat = t as u32;
                let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
            }
            let dc = GetDC(Some(hwnd));
            let flash = beat > 0 && t.fract() < 0.1;
            let x = (t * 400.0) as i32 % 1280;
            FillRect(dc, &RECT { left: 0, top: 0, right: 1280, bottom: 600 }, if flash { white } else { dark });
            FillRect(dc, &RECT { left: 0, top: 600, right: 1280, bottom: 720 }, dark);
            FillRect(dc, &RECT { left: x, top: 600, right: x + 40, bottom: 720 }, bar);
            ReleaseDC(Some(hwnd), dc);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
#[cfg(not(windows))]
fn main() {}
