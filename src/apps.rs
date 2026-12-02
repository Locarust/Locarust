//! Apps: ready-made web applications (WordPress, Joomla, MediaWiki, phpMyAdmin, Adminer...)
//! installed in one go, Softaculous style. apps.json lists them with official download addresses
//! and SHA-256 checksums; the GitHub copy wins after "Refresh catalog". Each app gets its own
//! project, database and administrator account, and the user receives the credentials at the end.

use crate::cache::{self, Progress};
use crate::core::*;
use crate::mysql::{db_name, Db};
use crate::quickapp::{php_cli, run};
use crate::update::{curl, system32};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const EMBEDDED: &str = include_str!("../apps.json");
const REMOTE: &str = "https://raw.githubusercontent.com/Megabre/Locarust/main/apps.json";

/// The embedded list merged with the one downloaded by "Refresh catalog": an app missing from
/// one side is kept, and of the same app the newer version wins. (An old downloaded copy must
/// not hide apps added in a Locarust update.)
pub fn load(home: &Path) -> Value {
    let mut list: Value = serde_json::from_str(EMBEDDED).expect("embedded apps.json is broken");
    let saved = fs::read_to_string(home.join("etc/apps.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let (Some(apps), Some(saved)) = (list["apps"].as_array_mut(), saved.as_ref().and_then(|v| v["apps"].as_array())) else {
        return list;
    };
    for app in saved {
        let version = |a: &Value| version_key(a["version"].as_str().unwrap_or_default());
        match apps.iter_mut().find(|a| a["id"] == app["id"]) {
            Some(own) if version(app) > version(own) => *own = app.clone(),
            Some(_) => {}
            None => apps.push(app.clone()),
        }
    }
    list
}

/// Downloads the current apps.json from GitHub; keeps the old one if the new one is broken.
pub fn refresh(home: &Path) -> Result<(), String> {
    let out = curl().arg(REMOTE).output().map_err(|e| format!("curl: {e}"))?;
    let list: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    if !out.status.success() || !list["apps"].as_array().is_some_and(|a| !a.is_empty()) {
        return Err(t!("The downloaded catalog is invalid; the old one was kept."));
    }
    write(&home.join("etc/apps.json"), &format!("{list:#}\n"))
}

/// The list for the UI, descriptions in `lang` (English when missing).
pub fn list(home: &Path, lang: &str) -> Value {
    let catalog = load(home);
    let apps: Vec<Value> = catalog["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let description = a["description"][lang].as_str().or(a["description"]["en"].as_str()).unwrap_or_default();
            json!({
                "id": a["id"], "name": a["name"], "category": a["category"], "version": a["version"],
                "db": a["db"], "home": a["home"], "description": description,
                "admin": a["installer"].as_str().is_some_and(|i| matches!(i, "wordpress" | "joomla" | "mediawiki")),
            })
        })
        .collect();
    json!(apps)
}

/// What the user filled in on the install form.
pub struct Request {
    pub app: String,
    pub name: String,
    pub title: String,
    pub user: String,
    pub email: String,
    pub password: String,
    /// "" = pick the best installed version for the app.
    pub php: String,
}

/// A password for a local site: 16 letters and digits from the OS-seeded hasher keys.
pub fn random_password() -> String {
    use std::hash::{BuildHasher, Hasher};
    const CHARS: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut out = String::new();
    while out.len() < 16 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_usize(out.len());
        let mut n = h.finish();
        for _ in 0..8 {
            out.push(CHARS[(n % CHARS.len() as u64) as usize] as char);
            n /= CHARS.len() as u64;
        }
    }
    out.truncate(16);
    out
}

