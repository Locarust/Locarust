//! Database managers. phpMyAdmin and Adminer are components (bin/<id>/<version>, downloaded once
//! from the catalog and verified) served at http://localhost/<id>/, signed in to Locarust's
//! MySQL/MariaDB. HeidiSQL and DBeaver are desktop programs found where the user installed them.
//! Settings.dbadmin says which one the database buttons open.

use crate::core::{io, slash, versions, write, Settings};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const WEB: &[&str] = &["phpmyadmin", "adminer"];

pub fn name(id: &str) -> &'static str {
    match id {
        "phpmyadmin" => "phpMyAdmin",
        "adminer" => "Adminer",
        "heidisql" => "HeidiSQL",
        "dbeaver" => "DBeaver",
        _ => "",
    }
}

pub fn website(id: &str) -> &'static str {
    match id {
        "heidisql" => "https://www.heidisql.com/download.php",
        "dbeaver" => "https://dbeaver.io/download/",
        _ => "",
    }
}

/// The installed web manager's folder (newest version).
pub fn web_dir(home: &Path, id: &str) -> Option<PathBuf> {
    versions(home, id).first().map(|v| home.join("bin").join(id).join(v))
}

/// Web managers to serve: (url prefix, folder).
pub fn served(home: &Path) -> Vec<(&'static str, PathBuf)> {
    WEB.iter().filter_map(|id| web_dir(home, id).map(|d| (*id, d))).collect()
}

/// A desktop manager's exe, where its installers put it.
pub fn desktop(id: &str) -> Option<PathBuf> {
    let places: &[(&str, &str)] = match id {
        "heidisql" => &[("ProgramFiles", r"HeidiSQL\heidisql.exe"), ("LOCALAPPDATA", r"Programs\HeidiSQL\heidisql.exe")],
        "dbeaver" => &[
            ("ProgramFiles", r"DBeaver\dbeaver.exe"),
            ("LOCALAPPDATA", r"DBeaver\dbeaver.exe"),
            ("LOCALAPPDATA", r"Programs\DBeaver\dbeaver.exe"),
        ],
        _ => return None,
    };
    places.iter().filter_map(|(var, rest)| std::env::var_os(var).map(|v| PathBuf::from(v).join(rest))).find(|p| p.is_file())
}

fn installed(home: &Path, id: &str) -> bool {
    if WEB.contains(&id) { web_dir(home, id).is_some() } else { desktop(id).is_some() }
}

/// For the Components tab.
pub fn list(home: &Path, settings: &Settings) -> Vec<Value> {
    crate::core::DB_ADMINS
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "name": name(id),
                "kind": if WEB.contains(id) { "web" } else { "desktop" },
                "installed": installed(home, id),
                "selected": settings.dbadmin == *id,
                "website": website(id),
            })
        })
        .collect()
}

/// Keeps the web managers signed in to the current MySQL port and root password (every start
/// and after a password change). Their own files are never touched.
pub fn sync(home: &Path, settings: &Settings) -> Result<(), String> {
    let (port, pw) = (settings.db_port, &settings.db_password);
    if let Some(dir) = web_dir(home, "phpmyadmin") {
        io(fs::create_dir_all(dir.join("tmp")), &dir)?;
        let path = dir.join("config.inc.php");
        let old = fs::read_to_string(&path).unwrap_or_default();
        // The cookie secret is kept, so a password or port change does not sign anyone out.
        let secret = old
            .split("blowfish_secret'] = '")
            .nth(1)
            .and_then(|s| s.split('\'').next())
            .filter(|s| s.len() >= 32)
            .map(String::from)
            .unwrap_or_else(|| (0..2).map(|_| crate::apps::random_password()).collect());
        let text = format!(
            "<?php\n// Written by Locarust on every start: signs in to Locarust's MySQL/MariaDB as root.\n\
             $cfg['blowfish_secret'] = '{secret}';\n$i = 1;\n\
             $cfg['Servers'][$i]['auth_type'] = 'config';\n$cfg['Servers'][$i]['host'] = '127.0.0.1';\n\
             $cfg['Servers'][$i]['port'] = '{port}';\n$cfg['Servers'][$i]['user'] = 'root';\n\
             $cfg['Servers'][$i]['password'] = '{pw}';\n$cfg['Servers'][$i]['AllowNoPassword'] = true;\n\
             $cfg['TempDir'] = __DIR__ . '/tmp';\n$cfg['VersionCheck'] = false;\n"
        );
        if old != text {
            write(&path, &text)?;
        }
    }
    if let Some(dir) = web_dir(home, "adminer") {
        // Signs in by itself on the first visit (?db=name opens that database).
        write(
            &dir.join("index.php"),
            &format!(
                "<?php\n// Written by Locarust on every start: Adminer signed in to Locarust's MySQL/MariaDB as root.\n\
                 if (!isset($_GET['username']) && empty($_POST)) {{\n\
                 \x20   $_POST['auth'] = ['driver' => 'server', 'server' => '127.0.0.1:{port}', 'username' => 'root', 'password' => '{pw}', 'db' => preg_replace('/[^a-z0-9_]/', '', $_GET['db'] ?? '')];\n}}\n\
                 function adminer_object() {{\n\
                 \x20   class LocarustAdminer extends Adminer\\Adminer {{\n\
                 \x20       function login($login, $password) {{ return true; }}\n\
                 \x20       function verifyLoginToken() {{ return false; }}\n\
                 \x20   }}\n\
                 \x20   return new LocarustAdminer;\n}}\n\
                 include __DIR__ . '/adminer.php';\n"
            ),
        )?;
    }
    Ok(())
}

