//! Hosting package: one zip to upload to a hosting account by hand (cPanel, Plesk…).
//!
//! packages/<project>_<time>_hosting.zip -> <project>/ (files) + database.sql + README.txt
//!
//! The database goes through a temporary copy: local addresses (name.test, with or without the
//! port, http and https, WordPress's siteurl/home) become the live address there, serialized PHP
//! values included, and the copy is dropped. The local database is never changed. The dump has
//! no CREATE DATABASE/USE, DEFINER clauses or MySQL-8-only collations, so it imports into any
//! hosting database. `.env`, `.git`, `node_modules` and locarust.txt stay out.

use crate::core::*;
use crate::mysql::Db;
use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

pub fn packages_dir(home: &Path) -> PathBuf {
    home.join("packages")
}

/// https://example.com or http://example.com/shop: no spaces, quotes or anything after a path.
pub fn valid_live_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else { return false };
    let host = rest.split('/').next().unwrap_or_default();
    url.len() <= 200
        && host.contains('.')
        && !host.starts_with('.')
        && url.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~/:".contains(&b))
        && !rest.contains("//")
}

/// The local addresses a project is reached at, longest first.
fn local_addresses(settings: &Settings, name: &str) -> Vec<String> {
    let host = format!("{name}.{}", tld());
    let mut list = vec![format!("http://{host}"), format!("https://{host}")];
    if settings.port != 80 {
        list.push(format!("http://{host}:{}", settings.port));
    }
    if settings.https_port != 443 {
        list.push(format!("https://{host}:{}", settings.https_port));
    }
    list.sort_by_key(|a| std::cmp::Reverse(a.len()));
    list
}

/// Removes `DEFINER=`user`@`host` ` (shared hosting refuses it) and maps MySQL 8's 0900
/// collations to ones MariaDB and MySQL 5.7 know. Data rows (INSERT) are left as they are.
fn fix_line(line: &str) -> String {
    if line.starts_with("INSERT ") || !(line.contains("DEFINER=") || line.contains("_0900_")) {
        return line.to_string();
    }
    let mut out = line.to_string();
    while let Some(at) = out.find("DEFINER=`") {
        // DEFINER=`user`@`host` plus the space after it.
        let rest = &out[at + 8..];
        let mut end = None;
        let mut ticks = 0;
        for (i, c) in rest.char_indices() {
            if c == '`' {
                ticks += 1;
                if ticks == 4 {
                    end = Some(at + 8 + i + 1);
                    break;
                }
            }
        }
        let Some(mut end) = end else { break };
        if out[end..].starts_with(' ') {
            end += 1;
        }
        out.replace_range(at..end, "");
    }
    for (from, to) in [
        ("utf8mb4_0900_ai_ci", "utf8mb4_unicode_ci"),
        ("utf8mb4_0900_as_ci", "utf8mb4_unicode_ci"),
        ("utf8mb4_0900_as_cs", "utf8mb4_bin"),
        ("utf8mb4_0900_bin", "utf8mb4_bin"),
    ] {
        out = out.replace(from, to);
    }
    out
}

fn fix_dump(src: &Path, dest: &Path) -> Result<(), String> {
    let input = BufReader::new(io(fs::File::open(src), src)?);
    let mut output = BufWriter::new(io(fs::File::create(dest), dest)?);
    for line in input.split(b'\n') {
        let line = io(line, src)?;
        // Data can hold any bytes; only statement lines (valid UTF-8) are edited.
        match std::str::from_utf8(&line) {
            Ok(text) => io(output.write_all(fix_line(text).as_bytes()), dest)?,
            Err(_) => io(output.write_all(&line), dest)?,
        }
        io(output.write_all(b"\n"), dest)?;
    }
    io(output.flush(), dest)
}

/// Drops the temporary database even when the work fails half way.
struct TempDb<'a>(&'a Db, String);