/// The PHP version for the app: the chosen one if it fits, otherwise the newest installed that fits.
fn pick_php(home: &Path, app: &Value, chosen: &str) -> Result<String, String> {
    let line = |v: &str| version_key(v).into_iter().take(2).collect::<Vec<_>>();
    let min = app["php_min"].as_str().map(line);
    let max = app["php_max"].as_str().map(line);
    let fits = |folder: &String| {
        let v = line(folder);
        min.as_ref().is_none_or(|m| v >= *m) && max.as_ref().is_none_or(|m| v <= *m)
    };
    let installed = versions(home, "php");
    if let Some(v) = installed.iter().find(|v| *v == chosen && fits(v)) {
        return Ok(v.clone());
    }
    installed.into_iter().find(fits).ok_or_else(|| {
        let range = match (app["php_min"].as_str(), app["php_max"].as_str()) {
            (Some(a), Some(b)) => format!("{a} – {b}"),
            (Some(a), None) => format!("≥ {a}"),
            (None, Some(b)) => format!("≤ {b}"),
            _ => String::new(),
        };
        t!("{app} needs PHP {range}; install a matching version in the Components tab.", app = app["name"].as_str().unwrap_or_default(), range = range)
    })
}

fn php_script(home: &Path, settings: &Settings, php: &str, dir: &Path, script: &str, args: &[&str], what: &str, progress: Progress) -> Result<(), String> {
    let file = home.join("temp").join(format!("locarust-{what}.php"));
    write(&file, script)?;
    let mut cmd = php_cli(home, settings, php)?;
    cmd.current_dir(dir).arg(&file).args(args);
    let result = run(home, cmd, what, progress);
    let _ = fs::remove_file(&file);
    result
}

const WP_INSTALL: &str = r#"<?php
// Locarust: runs WordPress' own installer from the command line.
[, $dir, $url, $title, $user, $pass, $email] = $argv;
$host = parse_url($url, PHP_URL_HOST);
$_SERVER += ['HTTP_HOST' => $host, 'SERVER_NAME' => $host, 'REQUEST_URI' => '/', 'SERVER_PROTOCOL' => 'HTTP/1.1', 'REQUEST_METHOD' => 'GET'];
define('WP_INSTALLING', true);
require $dir . '/wp-load.php';
require_once ABSPATH . 'wp-admin/includes/upgrade.php';
$result = wp_install($title, $user, $email, true, '', wp_slash($pass));
if (is_wp_error($result) || empty($result['user_id'])) { fwrite(STDERR, "WordPress install failed\n"); exit(1); }
update_option('siteurl', rtrim($url, '/'));
update_option('home', rtrim($url, '/'));
fwrite(STDERR, "WordPress installed\n");
"#;

