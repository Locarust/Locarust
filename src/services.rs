//! nginx ve PHP dışındaki her şey: Apache, PostgreSQL, Redis, Memcached, Mailpit,
//! komut satırı kısayolları (shims), kullanıcı PATH'i ve terminal.

use crate::core::*;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// nginx/PHP dışında izlenen bir servis.
pub struct Extra {
    pub name: &'static str,
    pub port: u16,
    pub make: Box<dyn Fn() -> Command + Send>,
    /// Düzgün kapatma komutu; yoksa süreç doğrudan sonlandırılır (veri tutmayan servisler).
    pub stop: Option<Box<dyn Fn() + Send>>,
}

fn bin(home: &Path, service: &str, version: &str) -> PathBuf {
    home.join("bin").join(service).join(version)
}

/// Çıktıyı logs/<ad>.log dosyasına ekler (her yeniden başlatmada yeni tanıtıcı).
fn log_to(cmd: &mut Command, home: &Path, name: &str) {
    let path = home.join("logs").join(format!("{name}.log"));
    let file = fs::OpenOptions::new().create(true).append(true).open(&path);
    match file.and_then(|f| Ok((f.try_clone()?, f))) {
        Ok((out, err)) => {
            cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err));
        }
        Err(_) => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
}

// ---------- Apache ----------

const APACHE_MODULES: &[&str] = &[
    "access_compat", "actions", "alias", "auth_basic", "authn_core", "authn_file", "authz_core",
    "authz_groupfile", "authz_host", "authz_user", "deflate", "dir", "env", "expires", "filter",
    "headers", "include", "lbmethod_byrequests", "log_config", "mime", "negotiation", "proxy",
    "proxy_balancer", "proxy_fcgi", "rewrite", "setenvif", "slotmem_shm", "socache_shmcb", "ssl",
];

/// Bir projenin üretilmiş Apache sanal sunucuları (http ve açıksa https).
pub fn apache_site(home: &Path, settings: &Settings, name: &str) -> String {
    let root = slash(&docroot(&home.join("www").join(name)));
    let pool = settings.pool_of(home, name);
    let body = format!(
        r#"    ServerName {name}.{TLD}
    ServerAlias *.{name}.{TLD}
    DocumentRoot "{root}"
    <Directory "{root}">
        Options FollowSymLinks
        AllowOverride All
        Require all granted
        CGIPassAuth On
    </Directory>
    <FilesMatch "\.php$">
        SetHandler "proxy:balancer://php{pool}/"
    </FilesMatch>
"#
    );
    let mut out = format!("\n<VirtualHost 127.0.0.1:{}>\n{body}</VirtualHost>\n", settings.port);
    if settings.ssl {
        let (crt, key) = crate::ssl::site_files(home, name);
        out.push_str(&format!(
            "<VirtualHost 127.0.0.1:{}>\n{body}    SSLEngine on\n    SSLCertificateFile \"{}\"\n    SSLCertificateKeyFile \"{}\"\n</VirtualHost>\n",
            settings.https_port,
            slash(&crt),
            slash(&key)
        ));
    }
    out
}

