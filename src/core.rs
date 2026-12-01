//! Arayüzden bağımsız çekirdek: sürümler, ayarlar, projeler, hosts ve servisler.

use std::collections::BTreeMap;
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use crate::mysql::{self, Db};
use crate::win::Job;

pub const TLD: &str = "slw";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
// Laragon/XAMPP'ın 9000 portuyla çakışmasın diye 9100'den başlar.
// Windows'ta php-cgi tek istek işler; kendi kendine istek atan uygulama kilitlenmesin diye birkaç tane açılır.
pub const PHP_BASE_PORT: u16 = 9100;
pub const PHP_WORKERS: u16 = 4;

/// Her PHP sürümü ayrı bir havuzdur: 0. havuz 9100-9103, 1. havuz 9104-9107...
fn pool_ports(index: usize) -> std::ops::Range<u16> {
    let start = PHP_BASE_PORT + index as u16 * PHP_WORKERS;
    start..start + PHP_WORKERS
}
const PHP_EXTENSIONS: &[&str] = &[
    "curl", "fileinfo", "gd", "intl", "mbstring", "exif", "mysqli", "openssl", "pdo_mysql",
    "pdo_pgsql", "pdo_sqlite", "pgsql", "sodium", "sqlite3", "zip", "opcache",
];

/// Taşınabilir kök klasör: LOCARUST_HOME, yoksa exe'nin klasörü.
pub fn home() -> PathBuf {
    std::env::var_os("LOCARUST_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// nginx ve php.ini ters bölüyü kaçış karakteri sayabildiği için düz bölü kullanılır.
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

// ---------- sürümler ----------

/// "8.5.10" > "8.5.9" olacak şekilde sayıları sayı olarak karşılaştırır.
pub(crate) fn version_key(name: &str) -> Vec<u32> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect()
}

fn exe_name(service: &str) -> &'static str {
    match service {
        "nginx" => "nginx.exe",
        "mysql" => "bin/mysqld.exe",
        _ => "php-cgi.exe",
    }
}

/// bin/<servis>/<sürüm>/ altındaki her klasör bir sürümdür; en yeni en üstte.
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

// ---------- ayarlar ----------

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub nginx: String,
    pub php: String,
    /// Boş = veritabanı kapalı.
    pub mysql: String,
    pub port: u16,
    pub db_port: u16,
    /// Locarust açılınca servisleri kendiliğinden başlat.
    pub autostart: bool,
    /// Varsayılandan farklı PHP sürümü seçilmiş projeler: proje adı -> sürüm klasörü.
    pub project_php: BTreeMap<String, String>,
}

impl Settings {
    /// Kayıtlı sürüm artık yoksa en yeni sürüme düşer.
    pub fn load(home: &Path) -> Self {
        let json: serde_json::Value = fs::read_to_string(home.join("locarust.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let pick = |service: &str| {
            let all = versions(home, service);
            let saved = json[service].as_str();
            if saved == Some("") {
                return String::new(); // kullanıcı kapattı
            }
            saved
                .filter(|v| all.iter().any(|a| a == v))
                .map(String::from)
                .or_else(|| all.first().cloned())
                .unwrap_or_default()
        };
        let port = |key: &str, default: u16| {
            json[key]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p != 0)
                .unwrap_or(default)
        };
        Settings {
            nginx: pick("nginx"),
            php: pick("php"),
            mysql: pick("mysql"),
            port: port("port", 80),
            db_port: port("db_port", 3306),
            autostart: json["autostart"].as_bool().unwrap_or(false),
            project_php: json["projects"]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v["php"].as_str()?.to_string())))
                        .filter(|(k, v)| valid_name(k) && !v.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        let json = serde_json::json!({
            "nginx": self.nginx, "php": self.php, "mysql": self.mysql,
            "port": self.port, "db_port": self.db_port, "autostart": self.autostart,
            "projects": self.project_php.iter().map(|(k, v)| (k.clone(), serde_json::json!({ "php": v }))).collect::<serde_json::Map<_, _>>(),
        });
        write(&home.join("locarust.json"), &format!("{json:#}\n"))
    }

    /// Projenin PHP sürümü: kendine seçilmişi, yoksa varsayılan.
    pub fn php_for(&self, project: &str) -> &str {
        self.project_php.get(project).map(String::as_str).unwrap_or(&self.php)
    }

    /// Çalıştırılacak PHP sürümleri: önce varsayılan, sonra projelerin seçtiği kurulu sürümler.
    pub fn php_pools(&self, home: &Path) -> Vec<String> {
        let installed = versions(home, "php");
        let mut pools = vec![self.php.clone()];
        for name in projects(home) {
            let v = self.php_for(&name);
            if installed.iter().any(|i| i == v) && !pools.iter().any(|p| p == v) {
                pools.push(v.to_string());
            }
        }
        pools
    }

    pub fn url(&self, project: &str) -> String {
        match self.port {
            80 => format!("http://{project}.{TLD}/"),
            p => format!("http://{project}.{TLD}:{p}/"),
        }
    }
}

