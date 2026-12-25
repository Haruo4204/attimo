//! Finding a newer version on GitHub, and installing it when asked.
//!
//! The only code in Attimo that talks to another computer. It asks one fixed address, sends
//! nothing about the user or their clips, and does nothing when "Check for updates" is off.
//! Windows' own curl does the transfer, so no HTTP library is part of the app.

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

const LATEST: &str = "https://api.github.com/repos/Haruo4204/attimo/releases/latest";
const DOWNLOADS: &str = "https://github.com/Haruo4204/attimo/releases/download/";
const INSTALLER: &str = "Attimo-Setup.exe";
const MAX_BYTES: u64 = 500_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    sha256: String,
}

/// The newest release if it is newer than this program.
pub fn look() -> Result<Option<Release>> {
    let answer = curl()?.args(["--max-time", "20", "--max-filesize", "1000000", LATEST]).output().context("starting curl")?;
    ensure!(answer.status.success(), "GitHub could not be reached: {}", String::from_utf8_lossy(&answer.stderr).trim());
    newer(&answer.stdout, env!("CARGO_PKG_VERSION"))
}

/// Download the installer into `dir` and check it against the checksum GitHub published.
pub fn download(release: &Release, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let file = dir.join(INSTALLER);
    let _ = std::fs::remove_file(&file);
    let max = MAX_BYTES.to_string();
    let done = curl()?.args(["--max-filesize", &max, "--speed-limit", "1000", "--speed-time", "60", "-o"]).arg(&file).arg(&release.url)
        .output().context("starting curl")?;
    if !done.status.success() {
        let _ = std::fs::remove_file(&file);
        anyhow::bail!("The update could not be downloaded. Check your internet connection and try again.");
    }
    if sha256(&file)? != release.sha256 {
        let _ = std::fs::remove_file(&file);
        anyhow::bail!("The download does not match the published checksum, so it was not installed.");
    }
    Ok(file)
}

/// Start the installer over this copy of Attimo. It opens the new version when it is done, so
/// the caller quits right after.
pub fn install(installer: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe()?;
    let here = exe.parent().context("Attimo has no folder")?;
    // The folder comes last and without quotes: that is how the installer reads it.
    Command::new(installer).args(["/P", "/R", "/UPDATE"]).raw_arg(format!("/D={}", here.display())).spawn().context("The installer could not be started")?;
    Ok(())
}

/// Windows' own curl, over HTTPS only and without the user's curl settings.
fn curl() -> Result<Command> {
    let windows = std::env::var_os("SystemRoot").context("SystemRoot is not set")?;
    let mut curl = replayed_media::sidecar_command(Path::new(&windows).join("System32\\curl.exe"));
    curl.args(["-q", "--proto", "=https", "--proto-redir", "=https", "--tlsv1.2", "-fsSL", "-A", "Attimo", "--connect-timeout", "15"]);
    Ok(curl)
}

fn newer(answer: &[u8], current: &str) -> Result<Option<Release>> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
        digest: Option<String>,
    }
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        assets: Vec<Asset>,
    }
    let answer: Answer = serde_json::from_slice(answer).context("GitHub's answer could not be read")?;
    let version = answer.tag_name.trim_start_matches('v');
    if numbers(version).context("the newest version has no readable number")? <= numbers(current).context("this version has no readable number")? {
        return Ok(None);
    }
    let asset = answer.assets.into_iter().find(|a| a.name == INSTALLER).context("the newest version has no installer yet")?;
    ensure!(asset.browser_download_url.starts_with(DOWNLOADS), "the installer is not in Attimo's own releases");
    let sha256 = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).context("the installer has no checksum")?.to_lowercase();
    ensure!(sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()), "the installer's checksum is not one");
    Ok(Some(Release { version: version.into(), url: asset.browser_download_url, sha256 }))
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn sha256(file: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    let (mut file, mut part) = (std::fs::File::open(file)?, vec![0; 1 << 20]);
    loop {
        match file.read(&mut part)? {
            0 => break,
            read => hash.update(&part[..read]),
        }
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, url: &str, digest: &str) -> Vec<u8> {
        serde_json::json!({ "tag_name": tag, "assets": [{ "name": INSTALLER, "browser_download_url": url, "digest": digest }] }).to_string().into_bytes()
    }

    #[test]
    fn only_a_newer_version_with_a_checksum_from_our_releases_is_offered() {
        let (url, sum) = (format!("{DOWNLOADS}v0.2.0/{INSTALLER}"), format!("sha256:{}", "aB".repeat(32)));
        let found = newer(&answer("v0.2.0", &url, &sum), "0.1.9").unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.sha256), ("0.2.0", "ab".repeat(32)));
        assert!(newer(&answer("v0.10.0", &url, &sum), "0.9.0").unwrap().is_some(), "numbers, not text");
        for same_or_older in ["0.2.0", "0.2.1", "1.0.0"] {
            assert_eq!(newer(&answer("v0.2.0", &url, &sum), same_or_older).unwrap(), None);
        }
        assert!(newer(&answer("v0.2.0", "https://example.com/Attimo-Setup.exe", &sum), "0.1.0").is_err());
        assert!(newer(&answer("v0.2.0", &url, "sha256:12"), "0.1.0").is_err());
        assert!(newer(&answer("v0.2.0", &url, "md5:12"), "0.1.0").is_err());
        assert!(newer(&answer("newest", &url, &sum), "0.1.0").is_err());
        assert!(newer(b"<html>", "0.1.0").is_err());
    }

    /// Needs the internet: the published installer arrives whole, and a wrong checksum is refused.
    #[test]
    #[ignore = "downloads the installer from GitHub"]
    fn the_published_installer_is_downloaded_and_checked() {
        let dir = std::env::temp_dir().join(format!("attimo-update-{}", std::process::id()));
        let answer = curl().unwrap().arg(LATEST).output().unwrap().stdout;
        let mut release = newer(&answer, "0.0.1").unwrap().unwrap();
        assert!(download(&release, &dir).unwrap().is_file());
        release.sha256 = "00".repeat(32);
        assert!(download(&release, &dir).unwrap_err().to_string().contains("checksum"));
        assert!(!dir.join(INSTALLER).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
