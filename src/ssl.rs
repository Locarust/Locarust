//! Yerel HTTPS: tek seferlik yerel sertifika otoritesi (CA) + her projeye kendi sertifikası.
//! CA Windows'un kullanıcı deposuna bir kez güvenilir eklenir (yönetici yetkisi gerekmez);
//! sonra her yeni proje ek onay istemeden https ile açılır.

use crate::core::{hidden, io, write, TLD};
use rcgen::{
    date_time_ymd, BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose,
    IsCa, Issuer, KeyPair, KeyUsagePurpose, SerialNumber,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CA_NAME: &str = "Locarust Local CA";

pub fn ssl_dir(home: &Path) -> PathBuf {
    home.join("etc/ssl")
}

/// Sertifika ve anahtar dosyaları: (crt, key).
pub fn site_files(home: &Path, name: &str) -> (PathBuf, PathBuf) {
    let dir = ssl_dir(home).join("sites");
    (dir.join(format!("{name}.crt")), dir.join(format!("{name}.key")))
}

fn serial() -> SerialNumber {
    // Aynı CA'dan çıkan iki sertifikanın seri numarası çakışmasın (Firefox bunu reddeder).
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let mut bytes = (nanos ^ ((std::process::id() as u128) << 64)).to_be_bytes().to_vec();
    bytes[0] &= 0x7f; // pozitif
    SerialNumber::from_slice(&bytes)
}

fn ca_params() -> Result<CertificateParams, String> {
    let mut p = CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, CA_NAME);
    dn.push(DnType::OrganizationName, "Locarust");
    p.distinguished_name = dn;
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    p.not_before = date_time_ymd(2025, 1, 1);
    p.not_after = date_time_ymd(2045, 1, 1);
    Ok(p)
}

/// CA yoksa üretir; anahtarını döndürür.
fn ensure_ca(home: &Path) -> Result<KeyPair, String> {
    let dir = ssl_dir(home);
    let (crt, key) = (dir.join("ca.crt"), dir.join("ca.key"));
    if crt.is_file() && key.is_file() {
        let pem = io(fs::read_to_string(&key), &key)?;
        return KeyPair::from_pem(&pem).map_err(|e| format!("CA anahtarı okunamadı: {e}"));
    }
    let key_pair = KeyPair::generate().map_err(|e| e.to_string())?;
    let mut params = ca_params()?;
    params.serial_number = Some(serial());
    let cert = params.self_signed(&key_pair).map_err(|e| e.to_string())?;
    write(&key, &key_pair.serialize_pem())?;
    write(&crt, &cert.pem())?;
    Ok(key_pair)
}

/// Sitenin sertifikası yoksa üretir (ad.slw ve *.ad.slw; "localhost" varsayılan sunucu içindir).
fn ensure_site(home: &Path, name: &str, ca_key: &KeyPair) -> Result<(), String> {
    let (crt, key) = site_files(home, name);
    if crt.is_file() && key.is_file() {
        return Ok(());
    }
    let names = if name == "localhost" {
        vec!["localhost".to_string()]
    } else {
        vec![format!("{name}.{TLD}"), format!("*.{name}.{TLD}")]
    };
    let mut params = CertificateParams::new(names).map_err(|e| e.to_string())?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, if name == "localhost" { "localhost".to_string() } else { format!("{name}.{TLD}") });
    params.distinguished_name = dn;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = date_time_ymd(2025, 1, 1);
    params.not_after = date_time_ymd(2035, 1, 1);
    params.serial_number = Some(serial());
    let issuer = Issuer::new(ca_params()?, ca_key);
    let site_key = KeyPair::generate().map_err(|e| e.to_string())?;
    let cert = params.signed_by(&site_key, &issuer).map_err(|e| e.to_string())?;
    write(&key, &site_key.serialize_pem())?;
    write(&crt, &cert.pem())
}

/// HTTPS açıkken her başlatmada çağrılır: CA ve tüm projelerin sertifikaları hazır olur.
pub fn ensure_all(home: &Path, projects: &[String]) -> Result<(), String> {
    let ca = ensure_ca(home)?;
    ensure_site(home, "localhost", &ca)?;
    for name in projects {
        ensure_site(home, name, &ca)?;
    }
    Ok(())
}

/// CA Windows'un kullanıcı deposunda güvenilir mi?
pub fn ca_trusted() -> bool {
    hidden(Command::new("certutil").args(["-user", "-verifystore", "Root", CA_NAME]))
        .output()
        .is_ok_and(|o| o.status.success())
}

/// CA'yı kullanıcının güvenilir kök deposuna ekler. Windows bir onay penceresi gösterir.
pub fn trust_ca(home: &Path) -> Result<(), String> {
    ensure_ca(home)?;
    let crt = ssl_dir(home).join("ca.crt");
    let status = Command::new("certutil")
        .args(["-user", "-addstore", "Root"])
        .arg(&crt)
        .status()
        .map_err(|e| format!("certutil: {e}"))?;
    if status.success() && ca_trusted() {
        Ok(())
    } else {
        Err("Sertifika güvenilir olarak eklenemedi (onay penceresi reddedilmiş olabilir).".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Üretilen site sertifikası CA ile Windows'un kendi doğrulayıcısından geçmeli.
    #[test]
    fn site_cert_chains_to_ca() {
        let home = std::env::temp_dir().join(format!("locarust-ssl-{}", std::process::id()));
        ensure_all(&home, &["blog".to_string()]).unwrap();
        // CA'yı yeniden yükleyip ikinci bir site üretmek de aynı zinciri vermeli.
        ensure_all(&home, &["blog".to_string(), "shop".to_string()]).unwrap();
        for site in ["blog", "shop"] {
            let (crt, _) = site_files(&home, site);
            let out = Command::new("certutil")
                .args(["-verify", "-urlfetch"])
                .arg(&crt)
                .arg(ssl_dir(&home).join("ca.crt"))
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            // Kök depoda olmadığı için "güvenilmeyen kök" beklenir; imza zinciri ise doğru olmalı.
            assert!(!text.contains("CERT_E_CHAINING") && !text.contains("TRUST_E_CERT_SIGNATURE"), "{site}: {text}");
        }
        fs::remove_dir_all(&home).unwrap();
    }
}
