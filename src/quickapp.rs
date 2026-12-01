//! Hızlı uygulama: WordPress, Laravel, Symfony, Drupal... tek tıkla çalışır halde kurulur.
//! Composer ilk kullanımda resmi siteden indirilir ve SHA-256 ile doğrulanır.

use crate::core::*;
use crate::mysql::{db_name, Db};
use crate::update::{curl, sha256_of, system32};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    /// Composer paketi; None ise kendi kurulum yolu vardır (WordPress, boş PHP).
    package: Option<&'static str>,
    pub needs_db: bool,
}

pub const TEMPLATES: &[Template] = &[
    Template { id: "blank", name: "Boş PHP", package: None, needs_db: false },
    Template { id: "wordpress", name: "WordPress", package: None, needs_db: true },
    Template { id: "laravel", name: "Laravel", package: Some("laravel/laravel"), needs_db: true },
    Template { id: "symfony", name: "Symfony", package: Some("symfony/skeleton"), needs_db: false },
    Template { id: "drupal", name: "Drupal", package: Some("drupal/recommended-project"), needs_db: true },
    Template { id: "codeigniter", name: "CodeIgniter", package: Some("codeigniter4/appstarter"), needs_db: true },
    Template { id: "cakephp", name: "CakePHP", package: Some("cakephp/app"), needs_db: true },
];

