//! Project doctor: finds the usual reasons a project does not open (missing hosts entry, wrong
//! PHP version, no vendor or node_modules, no .env or APP_KEY, missing database, wrong DB port,
//! dev server down) and says how to fix each one. Fixes are one click in the UI.

use crate::core::*;
use crate::mysql::Db;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

/// A version as (major, minor, patch); missing parts are 0.
fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.parse::<u32>().ok());
    let major = parts.next()??;
    let minor = parts.next().flatten().unwrap_or(0);
    let patch = parts.next().flatten().unwrap_or(0);
    Some((major, minor, patch))
}

/// One Composer constraint (`^8.2`, `>=7.4`, `~8.1`, `8.2.*`, `<8.0`) against a version.
fn satisfies_one(c: &str, v: (u32, u32, u32)) -> bool {
    let c = c.trim();
    let (op, rest) = ["^", "~", ">=", "<=", ">", "<", "==", "="]
        .iter()
        .find_map(|op| c.strip_prefix(op).map(|r| (*op, r)))
        .unwrap_or(("", c));
    if op.is_empty() && rest.contains('*') {
        let fixed: Vec<&str> = rest.split('.').take_while(|p| *p != "*").collect();
        let Some(want) = parse_version(&fixed.join(".")) else { return true };
        return match fixed.len() {
            1 => v.0 == want.0,
            _ => (v.0, v.1) == (want.0, want.1),
        };
    }
    let Some(w) = parse_version(rest) else { return true };
    match op {
        "^" => v.0 == w.0 && v >= w,
        "~" => v.0 == w.0 && v >= w && (rest.matches('.').count() < 2 || v.1 == w.1),
        ">=" => v >= w,
        ">" => v > w,
        "<=" => v <= w,
        "<" => v < w,
        _ => (v.0, v.1) == (w.0, w.1) && (rest.matches('.').count() < 2 || v.2 == w.2),
    }
}

/// A full constraint: alternatives split by `|`/`||`, each a list of constraints that all hold.
pub fn php_satisfies(constraint: &str, version: &str) -> bool {
    let Some(v) = parse_version(version) else { return true };
    constraint
        .split('|')
        .map(str::trim)
        .filter(|alt| !alt.is_empty())
        .any(|alt| alt.split([' ', ',']).filter(|c| !c.is_empty()).all(|c| satisfies_one(c, v)))
}

/// "php-8.5.10-nts-Win32-vs17-x64" -> "8.5.10"
fn php_version(folder: &str) -> String {
    folder.split('-').find(|p| p.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(folder).to_string()
}

/// `KEY=value` from a .env file (quotes removed); None when the key is absent.
fn env_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
        .last()
        .map(|v| v.trim().trim_matches(['"', '\'']).to_string())
}

/// `define( 'DB_NAME', 'x' );` from wp-config.php.
fn wp_define(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("'{key}'")).or_else(|| text.find(&format!("\"{key}\"")))?;
    let rest = &text[at + key.len() + 2..];
    let rest = rest.trim_start().strip_prefix(',')?.trim_start();
    let quote = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    Some(rest[1..].split(quote).next()?.to_string())
}

fn safe_db(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn local_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "")
}

/// The MySQL database the project's .env (DB_CONNECTION mysql/mariadb) or wp-config.php names:
/// (database, host, port).
pub fn configured_db(dir: &Path) -> Option<(String, String, Option<String>)> {
    if let Ok(text) = fs::read_to_string(dir.join(".env")) {
        let conn = env_value(&text, "DB_CONNECTION").unwrap_or_default();
        if !matches!(conn.as_str(), "mysql" | "mariadb") {
            return None;
        }
        let database = env_value(&text, "DB_DATABASE")?;
        return Some((database, env_value(&text, "DB_HOST").unwrap_or_default(), env_value(&text, "DB_PORT")));
    }
    let text = fs::read_to_string(dir.join("wp-config.php")).ok()?;
    let database = wp_define(&text, "DB_NAME")?;
    let host = wp_define(&text, "DB_HOST").unwrap_or_default();
    Some(match host.split_once(':') {
        Some((h, p)) => (database, h.to_string(), Some(p.to_string())),
        None => (database, host, None),
    })
}

