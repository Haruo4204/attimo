//! The recording test's stand-in for a game: a window that flashes white and beeps at the same
//! moment once a second. Runs as a separate process (`attimo --test-pattern <seconds>`).

use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, FillRect, GetDC, ReleaseDC};
use windows::Win32::UI::WindowsAndMessaging::*;

extern "system" fn window(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_DESTROY {
        std::process::exit(0);
    }
    // SAFETY: the arguments are the ones Windows passed in.
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

pub fn run(seconds: f64) {
    let beep: Vec<i16> = (0..4_800).map(|i| ((f64::from(i) * 0.1309).sin() * 2_500.0) as i16).collect();
    let beep = crate::audio::wav(&beep, 1);
    let mut playing = None;
    // SAFETY: a plain window made, drawn and pumped on this one thread.
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(window), lpszClassName: w!("AttimoTestPattern"), ..Default::default() };
        RegisterClassW(&class);
        let Ok(hwnd) = CreateWindowExW(WS_EX_NOACTIVATE, w!("AttimoTestPattern"), w!("attimo recording test"),
            WS_OVERLAPPEDWINDOW, 40, 40, 976, 579, None, None, None, None) else { return };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let white = CreateSolidBrush(COLORREF(0x00FF_FFFF));
        let dark = CreateSolidBrush(COLORREF(0x0030_3030));
        let green = CreateSolidBrush(COLORREF(0x0040_C040));
        let start = Instant::now();
        let mut beat = 0;
        while start.elapsed().as_secs_f64() < seconds {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            let t = start.elapsed().as_secs_f64();
            if t as u32 > beat {
                beat = t as u32;
                drop(playing.take());
                playing = Some(crate::sound::play(beep.clone()));
            }
            let (mut client, x) = (RECT::default(), (t * 400.0) as i32 % 960);
            let _ = GetClientRect(hwnd, &mut client);
            let bar = client.bottom - 80;
            let dc = GetDC(Some(hwnd));
            FillRect(dc, &RECT { bottom: bar, ..client }, if beat > 0 && t.fract() < 0.1 { white } else { dark });
            FillRect(dc, &RECT { top: bar, right: x, ..client }, dark);
            FillRect(dc, &RECT { top: bar, left: x, right: x + 40, bottom: client.bottom }, green);
            FillRect(dc, &RECT { top: bar, left: x + 40, ..client }, dark);
            ReleaseDC(Some(hwnd), dc);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
