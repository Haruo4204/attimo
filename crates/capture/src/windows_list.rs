//! The windows and image paths game detection needs, read without opening any process.

use crate::target::GameWindow;
use windows::core::{BOOL, PWSTR};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, UNICODE_STRING};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE, GW_OWNER,
    WS_EX_TOOLWINDOW,
};

/// Smaller windows are splash screens, launchers' toasts and helper windows.
const MIN_SIZE: (i32, i32) = (320, 240);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppWindow {
    pub window: GameWindow,
    pub area: i64,
    pub class: String,
}

fn owner_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: a query with a valid out-parameter; a stale handle leaves it 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Whether the window still exists and still belongs to the same process. True while minimised.
pub fn is_alive(target: GameWindow) -> bool {
    let hwnd = HWND(target.hwnd as *mut core::ffi::c_void);
    // SAFETY: queries that accept any handle value.
    let shown = unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() };
    shown && owner_pid(hwnd) == target.pid
}

/// Client area in pixels, or `None` while minimised.
pub fn visible_area(target: GameWindow) -> Option<i64> {
    let hwnd = HWND(target.hwnd as *mut core::ffi::c_void);
    let mut rect = RECT::default();
    // SAFETY: queries on a handle that may be stale, which is an error return.
    unsafe {
        if IsIconic(hwnd).as_bool() || GetClientRect(hwnd, &mut rect).is_err() {
            return None;
        }
    }
    (rect.right >= MIN_SIZE.0 && rect.bottom >= MIN_SIZE.1)
        .then(|| i64::from(rect.right) * i64::from(rect.bottom))
}

