//! UI-independent core: versions, settings, projects, hosts and services.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use crate::mysql::{self, Db};
use crate::win::Job;

/// Domain suffixes a user can pick; projects open at <name>.<suffix>.
pub const TLDS: &[&str] = &["slw", "test", "local"];
static TLD_INDEX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The domain suffix in use (set from Settings when they are loaded or saved).
pub fn tld() -> &'static str {
    TLDS[TLD_INDEX.load(std::sync::atomic::Ordering::Relaxed)]
}

pub fn set_tld(suffix: &str) {
    let index = TLDS.iter().position(|t| *t == suffix).unwrap_or(0);
    TLD_INDEX.store(index, std::sync::atomic::Ordering::Relaxed);
}

/// The folder chosen for the projects (set from Settings when they are loaded or saved).
static WWW: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

pub fn set_www(path: &str) {
    *WWW.write().unwrap_or_else(|e| e.into_inner()) = (!path.is_empty()).then(|| PathBuf::from(path));
}

/// The folder that holds the projects: the chosen one, otherwise <home>\www.
pub fn www_dir(home: impl AsRef<Path>) -> PathBuf {
    WWW.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| home.as_ref().join("www"))
}

/// A projects folder the user may choose: a Windows drive or a folder on one, not containing or inside
/// Locarust's own folder (its bin, etc, data... would turn into "projects"), and safe inside the
/// quoted paths of nginx.conf / httpd.conf.
pub fn valid_www(home: &Path, path: &str) -> bool {
    let norm = |p: &str| p.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (p, h) = (norm(path), norm(&home.to_string_lossy()));
    let b = p.as_bytes();
    path.len() > 2 // a bare "D:" means the current folder on D:, not its root
        && b.len() >= 2
        && b.len() <= 240
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && !b.iter().any(|c| *c < 32 || b"\"'<>|?*;{}$%^`".contains(c))
        && (b.len() == 2
            || b[2] == b'\\' && p[3..].split('\\').all(|part| !part.is_empty() && part != "." && part != ".." && !part.ends_with(' ')))
        && h != p
        && !h.starts_with(&format!("{p}\\"))
        && (!p.starts_with(&format!("{h}\\")) || p == format!("{h}\\www"))
}

/// "blog.slw": a project label plus one of our suffixes.
pub fn valid_domain(domain: &str) -> bool {
    domain.split_once('.').is_some_and(|(name, suffix)| valid_name(name) && TLDS.contains(&suffix))
}
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
// The pools start at the php_port setting (9100 by default, clear of Laragon/XAMPP on 9000).
// On Windows php-cgi serves one request at a time; several run so an app calling itself cannot deadlock.
pub const PHP_WORKERS: u16 = 4;

/// Each PHP version is its own pool: pool 0 is 9100-9103, pool 1 is 9104-9107...
pub(crate) fn pool_ports(base: u16, index: usize) -> std::ops::Range<u16> {
    let start = base + index as u16 * PHP_WORKERS;
    start..start + PHP_WORKERS
}
const PHP_EXTENSIONS: &[&str] = &[
    "curl", "fileinfo", "gd", "intl", "mbstring", "exif", "mysqli", "openssl", "pdo_mysql",
    "pdo_pgsql", "pdo_sqlite", "pgsql", "sodium", "sqlite3", "zip", "opcache",
];

/// Portable root folder: LOCARUST_HOME, otherwise the exe's folder.
pub fn home() -> PathBuf {
    std::env::var_os("LOCARUST_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Forward slashes, because nginx and php.ini may treat backslashes as escapes.
pub(crate) fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

pub(crate) fn io<T>(r: std::io::Result<T>, what: &Path) -> Result<T, String> {
    r.map_err(|e| format!("{}: {e}", what.display()))
}

pub(crate) fn write(path: &Path, content: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        io(fs::create_dir_all(dir), dir)?;
    }
    io(fs::write(path, content), path)
}

// ---------- versions ----------

/// Compares the numbers as numbers, so "8.5.10" > "8.5.9".
pub(crate) fn version_key(name: &str) -> Vec<u32> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect()
}

fn exe_name(service: &str) -> &'static str {
    match service {
        "nginx" => "nginx.exe",
        "apache" => "bin/httpd.exe",
        "mysql" => "bin/mysqld.exe",
        "postgresql" => "bin/postgres.exe",
        "redis" => "redis-server.exe",
        "memcached" => "bin/memcached.exe",
        "mailpit" => "mailpit.exe",
        "nodejs" => "node.exe",
        "python" => "python.exe",
        "go" => "bin/go.exe",
        "phpmyadmin" => "index.php",
        "adminer" => "adminer.php",
        _ => "php-cgi.exe",
    }
}

/// Where the service's main file sits inside a version folder (the installer finds the archive root by it).
pub fn marker(service: &str) -> &'static str {
    exe_name(service)
}

/// Every folder under bin/<service>/ is a version; newest first.
pub fn versions(home: &Path, service: &str) -> Vec<String> {
    let dir = home.join("bin").join(service);
    let mut found: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join(exe_name(service)).is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    found.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    found
}

// ---------- settings ----------

/// Everything with a selectable version: (key, can be switched off).
/// Optional ones are off when their version is empty; the others always carry a version if installed.
pub const SERVICES: &[(&str, bool)] = &[
    ("nginx", false),
    ("apache", false),
    ("php", false),
    ("mysql", true),
    ("postgresql", true),
    ("redis", true),
    ("memcached", true),
    ("mailpit", true),
    ("nodejs", false),
    ("python", false),
    ("go", false),
];

/// Port keys and their defaults.
pub const PORTS: &[(&str, u16)] = &[
    ("port", 80),
    ("db_port", 3306),
    ("pg_port", 5432),
    ("redis_port", 6379),
    ("memcached_port", 11211),
    ("mail_port", 8025),
    ("smtp_port", 1025),
    ("https_port", 443),
    ("php_port", 9100),
];

/// Basic settings editable in the window: (section, key, default). "php" is stored per PHP
/// version as "php:<folder>"; every section also takes free "extra" lines appended as written.
pub const CONF_FIELDS: &[(&str, &str, &str)] = &[
    ("php", "memory_limit", "512M"),
    ("php", "max_execution_time", "300"),
    ("php", "max_input_time", "60"),
    ("php", "max_input_vars", "3000"),
    ("php", "post_max_size", "128M"),
    ("php", "upload_max_filesize", "128M"),
    ("php", "date.timezone", "UTC"),
    ("php", "display_errors", "On"),
    ("mysql", "max_connections", "151"),
    ("mysql", "innodb_buffer_pool_size", "256M"),
    ("mysql", "max_allowed_packet", "256M"),
    ("mysql", "wait_timeout", "28800"),
    ("nginx", "client_max_body_size", "128m"),
    ("nginx", "fastcgi_read_timeout", "300"),
    ("nginx", "keepalive_timeout", "65"),
    ("nginx", "gzip", "on"),
    ("apache", "Timeout", "300"),
    ("apache", "KeepAliveTimeout", "5"),
    ("apache", "LimitRequestBody", "0"),
    ("postgresql", "max_connections", "100"),
    ("postgresql", "shared_buffers", "128MB"),
    ("postgresql", "work_mem", "4MB"),
    ("postgresql", "timezone", "UTC"),
    ("redis", "maxmemory", "0"),
    ("redis", "maxmemory-policy", "noeviction"),
    ("redis", "databases", "16"),
    ("redis", "appendonly", "no"),
    ("memcached", "memory", "64"),
    ("memcached", "connections", "1024"),
    ("memcached", "item_size", "1m"),
    ("memcached", "threads", "4"),
    ("mailpit", "max", "500"),
];

/// Sections editable in the Configuration tab besides "php:<folder>".
pub const CONF_SECTIONS: &[&str] = &["mysql", "nginx", "apache", "postgresql", "redis", "memcached", "mailpit"];

/// Database root password rule: it goes into option files, PHP strings and command lines.
pub fn valid_db_password(p: &str) -> bool {
    p.len() <= 64 && p.chars().all(|c| c.is_ascii_graphic() && !"'\"`\\|".contains(c))
}

/// Web database managers served under http://localhost/<id>/ and desktop ones started directly.
pub const DB_ADMINS: &[&str] = &["phpmyadmin", "adminer", "heidisql", "dbeaver"];

/// A command run every `every` minutes in a project folder while the services are on
/// (e.g. Laravel's "php artisan schedule:run" every minute).
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CronJob {
    pub project: String,
    pub every: u32,
    pub command: String,
}

impl CronJob {
    pub fn valid(&self) -> bool {
        valid_name(&self.project)
            && (1..=1440).contains(&self.every)
            && !self.command.trim().is_empty()
            && self.command.len() <= 500
            && !self.command.contains(['\r', '\n'])
    }
}

/// A value that goes into a config line: no quotes, comment or line break characters.
pub fn valid_conf_value(v: &str) -> bool {
    !v.is_empty() && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:/+-".contains(&b))
}

#[derive(Clone, PartialEq, Default)]
pub struct Settings {
    /// Interface language code ("en", "tr"...); empty until the user picks one on first run.
    pub lang: String,
    /// Web server: "nginx" or "apache".
    pub web: String,
    pub nginx: String,
    pub apache: String,
    pub php: String,
    /// Empty = off (MySQL/MariaDB, PostgreSQL, Redis, Memcached, Mailpit).
    pub mysql: String,
    pub postgresql: String,
    pub redis: String,
    pub memcached: String,
    pub mailpit: String,
    pub nodejs: String,
    pub python: String,
    pub go: String,
    pub port: u16,
    pub db_port: u16,
    pub pg_port: u16,
    pub redis_port: u16,
    pub memcached_port: u16,
    pub mail_port: u16,
    pub smtp_port: u16,
    /// Start the services when Locarust opens.
    pub autostart: bool,
    /// Local HTTPS (site certificates signed by the local CA).
    pub ssl: bool,
    pub https_port: u16,
    /// First FastCGI port of the PHP pools.
    pub php_port: u16,
    /// Domain suffix: one of TLDS.
    pub tld: String,
    /// MySQL/MariaDB root password (empty: none, the local default).
    pub db_password: String,
    /// Folder that holds the projects (empty: the www folder inside Locarust's own).
    pub www: String,
    /// Database manager opened by the database buttons: one of DB_ADMINS, or empty.
    pub dbadmin: String,
    /// Scheduled commands run while the services are on.
    pub cron: Vec<CronJob>,
    /// PHP extension choices (differences from the default list): extension -> on.
    pub php_ext: BTreeMap<String, bool>,
    /// Projects that run a PHP version other than the default: project -> version folder.
    pub project_php: BTreeMap<String, String>,
    /// Projects served over HTTPS while the global switch (`ssl`) is off.
    pub ssl_projects: BTreeSet<String>,
    /// Projects listed first (window and tray).
    pub favorites: BTreeSet<String>,
    /// Projects whose address goes to a local dev server (Vite, Node...) instead of PHP: project -> port.
    pub proxy: BTreeMap<String, u16>,
    /// The command that starts a project's dev server, when it is not the package.json default.
    pub dev: BTreeMap<String, String>,
    /// Server profile: php.ini values (and `extensions`) of the live server, per project. Such a
    /// project runs in its own PHP pool with these values on top.
    pub server: BTreeMap<String, BTreeMap<String, String>>,
    /// The last version whose release notes were shown ("" = a version before 0.8.0).
    pub notes_seen: String,
    /// Saved version sets: profile -> (service -> version, "web" -> server).
    pub profiles: BTreeMap<String, BTreeMap<String, String>>,
    /// Basic settings that differ from CONF_FIELDS defaults, plus "extra": section -> key -> value.
    pub conf: BTreeMap<String, BTreeMap<String, String>>,
}

