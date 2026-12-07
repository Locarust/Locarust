//! Quick app: WordPress, Laravel, Symfony, Drupal... installed ready to run in one click.
//! The user picks the template version and the PHP version; every step reports progress.
//! Composer is downloaded from getcomposer.org on first use and verified with SHA-256.

use crate::core::*;
use crate::mysql::{db_name, Db};
use crate::update::{curl, sha256_of, system32};
use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    /// Composer package; None means its own install path (WordPress, blank PHP).
    package: Option<&'static str>,
    pub needs_db: bool,
}

pub const TEMPLATES: &[Template] = &[
    Template { id: "blank", name: "Blank PHP", package: None, needs_db: false },
    Template { id: "wordpress", name: "WordPress", package: None, needs_db: true },
    Template { id: "laravel", name: "Laravel", package: Some("laravel/laravel"), needs_db: true },
    Template { id: "symfony", name: "Symfony", package: Some("symfony/skeleton"), needs_db: false },
    Template { id: "drupal", name: "Drupal", package: Some("drupal/recommended-project"), needs_db: true },
    Template { id: "codeigniter", name: "CodeIgniter", package: Some("codeigniter4/appstarter"), needs_db: true },
    Template { id: "cakephp", name: "CakePHP", package: Some("cakephp/app"), needs_db: true },
    Template { id: "git", name: "From a Git repository", package: None, needs_db: false },
];

