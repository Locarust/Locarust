//! Component catalog and installer: each version is downloaded from its official address,
//! verified with SHA-256 and unpacked to bin/<service>/<folder>. The catalog is embedded;
//! "Refresh catalog" saves the GitHub copy to etc/catalog.json, which then wins.

use crate::core::{io, marker, version_key, versions, write};
use crate::update::{curl, system32};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const EMBEDDED: &str = include_str!("../catalog.json");
const REMOTE: &str = "https://raw.githubusercontent.com/Locarust/Locarust/main/catalog.json";

fn valid(catalog: &Value) -> bool {
    catalog["components"].as_array().is_some_and(|c| !c.is_empty())
}

/// The downloaded catalog wins, but components it does not know yet (added in a Locarust
/// update, such as the database managers) come from the embedded one.
pub fn load(home: &Path) -> Value {
    let embedded: Value = serde_json::from_str(EMBEDDED).expect("embedded catalog is broken");
    let Some(mut cached) = fs::read_to_string(home.join("etc/catalog.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(valid) else {
        return embedded;
    };
    for key in ["xdebug", "cloudflared"] {
        if cached[key].is_null() {
            cached[key] = embedded[key].clone();
        }
    }
    if let Some(list) = cached["components"].as_array_mut() {
        for c in embedded["components"].as_array().into_iter().flatten() {
            if !list.iter().any(|x| x["id"] == c["id"]) {
                list.push(c.clone());
            }
        }
    }
    cached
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
    catalog["updates"] = updates(home).into();
    catalog
}

/// "php-8.4.27-nts-Win32-vs17-x64" -> ("php-*-nts-Win32-vs17-x64", "8.4.27"): the build shape
/// (family and variant, e.g. thread-safe or not) and the version. "node-v22.1.0-win-x64" -> ("node-*-win-x64", "22.1.0").
fn split_folder(folder: &str) -> Option<(String, &str)> {
    let mut parts: Vec<&str> = folder.split('-').collect();
    let i = parts.iter().position(|p| p.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()))?;
    let version = parts[i].trim_start_matches('v');
    parts[i] = "*";
    Some((parts.join("-"), version))
}

fn line_of(version: &str) -> String {
    version.split('.').take(2).collect::<Vec<_>>().join(".")
}

/// Installed versions with a newer patch release of the same line in the catalog
/// (PHP 8.4.27 -> 8.4.28; never 8.4 -> 8.5, which can break projects).
pub fn updates(home: &Path) -> Vec<Value> {
    let catalog = load(home);
    let mut found = Vec::new();
    for c in catalog["components"].as_array().into_iter().flatten() {
        let id = c["id"].as_str().unwrap_or_default();
        let installed = versions(home, id);
        for folder in &installed {
            let Some((family, version)) = split_folder(folder) else { continue };
            let newest = c["versions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| Some((v["version"].as_str()?, v["folder"].as_str()?)))
                .filter(|(_, f)| split_folder(f).is_some_and(|(fam, ver)| fam == family && line_of(ver) == line_of(version)))
                .max_by_key(|(_, f)| version_key(f));
            if let Some((new_version, new_folder)) = newest {
                if version_key(new_folder) > version_key(folder) && !installed.iter().any(|i| i == new_folder) {
                    found.push(serde_json::json!({
                        "id": id,
                        "name": c["name"],
                        "from": version,
                        "to": new_version,
                        "folder": folder,
                        "newFolder": new_folder,
                    }));
                }
            }
        }
    }
    found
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

    // Kept in cache/ and checked against the catalog, so reinstalling never downloads twice.
    let zip = crate::cache::fetch(home, url, &format!("{id}-{}", crate::cache::file_name(url)), Some(sha), folder, &|_, _| {})?;
    let work = home.join("temp").join(format!("install-{id}-{folder}"));
    let _ = fs::remove_dir_all(&work);
    io(fs::create_dir_all(&work), &work)?;
    let result = (|| {
        let unpacked = work.join("unpacked");
        io(fs::create_dir_all(&unpacked), &unpacked)?;
        if url.ends_with(".php") {
            // A single-file program (Adminer): the file is the component.
            io(fs::copy(&zip, unpacked.join(marker(id))), &unpacked)?;
        } else {
            let tar = Command::new(system32("tar.exe")).arg("-x").arg("-f").arg(&zip).arg("-C").arg(&unpacked).output().map_err(|e| format!("tar.exe: {e}"))?;
            if !tar.status.success() {
                return Err(t!("Could not unpack the archive: {error}", error = String::from_utf8_lossy(&tar.stderr).trim()));
            }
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
    fn update_lines() {
        assert_eq!(split_folder("php-8.4.27-nts-Win32-vs17-x64"), Some(("php-*-nts-Win32-vs17-x64".into(), "8.4.27")));
        assert_eq!(split_folder("node-v22.1.0-win-x64"), Some(("node-*-win-x64".into(), "22.1.0")));
        // A thread-safe build is not "updated" to a non-thread-safe one.
        assert_ne!(split_folder("php-8.3.33-Win32-vs16-x64").unwrap().0, split_folder("php-8.3.37-nts-Win32-vs16-x64").unwrap().0);
        assert_eq!(line_of("8.4.27"), "8.4");
        assert!(version_key("php-8.4.28-nts") > version_key("php-8.4.27-nts"));
    }

    #[test]
    fn folder_names() {
        assert!(safe_folder("php-8.4.28-nts-Win32-vs17-x64"));
        for bad in ["", "..", "a/b", "a\\b", "C:x"] {
            assert!(!safe_folder(bad), "{bad}");
        }
    }
}