impl Settings {
    pub fn version(&self, service: &str) -> &str {
        match service {
            "nginx" => &self.nginx,
            "apache" => &self.apache,
            "php" => &self.php,
            "mysql" => &self.mysql,
            "postgresql" => &self.postgresql,
            "redis" => &self.redis,
            "memcached" => &self.memcached,
            "mailpit" => &self.mailpit,
            "nodejs" => &self.nodejs,
            "python" => &self.python,
            "go" => &self.go,
            _ => "",
        }
    }

    pub fn set_version(&mut self, service: &str, version: String) {
        let slot = match service {
            "nginx" => &mut self.nginx,
            "apache" => &mut self.apache,
            "php" => &mut self.php,
            "mysql" => &mut self.mysql,
            "postgresql" => &mut self.postgresql,
            "redis" => &mut self.redis,
            "memcached" => &mut self.memcached,
            "mailpit" => &mut self.mailpit,
            "nodejs" => &mut self.nodejs,
            "python" => &mut self.python,
            "go" => &mut self.go,
            "web" if version == "nginx" || version == "apache" => &mut self.web,
            _ => return,
        };
        *slot = version;
    }

    pub fn port_of(&self, key: &str) -> u16 {
        match key {
            "port" => self.port,
            "db_port" => self.db_port,
            "pg_port" => self.pg_port,
            "redis_port" => self.redis_port,
            "memcached_port" => self.memcached_port,
            "mail_port" => self.mail_port,
            "smtp_port" => self.smtp_port,
            "https_port" => self.https_port,
            "php_port" => self.php_port,
            _ => 0,
        }
    }

    pub fn set_port(&mut self, key: &str, value: u16) {
        let slot = match key {
            "port" => &mut self.port,
            "db_port" => &mut self.db_port,
            "pg_port" => &mut self.pg_port,
            "redis_port" => &mut self.redis_port,
            "memcached_port" => &mut self.memcached_port,
            "mail_port" => &mut self.mail_port,
            "smtp_port" => &mut self.smtp_port,
            "https_port" => &mut self.https_port,
            "php_port" => &mut self.php_port,
            _ => return,
        };
        if value != 0 {
            *slot = value;
        }
    }

    /// A saved version that no longer exists falls back to the newest; optional services without
    /// a saved value are off (MySQL starts on when installed, for backward compatibility).
    pub fn load(home: &Path) -> Self {
        let json: serde_json::Value = fs::read_to_string(home.join("locarust.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut s = Settings { web: "nginx".into(), ..Default::default() };
        s.lang = json["lang"].as_str().filter(|c| crate::i18n::valid_code(c)).unwrap_or_default().to_string();
        if json["web"].as_str() == Some("apache") {
            s.web = "apache".into();
        }
        for (service, optional) in SERVICES {
            let all = versions(home, service);
            let saved = json[service].as_str();
            let value = match saved {
                Some("") if *optional => String::new(),
                Some(v) if all.iter().any(|a| a == v) => v.to_string(),
                None if *optional && *service != "mysql" => String::new(),
                _ => all.first().cloned().unwrap_or_default(),
            };
            s.set_version(service, value);
        }
        for (key, default) in PORTS {
            let value = json[key].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p != 0);
            s.set_port(key, value.unwrap_or(*default));
        }
        s.autostart = json["autostart"].as_bool().unwrap_or(false);
        // A new install (no settings yet) has nothing to catch up on.
        s.notes_seen = match json["notes_seen"].as_str() {
            Some(v) => v.to_string(),
            None if json.is_null() => crate::update::CURRENT.to_string(),
            None => String::new(),
        };
        s.ssl = json["ssl"].as_bool().unwrap_or(false);
        s.php_ext = serde_json::from_value(json["php_ext"].clone()).unwrap_or_default();
        s.project_php = json["projects"]
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v["php"].as_str()?.to_string())))
                    .filter(|(k, v)| valid_name(k) && !v.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        s.ssl_projects = json["projects"]
            .as_object()
            .map(|o| o.iter().filter(|(k, v)| valid_name(k) && v["ssl"].as_bool() == Some(true)).map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        s.favorites = json["projects"]
            .as_object()
            .map(|o| o.iter().filter(|(k, v)| valid_name(k) && v["favorite"].as_bool() == Some(true)).map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        s.proxy = json["projects"]
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| Some((k.clone(), u16::try_from(v["proxy"].as_u64()?).ok()?)))
                    .filter(|(k, p)| valid_name(k) && *p != 0)
                    .collect()
            })
            .unwrap_or_default();
        s.dev = json["projects"]
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v["dev"].as_str()?.to_string())))
                    .filter(|(k, c)| valid_name(k) && crate::devserver::valid_command(c))
                    .collect()
            })
            .unwrap_or_default();
        s.server = json["projects"]
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| {
                        let values: BTreeMap<String, String> = serde_json::from_value(v["server"].clone()).ok()?;
                        let values: BTreeMap<String, String> = values.into_iter().filter(|(key, value)| valid_ini_pair(key, value)).collect();
                        (valid_name(k) && !values.is_empty()).then(|| (k.clone(), values))
                    })
                    .collect()
            })
            .unwrap_or_default();
        s.profiles = serde_json::from_value(json["profiles"].clone()).unwrap_or_default();
        s.conf = serde_json::from_value(json["conf"].clone()).unwrap_or_default();
        s.tld = json["tld"].as_str().filter(|t| TLDS.contains(t)).unwrap_or(TLDS[0]).to_string();
        s.db_password = json["db_password"].as_str().filter(|p| valid_db_password(p)).unwrap_or_default().to_string();
        s.dbadmin = json["dbadmin"].as_str().filter(|d| DB_ADMINS.contains(d)).unwrap_or_default().to_string();
        set_tld(&s.tld);
        s.www = json["www"].as_str().filter(|w| valid_www(home, w)).unwrap_or_default().to_string();
        set_www(&s.www);
        s.cron = serde_json::from_value::<Vec<CronJob>>(json["cron"].clone())
            .unwrap_or_default()
            .into_iter()
            .filter(CronJob::valid)
            .collect();
        s
    }

    /// Favorites first; each group keeps its order.
    pub fn favorites_first(&self, names: &mut [String]) {
        names.sort_by_key(|n| !self.favorites.contains(n));
    }

    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("lang".into(), self.lang.clone().into());
        map.insert("web".into(), self.web.clone().into());
        for (service, _) in SERVICES {
            map.insert(service.to_string(), self.version(service).into());
        }
        for (key, _) in PORTS {
            map.insert(key.to_string(), self.port_of(key).into());
        }
        map.insert("autostart".into(), self.autostart.into());
        map.insert("notes_seen".into(), self.notes_seen.clone().into());
        map.insert("ssl".into(), self.ssl.into());
        map.insert("php_ext".into(), serde_json::to_value(&self.php_ext).unwrap_or_default());
        let mut projects = serde_json::Map::new();
        for (k, v) in &self.project_php {
            projects.insert(k.clone(), serde_json::json!({ "php": v }));
        }
        for k in &self.ssl_projects {
            projects.entry(k.clone()).or_insert_with(|| serde_json::json!({}))["ssl"] = true.into();
        }
        for k in &self.favorites {
            projects.entry(k.clone()).or_insert_with(|| serde_json::json!({}))["favorite"] = true.into();
        }
        for (k, port) in &self.proxy {
            projects.entry(k.clone()).or_insert_with(|| serde_json::json!({}))["proxy"] = (*port).into();
        }
        for (k, command) in &self.dev {
            projects.entry(k.clone()).or_insert_with(|| serde_json::json!({}))["dev"] = command.clone().into();
        }
        for (k, values) in &self.server {
            projects.entry(k.clone()).or_insert_with(|| serde_json::json!({}))["server"] = serde_json::to_value(values).unwrap_or_default();
        }
        map.insert("projects".into(), projects.into());
        map.insert("profiles".into(), serde_json::to_value(&self.profiles).unwrap_or_default());
        map.insert("conf".into(), serde_json::to_value(&self.conf).unwrap_or_default());
        map.insert("tld".into(), self.tld.clone().into());
        map.insert("db_password".into(), self.db_password.clone().into());
        map.insert("dbadmin".into(), self.dbadmin.clone().into());
        map.insert("www".into(), self.www.clone().into());
        map.insert("cron".into(), serde_json::to_value(&self.cron).unwrap_or_default());
        map.into()
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        write(&home.join("locarust.json"), &format!("{:#}\n", self.to_json()))
    }

    /// The current version choice, to be stored as a profile.
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        let mut p: BTreeMap<String, String> =
            SERVICES.iter().map(|(s, _)| (s.to_string(), self.version(s).to_string())).collect();
        p.insert("web".into(), self.web.clone());
        p
    }

    /// Applies a profile; versions no longer installed are skipped and returned.
    pub fn apply_profile(&mut self, home: &Path, name: &str) -> Result<Vec<String>, String> {
        let profile = self.profiles.get(name).cloned().ok_or_else(|| t!("There is no profile named {name}.", name = name))?;
        let mut skipped = Vec::new();
        for (service, version) in profile {
            let ok = service == "web" || version.is_empty() || versions(home, &service).contains(&version);
            if ok {
                self.set_version(&service, version);
            } else {
                skipped.push(version);
            }
        }
        Ok(skipped)
    }

    /// The project's PHP version: its own choice, otherwise the default.
    pub fn php_for(&self, project: &str) -> &str {
        self.project_php.get(project).map(String::as_str).unwrap_or(&self.php)
    }

    /// PHP versions to run: the default first, then installed versions chosen by projects.
    /// PHP pools: the default version first, then each other version in use, then one per
    /// project with a server profile ("<version>@<project>", see `pool_version`).
    pub fn php_pools(&self, home: &Path) -> Vec<String> {
        let installed = versions(home, "php");
        let mut pools = vec![self.php.clone()];
        for name in projects(home) {
            let v = self.php_for(&name);
            let id = self.pool_id(&name);
            if installed.iter().any(|i| i == v) && !pools.contains(&id) {
                pools.push(id);
            }
        }
        pools
    }

    /// The pool a project runs in: its PHP version, or its own when it has a server profile.
    pub fn pool_id(&self, project: &str) -> String {
        let v = self.php_for(project);
        if self.own_pool(project) { format!("{v}@{project}") } else { v.to_string() }
    }

    /// Does the project's server profile change PHP itself (ini values, extensions)? A profile that only
    /// records what the server is (version, folder permissions) needs no PHP pool of its own.
    pub fn own_pool(&self, project: &str) -> bool {
        self.server.get(project).is_some_and(|p| p.keys().any(|k| !PROFILE_INFO.contains(&k.as_str())))
    }

    /// Is this project served over HTTPS (everything, or just this one)?
    pub fn https(&self, project: &str) -> bool {
        self.ssl || self.ssl_projects.contains(project)
    }

    /// Does the web server listen on the HTTPS port at all?
    pub fn any_https(&self) -> bool {
        self.ssl || !self.ssl_projects.is_empty()
    }

    pub fn url(&self, project: &str) -> String {
        let tld = tld();
        match (self.https(project), self.port, self.https_port) {
            (true, _, 443) => format!("https://{project}.{tld}/"),
            (true, _, p) => format!("https://{project}.{tld}:{p}/"),
            (false, 80, _) => format!("http://{project}.{tld}/"),
            (false, p, _) => format!("http://{project}.{tld}:{p}/"),
        }
    }

    /// A section's fields with their values (saved or default): (key, value, default).
    pub fn conf_values(&self, section: &str) -> Vec<(&'static str, String, &'static str)> {
        let kind = section.split(':').next().unwrap_or_default();
        let saved = self.conf.get(section);
        CONF_FIELDS
            .iter()
            .filter(|(s, ..)| *s == kind)
            .map(|(_, key, default)| (*key, saved.and_then(|m| m.get(*key)).cloned().unwrap_or_else(|| default.to_string()), *default))
            .collect()
    }

    pub fn conf_extra(&self, section: &str) -> &str {
        self.conf.get(section).and_then(|m| m.get("extra")).map(String::as_str).unwrap_or_default()
    }

    /// The section's lines in its own syntax, ready to be written into the generated config.
    pub fn render_conf(&self, section: &str) -> String {
        let kind = section.split(':').next().unwrap_or_default();
        let mut out: String = self
            .conf_values(section)
            .into_iter()
            .map(|(k, v, _)| match kind {
                "php" => format!("{k} = {v}\n"),
                "mysql" => format!("{k}={v}\n"),
                "nginx" => format!("    {k} {v};\n"),
                _ => format!("{k} {v}\n"),
            })
            .collect();
        let extra = self.conf_extra(section).trim();
        if !extra.is_empty() {
            out.push_str(extra);
            out.push('\n');
        }
        out
    }

    /// The project's PHP pool (nginx upstream / Apache balancer number).
    pub fn pool_of(&self, home: &Path, project: &str) -> usize {
        let id = self.pool_id(project);
        self.php_pools(home).iter().position(|v| *v == id).unwrap_or(0)
    }
}

