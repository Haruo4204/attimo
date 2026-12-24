//! The short "60 seconds kept" notice in the corner of the game's screen.
//!
//! An ordinary window of this app that never takes focus or clicks, drawn once per movement step
//! and gone after two seconds. Nothing is drawn inside the game, so a game in exclusive
//! fullscreen covers it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

static FONT: &[u8] = include_bytes!("../icons/notice.ttf");
const SHOWN: Duration = Duration::from_secs(2);
const SLIDE: Duration = Duration::from_millis(350);
const SIZE_PX: (f32, f32) = (264.0, 88.0);
/// Background, unlit block, accent and text of each palette, in the order of [`crate::settings::THEMES`].
const COLOURS: [[u32; 4]; 8] = [
    [0xFF17131A, 0xFF342C38, 0xFFF0B3BD, 0xFFF4E9EC],
    [0xFF18171C, 0xFF3D3A41, 0xFFC8B9DE, 0xFFEFEDF3],
    [0xFF1A171A, 0xFF403A3B, 0xFFEBC3A5, 0xFFF3EEEA],
    [0xFF18181A, 0xFF3C3C3C, 0xFFC1D1AF, 0xFFEEF1EC],
    [0xFF18171C, 0xFF3B3B41, 0xFFB4C8DF, 0xFFECEFF2],
    [0xFF19161A, 0xFF3F373C, 0xFFDE9FAA, 0xFFF3ECED],
    [0xFF19181B, 0xFF403D3D, 0xFFE8DCB9, 0xFFF2F0E9],
    [0xFF19181C, 0xFF3F3D41, 0xFFE4E4E4, 0xFFF0F0F0],
];
/// The symbol, one character per pixel; the same as in the window.
const LOGO: [&str; 10] = ["....##....", "....##....", "...##.....", "...##.##..", "..##..##..", "..##...##.", ".##....##.", ".##.....##", "##......##", "##......##"];

/// The newest notice; an older one still on screen gives way.
static LATEST: AtomicU64 = AtomicU64::new(0);

pub fn length(seconds: u64) -> String {
    match seconds {
        120.. => format!("{} minutes", seconds / 60),
        1 => "1 second".into(),
        _ => format!("{seconds} seconds"),
    }
}

/// Show the notice on the screen that has `game`, without waiting for it.
pub fn show(game: Option<isize>, seconds: u64, theme: &str) {
    let colours = COLOURS[crate::settings::THEMES.iter().position(|t| *t == theme).unwrap_or(0)];
    let mine = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let run = move || {
        // SAFETY: everything made in there is used and released on this one thread.
        if let Err(err) = unsafe { run(game, seconds, colours, mine) } {
            tracing::warn!("the notice could not be shown: {err}");
        }
    };
    let _ = std::thread::Builder::new().name("notice".into()).spawn(run);
}