pub fn apache_conf(home: &Path, settings: &Settings) -> String {
    let dir = bin(home, "apache", &settings.apache);
    let port = settings.port;
    let pools = settings.php_pools(home);
    let _ = &pools;
    let modules: String = APACHE_MODULES
        .iter()
        .filter(|m| dir.join(format!("modules/mod_{m}.so")).is_file())
        .map(|m| format!("LoadModule {m}_module modules/mod_{m}.so\n"))
        .collect();
    let balancers: String = (0..pools.len())
        .map(|i| {
            let members: String = pool_ports(i).map(|p| format!("    BalancerMember \"fcgi://127.0.0.1:{p}\"\n")).collect();
            format!("<Proxy \"balancer://php{i}/\">\n{members}</Proxy>\n")
        })
        .collect();
    let sites: String = projects(home)
        .iter()
        .map(|name| match fs::read_to_string(site_override(home, name, "apache")) {
            Ok(custom) => format!("\n# {name}: etc/sites/{name}.apache.conf (projeye özel)\n{custom}\n"),
            Err(_) => apache_site(home, settings, name),
        })
        .collect();
    let https = if settings.ssl {
        let (crt, key) = crate::ssl::site_files(home, "localhost");
        format!(
            "Listen 127.0.0.1:{port}\nSSLProtocol all -SSLv3 -TLSv1 -TLSv1.1\n<VirtualHost 127.0.0.1:{port}>\n    ServerName localhost\n    DocumentRoot \"{empty}\"\n    SSLEngine on\n    SSLCertificateFile \"{crt}\"\n    SSLCertificateKeyFile \"{key}\"\n</VirtualHost>\n",
            port = settings.https_port,
            empty = slash(&home.join("temp")),
            crt = slash(&crt),
            key = slash(&key),
        )
    } else {
        String::new()
    };
    let custom = slash(&home.join("etc/apache/custom.conf"));
    format!(
        r#"# Locarust her başlatmada yeniden üretir; elle yapılan değişiklikler silinir.
ServerRoot "{root}"
Listen 127.0.0.1:{port}
ServerName localhost
PidFile "{logs}/httpd.pid"
ErrorLog "{logs}/apache-error.log"
LogLevel warn
{modules}
TypesConfig conf/mime.types
DirectoryIndex index.php index.html
AcceptFilter http none
AcceptFilter https none
EnableSendfile Off
ThreadsPerChild 64
ProxyFCGIBackendType GENERIC
# php-cgi dosya yolunu SCRIPT_FILENAME'dan okur; Apache bunu FPM dışı arka uçlara kendiliğinden vermez.
ProxyFCGISetEnvIf "true" SCRIPT_FILENAME "%{{DOCUMENT_ROOT}}%{{reqenv:SCRIPT_NAME}}"
LogFormat "%h %l %u %t \"%r\" %>s %b" common
CustomLog "{logs}/apache-access.log" common

<Directory />
    AllowOverride None
    Require all denied
</Directory>
<FilesMatch "^(\.(?!well-known)|locarust\.txt$)">
    Require all denied
</FilesMatch>

{balancers}
<VirtualHost 127.0.0.1:{port}>
    ServerName localhost
    DocumentRoot "{empty}"
</VirtualHost>
{https}{sites}
Include "{custom}"
"#,
        root = slash(&dir),
        logs = slash(&home.join("logs")),
        empty = slash(&home.join("temp")),
    )
}

