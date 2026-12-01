//! Updates through GitHub Releases, using the curl.exe that ships with Windows 10+.
//!
//! Release rule: tag `v1.2.3`, asset `Locarust-1.2.3-setup.exe`.
//! GitHub publishes a SHA-256 digest for each asset; a file that does not match is never run.

use crate::core::{hidden, version_key};
use std::path::{Path, PathBuf};
use std::process::Command;

const REPO: &str = "slaweally/Locarust";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct Release {
    pub version: String,
    pub page: String,
    asset_name: String,
    asset_url: String,
    sha256: String,
}

pub(crate) fn system32(exe: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(root).join("System32").join(exe)
}

pub(crate) fn curl() -> Command {
    let mut cmd = Command::new(system32("curl.exe"));
    cmd.args(["--fail", "--silent", "--show-error", "--location", "--max-time", "600"])
        .args(["--user-agent", "Locarust-updater"]);
    hidden(&mut cmd);
    cmd
}

/// The latest release, if it is newer than `current`.
pub fn check_newer_than(current: &str) -> Result<Option<Release>, String> {
    let out = curl()
        .arg(format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // GitHub answers 404 while there is no release yet; not an error. Network errors are shown.
        if err.contains("404") {
            return Ok(None);
        }
        return Err(t!("Could not check for updates: {error}", error = err.trim()));
    }
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| t!("Could not read the update response: {error}", error = e))?;
    let tag = json["tag_name"].as_str().unwrap_or_default();
    let version = tag.trim_start_matches('v').to_string();
    if json["draft"].as_bool() == Some(true) || version_key(&version) <= version_key(current) {
        return Ok(None);
    }
    let wanted = format!("Locarust-{version}-setup.exe");
    let asset = json["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(&wanted)))
        .ok_or_else(|| t!("Release v{version} has no {file}.", version = version, file = wanted))?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or_else(|| t!("The update file has no SHA-256 digest; not installed, for safety."))?
        .to_lowercase();
    Ok(Some(Release {
        version,
        page: json["html_url"].as_str().unwrap_or_default().to_string(),
        asset_name: wanted,
        asset_url: asset["browser_download_url"].as_str().unwrap_or_default().to_string(),
        sha256,
    }))
}

pub fn check() -> Result<Option<Release>, String> {
    check_newer_than(CURRENT)
}

pub(crate) fn sha256_of(file: &Path) -> Result<String, String> {
    let out = hidden(Command::new(system32("certutil.exe")).args(["-hashfile"]).arg(file).arg("SHA256"))
        .output()
        .map_err(|e| format!("certutil: {e}"))?;
    // Output: a header line, the hash line, a "CertUtil: ..." line.
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().replace(' ', "").to_lowercase())
        .find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| t!("Could not compute SHA-256."))
}

/// Downloads the setup file and verifies its digest.
pub fn download(release: &Release) -> Result<PathBuf, String> {
    let file = std::env::temp_dir().join(&release.asset_name);
    let _ = std::fs::remove_file(&file);
    let out = curl()
        .arg("--output")
        .arg(&file)
        .arg(&release.asset_url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(t!("Download failed: {error}", error = String::from_utf8_lossy(&out.stderr).trim()));
    }
    if sha256_of(&file)? != release.sha256 {
        let _ = std::fs::remove_file(&file);
        return Err(t!("The downloaded file's checksum does not match; it was deleted and not installed."));
    }
    Ok(file)
}

/// Starts the setup silently. The caller must stop the services and exit right after;
/// the setup reopens Locarust when it finishes.
pub fn install(setup: &Path) -> Result<(), String> {
    Command::new(setup)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
        .map(|_| ())
        .map_err(|e| t!("Could not start the setup: {error}", error = e))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Connects to GitHub: `cargo test update -- --ignored`
    #[test]
    #[ignore]
    fn latest_release_downloads_and_verifies() {
        let release = check_newer_than("0.0.0").unwrap().expect("no release");
        let file = download(&release).unwrap();
        assert!(file.metadata().unwrap().len() > 1_000_000);
        std::fs::remove_file(file).unwrap();
    }
}
