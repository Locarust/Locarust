//! Download cache: every archive Locarust fetches is kept in cache/ and reused later
//! (reinstalling a version, a second WordPress site, another app...). With a known SHA-256 the
//! cached copy must still match it, otherwise it is downloaded again.

use crate::core::{dir_size, io};
use crate::update::{curl, sha256_of};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// Progress report: (percent when known, what is happening).
pub type Progress<'a> = &'a dyn Fn(Option<u64>, String);

pub fn dir(home: &Path) -> PathBuf {
    home.join("cache")
}

pub fn size(home: &Path) -> u64 {
    dir_size(&dir(home))
}

/// Empties the cache (Composer's package cache included).
pub fn clear(home: &Path) -> Result<(), String> {
    let d = dir(home);
    if d.exists() {
        io(fs::remove_dir_all(&d), &d)?;
    }
    Ok(())
}

fn content_length(url: &str) -> Option<u64> {
    let out = curl().args(["--head"]).arg(url).output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")))
        .filter_map(|(_, v)| v.trim().parse().ok())
        .last()
}

/// Downloads while reporting the size so far (and the percentage when the server tells the size).
pub fn download(url: &str, out: &Path, label: &str, progress: Progress) -> Result<(), String> {
    let total = content_length(url).filter(|t| *t > 0);
    // Apache Lounge may reject clients that are not browsers.
    let mut child = curl()
        .args(["--user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Locarust"])
        .arg("--output")
        .arg(out)
        .arg(url)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() {
                return Ok(());
            }
            let mut err = String::new();
            let _ = child.stderr.take().map(|mut s| s.read_to_string(&mut err));
            let _ = fs::remove_file(out);
            return Err(t!("Could not download {url}: {error}", url = url, error = err.trim()));
        }
        let got = fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        let mb = format!("{:.1}", got as f64 / 1_048_576.0);
        progress(total.map(|t| (got * 100 / t).min(100)), t!("Downloading {name}… {size} MB", name = label, size = mb));
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// windows.php.net moves a release to archives/ as soon as a newer patch is out.
fn archived(url: &str) -> Option<String> {
    const BASE: &str = "https://windows.php.net/downloads/releases/";
    url.strip_prefix(BASE).filter(|f| !f.starts_with("archives/")).map(|f| format!("{BASE}archives/{f}"))
}

/// cache/<name>, downloaded only when missing (or when it no longer matches `sha256`).
pub fn fetch(home: &Path, url: &str, name: &str, sha256: Option<&str>, label: &str, progress: Progress) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return Err(t!("Invalid folder name."));
    }
    let file = dir(home).join(name);
    let matches = |f: &Path| -> Result<bool, String> {
        Ok(match sha256 {
            Some(s) => sha256_of(f)? == s.to_lowercase(),
            None => true,
        })
    };
    if file.is_file() && matches(&file)? {
        progress(Some(100), t!("Using the saved copy of {name}.", name = label));
        return Ok(file);
    }
    io(fs::create_dir_all(dir(home)), &dir(home))?;
    let part = dir(home).join(format!("{name}.part"));
    download(url, &part, label, progress).or_else(|e| match archived(url) {
        Some(old) => download(&old, &part, label, progress),
        None => Err(e),
    })?;
    if !matches(&part)? {
        let _ = fs::remove_file(&part);
        return Err(t!("The downloaded file does not match the catalog's checksum; not installed."));
    }
    let _ = fs::remove_file(&file);
    io(fs::rename(&part, &file), &file)?;
    Ok(file)
}

/// The file name at the end of a URL ("https://x/y/php-8.4.zip?a=1" -> "php-8.4.zip").
pub fn file_name(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or(url).rsplit('/').next().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn old_php_releases_are_looked_up_in_archives() {
        let base = "https://windows.php.net/downloads/releases/";
        assert_eq!(super::archived(&format!("{base}php-8.4.zip")), Some(format!("{base}archives/php-8.4.zip")));
        assert_eq!(super::archived(&format!("{base}archives/php-8.4.zip")), None);
        assert_eq!(super::archived("https://nginx.org/download/nginx.zip"), None);
    }

    #[test]
    fn names_from_urls() {
        assert_eq!(super::file_name("https://x.org/a/php-8.4.zip?download=1"), "php-8.4.zip");
        assert_eq!(super::file_name("https://x.org/wordpress-6.8.3.zip"), "wordpress-6.8.3.zip");
    }
}
