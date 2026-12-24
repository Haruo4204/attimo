//! Moving a clip to the Recycle Bin, and back.

use anyhow::{ensure, Context, Result};
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::GetLongPathNameW;
use windows::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};

/// One spelling per file: backslashes, lower case.
fn plain(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

/// `path` with its folder's full name instead of a short one (`RUNNER~1`): the bin stores full names.
fn full(path: &Path) -> PathBuf {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return path.into() };
    let folder: Vec<u16> = folder.to_string_lossy().replace('/', "\\").encode_utf16().chain([0]).collect();
    let mut long = vec![0; 32_768];
    // SAFETY: the path ends with a zero and the buffer's length goes with it.
    let len = unsafe { GetLongPathNameW(PCWSTR(folder.as_ptr()), Some(&mut long)) } as usize;
    // 0: the folder is gone, so only the name as given is known.
    if len == 0 || len > long.len() { path.into() } else { Path::new(&String::from_utf16_lossy(&long[..len])).join(name) }
}

pub fn delete(path: &Path) -> Result<()> {
    // The list of files ends with an empty one.
    let from: Vec<u16> = path.to_string_lossy().replace('/', "\\").encode_utf16().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    // SAFETY: the structure and the double-terminated path outlive the call.
    let code = unsafe { SHFileOperationW(&mut op) };
    ensure!(code == 0 && !path.exists(), "The clip could not be deleted. It may be open in another program.");
    Ok(())
}

/// Put back the newest deleted file that was at `path`.
///
/// The bin keeps two files per item: `$I…` holds the size, the time and the old path, `$R…` is
/// the file itself. Moving it back is a rename on the same drive.
pub fn restore(path: &Path) -> Result<()> {
    ensure!(!path.exists(), "A file with that name is already there.");
    let wanted = plain(&full(path).to_string_lossy());
    let drive = wanted.get(..2).filter(|d| d.ends_with(':')).context("Only clips on a drive with a letter can be brought back here.")?;
    let mut found: Option<(u64, PathBuf)> = None;
    // Only this user's own folder in the bin can be read; the others answer with an error.
    for owner in std::fs::read_dir(format!("{drive}\\$Recycle.Bin")).context("The Recycle Bin cannot be read.")?.flatten() {
        for item in std::fs::read_dir(owner.path()).into_iter().flatten().flatten() {
            if !item.file_name().to_string_lossy().starts_with("$I") {
                continue;
            }
            let Some((when, old)) = std::fs::read(item.path()).ok().and_then(|info| parse(&info)) else { continue };
            if plain(&old) == wanted && found.as_ref().is_none_or(|(newest, _)| when > *newest) {
                found = Some((when, item.path()));
            }
        }
    }
    let info = found.context("The clip is no longer in the Recycle Bin.")?.1;
    let name = info.file_name().unwrap_or_default().to_string_lossy().replacen("$I", "$R", 1);
    std::fs::create_dir_all(path.parent().context("The clip has no folder.")?)?;
    std::fs::rename(info.with_file_name(name), path).context("The clip could not be moved back.")?;
    let _ = std::fs::remove_file(info);
    Ok(())
}

/// When a deleted item went into the bin and where it was.
fn parse(info: &[u8]) -> Option<(u64, String)> {
    let number = |at: usize| Some(u64::from_le_bytes(info.get(at..at + 8)?.try_into().ok()?));
    // Version 2 (Windows 10 on) has the path's length before it; version 1 a fixed 260 characters.
    let text = match number(0)? {
        2 => info.get(28..)?,
        1 => info.get(24..)?,
        _ => return None,
    };
    let text: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some((number(16)?, String::from_utf16(&text).ok()?))
}

#[cfg(test)]
mod tests {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;

    #[test]
    fn a_deleted_clip_comes_back_with_its_content() {
        let dir = std::env::temp_dir().join(format!("attimo-recycle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        there_and_back(&dir);
        // Again through the folder's short name, where the drive has them.
        let mut short = [0; 260];
        // SAFETY: both buffers outlive the call.
        let len = unsafe { GetShortPathNameW(&HSTRING::from(dir.as_path()), Some(&mut short)) } as usize;
        there_and_back(std::path::Path::new(&String::from_utf16_lossy(&short[..len])));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn there_and_back(dir: &std::path::Path) {
        let file = dir.join("Clip ä 日本.mp4");
        // The newest of two deletions with the same name is the one that returns.
        for content in ["old", "new"] {
            std::fs::write(&file, content).unwrap();
            super::delete(&file).unwrap();
            assert!(!file.exists());
        }
        super::restore(&file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert!(super::restore(&file).is_err(), "an existing file is never replaced");
        std::fs::remove_file(&file).unwrap();
        super::restore(&file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
        std::fs::remove_file(&file).unwrap();
        assert!(super::restore(&file).is_err(), "nothing is left in the bin");
    }
}