// ---------- projects ----------

/// Checked strictly: the name goes into a folder, the web server config and the hosts file.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Every valid folder under www is a project.
pub fn projects(home: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(www_dir(home))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid_name(n))
        .collect();
    found.sort();
    found
}

/// Document root: `public` (Laravel/Symfony), `web` (Drupal), `webroot` (CakePHP), else the folder itself.
pub(crate) fn docroot(dir: &Path) -> PathBuf {
    let candidates = ["public", "web", "webroot"].map(|d| dir.join(d));
    candidates
        .iter()
        .find(|d| d.join("index.php").is_file())
        .or_else(|| candidates.iter().find(|d| d.is_dir() && d.ends_with("public")))
        .cloned()
        .unwrap_or_else(|| dir.to_path_buf())
}

/// Guesses the project's technology from its files (display only).
pub fn detect_stack(dir: &Path) -> &'static str {
    let read = |f: &str| fs::read_to_string(dir.join(f)).unwrap_or_default();
    if dir.join("wp-config.php").is_file() || dir.join("wp-includes").is_dir() {
        return "WordPress";
    }
    if dir.join("configuration.php").is_file() && dir.join("administrator").is_dir() {
        return "Joomla";
    }
    let composer = read("composer.json");
    let php_frameworks = [
        ("laravel/framework", "Laravel"),
        ("drupal/core", "Drupal"),
        ("symfony/framework-bundle", "Symfony"),
        ("codeigniter4/framework", "CodeIgniter"),
        ("cakephp/cakephp", "CakePHP"),
        ("yiisoft/yii2", "Yii"),
        ("slim/slim", "Slim"),
    ];
    if let Some((_, name)) = php_frameworks.iter().find(|(needle, _)| composer.contains(needle)) {
        return name;
    }
    let package = read("package.json");
    let node_frameworks = [("\"next\"", "Next.js"), ("\"nuxt\"", "Nuxt"), ("\"vite\"", "Vite"), ("\"react\"", "React"), ("\"vue\"", "Vue")];
    if let Some((_, name)) = node_frameworks.iter().find(|(needle, _)| package.contains(needle)) {
        return name;
    }
    let has_php = |d: &Path| {
        fs::read_dir(d).into_iter().flatten().flatten().any(|e| e.path().extension().is_some_and(|x| x == "php"))
    };
    if !composer.is_empty() || has_php(dir) || has_php(&dir.join("public")) {
        "PHP"
    } else if !package.is_empty() {
        "Node.js"
    } else {
        "Static"
    }
}

/// Total bytes a folder takes on disk (links are not followed).
pub fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

pub fn create_php_project(home: &Path, name: &str, settings: &Settings, with_db: bool) -> Result<(), String> {
    if !valid_name(name) {
        return Err(t!("A project name may only contain lowercase letters (a-z), digits and hyphens."));
    }
    let dir = www_dir(home).join(name);
    if dir.exists() {
        return Err(t!("{path} already exists.", path = dir.display()));
    }
    write(
        &dir.join("public").join("index.php"),
        &format!("<?php\n\necho '<h1>{name}.{} is working</h1>';\necho '<p>PHP ' . PHP_VERSION . '</p>';\n", tld()),
    )?;
    write_project_info(home, name, settings, with_db)
}

/// Writes locarust.txt with the connection details into the project and keeps it out of git.
pub fn write_project_info(home: &Path, name: &str, settings: &Settings, with_db: bool) -> Result<(), String> {
    let dir = www_dir(home).join(name);
    let database = if with_db {
        format!(
            "{} ({})\r\n  Server  : 127.0.0.1:{}\r\n  User    : root\r\n  Password: {}",
            mysql::db_name(name),
            settings.mysql,
            settings.db_port,
            if settings.db_password.is_empty() { "(empty)" } else { settings.db_password.as_str() }
        )
    } else {
        "none".into()
    };
    write(
        &dir.join("locarust.txt"),
        &format!(
            "Project  : {name}\r\nAddress  : {}\r\nFolder   : {}\r\nRoot     : {}\r\nPHP      : {}\r\nNginx    : {}\r\nDatabase : {database}\r\n",
            settings.url(name),
            dir.display(),
            docroot(&dir).display(),
            settings.php_for(name),
            settings.nginx,
        ),
    )?;
    // It holds database details, so keep it out of git; the project's own .gitignore is preserved.
    // In a cloned repository the local exclude file is used, so the working tree stays clean.
    let ignore = if dir.join(".git/info").is_dir() { dir.join(".git/info/exclude") } else { dir.join(".gitignore") };
    let old = fs::read_to_string(&ignore).unwrap_or_default();
    if old.lines().any(|l| l.trim() == "/locarust.txt") {
        return Ok(());
    }
    let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
    write(&ignore, &format!("{old}{gap}/locarust.txt\n"))
}

// ---------- hosts ----------

pub fn hosts_path() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(root).join(r"System32\drivers\etc\hosts")
}

pub fn has_host(content: &str, domain: &str) -> bool {
    content.lines().any(|line| {
        let entry = line.split('#').next().unwrap_or("");
        entry
            .split_whitespace()
            .skip(1)
            .any(|h| h.eq_ignore_ascii_case(domain))
    })
}

pub fn host_registered(name: &str) -> bool {
    fs::read(hosts_path())
        .map(|b| has_host(&String::from_utf8_lossy(&b), &format!("{name}.{}", tld())))
        .unwrap_or(false)
}

fn host_line(domain: &str) -> String {
    format!("127.0.0.1 {domain} # locarust")
}

/// Domains of the (tagged) entries we added to hosts, whatever suffix they were made with.
pub fn tagged_hosts() -> Vec<String> {
    let content = fs::read(hosts_path()).unwrap_or_default();
    String::from_utf8_lossy(&content)
        .lines()
        .filter_map(|l| l.trim().strip_prefix("127.0.0.1 ")?.strip_suffix(" # locarust").map(String::from))
        .filter(|d| valid_domain(d))
        .collect()
}

/// The only job that runs elevated. Additions go to the end; removal only drops our exact
/// tagged line. Every other line and the file's encoding are kept byte for byte.
/// hosts.locarust.bak is written before the first change.
pub fn edit_hosts(path: &Path, add: &[String], remove: &[String]) -> Result<(), String> {
    if add.iter().chain(remove).any(|d| !valid_domain(d)) {
        return Err(t!("Invalid project name."));
    }
    let old = io(fs::read(path), path)?;
    let backup = path.with_file_name("hosts.locarust.bak");
    if !backup.exists() {
        io(fs::write(&backup, &old), &backup)?;
    }
    let drop_lines: Vec<String> = remove.iter().map(|n| host_line(n)).collect();
    let mut new: Vec<u8> = Vec::with_capacity(old.len());
    for line in old.split_inclusive(|b| *b == b'\n') {
        let text = String::from_utf8_lossy(line);
        if !drop_lines.iter().any(|d| text.trim() == d) {
            new.extend_from_slice(line);
        }
    }
    let text = String::from_utf8_lossy(&new).into_owned();
    for domain in add {
        if !has_host(&text, domain) {
            if !new.is_empty() && !new.ends_with(b"\n") {
                new.extend_from_slice(b"\r\n");
            }
            new.extend_from_slice(format!("{}\r\n", host_line(domain)).as_bytes());
        }
    }
    if new == old {
        return Ok(());
    }
    io(fs::write(path, &new), path)
}

