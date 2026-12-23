//! Publishing a project to a server over FTP, FTPS or SFTP, Git style: Locarust remembers each
//! file's state (local and on the server) at the last sync, so it can list what changed on
//! either side and send only that.
//!
//! Per project, in etc/deploy: `<project>.json` (connection and the last-sync state) and
//! `<project>.secret` (the password, encrypted for the Windows user with DPAPI).
//! Files the server would overwrite are first downloaded to backups\<project>_server_<time>.

use crate::core::{io, valid_name, write, www_dir};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub type Progress<'a> = crate::cache::Progress<'a>;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Remote {
    /// "ftp", "ftps" (explicit TLS) or "sftp".
    pub protocol: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Folder on the server that matches the project folder, e.g. /public_html.
    pub path: String,
    /// SFTP: private key file (the password field is then its passphrase).
    #[serde(default)]
    pub key_file: String,
    /// FTPS: accept a certificate made for another name (common on shared hosting).
    #[serde(default)]
    pub insecure_tls: bool,
    /// SFTP: the server key's SHA-256, pinned at the first connection.
    #[serde(default)]
    pub host_key: String,
}

/// A file's size and modification time (seconds) locally and on the server at the last sync.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub size: u64,
    pub mtime: u64,
    pub rsize: u64,
    pub rmtime: u64,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Config {
    pub remote: Remote,
    #[serde(default)]
    pub files: BTreeMap<String, Entry>,
}

type Stat = (u64, u64);

fn dir(home: &Path) -> PathBuf {
    home.join("etc/deploy")
}

pub fn load(home: &Path, project: &str) -> Option<Config> {
    let text = fs::read_to_string(dir(home).join(format!("{project}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

fn save(home: &Path, project: &str, config: &Config) -> Result<(), String> {
    write(&dir(home).join(format!("{project}.json")), &serde_json::to_string_pretty(config).map_err(|e| e.to_string())?)
}

pub fn has_secret(home: &Path, project: &str) -> bool {
    dir(home).join(format!("{project}.secret")).is_file()
}

/// Removes the connection, the sync state and the stored password.
pub fn forget(home: &Path, project: &str) {
    let _ = fs::remove_file(dir(home).join(format!("{project}.json")));
    let _ = fs::remove_file(dir(home).join(format!("{project}.secret")));
}

pub fn validate(r: &Remote) -> Result<(), String> {
    let host_ok = !r.host.is_empty() && r.host.len() <= 253 && r.host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b));
    if !["ftp", "ftps", "sftp"].contains(&r.protocol.as_str()) {
        return Err(t!("Choose FTP, FTPS or SFTP."));
    }
    if !host_ok {
        return Err(t!("Invalid server address."));
    }
    if r.user.is_empty() || r.user.len() > 128 || r.user.contains(['\r', '\n']) {
        return Err(t!("Invalid user name."));
    }
    if !r.path.is_empty() && (!r.path.starts_with('/') || r.path.contains(['\r', '\n', '\\']) || r.path.split('/').any(|p| p == "..")) {
        return Err(t!("The server folder must start with / (e.g. /public_html)."));
    }
    Ok(())
}

// ---------- password (DPAPI) ----------

fn blob(data: &[u8]) -> windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB {
    windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 }
}

fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
    let input = blob(data);
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let ok = unsafe {
        if protect {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut out)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut out)
        }
    };
    if ok == 0 {
        return Err(t!("The stored password could not be read; enter it again."));
    }
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe { LocalFree(out.pbData.cast()) };
    Ok(bytes)
}

pub fn set_secret(home: &Path, project: &str, password: &str) -> Result<(), String> {
    let path = dir(home).join(format!("{project}.secret"));
    io(fs::create_dir_all(dir(home)), &dir(home))?;
    io(fs::write(&path, dpapi(password.as_bytes(), true)?), &path)
}

fn secret(home: &Path, project: &str) -> Result<String, String> {
    let path = dir(home).join(format!("{project}.secret"));
    let data = fs::read(&path).map_err(|_| t!("No password is stored for this server; enter it in the connection settings."))?;
    String::from_utf8(dpapi(&data, false)?).map_err(|e| e.to_string())
}

// ---------- ignore list ----------