/// 0.6.2 kept phpMyAdmin in apps\phpmyadmin; it becomes the component, so nothing is downloaded again.
pub fn migrate(home: &Path) -> bool {
    let old = home.join("apps/phpmyadmin");
    if !old.join("index.php").is_file() || web_dir(home, "phpmyadmin").is_some() {
        return false;
    }
    let new = home.join("bin/phpmyadmin/phpMyAdmin-5.2.3-all-languages");
    let _ = fs::create_dir_all(home.join("bin/phpmyadmin"));
    let moved = fs::rename(&old, &new).is_ok();
    let _ = fs::remove_dir(home.join("apps"));
    moved
}

/// http(s)://localhost[:port]/<id>/
pub fn url(settings: &Settings, id: &str) -> String {
    match (settings.ssl, settings.port, settings.https_port) {
        (true, _, 443) => format!("https://localhost/{id}/"),
        (true, _, p) => format!("https://localhost:{p}/{id}/"),
        (false, 80, _) => format!("http://localhost/{id}/"),
        (false, p, _) => format!("http://localhost:{p}/{id}/"),
    }
}

/// Opens the chosen manager, on `database` when given (already checked by the caller).
pub fn open(home: &Path, settings: &Settings, database: Option<&str>) -> Result<String, String> {
    let id = settings.dbadmin.as_str();
    if id.is_empty() {
        return Err(t!("Choose a database manager in Components → Database manager."));
    }
    let label = name(id);
    if WEB.contains(&id) {
        if web_dir(home, id).is_none() {
            return Err(t!("{name} is not downloaded yet: Components → Database manager.", name = label));
        }
        let mut target = url(settings, id);
        if let Some(db) = database {
            target.push_str(&match id {
                "phpmyadmin" => format!("index.php?route=/database/structure&db={db}"),
                _ => format!("?db={db}"),
            });
        }
        crate::win::shell_open(&target)?;
        return Ok(t!("{name} is at {url}", name = label, url = url(settings, id)));
    }
    let exe = desktop(id).ok_or_else(|| t!("{name} is not installed on this computer.", name = label))?;
    let (port, pw) = (settings.db_port, &settings.db_password);
    let mut cmd = Command::new(&exe);
    if id == "heidisql" {
        cmd.args(["--nettype=0", "--host=127.0.0.1", "--user=root", &format!("--port={port}"), &format!("--password={pw}"), "--description=Locarust"]);
        if let Some(db) = database {
            cmd.arg(format!("--databases={db}"));
        }
    } else {
        let driver = if settings.mysql.starts_with("mariadb") { "mariadb" } else { "mysql" };
        let db = database.map(|d| format!("|database={d}")).unwrap_or_default();
        cmd.args(["-con", &format!("driver={driver}|host=127.0.0.1|port={port}|user=root|password={pw}|name=Locarust{db}|connect=true")]);
    }
    cmd.spawn().map_err(|e| t!("Could not start {name}: {error}", name = label, error = e))?;
    Ok(t!("{name} is opening.", name = label))
}

/// nginx locations for the installed web managers.
pub fn nginx_locations(home: &Path, conf: &str) -> String {
    served(home)
        .iter()
        .map(|(id, dir)| {
            let dir = slash(dir);
            format!(
                r#"        location = /{id} {{ return 301 /{id}/; }}
        location ^~ /{id}/ {{
            alias "{dir}/";
            index index.php;
            location ~ ^/{id}/(libraries|setup|templates|tmp|vendor)/ {{ deny all; }}
            location ~ \.php$ {{
                include "{conf}/fastcgi_params";
                fastcgi_param SCRIPT_FILENAME $request_filename;
                fastcgi_pass php0;
            }}
        }}
"#
            )
        })
        .collect()
}

/// Apache aliases (inside the localhost virtual hosts) and the global SCRIPT_FILENAME rules.
pub fn apache_parts(home: &Path) -> (String, String) {
    let mut aliases = String::new();
    let mut rules = String::new();
    for (id, dir) in served(home) {
        let dir = slash(&dir);
        aliases.push_str(&format!(
            "    Alias /{id} \"{dir}\"\n    <Directory \"{dir}\">\n        Options None\n        AllowOverride None\n        Require all granted\n    </Directory>\n    <DirectoryMatch \"^{dir}/(libraries|setup|templates|tmp|vendor)/\">\n        Require all denied\n    </DirectoryMatch>\n"
        ));
        rules.push_str(&format!("ProxyFCGISetEnvIf \"reqenv('SCRIPT_NAME') =~ m#^/{id}(/.*)$#\" SCRIPT_FILENAME \"{dir}$1\"\n"));
    }
    (aliases, rules)
}
