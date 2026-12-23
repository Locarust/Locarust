//! Cloning projects and databases from Laragon, XAMPP and WampServer.
//!
//! The source install is only ever read: project folders are copied, and databases are dumped
//! from the running server or, when it is stopped (or crashed), from a server started on a *copy*
//! of its data folder. Each database is checked after the import: tables, views, routines,
//! triggers, events and the exact row count of every table.

use crate::core::{self, detect_stack, dir_size, io, projects, valid_name, version_key, write, www_dir, Settings};
use crate::mysql::{pipe_sql, tool, Db};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Write as _};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SYSTEM_DBS: &[&str] = &["information_schema", "mysql", "performance_schema", "sys"];
/// Not ticked by default: XAMPP's own pages and the databases of phpMyAdmin / tests.
const XAMPP_EXTRAS: &[&str] = &["dashboard", "img", "webalizer", "xampp", "forbidden", "restricted"];
const QUIET_DBS: &[&str] = &["phpmyadmin", "test"];
/// Accounts of the server itself; never copied.
const SKIP_USERS: &[&str] = &["root", "", "mysql.sys", "mysql.session", "mysql.infoschema", "mariadb.sys", "PUBLIC", "pma", IMPORT_USER];
/// Temporary account created inside a *copy* of a data folder, so it can be read without knowing root's password.
const IMPORT_USER: &str = "locarust_import";
/// Privileges both MySQL and MariaDB know, as in mysql.db / mysql.user columns.
const PRIVILEGES: &[(&str, &str)] = &[
    ("Select_priv", "SELECT"), ("Insert_priv", "INSERT"), ("Update_priv", "UPDATE"), ("Delete_priv", "DELETE"),
    ("Create_priv", "CREATE"), ("Drop_priv", "DROP"), ("References_priv", "REFERENCES"), ("Index_priv", "INDEX"),
    ("Alter_priv", "ALTER"), ("Create_tmp_table_priv", "CREATE TEMPORARY TABLES"), ("Lock_tables_priv", "LOCK TABLES"),
    ("Execute_priv", "EXECUTE"), ("Create_view_priv", "CREATE VIEW"), ("Show_view_priv", "SHOW VIEW"),
    ("Create_routine_priv", "CREATE ROUTINE"), ("Alter_routine_priv", "ALTER ROUTINE"), ("Event_priv", "EVENT"),
    ("Trigger_priv", "TRIGGER"),
];

pub type Progress<'a> = &'a dyn Fn(Option<u64>, String);

// ---------- what a source install holds ----------

pub struct Server {
    pub id: String,
    pub mariadb: bool,
    pub version: String,
    /// Version folder: bin\mysqld.exe, bin\mysqldump.exe...
    pub bin: PathBuf,
    pub data: PathBuf,
    /// The server's own my.ini (options that must match the data files are taken from it).
    pub ini: Option<PathBuf>,
    pub port: u16,
    pub password: String,
    /// The version the source install uses now.
    pub main: bool,
}

impl Server {
    fn label(&self) -> String {
        format!("{} {}", if self.mariadb { "MariaDB" } else { "MySQL" }, self.version)
    }

    /// Running from this very folder (not another program on the same port).
    fn running(&self) -> bool {
        let bin = self.bin.to_string_lossy().to_lowercase().replace('/', "\\");
        crate::win::port_owner(self.port)
            .and_then(crate::win::exe_path)
            .is_some_and(|p| p.to_string_lossy().to_lowercase().starts_with(&bin))
    }

    /// Databases by their folders (names decoded); the real list comes from SQL at import time.
    fn databases_on_disk(&self) -> Vec<(String, u64)> {
        let mut found: Vec<(String, u64)> = fs::read_dir(&self.data)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| decode_db_folder(&e.file_name().to_string_lossy()))
            .filter(|n| !n.starts_with('#') && !SYSTEM_DBS.contains(&n.to_lowercase().as_str()))
            .map(|n| {
                let size = dir_size(&self.data.join(encode_db_folder(&n)));
                (n, size)
            })
            .collect();
        found.sort();
        found
    }
}

#[derive(Default, Clone)]
pub struct Site {
    pub php: String,
    pub root: Option<PathBuf>,
    pub domains: Vec<String>,
}

pub struct Source {
    pub kind: &'static str,
    pub root: PathBuf,
    pub www: PathBuf,
    /// PHP version the install uses ("8.3.30"), when known.
    pub php: String,
    pub servers: Vec<Server>,
    /// Web server settings per www folder (lowercase), from its virtual hosts.
    pub sites: BTreeMap<String, Site>,
}

impl Source {
    fn label(&self) -> &'static str {
        match self.kind {
            "laragon" => "Laragon",
            "xampp" => "XAMPP",
            _ => "WampServer",
        }
    }

    fn folders(&self) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(&self.www)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect();
        found.sort_by_key(|n| n.to_lowercase());
        found
    }
}

fn kind_of(root: &Path) -> Option<&'static str> {
    if root.join("laragon.exe").is_file() {
        Some("laragon")
    } else if root.join("xampp-control.exe").is_file() || (root.join("htdocs").is_dir() && root.join("mysql/bin").is_dir()) {
        Some("xampp")
    } else if root.join("wampmanager.exe").is_file() || root.join("wampmanager.conf").is_file() {
        Some("wamp")
    } else {
        None
    }
}

/// Laragon, XAMPP and WampServer installs in their usual folders on any drive.
pub fn detect() -> Vec<Value> {
    let mut found = Vec::new();
    for drive in b'C'..=b'Z' {
        for name in ["laragon", "xampp", "wamp64", "wamp"] {
            let root = PathBuf::from(format!("{}:\\{name}", drive as char));
            if let Some(kind) = kind_of(&root) {
                found.push(json!({ "kind": kind, "root": root.display().to_string() }));
            }
        }
    }
    found
}

pub fn scan(root: &Path) -> Result<Source, String> {
    match kind_of(root) {
        Some("laragon") => Ok(laragon(root)),
        Some("xampp") => Ok(xampp(root)),
        Some(_) => Ok(wamp(root)),
        None => Err(t!("No Laragon, XAMPP or WampServer was found in {path}.", path = root.display())),
    }
}

fn read(path: &Path) -> String {
    fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    let quoted = v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')));
    if quoted { v[1..v.len() - 1].to_string() } else { v.to_string() }
}

/// A value from an ini file: [section] key = value (names compared without case; - and _ alike).
fn ini(text: &str, section: &str, key: &str) -> Option<String> {
    let norm = |s: &str| s.trim().to_lowercase().replace('-', "_");
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = norm(line.trim_matches(['[', ']'])) == norm(section);
        } else if inside && !line.starts_with(['#', ';']) {
            if let Some((k, v)) = line.split_once('=') {
                if norm(k) == norm(key) {
                    return Some(unquote(v)).filter(|v| !v.is_empty());
                }
            }
        }
    }
    None
}

/// "C:/x", "/xampp/x" (on the install's drive) or a path relative to `base`.
fn abs(base: &Path, value: &str) -> PathBuf {
    let v = value.trim().replace('/', "\\");
    if v.len() >= 2 && v.as_bytes()[1] == b':' {
        PathBuf::from(v)
    } else if v.starts_with('\\') {
        let drive: String = base.to_string_lossy().chars().take(2).collect();
        PathBuf::from(format!("{drive}{v}"))
    } else {
        base.join(v)
    }
}

/// "php-8.3.30-Win32-vs16-x64" / "php8.3.30" -> "8.3.30".
fn ver3(name: &str) -> String {
    version_key(name).iter().take(3).map(u32::to_string).collect::<Vec<_>>().join(".")
}

fn same_path(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\").trim_end_matches('\\').to_string();
    n(a) == n(b)
}

/// (version, MariaDB?) from `mysqld --version`.
fn server_version(bin: &Path) -> Option<(String, bool)> {
    let exe = tool(bin, &["mariadbd.exe", "mysqld.exe"]);
    let out = core::service(&exe).arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let after = text.split(" Ver ").nth(1)?;
    Some((ver3(after.split_whitespace().next()?), text.contains("MariaDB")))
}

fn php_version(exe: &Path) -> String {
    let out = exe.is_file().then(|| core::service(exe).args(["-n", "-r", "echo PHP_VERSION;"]).output().ok()).flatten();
    out.map(|o| ver3(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

fn server(id: String, bin: PathBuf, data: PathBuf, ini_file: Option<PathBuf>, port: u16, password: String, main: bool) -> Option<Server> {
    if !data.is_dir() || !tool(&bin, &["mariadbd.exe", "mysqld.exe"]).is_file() {
        return None;
    }
    let folder = bin.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let (version, mariadb) = server_version(&bin).unwrap_or_else(|| (ver3(&folder), folder.contains("mariadb")));
    Some(Server { id, mariadb, version, bin, data, ini: ini_file.filter(|p| p.is_file()), port, password, main })
}

fn laragon(root: &Path) -> Source {
    let conf = read(&root.join("usr/laragon.ini"));
    let www = ini(&conf, "apache", "DocumentRoot").or_else(|| ini(&conf, "nginx", "DocumentRoot")).map(|v| abs(root, &v)).unwrap_or_else(|| root.join("www"));
    let data = ini(&conf, "preferences", "DataDir").map(|v| abs(root, &v)).unwrap_or_else(|| root.join("data"));
    let port = ini(&conf, "mysql", "Port").and_then(|p| p.parse().ok()).unwrap_or(3306);
    let password = ini(&conf, "mysql", "MYSQL_ROOT_PASSWORD").unwrap_or_default();
    // mod_php.conf names the PHP Laragon switched to last.
    let php = read(&root.join("etc/apache2/mod_php.conf"))
        .lines()
        .find_map(|l| l.trim().strip_prefix("PHPIniDir").map(|v| ver3(&unquote(v).rsplit(['/', '\\']).next().unwrap_or_default().to_string())))
        .filter(|v| !v.is_empty())
        .or_else(|| ini(&conf, "php", "Version").map(|v| ver3(&v)))
        .unwrap_or_default();
    // One data folder per major.minor (mysql-8.4, mariadb-10.6); the newest binary of that line reads it.
    let binaries: Vec<String> = fs::read_dir(root.join("bin/mysql")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    let chosen = ini(&conf, "mysql", "Version").unwrap_or_default().to_lowercase();
    let mut servers: Vec<Server> = Vec::new();
    for entry in fs::read_dir(&data).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let Some((family, line)) = name.split_once('-') else { continue };
        if !["mysql", "mariadb"].contains(&family) {
            continue;
        }
        let mut matching: Vec<&String> = binaries.iter().filter(|b| b.to_lowercase().starts_with(&format!("{family}-{line}."))).collect();
        matching.sort_by_key(|b| std::cmp::Reverse(version_key(b)));
        let Some(bin) = matching.first() else { continue };
        let bin = root.join("bin/mysql").join(bin);
        let main = !chosen.is_empty() && chosen.starts_with(&format!("{family}-{line}."));
        if let Some(s) = server(name.clone(), bin.clone(), entry.path(), Some(bin.join("my.ini")), port, password.clone(), main) {
            servers.push(s);
        }
    }
    // Without a saved choice, the data folder used last is the current one.
    if !servers.iter().any(|s| s.main) {
        let newest = servers.iter().enumerate().max_by_key(|(_, s)| last_used(&s.data)).map(|(i, _)| i);
        if let Some(i) = newest {
            servers[i].main = true;
        }
    }
    let mut sites = BTreeMap::new();
    for dir in ["etc/apache2/sites-enabled", "etc/nginx/sites-enabled"] {
        for file in fs::read_dir(root.join(dir)).into_iter().flatten().flatten() {
            let text = read(&file.path());
            let hosts = if dir.contains("nginx") { nginx_vhosts(&text) } else { apache_vhosts(&text, &BTreeMap::new()) };
            add_sites(&mut sites, &www, hosts, root);
        }
    }
    Source { kind: "laragon", root: root.to_path_buf(), www, php, servers, sites }
}

fn last_used(data: &Path) -> std::time::SystemTime {
    fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok()?.modified().ok())
        .max()
        .unwrap_or(std::time::UNIX_EPOCH)
}

fn xampp(root: &Path) -> Source {
    let httpd = read(&root.join("apache/conf/httpd.conf"));
    let www = directive(&httpd, "DocumentRoot").map(|v| abs(root, &v)).unwrap_or_else(|| root.join("htdocs"));
    let php = php_version(&root.join("php/php.exe"));
    let my = root.join("mysql/bin/my.ini");
    let my_text = read(&my);
    let data = ini(&my_text, "mysqld", "datadir").map(|v| abs(root, &v)).unwrap_or_else(|| root.join("mysql/data"));
    let port = ini(&my_text, "mysqld", "port").and_then(|p| p.parse().ok()).unwrap_or(3306);
    // phpMyAdmin is the only place XAMPP keeps root's password.
    let password = read(&root.join("phpMyAdmin/config.inc.php"))
        .lines()
        .filter(|l| !l.trim_start().starts_with(['/', '#', '*']))
        .find_map(|l| l.split_once("['password']").map(|(_, v)| v.to_string()))
        .and_then(|v| quoted(v.split_once('=')?.1))
        .unwrap_or_default();
    let servers = server("mysql".into(), root.join("mysql"), data, Some(my), port, password, true).into_iter().collect();
    let mut sites = BTreeMap::new();
    let hosts = apache_vhosts(&read(&root.join("apache/conf/extra/httpd-vhosts.conf")), &BTreeMap::new());
    add_sites(&mut sites, &www, hosts, root);
    Source { kind: "xampp", root: root.to_path_buf(), www, php, servers, sites }
}

fn wamp(root: &Path) -> Source {
    let conf = read(&root.join("wampmanager.conf"));
    let www = root.join("www");
    let php = ini(&conf, "php", "phpVersion").map(|v| ver3(&v)).unwrap_or_default();
    let mut servers = Vec::new();
    for (family, version_key_name, port_key) in [("mysql", "mysqlVersion", "mysqlPortUsed"), ("mariadb", "mariadbVersion", "mariaPortUsed")] {
        let active = ini(&conf, family, version_key_name).unwrap_or_default();
        let default_port = ini(&conf, family, port_key).and_then(|p| p.parse().ok()).unwrap_or(3306);
        for entry in fs::read_dir(root.join("bin").join(family)).into_iter().flatten().flatten() {
            let bin = entry.path();
            let my = bin.join("my.ini");
            let text = read(&my);
            let data = ini(&text, "mysqld", "datadir").map(|v| abs(root, &v)).unwrap_or_else(|| bin.join("data"));
            let port = ini(&text, "mysqld", "port").and_then(|p| p.parse().ok()).unwrap_or(default_port);
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let main = !active.is_empty() && name == format!("{family}{}", active.to_lowercase());
            if let Some(s) = server(name, bin, data, Some(my), port, String::new(), main) {
                servers.push(s);
            }
        }
    }
    let apache = ini(&conf, "apache", "apacheVersion").unwrap_or_default();
    let apache_dir = fs::read_dir(root.join("bin/apache"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| apache.is_empty() || p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&apache)));
    let mut defines = BTreeMap::new();
    defines.insert("INSTALL_DIR".to_string(), core::slash(root));
    let mut sites = BTreeMap::new();
    if let Some(dir) = apache_dir {
        let hosts = apache_vhosts(&read(&dir.join("conf/extra/httpd-vhosts.conf")), &defines);
        add_sites(&mut sites, &www, hosts, root);
    }
    Source { kind: "wamp", root: root.to_path_buf(), www, php, servers, sites }
}

/// First `Directive "value"` line of an Apache config.
fn directive(text: &str, name: &str) -> Option<String> {
    text.lines().map(str::trim).find_map(|l| {
        let (word, rest) = l.split_once(char::is_whitespace)?;
        word.eq_ignore_ascii_case(name).then(|| unquote(rest))
    })
}

/// The first quoted string in `text` ('...' or "...").
fn quoted(text: &str) -> Option<String> {
    let start = text.find(['\'', '"'])?;
    let q = text[start..].chars().next()?;
    let rest = &text[start + 1..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next()?),
            c if c == q => return Some(out),
            c => out.push(c),
        }
    }
    None
}