/// Adds missing entries and removes those of deleted projects, with a single UAC prompt.
/// Ok(false): nothing to do.
pub fn sync_hosts(home: &Path) -> Result<bool, String> {
    let projects = projects(home);
    let wanted: Vec<String> = projects.iter().map(|p| format!("{p}.{}", tld())).collect();
    let tagged = tagged_hosts();
    let add: Vec<String> = projects.iter().filter(|p| !host_registered(p)).map(|p| format!("{p}.{}", tld())).collect();
    let remove: Vec<String> = tagged.into_iter().filter(|t| !wanted.contains(t)).collect();
    if add.is_empty() && remove.is_empty() {
        return Ok(false);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let mut args = vec![quote("--hosts")];
    args.extend(add.iter().map(|n| quote(&format!("+{n}"))));
    args.extend(remove.iter().map(|n| quote(&format!("-{n}"))));
    let script = format!(
        "Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -Wait",
        quote(&exe.to_string_lossy()),
        args.join(",")
    );
    hidden(Command::new("powershell").args(["-NoProfile", "-Command", &script]))
        .status()
        .map_err(|e| e.to_string())?;
    let done = projects.iter().all(|n| host_registered(n)) && tagged_hosts().iter().all(|t| !remove.contains(t));
    if done {
        Ok(true)
    } else {
        Err(t!("The hosts file could not be updated (the prompt was declined or an antivirus blocked it)."))
    }
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Does Locarust start when the user signs in to Windows? (No admin rights needed.)
pub fn run_at_logon() -> bool {
    hidden(Command::new("reg").args(["query", RUN_KEY, "/v", "Locarust"]))
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn set_run_at_logon(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // --tray: no window at sign-in, the program waits in the tray.
    let value = format!("\"{}\" --tray", exe.display());
    let mut cmd = Command::new("reg");
    if on {
        cmd.args(["add", RUN_KEY, "/v", "Locarust", "/t", "REG_SZ", "/d", &value, "/f"]);
    } else {
        cmd.args(["delete", RUN_KEY, "/v", "Locarust", "/f"]);
    }
    let out = hidden(&mut cmd).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(t!("Could not change the startup setting: {error}", error = String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Arguments of the elevated helper mode: +name adds, -name removes.
pub fn hosts_helper(args: &[String]) -> Result<(), String> {
    let pick = |sign: char| -> Vec<String> {
        args.iter().filter_map(|a| a.strip_prefix(sign).map(String::from)).collect()
    };
    edit_hosts(&hosts_path(), &pick('+'), &pick('-'))
}

// ---------- services ----------

pub(crate) fn hidden(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// A service process: no window, no stdin; PATH starts with its own folder, then Windows.
/// Other PHP/OpenSSL DLLs on the system cannot sneak in ("Entry Point Not Found").
pub(crate) fn service(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let dir = exe.parent().unwrap_or(exe).display().to_string();
    let rest = std::env::var("PATH").unwrap_or_default();
    cmd.env("PATH", format!(r"{dir};{root}\System32;{root};{rest}"));
    cmd.stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub(crate) fn port_busy(port: u16) -> bool {
    // Checked by connecting, because a test bind can be misleading on Windows.
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}

/// The user's own web server config for one project; when present Locarust does not generate
/// that project's block and uses this file as is. `web`: "nginx" or "apache".
pub fn site_override(home: &Path, name: &str, web: &str) -> PathBuf {
    home.join("etc/sites").join(format!("{name}.{web}.conf"))
}

/// A project's generated nginx server block (http, plus https when on).
pub fn nginx_site(home: &Path, settings: &Settings, name: &str) -> String {
    let conf = slash(&home.join("bin/nginx").join(&settings.nginx).join("conf"));
    let root = slash(&docroot(&www_dir(home).join(name)));
    let pool = settings.pool_of(home, name);
    let port = settings.port;
    let tld = tld();
    let ssl = if settings.https(name) {
        let (crt, key) = crate::ssl::site_files(home, name);
        format!(
            "        listen 127.0.0.1:{} ssl;\n        ssl_certificate \"{}\";\n        ssl_certificate_key \"{}\";\n",
            settings.https_port,
            slash(&crt),
            slash(&key)
        )
    } else {
        String::new()
    };
    if let Some(dev) = settings.proxy.get(name) {
        // Dev servers listen on 127.0.0.1 or only on ::1 (Node's "localhost"); the second is the fallback.
        // Host stays localhost so Vite's host check passes; WebSocket upgrades (HMR) go through.
        return format!(
            r#"
    upstream lr_proxy_{name} {{
        server 127.0.0.1:{dev};
        server [::1]:{dev} backup;
    }}
    server {{
        listen 127.0.0.1:{port};
{ssl}        server_name {name}.{tld} *.{name}.{tld};
        location / {{
            proxy_pass http://lr_proxy_{name};
            proxy_http_version 1.1;
            proxy_set_header Upgrade $http_upgrade;
            proxy_set_header Connection $http_connection;
            proxy_set_header Host localhost:{dev};
            proxy_set_header X-Forwarded-Host $host;
            proxy_set_header X-Forwarded-Proto $scheme;
            proxy_set_header X-Forwarded-For $remote_addr;
            proxy_read_timeout 1h;
            proxy_buffering off;
        }}
    }}
"#
        );
    }
    format!(
        r#"
    server {{
        listen 127.0.0.1:{port};
{ssl}        server_name {name}.{tld} *.{name}.{tld};
        root "{root}";
        index index.php index.html;

        location ~ /\.(?!well-known) {{ deny all; }}
        location ~* ^/locarust\.txt {{ deny all; }}
        location / {{ try_files $uri $uri/ /index.php?$query_string; }}
        location ~ \.php$ {{
            try_files $uri =404;
            include "{conf}/fastcgi_params";
            fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
            fastcgi_param HTTPS $https if_not_empty;
            fastcgi_pass php{pool};
        }}
    }}
"#
    )
}

fn nginx_conf(home: &Path, nginx_dir: &Path, settings: &Settings) -> String {
    let port = settings.port;
    let conf = slash(&nginx_dir.join("conf"));
    let pools = settings.php_pools(home);
    let upstream: String = (0..pools.len())
        .map(|i| {
            let servers: String = pool_ports(settings.php_port, i).map(|p| format!("        server 127.0.0.1:{p};\n")).collect();
            format!("    upstream php{i} {{\n{servers}    }}\n")
        })
        .collect();
    let sites: String = projects(home)
        .iter()
        .map(|name| match fs::read_to_string(site_override(home, name, "nginx")) {
            Ok(custom) => format!("\n    # {name}: etc/sites/{name}.nginx.conf (per project)\n{custom}\n"),
            Err(_) => nginx_site(home, settings, name),
        })
        .collect();
    let default_ssl = if settings.any_https() {
        let (crt, key) = crate::ssl::site_files(home, "localhost");
        format!(
            "        listen 127.0.0.1:{} ssl default_server;\n        ssl_certificate \"{}\";\n        ssl_certificate_key \"{}\";\n",
            settings.https_port,
            slash(&crt),
            slash(&key)
        )
    } else {
        String::new()
    };
    let custom = slash(&home.join("etc/nginx/custom.conf"));
    let basics = settings.render_conf("nginx");
    let www = slash(&www_dir(home));
    // localhost answers on https too (the browser may switch to it by itself).
    let localhost_ssl = if settings.any_https() {
        let (crt, key) = crate::ssl::site_files(home, "localhost");
        format!(
            "        listen 127.0.0.1:{} ssl;\n        ssl_certificate \"{}\";\n        ssl_certificate_key \"{}\";\n",
            settings.https_port,
            slash(&crt),
            slash(&key)
        )
    } else {
        String::new()
    };
    let managers = crate::dbadmin::nginx_locations(home, &conf);
    format!(
        r#"# Regenerated by Locarust on every start. Global changes: etc/nginx/custom.conf,
# per project: etc/sites/<project>.nginx.conf
worker_processes 1;
error_log logs/nginx-error.log;
pid logs/nginx.pid;
events {{}}

http {{
    include "{conf}/mime.types";
    default_type application/octet-stream;
    access_log logs/nginx-access.log;
    server_names_hash_bucket_size 128;
{basics}    include "{custom}";

{upstream}
    server {{
        listen 127.0.0.1:{port} default_server;
{default_ssl}        return 404;
    }}

    # http://localhost lists the www folder, like XAMPP/WAMP; localhost/<project>/ runs PHP (default version).
    server {{
        listen 127.0.0.1:{port};
{localhost_ssl}        server_name localhost 127.0.0.1;
        root "{www}";
        index index.php index.html;
        autoindex on;
        location ~ /\.(?!well-known) {{ deny all; }}
        location ~* /locarust\.txt$ {{ deny all; }}
        # Database managers (Components → Database manager), signed in to Locarust's MySQL.
{managers}
        location ~ \.php$ {{
            try_files $uri =404;
            include "{conf}/fastcgi_params";
            fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
            fastcgi_pass php0;
        }}
    }}
{sites}}}
"#
    )
}

/// Extensions available in this PHP version and whether they are on (default list + user choice).
/// An extension name as get_loaded_extensions() or php.ini writes it -> the DLL name
/// ("Zend OPcache" -> opcache, "pdo_mysql" -> pdo_mysql, "php_gd.dll" -> gd).
pub fn normalize_ext(name: &str) -> String {
    let n = name.trim().to_ascii_lowercase();
    let n = n.trim_start_matches("php_").trim_end_matches(".dll");
    match n {
        "zend opcache" => "opcache".into(),
        "gd2" => "gd".into(),
        other => other.to_string(),
    }
}

pub fn php_extensions(php_dir: &Path, settings: &Settings) -> Vec<(String, bool)> {
    let mut found: Vec<String> = fs::read_dir(php_dir.join("ext"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.strip_prefix("php_")?.strip_suffix(".dll").map(String::from)
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|name| {
            let default = PHP_EXTENSIONS.contains(&name.as_str());
            let on = settings.php_ext.get(&name).copied().unwrap_or(default);
            (name, on)
        })
        .collect()
}

/// Regenerated on every start, so paths stay right even if the folder moves.
/// The user's settings live in etc/php/custom.ini and are appended; in PHP the last value wins.
/// The PHP version folder of a pool id ("php-8.3…@shop" -> "php-8.3…").
pub fn pool_version(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

/// Profile lines that describe the live server and are not php.ini values: its PHP version
/// (`php`, `php_version`) and the folders PHP can (`writable`) or cannot (`readonly`) write to.
pub const PROFILE_INFO: &[&str] = &["php", "php_version", "writable", "readonly"];

/// php.ini keys a server profile may set: Locarust's own paths stay as they are.
const PROFILE_FIXED: &[&str] = &[
    "extension_dir", "error_log", "opcache.cache_id", "opcache.file_cache", "opcache.file_cache_fallback", "upload_tmp_dir",
    "sys_temp_dir", "session.save_path", "extension", "zend_extension", "include_path", "sendmail_path", "doc_root", "user_dir",
];

/// A `key = value` line for a server profile: a plain ini key (or `extensions`), a one-line value.
pub fn valid_ini_pair(key: &str, value: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b))
        && !PROFILE_FIXED.contains(&key.to_ascii_lowercase().as_str())
        && value.len() <= 2000
        && !value.contains(['\r', '\n', '\0'])
}

/// A server profile from `key = value` lines (php.ini style; `;` and `#` start comments).
pub fn parse_profile(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(t!("Line {line}: write it as key = value.", line = i + 1));
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().trim_matches('"').to_string();
        if !valid_ini_pair(&key, &value) {
            return Err(t!("Line {line}: {key} cannot be set here.", line = i + 1, key = key));
        }
        out.insert(key, value);
    }
    Ok(out)
}

/// The ini value as PHP reads it: quoted unless it is a plain word or number.
fn ini_value(value: &str) -> String {
    let plain = !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b));
    if plain { value.to_string() } else { format!("\"{}\"", value.replace('"', "")) }
}

/// `pool`: a PHP version folder, or "<version>@<project>" for a project with a server profile.
pub(crate) fn php_ini(home: &Path, php_dir: &Path, pool: &str, settings: &Settings) -> Result<PathBuf, String> {
    let version = pool_version(pool);
    let profile = pool.split_once('@').and_then(|(_, project)| settings.server.get(project));
    // A profile's `extensions` list replaces the extension choices for this pool.
    let profiled;
    let settings = match profile.and_then(|p| p.get("extensions")) {
        Some(list) => {
            let wanted: Vec<String> = list.split([',', ' ']).map(|e| normalize_ext(e)).filter(|e| !e.is_empty()).collect();
            let mut s = settings.clone();
            for (name, _) in php_extensions(php_dir, settings) {
                s.php_ext.insert(name.clone(), wanted.contains(&name));
            }
            profiled = s;
            &profiled
        }
        None => settings,
    };
    let custom_path = home.join("etc/php/custom.ini");
    if !custom_path.exists() {
        write(
            &custom_path,
            "; Your own PHP settings (applied to every version). Locarust never touches this file.\n; Example: memory_limit = 1G\n",
        )?;
    }
    let custom = io(fs::read_to_string(&custom_path), &custom_path)?;
    let mut ini = fs::read_to_string(php_dir.join("php.ini-development")).unwrap_or_default();
    let ext = php_dir.join("ext");
    let temp = slash(&home.join("temp"));
    let log = slash(&home.join("logs/php-error.log"));
    let cache_id = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        home.to_string_lossy().to_lowercase().hash(&mut h);
        format!("locarust{:x}", h.finish())
    };
    io(fs::create_dir_all(home.join("temp/opcache")), &home.join("temp/opcache"))?;
    ini.push_str(&format!(
        r#"
; --- Locarust: regenerated on every start; put your changes in etc/php/custom.ini ---
extension_dir = "{}"
error_log = "{log}"
; Own opcache per Locarust folder: another install (or Laragon) running the same PHP build would
; otherwise share its memory and crash this one with "Opcode handlers are unusable due to ASLR".
opcache.cache_id = "{cache_id}"
opcache.file_cache = "{temp}/opcache"
opcache.file_cache_fallback = 1
upload_tmp_dir = "{temp}"
sys_temp_dir = "{temp}"
session.save_path = "{temp}"
"#,
        slash(&ext)
    ));
    ini.push_str(&settings.render_conf(&format!("php:{version}")));
    // ionCube must be the first zend_extension PHP loads.
    let ioncube = ext.join(crate::services::ioncube_dll(version));
    if settings.php_ext.get("ioncube") == Some(&true) && ioncube.is_file() {
        ini.push_str(&format!("zend_extension = \"{}\"\n", slash(&ioncube)));
    }
    for name in php_extensions(php_dir, settings).into_iter().filter(|(_, on)| *on).map(|(n, _)| n) {
        let key = if name == "opcache" || name == "xdebug" { "zend_extension" } else { "extension" };
        ini.push_str(&format!("{key}={name}\n"));
    }
    if settings.php_ext.get("xdebug") == Some(&true) && ext.join("php_xdebug.dll").is_file() {
        // Step debugging on request (XDEBUG_TRIGGER cookie or parameter, set by the browser extensions).
        ini.push_str("xdebug.mode = debug\nxdebug.start_with_request = trigger\nxdebug.client_port = 9003\n");
    }
    ini.push_str(&crate::services::php_mail_ini(settings));
    ini.push_str("\n; --- etc/php/custom.ini ---\n");
    ini.push_str(&custom);
    if let Some(profile) = profile {
        ini.push_str("\n; --- server profile (project settings) ---\n");
        for (key, value) in profile.iter().filter(|(k, v)| *k != "extensions" && !PROFILE_INFO.contains(&k.as_str()) && valid_ini_pair(k, v)) {
            ini.push_str(&format!("{key} = {}\n", ini_value(value)));
        }
    }
    let path = home.join("etc/php").join(format!("{pool}.ini"));
    write(&path, &ini)?;
    Ok(path)
}

/// One supervised process: restarted with the same command if it crashes.
struct Proc {
    name: &'static str,
    make: Box<dyn Fn() -> Command + Send>,
    /// Graceful stop command (PostgreSQL, Redis); without one the process is terminated.
    stop: Option<Box<dyn Fn() + Send>>,
    /// Port to wait on to know it is ready (0 = don't wait).
    port: u16,
    child: Child,
    crashes: Vec<Instant>,
}

impl Proc {
    fn spawn(name: &'static str, make: Box<dyn Fn() -> Command + Send>, job: &Job) -> Result<Proc, String> {
        let child = make().spawn().map_err(|e| format!("{name}: {e}"))?;
        job.add(&child);
        Ok(Proc { name, make, stop: None, port: 0, child, crashes: Vec::new() })
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Restarts it if it crashed. Gives up after more than 3 crashes in a minute:
    /// an endless crash loop would hide the real error from the user.
    fn revive(&mut self, job: &Job) -> Result<bool, String> {
        if self.alive() {
            return Ok(false);
        }
        let now = Instant::now();
        self.crashes.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        self.crashes.push(now);
        if self.crashes.len() > 3 {
            return Err(t!("{name} crashed 3 times in a minute and was stopped; see the logs folder.", name = self.name));
        }
        self.respawn(job)?;
        Ok(true)
    }

    /// A deliberate restart (settings changed): not counted as a crash.
    fn respawn(&mut self, job: &Job) -> Result<(), String> {
        if self.alive() {
            kill_tree(&mut self.child);
        }
        self.child = (self.make)().spawn().map_err(|e| format!("{}: {e}", self.name))?;
        job.add(&self.child);
        Ok(())
    }

    /// Graceful stop command first; terminated if still running after 30 s.
    fn shutdown(&mut self) {
        // The command is put back, so the next stop is graceful too after a single-service restart.
        let stop = self.stop.take();
        if let Some(command) = &stop {
            if self.alive() {
                command();
                for _ in 0..300 {
                    if !self.alive() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        self.stop = stop;
        kill_tree(&mut self.child);
    }
}

/// Terminates a process together with its children (Apache and nginx spawn children).
fn kill_tree(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let pid = child.id().to_string();
        let _ = hidden(Command::new("taskkill").args(["/T", "/F", "/PID", &pid])).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Waits until the port accepts connections (PostgreSQL and Redis can be slow on first start).
fn wait_port(proc: &mut Proc, port: u16) -> Result<(), String> {
    for _ in 0..120 {
        if !proc.alive() {
            return Err(t!("{name} exited right after starting; see the logs folder.", name = proc.name));
        }
        if port_busy(port) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(t!("{name} was not ready within 30 seconds; see the logs folder.", name = proc.name))
}

pub struct Stack {
    home: PathBuf,
    settings: Settings,
    /// nginx or Apache.
    web: Proc,
    php: Vec<Proc>,
    mysql: Option<Proc>,
    /// PostgreSQL, Redis, Memcached, Mailpit.
    extras: Vec<Proc>,
    /// Services the user stopped one by one: the watcher leaves them alone.
    paused: Vec<String>,
    /// How to reach the database when it runs (backups, project databases).
    pub db: Option<Db>,
    // Last field: after the graceful stops in Drop, Windows kills whatever is left.
    job: Job,
}

fn nginx_dir(home: &Path, settings: &Settings) -> PathBuf {
    home.join("bin/nginx").join(&settings.nginx)
}

fn nginx_cmd(home: &Path, nginx_dir: &Path) -> Command {
    let mut cmd = service(&nginx_dir.join("nginx.exe"));
    cmd.current_dir(home).args(["-p", &format!("{}/", slash(home)), "-c", "etc/nginx/nginx.conf"]);
    cmd
}

fn php_cmd(php_dir: &Path, ini: &Path, port: u16) -> Command {
    let mut cmd = service(&php_dir.join("php-cgi.exe"));
    cmd.args(["-b", &format!("127.0.0.1:{port}"), "-c"])
        .arg(ini)
        .env("PHP_FCGI_MAX_REQUESTS", "0") // otherwise it exits after 500 requests
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

/// Writes the config and has nginx validate it.
fn write_nginx_conf(home: &Path, nginx_dir: &Path, settings: &Settings) -> Result<(), String> {
    write(&home.join("etc/nginx/nginx.conf"), &nginx_conf(home, nginx_dir, settings))?;
    let test = nginx_cmd(home, nginx_dir).arg("-t").output().map_err(|e| format!("nginx: {e}"))?;
    if test.status.success() {
        Ok(())
    } else {
        Err(t!("nginx config error:\n{error}", error = String::from_utf8_lossy(&test.stderr)))
    }
}

/// Writes and validates the selected web server's config.
pub(crate) fn write_web_conf(home: &Path, settings: &Settings) -> Result<(), String> {
    for dir in [home.join("logs"), home.join("temp"), www_dir(home), home.join("etc/sites")] {
        io(fs::create_dir_all(&dir), &dir)?;
    }
    for (file, text) in [
        ("etc/nginx/custom.conf", "# Your own nginx settings (included in the http block). Locarust never touches this file.\n"),
        ("etc/apache/custom.conf", "# Your own Apache settings (appended at the end). Locarust never touches this file.\n"),
    ] {
        if !home.join(file).exists() {
            write(&home.join(file), text)?;
        }
    }
    if settings.any_https() {
        let names: Vec<String> = projects(home).into_iter().filter(|p| settings.https(p)).collect();
        crate::ssl::ensure_all(home, &names)?;
    }
    crate::dbadmin::sync(home, settings)?;
    if settings.web == "apache" {
        crate::services::write_apache_conf(home, settings)
    } else {
        write_nginx_conf(home, &nginx_dir(home, settings), settings)
    }
}

/// Stops processes left over from an earlier session (those whose exe is in our bin folder).
/// Never touches other programs (e.g. Laragon). Tries to shut MySQL down gracefully first.
fn stop_leftovers(home: &Path, settings: &Settings) {
    let bin = home.join("bin");
    let mysqld_left = || {
        crate::win::processes_under(&bin)
            .iter()
            .any(|(_, p)| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mysqld.exe")))
    };
    if mysqld_left() && !settings.mysql.is_empty() {
        let db = Db { dir: bin.join("mysql").join(&settings.mysql), port: settings.db_port, password: settings.db_password.clone() };
        // Is the server on that port really ours? Otherwise SHUTDOWN would stop someone else's database.
        let ours = db
            .query("SELECT @@basedir")
            .map(|b| b.trim().replace('\\', "/").to_lowercase().starts_with(&slash(&bin).to_lowercase()))
            .unwrap_or(false);
        if ours && db.query("SHUTDOWN").is_ok() {
            for _ in 0..600 {
                if !mysqld_left() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    // php.exe, composer, node etc. the user runs in a terminal are never killed; only services.
    let services = [
        "nginx.exe", "httpd.exe", "php-cgi.exe", "mysqld.exe", "mariadbd.exe", "postgres.exe",
        "redis-server.exe", "memcached.exe", "mailpit.exe",
    ];
    let left: Vec<(u32, PathBuf)> = crate::win::processes_under(&bin)
        .into_iter()
        .filter(|(_, p)| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            services.contains(&name.as_str())
        })
        .collect();
    for (pid, _) in &left {
        crate::win::kill(*pid);
    }
    if !left.is_empty() {
        std::thread::sleep(Duration::from_millis(500)); // let the ports free up
    }
}

impl Stack {
    /// Can be slow (first MySQL/PostgreSQL setup); never call it on the UI thread.
    pub fn start(home: &Path, settings: &Settings) -> Result<Stack, String> {
        // nginx and PostgreSQL break on non-ASCII paths on Windows.
        if !home.to_string_lossy().is_ascii() {
            return Err(t!("The Locarust folder path must not contain non-English or special characters (example: C:\\Locarust)."));
        }
        let apache = settings.web == "apache";
        let web_version = if apache { &settings.apache } else { &settings.nginx };
        if web_version.is_empty() || settings.php.is_empty() {
            let web = if apache { "Apache" } else { "Nginx" };
            return Err(t!("At least one version of {web} and of PHP must be installed (Components tab).", web = web));
        }
        stop_leftovers(home, settings);
        let with_db = !settings.mysql.is_empty();
        let pools = settings.php_pools(home);
        // Pool files of profiles that were removed or moved to another PHP.
        for entry in fs::read_dir(home.join("etc/php")).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().to_string();
            if let Some(id) = file.strip_suffix(".ini").filter(|id| id.contains('@')) {
                if !pools.iter().any(|p| p == id) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        let mut ports: Vec<u16> = std::iter::once(settings.port).chain((0..pools.len()).flat_map(|i| pool_ports(settings.php_port, i))).collect();
        if with_db {
            ports.push(settings.db_port);
        }
        ports.extend(crate::services::extra_ports(settings));
        if settings.any_https() {
            ports.push(settings.https_port);
        }
        if let Some(port) = ports.into_iter().find(|p| port_busy(*p)) {
            return Err(match crate::win::port_user(port) {
                Some((pid, program)) => t!("Port {port} is used by {program} (PID {pid}). LR Tools → Port doctor finds free ports in one click.",
                    port = port, program = program, pid = pid),
                None => t!("Port {port} is used by another program (Laragon/XAMPP may be running).", port = port),
            });
        }
        write_web_conf(home, settings)?;
        let mut php_inis = Vec::new();
        for pool in &pools {
            let dir = home.join("bin/php").join(pool_version(pool));
            let ini = php_ini(home, &dir, pool, settings)?;
            php_inis.push((dir, ini));
        }
        let _ = crate::services::write_shims(home, settings);
        let job = Job::new()?;

        // Database first: PHP apps may try to connect as soon as they start.
        let (mysql, db) = if with_db {
            let dir = home.join("bin/mysql").join(&settings.mysql);
            let ini = mysql::prepare(home, &dir, &settings.mysql, settings.db_port, &settings.render_conf("mysql"))?;
            let d = dir.clone();
            let mut proc = Proc::spawn("MySQL", Box::new(move || mysql::command(&d, &ini)), &job)?;
            let db = Db { dir, port: settings.db_port, password: settings.db_password.clone() };
            if let Err(e) = mysql::wait_ready(&mut proc.child, settings.db_port) {
                mysql::stop(&mut proc.child, &db);
                return Err(e);
            }
            // Each MySQL/MariaDB version has its own data folder: give a new one the chosen password.
            if let Err(e) = db.ensure_password() {
                mysql::stop(&mut proc.child, &db);
                return Err(e);
            }
            (Some(proc), Some(db))
        } else {
            (None, None)
        };

        let web = if apache {
            let (h, s) = (home.to_path_buf(), settings.clone());
            Proc::spawn("Apache", Box::new(move || crate::services::apache_cmd(&h, &s)), &job)?
        } else {
            let (h, d) = (home.to_path_buf(), nginx_dir(home, settings));
            Proc::spawn("nginx", Box::new(move || nginx_cmd(&h, &d)), &job)?
        };
        let mut stack = Stack {
            home: home.to_path_buf(),
            settings: settings.clone(),
            web,
            php: Vec::new(),
            mysql,
            extras: Vec::new(),
            paused: Vec::new(),
            db,
            job,
        };
        for (index, (php_dir, ini)) in php_inis.into_iter().enumerate() {
            for port in pool_ports(settings.php_port, index) {
                // On error `stack` is dropped and whatever started is shut down properly.
                let (d, i) = (php_dir.clone(), ini.clone());
                let proc = Proc::spawn("PHP", Box::new(move || php_cmd(&d, &i, port)), &stack.job)?;
                stack.php.push(proc);
            }
        }
        for extra in crate::services::extras(home, settings)? {
            let mut proc = Proc::spawn(extra.name, extra.make, &stack.job)?;
            proc.stop = extra.stop;
            proc.port = extra.port;
            stack.extras.push(proc);
            let proc = stack.extras.last_mut().expect("just pushed");
            wait_port(proc, extra.port)?;
        }
        std::thread::sleep(Duration::from_millis(600));
        if !stack.web.alive() {
            return Err(t!("{name} exited right after starting; see the logs folder.", name = stack.web.name));
        }
        if !stack.php.iter_mut().all(Proc::alive) {
            return Err(t!("PHP exited right after starting; check php.ini or a missing DLL."));
        }
        Ok(stack)
    }

    /// Called every second. Restarts crashed processes and returns their names.
    /// Err: a service keeps crashing and the stack must be stopped.
    /// After root's password changed on the running server.
    pub fn set_db_password(&mut self, password: &str) {
        self.settings.db_password = password.to_string();
        if let Some(db) = self.db.as_mut() {
            db.password = password.to_string();
        }
    }

    pub fn watch(&mut self) -> Result<Vec<&'static str>, String> {
        let mut revived = Vec::new();
        let job = &self.job;
        let paused = &self.paused;
        let all = std::iter::once(&mut self.web)
            .chain(self.mysql.as_mut())
            .chain(self.php.iter_mut())
            .chain(self.extras.iter_mut());
        for proc in all.filter(|p| !paused.iter().any(|n| n == p.name)) {
            if proc.revive(job)? {
                revived.push(proc.name);
            }
        }
        revived.dedup();
        Ok(revived)
    }

    /// Live state of the services for the UI: (name, running).
    pub fn health(&mut self) -> Vec<(&'static str, bool)> {
        let mut out = vec![(self.web.name, self.web.alive()), ("PHP", self.php.iter_mut().all(Proc::alive))];
        if let Some(mysql) = &mut self.mysql {
            out.push(("MySQL", mysql.alive()));
        }
        for extra in &mut self.extras {
            out.push((extra.name, extra.alive()));
        }
        out
    }

    /// Services the user stopped.
    pub fn paused(&self) -> &[String] {
        &self.paused
    }

    /// Restarts one service (starts it if stopped); the others are untouched.
    /// Databases are always shut down gracefully first.
    pub fn restart_service(&mut self, name: &str) -> Result<(), String> {
        let job = &self.job;
        if name == "PHP" {
            for proc in &mut self.php {
                proc.respawn(job)?;
            }
        } else if name == self.web.name {
            self.web.respawn(job)?;
        } else if name == "MySQL" {
            let db = self.db.clone().ok_or_else(|| t!("MySQL is off."))?;
            let proc = self.mysql.as_mut().ok_or_else(|| t!("MySQL is off."))?;
            mysql::stop(&mut proc.child, &db);
            proc.respawn(job)?;
            mysql::wait_ready(&mut proc.child, db.port)?;
        } else {
            let proc = self.extras.iter_mut().find(|p| p.name == name).ok_or_else(|| t!("{name} is not on.", name = name))?;
            proc.shutdown();
            proc.respawn(job)?;
            if proc.port != 0 {
                let port = proc.port;
                wait_port(proc, port)?;
            }
        }
        self.paused.retain(|p| p != name);
        Ok(())
    }

    /// Stops one service. The web server and PHP depend on each other and cannot stop alone.
    pub fn stop_service(&mut self, name: &str) -> Result<(), String> {
        if name == "MySQL" {
            let db = self.db.clone().ok_or_else(|| t!("MySQL is off."))?;
            let proc = self.mysql.as_mut().ok_or_else(|| t!("MySQL is off."))?;
            mysql::stop(&mut proc.child, &db);
        } else if let Some(proc) = self.extras.iter_mut().find(|p| p.name == name) {
            proc.shutdown();
        } else {
            return Err(t!("The web server and PHP cannot be stopped alone; use the main button to stop everything."));
        }
        if !self.paused.iter().any(|p| p == name) {
            self.paused.push(name.to_string());
        }
        Ok(())
    }

    /// Refreshes the config after a new project: nginx without downtime, Apache with a quick restart.
    /// Rewrites the web server config for the current project list and reloads it. `project_php`:
    /// the projects' PHP choices as saved (a new project on an already running version needs it).
    pub fn reload_with(&mut self, project_php: &BTreeMap<String, String>) -> Result<(), String> {
        self.settings.project_php = project_php.clone();
        self.reload()
    }

    pub fn set_ssl_projects(&mut self, projects: &BTreeSet<String>) {
        self.settings.ssl_projects = projects.clone();
    }

    pub fn set_proxy(&mut self, proxy: &BTreeMap<String, u16>) {
        self.settings.proxy = proxy.clone();
    }

    pub fn reload(&mut self) -> Result<(), String> {
        write_web_conf(&self.home, &self.settings)?;
        if self.settings.web == "apache" {
            return self.web.respawn(&self.job);
        }
        let status = nginx_cmd(&self.home, &nginx_dir(&self.home, &self.settings))
            .args(["-s", "reload"])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err(t!("nginx could not be reloaded.")) }
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        // Killing the master leaves the worker running on Windows; ask nginx to stop itself first.
        if self.settings.web != "apache" && self.web.alive() {
            let _ = nginx_cmd(&self.home, &nginx_dir(&self.home, &self.settings)).args(["-s", "stop"]).status();
            for _ in 0..30 {
                if !self.web.alive() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        kill_tree(&mut self.web.child);
        for proc in &mut self.php {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
        for proc in &mut self.extras {
            proc.shutdown();
        }
        // The database is never killed outright (the number one cause of corrupted tables).
        if let (Some(proc), Some(db)) = (&mut self.mysql, &self.db) {
            mysql::stop(&mut proc.child, db);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TLD: &str = "slw";
    use std::io::{Read, Write};

    #[test]
    fn names() {
        assert!(valid_name("blog-2"));
        for bad in ["", "-a", "a-", "A", "a b", "a.b", "..", "a\nb", "ş", "a';b"] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn server_profile_lines() {
        let p = parse_profile(
            "; live server\nmemory_limit = 128M\nDisable_Functions = \"exec,shell_exec\"\n\nextensions = curl, gd, intl\n",
        )
        .unwrap();
        assert_eq!(p.get("memory_limit").map(String::as_str), Some("128M"));
        assert_eq!(p.get("disable_functions").map(String::as_str), Some("exec,shell_exec"));
        assert_eq!(p.get("extensions").map(String::as_str), Some("curl, gd, intl"));
        assert!(parse_profile("extension_dir = C:/x").is_err());
        assert!(parse_profile("memory_limit 128M").is_err());
        assert_eq!(ini_value("128M"), "128M");
        assert_eq!(ini_value("exec,shell_exec"), "\"exec,shell_exec\"");
        assert_eq!(normalize_ext("Zend OPcache"), "opcache");
        assert_eq!(normalize_ext("php_pdo_mysql.dll"), "pdo_mysql");
    }

    #[test]
    fn favorites_are_saved_and_listed_first() {
        let dir = std::env::temp_dir().join(format!("locarust-favorite-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::load(&dir);
        s.favorites.insert("shop".into());
        s.ssl_projects.insert("shop".into());
        s.save(&dir).unwrap();
        let back = Settings::load(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert!(back.favorites.contains("shop") && back.ssl_projects.contains("shop"));
        let mut names = ["api", "blog", "shop"].map(String::from);
        back.favorites_first(&mut names);
        assert_eq!(names, ["shop", "api", "blog"]);
    }

    #[test]
    fn a_server_profile_gets_its_own_pool() {
        let dir = std::env::temp_dir().join(format!("locarust-profile-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::load(&dir);
        s.php = "php-8.3".into();
        s.server.insert("shop".into(), BTreeMap::from([("memory_limit".into(), "128M".into())]));
        s.save(&dir).unwrap();
        let mut back = Settings::load(&dir);
        fs::remove_dir_all(&dir).unwrap();
        back.php = "php-8.3".into(); // not installed here, so loading drops it
        assert_eq!(back.server.get("shop").and_then(|p| p.get("memory_limit")).map(String::as_str), Some("128M"));
        assert_eq!(back.pool_id("shop"), "php-8.3@shop");
        assert_eq!(back.pool_id("blog"), "php-8.3");
        assert_eq!(pool_version("php-8.3@shop"), "php-8.3");
    }

    #[test]
    fn projects_folder_rules() {
        let home = Path::new("C:\\Locarust");
        for ok in ["D:\\Sites", "d:/Sites/My Work", "E:\\a\\b\\", "D:\\", "d:/", "C:\\Locarust\\www", "C:\\Users\\Ali\\Projects"] {
            assert!(valid_www(home, ok), "{ok}");
        }
        for bad in [
            "", "www", "D:", "D:x", "\\\\server\\share", "D:\\Sites\\..\\x", "D:\\a\"b", "D:\\a;b", "D:\\a{b}", "D:\\a$b",
            "C:\\", "C:\\Locarust", "C:\\Locarust\\bin", "c:\\locarust\\data\\x", "D:\\x ",
        ] {
            assert!(!valid_www(home, bad), "{bad}");
        }
    }

    #[test]
    fn a_profile_that_only_describes_the_server_needs_no_pool() {
        let mut s = Settings { php: "php-8.3.1".into(), ..Default::default() };
        let profile = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        s.server.insert("shop".into(), profile(&[("php", "8.2"), ("php_version", "8.2.1"), ("writable", "storage"), ("readonly", "")]));
        assert!(!s.own_pool("shop") && s.pool_id("shop") == "php-8.3.1");
        s.server.get_mut("shop").unwrap().insert("memory_limit".into(), "128M".into());
        assert!(s.own_pool("shop") && s.pool_id("shop") == "php-8.3.1@shop");
        assert!(!s.own_pool("blog"));
    }

    #[test]
    fn projects_folder_is_saved() {
        // Not through Settings::load: it sets the process-wide folder that parallel tests read.
        let s = Settings { www: "D:\\Sites".into(), ..Default::default() };
        assert_eq!(s.to_json()["www"], "D:\\Sites");
    }

    #[test]
    fn https_for_one_project() {
        let dir = std::env::temp_dir().join(format!("locarust-https-one-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::load(&dir);
        s.ssl_projects.insert("shop".into());
        s.project_php.insert("shop".into(), "php-8.3".into());
        s.save(&dir).unwrap();
        let back = Settings::load(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert!(back.ssl_projects.contains("shop") && back.project_php.contains_key("shop"));
        assert!(back.https("shop") && !back.https("blog") && back.any_https());
        assert!(back.url("shop").starts_with("https://") && back.url("blog").starts_with("http://"));
        assert!(nginx_site(&dir, &back, "shop").contains(" ssl;"));
        assert!(!nginx_site(&dir, &back, "blog").contains(" ssl;"));
    }

    #[test]
    fn proxy_to_a_dev_server() {
        let dir = std::env::temp_dir().join(format!("locarust-proxy-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::load(&dir);
        s.proxy.insert("app".into(), 5173);
        s.save(&dir).unwrap();
        let back = Settings::load(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(back.proxy.get("app"), Some(&5173));
        let site = nginx_site(&dir, &back, "app");
        assert!(site.contains("server [::1]:5173 backup;") && site.contains("proxy_pass http://lr_proxy_app;"));
        assert!(!site.contains("fastcgi_pass"));
        assert!(nginx_site(&dir, &back, "blog").contains("fastcgi_pass"));
        assert!(crate::services::apache_site(&dir, &back, "app").contains("BalancerMember \"http://127.0.0.1:5173\" upgrade=websocket"));
    }

    #[test]
    fn version_order() {
        assert!(version_key("php-8.5.10-nts") > version_key("php-8.5.9-nts"));
    }

    #[test]
    fn hosts_edit_keeps_foreign_lines() {
        let dir = std::env::temp_dir().join(format!("locarust-hosts-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hosts");
        let original = b"# comment \xfe\r\n127.0.0.1 old.test\r\n# 127.0.0.1 blog.slw";
        fs::write(&path, original).unwrap();
        let blog = vec!["blog.slw".to_string()];
        edit_hosts(&path, &blog, &[]).unwrap();
        edit_hosts(&path, &blog, &[]).unwrap();
        let new = fs::read(&path).unwrap();
        assert!(new.starts_with(original));
        assert_eq!(&new[original.len()..], b"\r\n127.0.0.1 blog.slw # locarust\r\n");
        assert!(edit_hosts(&path, &["a b".to_string()], &[]).is_err());
        // Removal only drops our line; the commented-out blog.slw stays.
        edit_hosts(&path, &[], &blog).unwrap();
        let after = fs::read(&path).unwrap();
        let backup = fs::read(dir.join("hosts.locarust.bak")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(backup, original);
        assert_eq!(after, [&original[..], b"\r\n"].concat());
    }

    fn get(port: u16, host: &str, path: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n").unwrap();
        let mut body = String::new();
        s.read_to_string(&mut body).unwrap();
        body
    }

    /// Needs a real MySQL: first setup, project+DB backup, delete, restore, graceful shutdown.
    #[test]
    #[ignore]
    fn mysql_backup_roundtrip() {
        let home = home();
        let mut s = Settings::load(&home);
        assert!(!s.mysql.is_empty(), "no version under bin/mysql");
        s.port = 18081;
        s.db_port = 13306;
        let name = format!("bk-{}", std::process::id());
        let database = mysql::db_name(&name);
        // An orphan mysqld as if left from an earlier session: Stack must shut it down cleanly and start.
        let dir = home.join("bin/mysql").join(&s.mysql);
        let ini = mysql::prepare(&home, &dir, &s.mysql, s.db_port, "").unwrap();
        let mut orphan = mysql::command(&dir, &ini).spawn().unwrap();
        mysql::wait_ready(&mut orphan, s.db_port).unwrap();
        let stack = Stack::start(&home, &s).unwrap();
        assert!(orphan.try_wait().unwrap().is_some(), "orphan mysqld still running");
        let log = fs::read_to_string(home.join("logs/mysql-error.log")).unwrap();
        assert!(log.contains("Shutdown complete"), "orphan mysqld was killed, not shut down");
        let db = stack.db.clone().unwrap();
        create_php_project(&home, &name, &s, true).unwrap();
        db.create(&database).unwrap();
        db.query(&format!("CREATE TABLE `{database}`.t (x INT); INSERT INTO `{database}`.t VALUES (42)")).unwrap();

        let zip = crate::backup::backup_project(&home, &name, Some(&db), &|_, _| {}).unwrap();
        fs::remove_dir_all(www_dir(&home).join(&name)).unwrap();
        db.query(&format!("DROP DATABASE `{database}`")).unwrap();
        let zip_name = zip.file_name().unwrap().to_string_lossy().into_owned();
        crate::backup::restore(&home, &zip_name, Some(&db)).unwrap();
        // Must not overwrite what exists.
        assert!(crate::backup::restore(&home, &zip_name, Some(&db)).is_err());

        assert!(www_dir(&home).join(&name).join("public/index.php").is_file());
        assert_eq!(db.query(&format!("SELECT x FROM `{database}`.t")).unwrap().trim(), "42");

        fs::remove_dir_all(www_dir(&home).join(&name)).unwrap();
        db.query(&format!("DROP DATABASE `{database}`")).unwrap();
        fs::remove_file(&zip).unwrap();
        drop(stack);
        assert!(!port_busy(13306), "MySQL did not stop");
        let log = fs::read_to_string(home.join("logs/mysql-error.log")).unwrap();
        assert!(log.lines().rev().take(3).any(|l| l.contains("Shutdown complete")), "not a graceful shutdown");
    }

    /// Per-project PHP: two projects, two versions, each site answers with its own.
    #[test]
    #[ignore]
    fn per_project_php() {
        let home = home();
        let all = versions(&home, "php");
        assert!(all.len() >= 2, "needs at least two PHP versions");
        let mut s = Settings::load(&home);
        s.port = 18082;
        s.mysql = String::new();
        s.php = all[0].clone();
        let (a, b) = (format!("pa-{}", std::process::id()), format!("pb-{}", std::process::id()));
        create_php_project(&home, &a, &s, false).unwrap();
        create_php_project(&home, &b, &s, false).unwrap();
        s.project_php.insert(b.clone(), all[1].clone());
        let result = std::panic::catch_unwind(|| {
            let _stack = Stack::start(&home, &s).unwrap();
            for (name, php) in [(&a, &all[0]), (&b, &all[1])] {
                let page = get(s.port, &format!("{name}.{TLD}"), "/");
                let number = php.split('-').nth(1).unwrap();
                assert!(page.contains(&format!("PHP {number}")), "{name} -> {php}: {page}");
            }
        });
        fs::remove_dir_all(www_dir(&home).join(&a)).unwrap();
        fs::remove_dir_all(www_dir(&home).join(&b)).unwrap();
        assert!(result.is_ok());
    }

    /// Needs a real MySQL: a project's own account is created, limited to its database, its
    /// password changes, and it is removed with the database.
    #[test]
    #[ignore]
    fn project_database_user() {
        let home = home();
        let mut s = Settings::load(&home);
        assert!(!s.mysql.is_empty(), "no version under bin/mysql");
        s.port = 18086;
        s.db_port = 13307;
        // An empty projects folder: only the database matters here.
        let folder = std::env::temp_dir().join(format!("locarust-pu-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        set_www(&folder.to_string_lossy());
        let stack = Stack::start(&home, &s).unwrap();
        let db = stack.db.clone().unwrap();
        let (mine, other) = (format!("pu_{}", std::process::id()), format!("po_{}", std::process::id()));
        let twin = mine.replacen('_', "x", 1);
        for d in [&mine, &other, &twin] {
            db.create(d).unwrap();
        }
        let sign_in = |user: &str, password: &str, sql: &str| {
            let mut cmd = Command::new(mysql::tool(&db.dir, &["mariadb.exe", "mysql.exe"]));
            cmd.args(["--host=127.0.0.1", &format!("--port={}", db.port), &format!("--user={user}"), "--batch", "-e", sql]).env("MYSQL_PWD", password);
            hidden(&mut cmd).output().unwrap().status.success()
        };
        let result = std::panic::catch_unwind(|| {
            assert!(!db.has_project_user(&mine));
            assert_eq!(db.set_project_user(&mine, "First1pass").unwrap(), mine);
            assert!(db.has_project_user(&mine));
            assert!(sign_in(&mine, "First1pass", &format!("CREATE TABLE `{mine}`.t (x INT); SELECT * FROM `{mine}`.t")));
            // Neither another database nor one the "_" of its name would match as a wildcard.
            for foreign in [&other, &twin] {
                assert!(!sign_in(&mine, "First1pass", &format!("CREATE TABLE `{foreign}`.t (x INT)")), "{foreign}");
            }
            assert!(!sign_in(&mine, "wrong", "SELECT 1"));
            db.set_project_user(&mine, "Second2pass").unwrap();
            assert!(!sign_in(&mine, "First1pass", "SELECT 1") && sign_in(&mine, "Second2pass", "SELECT 1"));
            assert!(db.set_project_user("root", "x").is_err() && db.set_project_user(&mine, "").is_err() && db.set_project_user(&mine, "a b").is_err());
            db.drop_project_user(&mine);
            assert!(!db.has_project_user(&mine) && !sign_in(&mine, "Second2pass", "SELECT 1"));
        });
        for d in [&mine, &other, &twin] {
            let _ = db.query(&format!("DROP DATABASE `{d}`"));
        }
        db.drop_project_user(&mine);
        drop(stack);
        set_www("");
        let _ = fs::remove_dir_all(&folder);
        assert!(result.is_ok());
    }

    /// A projects folder outside Locarust: projects are found there and served by nginx.
    #[test]
    #[ignore]
    fn custom_projects_folder() {
        let home = home();
        let folder = std::env::temp_dir().join(format!("locarust-sites-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut s = Settings::load(&home);
        s.port = 18085;
        s.mysql = String::new();
        s.www = folder.to_string_lossy().into_owned();
        assert!(valid_www(&home, &s.www));
        set_www(&s.www);
        let name = format!("cf-{}", std::process::id());
        create_php_project(&home, &name, &s, false).unwrap();
        let result = std::panic::catch_unwind(|| {
            assert_eq!(projects(&home), vec![name.clone()]);
            let _stack = Stack::start(&home, &s).unwrap();
            let page = get(s.port, &format!("{name}.{TLD}"), "/");
            assert!(page.contains("is working"), "{page}");
            // http://localhost lists the chosen folder.
            assert!(get(s.port, "localhost", "/").contains(&name));
        });
        set_www("");
        let _ = fs::remove_dir_all(&folder);
        assert!(result.is_ok());
        assert!(!projects(&home).contains(&name));
    }

    /// Internet + real services: downloads Apache, Redis, Memcached, Mailpit;
    /// needs a PostgreSQL under bin/postgresql. `cargo test full_stack -- --ignored`
    #[test]
    #[ignore]
    fn full_stack_with_apache_and_extras() {
        let home = home();
        for (id, folder) in [("apache", "httpd-2.4.71"), ("redis", "redis-8.12.0"), ("memcached", "memcached-1.6.8"), ("mailpit", "mailpit-1.34.1")] {
            crate::catalog::install(&home, id, folder).unwrap();
        }
        let mut s = Settings::load(&home);
        s.web = "apache".into();
        s.apache = "httpd-2.4.71".into();
        s.mysql = String::new();
        s.postgresql = versions(&home, "postgresql").first().cloned().expect("no PostgreSQL");
        s.redis = "redis-8.12.0".into();
        s.memcached = "memcached-1.6.8".into();
        s.mailpit = "mailpit-1.34.1".into();
        s.port = 18084;
        s.pg_port = 15432;
        s.redis_port = 16379;
        s.memcached_port = 21211;
        s.mail_port = 18025;
        s.smtp_port = 11025;
        let name = format!("ap-{}", std::process::id());
        create_php_project(&home, &name, &s, false).unwrap();
        let result = std::panic::catch_unwind(|| {
            let stack = Stack::start(&home, &s).unwrap();
            let page = get(s.port, &format!("{name}.{TLD}"), "/");
            assert!(page.contains("PHP "), "Apache did not serve PHP: {page}");
            assert!(get(s.port, &format!("{name}.{TLD}"), "/locarust.txt").contains(" 403 "));
            for port in [s.pg_port, s.redis_port, s.memcached_port, s.mail_port, s.smtp_port] {
                assert!(port_busy(port), "{port} not listening");
            }
            drop(stack);
            for port in [s.port, s.pg_port, s.redis_port, s.memcached_port, s.mail_port] {
                assert!(!port_busy(port), "{port} still open");
            }
        });
        fs::remove_dir_all(www_dir(&home).join(&name)).unwrap();
        assert!(result.is_ok());
        // A child process writes the last line while exiting; allow a few seconds.
        let shut = (0..30).any(|_| {
            let log = String::from_utf8_lossy(&fs::read(home.join("logs/postgresql.log")).unwrap_or_default()).into_owned();
            let done = log.trim_end().ends_with("database system is shut down");
            if !done {
                std::thread::sleep(Duration::from_millis(100));
            }
            done
        });
        assert!(shut, "PostgreSQL did not shut down cleanly");
    }

    /// Local HTTPS: nginx and Apache serve PHP over https with the project certificate.
    #[test]
    #[ignore]
    fn https_on_nginx_and_apache() {
        let home = home();
        let mut s = Settings::load(&home);
        s.mysql = String::new();
        s.postgresql = String::new();
        s.redis = String::new();
        s.memcached = String::new();
        s.mailpit = String::new();
        s.ssl = true;
        s.port = 18085;
        s.https_port = 18443;
        let name = format!("tls-{}", std::process::id());
        create_php_project(&home, &name, &s, false).unwrap();
        let result = std::panic::catch_unwind(|| {
            for web in ["nginx", "apache"] {
                let s = Settings { web: web.into(), ..s.clone() };
                let _stack = Stack::start(&home, &s).unwrap();
                let url = format!("https://{name}.{TLD}:{}/", s.https_port);
                let out = Command::new(crate::update::system32("curl.exe"))
                    .args(["-sk", "--resolve", &format!("{name}.{TLD}:{}:127.0.0.1", s.https_port), &url])
                    .output()
                    .unwrap();
                let body = String::from_utf8_lossy(&out.stdout);
                assert!(body.contains("PHP "), "{web} https: {body}");
                // http://localhost lists the www folder on both servers.
                let index = get(s.port, "localhost", "/");
                assert!(index.contains(&format!("{name}/")) && index.contains("Index of"), "{web} localhost: {index}");
            }
        });
        fs::remove_dir_all(www_dir(&home).join(&name)).unwrap();
        assert!(result.is_ok());
    }

    /// Needs real nginx + PHP: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn end_to_end() {
        let home = home();
        let mut settings = Settings::load(&home);
        settings.port = 18080;
        let name = format!("e2e-{}", std::process::id());
        create_php_project(&home, &name, &settings, false).unwrap();
        let result = std::panic::catch_unwind(|| {
            for php in versions(&home, "php") {
                let s = Settings { php: php.clone(), mysql: String::new(), ..settings.clone() };
                let _stack = Stack::start(&home, &s).unwrap();
                let host = format!("{name}.{TLD}");
                let page = get(s.port, &host, "/");
                let number = php.split('-').nth(1).unwrap();
                assert!(page.contains(&format!("PHP {number}")), "{php}: {page}");
                for secret in ["/locarust.txt", "/LOCARUST.TXT", "/.env"] {
                    assert!(get(s.port, &host, secret).contains(" 403 "), "{secret}");
                }
                assert!(get(s.port, "unknown.slw", "/").contains(" 404 "));
            }
        });
        fs::remove_dir_all(www_dir(&home).join(&name)).unwrap();
        assert!(result.is_ok());
        assert!(!port_busy(18080), "nginx did not stop");
    }
}