/// Never synced in either direction.
const ALWAYS: &[&str] = &[".git/", ".svn/", ".hg/", "node_modules/", ".locarustignore", "locarust.txt", ".DS_Store", "Thumbs.db"];

/// Written to a new .locarustignore: local settings that must not replace the server's.
const DEFAULT_IGNORE: &str = "# Files Locarust never publishes or downloads (one pattern per line, * is a wildcard,
# a trailing / means a folder, a leading / means from the project root).
# Local settings: the server keeps its own.
.env
.env.*
wp-config.php
configuration.php
LocalSettings.php
config.inc.php
# Editors and caches
.idea/
.vscode/
*.log
/storage/framework/cache/
/storage/framework/sessions/
/storage/framework/views/
/storage/logs/
/wp-content/cache/
";

pub fn ensure_ignore_file(project_dir: &Path) -> Result<(), String> {
    let path = project_dir.join(".locarustignore");
    if path.exists() { Ok(()) } else { write(&path, DEFAULT_IGNORE) }
}

pub struct Ignore(Vec<String>);

impl Ignore {
    pub fn load(project_dir: &Path) -> Ignore {
        let own = fs::read_to_string(project_dir.join(".locarustignore")).unwrap_or_default();
        let lines = ALWAYS.iter().map(|s| s.to_string()).chain(
            own.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('#')),
        );
        Ignore(lines.collect())
    }

    /// `rel` uses / and has no leading slash; `is_dir` for folders.
    pub fn matches(&self, rel: &str, is_dir: bool) -> bool {
        self.0.iter().any(|pattern| {
            let (pat, dir_only) = match pattern.strip_suffix('/') {
                Some(p) => (p, true),
                None => (pattern.as_str(), false),
            };
            if dir_only && !is_dir {
                return false;
            }
            match pat.strip_prefix('/') {
                Some(anchored) => glob(anchored, rel),
                None if pat.contains('/') => glob(pat, rel),
                None => glob(pat, rel.rsplit('/').next().unwrap_or(rel)),
            }
        })
    }
}

/// `*` matches any run of characters except /, `?` one character.
fn glob(pat: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pat.chars().collect(), text.chars().collect());
    fn go(p: &[char], t: &[char]) -> bool {
        match (p.first(), t.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], t) || (!t.is_empty() && t[0] != '/' && go(p, &t[1..])),
            (Some('?'), Some(c)) if *c != '/' => go(&p[1..], &t[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => go(&p[1..], &t[1..]),
            _ => false,
        }
    }
    go(&p, &t)
}

/// A relative path from the server that is safe to create locally.
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty()
        && rel.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|']))
}

// ---------- local files ----------

fn mtime_of(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn local_tree(project_dir: &Path, ignore: &Ignore) -> BTreeMap<String, Stat> {
    let mut out = BTreeMap::new();
    let mut stack = vec![(project_dir.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() || ignore.matches(&rel, kind.is_dir()) {
                continue;
            }
            if kind.is_dir() {
                stack.push((entry.path(), rel));
            } else if let Ok(meta) = entry.metadata() {
                out.insert(rel, (meta.len(), mtime_of(&meta)));
            }
        }
    }
    out
}

fn local_stat(path: &Path) -> Option<Stat> {
    fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| (m.len(), mtime_of(&m)))
}

// ---------- connections ----------

