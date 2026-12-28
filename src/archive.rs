//! Zip files of backups and hosting packages, written and read in the process. Windows' tar.exe
//! crashes on a file name outside the system code page (an invisible character in a screenshot's name).

use crate::cache::Progress;
use crate::core::io;
use crate::win::{dos_time, from_dos_time, oem_text};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

/// One entry: the file or folder on disk and its name in the zip (with `/`).
pub struct Item {
    path: PathBuf,
    name: String,
}

/// Adds `path` (a folder with everything under it) as `name`. `skip` gets the entry's name.
/// Links and junctions are left out: what they point to is not the folder's own content.
pub fn collect(path: &Path, name: &str, skip: &dyn Fn(&str) -> bool, out: &mut Vec<Item>) -> Result<(), String> {
    let meta = io(fs::symlink_metadata(path), path)?;
    if meta.file_type().is_symlink() || skip(name) {
        return Ok(());
    }
    out.push(Item { path: path.to_path_buf(), name: name.to_string() });
    if meta.is_dir() {
        for entry in io(fs::read_dir(path), path)? {
            let entry = io(entry, path)?;
            collect(&entry.path(), &format!("{name}/{}", entry.file_name().to_string_lossy()), skip, out)?;
        }
    }
    Ok(())
}

/// Writes the zip, reporting the share of bytes packed. Nothing is left behind when it fails.
pub fn create(out: &Path, items: &[Item], label: &str, progress: Progress) -> Result<(), String> {
    let result = write_zip(out, items, label, progress);
    if result.is_err() {
        let _ = fs::remove_file(out);
    }
    result
}

fn write_zip(out: &Path, items: &[Item], label: &str, progress: Progress) -> Result<(), String> {
    let total: u64 = items.iter().filter_map(|i| fs::metadata(&i.path).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
    let mut zip = ZipWriter::new(io(fs::File::create(out), out)?);
    let (mut done, mut shown, mut buffer) = (0u64, u64::MAX, vec![0u8; 1 << 16]);
    for item in items {
        let failed = |e: &dyn std::fmt::Display| format!("{}: {e}", item.path.display());
        let meta = io(fs::metadata(&item.path), &item.path)?;
        let mut options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(meta.len() >= u32::MAX as u64);
        let [year, month, day, hour, minute, second] = dos_time(&meta);
        if let Ok(time) = DateTime::from_date_and_time(year, month as u8, day as u8, hour as u8, minute as u8, second as u8) {
            options = options.last_modified_time(time);
        }
        if meta.is_dir() {
            zip.add_directory(item.name.as_str(), options).map_err(|e| failed(&e))?;
            continue;
        }
        zip.start_file(item.name.as_str(), options).map_err(|e| failed(&e))?;
        let mut file = io(fs::File::open(&item.path), &item.path)?;
        loop {
            let n = io(file.read(&mut buffer), &item.path)?;
            if n == 0 {
                break;
            }
            zip.write_all(&buffer[..n]).map_err(|e| failed(&e))?;
            done += n as u64;
            // 99 until the zip is closed.
            let pct = (done * 100 / total.max(1)).min(99);
            if pct != shown {
                shown = pct;
                progress(Some(pct), label.to_string());
            }
        }
    }
    zip.finish().map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(())
}

/// The entry's place under `dest`, or None for a name that would leave it.
fn inside(dest: &Path, name: &str) -> Option<PathBuf> {
    let mut path = dest.to_path_buf();
    for part in name.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." || part.contains(':') {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// Unpacks into `dest`. Backups made by tar.exe (0.12.1 and older) hold names in the OEM code page.
pub fn extract(file: &Path, dest: &Path) -> Result<(), String> {
    let failed = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    let mut zip = ZipArchive::new(io(fs::File::open(file), file)?).map_err(|e| failed(&e))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| failed(&e))?;
        if entry.is_symlink() {
            continue;
        }
        let name = match std::str::from_utf8(entry.name_raw()) {
            Ok(text) => text.to_string(),
            Err(_) => oem_text(entry.name_raw()),
        };
        let path = inside(dest, &name).ok_or_else(|| failed(&name))?;
        if entry.is_dir() {
            io(fs::create_dir_all(&path), &path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            io(fs::create_dir_all(parent), parent)?;
        }
        let mut out = io(fs::File::create(&path), &path)?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("{}: {e}", path.display()))?;
        let time = entry.last_modified().and_then(|t| from_dos_time([t.year(), t.month().into(), t.day().into(), t.hour().into(), t.minute().into(), t.second().into()]));
        if let Some(time) = time {
            let _ = out.set_modified(time);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_stay_inside_the_target() {
        let dest = std::path::Path::new("x");
        assert_eq!(super::inside(dest, "./a/b.txt"), Some(dest.join("a").join("b.txt")));
        for bad in ["../a", "a/../../b", "C:/a", "a\\..\\b"] {
            assert_eq!(super::inside(dest, bad), None, "{bad}");
        }
    }
}