impl Drop for TempDb<'_> {
    fn drop(&mut self) {
        let _ = self.0.query(&format!("DROP DATABASE IF EXISTS `{}`", self.1));
    }
}

/// Builds the package; returns the zip and a one-line summary.
pub fn build(home: &Path, settings: &Settings, name: &str, live_url: &str, db: Option<&Db>, progress: crate::cache::Progress) -> Result<(PathBuf, String), String> {
    let dir = home.join("www").join(name);
    if !valid_name(name) || !dir.is_dir() {
        return Err(t!("Unknown project."));
    }
    let live = live_url.trim().trim_end_matches('/').to_string();
    if !valid_live_url(&live) {
        return Err(t!("Enter the live address, e.g. https://example.com"));
    }
    let work = home.join("temp").join(format!("package-{name}-{}", crate::win::stamp()));
    io(fs::create_dir_all(&work), &work)?;
    let result = build_in(home, settings, name, &live, db, &work, progress);
    let _ = fs::remove_dir_all(&work);
    result
}

fn build_in(home: &Path, settings: &Settings, name: &str, live: &str, db: Option<&Db>, work: &Path, progress: crate::cache::Progress) -> Result<(PathBuf, String), String> {
    let dir = home.join("www").join(name);
    let mut readme_db = t!("No database: the project has none, or MySQL/MariaDB is not running.");
    let mut has_db = false;

    // The project's database: the one its .env / wp-config.php names, else the one named after it.
    let database = match crate::doctor::configured_db(&dir) {
        Some((database, host, _)) if matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1" | "") => Some(database),
        _ => Some(crate::mysql::db_name(name)),
    };
    if let (Some(db), Some(database)) = (db, database) {
        let exists = db.databases()?.iter().any(|d| d.eq_ignore_ascii_case(&database));
        if exists && database.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) {
            progress(None, t!("Exporting the database…"));
            let src = work.join("source.sql");
            db.dump_tables(&database, &src)?;
            let temp = TempDb(db, format!("lrpkg_{}", crate::mysql::db_name(name)));
            db.query(&format!("DROP DATABASE IF EXISTS `{}`", temp.1))?;
            db.create(&temp.1)?;
            db.import_into(&temp.1, &src)?;
            progress(None, t!("Changing the addresses to {url}…", url = live));
            let php = settings.php_for(name);
            let prefix = if dir.join("wp-config.php").is_file() { crate::import::wp_prefix(&dir) } else { String::new() };
            let summary = crate::import::replace_addresses(home, &home.join("bin/php").join(php), db, &temp.1, &prefix, &local_addresses(settings, name), live, work)?;
            let changed = summary.split_whitespace().next().unwrap_or("0").to_string();
            let replaced = temp.0;
            let raw = work.join("replaced.sql");
            replaced.dump_tables(&temp.1, &raw)?;
            drop(temp);
            fix_dump(&raw, &work.join("database.sql"))?;
            readme_db = t!("database.sql: the {database} database; {count} values changed to {url}.", database = database, count = changed, url = live);
            has_db = true;
        }
    }

    progress(None, t!("Checking file and table names…"));
    let tables = crate::doctor::local_tables(&dir, db);
    let case = crate::casecheck::scan(&dir, &docroot(&dir), &tables);

    let wordpress = dir.join("wp-config.php").is_file();
    let laravel = dir.join("artisan").is_file();
    let mut readme = vec![
        t!("Locarust hosting package: {name}", name = name),
        t!("Made: {date}", date = crate::win::stamp()),
        t!("Live address: {url}", url = live),
        String::new(),
        t!("Contents"),
        t!("- {name}/: the project's files (without .env, .git and node_modules).", name = name),
        format!("- {readme_db}"),
        String::new(),
        t!("Steps"),
        t!("1. Upload the contents of the {name} folder to the site's web root (public_html, httpdocs, www…).", name = name),
    ];
    if has_db {
        readme.push(t!("2. In the hosting panel create a database and a user; import database.sql into it (phpMyAdmin → Import)."));
    }
    if wordpress {
        readme.push(t!("3. In wp-config.php set DB_NAME, DB_USER, DB_PASSWORD and DB_HOST to the hosting's database."));
    } else if laravel {
        readme.push(t!("3. Create .env from .env.example: APP_URL={url}, APP_ENV=production, APP_DEBUG=false and the hosting's DB_* values; then run php artisan key:generate (or copy APP_KEY from your local .env).", url = live));
    } else if has_db {
        readme.push(t!("3. Put the hosting's database name, user and password in the project's configuration file."));
    }
    readme.push(String::new());
    readme.push(t!("Linux check (letter case)"));
    if case.is_empty() {
        readme.push(t!("No differences found."));
    } else {
        for f in &case {
            readme.push(if f.table {
                t!("- {file}: table {reference} is {actual} in the database.", file = f.file, reference = f.reference, actual = f.actual)
            } else {
                t!("- {file}: {reference} is {actual} on disk.", file = f.file, reference = f.reference, actual = f.actual)
            });
        }
    }
    write(&work.join("README.txt"), &(readme.join("\r\n") + "\r\n"))?;

    progress(None, t!("Packing the files…"));
    let out_dir = packages_dir(home);
    io(fs::create_dir_all(&out_dir), &out_dir)?;
    let out = out_dir.join(format!("{name}_{}_hosting.zip", crate::win::stamp()));
    let mut tar = std::process::Command::new(crate::update::system32("tar.exe"));
    hidden(&mut tar);
    tar.args(["-a", "-c", "-f"]).arg(&out);
    // node_modules and .git at any depth; .env and locarust.txt only at the top.
    tar.args(["--exclude", "node_modules", "--exclude", ".git"]);
    for skip in [".env", "locarust.txt"] {
        tar.args(["--exclude", &format!("{name}/{skip}")]);
    }
    tar.arg("-C").arg(home.join("www")).arg(name).arg("-C").arg(work).arg("README.txt");
    if has_db {
        tar.arg("database.sql");
    }
    let done = tar.output().map_err(|e| format!("tar.exe: {e}"))?;
    if !done.status.success() {
        let _ = fs::remove_file(&out);
        return Err(format!("tar.exe: {}", String::from_utf8_lossy(&done.stderr).trim()));
    }
    let summary = if case.is_empty() {
        t!("Hosting package ready: {file}", file = out.file_name().unwrap_or_default().to_string_lossy())
    } else {
        t!("Hosting package ready: {file}. The Linux check found {count} letter-case differences (see README.txt).", file = out.file_name().unwrap_or_default().to_string_lossy(), count = case.len())
    };
    Ok((out, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_the_dump_portable() {
        assert_eq!(fix_line("/*!50013 DEFINER=`root`@`localhost` SQL SECURITY DEFINER */"), "/*!50013 SQL SECURITY DEFINER */");
        assert_eq!(fix_line("CREATE DEFINER=`root`@`localhost` PROCEDURE `p`()"), "CREATE PROCEDURE `p`()");
        assert_eq!(fix_line("/*!50017 DEFINER=`root`@`%`*/ /*!50003 TRIGGER t"), "/*!50017 */ /*!50003 TRIGGER t");
        assert_eq!(fix_line(") ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;"), ") ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;");
        let data = "INSERT INTO `t` VALUES ('DEFINER=`a`@`b` utf8mb4_0900_ai_ci');";
        assert_eq!(fix_line(data), data);
    }

    #[test]
    fn checks_the_live_address() {
        assert!(valid_live_url("https://example.com"));
        assert!(valid_live_url("http://shop.example.com.tr/store"));
        assert!(!valid_live_url("example.com"));
        assert!(!valid_live_url("https://localhost"));
        assert!(!valid_live_url("https://ex ample.com"));
        assert!(!valid_live_url("https://example.com/'x"));
        assert!(!valid_live_url("https://.com"));
    }
}