pub struct Vhost {
    root: String,
    names: Vec<String>,
    php: String,
}

/// <VirtualHost> blocks: DocumentRoot, ServerName/ServerAlias and Wamp's per-site PHP
/// (Define FCGIPHPVERSION). Define/${NAME} are expanded as Laragon and Wamp use them.
fn apache_vhosts(text: &str, defines: &BTreeMap<String, String>) -> Vec<Vhost> {
    let mut defines = defines.clone();
    let mut current: Option<Vhost> = None;
    let mut found = Vec::new();
    for raw in text.lines() {
        let mut line = raw.trim().to_string();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        for (k, v) in &defines {
            line = line.replace(&format!("${{{k}}}"), v);
        }
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((&line, ""));
        let word = word.to_lowercase();
        match word.as_str() {
            "define" => {
                let (k, v) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
                if let Some(host) = current.as_mut().filter(|_| k.eq_ignore_ascii_case("FCGIPHPVERSION")) {
                    host.php = ver3(&unquote(v));
                }
                defines.insert(k.to_string(), unquote(v));
            }
            w if w.starts_with("<virtualhost") => current = Some(Vhost { root: String::new(), names: Vec::new(), php: String::new() }),
            "</virtualhost>" => found.extend(current.take()),
            "documentroot" => {
                if let Some(h) = current.as_mut() {
                    h.root = unquote(rest);
                }
            }
            "servername" | "serveralias" => {
                if let Some(h) = current.as_mut() {
                    h.names.extend(rest.split([' ', ',', '\t']).map(str::trim).filter(|n| !n.is_empty()).map(String::from));
                }
            }
            _ => {}
        }
    }
    found
}

/// A Laragon nginx site file: root and server_name.
fn nginx_vhosts(text: &str) -> Vec<Vhost> {
    let mut host = Vhost { root: String::new(), names: Vec::new(), php: String::new() };
    for line in text.lines().map(str::trim) {
        let line = line.trim_end_matches(';');
        if let Some(v) = line.strip_prefix("root ") {
            host.root = unquote(v);
        } else if let Some(v) = line.strip_prefix("server_name ") {
            host.names.extend(v.split_whitespace().map(String::from));
        }
    }
    if host.root.is_empty() { Vec::new() } else { vec![host] }
}

/// Files each virtual host under the www folder it serves.
fn add_sites(sites: &mut BTreeMap<String, Site>, www: &Path, hosts: Vec<Vhost>, base: &Path) {
    let www_s = www.to_string_lossy().to_lowercase().replace('/', "\\");
    for host in hosts {
        let root = abs(base, &host.root);
        let root_s = root.to_string_lossy().to_lowercase().replace('/', "\\");
        let Some(rest) = root_s.strip_prefix(&format!("{}\\", www_s.trim_end_matches('\\'))) else { continue };
        let folder = rest.split('\\').next().unwrap_or_default().to_string();
        if folder.is_empty() {
            continue;
        }
        let site = sites.entry(folder).or_insert_with(Site::default);
        if site.root.is_none() {
            site.root = Some(root);
        }
        if site.php.is_empty() {
            site.php = host.php;
        }
        for name in host.names {
            // Laragon adds a nip.io alias and a wildcard; only the real names are useful.
            if !name.contains("nip.io") && !name.starts_with('*') && !site.domains.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                site.domains.push(name);
            }
        }
    }
}

/// MySQL keeps "my-db" in a folder named "my@002ddb".
fn decode_db_folder(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(i) = rest.find('@') {
        out.push_str(&rest[..i]);
        let code = rest.get(i + 1..i + 5).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
        match code {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 5..];
            }
            None => {
                out.push('@');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn encode_db_folder(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c.to_string() } else { format!("@{:04x}", c as u32) })
        .collect()
}

// ---------- names and PHP versions ----------

/// A valid Locarust project name for a source folder: "Comez.dev" -> "comez-dev".
pub fn local_name(folder: &str) -> String {
    let mut out = String::new();
    for c in folder.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ı' => 'i',
            'ö' => 'o',
            'ş' => 's',
            'ü' => 'u',
            'â' | 'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'í' => 'i',
            'ô' | 'ó' => 'o',
            'û' | 'ú' => 'u',
            '\u{307}' => continue, // the dot of a lowercased İ
            c => c,
        };
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut name = out.trim_matches('-').to_string();
    name.truncate(56);
    let name = name.trim_end_matches('-').to_string();
    if name.is_empty() { "project".into() } else { name }
}

fn unique(base: String, taken: &mut HashSet<String>) -> String {
    let mut name = base.clone();
    let mut n = 2;
    while taken.contains(&name) {
        name = format!("{base}-{n}");
        n += 1;
    }
    taken.insert(name.clone());
    name
}

fn catalog_php(home: &Path) -> Vec<String> {
    let catalog = crate::catalog::load(home);
    catalog["components"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["id"] == "php")
        .flat_map(|c| c["versions"].as_array().cloned().unwrap_or_default())
        .filter_map(|v| v["folder"].as_str().map(String::from))
        .collect()
}

/// The PHP for a source version: same major.minor (installed first, then from the catalog),
/// otherwise the closest newer one. (folder, needs installing, same major.minor)
fn php_target(installed: &[String], catalog: &[String], source: &str) -> (String, bool, bool) {
    let mm = |v: &str| version_key(v).into_iter().take(2).collect::<Vec<_>>();
    // version_key of "php-8.3.30-..." starts with 8,3; of "8.3.30" too.
    let want = mm(source);
    if want.len() < 2 {
        return (String::new(), false, true);
    }
    if let Some(f) = installed.iter().find(|f| mm(f) == want) {
        return (f.clone(), false, true);
    }
    if let Some(f) = catalog.iter().find(|f| mm(f) == want) {
        return (f.clone(), true, true);
    }
    let mut all: Vec<&String> = installed.iter().chain(catalog).collect();
    all.sort_by_key(|f| version_key(f));
    match all.iter().find(|f| mm(f) > want).or(all.last()) {
        Some(f) => ((*f).clone(), !installed.contains(f), false),
        None => (String::new(), false, false),
    }
}

// ---------- project database settings ----------

#[derive(Clone, Copy, PartialEq, Debug)]
enum ConfKind {
    /// Laravel and others: DB_HOST, DB_PORT, DB_DATABASE, DB_USERNAME, DB_PASSWORD.
    Env,
    /// Symfony: DATABASE_URL="mysql://user:pass@host:port/db?serverVersion=...".
    EnvUrl,
    /// CodeIgniter 4: database.default.hostname...
    Ci4,
    Wordpress,
    Joomla,
}

#[derive(Clone, Debug)]
pub struct DbConf {
    file: PathBuf,
    kind: ConfKind,
    pub database: String,
    pub user: String,
    pub password: String,
    port: Option<u16>,
}

fn env_get(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (k, v) = line.split_once('=')?;
        if k.trim() != key || line.starts_with('#') {
            return None;
        }
        let v = v.trim();
        Some(if v.starts_with(['"', '\'']) { quoted(v).unwrap_or_default() } else { v.split(" #").next().unwrap_or("").trim().to_string() })
    })
}

/// define('DB_NAME', 'value');
fn php_define(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let t = line.trim_start();
        if t.starts_with("//") || t.starts_with('#') || !t.contains("define") {
            return None;
        }
        let after = t.split_once(&format!("'{key}'")).or_else(|| t.split_once(&format!("\"{key}\"")))?.1;
        quoted(after.split_once(',')?.1)
    })
}

/// Joomla: public $host = 'localhost';
fn php_prop(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let after = line.split_once(&format!("${name}"))?.1.trim_start();
        quoted(after.strip_prefix('=')?)
    })
}

fn split_host(host: &str) -> Option<u16> {
    host.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
}

/// mysql://user:pass@host:port/db?query -> (user, password, host, port, db)
fn parse_db_url(url: &str) -> Option<(String, String, String, Option<u16>, String)> {
    let rest = url.split_once("://")?.1;
    let (auth, rest) = rest.rsplit_once('@').unwrap_or(("", rest));
    let (user, password) = auth.split_once(':').unwrap_or((auth, ""));
    let (hostport, path) = rest.split_once('/').unwrap_or((rest, ""));
    let db = path.split('?').next().unwrap_or("").to_string();
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()),
        None => (hostport.to_string(), None),
    };
    Some((percent_decode(user), percent_decode(password), host, port, percent_decode(&db)))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(b) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// The project's database connection, from the config file of the common frameworks and apps.
pub fn db_config(dir: &Path) -> Option<DbConf> {
    let wp = dir.join("wp-config.php");
    if wp.is_file() {
        let t = read(&wp);
        return Some(DbConf {
            database: php_define(&t, "DB_NAME")?,
            user: php_define(&t, "DB_USER").unwrap_or_default(),
            password: php_define(&t, "DB_PASSWORD").unwrap_or_default(),
            port: php_define(&t, "DB_HOST").as_deref().and_then(split_host),
            kind: ConfKind::Wordpress,
            file: wp,
        });
    }
    let joomla = dir.join("configuration.php");
    if joomla.is_file() {
        let t = read(&joomla);
        if let Some(database) = php_prop(&t, "db") {
            return Some(DbConf {
                database,
                user: php_prop(&t, "user").unwrap_or_default(),
                password: php_prop(&t, "password").unwrap_or_default(),
                port: php_prop(&t, "host").as_deref().and_then(split_host),
                kind: ConfKind::Joomla,
                file: joomla,
            });
        }
    }
    for name in [".env.local", ".env"] {
        let file = dir.join(name);
        let t = read(&file);
        if t.is_empty() {
            continue;
        }
        if let Some(url) = env_get(&t, "DATABASE_URL").filter(|u| u.starts_with("mysql") || u.starts_with("mariadb")) {
            let (user, password, _, port, database) = parse_db_url(&url)?;
            return Some(DbConf { file, kind: ConfKind::EnvUrl, database, user, password, port });
        }
        if let Some(database) = env_get(&t, "DB_DATABASE").filter(|d| !d.is_empty()) {
            let mysql = env_get(&t, "DB_CONNECTION").is_none_or(|c| c == "mysql" || c == "mariadb");
            if mysql {
                return Some(DbConf {
                    database,
                    user: env_get(&t, "DB_USERNAME").unwrap_or_default(),
                    password: env_get(&t, "DB_PASSWORD").unwrap_or_default(),
                    port: env_get(&t, "DB_PORT").and_then(|p| p.parse().ok()),
                    kind: ConfKind::Env,
                    file,
                });
            }
        }
        if let Some(database) = env_get(&t, "database.default.database").filter(|d| !d.is_empty()) {
            return Some(DbConf {
                database,
                user: env_get(&t, "database.default.username").unwrap_or_default(),
                password: env_get(&t, "database.default.password").unwrap_or_default(),
                port: env_get(&t, "database.default.port").and_then(|p| p.parse().ok()),
                kind: ConfKind::Ci4,
                file,
            });
        }
    }
    None
}

