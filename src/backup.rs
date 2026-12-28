//! Backups: project files + database in one zip, written with the tar.exe that ships with Windows 10+.
//!
//! Project backup:   backups/<project>_<time>.zip  -> <project>/... + database.sql (if any)
//! Database backup:  backups/_databases_<time>.zip -> <db>.sql (one per database)

use crate::cache::Progress;
use crate::core::{hidden, io, valid_name, www_dir};
use crate::mysql::{db_name, Db};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DB_FILE: &str = "database.sql";

fn tar() -> Command {
    // Git's GNU tar cannot write zip; pick Windows' own bsdtar explicitly.
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut cmd = Command::new(PathBuf::from(root).join("System32\\tar.exe"));
    hidden(&mut cmd);
    cmd
}

fn run(mut cmd: Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("tar.exe: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("tar.exe: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

pub fn backups_dir(home: &Path) -> PathBuf {
    home.join("backups")
}

/// A temporary folder deleted when the work ends (even on error).
struct Scratch(PathBuf);

impl Scratch {
    fn new(home: &Path, tag: &str) -> Result<Scratch, String> {
        let dir = home.join("temp").join(format!("{tag}-{}", crate::win::stamp()));
        io(fs::create_dir_all(&dir), &dir)?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Size of what goes into the zip (node_modules left out, like the archive).
fn tree_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path).into_iter().flatten().flatten().filter(|e| e.file_name() != "node_modules").map(|e| tree_size(&e.path())).sum()
}

/// Runs `tar -v` and reports the share of bytes it has reached: it names each file ("a <path>") on stderr.
// shortcut: moves per file, so one huge file holds the bar still; watch the zip's size if that matters.
fn run_counted(mut cmd: Command, root: &dyn Fn(&str) -> PathBuf, total: u64, label: &str, progress: Progress) -> Result<(), String> {
    let mut child = cmd.stderr(Stdio::piped()).spawn().map_err(|e| format!("tar.exe: {e}"))?;
    let (mut done, mut shown, mut errors) = (0u64, u64::MAX, String::new());
    for line in BufReader::new(child.stderr.take().expect("piped")).split(b'\n') {
        let line = String::from_utf8_lossy(&line.map_err(|e| e.to_string())?).trim_end().to_string();
        let Some(file) = line.strip_prefix("a ") else {
            errors.push_str(&line);
            errors.push('\n');
            continue;
        };
        done += fs::symlink_metadata(root(file).join(file)).ok().filter(|m| m.is_file()).map_or(0, |m| m.len());
        // 99 until tar has finished writing.
        let pct = (done * 100 / total.max(1)).min(99);
        if pct != shown {
            shown = pct;
            progress(Some(pct), label.to_string());
        }
    }
    if child.wait().map_err(|e| e.to_string())?.success() {
        Ok(())
    } else {
        Err(format!("tar.exe: {}", errors.trim()))
    }
}

/// Backs up the project folder and (when the server runs and it exists) the database of the same name.
pub fn backup_project(home: &Path, name: &str, db: Option<&Db>, progress: Progress) -> Result<PathBuf, String> {
    let www = www_dir(home);
    if !valid_name(name) || !www.join(name).is_dir() {
        return Err(t!("Project {name} was not found.", name = name));
    }
    let out_dir = backups_dir(home);
    io(fs::create_dir_all(&out_dir), &out_dir)?;
    let out = out_dir.join(format!("{name}_{}.zip", crate::win::stamp()));
    let scratch = Scratch::new(home, "backup")?;

    let mut cmd = tar();
    // node_modules can be reinstalled and would make the backup many times larger.
    cmd.args(["-a", "-c", "-v", "-f"]).arg(&out).args(["--exclude", "node_modules", "-C"]).arg(&www).arg(name);
    progress(None, t!("Preparing the backup of {name}…", name = name));
    let mut total = tree_size(&www.join(name));
    if let Some(db) = db {
        let database = db_name(name);
        if db.databases()?.contains(&database) {
            progress(None, t!("Exporting the database {name}…", name = database));
            db.dump(&database, &scratch.0.join(DB_FILE))?;
            total += tree_size(&scratch.0.join(DB_FILE));
            cmd.arg("-C").arg(&scratch.0).arg(DB_FILE);
        }
    }
    // database.sql lives in the scratch folder, the project under www: tar names both relative to their -C.
    let root = |file: &str| if file == DB_FILE { scratch.0.clone() } else { www.clone() };
    if let Err(e) = run_counted(cmd, &root, total, &t!("Compressing {name}…", name = name), progress) {
        let _ = fs::remove_file(&out);
        return Err(e);
    }
    Ok(out)
}

/// Puts every non-system database into one zip, one .sql file each.
pub fn backup_databases(home: &Path, db: &Db) -> Result<PathBuf, String> {
    let names = db.databases()?;
    if names.is_empty() {
        return Err(t!("There is no database to back up."));
    }
    let scratch = Scratch::new(home, "backup")?;
    for name in &names {
        db.dump(name, &scratch.0.join(format!("{name}.sql")))?;
    }
    let out_dir = backups_dir(home);
    io(fs::create_dir_all(&out_dir), &out_dir)?;
    let out = out_dir.join(format!("_databases_{}.zip", crate::win::stamp()));
    let mut cmd = tar();
    cmd.args(["-a", "-c", "-f"]).arg(&out).arg("-C").arg(&scratch.0).arg(".");
    run(cmd)?;
    Ok(out)
}

/// Backs up a single database (the safety net before deleting it).
pub fn backup_database(home: &Path, db: &Db, name: &str) -> Result<PathBuf, String> {
    let scratch = Scratch::new(home, "backup")?;
    db.dump(name, &scratch.0.join(format!("{name}.sql")))?;
    let out_dir = backups_dir(home);
    io(fs::create_dir_all(&out_dir), &out_dir)?;
    let out = out_dir.join(format!("_databases_{}.zip", crate::win::stamp()));
    let mut cmd = tar();
    cmd.args(["-a", "-c", "-f"]).arg(&out).arg("-C").arg(&scratch.0).arg(".");
    run(cmd)?;
    Ok(out)
}

/// Zips in the backup folder, newest first.
pub fn list(home: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(backups_dir(home))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".zip"))
        .collect();
    // The timestamp ends the name, so reverse alphabetical = newest to oldest (per project).
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// Never overwrites anything: stops if the project folder or database already exists.
/// From a full database backup it restores the missing databases and skips existing ones.
pub fn restore(home: &Path, zip: &str, db: Option<&Db>) -> Result<String, String> {
    let file = backups_dir(home).join(zip);
    if zip.contains(['/', '\\']) || !file.is_file() {
        return Err(t!("{file} was not found.", file = zip));
    }
    let scratch = Scratch::new(home, "restore")?;
    let mut cmd = tar();
    cmd.arg("-x").arg("-f").arg(&file).arg("-C").arg(&scratch.0);
    run(cmd)?;

    let mut sql: Vec<PathBuf> = Vec::new();
    let mut project = None;
    for entry in io(fs::read_dir(&scratch.0), &scratch.0)?.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && valid_name(&name) {
            project = Some(name);
        } else if name.ends_with(".sql") {
            sql.push(path);
        }
    }

    let existing = match (&db, sql.is_empty()) {
        (_, true) => Vec::new(),
        (Some(db), false) => db.databases()?,
        (None, false) => return Err(t!("The backup contains a database; start MySQL first.")),
    };
    let mut skipped = Vec::new();
    let mut imports = Vec::new();
    for file in sql {
        let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let target = match &project {
            Some(p) if stem == "database" => db_name(p),
            _ => stem,
        };
        if existing.contains(&target) {
            skipped.push(target);
        } else {
            imports.push(file);
        }
    }
    if let Some(p) = &project {
        let dest = www_dir(home).join(p);
        if dest.exists() {
            return Err(t!("{path} already exists and was not overwritten. Move or delete it first.", path = dest.display()));
        }
        if !skipped.is_empty() {
            return Err(t!("Database {names} already exists and was not overwritten.", names = skipped.join(", ")));
        }
        io(fs::rename(scratch.0.join(p), &dest), &dest)?;
    }
    if let Some(db) = db {
        for file in &imports {
            db.import(file)?;
        }
    }
    let mut msg = t!("{file} restored.", file = zip);
    if !skipped.is_empty() {
        msg.push(' ');
        msg.push_str(&t!("Skipped because they already exist: {names}", names = skipped.join(", ")));
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    #[test]
    fn project_backup_reports_percent() {
        let home = std::env::temp_dir().join(format!("lr-backup-test-{}", std::process::id()));
        let dir = home.join("www").join("site").join("alt klasör");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin"), vec![1u8; 3000]).unwrap();
        std::fs::write(dir.join("ölçü.bin"), vec![2u8; 1000]).unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        let out = super::backup_project(&home, "site", None, &|pct, _| seen.borrow_mut().extend(pct)).unwrap();
        assert!(out.is_file());
        let seen = seen.into_inner();
        println!("{seen:?}");
        assert!(seen.len() >= 2 && seen.windows(2).all(|w| w[0] <= w[1]) && *seen.last().unwrap() >= 75, "{seen:?}");
        std::fs::remove_dir_all(home).unwrap();
    }
}