// ---------- projeler ----------

/// Ad; klasör, nginx ayarı ve hosts dosyasına girdiği için sıkı denetlenir.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// www altındaki her uygun klasör bir projedir.
pub fn projects(home: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(home.join("www"))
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

/// Site kökü: Laravel/Symfony `public`, Drupal `web`, CakePHP `webroot`; yoksa klasörün kendisi.
fn docroot(dir: &Path) -> PathBuf {
    let candidates = ["public", "web", "webroot"].map(|d| dir.join(d));
    candidates
        .iter()
        .find(|d| d.join("index.php").is_file())
        .or_else(|| candidates.iter().find(|d| d.is_dir() && d.ends_with("public")))
        .cloned()
        .unwrap_or_else(|| dir.to_path_buf())
}

/// Projenin hangi teknolojiyle yazıldığını dosyalarından tahmin eder (yalnızca gösterim için).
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
        "Statik"
    }
}

/// Klasörün diskte kapladığı toplam bayt (bağlantılar izlenmez).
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
        return Err("Proje adı yalnızca küçük harf (a-z), rakam ve tire içerebilir.".into());
    }
    let dir = home.join("www").join(name);
    if dir.exists() {
        return Err(format!("{} zaten var.", dir.display()));
    }
    write(
        &dir.join("public").join("index.php"),
        &format!("<?php\n\necho '<h1>{name}.{TLD} çalışıyor</h1>';\necho '<p>PHP ' . PHP_VERSION . '</p>';\n"),
    )?;
    write_project_info(home, name, settings, with_db)
}

/// Projeye bağlantı bilgilerini içeren locarust.txt yazar ve git dışında tutar.
pub fn write_project_info(home: &Path, name: &str, settings: &Settings, with_db: bool) -> Result<(), String> {
    let dir = home.join("www").join(name);
    let database = if with_db {
        format!(
            "{} ({})\r\n  Sunucu  : 127.0.0.1:{}\r\n  Kullanıcı: root\r\n  Parola  : (boş)",
            mysql::db_name(name),
            settings.mysql,
            settings.db_port
        )
    } else {
        "yok".into()
    };
    write(
        &dir.join("locarust.txt"),
        &format!(
            "Proje    : {name}\r\nAdres    : {}\r\nKlasör   : {}\r\nKök      : {}\r\nPHP      : {}\r\nNginx    : {}\r\nVeritabanı: {database}\r\n",
            settings.url(name),
            dir.display(),
            docroot(&dir).display(),
            settings.php_for(name),
            settings.nginx,
        ),
    )?;
    // Veritabanı bilgisi içerdiği için git'e girmesin; projenin kendi .gitignore'u korunur.
    let ignore = dir.join(".gitignore");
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
        .map(|b| has_host(&String::from_utf8_lossy(&b), &format!("{name}.{TLD}")))
        .unwrap_or(false)
}

fn host_line(name: &str) -> String {
    format!("127.0.0.1 {name}.{TLD} # locarust")
}

/// hosts'ta bizim eklediğimiz (etiketli) kayıtların proje adları.
pub fn tagged_hosts() -> Vec<String> {
    let content = fs::read(hosts_path()).unwrap_or_default();
    String::from_utf8_lossy(&content)
        .lines()
        .filter_map(|l| l.trim().strip_prefix("127.0.0.1 ")?.strip_suffix(&format!(".{TLD} # locarust")).map(String::from))
        .filter(|n| valid_name(n))
        .collect()
}