/// KEY=value; replaced in place, appended when missing. Quoted only when needed.
fn env_set(text: &str, key: &str, value: &str) -> String {
    let plain = value.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./:@-+,=?&%".contains(&b));
    let value = if plain { value.to_string() } else if value.contains('$') { format!("'{value}'") } else { format!("\"{value}\"") };
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|line| {
            let t = line.trim_start();
            match t.split_once('=') {
                Some((k, _)) if !found && k.trim() == key && !t.starts_with('#') => {
                    found = true;
                    format!("{key}={value}")
                }
                _ => line.to_string(),
            }
        })
        .collect();
    if !found {
        out.push(format!("{key}={value}"));
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut joined = out.join(newline);
    if text.ends_with('\n') || !found {
        joined.push_str(newline);
    }
    joined
}

fn php_escape(v: &str) -> String {
    v.replace('\\', "\\\\").replace('\'', "\\'")
}

/// Replaces the quoted value that follows `marker` on the first line holding it.
fn replace_quoted_after(text: &str, line_has: &dyn Fn(&str) -> bool, after: &str, value: &str) -> String {
    let mut done = false;
    text.split_inclusive('\n')
        .map(|line| {
            if done || !line_has(line) {
                return line.to_string();
            }
            let Some(pos) = line.find(after) else { return line.to_string() };
            let tail = &line[pos + after.len()..];
            let Some(start) = tail.find(['\'', '"']) else { return line.to_string() };
            let q = tail.as_bytes()[start] as char;
            let mut end = None;
            let mut escaped = false;
            for (i, c) in tail[start + 1..].char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    end = Some(start + 1 + i);
                    break;
                }
            }
            let Some(end) = end else { return line.to_string() };
            done = true;
            let cut = pos + after.len();
            format!("{}{}'{}'{}", &line[..cut], &tail[..start], php_escape(value), &tail[end + 1..])
        })
        .collect()
}

fn define_set(text: &str, key: &str, value: &str) -> String {
    let has = move |l: &str| l.contains("define") && (l.contains(&format!("'{key}'")) || l.contains(&format!("\"{key}\"")));
    let marker = if text.contains(&format!("'{key}'")) { format!("'{key}'") } else { format!("\"{key}\"") };
    replace_quoted_after(text, &has, &format!("{marker},"), value)
}

fn prop_set(text: &str, name: &str, value: &str) -> String {
    let var = format!("${name}");
    let has = |l: &str| l.contains(&var) && l.contains('=');
    replace_quoted_after(text, &has, &var, value)
}

/// The new connection details for a cloned project.
pub struct Target<'a> {
    pub port: u16,
    pub root_password: &'a str,
    /// Symfony's serverVersion: "8.4.3" or "mariadb-11.4.14".
    pub server_version: String,
    pub url: String,
}

/// Points the clone's config at Locarust's server: port, and root's password when it signs in as root.
/// Returns what was changed (for the report).
fn adjust_config(conf: &DbConf, target: &Target) -> Result<Vec<String>, String> {
    let old = read(&conf.file);
    let mut text = old.clone();
    let mut changes = Vec::new();
    let port_now = conf.port.unwrap_or(3306);
    let set_port = port_now != target.port;
    let set_password = conf.user == "root" && conf.password != target.root_password;
    let file = conf.file.file_name().unwrap_or_default().to_string_lossy().to_string();
    match conf.kind {
        ConfKind::Env | ConfKind::Ci4 => {
            let (port_key, pass_key) = if conf.kind == ConfKind::Env {
                ("DB_PORT", "DB_PASSWORD")
            } else {
                ("database.default.port", "database.default.password")
            };
            if set_port {
                text = env_set(&text, port_key, &target.port.to_string());
                changes.push(format!("{file}: {port_key} {port_now} → {}", target.port));
            }
            if set_password {
                text = env_set(&text, pass_key, target.root_password);
                changes.push(format!("{file}: {pass_key}"));
            }
            if conf.kind == ConfKind::Env && env_get(&text, "APP_URL").is_some_and(|u| u != target.url) {
                text = env_set(&text, "APP_URL", &target.url);
                changes.push(format!("{file}: APP_URL → {}", target.url));
            }
        }
        ConfKind::EnvUrl => {
            let url = env_get(&text, "DATABASE_URL").unwrap_or_default();
            let (user, password, host, _, database) = parse_db_url(&url).ok_or_else(|| t!("DATABASE_URL could not be read."))?;
            let scheme = url.split("://").next().unwrap_or("mysql");
            let password = if set_password { target.root_password.to_string() } else { password };
            let query: Vec<String> = url
                .split_once('?')
                .map(|(_, q)| q.split('&').map(String::from).collect::<Vec<String>>())
                .unwrap_or_default()
                .into_iter()
                .map(|p| if p.starts_with("serverVersion=") { format!("serverVersion={}", target.server_version) } else { p })
                .collect();
            let auth = if password.is_empty() { percent_encode(&user) } else { format!("{}:{}", percent_encode(&user), percent_encode(&password)) };
            let mut new = format!("{scheme}://{auth}@{host}:{}/{}", target.port, percent_encode(&database));
            if !query.is_empty() {
                new.push('?');
                new.push_str(&query.join("&"));
            }
            if new != url {
                text = env_set(&text, "DATABASE_URL", &new);
                changes.push(format!("{file}: DATABASE_URL"));
            }
        }
        ConfKind::Wordpress | ConfKind::Joomla => {
            let wp = conf.kind == ConfKind::Wordpress;
            let host_now = if wp { php_define(&text, "DB_HOST") } else { php_prop(&text, "host") }.unwrap_or_else(|| "localhost".into());
            if set_port {
                let bare = host_now.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()).map(|(h, _)| h).unwrap_or(&host_now);
                let host = if target.port == 3306 { bare.to_string() } else { format!("{bare}:{}", target.port) };
                text = if wp { define_set(&text, "DB_HOST", &host) } else { prop_set(&text, "host", &host) };
                changes.push(format!("{file}: {} {host_now} → {host}", if wp { "DB_HOST" } else { "$host" }));
            }
            if set_password {
                text = if wp { define_set(&text, "DB_PASSWORD", target.root_password) } else { prop_set(&text, "password", target.root_password) };
                changes.push(format!("{file}: {}", if wp { "DB_PASSWORD" } else { "$password" }));
            }
        }
    }
    if text != old {
        write(&conf.file, &text)?;
    }
    Ok(changes)
}