pub fn template(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

fn download(url: &str, out: &Path) -> Result<(), String> {
    let result = curl().arg("--output").arg(out).arg(url).output().map_err(|e| format!("İndirme: {e}"))?;
    if result.status.success() {
        Ok(())
    } else {
        Err(format!("{url} indirilemedi: {}", String::from_utf8_lossy(&result.stderr).trim()))
    }
}

fn fetch_text(url: &str) -> Result<String, String> {
    let out = curl().arg(url).output().map_err(|e| format!("İndirme: {e}"))?;
    if !out.status.success() {
        return Err(format!("{url} okunamadı: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// bin/composer/composer.phar; yoksa indirir ve getcomposer.org'un yayımladığı özetle doğrular.
fn composer(home: &Path) -> Result<PathBuf, String> {
    let phar = home.join("bin/composer/composer.phar");
    if phar.is_file() {
        return Ok(phar);
    }
    io(fs::create_dir_all(phar.parent().unwrap_or(home)), &phar)?;
    let base = "https://getcomposer.org/download/latest-stable/composer.phar";
    let expected = fetch_text(&format!("{base}.sha256sum"))?;
    let expected = expected.split_whitespace().next().unwrap_or_default().to_lowercase();
    let tmp = phar.with_extension("download");
    download(base, &tmp)?;
    if sha256_of(&tmp)? != expected {
        let _ = fs::remove_file(&tmp);
        return Err("Composer'ın özeti tutmuyor; dosya silindi.".into());
    }
    io(fs::rename(&tmp, &phar), &phar)?;
    Ok(phar)
}

/// Projeyi oluşturan PHP: komut satırı php.exe + Locarust'ın ürettiği php.ini (eklentiler açık).
fn php_cli(home: &Path, settings: &Settings) -> Result<Command, String> {
    let dir = home.join("bin/php").join(&settings.php);
    let ini = home.join("etc/php").join(format!("{}.ini", settings.php));
    if !ini.is_file() {
        return Err("Önce servisleri bir kez başlatın (php.ini üretilsin).".into());
    }
    let mut cmd = service(&dir.join("php.exe"));
    cmd.arg("-c").arg(ini);
    cmd.env("COMPOSER_HOME", home.join("etc/composer"))
        .env("COMPOSER_CACHE_DIR", home.join("temp/composer-cache"))
        .env("COMPOSER_NO_INTERACTION", "1");
    Ok(cmd)
}

/// Komutu çalıştırır, çıktısını logs/quickapp.log'a yazar; hata olursa son satırları gösterir.
fn run_logged(home: &Path, mut cmd: Command, what: &str) -> Result<(), String> {
    let log_path = home.join("logs/quickapp.log");
    let log = io(fs::OpenOptions::new().create(true).append(true).open(&log_path), &log_path)?;
    let err = io(log.try_clone(), &log_path)?;
    let status = cmd.stdout(Stdio::from(log)).stderr(Stdio::from(err)).status().map_err(|e| format!("{what}: {e}"))?;
    if status.success() {
        return Ok(());
    }
    let text = fs::read_to_string(&log_path).unwrap_or_default();
    let tail: Vec<&str> = text.lines().rev().filter(|l| !l.trim().is_empty()).take(4).collect();
    let tail: Vec<&str> = tail.into_iter().rev().collect();
    Err(format!("{what} başarısız (logs\\quickapp.log):\n{}", tail.join("\n")))
}

/// .env dosyasında anahtarı ayarlar: var olan (yorumdaki dahil) satırı değiştirir, yoksa ekler.
fn env_set(file: &Path, pairs: &[(&str, String)]) -> Result<(), String> {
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

fn install_wordpress(home: &Path, dir: &Path, name: &str, settings: &Settings) -> Result<(), String> {
    let work = home.join("temp").join(format!("wp-{name}"));
    let _ = fs::remove_dir_all(&work);
    io(fs::create_dir_all(&work), &work)?;
    let zip = work.join("wordpress.zip");
    download("https://wordpress.org/latest.zip", &zip)?;
    let mut tar = Command::new(system32("tar.exe"));
    tar.arg("-x").arg("-f").arg(&zip).arg("-C").arg(&work);
    run_logged(home, tar, "WordPress arşivini açma")?;
    io(fs::rename(work.join("wordpress"), dir), dir)?;
    let _ = fs::remove_dir_all(&work);

    // wp-config.php: veritabanı + resmi API'den benzersiz güvenlik anahtarları.
    let sample = io(fs::read_to_string(dir.join("wp-config-sample.php")), dir)?;
    let salts = fetch_text("https://api.wordpress.org/secret-key/1.1/salt/")?;
    let keys: Vec<&str> = salts.lines().filter_map(|l| l.split('\'').nth(3)).collect();
    let mut config = sample
        .replace("database_name_here", &db_name(name))
        .replace("username_here", "root")
        .replace("'password_here'", "''")
        .replace("'localhost'", &format!("'127.0.0.1:{}'", settings.db_port));
    for key in keys {
        config = config.replacen("put your unique phrase here", &key.replace('\'', ""), 1);
    }
    write(&dir.join("wp-config.php"), &config)
}

fn install_composer_project(home: &Path, dir: &Path, package: &str, settings: &Settings) -> Result<(), String> {
    let phar = composer(home)?;
    let mut cmd = php_cli(home, settings)?;
    cmd.arg(&phar)
        .args(["create-project", package])
        .arg(dir)
        .args(["--no-interaction", "--prefer-dist", "--no-progress"]);
    run_logged(home, cmd, &format!("composer create-project {package}"))
}

/// Laravel/Symfony gibi çatıları kendi veritabanına bağlar.
fn configure(home: &Path, id: &str, dir: &Path, name: &str, settings: &Settings, db: Option<&Db>) -> Result<(), String> {
    let Some(db) = db else { return Ok(()) };
    let database = db_name(name);
    match id {
        "laravel" => {
            env_set(
                &dir.join(".env"),
                &[
                    ("DB_CONNECTION", "mysql".into()),
                    ("DB_HOST", "127.0.0.1".into()),
                    ("DB_PORT", db.port.to_string()),
                    ("DB_DATABASE", database),
                    ("DB_USERNAME", "root".into()),
                    ("DB_PASSWORD", String::new()),
                ],
            )?;
            let mut cmd = php_cli(home, settings)?;
            cmd.current_dir(dir).args(["artisan", "migrate", "--force"]);
            run_logged(home, cmd, "Laravel migrate")
        }
        "symfony" => env_set(
            &dir.join(".env.local"),
            &[("DATABASE_URL", format!("\"mysql://root:@127.0.0.1:{}/{database}?charset=utf8mb4\"", db.port))],
        ),
        _ => Ok(()),
    }
}

/// Şablondan projeyi kurar. Hata olursa yarım kalan klasör silinir (veritabanı korunur).
pub fn create(home: &Path, id: &str, name: &str, settings: &Settings, db: Option<&Db>) -> Result<String, String> {
    let t = template(id).ok_or("Bilinmeyen şablon.")?;
    if !valid_name(name) {
        return Err("Proje adı yalnızca küçük harf (a-z), rakam ve tire içerebilir.".into());
    }
    let dir = home.join("www").join(name);
    if dir.exists() {
        return Err(format!("{} zaten var.", dir.display()));
    }
    if t.needs_db && db.is_none() && !settings.mysql.is_empty() {
        return Err(format!("{} veritabanı ister; önce servisleri başlatın.", t.name));
    }
    if let Some(db) = db.filter(|_| t.needs_db || id == "symfony") {
        db.create(&db_name(name))?;
    }
    let installed = match (id, t.package) {
        ("blank", _) => create_php_project(home, name, settings, db.is_some()),
        ("wordpress", _) => install_wordpress(home, &dir, name, settings),
        (_, Some(package)) => install_composer_project(home, &dir, package, settings),
        _ => Err("Bilinmeyen şablon.".into()),
    }
    .and_then(|_| configure(home, id, &dir, name, settings, db));
    if let Err(e) = installed {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    write_project_info(home, name, settings, db.is_some())?;
    Ok(format!("{} kuruldu: {}", t.name, settings.url(name)))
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

    /// İnternet + gerçek PHP/MySQL ister: `cargo test quickapp -- --ignored`
    #[test]
    #[ignore]
    fn wordpress_and_laravel() {
        let home = home();
        let mut s = Settings::load(&home);
        s.port = 18083;
        s.db_port = 13306;
        let stack = Stack::start(&home, &s).unwrap();
        let db = stack.db.clone();
        for id in ["wordpress", "laravel"] {
            let name = format!("qa-{id}-{}", std::process::id());
            let result = create(&home, id, &name, &s, db.as_ref());
            let dir = home.join("www").join(&name);
            let _ = fs::remove_dir_all(&dir);
            if let Some(db) = &db {
                let _ = db.query(&format!("DROP DATABASE IF EXISTS `{}`", db_name(&name)));
            }
            result.unwrap();
        }
        drop(stack);
    }
}