/// Yönetici yetkisiyle çalışan tek iş. Eklemeler sona yapılır; silme yalnızca bizim
/// tam etiketli satırımızı çıkarır. Diğer satırlar ve dosyanın kodlaması bayt bayt korunur.
/// İlk değişiklikten önce hosts.locarust.bak yedeği alınır.
pub fn edit_hosts(path: &Path, add: &[String], remove: &[String]) -> Result<(), String> {
    if add.iter().chain(remove).any(|n| !valid_name(n)) {
        return Err("Geçersiz proje adı.".into());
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
    for name in add {
        if !has_host(&text, &format!("{name}.{TLD}")) {
            if !new.is_empty() && !new.ends_with(b"\n") {
                new.extend_from_slice(b"\r\n");
            }
            new.extend_from_slice(format!("{}\r\n", host_line(name)).as_bytes());
        }
    }
    if new == old {
        return Ok(());
    }
    io(fs::write(path, &new), path)
}

/// Eksik kayıtları ekler, klasörü silinmiş projelerin kayıtlarını kaldırır. Tek UAC onayı.
/// Ok(false): yapılacak bir şey yoktu.
pub fn sync_hosts(home: &Path) -> Result<bool, String> {
    let projects = projects(home);
    let tagged = tagged_hosts();
    let add: Vec<String> = projects.iter().filter(|p| !host_registered(p)).cloned().collect();
    let remove: Vec<String> = tagged.into_iter().filter(|t| !projects.contains(t)).collect();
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
    let done = add.iter().all(|n| host_registered(n)) && tagged_hosts().iter().all(|t| !remove.contains(t));
    if done {
        Ok(true)
    } else {
        Err("hosts dosyası güncellenemedi (onay reddedildi veya antivirüs engelledi).".into())
    }
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Windows oturumu açılınca Locarust başlıyor mu? (Yönetici yetkisi gerekmez.)
pub fn run_at_logon() -> bool {
    hidden(Command::new("reg").args(["query", RUN_KEY, "/v", "Locarust"]))
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn set_run_at_logon(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // --tray: oturum açılışında pencere açılmaz, program tepside bekler.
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
        Err(format!("Başlangıç ayarı değiştirilemedi: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Yükseltilmiş yardımcı modun argümanları: +ad ekle, -ad sil.
pub fn hosts_helper(args: &[String]) -> Result<(), String> {
    let pick = |sign: char| -> Vec<String> {
        args.iter().filter_map(|a| a.strip_prefix(sign).map(String::from)).collect()
    };
    edit_hosts(&hosts_path(), &pick('+'), &pick('-'))
}

// ---------- servisler ----------

pub(crate) fn hidden(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// Servis süreci: penceresiz, girişsiz; PATH'in başında önce kendi klasörü sonra Windows gelir.
/// Sistemdeki başka PHP/OpenSSL DLL'leri araya giremez ("Entry Point Not Found" hatası).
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
    // Windows'ta bind denemesi yanıltabildiği için bağlanarak bakılır.
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}

fn nginx_conf(home: &Path, nginx_dir: &Path, settings: &Settings) -> String {
    let port = settings.port;
    let conf = slash(&nginx_dir.join("conf"));
    let pools = settings.php_pools(home);
    let upstream: String = (0..pools.len())
        .map(|i| {
            let servers: String = pool_ports(i).map(|p| format!("        server 127.0.0.1:{p};\n")).collect();
            format!("    upstream php{i} {{\n{servers}    }}\n")
        })
        .collect();
    let sites: String = projects(home)
        .iter()
        .map(|name| {
            let root = slash(&docroot(&home.join("www").join(name)));
            let pool = pools.iter().position(|v| v == settings.php_for(name)).unwrap_or(0);
            format!(
                r#"
    server {{
        listen 127.0.0.1:{port};
        server_name {name}.{TLD};
        root "{root}";
        index index.php index.html;

        location ~ /\.(?!well-known) {{ deny all; }}
        location ~* ^/locarust\.txt {{ deny all; }}
        location / {{ try_files $uri $uri/ /index.php?$query_string; }}
        location ~ \.php$ {{
            try_files $uri =404;
            include "{conf}/fastcgi_params";
            fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
            fastcgi_pass php{pool};
        }}
    }}
"#
            )
        })
        .collect();
    format!(
        r#"# Locarust her başlatmada yeniden üretir; elle yapılan değişiklikler silinir.
worker_processes 1;
error_log logs/nginx-error.log;
pid logs/nginx.pid;
events {{}}

http {{
    include "{conf}/mime.types";
    default_type application/octet-stream;
    access_log logs/nginx-access.log;
    server_names_hash_bucket_size 128;
    client_max_body_size 128m;

{upstream}
    server {{
        listen 127.0.0.1:{port} default_server;
        return 404;
    }}
{sites}}}
"#
    )
}

/// Her başlatmada yeniden üretilir: klasör taşınsa da yollar hep doğru kalır.
/// Kullanıcı ayarları etc/php/custom.ini'de durur ve sona eklenir; PHP'de son yazılan kazanır.
fn php_ini(home: &Path, php_dir: &Path, version: &str) -> Result<PathBuf, String> {
    let custom_path = home.join("etc/php/custom.ini");
    if !custom_path.exists() {
        write(
            &custom_path,
            "; Kendi PHP ayarlarınız (tüm sürümlere uygulanır). Locarust bu dosyaya dokunmaz.\n; Örnek: memory_limit = 1G\n",
        )?;
    }
    let custom = io(fs::read_to_string(&custom_path), &custom_path)?;
    let mut ini = fs::read_to_string(php_dir.join("php.ini-development")).unwrap_or_default();
    let ext = php_dir.join("ext");
    let temp = slash(&home.join("temp"));
    let log = slash(&home.join("logs/php-error.log"));
    ini.push_str(&format!(
        r#"
; --- Locarust: her başlatmada yeniden üretilir; değişiklikler için etc/php/custom.ini ---
extension_dir = "{}"
memory_limit = 512M
upload_max_filesize = 128M
post_max_size = 128M
max_execution_time = 300
error_log = "{log}"
upload_tmp_dir = "{temp}"
sys_temp_dir = "{temp}"
session.save_path = "{temp}"
"#,
        slash(&ext)
    ));
    for name in PHP_EXTENSIONS {
        // Sürüme göre bazı eklentiler yoktur ya da PHP'ye gömülüdür.
        if ext.join(format!("php_{name}.dll")).is_file() {
            let key = if *name == "opcache" { "zend_extension" } else { "extension" };
            ini.push_str(&format!("{key}={name}\n"));
        }
    }
    ini.push_str("\n; --- etc/php/custom.ini ---\n");
    ini.push_str(&custom);
    let path = home.join("etc/php").join(format!("{version}.ini"));
    write(&path, &ini)?;
    Ok(path)
}

/// İzlenen tek bir süreç: çökerse aynı komutla yeniden başlatılır.
struct Proc {
    name: &'static str,
    make: Box<dyn Fn() -> Command + Send>,
    child: Child,
    crashes: Vec<Instant>,
}

impl Proc {
    fn spawn(name: &'static str, make: Box<dyn Fn() -> Command + Send>, job: &Job) -> Result<Proc, String> {
        let child = make().spawn().map_err(|e| format!("{name}: {e}"))?;
        job.add(&child);
        Ok(Proc { name, make, child, crashes: Vec::new() })
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Çöktüyse yeniden başlatır. 1 dakikada 3'ten fazla çökerse vazgeçer:
    /// sonsuz çök-başlat döngüsü kullanıcıdan asıl hatayı gizler.
    fn revive(&mut self, job: &Job) -> Result<bool, String> {
        if self.alive() {
            return Ok(false);
        }
        let now = Instant::now();
        self.crashes.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        self.crashes.push(now);
        if self.crashes.len() > 3 {
            return Err(format!("{} bir dakikada 3 kez çöktü ve durduruldu; logs klasörüne bakın.", self.name));
        }
        self.child = (self.make)().spawn().map_err(|e| format!("{}: {e}", self.name))?;
        job.add(&self.child);
        Ok(true)
    }
}

pub struct Stack {
    home: PathBuf,
    nginx_dir: PathBuf,
    settings: Settings,
    nginx: Proc,
    php: Vec<Proc>,
    mysql: Option<Proc>,
    /// Veritabanı çalışıyorsa erişim bilgisi (yedek, proje veritabanı oluşturma).
    pub db: Option<Db>,
    // Son alan: Drop'ta düzgün kapatmalardan sonra geride kalan her şeyi Windows öldürür.
    job: Job,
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
        .env("PHP_FCGI_MAX_REQUESTS", "0") // yoksa 500 istekten sonra kapanır
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

/// Ayarı yazar ve nginx'e doğrulatır.
fn write_nginx_conf(home: &Path, nginx_dir: &Path, settings: &Settings) -> Result<(), String> {
    for dir in ["logs", "temp", "www"] {
        let dir = home.join(dir);
        io(fs::create_dir_all(&dir), &dir)?;
    }
    write(&home.join("etc/nginx/nginx.conf"), &nginx_conf(home, nginx_dir, settings))?;
    let test = nginx_cmd(home, nginx_dir).arg("-t").output().map_err(|e| format!("nginx: {e}"))?;
    if test.status.success() {
        Ok(())
    } else {
        Err(format!("nginx ayar hatası:\n{}", String::from_utf8_lossy(&test.stderr)))
    }
}

/// Önceki bir oturumdan kalmış (exe'si bizim bin klasörümüzde olan) süreçleri kapatır.
/// Başka programlara (ör. Laragon) asla dokunmaz. MySQL'i önce düzgünce kapatmayı dener.
fn stop_leftovers(home: &Path, settings: &Settings) {
    let bin = home.join("bin");
    let mysqld_left = || {
        crate::win::processes_under(&bin)
            .iter()
            .any(|(_, p)| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mysqld.exe")))
    };
    if mysqld_left() && !settings.mysql.is_empty() {
        let db = Db { dir: bin.join("mysql").join(&settings.mysql), port: settings.db_port };
        // Porttaki sunucu gerçekten bizimki mi? Değilse SHUTDOWN başkasının veritabanını kapatırdı.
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
    // Kullanıcının terminalde çalıştırdığı php.exe, composer vb. öldürülmez; yalnızca servisler.
    let services = ["nginx.exe", "php-cgi.exe", "mysqld.exe"];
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
        std::thread::sleep(Duration::from_millis(500)); // portlar boşalsın
    }
}

impl Stack {
    /// Yavaş olabilir (ilk MySQL kurulumu); arayüz iş parçacığında çağrılmamalı.
    pub fn start(home: &Path, settings: &Settings) -> Result<Stack, String> {
        // nginx Windows'ta ASCII olmayan yollarda sorun çıkarır.
        if !home.to_string_lossy().is_ascii() {
            return Err("Locarust klasörünün yolunda Türkçe veya özel karakter olmamalı (örnek: C:\\Locarust).".into());
        }
        if settings.nginx.is_empty() || settings.php.is_empty() {
            return Err("bin\\nginx ve bin\\php altında en az birer sürüm olmalı.".into());
        }
        stop_leftovers(home, settings);
        let with_db = !settings.mysql.is_empty();
        let pools = settings.php_pools(home);
        let mut ports: Vec<u16> = std::iter::once(settings.port).chain((0..pools.len()).flat_map(pool_ports)).collect();
        if with_db {
            ports.push(settings.db_port);
        }
        if let Some(port) = ports.into_iter().find(|p| port_busy(*p)) {
            return Err(format!("{port} portu başka bir program tarafından kullanılıyor (Laragon/XAMPP açık olabilir)."));
        }
        let nginx_dir = home.join("bin/nginx").join(&settings.nginx);
        write_nginx_conf(home, &nginx_dir, settings)?;
        let mut php_inis = Vec::new();
        for version in &pools {
            let dir = home.join("bin/php").join(version);
            let ini = php_ini(home, &dir, version)?;
            php_inis.push((dir, ini));
        }
        let job = Job::new()?;

        // Önce veritabanı: PHP uygulamaları açılır açılmaz bağlanmaya çalışabilir.
        let (mysql, db) = if with_db {
            let dir = home.join("bin/mysql").join(&settings.mysql);
            let ini = mysql::prepare(home, &dir, &settings.mysql, settings.db_port)?;
            let d = dir.clone();
            let mut proc = Proc::spawn("MySQL", Box::new(move || mysql::command(&d, &ini)), &job)?;
            let db = Db { dir, port: settings.db_port };
            if let Err(e) = mysql::wait_ready(&mut proc.child, settings.db_port) {
                mysql::stop(&mut proc.child, &db);
                return Err(e);
            }
            (Some(proc), Some(db))
        } else {
            (None, None)
        };

        let (h, d) = (home.to_path_buf(), nginx_dir.clone());
        let nginx = Proc::spawn("nginx", Box::new(move || nginx_cmd(&h, &d)), &job)?;
        let mut stack = Stack {
            home: home.to_path_buf(),
            nginx_dir,
            settings: settings.clone(),
            nginx,
            php: Vec::new(),
            mysql,
            db,
            job,
        };
        for (index, (php_dir, ini)) in php_inis.into_iter().enumerate() {
            for port in pool_ports(index) {
                // Hata olursa `stack` düşer ve açılanlar düzgünce kapatılır.
                let (d, i) = (php_dir.clone(), ini.clone());
                let proc = Proc::spawn("PHP", Box::new(move || php_cmd(&d, &i, port)), &stack.job)?;
                stack.php.push(proc);
            }
        }
        std::thread::sleep(Duration::from_millis(600));
        if !stack.nginx.alive() {
            return Err("nginx başlar başlamaz kapandı; logs klasörüne bakın.".into());
        }
        if !stack.php.iter_mut().all(Proc::alive) {
            return Err("PHP başlar başlamaz kapandı; php.ini veya eksik DLL olabilir.".into());
        }
        Ok(stack)
    }

    /// Saniyede bir çağrılır. Çökenleri yeniden başlatır ve adlarını döndürür.
    /// Err: bir servis sürekli çöküyor, yığın durdurulmalı.
    pub fn watch(&mut self) -> Result<Vec<&'static str>, String> {
        let mut revived = Vec::new();
        let job = &self.job;
        let all = std::iter::once(&mut self.nginx).chain(self.mysql.as_mut()).chain(self.php.iter_mut());
        for proc in all {
            if proc.revive(job)? {
                revived.push(proc.name);
            }
        }
        revived.dedup();
        Ok(revived)
    }

    /// Arayüz için servislerin anlık durumu: (ad, çalışıyor mu).
    pub fn health(&mut self) -> Vec<(&'static str, bool)> {
        let mut out = vec![("nginx", self.nginx.alive()), ("PHP", self.php.iter_mut().all(Proc::alive))];
        if let Some(mysql) = &mut self.mysql {
            out.push(("MySQL", mysql.alive()));
        }
        out
    }

    /// Yeni proje eklenince nginx'i durdurmadan ayarı yeniler.
    pub fn reload(&self) -> Result<(), String> {
        write_nginx_conf(&self.home, &self.nginx_dir, &self.settings)?;
        let status = nginx_cmd(&self.home, &self.nginx_dir)
            .args(["-s", "reload"])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err("nginx yeniden yüklenemedi.".into()) }
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        // Master'ı öldürmek Windows'ta worker'ı açık bırakır; önce nginx'e kendisi kapanmasını söyle.
        if self.nginx.alive() {
            let _ = nginx_cmd(&self.home, &self.nginx_dir).args(["-s", "stop"]).status();
            for _ in 0..30 {
                if !self.nginx.alive() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if self.nginx.alive() {
                let pid = self.nginx.child.id().to_string();
                let _ = hidden(Command::new("taskkill").args(["/T", "/F", "/PID", &pid])).status();
            }
        }
        let _ = self.nginx.child.wait();
        for proc in &mut self.php {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
        // Veritabanı asla doğrudan öldürülmez (tablo bozulmasının bir numaralı nedeni).
        if let (Some(proc), Some(db)) = (&mut self.mysql, &self.db) {
            mysql::stop(&mut proc.child, db);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn names() {
        assert!(valid_name("blog-2"));
        for bad in ["", "-a", "a-", "A", "a b", "a.b", "..", "a\nb", "ş", "a';b"] {
            assert!(!valid_name(bad), "{bad:?}");
        }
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
        let original = b"# yorum \xfe\r\n127.0.0.1 eski.test\r\n# 127.0.0.1 blog.slw";
        fs::write(&path, original).unwrap();
        let blog = vec!["blog".to_string()];
        edit_hosts(&path, &blog, &[]).unwrap();
        edit_hosts(&path, &blog, &[]).unwrap();
        let new = fs::read(&path).unwrap();
        assert!(new.starts_with(original));
        assert_eq!(&new[original.len()..], b"\r\n127.0.0.1 blog.slw # locarust\r\n");
        assert!(edit_hosts(&path, &["a b".to_string()], &[]).is_err());
        // Silme yalnızca bizim satırımızı çıkarır; yorumdaki blog.slw kalır.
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

    /// Gerçek MySQL ister: ilk kurulum, proje+DB yedeği, silme, geri yükleme, düzgün kapanma.
    #[test]
    #[ignore]
    fn mysql_backup_roundtrip() {
        let home = home();
        let mut s = Settings::load(&home);
        assert!(!s.mysql.is_empty(), "bin/mysql altında sürüm yok");
        s.port = 18081;
        s.db_port = 13306;
        let name = format!("bk-{}", std::process::id());
        let database = mysql::db_name(&name);
        // Önceki oturumdan kalmış gibi sahipsiz bir mysqld: Stack onu düzgünce kapatıp başlamalı.
        let dir = home.join("bin/mysql").join(&s.mysql);
        let ini = mysql::prepare(&home, &dir, &s.mysql, s.db_port).unwrap();
        let mut orphan = mysql::command(&dir, &ini).spawn().unwrap();
        mysql::wait_ready(&mut orphan, s.db_port).unwrap();
        let stack = Stack::start(&home, &s).unwrap();
        assert!(orphan.try_wait().unwrap().is_some(), "sahipsiz mysqld kapanmadı");
        let log = fs::read_to_string(home.join("logs/mysql-error.log")).unwrap();
        assert!(log.contains("Shutdown complete"), "sahipsiz mysqld öldürüldü, düzgün kapanmadı");
        let db = stack.db.clone().unwrap();
        create_php_project(&home, &name, &s, true).unwrap();
        db.create(&database).unwrap();
        db.query(&format!("CREATE TABLE `{database}`.t (x INT); INSERT INTO `{database}`.t VALUES (42)")).unwrap();

        let zip = crate::backup::backup_project(&home, &name, Some(&db)).unwrap();
        fs::remove_dir_all(home.join("www").join(&name)).unwrap();
        db.query(&format!("DROP DATABASE `{database}`")).unwrap();
        let zip_name = zip.file_name().unwrap().to_string_lossy().into_owned();
        crate::backup::restore(&home, &zip_name, Some(&db)).unwrap();
        // Var olanın üzerine yazmamalı.
        assert!(crate::backup::restore(&home, &zip_name, Some(&db)).is_err());

        assert!(home.join("www").join(&name).join("public/index.php").is_file());
        assert_eq!(db.query(&format!("SELECT x FROM `{database}`.t")).unwrap().trim(), "42");

        fs::remove_dir_all(home.join("www").join(&name)).unwrap();
        db.query(&format!("DROP DATABASE `{database}`")).unwrap();
        fs::remove_file(&zip).unwrap();
        drop(stack);
        assert!(!port_busy(13306), "MySQL kapanmadı");
        let log = fs::read_to_string(home.join("logs/mysql-error.log")).unwrap();
        assert!(log.lines().rev().take(3).any(|l| l.contains("Shutdown complete")), "düzgün kapanmadı");
    }

    /// Proje başına PHP: iki proje, iki sürüm, her site kendi sürümünü yanıtlar.
    #[test]
    #[ignore]
    fn per_project_php() {
        let home = home();
        let all = versions(&home, "php");
        assert!(all.len() >= 2, "en az iki PHP sürümü gerekli");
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
        fs::remove_dir_all(home.join("www").join(&a)).unwrap();
        fs::remove_dir_all(home.join("www").join(&b)).unwrap();
        assert!(result.is_ok());
    }

    /// Gerçek nginx + PHP ister: `cargo test -- --ignored`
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
                assert!(get(s.port, "bilinmeyen.slw", "/").contains(" 404 "));
            }
        });
        fs::remove_dir_all(home.join("www").join(&name)).unwrap();
        assert!(result.is_ok());
        assert!(!port_busy(18080), "nginx kapanmadı");
    }
}