/// Points a project's config at another database account (user and password only; host, port and
/// database stay). Returns the file that was changed.
pub fn set_login(conf: &DbConf, user: &str, password: &str) -> Result<String, String> {
    let old = read(&conf.file);
    let text = match conf.kind {
        ConfKind::Env => env_set(&env_set(&old, "DB_USERNAME", user), "DB_PASSWORD", password),
        ConfKind::Ci4 => env_set(&env_set(&old, "database.default.username", user), "database.default.password", password),
        ConfKind::EnvUrl => {
            let url = env_get(&old, "DATABASE_URL").unwrap_or_default();
            let (_, _, host, port, database) = parse_db_url(&url).ok_or_else(|| t!("DATABASE_URL could not be read."))?;
            let scheme = url.split("://").next().unwrap_or("mysql");
            let host = port.map_or(host.clone(), |p| format!("{host}:{p}"));
            let mut new = format!("{scheme}://{}:{}@{host}/{}", percent_encode(user), percent_encode(password), percent_encode(&database));
            if let Some((_, query)) = url.split_once('?') {
                new.push('?');
                new.push_str(query);
            }
            env_set(&old, "DATABASE_URL", &new)
        }
        ConfKind::Wordpress => define_set(&define_set(&old, "DB_USER", user), "DB_PASSWORD", password),
        ConfKind::Joomla => prop_set(&prop_set(&old, "user", user), "password", password),
    };
    if text != old {
        write(&conf.file, &text)?;
    }
    Ok(conf.file.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

// ---------- the source database server ----------

enum Conn {
    Tcp(u16),
    Pipe(String),
}

/// A connection to the source server: the running one, or one started on a copy of its data.
struct SourceDb {
    bin: PathBuf,
    mariadb: bool,
    version: Vec<u32>,
    conn: Conn,
    user: String,
    password: String,
    child: Option<Child>,
    copy: Option<PathBuf>,
    /// innodb_force_recovery level that was needed (0: none).
    recovery: u8,
}

impl SourceDb {
    fn cmd(&self, names: &[&str]) -> Command {
        let mut cmd = core::service(&tool(&self.bin, names));
        match &self.conn {
            Conn::Tcp(port) => cmd.args(["--host=127.0.0.1".to_string(), format!("--port={port}")]),
            Conn::Pipe(name) => cmd.args(["--protocol=PIPE".to_string(), format!("--socket={name}")]),
        };
        cmd.arg(format!("--user={}", self.user)).arg("--default-character-set=utf8mb4").env("MYSQL_PWD", &self.password);
        // MySQL 8+ accounts (caching_sha2_password) need the server's key on a pipe; older clients skip it.
        cmd.arg("--loose-get-server-public-key");
        cmd
    }

    fn query(&self, sql: &str) -> Result<String, String> {
        let mut cmd = self.cmd(&["mariadb.exe", "mysql.exe"]);
        cmd.args(["--batch", "--raw", "--skip-column-names"]);
        pipe_sql(cmd, sql)
    }

    fn databases(&self) -> Result<Vec<String>, String> {
        Ok(self.query("SHOW DATABASES")?.lines().map(str::trim).filter(|d| !d.is_empty() && !SYSTEM_DBS.contains(d)).map(String::from).collect())
    }

    fn dump(&self, db: &str, out: &Path) -> Result<(), String> {
        let mut cmd = self.cmd(&["mariadb-dump.exe", "mysqldump.exe"]);
        cmd.args(["--single-transaction", "--quick", "--routines", "--triggers", "--events", "--hex-blob", "--max-allowed-packet=1073741824"]);
        if !self.mariadb && self.version >= vec![5, 6] {
            cmd.arg("--set-gtid-purged=OFF");
        }
        cmd.arg(format!("--result-file={}", out.display())).args(["--databases", db]);
        let out = cmd.stdout(Stdio::null()).output().map_err(|e| format!("mysqldump: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!("mysqldump {db}: {}", String::from_utf8_lossy(&out.stderr).trim()))
        }
    }

    /// The running server when it is up, otherwise a private server on a copy of the data folder
    /// (no network, no password checks, its own pipe). A data folder that will not start, for
    /// example after a crash, is retried with innodb_force_recovery 1 to 6, on the copy only.
    fn open(work: &Path, server: &Server, password: &str, progress: Progress) -> Result<SourceDb, String> {
        let version = version_key(&server.version);
        if server.running() {
            let db = SourceDb { bin: server.bin.clone(), mariadb: server.mariadb, version, conn: Conn::Tcp(server.port), user: "root".into(), password: password.to_string(), child: None, copy: None, recovery: 0 };
            db.query("SELECT 1").map_err(|e| t!("Could not sign in to {server} with the root password given: {error}", server = server.label(), error = e))?;
            return Ok(db);
        }
        let copy = work.join(format!("data-{}", server.id));
        progress(None, t!("Copying the {server} data folder (the original is not touched)…", server = server.label()));
        copy_data(&server.data, &copy, progress)?;
        let pipe = format!("locarust-import-{}-{}", std::process::id(), server.id.replace(|c: char| !c.is_ascii_alphanumeric(), ""));
        let secret = random_password();
        let mut db = SourceDb { bin: server.bin.clone(), mariadb: server.mariadb, version, conn: Conn::Pipe(pipe.clone()), user: IMPORT_USER.into(), password: secret.clone(), child: None, copy: Some(copy.clone()), recovery: 0 };
        let log = work.join(format!("{}-error.log", server.id));
        // Runs at startup with full rights: an account for this import, in the copy only.
        let init = work.join(format!("{}-init.sql", server.id));
        write(&init, &format!(
            "CREATE USER IF NOT EXISTS '{IMPORT_USER}'@'localhost' IDENTIFIED BY '{secret}';
GRANT ALL PRIVILEGES ON *.* TO '{IMPORT_USER}'@'localhost' WITH GRANT OPTION;
"
        ))?;
        let keep = server.ini.as_deref().map(read).unwrap_or_default();
        for level in 0..=6u8 {
            if level > 0 {
                progress(None, t!("{server} did not start; trying recovery mode {level} on the copy…", server = server.label(), level = level));
            }
            let mut cmd = core::service(&tool(&server.bin, &["mariadbd.exe", "mysqld.exe"]));
            // --no-defaults first: the install's own my.ini points at the original data folder.
            cmd.arg("--no-defaults")
                .arg(format!("--basedir={}", core::slash(&server.bin)))
                .arg(format!("--datadir={}", core::slash(&copy)))
                .args(["--skip-networking", "--enable-named-pipe", &format!("--socket={pipe}"), "--event-scheduler=OFF"])
                .args(["--loose-skip-log-bin", "--loose-mysqlx=OFF", "--loose-skip-slave-start", "--loose-skip-replica-start"])
                .arg(format!("--log-error={}", core::slash(&log)))
                .arg(format!("--pid-file={}", core::slash(&work.join(format!("{}.pid", server.id)))))
                .arg(format!("--tmpdir={}", core::slash(work)));
            // Options that must match the data files.
            for key in ["lower_case_table_names", "innodb_page_size", "innodb_data_file_path", "innodb_log_file_size", "innodb_log_files_in_group"] {
                if let Some(v) = ini(&keep, "mysqld", key) {
                    cmd.arg(format!("--loose-{}={v}", key.replace('_', "-")));
                }
            }
            if level > 0 {
                cmd.arg(format!("--innodb-force-recovery={level}"));
            }
            // From level 4 InnoDB is read-only and the account cannot be created: no password checks
            // instead (MariaDB then hides events).
            if level < 4 {
                cmd.arg(format!("--init-file={}", core::slash(&init)));
                (db.user, db.password) = (IMPORT_USER.into(), secret.clone());
            } else {
                cmd.arg("--skip-grant-tables");
                (db.user, db.password) = ("root".into(), String::new());
            }
            let mut child = cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("mysqld: {e}"))?;
            let start = Instant::now();
            let mut ready = false;
            // InnoDB recovery of a large folder can take minutes.
            while start.elapsed() < Duration::from_secs(600) {
                if !matches!(child.try_wait(), Ok(None)) {
                    break;
                }
                match db.query("SELECT 1") {
                    Ok(_) => {
                        ready = true;
                        break;
                    }
                    // Up but refusing the account: retrying in recovery mode would not help.
                    Err(e) if ["ERROR 1045", "ERROR 2061", "ERROR 1251"].iter().any(|code| e.contains(code)) => {
                        kill_tree(&mut child);
                        return Err(e);
                    }
                    Err(_) => {}
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            if ready {
                db.child = Some(child);
                db.recovery = level;
                return Ok(db);
            }
            kill_tree(&mut child);
        }
        let tail: Vec<String> = read(&log).lines().rev().take(12).map(String::from).collect::<Vec<_>>().into_iter().rev().collect();
        Err(t!("{server} could not be started on a copy of its data, not even in recovery mode. Its log:\n{log}", server = server.label(), log = tail.join("\n")))
    }

    /// Rows of a query as column -> value (values given as HEX() come back decoded by the caller).
    fn rows(&self, sql: &str) -> Result<Vec<BTreeMap<String, String>>, String> {
        let mut cmd = self.cmd(&["mariadb.exe", "mysql.exe"]);
        cmd.args(["--batch", "--raw"]);
        let out = pipe_sql(cmd, sql)?;
        let mut lines = out.lines();
        let header: Vec<String> = lines.next().unwrap_or_default().split('\t').map(String::from).collect();
        Ok(lines.map(|l| header.iter().cloned().zip(l.split('\t').map(String::from)).collect()).collect())
    }

    fn columns(&self, table: &str) -> HashSet<String> {
        self.query(&format!("SELECT COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = 'mysql' AND TABLE_NAME = {}", lit(table)))
            .map(|o| o.lines().map(|l| l.trim().to_string()).collect())
            .unwrap_or_default()
    }
}

impl Drop for SourceDb {
    /// The private server is shut down cleanly, then its copy is deleted.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = self.query("SHUTDOWN");
            for _ in 0..600 {
                if !matches!(child.try_wait(), Ok(None)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            kill_tree(&mut child);
        }
        if let Some(copy) = self.copy.take() {
            let _ = fs::remove_dir_all(copy);
        }
    }
}

/// MySQL 8+ runs as a monitor process plus the server; both go.
fn kill_tree(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A one-off password for the temporary account (never stored).
fn random_password() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let a = h.finish();
    h.write_u64(a);
    format!("Lr-{a:016x}{:016x}", h.finish())
}

/// Top-level files of a data folder that are not needed to read it: binary/relay logs, the
/// error/general logs, pid files and temporary tablespaces.
fn skip_data_file(name: &str) -> bool {
    let n = name.to_lowercase();
    let numbered = |s: &str| s.rsplit_once('.').is_some_and(|(_, ext)| ext == "index" || ext.chars().all(|c| c.is_ascii_digit()));
    n.ends_with(".err")
        || n.ends_with(".pid")
        || (n.ends_with(".log") && n != "ddl_recovery.log")
        || n == "ibtmp1"
        || ((n.starts_with("binlog.") || n.contains("-bin.") || n.contains("-relay-bin.")) && numbered(&n))
        || n == "#innodb_temp"
}

/// Total bytes `copy_data` would copy.
fn data_size(from: &Path) -> u64 {
    fs::read_dir(from)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !skip_data_file(&e.file_name().to_string_lossy()))
        .map(|e| if e.path().is_dir() { dir_size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) })
        .sum()
}

fn copy_data(from: &Path, to: &Path, progress: Progress) -> Result<(), String> {
    let _ = fs::remove_dir_all(to);
    io(fs::create_dir_all(to), to)?;
    let total = data_size(from).max(1);
    let mut done = 0u64;
    let mut shown = Instant::now();
    for entry in io(fs::read_dir(from), from)?.flatten() {
        let name = entry.file_name();
        if skip_data_file(&name.to_string_lossy()) {
            continue;
        }
        let mut tick = |n: u64| {
            done += n;
            if shown.elapsed() > Duration::from_millis(400) {
                shown = Instant::now();
                progress(None, t!("Copying the data folder: {done} of {total} MB", done = done / 1_048_576, total = total / 1_048_576));
            }
        };
        let path = entry.path();
        if path.is_dir() {
            copy_plain(&path, &to.join(&name), &mut tick)?;
        } else {
            let n = io(fs::copy(&path, to.join(&name)), &path)?;
            tick(n);
        }
    }
    Ok(())
}

fn copy_plain(from: &Path, to: &Path, tick: &mut dyn FnMut(u64)) -> Result<(), String> {
    io(fs::create_dir_all(to), to)?;
    for entry in io(fs::read_dir(from), from)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_plain(&path, &to.join(entry.file_name()), tick)?;
        } else {
            tick(io(fs::copy(&path, to.join(entry.file_name())), &path)?);
        }
    }
    Ok(())
}

// ---------- SQL text helpers ----------

/// 'text' as an SQL string literal.
fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// `name` as an SQL identifier.
fn ident(s: &str) -> String {
    format!("`{}`", s.replace('`', "``"))
}

fn account(user: &str, host: &str) -> String {
    format!("{}@{}", lit(user), lit(host))
}

fn unhex(h: &str) -> Vec<u8> {
    (0..h.len() / 2).filter_map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()).collect()
}

/// SQL LIKE with backslash escapes, case-insensitive (database names on Windows).
fn like(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('%') => (0..=n.len()).any(|i| go(&p[1..], &n[i..])),
            Some('_') => !n.is_empty() && go(&p[1..], &n[1..]),
            Some('\\') if p.len() > 1 => n.first() == Some(&p[1]) && go(&p[2..], &n[1..]),
            Some(c) => n.first() == Some(c) && go(&p[1..], &n[1..]),
        }
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    go(&p, &n)
}

// ---------- rewriting a dump for the target server ----------

const MYSQL_MODES: &[&str] = &[
    "ALLOW_INVALID_DATES", "ANSI_QUOTES", "ERROR_FOR_DIVISION_BY_ZERO", "HIGH_NOT_PRECEDENCE", "IGNORE_SPACE",
    "NO_AUTO_VALUE_ON_ZERO", "NO_BACKSLASH_ESCAPES", "NO_DIR_IN_CREATE", "NO_ENGINE_SUBSTITUTION", "NO_UNSIGNED_SUBTRACTION",
    "NO_ZERO_DATE", "NO_ZERO_IN_DATE", "ONLY_FULL_GROUP_BY", "PAD_CHAR_TO_FULL_LENGTH", "PIPES_AS_CONCAT", "REAL_AS_FLOAT",
    "STRICT_ALL_TABLES", "STRICT_TRANS_TABLES", "TIME_TRUNCATE_FRACTIONAL", "ANSI", "TRADITIONAL",
];
const MARIADB_MODES: &[&str] = &[
    "ALLOW_INVALID_DATES", "ANSI_QUOTES", "ERROR_FOR_DIVISION_BY_ZERO", "HIGH_NOT_PRECEDENCE", "IGNORE_SPACE",
    "IGNORE_BAD_TABLE_OPTIONS", "NO_AUTO_CREATE_USER", "NO_AUTO_VALUE_ON_ZERO", "NO_BACKSLASH_ESCAPES", "NO_DIR_IN_CREATE",
    "NO_ENGINE_SUBSTITUTION", "NO_UNSIGNED_SUBTRACTION", "NO_ZERO_DATE", "NO_ZERO_IN_DATE", "ONLY_FULL_GROUP_BY",
    "PAD_CHAR_TO_FULL_LENGTH", "PIPES_AS_CONCAT", "REAL_AS_FLOAT", "STRICT_ALL_TABLES", "STRICT_TRANS_TABLES",
    "EMPTY_STRING_IS_NULL", "SIMULTANEOUS_ASSIGNMENT", "TIME_ROUND_FRACTIONAL", "NO_KEY_OPTIONS", "NO_TABLE_OPTIONS",
    "NO_FIELD_OPTIONS", "ANSI", "TRADITIONAL", "ORACLE", "MSSQL", "DB2", "MAXDB", "POSTGRESQL", "MYSQL323", "MYSQL40",
];

/// What the target server understands; dump lines are adapted to it.
pub struct Rewrite {
    pub to_mariadb: bool,
    pub from_mariadb: bool,
    /// Collations of the target server (lowercase).
    pub collations: HashSet<String>,
    /// Character sets of the target server (lowercase).
    pub charsets: HashSet<String>,
    /// Accounts on the target: "user@host" (lowercase host).
    pub users: HashSet<String>,
}

impl Rewrite {
    /// A collation the target lacks -> the closest one it has.
    fn collation(&self, name: &str) -> Option<String> {
        let lower = name.to_lowercase();
        if self.collations.is_empty() || self.collations.contains(&lower) || !lower.contains('_') || self.charsets.contains(&lower) {
            return None;
        }
        let charset = lower.split('_').next().unwrap_or_default().to_string();
        if !self.charsets.contains(&charset) {
            return None;
        }
        let swap = [("_0900_ai_ci", "_uca1400_ai_ci"), ("_0900_as_cs", "_uca1400_as_cs"), ("_0900_as_ci", "_uca1400_as_ci"), ("_0900_bin", "_bin")];
        let mut options: Vec<String> = Vec::new();
        for (a, b) in swap {
            if let Some(stem) = lower.strip_suffix(a) {
                options.push(format!("{stem}{b}"));
            }
            if let Some(stem) = lower.strip_suffix(b) {
                options.push(format!("{stem}{a}"));
            }
        }
        if lower.ends_with("_bin") {
            options.push(format!("{charset}_bin"));
        }
        options.extend([format!("{charset}_unicode_520_ci"), format!("{charset}_unicode_ci"), format!("{charset}_general_ci"), format!("{charset}_bin")]);
        options.into_iter().find(|o| self.collations.contains(o))
    }

    /// Adapts one statement line (never a data line); notes collect what was changed.
    pub fn line(&self, line: &str, notes: &mut BTreeSet<String>) -> Option<String> {
        if self.from_mariadb && !self.to_mariadb && line.starts_with("/*M!999999\\- enable the sandbox mode") {
            return None; // MySQL's client stops at this MariaDB-only line.
        }
        let mut out = line.to_string();
        if self.to_mariadb && !self.from_mariadb {
            // MariaDB runs /*!8xxxx ... */ (MySQL 8+ only syntax such as DEFAULT ENCRYPTION) because its
            // own version numbers are larger.
            out = strip_versioned(&out, |v| (80000..100000).contains(&v));
        }
        if self.from_mariadb && !self.to_mariadb {
            for (from, to) in [("ENGINE=Aria", "ENGINE=InnoDB"), (" PAGE_CHECKSUM=1", ""), (" PAGE_CHECKSUM=0", ""), (" TRANSACTIONAL=1", ""), (" TRANSACTIONAL=0", ""), (" ROW_FORMAT=PAGE", "")] {
                if out.contains(from) {
                    out = out.replace(from, to);
                    if from.starts_with("ENGINE") {
                        notes.insert(t!("Aria tables became InnoDB (MySQL has no Aria)."));
                    }
                }
            }
            let t = out.trim_start();
            if t.starts_with('`') {
                for (from, to) in [("` uuid", "` char(36)"), ("` inet6", "` varchar(45)"), ("` inet4", "` varchar(15)")] {
                    if out.contains(from) {
                        out = out.replacen(from, to, 1);
                        notes.insert(t!("MariaDB-only column types (UUID, INET4/6) became text columns."));
                    }
                }
            }
            if out.contains(" WITH SYSTEM VERSIONING") {
                out = out.replace(" WITH SYSTEM VERSIONING", "");
                notes.insert(t!("System-versioned tables keep their current rows only (MySQL has no versioning)."));
            }
        }
        if out.to_lowercase().contains("sql_mode") {
            out = filter_sql_mode(&out, if self.to_mariadb { MARIADB_MODES } else { MYSQL_MODES });
        }
        let mapped = map_words(&out, |w| self.collation(w));
        if mapped != out {
            notes.insert(t!("Collations the server lacks were replaced by the closest ones."));
            out = mapped;
        }
        out = self.definers(&out, notes);
        Some(out)
    }