/// Tables of the project's local database (empty when there is none or the server is off).
pub fn local_tables(dir: &Path, db: Option<&Db>) -> Vec<String> {
    let (Some(db), Some((database, host, _))) = (db, configured_db(dir)) else { return Vec::new() };
    if !local_host(&host) || !safe_db(&database) {
        return Vec::new();
    }
    db.query(&format!("SHOW TABLES FROM `{database}`"))
        .map(|out| out.lines().map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

/// Linux check: references whose letter case differs from the disk or the database.
pub fn linux_check(home: &Path, name: &str, db: Option<&Db>) -> Result<Vec<Value>, String> {
    let dir = home.join("www").join(name);
    if !valid_name(name) || !dir.is_dir() {
        return Err(t!("Unknown project."));
    }
    let tables = local_tables(&dir, db);
    let found = crate::casecheck::scan(&dir, &docroot(&dir), &tables);
    Ok(found
        .into_iter()
        .map(|f| {
            let text = if f.table {
                t!("{file}: table \"{reference}\" is \"{actual}\" in the database; on Linux table names are case-sensitive.", file = f.file, reference = f.reference, actual = f.actual)
            } else {
                t!("{file}: \"{reference}\" is \"{actual}\" on disk; a Linux server would not find it.", file = f.file, reference = f.reference, actual = f.actual)
            };
            json!({ "text": text })
        })
        .collect())
}

/// What the doctor knows about the running state.
pub struct Context<'a> {
    pub db: Option<&'a Db>,
    pub databases: Vec<String>,
    pub dev_running: bool,
    pub dev_command: Option<String>,
}

/// Problems with the project, each with a fix the UI can run:
/// `action` (hosts, env, db:<name>, dbport, php:<folder>, dev) or `command` (opens a console).
pub fn check(home: &Path, settings: &Settings, name: &str, ctx: &Context) -> Vec<Value> {
    let dir = home.join("www").join(name);
    let mut out = Vec::new();
    let mut add = |text: String, fix: Value| {
        let mut item = json!({ "text": text });
        if let Some(obj) = fix.as_object() {
            for (k, v) in obj {
                item[k] = v.clone();
            }
        }
        out.push(item);
    };

    if !host_registered(name) {
        add(t!("{host} is not in the hosts file, so the browser cannot find it.", host = format!("{name}.{}", tld())),
            json!({ "action": "hosts", "label": t!("Add to hosts") }));
    }

    let composer: Value = fs::read_to_string(dir.join("composer.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    if let Some(constraint) = composer["require"]["php"].as_str() {
        let current = settings.php_for(name);
        let version = php_version(current);
        if !current.is_empty() && !php_satisfies(constraint, &version) {
            let mut fitting: Vec<String> = versions(home, "php").into_iter().filter(|f| php_satisfies(constraint, &php_version(f))).collect();
            fitting.sort_by_key(|f| parse_version(&php_version(f)));
            match fitting.last() {
                Some(folder) => add(
                    t!("The project needs PHP {constraint}; it runs on {version}.", constraint = constraint, version = version),
                    json!({ "action": format!("php:{folder}"), "label": t!("Switch to PHP {version}", version = php_version(folder)) }),
                ),
                None => add(
                    t!("The project needs PHP {constraint}; it runs on {version}. Install a matching version under Components.", constraint = constraint, version = version),
                    Value::Null,
                ),
            }
        }
    }
    if !composer.is_null() && !dir.join("vendor").is_dir() {
        add(t!("Composer packages are not installed (no vendor folder)."), json!({ "command": "composer install", "label": t!("Run composer install") }));
    }

    let package: Value = fs::read_to_string(dir.join("package.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let has_deps = ["dependencies", "devDependencies"].iter().any(|k| package[k].as_object().is_some_and(|o| !o.is_empty()));
    if has_deps && !dir.join("node_modules").is_dir() {
        add(t!("npm packages are not installed (no node_modules folder)."), json!({ "command": "npm install", "label": t!("Run npm install") }));
    }

    // Laravel and other .env apps.
    let env_path = dir.join(".env");
    let env = fs::read_to_string(&env_path).ok();
    if dir.join("artisan").is_file() {
        match &env {
            None if dir.join(".env.example").is_file() => {
                add(t!("There is no .env file."), json!({ "action": "env", "label": t!("Create from .env.example") }));
            }
            Some(text) if env_value(text, "APP_KEY").is_some_and(|k| k.is_empty()) && dir.join("vendor").is_dir() => {
                add(t!("APP_KEY is empty in .env."), json!({ "command": "php artisan key:generate", "label": t!("Generate the key") }));
            }
            _ => {}
        }
    }
    let db_wanted = configured_db(&dir);
    if let Some((database, _, port)) = db_wanted.filter(|(_, host, _)| local_host(host)) {
        let wrong_port = port.as_deref().is_some_and(|p| p != settings.db_port.to_string());
        if wrong_port && env.is_some() {
            add(t!("DB_PORT in .env is {port}, but the database runs on {db_port}.", port = port.unwrap_or_default(), db_port = settings.db_port),
                json!({ "action": "dbport", "label": t!("Set DB_PORT to {port}", port = settings.db_port) }));
        } else if wrong_port {
            add(t!("DB_HOST in wp-config.php points to port {port}, but the database runs on {db_port}.", port = port.unwrap_or_default(), db_port = settings.db_port), Value::Null);
        }
        if ctx.db.is_some() && safe_db(&database) && !ctx.databases.iter().any(|d| d.eq_ignore_ascii_case(&database)) {
            add(t!("Database {name} does not exist.", name = database),
                json!({ "action": format!("db:{database}"), "label": t!("Create it") }));
        }
    }

    if let Some(port) = settings.proxy.get(name) {
        if !port_busy(*port) {
            match (&ctx.dev_command, ctx.dev_running) {
                (Some(_), false) => add(t!("Nothing answers on port {port}; the dev server is not running.", port = port),
                    json!({ "action": "dev", "label": t!("Start the dev server") })),
                _ => add(t!("Nothing answers on port {port} (Proxy).", port = port), Value::Null),
            }
        }
    }
    out
}

/// Fixes that run here (the rest reuse existing commands from the UI).
pub fn fix(home: &Path, settings: &Settings, name: &str, action: &str, db: Option<&Db>) -> Result<String, String> {
    let dir = home.join("www").join(name);
    if !valid_name(name) || !dir.is_dir() {
        return Err(t!("Unknown project."));
    }
    match action {
        "env" => {
            let env = dir.join(".env");
            if env.exists() {
                return Ok(t!("The .env file already exists."));
            }
            io(fs::copy(dir.join(".env.example"), &env), &env)?;
            if let Some(db) = db {
                crate::quickapp::env_set(
                    &env,
                    &[
                        ("DB_CONNECTION", "mysql".into()),
                        ("DB_HOST", "127.0.0.1".into()),
                        ("DB_PORT", db.port.to_string()),
                        ("DB_DATABASE", crate::mysql::db_name(name)),
                        ("DB_USERNAME", "root".into()),
                        ("DB_PASSWORD", db.password.clone()),
                    ],
                )?;
            }
            Ok(t!(".env created from .env.example."))
        }
        "dbport" => {
            let env = dir.join(".env");
            if !env.is_file() {
                return Err(t!("There is no .env file."));
            }
            crate::quickapp::env_set(&env, &[("DB_PORT", settings.db_port.to_string())])?;
            Ok(t!("DB_PORT set to {port}.", port = settings.db_port))
        }
        _ => match action.strip_prefix("db:") {
            Some(database) if safe_db(database) => {
                let db = db.ok_or_else(|| t!("Start the services for database tasks (MySQL/MariaDB must be on)."))?;
                db.create(database)?;
                Ok(t!("Database {name} created.", name = database))
            }
            _ => Err(t!("Unknown target.")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_composer_php_constraints() {
        assert!(php_satisfies("^8.2", "8.5.10"));
        assert!(!php_satisfies("^8.2", "8.1.30"));
        assert!(!php_satisfies("^7.4", "8.3.0"));
        assert!(php_satisfies("^7.4|^8.0", "8.3.0"));
        assert!(php_satisfies("^7.4 || ^8.0", "7.4.33"));
        assert!(php_satisfies(">=7.2 <8.0", "7.4.0"));
        assert!(!php_satisfies(">=7.2 <8.0", "8.0.0"));
        assert!(php_satisfies(">=8.1", "8.5.0"));
        assert!(php_satisfies("~8.1.0", "8.1.9"));
        assert!(!php_satisfies("~8.1.0", "8.2.0"));
        assert!(php_satisfies("~8.1", "8.4.0"));
        assert!(php_satisfies("8.2.*", "8.2.4"));
        assert!(!php_satisfies("8.2.*", "8.3.0"));
        assert!(php_satisfies("*", "8.3.0"));
    }

    #[test]
    fn reads_env_and_wp_config() {
        let env = "APP_KEY=\nDB_CONNECTION=mysql\n# DB_DATABASE=old\nDB_DATABASE=\"shop\"\nDB_PORT=3306\n";
        assert_eq!(env_value(env, "APP_KEY").as_deref(), Some(""));
        assert_eq!(env_value(env, "DB_DATABASE").as_deref(), Some("shop"));
        assert_eq!(env_value(env, "DB_HOST"), None);
        let wp = "define( 'DB_NAME', 'wp_site' );\ndefine('DB_HOST', \"localhost:3306\");";
        assert_eq!(wp_define(wp, "DB_NAME").as_deref(), Some("wp_site"));
        assert_eq!(wp_define(wp, "DB_HOST").as_deref(), Some("localhost:3306"));
    }
}
