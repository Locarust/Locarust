//! Everything besides nginx and PHP: Apache, PostgreSQL, Redis, Memcached, Mailpit,
//! command line shims, the user PATH and the terminal.

use crate::core::*;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A supervised service other than nginx/PHP.
pub struct Extra {
    pub name: &'static str,
    pub port: u16,
    pub make: Box<dyn Fn() -> Command + Send>,
    /// Graceful stop command; without one the process is terminated (services that hold no data).
    pub stop: Option<Box<dyn Fn() + Send>>,
}

fn bin(home: &Path, service: &str, version: &str) -> PathBuf {
    home.join("bin").join(service).join(version)
}

/// Appends output to logs/<name>.log (a fresh handle on every restart).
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
    "authz_groupfile", "authz_host", "authz_user", "autoindex", "deflate", "dir", "env", "expires", "filter",
    "headers", "include", "lbmethod_byrequests", "log_config", "mime", "negotiation", "proxy",
    "proxy_balancer", "proxy_fcgi", "proxy_http", "rewrite", "setenvif", "slotmem_shm", "socache_shmcb", "ssl",
];

/// A project's generated Apache virtual hosts (http, plus https when on).
pub fn apache_site(home: &Path, settings: &Settings, name: &str) -> String {
    let tld = crate::core::tld();
    let root = slash(&docroot(&home.join("www").join(name)));
    let pool = settings.pool_of(home, name);
    if let Some(dev) = settings.proxy.get(name) {
        // As in nginx: 127.0.0.1 first, ::1 as hot standby; mod_proxy adds X-Forwarded-Host.
        let vhost = |port: u16, tls: String| {
            format!(
                r#"
<VirtualHost 127.0.0.1:{port}>
    ServerName {name}.{tld}
    ServerAlias *.{name}.{tld}
    <Proxy "balancer://lr_{name}_{port}">
        BalancerMember "http://127.0.0.1:{dev}" upgrade=websocket
        BalancerMember "http://[::1]:{dev}" upgrade=websocket status=+H
    </Proxy>
    ProxyPass "/" "balancer://lr_{name}_{port}/"
    ProxyPassReverse "/" "balancer://lr_{name}_{port}/"
    ProxyTimeout 3600
{tls}</VirtualHost>
"#
            )
        };
        let mut out = vhost(settings.port, String::new());
        if settings.https(name) {
            let (crt, key) = crate::ssl::site_files(home, name);
            out.push_str(&vhost(
                settings.https_port,
                format!("    SSLEngine on\n    SSLCertificateFile \"{}\"\n    SSLCertificateKeyFile \"{}\"\n", slash(&crt), slash(&key)),
            ));
        }
        return out;
    }
    let body = format!(
        r#"    ServerName {name}.{tld}
    ServerAlias *.{name}.{tld}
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
    if settings.https(name) {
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
            let members: String = pool_ports(settings.php_port, i).map(|p| format!("    BalancerMember \"fcgi://127.0.0.1:{p}\"\n")).collect();
            format!("<Proxy \"balancer://php{i}/\">\n{members}</Proxy>\n")
        })
        .collect();
    let sites: String = projects(home)
        .iter()
        .map(|name| match fs::read_to_string(site_override(home, name, "apache")) {
            Ok(custom) => format!("\n# {name}: etc/sites/{name}.apache.conf (per project)\n{custom}\n"),
            Err(_) => apache_site(home, settings, name),
        })
        .collect();
    // http://localhost lists the www folder, like XAMPP/WAMP; localhost/<project>/ runs PHP (default
    // version); /phpmyadmin and /adminer are the database managers. The same on https.
    let www = slash(&home.join("www"));
    let (aliases, rules) = crate::dbadmin::apache_parts(home);
    let localhost = format!(
        r#"    ServerName localhost
    ServerAlias 127.0.0.1
    DocumentRoot "{www}"
    <Directory "{www}">
        Options Indexes FollowSymLinks
        AllowOverride All
        Require all granted
    </Directory>
{aliases}    <FilesMatch "\.php$">
        SetHandler "proxy:balancer://php0/"
    </FilesMatch>
"#
    );
    let https = if settings.any_https() {
        let (crt, key) = crate::ssl::site_files(home, "localhost");
        format!(
            "Listen 127.0.0.1:{port}\nSSLProtocol all -SSLv3 -TLSv1 -TLSv1.1\n<VirtualHost 127.0.0.1:{port}>\n    ServerName default.invalid\n    DocumentRoot \"{empty}\"\n    SSLEngine on\n    SSLCertificateFile \"{crt}\"\n    SSLCertificateKeyFile \"{key}\"\n</VirtualHost>\n<VirtualHost 127.0.0.1:{port}>\n{localhost}    SSLEngine on\n    SSLCertificateFile \"{crt}\"\n    SSLCertificateKeyFile \"{key}\"\n</VirtualHost>\n",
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
        r#"# Regenerated by Locarust on every start; manual edits are lost.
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
# php-cgi reads the file path from SCRIPT_FILENAME; Apache does not send it to non-FPM backends by itself.
ProxyFCGISetEnvIf "true" SCRIPT_FILENAME "%{{DOCUMENT_ROOT}}%{{reqenv:SCRIPT_NAME}}"
# Database managers live outside the document root (Alias /phpmyadmin, /adminer).
{rules}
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
    ServerName default.invalid
    DocumentRoot "{empty}"
</VirtualHost>
<VirtualHost 127.0.0.1:{port}>
{localhost}</VirtualHost>
{https}{sites}
{basics}Include "{custom}"
"#,
        basics = settings.render_conf("apache"),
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

/// Writes the config and has Apache validate it.
pub fn write_apache_conf(home: &Path, settings: &Settings) -> Result<(), String> {
    write(&home.join("etc/apache/httpd.conf"), &apache_conf(home, settings))?;
    let mut test = apache_cmd(home, settings);
    let out = test.arg("-t").stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| format!("Apache: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(t!(
            "Apache config error (the Visual C++ 2015-2026 x64 redistributable may be missing):\n{error}",
            error = String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

// ---------- database and cache services ----------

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
            return Err(t!("The first PostgreSQL setup failed; see logs\\postgresql.log."));
        }
    }
    let port = settings.pg_port;
    // Configuration tab values as "-c key=value" (extra lines: "key = value").
    let options: Vec<String> = settings
        .render_conf("postgresql")
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let (k, v) = l.split_once('=').or_else(|| l.split_once(char::is_whitespace))?;
            (!l.starts_with('#')).then(|| format!("{}={}", k.trim(), v.trim().trim_matches('\'')))
        })
        .collect();
    let (h, d, dt) = (home.to_path_buf(), dir.clone(), data.clone());
    let make = Box::new(move || {
        let mut cmd = service(&d.join("bin/postgres.exe"));
        cmd.arg("-D").arg(&dt).args(["-p", &port.to_string(), "-c", "listen_addresses=127.0.0.1"]);
        for o in &options {
            cmd.args(["-c", o]);
        }
        log_to(&mut cmd, &h, "postgresql");
        cmd
    });
    let stop = Box::new(move || {
        // Fast but clean: transactions are rolled back and data is flushed to disk.
        let _ = service(&dir.join("bin/pg_ctl.exe")).arg("stop").arg("-D").arg(&data).args(["-m", "fast", "-w", "-t", "60"]).status();
    });
    Ok(Extra { name: "PostgreSQL", port, make, stop: Some(stop) })
}