    /// DEFINER=`user`@`host` of an account the target lacks -> CURRENT_USER.
    fn definers(&self, line: &str, notes: &mut BTreeSet<String>) -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some(i) = rest.find("DEFINER=`") {
            out.push_str(&rest[..i]);
            let after = &rest[i + 8..];
            let parsed = (|| {
                let (user, tail) = backticked(after)?;
                let tail = tail.strip_prefix('@')?;
                let (host, tail) = backticked(tail)?;
                Some((user, host, tail))
            })();
            match parsed {
                Some((user, host, tail)) => {
                    if self.users.contains(&format!("{}@{}", user, host.to_lowercase())) {
                        out.push_str(&rest[i..rest.len() - tail.len()]);
                    } else {
                        out.push_str("DEFINER=CURRENT_USER");
                        notes.insert(t!("Views, triggers and routines whose owner does not exist here now belong to root."));
                    }
                    rest = tail;
                }
                None => {
                    out.push_str("DEFINER=`");
                    rest = after.get(1..).unwrap_or("");
                }
            }
        }
        out.push_str(rest);
        out
    }
}

/// `name` at the start of `s` -> (name, rest).
fn backticked(s: &str) -> Option<(String, &str)> {
    let s = s.strip_prefix('`')?;
    let mut name = String::new();
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '`' {
            if chars.peek().map(|(_, c)| *c) == Some('`') {
                name.push('`');
                chars.next();
            } else {
                return Some((name, &s[i + 1..]));
            }
        } else {
            name.push(c);
        }
    }
    None
}