extern "system" fn window(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the arguments are the ones Windows passed in.
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

unsafe fn run(game: Option<isize>, seconds: u64, colours: [u32; 4], mine: u64) -> windows::core::Result<()> {
    unsafe {
        let monitor = MonitorFromWindow(HWND(game.unwrap_or(0) as *mut c_void), MONITOR_DEFAULTTOPRIMARY);
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(monitor, &mut screen).ok()?;
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let scale = dpi as f32 / 96.0;
        let size = SIZE { cx: (SIZE_PX.0 * scale) as i32, cy: (SIZE_PX.1 * scale) as i32 };
        let at = POINT { x: screen.rcMonitor.right - size.cx - (32.0 * scale) as i32, y: screen.rcMonitor.top + (32.0 * scale) as i32 };

        let class = WNDCLASSW { lpfnWndProc: Some(window), lpszClassName: w!("AttimoNotice"), ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let hwnd = CreateWindowExW(style, w!("AttimoNotice"), w!("Attimo notice"), WS_POPUP, at.x, at.y, size.cx, size.cy, None, None, None, None)?;

        // A bitmap both GDI and GDI+ can write to.
        let dc = CreateCompatibleDC(None);
        let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size.cx, biHeight: -size.cy, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0);
        if let Some(bitmap) = bitmap.ok() {
            let old = SelectObject(dc, bitmap.into());
            if let Some(pen) = Pen::new(size, bits, scale) {
                let mut moving = BOOL_TRUE;
                let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut moving).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
                let start = Instant::now();
                let mut still = false;
                while start.elapsed() < SHOWN && LATEST.load(Ordering::SeqCst) == mine {
                    if !still {
                        let t = if moving == 0 { 1.0 } else { (start.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0) };
                        still = t >= 1.0;
                        pen.draw(seconds, colours, t);
                        UpdateLayeredWindow(hwnd, None, Some(&at), Some(&size), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)?;
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                    std::thread::sleep(Duration::from_millis(if still { 50 } else { 16 }));
                }
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
        }
        let _ = DeleteDC(dc);
        DestroyWindow(hwnd)
    }
}

const BOOL_TRUE: i32 = 1;

/// GDI+ drawing on the notice's bitmap, in the design's own pixels.
struct Pen {
    token: usize,
    image: *mut GpBitmap,
    on: *mut GpGraphics,
    fonts: *mut GpFontCollection,
    font: *mut GpFont,
}

impl Pen {
    unsafe fn new(size: SIZE, bits: *mut c_void, scale: f32) -> Option<Self> {
        const PREMULTIPLIED_ARGB: i32 = 0x000E_200B;
        let mut pen = Self { token: 0, image: std::ptr::null_mut(), on: std::ptr::null_mut(), fonts: std::ptr::null_mut(), font: std::ptr::null_mut() };
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        // SAFETY: out-parameters of `pen`, a bitmap of the given size, and a font that is static.
        unsafe {
            if GdiplusStartup(&mut pen.token, &input, std::ptr::null_mut()) != Status(0) {
                return None;
            }
            GdipCreateBitmapFromScan0(size.cx, size.cy, size.cx * 4, PREMULTIPLIED_ARGB, Some(bits.cast()), &mut pen.image);
            GdipGetImageGraphicsContext(pen.image.cast(), &mut pen.on);
            GdipSetSmoothingMode(pen.on, SmoothingModeNone);
            GdipSetPixelOffsetMode(pen.on, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(pen.on, TextRenderingHintAntiAlias);
            GdipScaleWorldTransform(pen.on, scale, scale, MatrixOrderPrepend);
            GdipNewPrivateFontCollection(&mut pen.fonts);
            GdipPrivateAddMemoryFont(pen.fonts, FONT.as_ptr().cast(), FONT.len() as i32);
            let (mut families, mut found) = ([std::ptr::null_mut()], 0);
            GdipGetFontCollectionFamilyList(pen.fonts, &mut families, &mut found);
            let mut family = families[0];
            if found == 0 {
                GdipCreateFontFamilyFromName(w!("Segoe UI"), std::ptr::null_mut(), &mut family);
            }
            GdipCreateFont(family, 22.0, FontStyleRegular.0, UnitPixel, &mut pen.font);
        }
        (!pen.on.is_null() && !pen.font.is_null()).then_some(pen)
    }

    unsafe fn shape(&self, colour: u32, points: &[(f32, f32)]) {
        let points: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        // SAFETY: the brush lives for the call, and the count is the list's own.
        unsafe {
            let mut brush = std::ptr::null_mut();
            GdipCreateSolidFill(colour, &mut brush);
            GdipFillPolygon(self.on, brush.cast(), points.as_ptr(), points.len() as i32, FillModeAlternate);
            GdipDeleteBrush(brush.cast());
        }
    }

    unsafe fn square(&self, colour: u32, x: f32, y: f32, w: f32, h: f32) {
        // SAFETY: as for `shape`.
        unsafe { self.shape(colour, &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]) }
    }

    /// `t` runs from 0 to 1 while the blocks light up.
    unsafe fn draw(&self, seconds: u64, [back, unlit, accent, ink]: [u32; 4], t: f32) {
        // SAFETY: `self` holds live objects, and each one made here is released here.
        unsafe {
            GdipGraphicsClear(self.on, 0);
            let (w, h) = SIZE_PX;
            self.square(back, 8.0, 0.0, w - 16.0, h);
            self.square(back, 4.0, 4.0, w - 8.0, h - 8.0);
            self.square(back, 0.0, 8.0, w, h - 16.0);

            for (y, line) in LOGO.iter().enumerate() {
                for (x, _) in line.bytes().enumerate().filter(|(_, c)| *c == b'#') {
                    self.square(accent, 20.0 + x as f32 * 2.0, 20.0 + y as f32 * 2.0, 2.0, 2.0);
                }
            }

            let text: Vec<u16> = format!("{} kept", length(seconds)).encode_utf16().collect();
            let (mut format, mut brush) = (std::ptr::null_mut(), std::ptr::null_mut());
            GdipStringFormatGetGenericTypographic(&mut format);
            GdipCreateSolidFill(ink, &mut brush);
            GdipDrawString(self.on, windows::core::PCWSTR(text.as_ptr()), text.len() as i32, self.font, &RectF { X: 52.0, Y: 16.0, Width: 204.0, Height: 32.0 }, format, brush.cast());
            GdipDeleteBrush(brush.cast());

            for i in 0..19 {
                let lit = i as f32 / 19.0 < t;
                self.square(if lit { accent } else { unlit }, 20.0 + i as f32 * 12.0, 54.0, 8.0, 16.0);
            }
            GdipFlush(self.on, FlushIntentionSync);
        }
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        // SAFETY: each object is released once; GDI+ refuses a null one with an error code.
        unsafe {
            GdipDeleteFont(self.font);
            GdipDeletePrivateFontCollection(&mut self.fonts);
            GdipDeleteGraphics(self.on);
            GdipDisposeImage(self.image.cast());
            GdiplusShutdown(self.token);
        }
    }
}