pub fn template(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

/// What the user asked for in the new project form.
pub struct Request {
    pub template: String,
    pub name: String,
    /// "" = latest; "7.3.*" for Composer templates, "6.8.3" for WordPress.
    pub version: String,
    /// PHP version folder the project will run on.
    pub php: String,
    /// Blank PHP and Git only: create a database too.
    pub with_db: bool,
    /// Git only: the repository to clone.
    pub repo: String,
}

pub use crate::cache::Progress;
use crate::cache::download;

fn fetch_text(url: &str) -> Result<String, String> {
    let out = curl().arg(url).output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(t!("Could not read {url}: {error}", url = url, error = String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn fetch_json(url: &str) -> Result<Value, String> {
    serde_json::from_str(&fetch_text(url)?).map_err(|e| format!("{url}: {e}"))
}

/// Versions offered for a template, newest first: (value sent back, label).
pub fn versions(id: &str) -> Result<Vec<(String, String)>, String> {
    let t = template(id).ok_or_else(|| t!("Unknown template."))?;
    let mut out: Vec<(String, String)> = Vec::new();
    match (id, t.package) {
        ("wordpress", _) => {
            let json = fetch_json("https://api.wordpress.org/core/version-check/1.7/")?;
            for v in json["offers"].as_array().into_iter().flatten().filter_map(|o| o["version"].as_str()) {
                if !out.iter().any(|(x, _)| x == v) {
                    out.push((v.to_string(), v.to_string()));
                }
            }
        }
        (_, Some(package)) => {
            // One entry per stable major.minor line; Composer picks the latest patch of it.
            let json = fetch_json(&format!("https://repo.packagist.org/p2/{package}.json"))?;
            let mut lines: Vec<Vec<u32>> = Vec::new();
            for v in json["packages"][package].as_array().into_iter().flatten().filter_map(|v| v["version"].as_str()) {
                let plain = v.trim_start_matches('v');
                let key = version_key(plain);
                if plain.bytes().all(|b| b.is_ascii_digit() || b == b'.') && key.len() >= 2 && !lines.contains(&key[..2].to_vec()) {
                    lines.push(key[..2].to_vec());
                }
            }
            lines.sort_by(|a, b| b.cmp(a));
            out = lines.iter().take(8).map(|l| (format!("{}.{}.*", l[0], l[1]), format!("{}.{}", l[0], l[1]))).collect();
        }
        _ => {}
    }
    Ok(out)
}


/// bin/composer/composer.phar; downloaded if missing and checked against getcomposer.org's published hash.
fn composer(home: &Path, progress: Progress) -> Result<PathBuf, String> {
    let phar = home.join("bin/composer/composer.phar");
    if phar.is_file() {
        return Ok(phar);
    }
    io(fs::create_dir_all(phar.parent().unwrap_or(home)), &phar)?;
    let base = "https://getcomposer.org/download/latest-stable/composer.phar";
    let expected = fetch_text(&format!("{base}.sha256sum"))?;
    let expected = expected.split_whitespace().next().unwrap_or_default().to_lowercase();
    let tmp = phar.with_extension("download");
    download(base, &tmp, "Composer", progress)?;
    if sha256_of(&tmp)? != expected {
        let _ = fs::remove_file(&tmp);
        return Err(t!("Composer's checksum does not match; the file was deleted."));
    }
    io(fs::rename(&tmp, &phar), &phar)?;
    Ok(phar)
}

/// Command-line php.exe of the chosen version with the php.ini Locarust generates (extensions on).
/// PHPRC hands the same ini to PHP processes Composer starts itself (Symfony Flex, artisan...).
pub(crate) fn php_cli(home: &Path, settings: &Settings, php: &str) -> Result<Command, String> {
    let dir = home.join("bin/php").join(php);
    let ini = php_ini(home, &dir, php, settings)?;
    let mut cmd = service(&dir.join("php.exe"));
    cmd.arg("-c").arg(&ini);
    cmd.env("PHPRC", &ini)
        .env("COMPOSER_HOME", home.join("etc/composer"))
        .env("COMPOSER_CACHE_DIR", crate::cache::dir(home).join("composer"))
        .env("COMPOSER_NO_INTERACTION", "1");
    Ok(cmd)
}

/// Runs a command, logs everything to logs/quickapp.log and reports each output line.
/// Composer's "Package operations: N installs" plus its "- Installing" lines give a real percentage.
pub(crate) fn run(home: &Path, mut cmd: Command, what: &str, progress: Progress) -> Result<(), String> {
    let log_path = home.join("logs/quickapp.log");
    io(fs::create_dir_all(home.join("logs")), &log_path)?;
    let mut log = io(fs::OpenOptions::new().create(true).append(true).open(&log_path), &log_path)?;
    let _ = writeln!(log, "\n> {what}");
    let out = io(log.try_clone(), &log_path)?;
    let mut child = cmd.stdout(Stdio::from(out)).stderr(Stdio::piped()).spawn().map_err(|e| format!("{what}: {e}"))?;
    let (mut total, mut done, mut tail) = (0u64, 0u64, Vec::<String>::new());
    for line in BufReader::new(child.stderr.take().expect("piped")).lines().map_while(Result::ok) {
        let _ = writeln!(log, "{line}");
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        if let Some(n) = text.strip_prefix("Package operations: ").and_then(|r| r.split_whitespace().next()?.parse().ok()) {
            total = n;
        }
        if text.starts_with("- Installing ") {
            done += 1;
        }
        progress((total > 0).then(|| (done * 100 / total).min(100)), text.chars().take(120).collect());
        tail.push(text.to_string());
        if tail.len() > 4 {
            tail.remove(0);
        }
    }
    let status = child.wait().map_err(|e| format!("{what}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(t!("{step} failed (logs\\quickapp.log):\n{output}", step = what, output = tail.join("\n")))
    }
}

/// Sets keys in a .env file: replaces the existing line (commented-out ones too) or appends it.
pub(crate) fn env_set(file: &Path, pairs: &[(&str, String)]) -> Result<(), String> {
    let text = fs::read_to_string(file).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    for (key, value) in pairs {
        let matches = |l: &String| {
            let t = l.trim_start_matches(['#', ' ']);
            t.starts_with(&format!("{key}="))
        };
        match lines.iter().position(matches) {
            Some(i) => lines[i] = format!("{key}={value}"),
            None => lines.push(format!("{key}={value}")),
        }
    }
    write(file, &(lines.join("\n") + "\n"))
}

fn install_wordpress(home: &Path, dir: &Path, req: &Request, settings: &Settings, progress: Progress) -> Result<(), String> {
    let work = home.join("temp").join(format!("wp-{}", req.name));
    let _ = fs::remove_dir_all(&work);
    io(fs::create_dir_all(&work), &work)?;
    // "Latest" is resolved to a number so the cached zip is reused for the next site.
    let version = match req.version.as_str() {
        "" => versions("wordpress")?.first().map(|(v, _)| v.clone()).ok_or_else(|| t!("Invalid version."))?,
        v => v.to_string(),
    };
    let name = format!("wordpress-{version}.zip");
    let zip = crate::cache::fetch(home, &format!("https://wordpress.org/{name}"), &name, None, "WordPress", progress)?;
    progress(None, t!("Unpacking…"));
    let mut tar = Command::new(system32("tar.exe"));
    tar.arg("-x").arg("-f").arg(&zip).arg("-C").arg(&work);
    run(home, tar, "tar", progress)?;
    io(fs::rename(work.join("wordpress"), dir), dir)?;
    let _ = fs::remove_dir_all(&work);
    wp_config(dir, &req.name, settings.db_port, &settings.db_password)
}

/// wp-config.php: the project's database plus unique security keys from the official API.
pub(crate) fn wp_config(dir: &Path, project: &str, db_port: u16, db_password: &str) -> Result<(), String> {
    let sample = io(fs::read_to_string(dir.join("wp-config-sample.php")), dir)?;
    let salts = fetch_text("https://api.wordpress.org/secret-key/1.1/salt/")?;
    let keys: Vec<&str> = salts.lines().filter_map(|l| l.split('\'').nth(3)).collect();
    let mut config = sample
        .replace("database_name_here", &db_name(project))
        .replace("username_here", "root")
        .replace("'password_here'", &format!("'{db_password}'"))
        .replace("'localhost'", &format!("'127.0.0.1:{db_port}'"));
    for key in keys {
        config = config.replacen("put your unique phrase here", &key.replace('\'', ""), 1);
    }
    write(&dir.join("wp-config.php"), &config)
}

fn install_composer_project(home: &Path, dir: &Path, package: &str, req: &Request, settings: &Settings, progress: Progress) -> Result<(), String> {
    let phar = composer(home, progress)?;
    progress(None, t!("Resolving {package}…", package = package));
    let mut cmd = php_cli(home, settings, &req.php)?;
    cmd.arg(&phar).args(["create-project", package]).arg(dir);
    if !req.version.is_empty() {
        cmd.arg(&req.version);
    }
    cmd.args(["--no-interaction", "--prefer-dist", "--no-progress"]);
    run(home, cmd, &format!("composer create-project {package}"), progress)
}

/// https://, ssh:// or git@host:path; nothing git could read as an option or another transport.
fn valid_repo(url: &str) -> bool {
    ["https://", "http://", "ssh://", "git@"].iter().any(|p| url.starts_with(p))
        && url.len() <= 500
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

/// Clones the repository, installs its Composer packages and prepares a Laravel .env.
fn install_git(home: &Path, dir: &Path, req: &Request, settings: &Settings, db: Option<&Db>, progress: Progress) -> Result<(), String> {
    let git = crate::services::git().ok_or_else(|| t!("Git for Windows is not installed (git-scm.com)."))?;
    progress(None, t!("Cloning {repo}…", repo = req.repo));
    let mut cmd = service(&git);
    // A private repository asks through Git Credential Manager's window, never on a hidden console.
    cmd.env("GIT_TERMINAL_PROMPT", "0").args(["clone", "--"]).arg(&req.repo).arg(dir);
    run(home, cmd, "git clone", progress)?;
    if dir.join("composer.json").is_file() {
        let phar = composer(home, progress)?;
        progress(None, t!("Installing Composer packages…"));
        let mut cmd = php_cli(home, settings, &req.php)?;
        cmd.current_dir(dir).arg(&phar).args(["install", "--no-interaction", "--prefer-dist", "--no-progress"]);
        run(home, cmd, "composer install", progress)?;
    }
    let env = dir.join(".env");
    if dir.join("artisan").is_file() && !env.exists() && dir.join(".env.example").is_file() {
        io(fs::copy(dir.join(".env.example"), &env), &env)?;
        if let Some(db) = db {
            env_set(
                &env,
                &[
                    ("DB_CONNECTION", "mysql".into()),
                    ("DB_HOST", "127.0.0.1".into()),
                    ("DB_PORT", db.port.to_string()),
                    ("DB_DATABASE", db_name(&req.name)),
                    ("DB_USERNAME", "root".into()),
                    ("DB_PASSWORD", db.password.clone()),
                ],
            )?;
        }
        if dir.join("vendor").is_dir() {
            let mut cmd = php_cli(home, settings, &req.php)?;
            cmd.current_dir(dir).args(["artisan", "key:generate", "--force"]);
            run(home, cmd, "php artisan key:generate", progress)?;
            if db.is_some() {
                // The database is new and empty; a failing migration keeps the clone (details in quickapp.log).
                progress(None, t!("Running database migrations…"));
                let mut cmd = php_cli(home, settings, &req.php)?;
                cmd.current_dir(dir).args(["artisan", "migrate", "--force"]);
                let _ = run(home, cmd, "php artisan migrate", progress);
            }
        }
    }
    Ok(())
}

/// Percent-encodes everything but letters, digits and -._~ (for a password inside a URL).
fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Connects frameworks such as Laravel and Symfony to their database.
fn configure(home: &Path, dir: &Path, req: &Request, settings: &Settings, db: Option<&Db>, progress: Progress) -> Result<(), String> {
    let Some(db) = db else { return Ok(()) };
    let database = db_name(&req.name);
    match req.template.as_str() {
        "laravel" => {
            env_set(
                &dir.join(".env"),
                &[
                    ("DB_CONNECTION", "mysql".into()),
                    ("DB_HOST", "127.0.0.1".into()),
                    ("DB_PORT", db.port.to_string()),
                    ("DB_DATABASE", database),
                    ("DB_USERNAME", "root".into()),
                    ("DB_PASSWORD", db.password.clone()),
                ],
            )?;
            progress(None, t!("Running database migrations…"));
            let mut cmd = php_cli(home, settings, &req.php)?;
            cmd.current_dir(dir).args(["artisan", "migrate", "--force"]);
            run(home, cmd, "php artisan migrate", progress)
        }
        "symfony" => env_set(
            &dir.join(".env.local"),
            &[("DATABASE_URL", format!("\"mysql://root:{}@127.0.0.1:{}/{database}?charset=utf8mb4\"", url_encode(&db.password), db.port))],
        ),
        _ => Ok(()),
    }
}

/// Installs the project from its template. On error the half-made folder is removed (the database is kept).
/// `settings` must already map the project to `req.php`.
pub fn create(home: &Path, req: &Request, settings: &Settings, db: Option<&Db>, progress: Progress) -> Result<String, String> {
    let t = template(&req.template).ok_or_else(|| t!("Unknown template."))?;
    if !valid_name(&req.name) {
        return Err(t!("A project name may only contain lowercase letters (a-z), digits and hyphens."));
    }
    // The version goes into a URL and a Composer argument: digits, dots and * only.
    if !req.version.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'*') {
        return Err(t!("Invalid version."));
    }
    if !crate::core::versions(home, "php").contains(&req.php) {
        return Err(t!("{folder} is not installed.", folder = req.php));
    }
    let dir = home.join("www").join(&req.name);
    if dir.exists() {
        return Err(t!("{path} already exists.", path = dir.display()));
    }
    let blank = req.template == "blank";
    let git = req.template == "git";
    if git && !valid_repo(&req.repo) {
        return Err(t!("Enter the repository address (https://… or git@…)."));
    }
    let wants_db = (t.needs_db || req.template == "symfony" || ((blank || git) && req.with_db)) && !settings.mysql.is_empty();
    if wants_db && db.is_none() && (t.needs_db || blank || git) {
        return Err(t!("{name} needs a database; start the services first.", name = t.name));
    }
    let db = db.filter(|_| wants_db);
    if let Some(db) = db {
        progress(None, t!("Creating the database…"));
        db.create(&db_name(&req.name))?;
    }
    let installed = match (req.template.as_str(), t.package) {
        ("blank", _) => create_php_project(home, &req.name, settings, db.is_some()),
        ("wordpress", _) => install_wordpress(home, &dir, req, settings, progress),
        ("git", _) => install_git(home, &dir, req, settings, db, progress),
        (_, Some(package)) => install_composer_project(home, &dir, package, req, settings, progress),
        _ => Err(t!("Unknown template.")),
    }
    .and_then(|_| configure(home, &dir, req, settings, db, progress));
    if let Err(e) = installed {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    progress(Some(100), t!("Finishing…"));
    write_project_info(home, &req.name, settings, db.is_some())?;
    Ok(t!("{name} is ready: {url}", name = req.name, url = settings.url(&req.name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_lines() {
        let f = std::env::temp_dir().join(format!("locarust-env-{}", std::process::id()));
        fs::write(&f, "APP_NAME=x\n# DB_HOST=127.0.0.1\nDB_CONNECTION=sqlite\n").unwrap();
        env_set(&f, &[("DB_CONNECTION", "mysql".into()), ("DB_HOST", "127.0.0.1".into()), ("DB_PORT", "3307".into())]).unwrap();
        let text = fs::read_to_string(&f).unwrap();
        fs::remove_file(&f).unwrap();
        assert_eq!(text, "APP_NAME=x\nDB_HOST=127.0.0.1\nDB_CONNECTION=mysql\nDB_PORT=3307\n");
    }

    #[test]
    fn repo_addresses() {
        assert!(valid_repo("https://github.com/laravel/laravel.git"));
        assert!(valid_repo("git@github.com:user/site.git"));
        assert!(valid_repo("ssh://git@host:22/repo.git"));
        for bad in ["", "-u x", "ext::sh -c x", "file:///c:/x", "https://a b", "C:\repo"] {
            assert!(!valid_repo(bad), "{bad}");
        }
    }

    /// Needs internet: Packagist and wordpress.org list versions. `cargo test quickapp -- --ignored`
    #[test]
    #[ignore]
    fn version_lists() {
        let symfony = versions("symfony").unwrap();
        assert!(symfony.len() >= 3 && symfony[0].0.ends_with(".*"), "{:?}", symfony.first());
        assert!(!versions("wordpress").unwrap().is_empty());
        assert!(versions("blank").unwrap().is_empty());
    }

    /// Needs internet + real PHP/MySQL: `cargo test quickapp -- --ignored`
    #[test]
    #[ignore]
    fn wordpress_laravel_symfony() {
        let home = home();
        let mut s = Settings::load(&home);
        s.port = 18083;
        s.db_port = 13306;
        let stack = Stack::start(&home, &s).unwrap();
        let db = stack.db.clone();
        for (id, version) in [("wordpress", ""), ("laravel", ""), ("symfony", "7.3.*")] {
            let req = Request {
                template: id.into(),
                name: format!("qa-{id}-{}", std::process::id()),
                version: version.into(),
                php: s.php.clone(),
                with_db: false,
                repo: String::new(),
            };
            let steps = std::cell::Cell::new(0);
            let result = create(&home, &req, &s, db.as_ref(), &|_, _| steps.set(steps.get() + 1));
            let _ = fs::remove_dir_all(home.join("www").join(&req.name));
            if let Some(db) = &db {
                let _ = db.query(&format!("DROP DATABASE IF EXISTS `{}`", db_name(&req.name)));
            }
            result.unwrap();
            assert!(steps.get() > 2, "{id}: no progress reported");
        }
        drop(stack);
    }
}