/// Removes /*!NNNNN ... */ comments whose version matches.
fn strip_versioned(line: &str, drop: impl Fn(u32) -> bool) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find("/*!") {
        let digits: String = rest[i + 3..].chars().take_while(char::is_ascii_digit).collect();
        let end = rest[i..].find("*/").map(|e| i + e + 2);
        match (digits.len() == 5, digits.parse::<u32>().ok(), end) {
            (true, Some(v), Some(end)) if drop(v) => {
                out.push_str(rest[..i].trim_end_matches(' '));
                rest = &rest[end..];
            }
            _ => {
                out.push_str(&rest[..i + 3]);
                rest = &rest[i + 3..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// sql_mode='A,B,C' keeping only the modes the target knows.
fn filter_sql_mode(line: &str, known: &[&str]) -> String {
    let lower = line.to_lowercase();
    let Some(pos) = lower.find("sql_mode") else { return line.to_string() };
    let Some(q) = line[pos..].find('\'').map(|q| pos + q) else { return line.to_string() };
    let Some(end) = line[q + 1..].find('\'').map(|e| q + 1 + e) else { return line.to_string() };
    let kept: Vec<&str> = line[q + 1..end].split(',').filter(|m| m.is_empty() || known.contains(&m.trim().to_uppercase().as_str())).collect();
    format!("{}{}{}", &line[..=q], kept.join(","), &line[end..])
}

/// Applies `f` to every bare word (outside `...` and '...'); Some(new) replaces it.
fn map_words(line: &str, f: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            out.push_str(&f(word).unwrap_or_else(|| word.clone()));
            word.clear();
        }
    };
    for c in line.chars() {
        if let Some(q) = quote {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' && q == '\'' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        flush(&mut word, &mut out);
        if c == '`' || c == '\'' {
            quote = Some(c);
        }
        out.push(c);
    }
    flush(&mut word, &mut out);
    out
}

/// Copies a dump through `Rewrite`; INSERT lines (the data) are copied byte for byte.
fn rewrite_file(from: &Path, to: &Path, rw: &Rewrite) -> Result<BTreeSet<String>, String> {
    let mut notes = BTreeSet::new();
    let mut reader = BufReader::with_capacity(1 << 20, io(fs::File::open(from), from)?);
    let mut writer = BufWriter::with_capacity(1 << 20, io(fs::File::create(to), to)?);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if io(reader.read_until(b'\n', &mut buf), from)? == 0 {
            break;
        }
        if buf.starts_with(b"INSERT INTO ") {
            io(writer.write_all(&buf), to)?;
            continue;
        }
        let text = String::from_utf8_lossy(&buf);
        let sequence = ["CREATE SEQUENCE", "DROP SEQUENCE", "SELECT SETVAL(", "DO SETVAL("].iter().any(|p| text.trim_start().starts_with(p));
        if sequence && !rw.to_mariadb {
            notes.insert(t!("Sequences exist only in MariaDB and were not imported."));
            continue;
        }
        if let Some(line) = rw.line(&text, &mut notes) {
            io(writer.write_all(line.as_bytes()), to)?;
        }
    }
    io(writer.flush(), to)?;
    Ok(notes)
}

// ---------- users ----------

/// Copies the accounts the imported databases use, with the same password where the target
/// supports its hash (otherwise with the password found in a project's config), and their grants.
fn copy_users(src: &SourceDb, target: &Db, dbs: &[String], configs: &[DbConf], report: &mut Vec<String>) -> Result<(), String> {
    let user_cols = src.columns("user");
    if user_cols.is_empty() {
        return Ok(());
    }
    let mut select = vec!["User".to_string(), "Host".to_string()];
    for col in ["plugin", "authentication_string", "Password"] {
        if user_cols.contains(col) {
            select.push(if col == "plugin" { col.to_string() } else { format!("HEX({col}) AS {col}") });
        }
    }
    select.extend(PRIVILEGES.iter().filter(|(c, _)| user_cols.contains(*c)).map(|(c, _)| c.to_string()));
    let users = src.rows(&format!("SELECT {} FROM mysql.user", select.join(", ")))?;
    let db_rows = src.rows("SELECT * FROM mysql.db")?;

    // Accounts with grants on an imported database, plus those a project config signs in with.
    let mut wanted: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for row in &db_rows {
        let (user, host, pattern) = (row.get("User").cloned().unwrap_or_default(), row.get("Host").cloned().unwrap_or_default(), row.get("Db").cloned().unwrap_or_default());
        for db in dbs.iter().filter(|d| like(&pattern, d)) {
            let privs: Vec<&str> = PRIVILEGES.iter().filter(|(c, _)| row.get(*c).is_some_and(|v| v == "Y")).map(|(_, p)| *p).collect();
            if !privs.is_empty() {
                let grant_option = if row.get("Grant_priv").is_some_and(|v| v == "Y") { " WITH GRANT OPTION" } else { "" };
                wanted.entry((user.clone(), host.clone())).or_default().push(format!("GRANT {} ON {}.* TO {}{grant_option}", privs.join(", "), ident(db), account(&user, &host)));
            }
        }
    }
    for conf in configs.iter().filter(|c| dbs.iter().any(|d| d.eq_ignore_ascii_case(&c.database))) {
        for row in users.iter().filter(|u| u.get("User") == Some(&conf.user)) {
            wanted.entry((conf.user.clone(), row.get("Host").cloned().unwrap_or_default())).or_default();
        }
    }
    let existing: HashSet<String> = target.run_sql("SELECT CONCAT(User, '@', Host) FROM mysql.user")?.lines().map(|l| l.trim().to_lowercase()).collect();
    for ((user, host), grants) in wanted {
        if SKIP_USERS.contains(&user.as_str()) {
            continue;
        }
        let Some(row) = users.iter().find(|u| u.get("User") == Some(&user) && u.get("Host") == Some(&host)) else { continue };
        let who = format!("{user}@{host}");
        if existing.contains(&who.to_lowercase()) {
            report.push(format!("  ✓ {}", t!("User {user} already exists here; its password was kept.", user = who)));
        } else if create_user(target, row, &user, &host, configs) {
            report.push(format!("  ✓ {}", t!("User {user} created with the same password.", user = who)));
        } else {
            report.push(format!("  ⚠ {}", t!("User {user} could not be created with its password (its hash type is not supported here). Create it in the database manager or let the project use root.", user = who)));
            continue;
        }
        // Server-wide data privileges the account had.
        let global: Vec<&str> = PRIVILEGES.iter().filter(|(c, _)| row.get(*c).is_some_and(|v| v == "Y")).map(|(_, p)| *p).collect();
        let mut statements = grants;
        if !global.is_empty() {
            statements.push(format!("GRANT {} ON *.* TO {}", global.join(", "), account(&user, &host)));
        }
        for sql in statements {
            if let Err(e) = target.run_sql(&sql) {
                report.push(format!("  ⚠ {sql}: {e}"));
            }
        }
    }
    Ok(())
}

fn create_user(target: &Db, row: &BTreeMap<String, String>, user: &str, host: &str, configs: &[DbConf]) -> bool {
    let who = account(user, host);
    let plugin = row.get("plugin").map(String::as_str).filter(|p| !p.is_empty()).unwrap_or("mysql_native_password");
    let auth = row.get("authentication_string").filter(|h| !h.is_empty()).or_else(|| row.get("Password")).map(|h| unhex(h)).unwrap_or_default();
    let mut tries = Vec::new();
    if auth.is_empty() && ["mysql_native_password", "caching_sha2_password"].contains(&plugin) {
        tries.push(format!("CREATE USER {who}"));
    }
    if !auth.is_empty() {
        let printable = auth.iter().all(|b| (0x20..0x7f).contains(b) && *b != b'\'' && *b != b'\\');
        let literal = if printable { lit(&String::from_utf8_lossy(&auth)) } else { format!("0x{}", auth.iter().map(|b| format!("{b:02X}")).collect::<String>()) };
        tries.push(format!("CREATE USER {who} IDENTIFIED WITH {plugin} AS {literal}"));
        if plugin == "mysql_native_password" && printable {
            tries.push(format!("CREATE USER {who} IDENTIFIED BY PASSWORD {literal}"));
        }
    }
    // The plain password a project signs in with works with any server.
    for conf in configs.iter().filter(|c| c.user == user) {
        tries.push(format!("CREATE USER {who} IDENTIFIED BY {}", lit(&conf.password)));
    }
    tries.iter().any(|sql| target.run_sql(sql).is_ok())
}

// ---------- checking an import ----------

#[derive(Default, PartialEq, Debug)]
struct Inventory {
    /// table (lowercase) -> rows
    tables: BTreeMap<String, u64>,
    views: u64,
    routines: u64,
    triggers: u64,
    events: u64,
}

fn inventory(query: &dyn Fn(&str) -> Result<String, String>, db: &str) -> Result<Inventory, String> {
    let mut inv = Inventory::default();
    let mut tables = Vec::new();
    for line in query(&format!("SELECT TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES WHERE TABLE_SCHEMA = {}", lit(db)))?.lines() {
        let Some((name, kind)) = line.split_once('\t') else { continue };
        if kind.contains("VIEW") {
            inv.views += 1;
        } else if kind == "BASE TABLE" {
            tables.push(name.to_string());
        }
    }
    for chunk in tables.chunks(100) {
        let sql = chunk.iter().map(|t| format!("SELECT {}, COUNT(*) FROM {}.{}", lit(t), ident(db), ident(t))).collect::<Vec<_>>().join(" UNION ALL ");
        for line in query(&sql)?.lines() {
            if let Some((name, n)) = line.rsplit_once('\t') {
                inv.tables.insert(name.to_lowercase(), n.trim().parse().unwrap_or(0));
            }
        }
    }
    let count = |sql: String| -> Result<u64, String> { Ok(query(&sql)?.trim().parse().unwrap_or(0)) };
    inv.routines = count(format!("SELECT COUNT(*) FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = {}", lit(db)))?;
    inv.triggers = count(format!("SELECT COUNT(*) FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = {}", lit(db)))?;
    inv.events = count(format!("SELECT COUNT(*) FROM information_schema.EVENTS WHERE EVENT_SCHEMA = {}", lit(db)))?;
    Ok(inv)
}

/// Differences between the source and the import (empty: identical).
fn compare(source: &Inventory, target: &Inventory) -> Vec<String> {
    let mut problems = Vec::new();
    for (table, rows) in &source.tables {
        match target.tables.get(table) {
            None => problems.push(t!("table {table} is missing", table = table)),
            Some(n) if n != rows => problems.push(t!("table {table}: {source} rows in the source, {target} here", table = table, source = rows, target = n)),
            _ => {}
        }
    }
    for (what, a, b) in [
        (t!("views"), source.views, target.views),
        (t!("routines"), source.routines, target.routines),
        (t!("triggers"), source.triggers, target.triggers),
        (t!("events"), source.events, target.events),
    ] {
        if a != b {
            problems.push(t!("{what}: {source} in the source, {target} here", what = what, source = a, target = b));
        }
    }
    problems
}

// ---------- copying a project ----------

/// Copies a project folder. Links (junctions such as Laravel's public/storage) pointing inside the
/// project are recreated to point inside the copy; a link pointing elsewhere is not followed, so
/// the copy can never write into the source install.
fn copy_project(from: &Path, to: &Path, final_root: &Path, src_root: &Path, tick: &mut dyn FnMut(u64), notes: &mut Vec<String>) -> Result<(), String> {
    io(fs::create_dir_all(to), to)?;
    for entry in io(fs::read_dir(from), from)?.flatten() {
        let path = entry.path();
        let dest = to.join(entry.file_name());
        let kind = io(entry.file_type(), &path)?;
        if kind.is_symlink() {
            let target = fs::read_link(&path).map(|t| PathBuf::from(t.to_string_lossy().trim_start_matches(r"\\?\").to_string())).unwrap_or_default();
            let target = if target.is_relative() { from.join(target) } else { target };
            let inside = target.strip_prefix(src_root).ok().map(Path::to_path_buf).or_else(|| {
                let (t, r) = (target.to_string_lossy().to_lowercase(), src_root.to_string_lossy().to_lowercase());
                t.strip_prefix(&r).map(|rest| PathBuf::from(rest.trim_start_matches('\\')))
            });
            let is_dir = fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false);
            match (inside, is_dir) {
                (Some(rel), true) => {
                    let new_target = final_root.join(rel);
                    let status = Command::new("cmd")
                        .raw_arg(format!("/D /S /C \"mklink /J \"{}\" \"{}\"\"", dest.display(), new_target.display()))
                        .creation_flags(0x0800_0000)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                    if !status.is_ok_and(|s| s.success()) {
                        notes.push(t!("Link {path} could not be recreated.", path = path.display()));
                    }
                }
                (_, false) if path.is_file() => tick(io(fs::copy(&path, &dest), &path)?),
                _ => notes.push(t!("{path} links outside the project ({target}) and was not copied.", path = path.display(), target = target.display())),
            }
        } else if kind.is_dir() {
            copy_project(&path, &dest, final_root, src_root, tick, notes)?;
        } else {
            tick(io(fs::copy(&path, &dest), &path)?);
        }
    }
    Ok(())
}

// ---------- WordPress addresses ----------

/// Replaces old site addresses with the new one in a database, serialized values included (their
/// lengths are recomputed by PHP itself): WordPress's siteurl/home plus LR_OLD ("a|b"), in the
/// tables starting with LR_PREFIX ("" = all). Prints the number of changed values.
const WP_REPLACE: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT);
$db = new mysqli('127.0.0.1', 'root', getenv('LR_PASS'), getenv('LR_DB'), (int) getenv('LR_PORT'));
$db->set_charset('utf8mb4');
$p = getenv('LR_PREFIX');
$new = rtrim(getenv('LR_NEW'), '/');
$old = array_map(fn($o) => rtrim($o, '/'), array_filter(explode('|', (string) getenv('LR_OLD'))));
if ($db->query("SHOW TABLES LIKE '" . $db->real_escape_string(addcslashes($p . 'options', '%_\\')) . "'")->fetch_row()) {
    foreach (['siteurl', 'home'] as $k) {
        $r = $db->query("SELECT option_value FROM `{$p}options` WHERE option_name = '$k'")->fetch_row();
        if ($r && $r[0] !== '') $old[] = rtrim($r[0], '/');
    }
}
$old = array_values(array_unique(array_filter($old, fn($o) => $o !== '' && $o !== $new)));
if (!$old) { echo "0 -\n"; exit; }
$pairs = [];
foreach ($old as $o) {
    $pairs[$o] = $new;
    $pairs[str_replace('/', '\/', $o)] = str_replace('/', '\/', $new);
}
uksort($pairs, fn($a, $b) => strlen($b) - strlen($a));
function fix($v, $pairs) {
    if (is_string($v)) {
        if ($v !== 'b:0;' && preg_match('/^[aOsibdN]:/', $v)) {
            $u = @unserialize($v, ['allowed_classes' => ['stdClass']]);
            if ($u !== false) return serialize(fix($u, $pairs));
        }
        return strtr($v, $pairs);
    }
    if (is_array($v)) { foreach ($v as $k => $x) $v[$k] = fix($x, $pairs); return $v; }
    if ($v instanceof stdClass) { foreach (get_object_vars($v) as $k => $x) $v->$k = fix($x, $pairs); }
    return $v;
}
$changed = 0;
$like = implode(' OR ', array_map(fn($o) => "%s LIKE '%%" . $db->real_escape_string(addcslashes($o, '%_\\')) . "%%'", array_keys($pairs)));
foreach ($db->query("SHOW TABLES LIKE '" . $db->real_escape_string(addcslashes($p, '%_\\')) . "%'")->fetch_all() as [$table]) {
    $keys = []; $text = [];
    foreach ($db->query("SHOW COLUMNS FROM `$table`")->fetch_all(MYSQLI_ASSOC) as $c) {
        if ($c['Key'] === 'PRI') $keys[] = $c['Field'];
        if (preg_match('/char|text|json/i', $c['Type'])) $text[] = $c['Field'];
    }
    if (!$keys || !$text) continue;
    foreach ($text as $col) {
        $where = str_replace('%s', "`$col`", $like);
        $cols = implode(', ', array_map(fn($k) => "`$k`", $keys));
        $rows = $db->query("SELECT $cols, `$col` FROM `$table` WHERE $where")->fetch_all(MYSQLI_ASSOC);
        foreach ($rows as $row) {
            $value = fix($row[$col], $pairs);
            if ($value === $row[$col]) continue;
            $cond = implode(' AND ', array_map(fn($k) => "`$k` = ?", $keys));
            $st = $db->prepare("UPDATE `$table` SET `$col` = ? WHERE $cond");
            $args = array_merge([$value], array_map(fn($k) => $row[$k], $keys));
            $st->bind_param(str_repeat('s', count($args)), ...$args);
            $st->execute();
            $changed++;
        }
    }
}
echo $changed, ' ', implode(', ', $old), "\n";
"#;

/// `$table_prefix` from wp-config.php ("wp_" when not set).
pub(crate) fn wp_prefix(project: &Path) -> String {
    read(&project.join("wp-config.php"))
        .lines()
        .find(|l| l.trim_start().starts_with("$table_prefix"))
        .and_then(quoted)
        .unwrap_or_else(|| "wp_".into())
}

fn wordpress_address(home: &Path, php_dir: &Path, project: &Path, db: &Db, database: &str, new_url: &str, work: &Path) -> Result<String, String> {
    replace_addresses(home, php_dir, db, database, &wp_prefix(project), &[], new_url, work)
}

/// Runs WP_REPLACE on `database`; returns "<changed values> <old addresses>".
#[allow(clippy::too_many_arguments)]
pub(crate) fn replace_addresses(home: &Path, php_dir: &Path, db: &Db, database: &str, prefix: &str, old: &[String], new_url: &str, work: &Path) -> Result<String, String> {
    let script = work.join("wp-address.php");
    write(&script, WP_REPLACE)?;
    let php = php_dir.join("php.exe");
    let out = core::service(&php)
        .arg("-n")
        .arg(format!("-dextension_dir={}", core::slash(&php_dir.join("ext"))))
        .args(["-dextension=mysqli", "-dmemory_limit=1G"])
        .arg(&script)
        .env("LR_PASS", &db.password)
        .env("LR_PORT", db.port.to_string())
        .env("LR_DB", database)
        .env("LR_PREFIX", prefix)
        .env("LR_NEW", new_url)
        .env("LR_OLD", old.join("|"))
        .current_dir(home)
        .output()
        .map_err(|e| format!("php: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || text.is_empty() {
        return Err(format!("{}{}", text, String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(text)
}

// ---------- the scan the window shows ----------

pub fn scan_json(home: &Path, root: &Path) -> Result<Value, String> {
    let src = scan(root)?;
    let installed = core::versions(home, "php");
    let catalog = catalog_php(home);
    let mut taken: HashSet<String> = projects(home).into_iter().collect();
    let mut list = Vec::new();
    for folder in src.folders() {
        let dir = src.www.join(&folder);
        let site = src.sites.get(&folder.to_lowercase()).cloned().unwrap_or_default();
        let php_source = if site.php.is_empty() { src.php.clone() } else { site.php.clone() };
        let (php, install, exact) = php_target(&installed, &catalog, &php_source);
        let conf = db_config(&dir);
        let auto = core::docroot(&dir);
        let root_note = site.root.as_ref().filter(|r| !same_path(r, &auto)).map(|r| r.display().to_string());
        let extra = src.kind == "xampp" && XAMPP_EXTRAS.contains(&folder.to_lowercase().as_str());
        list.push(json!({
            "folder": folder,
            "name": unique(local_name(&folder), &mut taken),
            "size": dir_size(&dir),
            "stack": detect_stack(&dir),
            "phpSource": php_source,
            "php": php,
            "phpInstall": install,
            "phpExact": exact,
            "database": conf.as_ref().map(|c| c.database.clone()),
            "dbUser": conf.as_ref().map(|c| c.user.clone()),
            "domains": site.domains,
            "root": root_note,
            "checked": !extra,
        }));
    }
    let servers: Vec<Value> = src
        .servers
        .iter()
        .map(|s| {
            let dbs: Vec<Value> = s
                .databases_on_disk()
                .into_iter()
                .map(|(name, size)| json!({ "name": name, "size": size, "checked": s.main && !QUIET_DBS.contains(&name.to_lowercase().as_str()) }))
                .collect();
            json!({
                "id": s.id, "label": s.label(), "mariadb": s.mariadb, "version": s.version, "data": s.data.display().to_string(),
                "port": s.port, "running": s.running(), "main": s.main, "password": s.password, "databases": dbs,
                "dataSize": data_size(&s.data),
            })
        })
        .collect();
    Ok(json!({
        "kind": src.kind, "label": src.label(), "root": src.root.display().to_string(), "www": src.www.display().to_string(),
        "php": src.php, "projects": list, "servers": servers,
    }))
}

// ---------- the import ----------

#[derive(Deserialize)]
pub struct Plan {
    pub root: String,
    pub projects: Vec<PlanProject>,
    pub servers: Vec<PlanServer>,
}

#[derive(Deserialize)]
pub struct PlanProject {
    pub folder: String,
    pub name: String,
    /// PHP version folder ("" = Locarust's default).
    pub php: String,
}

#[derive(Deserialize)]
pub struct PlanServer {
    pub id: String,
    pub password: String,
    pub databases: Vec<String>,
}

pub struct Outcome {
    pub report: String,
    pub file: PathBuf,
    /// project -> PHP folder, for the projects that do not use the default.
    pub project_php: BTreeMap<String, String>,
}

/// A temporary folder removed when the import ends (even on error).
struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mb(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64) } else { format!("{} MB", bytes.div_ceil(1 << 20)) }
}

pub fn run(home: &Path, settings: &Settings, target: Option<&Db>, plan: &Plan, progress: Progress) -> Result<Outcome, String> {
    let src = scan(Path::new(&plan.root))?;
    let folders = src.folders();
    let existing: HashSet<String> = projects(home).into_iter().collect();
    let installed = core::versions(home, "php");
    let catalog = catalog_php(home);
    let mut names = HashSet::new();
    for p in &plan.projects {
        if !folders.contains(&p.folder) {
            return Err(t!("{folder} was not found in {path}.", folder = p.folder, path = src.www.display()));
        }
        if !valid_name(&p.name) {
            return Err(t!("A project name may only contain lowercase letters (a-z), digits and hyphens."));
        }
        if existing.contains(&p.name) || www_dir(home).join(&p.name).exists() || !names.insert(p.name.clone()) {
            return Err(t!("A project named {name} already exists.", name = p.name));
        }
        if !p.php.is_empty() && !installed.contains(&p.php) && !catalog.contains(&p.php) {
            return Err(t!("{folder} is not installed.", folder = p.php));
        }
    }
    let mut chosen_servers = Vec::new();
    for ps in plan.servers.iter().filter(|s| !s.databases.is_empty()) {
        let server = src.servers.iter().find(|s| s.id == ps.id).ok_or_else(|| t!("Unknown database server."))?;
        chosen_servers.push((server, ps));
    }
    let target = match (chosen_servers.is_empty(), target) {
        (true, _) => None,
        (false, Some(db)) => Some(db),
        (false, None) => return Err(t!("Start the services first: databases are imported into Locarust's running MySQL/MariaDB.")),
    };

    // Room for the copies, the data folders of stopped servers and the dumps.
    let project_bytes: u64 = plan.projects.iter().map(|p| dir_size(&src.www.join(&p.folder))).sum();
    // A stopped server's data folder is copied first; the dumps and the imported data take about as much again.
    let db_bytes: u64 = chosen_servers.iter().map(|(s, _)| data_size(&s.data) * if s.running() { 1 } else { 2 }).sum();
    let need = project_bytes + db_bytes;
    let free = crate::win::free_space(home);
    if free != 0 && need + (1 << 30) > free {
        return Err(t!("Not enough free disk space: about {need} is needed, {free} is free.", need = mb(need + (1 << 30)), free = mb(free)));
    }

    let work = Work(home.join("temp").join(format!("import-{}", crate::win::stamp())));
    io(fs::create_dir_all(&work.0), &work.0)?;
    let mut report = vec![
        t!("Import from {source} ({path})", source = src.label(), path = src.root.display()),
        t!("The source was only read; nothing in it was changed."),
        String::new(),
    ];
    let steps = (plan.projects.len() + chosen_servers.iter().map(|(_, p)| p.databases.len()).sum::<usize>()).max(1) as u64;
    let mut step = 0u64;
    let pct = |step: u64| Some(step * 100 / steps);

    // 1. PHP versions the projects need.
    let needed: BTreeSet<&String> = plan.projects.iter().map(|p| &p.php).filter(|p| !p.is_empty() && !installed.contains(p)).collect();
    for folder in needed {
        progress(pct(step), t!("Installing {folder}…", folder = folder));
        match crate::catalog::install(home, "php", folder) {
            Ok(msg) => report.push(format!("✓ {msg}")),
            Err(e) => return Err(e),
        }
    }

    // 2. Databases (first, so the projects' accounts exist when their configs are adjusted).
    let configs: Vec<DbConf> = folders.iter().filter_map(|f| db_config(&src.www.join(f))).collect();
    let mut imported: Vec<String> = Vec::new();
    for (server, ps) in &chosen_servers {
        let target = target.expect("checked above");
        report.push(t!("Databases from {server}:", server = server.label()));
        let password = if ps.password.is_empty() { server.password.clone() } else { ps.password.clone() };
        let source = match SourceDb::open(&work.0, server, &password, progress) {
            Ok(s) => s,
            Err(e) => {
                report.push(format!("  ✗ {e}"));
                step += ps.databases.len() as u64;
                continue;
            }
        };
        if source.recovery >= 4 {
            report.push(format!("  ⚠ {}", t!("The data folder only opened in recovery mode {level} (it was probably damaged); check the data. Scheduled events may be missing.", level = source.recovery)));
        } else if source.recovery > 0 {
            report.push(format!("  ⚠ {}", t!("The data folder only opened in recovery mode {level} (it was probably damaged); check the data.", level = source.recovery)));
        } else if source.copy.is_some() {
            report.push(format!("  ✓ {}", t!("Read from a copy of the data folder (the server was not running).")));
        }
        let available = source.databases()?;
        let present = target.databases()?;
        let mut todo = Vec::new();
        for name in &ps.databases {
            match available.iter().find(|a| a.eq_ignore_ascii_case(name)) {
                None => report.push(format!("  ✗ {}", t!("{name}: not found on the server.", name = name))),
                Some(a) if present.iter().any(|p| p.eq_ignore_ascii_case(a)) || imported.iter().any(|p| p.eq_ignore_ascii_case(a)) => {
                    report.push(format!("  ⚠ {}", t!("{name}: a database with this name already exists here; it was not overwritten.", name = a)));
                }
                Some(a) => todo.push(a.clone()),
            }
        }
        if todo.is_empty() {
            step += ps.databases.len() as u64;
            continue;
        }
        if let Err(e) = copy_users(&source, target, &todo, &configs, &mut report) {
            report.push(format!("  ⚠ {e}"));
        }
        let collations = target.run_sql("SELECT LOWER(COLLATION_NAME), LOWER(CHARACTER_SET_NAME) FROM information_schema.COLLATIONS").unwrap_or_default();
        let rw = Rewrite {
            to_mariadb: target.mariadb(),
            from_mariadb: server.mariadb,
            collations: collations.lines().filter_map(|l| l.split('\t').next()).map(String::from).collect(),
            charsets: collations.lines().filter_map(|l| l.split('\t').nth(1)).map(String::from).collect(),
            users: target.run_sql("SELECT CONCAT(User, '@', LOWER(Host)) FROM mysql.user").unwrap_or_default().lines().map(String::from).collect(),
        };
        // Large rows need a larger packet than the default; reset when the server restarts.
        let _ = target.run_sql("SET GLOBAL max_allowed_packet = 1073741824");
        for name in todo {
            step += 1;
            progress(pct(step - 1), t!("Database {name}: exporting…", name = name));
            let raw = work.0.join("dump.sql");
            let fixed = work.0.join("import.sql");
            let result = (|| -> Result<Vec<String>, String> {
                source.dump(&name, &raw)?;
                progress(pct(step - 1), t!("Database {name}: importing ({size})…", name = name, size = mb(fs::metadata(&raw).map(|m| m.len()).unwrap_or(0))));
                let notes = rewrite_file(&raw, &fixed, &rw)?;
                let _ = fs::remove_file(&raw);
                let errors = target.import_force(&fixed)?;
                let _ = fs::remove_file(&fixed);
                imported.push(name.clone());
                progress(pct(step - 1), t!("Database {name}: checking…", name = name));
                let before = inventory(&|sql| source.query(sql), &name)?;
                let after = inventory(&|sql| target.run_sql(sql), &name)?;
                let mut lines: Vec<String> = notes.into_iter().map(|n| format!("    · {n}")).collect();
                let problems = compare(&before, &after);
                let rows: u64 = before.tables.values().sum();
                if problems.is_empty() && errors.is_empty() {
                    lines.insert(0, format!("  ✓ {}", t!("{name}: {tables} tables, {rows} rows, all verified.", name = name, tables = before.tables.len(), rows = rows)));
                } else {
                    lines.insert(0, format!("  ⚠ {}", t!("{name}: imported with differences:", name = name)));
                    lines.extend(problems.into_iter().map(|p| format!("    · {p}")));
                    lines.extend(errors.lines().take(20).map(|e| format!("    · {e}")));
                }
                Ok(lines)
            })();
            match result {
                Ok(lines) => report.extend(lines),
                Err(e) => report.push(format!("  ✗ {name}: {e}")),
            }
        }
        drop(source);
    }

    // 3. Projects.
    let url_of = |name: &str| settings.url(name).trim_end_matches('/').to_string();
    let target_info = target.map(|db| Target {
        port: db.port,
        root_password: &settings.db_password,
        server_version: {
            let v = ver3(&settings.mysql);
            if db.mariadb() { format!("mariadb-{v}") } else { v }
        },
        url: String::new(),
    });
    let mut project_php = BTreeMap::new();
    if !plan.projects.is_empty() {
        report.push(String::new());
        report.push(t!("Projects:"));
    }
    for p in &plan.projects {
        step += 1;
        let from = src.www.join(&p.folder);
        let staged = work.0.join("www").join(&p.name);
        let dest = www_dir(home).join(&p.name);
        let total = dir_size(&from).max(1);
        let mut done = 0u64;
        let mut shown = Instant::now();
        let mut notes = Vec::new();
        let base = step - 1;
        let label = p.folder.clone();
        let mut tick = |n: u64| {
            done += n;
            if shown.elapsed() > Duration::from_millis(300) {
                shown = Instant::now();
                let inner = base * 100 + done * 100 / total;
                progress(Some(inner / steps), t!("Copying {folder}: {done} of {total}", folder = label, done = mb(done), total = mb(total)));
            }
        };
        progress(pct(base), t!("Copying {folder}…", folder = p.folder));
        let copied = copy_project(&from, &staged, &dest, &from, &mut tick, &mut notes).and_then(|_| io(fs::rename(&staged, &dest), &dest));
        if let Err(e) = copied {
            let _ = fs::remove_dir_all(&staged);
            report.push(format!("✗ {}: {e}", p.folder));
            continue;
        }
        let php = if p.php.is_empty() { settings.php.clone() } else { p.php.clone() };
        if php != settings.php {
            project_php.insert(p.name.clone(), php.clone());
        }
        report.push(format!("✓ {} → {} ({}, PHP {}, {})", p.folder, p.name, mb(total), ver3(&php), url_of(&p.name)));
        report.extend(notes.into_iter().map(|n| format!("    · {n}")));
        let Some(conf) = db_config(&dest) else { continue };
        let Some(mut info) = target_info.as_ref().map(|t| Target { port: t.port, root_password: t.root_password, server_version: t.server_version.clone(), url: url_of(&p.name) }) else { continue };
        // The address is updated only for the app's own config; the database part only for databases
        // this import created (a database that was here before is left alone).
        info.url = url_of(&p.name);
        match adjust_config(&conf, &info) {
            Ok(changes) => report.extend(changes.into_iter().map(|c| format!("    · {c}"))),
            Err(e) => report.push(format!("    ⚠ {e}")),
        }
        if conf.kind == ConfKind::Wordpress && imported.iter().any(|d| d.eq_ignore_ascii_case(&conf.database)) {
            let db = target.expect("databases were imported");
            progress(pct(base), t!("{name}: updating the WordPress address…", name = p.name));
            match wordpress_address(home, &home.join("bin/php").join(&php), &dest, db, &conf.database, &url_of(&p.name), &work.0) {
                Ok(out) => {
                    let (count, old) = out.split_once(' ').unwrap_or((&out, ""));
                    if count != "0" {
                        report.push(format!("    · {}", t!("WordPress address {old} → {new} ({count} values).", old = old, new = url_of(&p.name), count = count)));
                    }
                }
                Err(e) => report.push(format!("    ⚠ {}", t!("The WordPress address could not be updated: {error}", error = e))),
            }
        }
    }
    progress(Some(100), t!("Done."));
    let text = report.join("\r\n");
    let file = home.join("logs").join(format!("import-{}.txt", crate::win::stamp()));
    write(&file, &text)?;
    Ok(Outcome { report: text, file, project_php })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_locarust() {
        assert_eq!(local_name("Comez.dev"), "comez-dev");
        assert_eq!(local_name("CPalius-Project"), "cpalius-project");
        assert_eq!(local_name("_Laravel-Haber-yedek"), "laravel-haber-yedek");
        assert_eq!(local_name("Şirket Sitesi"), "sirket-sitesi");
        assert_eq!(local_name("İstanbul"), "istanbul");
        assert_eq!(local_name("..."), "project");
        let mut taken: HashSet<String> = ["blog".to_string()].into();
        assert_eq!(unique("blog".into(), &mut taken), "blog-2");
        assert!(valid_name(&local_name("www.agasar.org")));
    }

    #[test]
    fn folders_and_versions() {
        assert_eq!(decode_db_folder("comez@002edev"), "comez.dev");
        assert_eq!(decode_db_folder("x@002dplatform"), "x-platform");
        assert_eq!(encode_db_folder("x-platform"), "x@002dplatform");
        assert_eq!(ver3("php-8.3.30-Win32-vs16-x64"), "8.3.30");
        assert_eq!(ver3("mariadb11.2.2"), "11.2.2");
        let installed = vec!["php-8.5.10-nts-Win32-vs17-x64".to_string(), "php-8.3.33-Win32-vs16-x64".to_string()];
        let catalog = vec!["php-8.4.28-nts-Win32-vs17-x64".to_string(), "php-7.4.33-nts-Win32-vc15-x64".to_string()];
        assert_eq!(php_target(&installed, &catalog, "8.3.30"), ("php-8.3.33-Win32-vs16-x64".into(), false, true));
        assert_eq!(php_target(&installed, &catalog, "8.4.1"), ("php-8.4.28-nts-Win32-vs17-x64".into(), true, true));
        assert_eq!(php_target(&installed, &catalog, "7.2.1"), ("php-7.4.33-nts-Win32-vc15-x64".into(), true, false));
        assert_eq!(php_target(&installed, &catalog, "8.9.0"), ("php-8.5.10-nts-Win32-vs17-x64".into(), false, false));
    }

    #[test]
    fn config_files_are_read() {
        let ini_text = "[mysql]\nUse=-1\nMYSQL_ROOT_PASSWORD=12\"34\n[mysqld]\ndatadir = \"C:/xampp/mysql/data\"\nport=3307\n";
        assert_eq!(ini(ini_text, "mysqld", "datadir").as_deref(), Some("C:/xampp/mysql/data"));
        assert_eq!(ini(ini_text, "MYSQLD", "port").as_deref(), Some("3307"));
        assert_eq!(abs(Path::new(r"D:\xampp"), "/xampp/htdocs"), PathBuf::from(r"D:\xampp\htdocs"));
        let laragon = "define ROOT \"C:/laragon/www/Comez.dev/public\"\ndefine SITE \"Comez.dev.test\"\n<VirtualHost *:80>\n    DocumentRoot \"${ROOT}\"\n    ServerName ${SITE}\n    ServerAlias *.${SITE}, Comez.dev.172.29.48.1.nip.io\n</VirtualHost>\n";
        let hosts = apache_vhosts(laragon, &BTreeMap::new());
        assert_eq!(hosts[0].root, "C:/laragon/www/Comez.dev/public");
        let mut sites = BTreeMap::new();
        add_sites(&mut sites, Path::new(r"C:\laragon\www"), hosts, Path::new(r"C:\laragon"));
        assert_eq!(sites["comez.dev"].domains, vec!["Comez.dev.test".to_string()]);
        let wamp = "<VirtualHost *:80>\n\tServerName old\n\tDocumentRoot \"${INSTALL_DIR}/www/old\"\n\t<IfModule fcgid_module>\n\t\tDefine FCGIPHPVERSION \"7.4.33\"\n\t</IfModule>\n</VirtualHost>\n";
        let defines: BTreeMap<String, String> = [("INSTALL_DIR".to_string(), "c:/wamp64".to_string())].into();
        let hosts = apache_vhosts(wamp, &defines);
        assert_eq!((hosts[0].root.as_str(), hosts[0].php.as_str()), ("c:/wamp64/www/old", "7.4.33"));
        let nginx = "server {\n    listen 8080;\n    server_name a.test *.a.test;\n    root \"C:/laragon/www/a/public\";\n}\n";
        assert_eq!(nginx_vhosts(nginx)[0].root, "C:/laragon/www/a/public");
    }

    #[test]
    fn project_login_is_written_to_the_config() {
        let dir = std::env::temp_dir().join(format!("locarust-login-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let write_login = |dir: &Path| {
            let conf = db_config(dir).unwrap();
            assert_eq!(set_login(&conf, "my_shop", "N3w$Pass").unwrap(), conf.file.file_name().unwrap().to_string_lossy());
            let again = db_config(dir).unwrap();
            assert_eq!((again.user.as_str(), again.password.as_str(), again.database.as_str()), ("my_shop", "N3w$Pass", conf.database.as_str()));
            fs::read_to_string(&conf.file).unwrap()
        };
        fs::write(dir.join("wp-config.php"), "<?php\ndefine( 'DB_NAME', 'my_shop' );\ndefine( 'DB_USER', 'root' );\ndefine( 'DB_PASSWORD', '' );\ndefine( 'DB_HOST', 'localhost:3307' );\n").unwrap();
        let text = write_login(&dir);
        assert!(text.contains("'DB_HOST', 'localhost:3307'"), "{text}");
        fs::remove_file(dir.join("wp-config.php")).unwrap();
        fs::write(dir.join(".env"), "APP_NAME=x\nDB_DATABASE=my_shop\nDB_USERNAME=root\nDB_PASSWORD=\n").unwrap();
        assert!(write_login(&dir).contains("APP_NAME=x\n"));
        fs::write(dir.join(".env"), "DATABASE_URL=\"mysql://root:@127.0.0.1:3307/my_shop?serverVersion=8.4\"\n").unwrap();
        assert!(write_login(&dir).contains("@127.0.0.1:3307/my_shop?serverVersion=8.4"));
        fs::remove_file(dir.join(".env")).unwrap();
        fs::write(dir.join("configuration.php"), "<?php\nclass JConfig {\n\tpublic $host = 'localhost';\n\tpublic $user = 'root';\n\tpublic $password = '';\n\tpublic $db = 'my_shop';\n}\n").unwrap();
        write_login(&dir);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_configs_are_adjusted() {
        let dir = std::env::temp_dir().join(format!("locarust-import-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = Target { port: 3307, root_password: "s3cret", server_version: "mariadb-11.4.14".into(), url: "http://blog.slw".into() };

        fs::write(dir.join("wp-config.php"), "<?php\ndefine( 'DB_NAME', 'blog' );\ndefine( 'DB_USER', 'root' );\ndefine( 'DB_PASSWORD', '' );\ndefine( 'DB_HOST', 'localhost' );\n$table_prefix = 'wp_';\n").unwrap();
        let conf = db_config(&dir).unwrap();
        assert_eq!((conf.kind, conf.database.as_str(), conf.user.as_str(), conf.port), (ConfKind::Wordpress, "blog", "root", None));
        assert_eq!(adjust_config(&conf, &target).unwrap().len(), 2);
        let text = fs::read_to_string(dir.join("wp-config.php")).unwrap();
        assert!(text.contains("define( 'DB_HOST', 'localhost:3307' );") && text.contains("define( 'DB_PASSWORD', 's3cret' );"), "{text}");
        fs::remove_file(dir.join("wp-config.php")).unwrap();

        fs::write(dir.join(".env"), "APP_URL=http://localhost\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_DATABASE=app\nDB_USERNAME=app_user\nDB_PASSWORD=\"p w\"\n").unwrap();
        let conf = db_config(&dir).unwrap();
        assert_eq!((conf.kind, conf.user.as_str(), conf.password.as_str()), (ConfKind::Env, "app_user", "p w"));
        adjust_config(&conf, &target).unwrap();
        let text = fs::read_to_string(dir.join(".env")).unwrap();
        assert!(text.contains("DB_PORT=3307\n") && text.contains("DB_PASSWORD=\"p w\"") && text.contains("APP_URL=http://blog.slw"), "{text}");

        fs::write(dir.join(".env"), "DATABASE_URL=\"mysql://root:old@127.0.0.1:3306/shop?serverVersion=10.4.32-MariaDB&charset=utf8mb4\"\n").unwrap();
        let conf = db_config(&dir).unwrap();
        assert_eq!((conf.kind, conf.database.as_str(), conf.port), (ConfKind::EnvUrl, "shop", Some(3306)));
        adjust_config(&conf, &target).unwrap();
        let text = fs::read_to_string(dir.join(".env")).unwrap();
        assert!(text.contains("DATABASE_URL=mysql://root:s3cret@127.0.0.1:3307/shop?serverVersion=mariadb-11.4.14&charset=utf8mb4"), "{text}");
        fs::remove_file(dir.join(".env")).unwrap();

        fs::write(dir.join("configuration.php"), "<?php\nclass JConfig {\n\tpublic $host = 'localhost';\n\tpublic $user = 'root';\n\tpublic $password = '';\n\tpublic $db = 'site';\n}\n").unwrap();
        let conf = db_config(&dir).unwrap();
        adjust_config(&conf, &target).unwrap();
        let text = fs::read_to_string(dir.join("configuration.php")).unwrap();
        assert!(text.contains("public $host = 'localhost:3307';") && text.contains("public $password = 's3cret';"), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    fn rw(to_mariadb: bool, from_mariadb: bool) -> Rewrite {
        let collations = ["utf8mb4_general_ci", "utf8mb4_unicode_ci", "utf8mb4_bin", "utf8mb4_uca1400_ai_ci", "utf8mb4_0900_ai_ci", "latin1_swedish_ci"];
        let keep: Vec<&str> = collations.iter().copied().filter(|c| if to_mariadb { !c.contains("0900") } else { !c.contains("uca1400") }).collect();
        Rewrite {
            to_mariadb,
            from_mariadb,
            collations: keep.iter().map(|s| s.to_string()).collect(),
            charsets: ["utf8mb4", "latin1"].iter().map(|s| s.to_string()).collect(),
            users: ["app@localhost".to_string()].into(),
        }
    }

    #[test]
    fn dumps_are_adapted() {
        let mut notes = BTreeSet::new();
        let to_maria = rw(true, false);
        assert_eq!(
            to_maria.line("CREATE DATABASE `x` /*!40100 DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci */ /*!80016 DEFAULT ENCRYPTION='N' */;", &mut notes).unwrap(),
            "CREATE DATABASE `x` /*!40100 DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_uca1400_ai_ci */;"
        );
        // Words inside quotes or backticks are never touched.
        assert_eq!(to_maria.line("  `utf8mb4_0900_ai_ci` varchar(5) DEFAULT 'utf8mb4_0900_ai_ci',", &mut notes).unwrap(), "  `utf8mb4_0900_ai_ci` varchar(5) DEFAULT 'utf8mb4_0900_ai_ci',");
        let to_mysql = rw(false, true);
        assert_eq!(to_mysql.line("/*M!999999\\- enable the sandbox mode */ \n", &mut notes), None);
        assert_eq!(
            to_mysql.line(") ENGINE=Aria DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_uca1400_ai_ci PAGE_CHECKSUM=1;", &mut notes).unwrap(),
            ") ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;"
        );
        assert_eq!(
            to_mysql.line("/*!50003 SET sql_mode = 'STRICT_TRANS_TABLES,NO_AUTO_CREATE_USER,NO_ENGINE_SUBSTITUTION' */ ;", &mut notes).unwrap(),
            "/*!50003 SET sql_mode = 'STRICT_TRANS_TABLES,NO_ENGINE_SUBSTITUTION' */ ;"
        );
        assert_eq!(to_mysql.line("  `id` uuid NOT NULL,", &mut notes).unwrap(), "  `id` char(36) NOT NULL,");
        assert_eq!(
            to_mysql.line("/*!50013 DEFINER=`app`@`localhost` SQL SECURITY DEFINER */ /*!50013 DEFINER=`gone`@`%` */", &mut notes).unwrap(),
            "/*!50013 DEFINER=`app`@`localhost` SQL SECURITY DEFINER */ /*!50013 DEFINER=CURRENT_USER */"
        );
        assert!(notes.len() >= 4, "{notes:?}");
        assert!(like("wp\\_%", "wp_blog") && like("shop", "SHOP") && !like("wp\\_%", "wpxblog"));
        assert!(skip_data_file("binlog.000178") && skip_data_file("SLWorks.err") && skip_data_file("mysql-bin.index"));
        assert!(!skip_data_file("ib_logfile0") && !skip_data_file("aria_log.00000001") && !skip_data_file("ddl_recovery.log") && !skip_data_file("mysql.ibd"));
    }

    #[test]
    fn imports_are_compared() {
        let a = Inventory { tables: [("posts".into(), 10), ("users".into(), 2)].into(), views: 1, ..Default::default() };
        let b = Inventory { tables: [("posts".into(), 9)].into(), views: 1, ..Default::default() };
        assert_eq!(compare(&a, &a), Vec::<String>::new());
        assert_eq!(compare(&a, &b).len(), 2);
    }
}

/// Real installs, read-only: `LOCARUST_TEST_SOURCE=C:\laragon cargo test import_from_source -- --ignored --nocapture`.
/// With LOCARUST_TEST_DBS=server:db,db (and runtime\bin services) the databases are cloned into
/// the development server, checked, and dropped again.
#[cfg(test)]
mod e2e {
    use super::*;

    #[test]
    #[ignore]
    fn import_from_source() {
        let root = std::env::var("LOCARUST_TEST_SOURCE").unwrap_or_else(|_| r"C:\laragon".into());
        let home = core::home();
        let scan = scan_json(&home, Path::new(&root)).expect("scan");
        println!("{} {} www={} php={}", scan["label"], scan["root"], scan["www"], scan["php"]);
        for p in scan["projects"].as_array().unwrap() {
            println!("  project {} -> {} php {} -> {} (install {}) db {} {}", p["folder"], p["name"], p["phpSource"], p["php"], p["phpInstall"], p["database"], p["root"]);
        }
        for s in scan["servers"].as_array().unwrap() {
            let dbs: Vec<String> = s["databases"].as_array().unwrap().iter().map(|d| format!("{}({})", d["name"].as_str().unwrap(), mb(d["size"].as_u64().unwrap()))).collect();
            println!("  server {} {} main={} running={} port={} data={} :: {}", s["id"], s["label"], s["main"], s["running"], s["port"], s["data"], dbs.join(" "));
        }
        let Ok(spec) = std::env::var("LOCARUST_TEST_DBS") else { return };
        let (server, dbs) = spec.split_once(':').expect("server:db,db");
        let settings = Settings::load(&home);
        let stack = core::Stack::start(&home, &settings).expect("start");
        let target = stack.db.clone().expect("mysql");
        let databases: Vec<String> = dbs.split(',').map(String::from).collect();
        // LOCARUST_TEST_PROJECTS=folder=name;folder=name
        let projects: Vec<PlanProject> = std::env::var("LOCARUST_TEST_PROJECTS")
            .unwrap_or_default()
            .split(';')
            .filter_map(|p| p.split_once('='))
            .map(|(folder, name)| PlanProject { folder: folder.into(), name: name.into(), php: String::new() })
            .collect();
        let password = std::env::var("LOCARUST_TEST_PASSWORD").unwrap_or_default();
        let plan = Plan { root: root.clone(), projects, servers: vec![PlanServer { id: server.into(), password, databases: databases.clone() }] };
        // Only what this test creates is removed afterwards.
        let projects_before: HashSet<String> = core::projects(&home).into_iter().collect();
        let dbs_before: HashSet<String> = target.databases().unwrap_or_default().into_iter().collect();
        let progress = |pct: Option<u64>, text: String| println!("  [{pct:?}] {text}");
        let outcome = run(&home, &settings, Some(&target), &plan, &progress);
        match &outcome {
            Ok(o) => println!("{}", o.report),
            Err(e) => println!("ERROR {e}"),
        }
        if let Ok(sql) = std::env::var("LOCARUST_TEST_CHECK") {
            println!("--- check
{}", target.run_sql(&sql).unwrap_or_else(|e| e));
        }
        for p in &plan.projects {
            let dir = www_dir(&home).join(&p.name);
            for f in [".env", "wp-config.php"] {
                if let Ok(t) = fs::read_to_string(dir.join(f)) {
                    println!("--- {}/{f}
{t}", p.name);
                }
            }
            println!("--- {}: {:?}", p.name, fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>()));
            if let Ok(t) = fs::read_to_string(dir.join("public/storage/file.txt")) {
                println!("--- link works: {t}");
            }
            println!("--- link target: {:?}", fs::read_link(dir.join("public/storage")));
            if std::env::var("LOCARUST_TEST_KEEP").is_err() && !projects_before.contains(&p.name) {
                let _ = fs::remove_dir_all(&dir);
            }
        }
        if std::env::var("LOCARUST_TEST_KEEP").is_err() {
            for db in databases.iter().filter(|d| !dbs_before.contains(*d)) {
                let _ = target.query(&format!("DROP DATABASE IF EXISTS {}", ident(db)));
            }
            let _ = target.query("DROP USER IF EXISTS 'app'@'localhost', 'app2'@'%'");
        }
        drop(stack);
        outcome.expect("run");
    }
}