pub fn apache_cmd(home: &Path, settings: &Settings) -> Command {
    let dir = bin(home, "apache", &settings.apache);
    let mut cmd = service(&dir.join("bin/httpd.exe"));
    cmd.arg("-f").arg(home.join("etc/apache/httpd.conf"));
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

/// Ayarı yazar ve Apache'ye doğrulatır.
pub fn write_apache_conf(home: &Path, settings: &Settings) -> Result<(), String> {
    write(&home.join("etc/apache/httpd.conf"), &apache_conf(home, settings))?;
    let mut test = apache_cmd(home, settings);
    let out = test.arg("-t").stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| format!("Apache: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Apache ayar hatası (Visual C++ 2015-2026 x64 yeniden dağıtılabilir paketi eksik olabilir):\n{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

// ---------- veritabanı ve önbellek servisleri ----------

fn postgres(home: &Path, settings: &Settings) -> Result<Extra, String> {
    let dir = bin(home, "postgresql", &settings.postgresql);
    let major = version_key(&settings.postgresql).first().copied().unwrap_or(0);
    let data = home.join("data").join(format!("postgresql-{major}"));
    let empty = fs::read_dir(&data).map(|mut d| d.next().is_none()).unwrap_or(true);
    if empty {
        io(fs::create_dir_all(&data), &data)?;
        let mut init = service(&dir.join("bin/initdb.exe"));
        init.arg("-D").arg(&data).args(["-U", "postgres", "-A", "trust", "-E", "UTF8", "--locale=C"]);
        log_to(&mut init, home, "postgresql");
        let ok = init.status().map(|s| s.success()).unwrap_or(false);
        if !ok {
            let _ = fs::remove_dir_all(&data);
            return Err("PostgreSQL ilk kurulumu başarısız; logs\\postgresql.log dosyasına bakın.".into());
        }
    }
    let port = settings.pg_port;
    let (h, d, dt) = (home.to_path_buf(), dir.clone(), data.clone());
    let make = Box::new(move || {
        let mut cmd = service(&d.join("bin/postgres.exe"));
        cmd.arg("-D").arg(&dt).args(["-p", &port.to_string(), "-c", "listen_addresses=127.0.0.1"]);
        log_to(&mut cmd, &h, "postgresql");
        cmd
    });
    let stop = Box::new(move || {
        // Hızlı ama düzgün kapanış: işlemler geri alınır, veri diske yazılır.
        let _ = service(&dir.join("bin/pg_ctl.exe")).arg("stop").arg("-D").arg(&data).args(["-m", "fast", "-w", "-t", "60"]).status();
    });
    Ok(Extra { name: "PostgreSQL", port, make, stop: Some(stop) })
}

fn redis(home: &Path, settings: &Settings) -> Result<Extra, String> {
    let dir = bin(home, "redis", &settings.redis);
    let data = home.join("data/redis");
    io(fs::create_dir_all(&data), &data)?;
    let port = settings.redis_port;
    let (h, d) = (home.to_path_buf(), dir.clone());
    let make = Box::new(move || {
        let mut cmd = service(&d.join("redis-server.exe"));
        cmd.current_dir(h.join("data/redis")).args(["--port", &port.to_string(), "--bind", "127.0.0.1", "--dir", "."]);
        log_to(&mut cmd, &h, "redis");
        cmd
    });
    let stop = Box::new(move || {
        let _ = service(&dir.join("redis-cli.exe")).args(["-p", &port.to_string(), "shutdown"]).status();
    });
    Ok(Extra { name: "Redis", port, make, stop: Some(stop) })
}

fn memcached(home: &Path, settings: &Settings) -> Extra {
    let dir = bin(home, "memcached", &settings.memcached);
    let port = settings.memcached_port;
    let h = home.to_path_buf();
    let make = Box::new(move || {
        let mut cmd = service(&dir.join("bin/memcached.exe"));
        cmd.args(["-p", &port.to_string(), "-l", "127.0.0.1", "-m", "64", "-U", "0"]);
        log_to(&mut cmd, &h, "memcached");
        cmd
    });
    Extra { name: "Memcached", port, make, stop: None }
}

fn mailpit(home: &Path, settings: &Settings) -> Result<Extra, String> {
    let dir = bin(home, "mailpit", &settings.mailpit);
    let db = home.join("data/mailpit");
    io(fs::create_dir_all(&db), &db)?;
    let (ui, smtp) = (settings.mail_port, settings.smtp_port);
    let h = home.to_path_buf();
    let make = Box::new(move || {
        let mut cmd = service(&dir.join("mailpit.exe"));
        cmd.args(["--listen", &format!("127.0.0.1:{ui}"), "--smtp", &format!("127.0.0.1:{smtp}"), "--database"])
            .arg(h.join("data/mailpit/mailpit.db"));
        log_to(&mut cmd, &h, "mailpit");
        cmd
    });
    Ok(Extra { name: "Mailpit", port: ui, make, stop: None })
}

/// Açık olan ek servisler ve kullanacakları portlar (port denetimi için).
pub fn extra_ports(settings: &Settings) -> Vec<u16> {
    let mut ports = Vec::new();
    if !settings.postgresql.is_empty() {
        ports.push(settings.pg_port);
    }
    if !settings.redis.is_empty() {
        ports.push(settings.redis_port);
    }
    if !settings.memcached.is_empty() {
        ports.push(settings.memcached_port);
    }
    if !settings.mailpit.is_empty() {
        ports.extend([settings.mail_port, settings.smtp_port]);
    }
    ports
}

/// Açık olan ek servisleri hazırlar (gerekirse ilk kurulum dahil).
pub fn extras(home: &Path, settings: &Settings) -> Result<Vec<Extra>, String> {
    let mut list = Vec::new();
    if !settings.postgresql.is_empty() {
        list.push(postgres(home, settings)?);
    }
    if !settings.redis.is_empty() {
        list.push(redis(home, settings)?);
    }
    if !settings.memcached.is_empty() {
        list.push(memcached(home, settings));
    }
    if !settings.mailpit.is_empty() {
        list.push(mailpit(home, settings)?);
    }
    Ok(list)
}

/// php.ini'ye eklenecek posta ayarı: Mailpit açıksa PHP'nin mail() fonksiyonu ona gider.
/// (Windows'ta PHP sendmail_path kullanmaz; SMTP ve smtp_port kullanır.)
pub fn php_mail_ini(settings: &Settings) -> String {
    if settings.mailpit.is_empty() {
        return String::new();
    }
    format!("SMTP = 127.0.0.1\nsmtp_port = {}\nsendmail_from = locarust@localhost\n", settings.smtp_port)
}

// ---------- komut satırı: kısayollar, PATH, terminal ----------

pub fn shims_dir(home: &Path) -> PathBuf {
    home.join("bin/shims")
}

/// bin\shims altına seçili sürümlere giden .cmd kısayolları yazar. PATH'e bir kez eklenir,
/// sürüm değişince yalnızca kısayollar yeniden yazılır; terminalde oturum kapatmaya gerek kalmaz.
pub fn write_shims(home: &Path, settings: &Settings) -> Result<(), String> {
    let dir = shims_dir(home);
    let _ = fs::remove_dir_all(&dir);
    io(fs::create_dir_all(&dir), &dir)?;
    let mut shims: Vec<(String, String)> = Vec::new();
    let mut calls: Vec<(String, String)> = Vec::new();
    let mut exe = |name: &str, target: PathBuf, prefix: String| {
        if target.is_file() {
            shims.push((name.into(), format!("@\"{}\" {prefix}%*\r\n", target.display())));
        }
    };
    if !settings.php.is_empty() {
        let php = bin(home, "php", &settings.php).join("php.exe");
        let ini = home.join("etc/php").join(format!("{}.ini", settings.php));
        let with_ini = if ini.is_file() { format!("-c \"{}\" ", ini.display()) } else { String::new() };
        exe("php", php.clone(), with_ini.clone());
        let phar = home.join("bin/composer/composer.phar");
        if phar.is_file() {
            exe("composer", php, format!("{with_ini}\"{}\" ", phar.display()));
        }
    }
    if !settings.mysql.is_empty() {
        let b = bin(home, "mysql", &settings.mysql).join("bin");
        for tool in ["mysql", "mysqldump", "mariadb", "mariadb-dump"] {
            exe(tool, b.join(format!("{tool}.exe")), String::new());
        }
    }
    if !settings.postgresql.is_empty() {
        let b = bin(home, "postgresql", &settings.postgresql).join("bin");
        for tool in ["psql", "pg_dump", "createdb"] {
            exe(tool, b.join(format!("{tool}.exe")), String::new());
        }
    }
    if !settings.redis.is_empty() {
        exe("redis-cli", bin(home, "redis", &settings.redis).join("redis-cli.exe"), String::new());
    }
    if !settings.nodejs.is_empty() {
        let b = bin(home, "nodejs", &settings.nodejs);
        exe("node", b.join("node.exe"), String::new());
        for tool in ["npm", "npx", "corepack"] {
            let target = b.join(format!("{tool}.cmd"));
            if target.is_file() {
                calls.push((tool.into(), format!("@call \"{}\" %*\r\n", target.display())));
            }
        }
    }
    if !settings.python.is_empty() {
        exe("python", bin(home, "python", &settings.python).join("python.exe"), String::new());
    }
    if !settings.go.is_empty() {
        let b = bin(home, "go", &settings.go).join("bin");
        exe("go", b.join("go.exe"), String::new());
        exe("gofmt", b.join("gofmt.exe"), String::new());
    }
    for (name, body) in shims.into_iter().chain(calls) {
        write(&dir.join(format!("{name}.cmd")), &body)?;
    }
    Ok(())
}

fn path_entries(path: &str) -> Vec<String> {
    path.split(';').filter(|p| !p.trim().is_empty()).map(String::from).collect()
}

/// bin\shims kullanıcı PATH'inde mi?
pub fn on_user_path(home: &Path) -> bool {
    let shims = shims_dir(home).display().to_string().to_lowercase();
    crate::win::user_env("Path")
        .map(|(v, _)| path_entries(&v).iter().any(|p| p.trim_end_matches('\\').to_lowercase() == shims))
        .unwrap_or(false)
}

/// Kullanıcı PATH'ine bin\shims ekler veya çıkarır; diğer girdilere ve değerin türüne dokunmaz.
pub fn set_user_path(home: &Path, on: bool) -> Result<(), String> {
    let shims = shims_dir(home).display().to_string();
    let (value, kind) = crate::win::user_env("Path").unwrap_or_default();
    let mut entries: Vec<String> =
        path_entries(&value).into_iter().filter(|p| !p.trim_end_matches('\\').eq_ignore_ascii_case(&shims)).collect();
    if on {
        entries.insert(0, shims);
    }
    crate::win::set_user_env("Path", &entries.join(";"), kind)
}

/// Kısayollar PATH'in başında olan yeni bir komut penceresi açar (www klasöründe).
pub fn open_terminal(home: &Path) -> Result<(), String> {
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let path = format!("{};{}", shims_dir(home).display(), std::env::var("PATH").unwrap_or_default());
    Command::new("cmd.exe")
        .args(["/K", "title Locarust && echo Locarust terminali: php, composer, node, npm, python, go, mysql, psql hazir."])
        .current_dir(home.join("www"))
        .env("PATH", path)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Terminal açılamadı: {e}"))
}