enum Conn {
    Ftp(suppaftp::NativeTlsFtpStream),
    Sftp(ssh2::Sftp, #[allow(dead_code)] ssh2::Session),
}

const TIMEOUT: Duration = Duration::from_secs(30);

fn net_err(e: impl std::fmt::Display) -> String {
    t!("Server error: {error}", error = e)
}

/// The server key's SHA-256 in hex.
fn fingerprint(session: &ssh2::Session) -> String {
    session.host_key_hash(ssh2::HashType::Sha256).map(|h| h.iter().map(|b| format!("{b:02x}")).collect()).unwrap_or_default()
}

/// Connects and logs in; for SFTP also returns the server key fingerprint.
fn connect(r: &Remote, password: &str) -> Result<(Conn, String), String> {
    validate(r)?;
    let addr = (r.host.as_str(), r.port)
        .to_socket_addrs()
        .map_err(|e| t!("Could not find {host}: {error}", host = r.host, error = e))?
        .next()
        .ok_or_else(|| t!("Invalid server address."))?;
    if r.protocol == "sftp" {
        let tcp = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(net_err)?;
        let mut session = ssh2::Session::new().map_err(net_err)?;
        session.set_tcp_stream(tcp);
        session.set_timeout(TIMEOUT.as_millis() as u32);
        session.handshake().map_err(net_err)?;
        let key = fingerprint(&session);
        if !r.host_key.is_empty() && r.host_key != key {
            return Err(t!("The server's SSH key has changed. If you did not expect this, do not connect; otherwise remove the connection and add it again."));
        }
        if r.key_file.is_empty() {
            session.userauth_password(&r.user, password).map_err(|_| t!("Login failed: check the user name and password."))?;
        } else {
            let pass = (!password.is_empty()).then_some(password);
            session
                .userauth_pubkey_file(&r.user, None, Path::new(&r.key_file), pass)
                .map_err(|e| t!("Login with the key file failed: {error}", error = e))?;
        }
        let sftp = session.sftp().map_err(|_| t!("This account can sign in over SSH but has no SFTP access (often an FTP-only user). Use FTP, or create an SSH/SFTP user in the hosting panel."))?;
        return Ok((Conn::Sftp(sftp, session), key));
    }
    let mut ftp = suppaftp::NativeTlsFtpStream::connect_timeout(addr, TIMEOUT).map_err(net_err)?;
    if r.protocol == "ftps" {
        use suppaftp::native_tls::TlsConnector;
        let tls = TlsConnector::builder()
            .danger_accept_invalid_certs(r.insecure_tls)
            .danger_accept_invalid_hostnames(r.insecure_tls)
            .build()
            .map_err(net_err)?;
        ftp = ftp.into_secure(suppaftp::NativeTlsConnector::from(tls), &r.host).map_err(|e| {
            let text = e.to_string();
            if text.contains("500") || text.contains("502") || text.contains("504") {
                t!("This server does not offer FTPS (encrypted FTP). Choose SFTP if the host gives SSH access, otherwise FTP.")
            } else {
                t!("TLS failed: {error}", error = text)
            }
        })?;
    }
    ftp.login(r.user.as_str(), password).map_err(|_| t!("Login failed: check the user name and password."))?;
    ftp.transfer_type(suppaftp::types::FileType::Binary).map_err(net_err)?;
    // Servers behind NAT often announce a private address for passive transfers.
    ftp.set_passive_nat_workaround(true);
    Ok((Conn::Ftp(ftp), String::new()))
}

/// Seconds since 1970 for a UTC date and time of day (MDTM answers in UTC).
fn unix_seconds(y: i64, m: i64, d: i64, secs: i64) -> u64 {
    // Days from civil (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days * 86_400 + secs).max(0) as u64
}

fn join(root: &str, rel: &str) -> String {
    let root = root.trim_end_matches('/');
    if rel.is_empty() { if root.is_empty() { "/".into() } else { root.into() } } else { format!("{root}/{rel}") }
}

impl Conn {
    /// Files under `root` (relative paths), skipping ignored folders.
    fn tree(&mut self, root: &str, ignore: &Ignore, progress: Progress) -> Result<BTreeMap<String, Stat>, String> {
        let mut out = BTreeMap::new();
        let mut dirs = vec![String::new()];
        let mut seen = 0;
        while let Some(rel_dir) = dirs.pop() {
            seen += 1;
            if seen % 10 == 0 {
                progress(None, t!("Reading the server… {count} folders", count = seen));
            }
            for (name, is_dir, stat) in self.list_dir(&join(root, &rel_dir))? {
                if name == "." || name == ".." {
                    continue;
                }
                let rel = if rel_dir.is_empty() { name } else { format!("{rel_dir}/{name}") };
                if !safe_rel(&rel) || ignore.matches(&rel, is_dir) {
                    continue;
                }
                if is_dir {
                    dirs.push(rel);
                } else {
                    out.insert(rel, stat);
                }
            }
        }
        Ok(out)
    }

