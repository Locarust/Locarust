//! Zip files of backups and hosting packages, made with 7-Zip (vendor/7zip, LGPL), which is built
//! into Locarust and written to bin/7zip. Windows' tar.exe crashes on a file name outside the
//! system code page (an invisible character in a screenshot's name).

use crate::cache::Progress;
use crate::core::{hidden, io, write};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const EXE: &[u8] = include_bytes!("../vendor/7zip/7za.exe");
const LICENSE: &str = include_str!("../vendor/7zip/License.txt");

fn seven_zip(home: &Path) -> Result<Command, String> {
    let dir = home.join("bin").join("7zip");
    let exe = dir.join("7za.exe");
    // A new Locarust with a newer 7-Zip replaces the old copy.
    if fs::read(&exe).ok().as_deref() != Some(EXE) {
        io(fs::create_dir_all(&dir), &dir)?;
        io(fs::write(&exe, EXE), &exe)?;
        write(&dir.join("License.txt"), LICENSE)?;
    }
    let mut cmd = Command::new(exe);
    // -sccUTF-8: what it prints; -bse2: errors on stderr.
    cmd.args(["-y", "-bso0", "-bse2", "-sccUTF-8"]);
    hidden(&mut cmd);
    Ok(cmd)
}

/// Links and junctions under `dir`, as paths relative to `root`: what they point to is not the
/// folder's own content, and one that points upwards would never end.
fn links(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_symlink() {
            out.extend(path.strip_prefix(root).ok().map(|p| p.to_string_lossy().into_owned()));
        } else if kind.is_dir() && entry.file_name() != "node_modules" {
            links(root, &path, out);
        }
    }
}

/// 7-Zip redraws its progress line with \r or backspaces: " 45% 12 + site\index.php".
fn percent(part: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(part.split(|b| *b == b'%').next().filter(|head| head.len() < part.len())?).ok()?;
    text.trim().parse().ok()
}

/// Packs `names` (relative to `root`, or full paths, which are stored by file name alone) into `out`,
/// reporting the share done. `excludes` are 7-Zip switches; `scratch` holds the list of links.
/// Nothing is left behind when it fails.
#[allow(clippy::too_many_arguments)]
pub fn create(home: &Path, out: &Path, root: &Path, names: &[PathBuf], excludes: &[String], scratch: &Path, label: &str, progress: Progress) -> Result<(), String> {
    let mut skipped = Vec::new();
    for name in names.iter().filter(|n| n.is_relative()) {
        links(root, &root.join(name), &mut skipped);
    }
    let list = scratch.join("links.txt");
    write(&list, &skipped.join("\r\n"))?;
    let _ = fs::remove_file(out);
    let mut cmd = seven_zip(home)?;
    // -mcu: names stored as UTF-8; -ssw: files open in another program are read too.
    cmd.args(["a", "-tzip", "-mcu=on", "-ssw", "-bsp1", "-scsUTF-8"]).args(excludes);
    if !skipped.is_empty() {
        cmd.arg(format!("-x@{}", list.display()));
    }
    cmd.arg("--").arg(out).args(names).current_dir(root).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("7-Zip: {e}"))?;
    // Read on the side: a full stderr pipe would stop 7-Zip.
    let mut stderr = child.stderr.take().expect("piped");
    let errors = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).trim().to_string()
    });
    let mut shown = 0;
    let mut stdout = BufReader::new(child.stdout.take().expect("piped"));
    let mut part = Vec::new();
    loop {
        let chunk = stdout.fill_buf().map_err(|e| e.to_string())?;
        if chunk.is_empty() {
            break;
        }
        for &byte in chunk {
            if byte != b'\r' && byte != 8 {
                part.push(byte);
                continue;
            }
            // 99 until 7-Zip has finished.
            if let Some(pct) = percent(&part).map(|p| p.min(99)).filter(|p| *p > shown) {
                shown = pct;
                progress(Some(pct), label.to_string());
            }
            part.clear();
        }
        let read = chunk.len();
        stdout.consume(read);
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    // Exit code 1 is a warning (a file could not be read): an incomplete backup is not kept.
    let _ = fs::remove_file(out);
    Err(format!("7-Zip ({status}): {errors}"))
}

/// Unpacks into `dest`. Also reads backups made by tar.exe (0.12.1 and older).
pub fn extract(home: &Path, file: &Path, dest: &Path) -> Result<(), String> {
    let mut to = std::ffi::OsString::from("-o");
    to.push(dest);
    // tar.exe wrote names in the OEM code page (857 on a Turkish Windows) without saying so.
    let code_page = format!("-mcp={}", unsafe { windows_sys::Win32::Globalization::GetOEMCP() });
    let out = seven_zip(home)?.args(["x", "-bsp0", &code_page]).arg(to).arg("--").arg(file).output().map_err(|e| format!("7-Zip: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("7-Zip ({}): {}", out.status, String::from_utf8_lossy(&out.stderr).trim()))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_progress_line() {
        assert_eq!(super::percent(b" 45% 12 + site\\a%b.txt"), Some(45));
        assert_eq!(super::percent(b"  0%"), Some(0));
        assert_eq!(super::percent(b"  M Scan  "), None);
        assert_eq!(super::percent(b"site\\100.txt"), None);
    }
}