/// Installs the app as a new project. Returns the credentials to show (and saves them in locarust.txt).
pub fn install(home: &Path, req: &Request, settings: &Settings, db: Option<&Db>, progress: Progress) -> Result<Value, String> {
    let catalog = load(home);
    let app = catalog["apps"].as_array().into_iter().flatten().find(|a| a["id"] == req.app.as_str()).cloned().ok_or_else(|| t!("Unknown template."))?;
    if !valid_name(&req.name) {
        return Err(t!("A project name may only contain lowercase letters (a-z), digits and hyphens."));
    }
    let dir = home.join("www").join(&req.name);
    if dir.exists() {
        return Err(t!("{path} already exists.", path = dir.display()));
    }
    let needs_db = app["db"].as_bool() == Some(true);
    let wants_admin = matches!(app["installer"].as_str(), Some("wordpress" | "joomla" | "mediawiki"));
    if needs_db && db.is_none() {
        return Err(t!("{name} needs a database; start the services first.", name = app["name"].as_str().unwrap_or_default()));
    }
    if wants_admin && (req.user.trim().is_empty() || req.password.len() < 12 || !req.email.contains('@')) {
        return Err(t!("Enter an administrator name, an email address and a password of at least 12 characters."));
    }
    // The values go to command lines and config files: no quotes or control characters.
    if [&req.title, &req.user, &req.email, &req.password].iter().any(|v| v.chars().any(|c| c.is_control() || "\"'`\\".contains(c))) {
        return Err(t!("Quotes and backslashes are not allowed in these fields."));
    }
    let php = pick_php(home, &app, &req.php)?;
    let mut settings = settings.clone();
    if php != settings.php {
        settings.project_php.insert(req.name.clone(), php.clone());
    }
    let url = app["url"].as_str().unwrap_or_default();
    let sha = app["sha256"].as_str().filter(|s| s.len() == 64).ok_or_else(|| t!("The catalog has no SHA-256 for it; not installed, for safety."))?;
    let label = app["name"].as_str().unwrap_or_default();
    let file = cache::fetch(home, url, &format!("app-{}-{}", req.app, cache::file_name(url)), Some(sha), label, progress)?;

    let result = (|| {
        let database = db_name(&req.name);
        if let (true, Some(db)) = (needs_db, db) {
            progress(None, t!("Creating the database…"));
            db.create(&database)?;
        }
        progress(None, t!("Unpacking…"));
        unpack(home, &file, app["root"].as_str().unwrap_or_default(), &dir, progress)?;
        let port = settings.db_port;
        let site = settings.url(&req.name);
        let installer = app["installer"].as_str().unwrap_or_default();
        progress(None, t!("Installing {app}…", app = label));
        match installer {
            "wordpress" => {
                crate::quickapp::wp_config(&dir, &req.name, port)?;
                php_script(home, &settings, &php, &dir, WP_INSTALL, &[&dir.to_string_lossy(), &site, &req.title, &req.user, &req.password, &req.email], "wordpress-install", progress)?;
            }
            "joomla" => {
                let mut cmd = php_cli(home, &settings, &php)?;
                cmd.current_dir(&dir).arg("installation/joomla.php").arg("install").args([
                    format!("--site-name={}", req.title),
                    format!("--admin-user={}", req.user),
                    format!("--admin-username={}", req.user),
                    format!("--admin-password={}", req.password),
                    format!("--admin-email={}", req.email),
                    "--db-type=mysqli".into(),
                    format!("--db-host=127.0.0.1:{port}"),
                    "--db-user=root".into(),
                    "--db-pass=".into(),
                    format!("--db-name={database}"),
                    "--db-prefix=jos_".into(),
                    "--db-encryption=0".into(),
                    "--no-interaction".into(),
                ]);
                run(home, cmd, "joomla install", progress)?;
            }
            "mediawiki" => {
                let mut cmd = php_cli(home, &settings, &php)?;
                cmd.current_dir(&dir).arg("maintenance/run.php").arg("install").args([
                    "--dbtype", "mysql", "--dbserver", &format!("127.0.0.1:{port}"), "--dbname", &database,
                    "--dbuser", "root", "--dbpass", "", "--server", site.trim_end_matches('/'), "--scriptpath", "",
                    "--lang", "en", "--pass", &req.password, &req.title, &req.user,
                ]);
                run(home, cmd, "mediawiki install", progress)?;
            }
            "phpmyadmin" => write_pma_config(&dir, port)?,
            // Installed in the browser by its own setup wizard; the database is ready for it.
            "web" => {}
            "adminer" => {
                // Signs in by itself: the login form is answered on the first visit.
                write(
                    &dir.join("index.php"),
                    &format!(
                        "<?php\n// Written by Locarust: Adminer signed in to Locarust's MySQL as root.\n\
                         if (!isset($_GET['username']) && empty($_POST)) {{\n\
                         \x20   $_POST['auth'] = ['driver' => 'server', 'server' => '127.0.0.1:{port}', 'username' => 'root', 'password' => '', 'db' => ''];\n}}\n\
                         function adminer_object() {{\n\
                         \x20   class LocarustAdminer extends Adminer\\Adminer {{\n\
                         \x20       function login($login, $password) {{ return true; }}\n\
                         \x20   }}\n\
                         \x20   return new LocarustAdminer;\n}}\n\
                         include __DIR__ . '/adminer.php';\n"
                    ),
                )?;
            }
            _ => return Err(t!("Unknown template.")),
        }
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }

    progress(Some(100), t!("Finishing…"));
    write_project_info(home, &req.name, &settings, needs_db)?;
    let site = settings.url(&req.name);
    let admin = format!("{}{}", site.trim_end_matches('/'), app["admin"].as_str().unwrap_or("/"));
    let mut creds = json!({
        "app": label, "version": app["version"], "project": req.name, "php": php,
        "url": site, "adminUrl": admin,
        "dbHost": format!("127.0.0.1:{}", settings.db_port), "dbUser": "root", "dbPassword": "",
        "dbName": if needs_db { db_name(&req.name) } else { String::new() },
        "dbPort": settings.db_port,
        "wizard": app["installer"] == "web",
    });
    if wants_admin {
        creds["user"] = req.user.clone().into();
        creds["password"] = req.password.clone().into();
        creds["email"] = req.email.clone().into();
        // locarust.txt is denied by the web server and kept out of git.
        let info = dir.join("locarust.txt");
        let old = fs::read_to_string(&info).unwrap_or_default();
        write(&info, &format!("{old}Admin    : {admin}\r\n  User    : {}\r\n  Password: {}\r\n  Email   : {}\r\n", req.user, req.password, req.email))?;
    }
    Ok(creds)
}

/// Extracts the archive and moves its `root` folder (or everything when empty) to `dest`.
/// A single .php file (Adminer) is copied as adminer.php.
/// phpMyAdmin's config: signs in to Locarust's MySQL as root (no password, local only).
fn write_pma_config(dir: &Path, port: u16) -> Result<(), String> {
    io(fs::create_dir_all(dir.join("tmp")), dir)?;
    let secret: String = (0..2).map(|_| random_password()).collect();
    write(
        &dir.join("config.inc.php"),
        &format!(
            "<?php\n// Written by Locarust: signs in to Locarust's MySQL as root (no password).\n\
             $cfg['blowfish_secret'] = '{secret}';\n$i = 1;\n\
             $cfg['Servers'][$i]['auth_type'] = 'config';\n$cfg['Servers'][$i]['host'] = '127.0.0.1';\n\
             $cfg['Servers'][$i]['port'] = '{port}';\n$cfg['Servers'][$i]['user'] = 'root';\n\
             $cfg['Servers'][$i]['password'] = '';\n$cfg['Servers'][$i]['AllowNoPassword'] = true;\n\
             $cfg['TempDir'] = __DIR__ . '/tmp';\n$cfg['VersionCheck'] = false;\n"
        ),
    )
}

/// The built-in phpMyAdmin served at http://localhost/phpmyadmin (not a project).
pub fn pma_dir(home: &Path) -> PathBuf {
    home.join("apps/phpmyadmin")
}

/// Downloads the built-in phpMyAdmin once (the catalog's verified copy).
pub fn ensure_pma(home: &Path, port: u16, progress: Progress) -> Result<PathBuf, String> {
    let dir = pma_dir(home);
    if !dir.join("index.php").is_file() {
        let app = load(home)["apps"].as_array().into_iter().flatten().find(|a| a["id"] == "phpmyadmin").cloned().ok_or_else(|| t!("Unknown template."))?;
        let url = app["url"].as_str().unwrap_or_default();
        let sha = app["sha256"].as_str().filter(|s| s.len() == 64).ok_or_else(|| t!("The catalog has no SHA-256 for it; not installed, for safety."))?;
        let file = cache::fetch(home, url, &format!("app-phpmyadmin-{}", cache::file_name(url)), Some(sha), "phpMyAdmin", progress)?;
        let _ = fs::remove_dir_all(&dir);
        io(fs::create_dir_all(home.join("apps")), &home.join("apps"))?;
        unpack(home, &file, app["root"].as_str().unwrap_or_default(), &dir, progress)?;
    }
    sync_pma_config(home, port)?;
    Ok(dir)
}

/// Keeps the built-in phpMyAdmin pointed at the current MySQL port (called on every start).
pub fn sync_pma_config(home: &Path, port: u16) -> Result<(), String> {
    let dir = pma_dir(home);
    if !dir.join("index.php").is_file() {
        return Ok(());
    }
    let current = fs::read_to_string(dir.join("config.inc.php")).unwrap_or_default();
    if current.contains(&format!("['port'] = '{port}';")) { Ok(()) } else { write_pma_config(&dir, port) }
}

fn unpack(home: &Path, file: &Path, root: &str, dest: &Path, progress: Progress) -> Result<(), String> {
    if file.extension().is_some_and(|x| x == "php") {
        io(fs::create_dir_all(dest), dest)?;
        return io(fs::copy(file, dest.join("adminer.php")), dest).map(|_| ());
    }
    let work = home.join("temp").join(format!("app-{}", dest.file_name().unwrap_or_default().to_string_lossy()));
    let _ = fs::remove_dir_all(&work);
    io(fs::create_dir_all(&work), &work)?;
    let mut tar = Command::new(system32("tar.exe"));
    tar.arg("-x").arg("-f").arg(file).arg("-C").arg(&work);
    let result = run(home, tar, "tar", progress).and_then(|_| {
        let from = if root.is_empty() { work.clone() } else { work.join(root) };
        io(fs::rename(&from, dest), dest)
    });
    let _ = fs::remove_dir_all(&work);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    const TLD: &str = "slw";

    #[test]
    fn old_saved_catalog_does_not_hide_new_apps() {
        let home = std::env::temp_dir().join(format!("locarust-apps-{}", std::process::id()));
        fs::create_dir_all(home.join("etc")).unwrap();
        fs::write(home.join("etc/apps.json"), r#"{"apps":[{"id":"wordpress","version":"1.0"},{"id":"extra","version":"1.0"}]}"#).unwrap();
        let list = load(&home);
        let ids: Vec<&str> = list["apps"].as_array().unwrap().iter().filter_map(|a| a["id"].as_str()).collect();
        fs::remove_dir_all(&home).unwrap();
        assert!(ids.contains(&"cpalius") && ids.contains(&"extra"));
        let wp = list["apps"].as_array().unwrap().iter().find(|a| a["id"] == "wordpress").unwrap();
        assert_ne!(wp["version"], "1.0");
    }

    #[test]
    fn embedded_list_is_complete() {
        let list: Value = serde_json::from_str(EMBEDDED).unwrap();
        for a in list["apps"].as_array().unwrap() {
            assert_eq!(a["sha256"].as_str().unwrap().len(), 64, "{}", a["id"]);
            assert!(a["url"].as_str().unwrap().starts_with("https://"));
            assert!(a["description"]["en"].is_string());
        }
    }

    #[test]
    fn passwords() {
        let (a, b) = (random_password(), random_password());
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
    }

    fn http_get(port: u16, host: &str) -> String {
        use std::io::{Read, Write};
        let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(c, "GET / HTTP/1.0
Host: {host}

").unwrap();
        let mut body = String::new();
        let _ = c.read_to_string(&mut body);
        body
    }

    /// The test's own stack picks up the new project the way the app does after an install.
    fn stack_reload(home: &Path, s: &Settings) {
        let nginx = home.join("bin/nginx").join(&s.nginx);
        let _ = crate::core::write_web_conf(home, s);
        let _ = Command::new(nginx.join("nginx.exe")).current_dir(home).args(["-p", &format!("{}/", slash(home)), "-c", "etc/nginx/nginx.conf", "-s", "reload"]).status();
        std::thread::sleep(std::time::Duration::from_millis(800));
    }

    /// Needs internet + real PHP/MySQL: `cargo test apps -- --ignored --test-threads=1`
    #[test]
    #[ignore]
    fn install_every_app() {
        let home = home();
        let mut s = Settings::load(&home);
        s.port = 18086;
        s.php_port = 19100;
        s.db_port = 13306;
        let stack = Stack::start(&home, &s).unwrap();
        let db = stack.db.clone();
        let mut failures = Vec::new();
        for id in ["wordpress", "joomla", "mediawiki", "phpmyadmin", "adminer", "cpalius", "drupal", "phpbb", "mybb"] {
            let req = Request {
                app: id.into(),
                name: format!("app-{id}-{}", std::process::id()),
                title: "Test".into(),
                user: "admin".into(),
                email: "admin@example.com".into(),
                password: random_password(),
                php: String::new(),
            };
            let result = install(&home, &req, &s, db.as_ref(), &|_, _| {}).and_then(|_| {
                // The new site must answer: 200 or a redirect (installers send / to a login page).
                stack_reload(&home, &s);
                let head = http_get(s.port, &format!("{}.{TLD}", req.name));
                let code: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
                if (200..400).contains(&code) { Ok(()) } else { Err(format!("HTTP {code}: {}", head.lines().next().unwrap_or_default())) }
            });
            let _ = fs::remove_dir_all(home.join("www").join(&req.name));
            if let Some(db) = &db {
                let _ = db.query(&format!("DROP DATABASE IF EXISTS `{}`", db_name(&req.name)));
            }
            if let Err(e) = result {
                failures.push(format!("{id}: {e}"));
            }
        }
        drop(stack);
        assert!(failures.is_empty(), "{failures:#?}");
    }
}