    /// (name, is folder, (size, mtime)) of one folder.
    fn list_dir(&mut self, path: &str) -> Result<Vec<(String, bool, Stat)>, String> {
        match self {
            Conn::Sftp(sftp, _) => Ok(sftp
                .readdir(Path::new(path))
                .map_err(net_err)?
                .into_iter()
                .filter_map(|(p, st)| {
                    let name = p.file_name()?.to_string_lossy().into_owned();
                    (st.is_dir() || st.is_file()).then(|| (name, st.is_dir(), (st.size.unwrap_or(0), st.mtime.unwrap_or(0))))
                })
                .collect()),
            Conn::Ftp(ftp) => {
                // MLSD gives exact facts; old servers only have LIST.
                let (lines, mlsd) = match ftp.mlsd(Some(path)) {
                    Ok(lines) => (lines, true),
                    Err(_) => (ftp.list(Some(path)).map_err(net_err)?, false),
                };
                Ok(lines
                    .iter()
                    .filter_map(|line| {
                        let f = if mlsd { suppaftp::list::ListParser::parse_mlsd(line).ok()? } else { line.parse::<suppaftp::list::File>().ok()? };
                        let mtime = f.modified().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                        (f.is_directory() || f.is_file()).then(|| (f.name().to_string(), f.is_directory(), (f.size() as u64, mtime)))
                    })
                    .collect())
            }
        }
    }

    /// The folder the account starts in.
    fn home(&mut self) -> Option<String> {
        match self {
            Conn::Sftp(sftp, _) => sftp.realpath(Path::new(".")).ok().map(|p| p.to_string_lossy().replace('\\', "/")),
            Conn::Ftp(ftp) => ftp.pwd().ok(),
        }
    }

    fn stat(&mut self, path: &str) -> Option<Stat> {
        match self {
            Conn::Sftp(sftp, _) => sftp.stat(Path::new(path)).ok().map(|st| (st.size.unwrap_or(0), st.mtime.unwrap_or(0))),
            Conn::Ftp(ftp) => {
                let size = ftp.size(path).ok()? as u64;
                let mtime = ftp
                    .mdtm(path)
                    .map(|t| unix_seconds(t.year() as i64, t.month() as i64, t.day() as i64, t.hour() as i64 * 3600 + t.minute() as i64 * 60 + t.second() as i64))
                    .unwrap_or(0);
                Some((size, mtime))
            }
        }
    }

    fn download(&mut self, path: &str, to: &Path) -> Result<(), String> {
        if let Some(parent) = to.parent() {
            io(fs::create_dir_all(parent), parent)?;
        }
        let part = to.with_extension("locarust-part");
        let mut file = io(fs::File::create(&part), &part)?;
        let result = match self {
            Conn::Sftp(sftp, _) => {
                let mut remote = sftp.open(Path::new(path)).map_err(net_err)?;
                std::io::copy(&mut remote, &mut file).map(|_| ()).map_err(net_err)
            }
            Conn::Ftp(ftp) => ftp
                .retr(path, |reader| std::io::copy(reader, &mut file).map_err(suppaftp::FtpError::ConnectionError))
                .map(|_| ())
                .map_err(net_err),
        };
        drop(file);
        match result {
            Ok(()) => io(fs::rename(&part, to), to),
            Err(e) => {
                let _ = fs::remove_file(&part);
                Err(e)
            }
        }
    }

    fn upload(&mut self, from: &Path, path: &str, made: &mut BTreeSet<String>) -> Result<(), String> {
        // Create the missing parent folders once per run.
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let mut current = String::new();
        for part in &parts[..parts.len() - 1] {
            current = format!("{current}/{part}");
            if made.insert(current.clone()) {
                match self {
                    Conn::Sftp(sftp, _) => {
                        if sftp.stat(Path::new(&current)).is_err() {
                            sftp.mkdir(Path::new(&current), 0o755).map_err(net_err)?;
                        }
                    }
                    Conn::Ftp(ftp) => {
                        let _ = ftp.mkdir(&current); // exists already: an error we can ignore
                    }
                }
            }
        }
        let mut file = io(fs::File::open(from), from)?;
        match self {
            Conn::Sftp(sftp, _) => {
                let mut remote = sftp.create(Path::new(path)).map_err(net_err)?;
                std::io::copy(&mut file, &mut remote).map_err(net_err)?;
                remote.flush().map_err(net_err)
            }
            Conn::Ftp(ftp) => ftp.put_file(path, &mut file).map(|_| ()).map_err(net_err),
        }
    }

