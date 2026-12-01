//! Component catalog and installer: each version is downloaded from its official address,
//! verified with SHA-256 and unpacked to bin/<service>/<folder>. The catalog is embedded;
//! "Refresh catalog" saves the GitHub copy to etc/catalog.json, which then wins.

use crate::core::{io, marker, versions, write};
use crate::update::{curl, sha256_of, system32};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const EMBEDDED: &str = include_str!("../catalog.json");
const REMOTE: &str = "https://raw.githubusercontent.com/slaweally/Locarust/main/catalog.json";

fn valid(catalog: &Value) -> bool {
    catalog["components"].as_array().is_some_and(|c| !c.is_empty())
}

pub fn load(home: &Path) -> Value {
    let cached = fs::read_to_string(home.join("etc/catalog.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(valid);
    cached.unwrap_or_else(|| serde_json::from_str(EMBEDDED).expect("embedded catalog is broken"))
}

/// Downloads the current catalog from GitHub; keeps the old one if the new one is broken.
pub fn refresh(home: &Path) -> Result<String, String> {
    let out = curl().arg(REMOTE).output().map_err(|e| format!("Katalog: {e}"))?;
    if !out.status.success() {
        return Err(t!("Could not download the catalog: {error}", error = String::from_utf8_lossy(&out.stderr).trim()));
    }
    let catalog: Value = serde_json::from_slice(&out.stdout).map_err(|e| t!("Could not read the catalog: {error}", error = e))?;
    if !valid(&catalog) {
        return Err(t!("The downloaded catalog is invalid; the old one was kept."));
    }
    write(&home.join("etc/catalog.json"), &format!("{catalog:#}\n"))?;
    Ok(t!("Catalog updated ({date}).", date = catalog["updated"].as_str().unwrap_or("?")))
}

/// The catalog for the UI: each version marked installed or not; versions installed by hand
/// that are not in the catalog are listed too.
pub fn with_state(home: &Path) -> Value {
    let mut catalog = load(home);
    if let Some(components) = catalog["components"].as_array_mut() {
        for c in components {
            let id = c["id"].as_str().unwrap_or_default().to_string();
            let installed = versions(home, &id);
            let list = c["versions"].as_array_mut().map(std::mem::take).unwrap_or_default();
            let mut out: Vec<Value> = list
                .into_iter()
                .map(|mut v| {
                    let folder = v["folder"].as_str().unwrap_or_default();
                    v["installed"] = installed.iter().any(|i| i == folder).into();
                    v
                })
                .collect();
            for folder in &installed {
                if !out.iter().any(|v| v["folder"].as_str() == Some(folder)) {
                    out.push(serde_json::json!({ "version": folder, "folder": folder, "installed": true, "local": true }));
                }
            }
            c["versions"] = out.into();
        }
    }
    catalog
}

fn entry(home: &Path, id: &str, folder: &str) -> Result<Value, String> {
    load(home)["components"]
        .as_array()
        .and_then(|cs| cs.iter().find(|c| c["id"] == id))
        .and_then(|c| c["versions"].as_array())
        .and_then(|vs| vs.iter().find(|v| v["folder"] == folder))
        .cloned()
        .ok_or_else(|| t!("{folder} is not in the catalog.", folder = folder))
}

fn safe_folder(folder: &str) -> bool {
    !folder.is_empty() && !folder.contains(['/', '\\', ':']) && folder != "." && folder != ".."
}

/// Finds the folder inside the archive that holds the service's main file (at most two levels deep).
fn find_root(dir: &Path, service: &str) -> Option<PathBuf> {
    if dir.join(marker(service)).is_file() {
        return Some(dir.to_path_buf());
    }
    let subdirs: Vec<PathBuf> = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    subdirs.iter().find(|d| d.join(marker(service)).is_file()).cloned().or_else(|| {
        subdirs.iter().find_map(|d| {
            fs::read_dir(d).ok()?.flatten().map(|e| e.path()).find(|p| p.is_dir() && p.join(marker(service)).is_file())
        })
    })
}

/// Downloads, verifies, unpacks and moves it to bin/<id>/<folder>. A failed attempt leaves nothing behind.
pub fn install(home: &Path, id: &str, folder: &str) -> Result<String, String> {
    if !safe_folder(folder) {
        return Err(t!("Invalid folder name."));
    }
    let item = entry(home, id, folder)?;
    let dest = home.join("bin").join(id).join(folder);
    if dest.join(marker(id)).is_file() {
        return Ok(t!("{folder} is already installed.", folder = folder));
    }
    let url = item["url"].as_str().ok_or_else(|| t!("The catalog has no address for it."))?;
    let sha = item["sha256"].as_str().filter(|s| s.len() == 64).ok_or_else(|| t!("The catalog has no SHA-256 for it; not installed, for safety."))?;

    let work = home.join("temp").join(format!("install-{id}-{folder}"));
    let _ = fs::remove_dir_all(&work);
    io(fs::create_dir_all(&work), &work)?;
    let result = (|| {
        let zip = work.join("package.zip");
        // Apache Lounge may reject clients that are not browsers.
        let out = curl().args(["--user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Locarust"]).arg("--output").arg(&zip).arg(url).output().map_err(|e| format!("curl: {e}"))?;
        if !out.status.success() {
            return Err(t!("Could not download {url}: {error}", url = url, error = String::from_utf8_lossy(&out.stderr).trim()));
        }
        if sha256_of(&zip)? != sha.to_lowercase() {
            return Err(t!("The downloaded file does not match the catalog's checksum; not installed."));
        }
        let unpacked = work.join("unpacked");
        io(fs::create_dir_all(&unpacked), &unpacked)?;
        let tar = Command::new(system32("tar.exe")).arg("-x").arg("-f").arg(&zip).arg("-C").arg(&unpacked).output().map_err(|e| format!("tar.exe: {e}"))?;
        if !tar.status.success() {
            return Err(t!("Could not unpack the archive: {error}", error = String::from_utf8_lossy(&tar.stderr).trim()));
        }
        let root = find_root(&unpacked, id).ok_or_else(|| t!("{file} was not found in the archive.", file = marker(id)))?;
        io(fs::create_dir_all(dest.parent().unwrap_or(home)), &dest)?;
        io(fs::rename(&root, &dest), &dest)?;
        if id == "python" {
            enable_python_site(&dest);
        }
        Ok(t!("{id} {version} installed.", id = id, version = item["version"].as_str().unwrap_or(folder)))
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

/// Embedded Python ignores site-packages; enabling `import site` makes pip installable.
fn enable_python_site(dir: &Path) {
    if let Some(pth) = fs::read_dir(dir).ok().and_then(|d| {
        d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "pth"))
    }) {
        if let Ok(text) = fs::read_to_string(&pth) {
            let _ = fs::write(&pth, text.replace("#import site", "import site"));
        }
    }
}

/// Deletes an installed version. The caller refuses versions in use.
pub fn remove(home: &Path, id: &str, folder: &str) -> Result<String, String> {
    if !safe_folder(folder) || !versions(home, id).iter().any(|v| v == folder) {
        return Err(t!("{folder} is not installed.", folder = folder));
    }
    let dir = home.join("bin").join(id).join(folder);
    io(fs::remove_dir_all(&dir), &dir)?;
    Ok(t!("{folder} removed.", folder = folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalog_is_complete() {
        let c: Value = serde_json::from_str(EMBEDDED).unwrap();
        for comp in c["components"].as_array().unwrap() {
            let versions = comp["versions"].as_array().unwrap();
            assert_eq!(versions.iter().filter(|v| v["default"] == true).count(), 1, "{}", comp["id"]);
            for v in versions {
                assert_eq!(v["sha256"].as_str().unwrap().len(), 64, "{}", v["folder"]);
                assert!(v["url"].as_str().unwrap().starts_with("https://"), "{}", v["folder"]);
                assert!(safe_folder(v["folder"].as_str().unwrap()));
            }
        }
    }

    #[test]
    fn folder_names() {
        assert!(safe_folder("php-8.4.28-nts-Win32-vs17-x64"));
        for bad in ["", "..", "a/b", "a\\b", "C:x"] {
            assert!(!safe_folder(bad), "{bad}");
        }
    }
}
