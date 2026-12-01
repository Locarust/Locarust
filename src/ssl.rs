//! Local HTTPS: a one-time local certificate authority (CA) plus a certificate per project.
//! The CA is trusted once in the Windows user store (no admin rights needed);
//! after that every new project opens over https without another prompt.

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

/// Certificate and key files: (crt, key).
pub fn site_files(home: &Path, name: &str) -> (PathBuf, PathBuf) {
    let dir = ssl_dir(home).join("sites");
    (dir.join(format!("{name}.crt")), dir.join(format!("{name}.key")))
}

fn serial() -> SerialNumber {
    // Two certificates from the same CA must not share a serial (Firefox rejects that).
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

/// Creates the CA if missing; returns its key.
fn ensure_ca(home: &Path) -> Result<KeyPair, String> {
    let dir = ssl_dir(home);
    let (crt, key) = (dir.join("ca.crt"), dir.join("ca.key"));
    if crt.is_file() && key.is_file() {
        let pem = io(fs::read_to_string(&key), &key)?;
        return KeyPair::from_pem(&pem).map_err(|e| t!("Could not read the CA key: {error}", error = e));
    }
    let key_pair = KeyPair::generate().map_err(|e| e.to_string())?;
    let mut params = ca_params()?;
    params.serial_number = Some(serial());
    let cert = params.self_signed(&key_pair).map_err(|e| e.to_string())?;
    write(&key, &key_pair.serialize_pem())?;
    write(&crt, &cert.pem())?;
    Ok(key_pair)
}

/// Creates the site certificate if missing (name.slw and *.name.slw; "localhost" is for the default server).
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

/// Called on every start while HTTPS is on: the CA and every project's certificate are ready.
pub fn ensure_all(home: &Path, projects: &[String]) -> Result<(), String> {
    let ca = ensure_ca(home)?;
    ensure_site(home, "localhost", &ca)?;
    for name in projects {
        ensure_site(home, name, &ca)?;
    }
    Ok(())
}

/// Is the CA trusted in the Windows user store?
pub fn ca_trusted() -> bool {
    hidden(Command::new("certutil").args(["-user", "-verifystore", "Root", CA_NAME]))
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Adds the CA to the user's trusted root store. Windows shows a confirmation dialog.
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
        Err(t!("The certificate could not be trusted (the confirmation may have been declined)."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A generated site certificate must pass Windows' own verifier against the CA.
    #[test]
    fn site_cert_chains_to_ca() {
        let home = std::env::temp_dir().join(format!("locarust-ssl-{}", std::process::id()));
        ensure_all(&home, &["blog".to_string()]).unwrap();
        // Reloading the CA and issuing a second site must give the same chain.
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
            // "Untrusted root" is expected (not in the root store); the signature chain must be right.
            assert!(!text.contains("CERT_E_CHAINING") && !text.contains("TRUST_E_CERT_SIGNATURE"), "{site}: {text}");
        }
        fs::remove_dir_all(&home).unwrap();
    }
}