fn redis(home: &Path, settings: &Settings) -> Result<Extra, String> {
    let dir = bin(home, "redis", &settings.redis);
    let data = home.join("data/redis");
    io(fs::create_dir_all(&data), &data)?;
    let port = settings.redis_port;
    // Regenerated on every start from the Configuration tab.
    let conf = home.join("etc/redis/redis.conf");
    write(&conf, &format!("# Regenerated by Locarust on every start; edit in Configuration → Redis.\n{}", settings.render_conf("redis")))?;
    let (h, d) = (home.to_path_buf(), dir.clone());
    let make = Box::new(move || {
        let mut cmd = service(&d.join("redis-server.exe"));
        // The Windows Redis build is Cygwin-based: a path relative to its working folder (data/redis) is the safe form.
        cmd.current_dir(h.join("data/redis")).arg("../../etc/redis/redis.conf").args(["--port", &port.to_string(), "--bind", "127.0.0.1", "--dir", "."]);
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
    let mut options: Vec<String> = Vec::new();
    for (key, value, _) in settings.conf_values("memcached") {
        let flag = match key { "memory" => "-m", "connections" => "-c", "item_size" => "-I", _ => "-t" };
        options.extend([flag.to_string(), value]);
    }
    options.extend(settings.conf_extra("memcached").split_whitespace().map(String::from));
    let h = home.to_path_buf();
    let make = Box::new(move || {
        let mut cmd = service(&dir.join("bin/memcached.exe"));
        cmd.args(["-p", &port.to_string(), "-l", "127.0.0.1", "-U", "0"]).args(&options);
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
    let mut options: Vec<String> = settings.conf_values("mailpit").into_iter().flat_map(|(k, v, _)| [format!("--{k}"), v]).collect();
    options.extend(settings.conf_extra("mailpit").split_whitespace().map(String::from));
    let h = home.to_path_buf();
    let make = Box::new(move || {
        let mut cmd = service(&dir.join("mailpit.exe"));
        cmd.args(["--listen", &format!("127.0.0.1:{ui}"), "--smtp", &format!("127.0.0.1:{smtp}"), "--database"])
            .arg(h.join("data/mailpit/mailpit.db"))
            .args(&options);
        log_to(&mut cmd, &h, "mailpit");
        cmd
    });
    Ok(Extra { name: "Mailpit", port: ui, make, stop: None })
}

/// Ports used by the extra services that are on (for the port check).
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

/// Prepares the extra services that are on (including a first setup when needed).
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

/// Mail lines for php.ini: with Mailpit on, PHP's mail() goes to it.
/// (On Windows PHP ignores sendmail_path and uses SMTP and smtp_port.)
pub fn php_mail_ini(settings: &Settings) -> String {
    if settings.mailpit.is_empty() {
        return String::new();
    }
    format!("SMTP = 127.0.0.1\nsmtp_port = {}\nsendmail_from = locarust@localhost\n", settings.smtp_port)
}

// ---------- ionCube Loader ----------

/// "php-8.4.28-nts-Win32-vs17-x64" -> "ioncube_loader_win_8.4.dll"
pub fn ioncube_dll(php_folder: &str) -> String {
    let key = version_key(php_folder);
    format!("ioncube_loader_win_{}.{}.dll", key.first().unwrap_or(&0), key.get(1).unwrap_or(&0))
}

/// Puts Xdebug for this PHP version into its ext folder as php_xdebug.dll: the build for its
/// major.minor and NTS/TS, from xdebug.org, verified with the SHA-256 in the catalog.
pub fn ensure_xdebug(home: &Path, php_folder: &str) -> Result<(), String> {
    let ext = home.join("bin/php").join(php_folder).join("ext");
    if ext.join("php_xdebug.dll").is_file() {
        return Ok(());
    }
    let key = version_key(php_folder);
    let build = format!("{}.{}-{}", key.first().unwrap_or(&0), key.get(1).unwrap_or(&0), if php_folder.contains("-nts-") { "nts" } else { "ts" });
    let catalog = crate::catalog::load(home);
    let file = &catalog["xdebug"]["files"][&build];
    let (Some(name), Some(sha)) = (file[0].as_str(), file[1].as_str()) else {
        return Err(t!("Xdebug is not available for {folder}.", folder = php_folder));
    };
    let dll = crate::cache::fetch(home, &format!("https://xdebug.org/files/{name}"), name, Some(sha), "Xdebug", &|_, _| {})?;
    fs::copy(&dll, ext.join("php_xdebug.dll")).map(|_| ()).map_err(|e| e.to_string())
}

/// Puts the ionCube Loader for this PHP version into its ext folder, taken from the official
/// loader package (kept in the download cache). The package follows the PHP build: NTS or TS, vs16/vs17.
pub fn ensure_ioncube(home: &Path, php_folder: &str) -> Result<(), String> {
    let dll = ioncube_dll(php_folder);
    let ext = home.join("bin/php").join(php_folder).join("ext");
    if ext.join(&dll).is_file() {
        return Ok(());
    }
    let vc = php_folder.split('-').find(|p| p.starts_with("vs")).map(|p| p.replacen("vs", "vc", 1)).unwrap_or_else(|| "vc17".into());
    let nts = if php_folder.contains("-nts-") { "nonts_" } else { "" };
    let package = format!("ioncube_loaders_win_{nts}{vc}_x86-64.zip");
    let url = format!("https://downloads.ioncube.com/loader_downloads/{package}");
    // ponytail: ionCube publishes no checksums; the package comes over HTTPS from its official host only.
    let zip = crate::cache::fetch(home, &url, &package, None, "ionCube Loader", &|_, _| {})?;
    let work = home.join("temp").join("ioncube");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let _ = Command::new(crate::update::system32("tar.exe")).arg("-x").arg("-f").arg(&zip).arg("-C").arg(&work).output();
    let found = work.join("ioncube").join(&dll);
    let result = if found.is_file() {
        fs::copy(&found, ext.join(&dll)).map(|_| ()).map_err(|e| e.to_string())
    } else {
        Err(t!("ionCube has no loader for {version} yet.", version = php_folder))
    };
    let _ = fs::remove_dir_all(&work);
    result
}

// ---------- command line: shims, PATH, terminal ----------

pub fn shims_dir(home: &Path) -> PathBuf {
    home.join("bin/shims")
}

/// Writes .cmd shims to the selected versions into bin\shims. Added to PATH once; switching
/// versions only rewrites the shims, so there is no need to sign out.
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
        write_php_shims(home, &dir, &settings.php)?;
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
        write_shim(&dir, &name, &body)?;
    }
    Ok(())
}

/// name.cmd for cmd/PowerShell plus an extensionless sh script for Git Bash, from the .cmd body
/// `@"C:\target.exe" args %*` or `@call "C:\target.cmd" %*`.
fn write_shim(dir: &Path, name: &str, body: &str) -> Result<(), String> {
    write(&dir.join(format!("{name}.cmd")), body)?;
    let line = body.trim_start_matches('@').trim_start_matches("call ").trim_end().trim_end_matches("%*").trim_end();
    // npm.cmd has an sh sibling "npm" in Node's folder; everything else is an exe.
    let line = line.replacen(".cmd\"", "\"", 1).replace('\\', "/");
    write(&dir.join(name), &format!("#!/bin/sh\nexec {line} \"$@\"\n"))
}

/// php and composer shims for one PHP version folder.
fn write_php_shims(home: &Path, dir: &Path, folder: &str) -> Result<(), String> {
    let php = bin(home, "php", folder).join("php.exe");
    if !php.is_file() {
        return Ok(());
    }
    let ini = home.join("etc/php").join(format!("{folder}.ini"));
    let with_ini = if ini.is_file() { format!("-c \"{}\" ", ini.display()) } else { String::new() };
    write_shim(dir, "php", &format!("@\"{}\" {with_ini}%*\r\n", php.display()))?;
    let phar = home.join("bin/composer/composer.phar");
    if phar.is_file() {
        write_shim(dir, "composer", &format!("@\"{}\" {with_ini}\"{}\" %*\r\n", php.display(), phar.display()))?;
    }
    Ok(())
}

/// PATH for a project's tools: its own PHP version first (when it differs from the default),
/// then the shims, then Windows'.
pub fn project_path(home: &Path, settings: &Settings, project: Option<&str>) -> Result<String, String> {
    write_shims(home, settings)?;
    let mut parts = Vec::new();
    if let Some(name) = project {
        let folder = settings.php_for(name);
        if folder != settings.php && !folder.is_empty() {
            let dir = home.join("bin/shims-php").join(folder);
            io(fs::create_dir_all(&dir), &dir)?;
            write_php_shims(home, &dir, folder)?;
            parts.push(dir.display().to_string());
        }
    }
    parts.push(shims_dir(home).display().to_string());
    parts.push(std::env::var("PATH").unwrap_or_default());
    Ok(parts.join(";"))
}

fn path_entries(path: &str) -> Vec<String> {
    path.split(';').filter(|p| !p.trim().is_empty()).map(String::from).collect()
}

/// Is bin\shims on the user PATH?
pub fn on_user_path(home: &Path) -> bool {
    let shims = shims_dir(home).display().to_string().to_lowercase();
    crate::win::user_env("Path")
        .map(|(v, _)| path_entries(&v).iter().any(|p| p.trim_end_matches('\\').to_lowercase() == shims))
        .unwrap_or(false)
}

/// Adds bin\shims to the user PATH or removes it; other entries and the value type are untouched.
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

/// Where a project's tools open: "cmd", "bash" (Git Bash) or "code" (VS Code).
pub fn open_tool(home: &Path, settings: &Settings, tool: &str, project: Option<&str>) -> Result<(), String> {
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let path = project_path(home, settings, project)?;
    let dir = match project {
        Some(name) => home.join("www").join(name),
        None => home.join("www"),
    };
    let mut cmd = match tool {
        "cmd" => {
            let title = project.unwrap_or("Locarust");
            let hello = t!("Locarust terminal: php, composer, node, npm, python, go, mysql and psql are ready.");
            let mut c = Command::new("cmd.exe");
            c.args(["/K", &format!("title {title} && echo {hello}")]).creation_flags(CREATE_NEW_CONSOLE);
            c
        }
        "bash" => {
            let mut c = Command::new(git_bash().ok_or_else(|| t!("Git for Windows is not installed (git-scm.com)."))?);
            c.arg(format!("--cd={}", dir.display()));
            c
        }
        "code" => {
            let mut c = Command::new(vs_code().ok_or_else(|| t!("Visual Studio Code is not installed (code.visualstudio.com)."))?);
            c.arg(&dir);
            c
        }
        _ => return Err(t!("Unknown target.")),
    };
    cmd.current_dir(&dir)
        .env("PATH", path)
        .spawn()
        .map(|_| ())
        .map_err(|e| t!("Could not open a terminal: {error}", error = e))
}

/// The first existing file among the usual install places, then PATH.
fn find_program(places: &[(&str, &str)], on_path: &str) -> Option<PathBuf> {
    places
        .iter()
        .filter_map(|(var, rest)| std::env::var_os(var).map(|v| PathBuf::from(v).join(rest)))
        .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|p| p.join(on_path)))
        .find(|p| p.is_file())
}