    fn delete(&mut self, path: &str) -> Result<(), String> {
        match self {
            Conn::Sftp(sftp, _) => sftp.unlink(Path::new(path)).map_err(net_err),
            Conn::Ftp(ftp) => ftp.rm(path).map_err(net_err),
        }
    }
}

// ---------- commands ----------

fn project_dir(home: &Path, project: &str) -> Result<PathBuf, String> {
    let dir = www_dir(home).join(project);
    if valid_name(project) && dir.is_dir() { Ok(dir) } else { Err(t!("Invalid project name.")) }
}

/// The folder the server puts this account in; it usually cannot go higher, so that is the site.
fn login_folder(conn: &mut Conn) -> String {
    conn.home().filter(|h| h.starts_with('/')).unwrap_or_else(|| "/".into())
}

fn open(home: &Path, project: &str) -> Result<(Config, Conn), String> {
    let config = load(home, project).ok_or_else(|| t!("This project has no server connection yet."))?;
    let (conn, _) = connect(&config.remote, &secret(home, project)?)?;
    Ok((config, conn))
}

/// Saves the connection after a successful test; pins the SFTP server key.
pub fn configure(home: &Path, project: &str, mut remote: Remote, password: Option<&str>) -> Result<String, String> {
    let password = match password.filter(|p| !p.is_empty()) {
        Some(p) => p.to_string(),
        None => secret(home, project).unwrap_or_default(),
    };
    let mut config = load(home, project).unwrap_or_default();
    let same_server = config.remote.host == remote.host && config.remote.port == remote.port && config.remote.protocol == remote.protocol;
    remote.host_key = if same_server { config.remote.host_key.clone() } else { String::new() };
    let (mut conn, key) = connect(&remote, &password)?;
    if remote.path.is_empty() {
        remote.path = login_folder(&mut conn);
    }
    if !same_server || config.remote.path != remote.path {
        config.files.clear(); // another server or folder: the old sync state means nothing there
    }
    if let Err(e) = conn.list_dir(&remote.path) {
        // Most FTP accounts are locked to their own folder, which they see as "/".
        return Err(match conn.home() {
            Some(home) => t!("The server folder {path} could not be read. This account starts in {home}; the server folder is relative to it (often just {home}).", path = remote.path, home = home),
            None => t!("The server folder {path} could not be read: {error}", path = remote.path, error = e),
        });
    }
    if remote.protocol == "sftp" {
        remote.host_key = key;
    }
    config.remote = remote;
    set_secret(home, project, &password)?;
    save(home, project, &config)?;
    if let Ok(dir) = project_dir(home, project) {
        ensure_ignore_file(&dir)?;
    }
    Ok(t!("Connected to {host}.", host = config.remote.host))
}

/// What changed since the last sync. state: added, modified, deleted (local, to publish);
/// server_added, server_modified, server_deleted (to download); conflict (changed on both sides);
/// differs (both exist, never synced, different sizes).
pub fn status(home: &Path, project: &str, progress: Progress) -> Result<Vec<serde_json::Value>, String> {
    let dir = project_dir(home, project)?;
    let (mut config, mut conn) = open(home, project)?;
    let ignore = Ignore::load(&dir);
    progress(None, t!("Reading the server…"));
    let remote = conn.tree(&config.remote.path, &ignore, progress)?;
    let local = local_tree(&dir, &ignore);
    let mut out = Vec::new();
    let paths: BTreeSet<&String> = local.keys().chain(remote.keys()).chain(config.files.keys()).collect();
    let mut baseline = Vec::new();
    for path in paths {
        if ignore.matches(path, false) {
            continue;
        }
        let (l, r, s) = (local.get(path), remote.get(path), config.files.get(path));
        let state = match s {
            None => match (l, r) {
                (Some(_), None) => "added",
                (None, Some(_)) => "server_added",
                (Some(l), Some(r)) if l.0 == r.0 => {
                    // Same size on both sides and never synced: taken as the same file.
                    baseline.push((path.clone(), Entry { size: l.0, mtime: l.1, rsize: r.0, rmtime: r.1 }));
                    continue;
                }
                (Some(_), Some(_)) => "differs",
                (None, None) => continue,
            },
            Some(s) => {
                let local_changed = l.map(|l| (l.0, l.1)) != Some((s.size, s.mtime));
                let remote_changed = r.map(|r| (r.0, r.1)) != Some((s.rsize, s.rmtime));
                match (local_changed, remote_changed, l.is_some(), r.is_some()) {
                    (false, false, _, _) => continue,
                    (_, _, false, false) => {
                        baseline.push((path.clone(), Entry::default())); // gone on both sides
                        continue;
                    }
                    (true, false, true, _) => "modified",
                    (true, false, false, _) => "deleted",
                    (false, true, _, true) => "server_modified",
                    (false, true, _, false) => "server_deleted",
                    (true, true, _, _) => "conflict",
                }
            }
        };
        let size = l.or(r).map(|x| x.0).unwrap_or(0);
        out.push(serde_json::json!({ "path": path, "state": state, "size": size, "local": l.map(|x| x.1), "remote": r.map(|x| x.1) }));
    }
    if !baseline.is_empty() {
        for (path, entry) in baseline {
            if entry == Entry::default() {
                config.files.remove(&path);
            } else {
                config.files.insert(path, entry);
            }
        }
        save(home, project, &config)?;
    }
    Ok(out)
}

/// Uploads the chosen files (and deletes on the server the chosen ones that are gone locally).
/// The server's current copies are downloaded to backups first.
pub fn publish(home: &Path, project: &str, paths: &[String], progress: Progress) -> Result<String, String> {
    let dir = project_dir(home, project)?;
    let (mut config, mut conn) = open(home, project)?;
    let ignore = Ignore::load(&dir);
    let backup = crate::backup::backups_dir(home).join(format!("{project}_server_{}", crate::win::stamp()));
    let mut made = BTreeSet::new();
    let (mut sent, mut removed, mut saved) = (0, 0, 0);
    for (i, rel) in paths.iter().enumerate() {
        if !safe_rel(rel) || ignore.matches(rel, false) {
            continue;
        }
        progress(Some((i * 100 / paths.len()) as u64), t!("Publishing {file}", file = rel));
        let target = join(&config.remote.path, rel);
        let local = dir.join(rel);
        if conn.stat(&target).is_some() {
            conn.download(&target, &backup.join(rel))?;
            saved += 1;
        }
        match local_stat(&local) {
            Some((size, mtime)) => {
                conn.upload(&local, &target, &mut made)?;
                let (rsize, rmtime) = conn.stat(&target).unwrap_or((size, 0));
                config.files.insert(rel.clone(), Entry { size, mtime, rsize, rmtime });
                sent += 1;
            }
            None => {
                if saved > 0 || conn.stat(&target).is_some() {
                    let _ = conn.delete(&target);
                }
                config.files.remove(rel);
                removed += 1;
            }
        }
        // Saved after every file: an interrupted run keeps what was done.
        save(home, project, &config)?;
    }
    let mut msg = t!("{sent} files published, {removed} deleted on the server.", sent = sent, removed = removed);
    if saved > 0 {
        msg.push(' ');
        msg.push_str(&t!("The server's previous versions are in {folder}.", folder = backup.display()));
    }
    Ok(msg)
}

/// Downloads the chosen files from the server (and deletes locally the chosen ones that are
/// gone on the server). Local files that get replaced are copied to backups first.
pub fn download(home: &Path, project: &str, paths: &[String], progress: Progress) -> Result<String, String> {
    let dir = project_dir(home, project)?;
    let (mut config, mut conn) = open(home, project)?;
    let ignore = Ignore::load(&dir);
    let backup = crate::backup::backups_dir(home).join(format!("{project}_local_{}", crate::win::stamp()));
    let (mut got, mut removed) = (0, 0);
    for (i, rel) in paths.iter().enumerate() {
        if !safe_rel(rel) || ignore.matches(rel, false) {
            continue;
        }
        progress(Some((i * 100 / paths.len()) as u64), t!("Downloading {file}", file = rel));
        let local = dir.join(rel);
        if local.is_file() {
            let copy = backup.join(rel);
            if let Some(parent) = copy.parent() {
                io(fs::create_dir_all(parent), parent)?;
            }
            io(fs::copy(&local, &copy), &copy)?;
        }
        let source = join(&config.remote.path, rel);
        match conn.stat(&source) {
            Some((rsize, rmtime)) => {
                conn.download(&source, &local)?;
                let (size, mtime) = local_stat(&local).unwrap_or_default();
                config.files.insert(rel.clone(), Entry { size, mtime, rsize, rmtime });
                got += 1;
            }
            None => {
                let _ = fs::remove_file(&local);
                config.files.remove(rel);
                removed += 1;
            }
        }
        save(home, project, &config)?;
    }
    Ok(t!("{count} files downloaded, {removed} deleted locally.", count = got, removed = removed))
}

/// A new project from a server: connects, downloads every file (local settings files too, once)
/// and records the state.
pub fn clone(home: &Path, project: &str, mut remote: Remote, password: &str, progress: Progress) -> Result<String, String> {
    if !valid_name(project) {
        return Err(t!("Invalid project name."));
    }
    let dir = www_dir(home).join(project);
    if dir.exists() {
        return Err(t!("{name} already exists.", name = project));
    }
    let (mut conn, key) = connect(&remote, password)?;
    if remote.path.is_empty() {
        remote.path = login_folder(&mut conn);
    }
    let only_always = Ignore(ALWAYS.iter().map(|s| s.to_string()).collect());
    progress(None, t!("Reading the server…"));
    let files = conn.tree(&remote.path, &only_always, progress)?;
    io(fs::create_dir_all(&dir), &dir)?;
    let mut config = Config { remote, files: BTreeMap::new() };
    if config.remote.protocol == "sftp" {
        config.remote.host_key = key;
    }
    set_secret(home, project, password)?;
    let total = files.len().max(1);
    let mut bytes = 0u64;
    for (i, (rel, (rsize, rmtime))) in files.iter().enumerate() {
        bytes += rsize;
        progress(
            Some((i * 100 / total) as u64),
            t!("Downloading {done}/{total} · {size} MB", done = i + 1, total = files.len(), size = format!("{:.1}", bytes as f64 / 1_048_576.0)),
        );
        let local = dir.join(rel);
        conn.download(&join(&config.remote.path, rel), &local)?;
        let (size, mtime) = local_stat(&local).unwrap_or_default();
        config.files.insert(rel.clone(), Entry { size, mtime, rsize: *rsize, rmtime: *rmtime });
        if i % 50 == 0 {
            save(home, project, &config)?;
        }
    }
    save(home, project, &config)?;
    ensure_ignore_file(&dir)?;
    Ok(t!("{name} was downloaded from the server ({count} files).", name = project, count = files.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignore_patterns() {
        let ig = Ignore(vec![".env".into(), "*.log".into(), "/storage/logs/".into(), "node_modules/".into(), "wp-content/cache/".into()]);
        assert!(ig.matches(".env", false));
        assert!(ig.matches("sub/.env", false));
        assert!(!ig.matches(".env.example", false));
        assert!(ig.matches("logs/error.log", false));
        assert!(ig.matches("storage/logs", true));
        assert!(!ig.matches("app/storage/logs", true));
        assert!(ig.matches("a/node_modules", true));
        assert!(!ig.matches("node_modules", false));
        assert!(ig.matches("wp-content/cache", true));
    }

    #[test]
    fn server_paths_are_checked() {
        assert!(safe_rel("wp-content/themes/a.php"));
        assert!(!safe_rel("../etc/passwd"));
        assert!(!safe_rel("a/../../b"));
        assert!(!safe_rel("c:/x"));
        assert!(!safe_rel("a\\b"));
    }

    #[test]
    fn mdtm_seconds() {
        assert_eq!(unix_seconds(1970, 1, 1, 0), 0);
        assert_eq!(unix_seconds(2026, 12, 2, 3600), 1_796_173_200);
    }

    /// Against a real server: LOCARUST_TEST_REMOTE="sftp user pass 127.0.0.1 2222 /upload"
    /// `cargo test deploy::tests::round_trip -- --ignored`
    #[test]
    #[ignore]
    fn round_trip() {
        let spec = std::env::var("LOCARUST_TEST_REMOTE").expect("LOCARUST_TEST_REMOTE");
        let p: Vec<&str> = spec.split(' ').collect();
        let remote = Remote { protocol: p[0].into(), user: p[1].into(), host: p[3].into(), port: p[4].parse().unwrap(), path: p[5].into(), insecure_tls: true, ..Default::default() };
        let home = std::env::temp_dir().join(format!("locarust-deploy-{}-{}", p[0], std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let site = www_dir(&home).join("site");
        fs::create_dir_all(site.join("css/deep")).unwrap();
        fs::write(site.join("index.php"), "<?php echo 1;").unwrap();
        fs::write(site.join("css/deep/a.css"), "a{}").unwrap();
        fs::write(site.join(".env"), "SECRET=1").unwrap();
        fs::create_dir_all(site.join("node_modules/x")).unwrap();
        fs::write(site.join("node_modules/x/i.js"), "x").unwrap();
        let none = |_: Option<u64>, _: String| {};
        let state = |list: &[serde_json::Value], path: &str| {
            list.iter().find(|v| v["path"] == path).map(|v| v["state"].as_str().unwrap().to_string()).unwrap_or_default()
        };

        configure(&home, "site", remote.clone(), Some(p[2])).unwrap();
        let s = status(&home, "site", &none).unwrap();
        assert_eq!(state(&s, "index.php"), "added");
        assert_eq!(state(&s, "css/deep/a.css"), "added");
        assert!(s.iter().all(|v| v["path"] != ".env" && !v["path"].as_str().unwrap().starts_with("node_modules")), "{s:?}");
        let paths: Vec<String> = s.iter().map(|v| v["path"].as_str().unwrap().to_string()).collect();
        publish(&home, "site", &paths, &none).unwrap();
        assert!(status(&home, "site", &none).unwrap().is_empty());

        // A local edit, and a clone that edits the server copy of another file.
        std::thread::sleep(Duration::from_millis(1100));
        fs::write(site.join("index.php"), "<?php echo 22;").unwrap();
        clone(&home, "copy", remote.clone(), p[2], &none).unwrap();
        assert_eq!(fs::read_to_string(www_dir(&home).join("copy/css/deep/a.css")).unwrap(), "a{}");
        assert!(!www_dir(&home).join("copy/.env").exists());
        std::thread::sleep(Duration::from_millis(1100));
        fs::write(www_dir(&home).join("copy/css/deep/a.css"), "b{color:red}").unwrap();
        publish(&home, "copy", &["css/deep/a.css".to_string()], &none).unwrap();

        let s = status(&home, "site", &none).unwrap();
        assert_eq!(state(&s, "index.php"), "modified");
        assert_eq!(state(&s, "css/deep/a.css"), "server_modified");
        download(&home, "site", &["css/deep/a.css".to_string()], &none).unwrap();
        assert_eq!(fs::read_to_string(site.join("css/deep/a.css")).unwrap(), "b{color:red}");
        publish(&home, "site", &["index.php".to_string()], &none).unwrap();
        assert!(status(&home, "site", &none).unwrap().is_empty());

        // Deleting locally and publishing removes the file on the server.
        fs::remove_file(site.join("index.php")).unwrap();
        let s = status(&home, "site", &none).unwrap();
        assert_eq!(state(&s, "index.php"), "deleted");
        publish(&home, "site", &["index.php".to_string()], &none).unwrap();
        let s = status(&home, "copy", &none).unwrap();
        assert_eq!(state(&s, "index.php"), "server_deleted");
        let _ = fs::remove_dir_all(&home);
    }

    /// Read-only check against a real server (connects, lists, writes nothing there):
    /// LOCARUST_TEST_REMOTE as in round_trip.
    #[test]
    #[ignore]
    fn probe() {
        let spec = std::env::var("LOCARUST_TEST_REMOTE").expect("LOCARUST_TEST_REMOTE");
        let p: Vec<&str> = spec.splitn(6, ' ').collect();
        let remote = Remote { protocol: p[0].into(), user: p[1].into(), host: p[3].into(), port: p[4].parse().unwrap(), path: p[5].into(), ..Default::default() };
        let home = std::env::temp_dir().join(format!("locarust-probe-{}", std::process::id()));
        fs::create_dir_all(www_dir(&home).join("site")).unwrap();
        let none = |_: Option<u64>, _: String| {};
        let result = configure(&home, "site", remote, Some(p[2])).and_then(|m| status(&home, "site", &none).map(|s| format!("{m} {} files on the server: {:?}", s.len(), s.iter().take(5).map(|v| v["path"].clone()).collect::<Vec<_>>())));
        let _ = fs::remove_dir_all(&home);
        println!("PROBE: {result:?}");
    }

    #[test]
    fn password_round_trip() {
        let enc = dpapi(b"s3cret!", true).unwrap();
        assert_ne!(enc, b"s3cret!");
        assert_eq!(dpapi(&enc, false).unwrap(), b"s3cret!");
    }
}
