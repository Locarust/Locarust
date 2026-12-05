//! Shares a project on the internet through a Cloudflare quick tunnel (https://….trycloudflare.com).
//! No account is needed. cloudflared comes from Cloudflare's GitHub release, pinned in catalog.json
//! (`cloudflared`) and verified with the SHA-256 the release publishes.

use crate::core::*;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// A running tunnel; dropping it stops cloudflared.
pub struct Share {
    child: Child,
    pub url: String,
}

impl Share {
    /// False once cloudflared has exited (network gone, killed from outside).
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// bin/cloudflared/<version>/cloudflared.exe, downloaded on first use.
fn cloudflared(home: &Path, progress: crate::cache::Progress) -> Result<PathBuf, String> {
    let catalog = crate::catalog::load(home);
    let (Some(version), Some(sha)) = (catalog["cloudflared"]["version"].as_str(), catalog["cloudflared"]["sha256"].as_str()) else {
        return Err(t!("cloudflared is missing from the catalog."));
    };
    if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(t!("Invalid version."));
    }
    let exe = home.join("bin/cloudflared").join(version).join("cloudflared.exe");
    if exe.is_file() {
        return Ok(exe);
    }
    let url = format!("https://github.com/cloudflare/cloudflared/releases/download/{version}/cloudflared-windows-amd64.exe");
    let file = crate::cache::fetch(home, &url, &format!("cloudflared-{version}.exe"), Some(sha), "cloudflared", progress)?;
    io(fs::create_dir_all(exe.parent().unwrap_or(home)), &exe)?;
    io(fs::copy(&file, &exe), &exe)?;
    Ok(exe)
}

/// The public address in a cloudflared log line, if there is one.
fn tunnel_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let url: String = line[start..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-')).collect();
    (url.ends_with(".trycloudflare.com") && url != "https://api.trycloudflare.com").then_some(url)
}

/// Opens a tunnel to the project's local site and waits for its public address (up to a minute).
pub fn start(home: &Path, settings: &Settings, name: &str, progress: crate::cache::Progress) -> Result<Share, String> {
    if !valid_name(name) || !home.join("www").join(name).is_dir() {
        return Err(t!("Unknown project."));
    }
    let exe = cloudflared(home, progress)?;
    progress(None, t!("Opening the tunnel…"));
    let log_path = home.join("logs").join(format!("share-{name}.log"));
    io(fs::create_dir_all(home.join("logs")), &log_path)?;
    let mut log = io(fs::File::create(&log_path), &log_path)?;
    let mut cmd = service(&exe);
    // The web server picks the site by its Host header, so the tunnel sends the local name.
    cmd.args(["tunnel", "--no-autoupdate", "--url"])
        .arg(format!("http://127.0.0.1:{}", settings.port))
        .arg("--http-host-header")
        .arg(format!("{name}.{}", tld()))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("cloudflared: {e}"))?;
    let stderr = child.stderr.take().expect("piped");
    let (tx, rx) = mpsc::channel();
    // Keeps reading after the address is found, so cloudflared never blocks on a full pipe.
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = writeln!(log, "{line}");
            if let Some(url) = tunnel_url(&line) {
                let _ = tx.send(url);
            }
        }
    });
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(url) => Ok(Share { child, url }),
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(t!("The tunnel did not open (logs\\share-{name}.log).", name = name))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_public_address() {
        let line = "2026-12-05T15:00:00Z INF |  https://quiet-river-1234.trycloudflare.com                                     |";
        assert_eq!(tunnel_url(line).as_deref(), Some("https://quiet-river-1234.trycloudflare.com"));
        assert_eq!(tunnel_url("INF Requesting new quick Tunnel on trycloudflare.com..."), None);
        assert_eq!(tunnel_url("ERR failed to request https://api.trycloudflare.com/tunnel"), None);
    }
}