pub fn vs_code() -> Option<PathBuf> {
    let exe = find_program(
        &[("LOCALAPPDATA", r"Programs\Microsoft VS Code\Code.exe"), ("ProgramFiles", r"Microsoft VS Code\Code.exe")],
        "code.cmd",
    )?;
    // code.cmd lives in <install>\bin; the window comes from Code.exe next to that folder.
    match exe.extension().and_then(|e| e.to_str()) {
        Some("cmd") => exe.parent()?.parent().map(|d| d.join("Code.exe")).filter(|p| p.is_file()),
        _ => Some(exe),
    }
}

/// git.exe from Git for Windows (Program Files, per-user install or PATH).
pub fn git() -> Option<PathBuf> {
    find_program(&[("ProgramFiles", r"Git\cmd\git.exe"), ("LOCALAPPDATA", r"Programs\Git\cmd\git.exe")], "git.exe")
}

pub fn git_bash() -> Option<PathBuf> {
    let exe = find_program(
        &[("ProgramFiles", r"Git\git-bash.exe"), ("LOCALAPPDATA", r"Programs\Git\git-bash.exe")],
        "git.exe",
    )?;
    // git.exe on PATH is in <install>\cmd or <install>\bin.
    match exe.file_name().and_then(|n| n.to_str()) {
        Some("git.exe") => exe.parent()?.parent().map(|d| d.join("git-bash.exe")).filter(|p| p.is_file()),
        _ => Some(exe),
    }
}

#[cfg(test)]
mod tests {
    /// Downloads the Xdebug build of a PHP 8.5 NTS and 8.3 TS folder from xdebug.org.
    #[test]
    #[ignore]
    fn xdebug_downloads_for_each_build() {
        let home = std::env::temp_dir().join(format!("locarust-xdebug-{}", std::process::id()));
        for folder in ["php-8.5.13-nts-Win32-vs17-x64", "php-8.3.33-Win32-vs16-x64"] {
            let ext = home.join("bin/php").join(folder).join("ext");
            std::fs::create_dir_all(&ext).unwrap();
            super::ensure_xdebug(&home, folder).unwrap();
            assert!(std::fs::metadata(ext.join("php_xdebug.dll")).unwrap().len() > 100_000);
        }
        assert!(super::ensure_xdebug(&home, "php-7.4.33-nts-Win32-vc15-x64").is_err());
        let _ = std::fs::remove_dir_all(&home);
    }
}
