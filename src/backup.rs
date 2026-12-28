//! Backups: project files + database in one zip, (see archive.rs).
//!
//! Project backup:   backups/<project>_<time>.zip  -> <project>/... + database.sql (if any)
//! Database backup:  backups/_databases_<time>.zip -> <db>.sql (one per database)

use crate::archive;
use crate::cache::Progress;
use crate::core::{io, valid_name, www_dir};
use crate::mysql::{db_name, Db};
use std::fs;
use std::path::{Path, PathBuf};

const DB_FILE: &str = "database.sql";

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

    progress(None, t!("Preparing the backup of {name}…", name = name));
    let mut names = vec![PathBuf::from(name)];
    if let Some(db) = db {
        let database = db_name(name);
        if db.databases()?.contains(&database) {
            progress(None, t!("Exporting the database {name}…", name = database));
            db.dump(&database, &scratch.0.join(DB_FILE))?;
            names.push(scratch.0.join(DB_FILE));
        }
    }
    // node_modules can be reinstalled and would make the backup many times larger.
    let excludes = ["-xr!node_modules".to_string()];
    archive::create(home, &out, &www, &names, &excludes, &scratch.0, &t!("Compressing {name}…", name = name), progress)?;
    Ok(out)
}

fn zip_dumps(home: &Path, out: &Path, dir: &Path) -> Result<(), String> {
    archive::create(home, out, dir, &[PathBuf::from("*.sql")], &[], dir, "", &|_, _| {})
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
    zip_dumps(home, &out, &scratch.0)?;
    Ok(out)
}

/// Backs up a single database (the safety net before deleting it).
pub fn backup_database(home: &Path, db: &Db, name: &str) -> Result<PathBuf, String> {
    let scratch = Scratch::new(home, "backup")?;
    db.dump(name, &scratch.0.join(format!("{name}.sql")))?;
    let out_dir = backups_dir(home);
    io(fs::create_dir_all(&out_dir), &out_dir)?;
    let out = out_dir.join(format!("_databases_{}.zip", crate::win::stamp()));
    zip_dumps(home, &out, &scratch.0)?;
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
    archive::extract(home, &file, &scratch.0)?;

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
        // Bytes that do not compress, enough of them for 7-Zip to report on the way.
        let mut seed = 1u64;
        let noise: Vec<u8> = std::iter::repeat_with(|| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .take(30 << 20)
        .collect();
        std::fs::write(dir.join("a.bin"), &noise).unwrap();
        std::fs::write(dir.join("ölçü.bin"), &noise).unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        let out = super::backup_project(&home, "site", None, &|pct, _| seen.borrow_mut().extend(pct)).unwrap();
        assert!(out.is_file());
        let seen = seen.into_inner();
        println!("{seen:?}");
        assert!(!seen.is_empty() && seen.windows(2).all(|w| w[0] < w[1]) && *seen.last().unwrap() <= 99, "{seen:?}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn any_file_name_survives_backup_and_restore() {
        let home = std::env::temp_dir().join(format!("lr-names-test-{}", std::process::id()));
        let site = home.join("www").join("site");
        // An invisible private-use character and CJK crashed tar.exe.
        let names = ["ölçü.txt", "Screenshot 4 \u{effa} Vegas.png", "\u{6587}\u{4ef6}/a.txt"];
        for name in names {
            let file = site.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, name).unwrap();
        }
        std::fs::create_dir_all(site.join("web/node_modules/x")).unwrap();
        // A junction back to the project itself: left out, not followed for ever.
        let junction = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(site.join("web").join("loop")).arg(&site).status().unwrap();
        assert!(junction.success());
        let modified = |p: &std::path::Path| p.metadata().unwrap().modified().unwrap();
        let before = modified(&site.join(names[0]));
        let out = super::backup_project(&home, "site", None, &|_, _| {}).unwrap();
        std::fs::remove_dir_all(&site).unwrap();
        super::restore(&home, out.file_name().unwrap().to_str().unwrap(), None).unwrap();
        for name in names {
            assert_eq!(std::fs::read_to_string(site.join(name)).unwrap(), name);
        }
        assert!(site.join("web").is_dir() && !site.join("web/node_modules").exists() && !site.join("web/loop").exists());
        // Times survive (to the two seconds a zip is sure to keep).
        let apart = before.duration_since(modified(&site.join(names[0]))).unwrap_or_default();
        assert!(apart.as_secs() <= 2, "{apart:?}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn backups_made_by_tar_keep_their_names() {
        let dir = std::env::temp_dir().join(format!("lr-oldzip-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::write(dir.join("in").join("ölçü.txt"), "x").unwrap();
        let tar = crate::update::system32("tar.exe");
        let made = std::process::Command::new(tar).args(["-a", "-c", "-f"]).arg(dir.join("old.zip")).arg("-C").arg(&dir).arg("in").status().unwrap();
        assert!(made.success());
        crate::archive::extract(&dir, &dir.join("old.zip"), &dir.join("out")).unwrap();
        assert!(dir.join("out").join("in").join("ölçü.txt").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