/// Application windows on screen now, topmost first: visible, not minimised, not hidden by the
/// shell, not a tool window or a dialog, and at least [`MIN_SIZE`].
pub fn app_windows() -> Vec<AppWindow> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Vec` passed below, alive for the whole call.
        let out = unsafe { &mut *(data.0 as *mut Vec<AppWindow>) };
        // SAFETY: plain queries on a handle the OS just handed us, with valid out-parameters.
        let usable = unsafe {
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            IsWindowVisible(hwnd).as_bool()
                && cloaked == 0
                && GetWindow(hwnd, GW_OWNER).is_err()
                && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
        };
        if usable {
            let window = GameWindow { hwnd: hwnd.0 as isize, pid: owner_pid(hwnd) };
            if let Some(area) = visible_area(window) {
                let mut class = [0u16; 64];
                // SAFETY: the buffer's length is passed with it.
                let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
                let class = String::from_utf16_lossy(&class[..n]);
                out.push(AppWindow { window, area, class });
            }
        }
        BOOL(1)
    }
    let mut windows: Vec<AppWindow> = Vec::new();
    // SAFETY: the callback only pushes into `windows`, which outlives the synchronous call.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut windows as isize));
    }
    windows
}

/// A process's image path as `\Device\HarddiskVolume3\Games\game.exe`.
///
/// Asks the system for the name it recorded at launch instead of opening the process, so no
/// handle to a game ever exists here.
pub fn image_path(pid: u32) -> Option<String> {
    const SYSTEM_PROCESS_ID_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);
    #[repr(C)]
    struct ProcessIdInformation {
        pid: usize,
        name: UNICODE_STRING,
    }
    let mut buffer = vec![0u16; 1024];
    let mut info = ProcessIdInformation {
        pid: pid as usize,
        name: UNICODE_STRING {
            Length: 0,
            MaximumLength: (buffer.len() * 2) as u16,
            Buffer: PWSTR(buffer.as_mut_ptr()),
        },
    };
    // SAFETY: the structure and the buffer it names outlive the call, with their real sizes.
    let status = unsafe {
        NtQuerySystemInformation(
            SYSTEM_PROCESS_ID_INFORMATION,
            (&raw mut info).cast(),
            std::mem::size_of::<ProcessIdInformation>() as u32,
            std::ptr::null_mut(),
        )
    };
    let len = usize::from(info.name.Length) / 2;
    (status.is_ok() && len > 0).then(|| String::from_utf16_lossy(&buffer[..len.min(1024)]))
}

/// What this program and the helpers it started have used.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub pids: Vec<u32>,
    /// Processor time since each process began, in 100 ns units, summed.
    pub cpu_100ns: u64,
    /// Private memory in use, in bytes, summed.
    pub memory: u64,
}

/// Usage of process `root` and everything below it, from the system's process list.
pub fn usage_of_tree(root: u32) -> Option<Usage> {
    const SYSTEM_PROCESS_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);
    struct Entry {
        pid: u32,
        parent: u32,
        created: i64,
        cpu: u64,
        memory: u64,
    }
    // u64 elements, so the records are aligned.
    let mut buffer = vec![0u64; 64 * 1024];
    let used = loop {
        let mut needed = 0;
        // SAFETY: the buffer is writable for the size given.
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 8) as u32,
                &mut needed,
            )
        };
        if status.is_ok() {
            break needed as usize;
        }
        if buffer.len() > 4 * 1024 * 1024 {
            return None;
        }
        buffer.resize(buffer.len() * 2, 0);
    };
    let bytes: Vec<u8> = buffer.iter().flat_map(|v| v.to_ne_bytes()).take(used).collect();
    let read = |at: usize| -> Option<u64> { Some(u64::from_ne_bytes(bytes.get(at..at + 8)?.try_into().ok()?)) };
    let (mut entries, mut at) = (Vec::new(), 0);
    loop {
        // The 64-bit layout: next entry at 0, private memory at 8, creation, user and kernel
        // time at 32, 40 and 48, the process at 80 and its parent at 88.
        entries.push(Entry {
            pid: read(at + 80)? as u32,
            parent: read(at + 88)? as u32,
            created: read(at + 32)? as i64,
            cpu: read(at + 40)? + read(at + 48)?,
            memory: read(at + 8)?,
        });
        match read(at)? as u32 {
            0 => break,
            next => at += next as usize,
        }
    }
    let mut tree = vec![entries.iter().position(|e| e.pid == root)?];
    let mut next = 0;
    while let Some(&parent) = tree.get(next) {
        next += 1;
        let (pid, created) = (entries[parent].pid, entries[parent].created);
        for (i, e) in entries.iter().enumerate() {
            // A process id is reused: a child cannot be older than its parent.
            if e.parent == pid && e.created >= created && !tree.contains(&i) {
                tree.push(i);
            }
        }
    }
    let mut usage = Usage::default();
    for e in tree.into_iter().map(|i| &entries[i]) {
        usage.pids.push(e.pid);
        usage.cpu_100ns += e.cpu;
        usage.memory += e.memory;
    }
    Some(usage)
}

/// The local time as `2026-12-24 18-44-03`, for file names.
pub fn local_time_stamp() -> String {
    // SAFETY: no arguments; returns the time by value.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_covers_this_process_and_its_children() {
        let mut child = std::process::Command::new("cmd").args(["/c", "pause"])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().expect("cmd");
        let block = vec![1u8; 40 << 20];
        let usage = usage_of_tree(std::process::id()).expect("usage");
        assert!(usage.pids.contains(&std::process::id()) && usage.pids.contains(&child.id()));
        assert!(usage.memory > block.len() as u64 && usage.memory < 4 << 30, "{usage:?}");
        let start = std::time::Instant::now();
        let mut x = std::hint::black_box(1u64);
        while start.elapsed().as_millis() < 200 { x = std::hint::black_box(x.wrapping_mul(3)); }
        let spent = usage_of_tree(std::process::id()).expect("usage").cpu_100ns - usage.cpu_100ns;
        assert!(spent > 500_000, "{spent}");
        drop(child.stdin.take());
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn this_process_has_a_path_and_no_window() {
        let path = image_path(std::process::id()).expect("a path").to_lowercase();
        let exe = std::env::current_exe().expect("exe");
        let name = exe.file_name().expect("name").to_string_lossy().to_lowercase();
        assert!(path.ends_with(&name), "{path}");
        assert!(image_path(u32::MAX - 3).is_none());
        assert!(!is_alive(GameWindow { hwnd: 0, pid: 0 }));
        assert!(app_windows().iter().all(|w| w.window.pid != std::process::id()));
    }
}
