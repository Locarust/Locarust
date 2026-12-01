//! GitHub Releases üzerinden güncelleme. Ağ işi için Windows 10+ ile gelen curl.exe kullanılır.
//!
//! Yayın kuralı: etiket `v1.2.3`, ek dosya `Locarust-1.2.3-setup.exe`.
//! GitHub her ek dosya için SHA-256 özeti (digest) yayınlar; özet tutmayan dosya asla çalıştırılmaz.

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

/// Sürüm `current`dan yeniyse bilgisini döndürür.
pub fn check_newer_than(current: &str) -> Result<Option<Release>, String> {
    let out = curl()
        .arg(format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .output()
        .map_err(|e| format!("Güncelleme denetimi: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // Henüz hiç yayın yoksa GitHub 404 döner; bu bir hata değil. Ağ hataları gösterilir.
        if err.contains("404") {
            return Ok(None);
        }
        return Err(format!("Güncelleme denetlenemedi: {}", err.trim()));
    }
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("Güncelleme yanıtı okunamadı: {e}"))?;
    let tag = json["tag_name"].as_str().unwrap_or_default();
    let version = tag.trim_start_matches('v').to_string();
    if json["draft"].as_bool() == Some(true) || version_key(&version) <= version_key(current) {
        return Ok(None);
    }
    let wanted = format!("Locarust-{version}-setup.exe");
    let asset = json["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(&wanted)))
        .ok_or_else(|| format!("v{version} yayınında {wanted} yok."))?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or("Güncelleme dosyasının SHA-256 özeti yok; güvenlik için kurulmadı.")?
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
    // Çıktı: başlık satırı, özet satırı, "CertUtil: ..." satırı.
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().replace(' ', "").to_lowercase())
        .find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| "SHA-256 hesaplanamadı.".into())
}

/// Kurulum dosyasını indirir ve özetini doğrular.
pub fn download(release: &Release) -> Result<PathBuf, String> {
    let file = std::env::temp_dir().join(&release.asset_name);
    let _ = std::fs::remove_file(&file);
    let out = curl()
        .arg("--output")
        .arg(&file)
        .arg(&release.asset_url)
        .output()
        .map_err(|e| format!("İndirme: {e}"))?;
    if !out.status.success() {
        return Err(format!("İndirme başarısız: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if sha256_of(&file)? != release.sha256 {
        let _ = std::fs::remove_file(&file);
        return Err("İndirilen dosyanın özeti tutmuyor; dosya silindi ve kurulmadı.".into());
    }
    Ok(file)
}

/// Kurulumu sessiz başlatır. Çağıran hemen ardından servisleri durdurup kapanmalıdır;
/// kurulum bitince Locarust'ı yeniden açar.
pub fn install(setup: &Path) -> Result<(), String> {
    Command::new(setup)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Kurulum başlatılamadı: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub'a bağlanır: `cargo test update -- --ignored`
    #[test]
    #[ignore]
    fn latest_release_downloads_and_verifies() {
        let release = check_newer_than("0.0.0").unwrap().expect("yayın yok");
        let file = download(&release).unwrap();
        assert!(file.metadata().unwrap().len() > 1_000_000);
        std::fs::remove_file(file).unwrap();
    }
}
