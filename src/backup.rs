//! Yedekler: proje dosyaları + veritabanı tek zip'te. Zip için Windows 10+ ile gelen tar.exe kullanılır.
//!
//! Proje yedeği:  backups/<proje>_<zaman>.zip  -> <proje>/... + database.sql (varsa)
//! Tam DB yedeği: backups/_databases_<zaman>.zip -> <db>.sql (her veritabanı ayrı)

use crate::core::{hidden, io, valid_name};
use crate::mysql::{db_name, Db};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DB_FILE: &str = "database.sql";

fn tar() -> Command {
    // Git'in GNU tar'ı zip yazamaz; Windows'un kendi bsdtar'ı açıkça seçilir.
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

/// İş bitince (hata olsa da) silinen geçici klasör.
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

/// Projenin klasörünü ve (sunucu çalışıyorsa ve varsa) aynı adlı veritabanını yedekler.
pub fn backup_project(home: &Path, name: &str, db: Option<&Db>) -> Result<PathBuf, String> {
    let www = home.join("www");
    if !valid_name(name) || !www.join(name).is_dir() {
        return Err(format!("{name} projesi bulunamadı."));
    }
    let out_dir = backups_dir(home);
    io(fs::create_dir_all(&out_dir), &out_dir)?;
    let out = out_dir.join(format!("{name}_{}.zip", crate::win::stamp()));
    let scratch = Scratch::new(home, "backup")?;

    let mut cmd = tar();
    // node_modules yeniden kurulabilir ve yedeği onlarca kat büyütür.
    cmd.args(["-a", "-c", "-f"]).arg(&out).args(["--exclude", "node_modules", "-C"]).arg(&www).arg(name);
    if let Some(db) = db {
        let database = db_name(name);
        if db.databases()?.contains(&database) {
            db.dump(&database, &scratch.0.join(DB_FILE))?;
            cmd.arg("-C").arg(&scratch.0).arg(DB_FILE);
        }
    }
    if let Err(e) = run(cmd) {
        let _ = fs::remove_file(&out);
        return Err(e);
    }
    Ok(out)
}

/// Sistem dışındaki tüm veritabanlarını, her biri ayrı .sql olacak şekilde tek zip'e alır.
pub fn backup_databases(home: &Path, db: &Db) -> Result<PathBuf, String> {
    let names = db.databases()?;
    if names.is_empty() {
        return Err("Yedeklenecek veritabanı yok.".into());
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

/// Tek bir veritabanını <ad>_<zaman>.zip olarak yedekler (silme öncesi güvenlik ağı).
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

/// Yedek klasöründeki zip'ler, en yeni en üstte.
pub fn list(home: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(backups_dir(home))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".zip"))
        .collect();
    // Zaman damgası adın sonunda olduğu için ters alfabetik = yeniden eskiye (proje içinde).
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// Hiçbir şeyin üzerine yazmaz: proje klasörü ya da veritabanı zaten varsa durur.
/// Tam DB yedeğinde var olmayan veritabanlarını geri yükler, var olanları atlar.
pub fn restore(home: &Path, zip: &str, db: Option<&Db>) -> Result<String, String> {
    let file = backups_dir(home).join(zip);
    if zip.contains(['/', '\\']) || !file.is_file() {
        return Err(format!("{zip} bulunamadı."));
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
        (None, false) => return Err("Yedekte veritabanı var; önce MySQL'i başlatın.".into()),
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
        let dest = home.join("www").join(p);
        if dest.exists() {
            return Err(format!("{} zaten var; üzerine yazılmadı. Önce taşıyın veya silin.", dest.display()));
        }
        if !skipped.is_empty() {
            return Err(format!("{} veritabanı zaten var; üzerine yazılmadı.", skipped.join(", ")));
        }
        io(fs::rename(scratch.0.join(p), &dest), &dest)?;
    }
    if let Some(db) = db {
        for file in &imports {
            db.import(file)?;
        }
    }
    let mut msg = format!("{zip} geri yüklendi.");
    if !skipped.is_empty() {
        msg.push_str(&format!(" Zaten var olduğu için atlananlar: {}", skipped.join(", ")));
    }
    Ok(msg)
}
