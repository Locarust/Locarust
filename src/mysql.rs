//! MySQL / MariaDB: veri klasörü, ayar, başlatma, düzgün kapatma, SQL ve yedek.
//! İkisi de bin/mysql/<sürüm>/ altında durur; klasör adı "mariadb-..." ise MariaDB sayılır.

use crate::core::{io, port_busy, service, slash, version_key, write};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SYSTEM_DBS: &[&str] = &["information_schema", "mysql", "performance_schema", "sys"];

/// Çalışan bir veritabanı sunucusuna erişim bilgisi; yedek iş parçacıklarına kopyalanır.
#[derive(Clone)]
pub struct Db {
    pub dir: PathBuf,
    pub port: u16,
}

/// bin içindeki ilk bulunan aracı döndürür (MariaDB yeni adları, MySQL eski adları kullanır).
fn tool(dir: &Path, names: &[&str]) -> PathBuf {
    let bin = dir.join("bin");
    names
        .iter()
        .map(|n| bin.join(n))
        .find(|p| p.is_file())
        .unwrap_or_else(|| bin.join(names[names.len() - 1]))
}

/// Ana.alt sürüm başına ayrı veri klasörü: mysql-8.4.3 ve mysql-8.4.5 aynı veriyi paylaşır,
/// 8.0 ile 8.4 paylaşmaz (dosya biçimleri uyumsuz olabilir; Laragon'un sık bozulma nedeni).
pub fn data_dir(home: &Path, version: &str) -> PathBuf {
    let prefix: String = version.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let key = version_key(version);
    let major_minor = match key.as_slice() {
        [a, b, ..] => format!("{a}.{b}"),
        [a] => a.to_string(),
        [] => "0".into(),
    };
    home.join("data").join(format!("{prefix}{major_minor}"))
}

/// Her başlatmada yeniden üretilir; kullanıcı ayarları etc/mysql/custom.ini'ye yazılır ve korunur.
fn my_ini(home: &Path, dir: &Path, data: &Path, port: u16) -> Result<PathBuf, String> {
    let custom = home.join("etc/mysql/custom.ini");
    if !custom.exists() {
        write(&custom, "# Kendi MySQL/MariaDB ayarlarınızı buraya yazın; Locarust bu dosyaya dokunmaz.\n[mysqld]\n")?;
    }
    let path = home.join("etc/mysql/my.ini");
    write(
        &path,
        &format!(
            "# Locarust her başlatmada yeniden üretir. Değişiklikler için custom.ini kullanın.\n\
             [mysqld]\n\
             basedir=\"{}\"\n\
             datadir=\"{}\"\n\
             port={port}\n\
             bind-address=127.0.0.1\n\
             log-error=\"{}\"\n\
             tmpdir=\"{}\"\n\
             character-set-server=utf8mb4\n\
             max_allowed_packet=256M\n\
             # Sürüme göre olmayabilecek ayarlar loose- ile yazılır; yoksa sunucu açılmaz.\n\
             loose-mysqlx=OFF\n\
             loose-innodb_flush_log_at_trx_commit=2\n\
             !include {}\n",
            slash(dir),
            slash(data),
            slash(&home.join("logs/mysql-error.log")),
            slash(&home.join("temp")),
            slash(&custom),
        ),
    )?;
    Ok(path)
}

/// Veri klasörü yoksa root parolasız (Laragon gibi) ilk kurulumu yapar.
fn initialize(dir: &Path, ini: &Path, data: &Path) -> Result<(), String> {
    let ready = fs::read_dir(data).map(|mut d| d.next().is_some()).unwrap_or(false);
    if ready {
        return Ok(());
    }
    if let Some(parent) = data.parent() {
        io(fs::create_dir_all(parent), parent)?;
    }
    let installer = tool(dir, &["mariadb-install-db.exe", "mysql_install_db.exe"]);
    let mut cmd = if installer.is_file() {
        // ponytail: MariaDB yolu henüz gerçek MariaDB ile denenmedi.
        let mut c = service(&installer);
        c.arg(format!("--datadir={}", slash(data)));
        c
    } else {
        let mut c = service(&dir.join("bin/mysqld.exe"));
        c.arg(format!("--defaults-file={}", slash(ini))).arg("--initialize-insecure");
        c
    };
    let status = cmd.stdout(Stdio::null()).stderr(Stdio::null())
        .status()
        .map_err(|e| format!("veritabanı kurulumu: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        // Yarım kalan klasör bir sonraki denemeyi de bozmasın.
        let _ = fs::remove_dir_all(data);
        Err("Veritabanı ilk kurulumu başarısız; logs\\mysql-error.log dosyasına bakın.".into())
    }
}

/// Ayarı yazar, gerekirse ilk kurulumu yapar; my.ini yolunu döndürür.
pub fn prepare(home: &Path, dir: &Path, version: &str, port: u16) -> Result<PathBuf, String> {
    let data = data_dir(home, version);
    let ini = my_ini(home, dir, &data, port)?;
    initialize(dir, &ini, &data)?;
    Ok(ini)
}

pub fn command(dir: &Path, ini: &Path) -> Command {
    let mut cmd = service(&dir.join("bin/mysqld.exe"));
    cmd.arg(format!("--defaults-file={}", slash(ini)));
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

/// Sunucu bağlantı kabul edene kadar bekler (InnoDB kurtarması uzun sürebilir).
pub fn wait_ready(child: &mut Child, port: u16) -> Result<(), String> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if !matches!(child.try_wait(), Ok(None)) {
            return Err("MySQL başlar başlamaz kapandı; logs\\mysql-error.log dosyasına bakın.".into());
        }
        if port_busy(port) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err("MySQL 60 saniyede hazır olmadı; logs\\mysql-error.log dosyasına bakın.".into())
}

/// Önce düzgün kapanmasını ister; 60 sn içinde kapanmazsa öldürür.
/// MariaDB "MySQLShutdown<pid>" olayını dinler, MySQL 8 dinlemez; ona SHUTDOWN komutu gönderilir.
// ponytail: SHUTDOWN root parolasız varsayar; kullanıcı root'a parola koyarsa ayarlara parola alanı ekle.
pub fn stop(child: &mut Child, db: &Db) {
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    let asked = crate::win::signal_mysql_shutdown(child.id()) || db.query("SHUTDOWN").is_ok();
    if asked {
        for _ in 0..600 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Proje adı veritabanı adına çevrilir: my-blog -> my_blog (tire SQL'de tırnak gerektirir).
pub fn db_name(project: &str) -> String {
    project.replace('-', "_")
}

impl Db {
    fn client(&self, names: &[&str]) -> Command {
        let mut cmd = service(&tool(&self.dir, names));
        cmd.args(["--host=127.0.0.1", &format!("--port={}", self.port), "--user=root", "--default-character-set=utf8mb4"]);
        cmd
    }

    fn run(mut cmd: Command, what: &str) -> Result<String, String> {
        let out = cmd.output().map_err(|e| format!("{what}: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(format!("{what}: {}", String::from_utf8_lossy(&out.stderr).trim()))
        }
    }

    pub fn query(&self, sql: &str) -> Result<String, String> {
        let mut cmd = self.client(&["mariadb.exe", "mysql.exe"]);
        cmd.args(["--batch", "--raw", "--skip-column-names", "-e", sql]);
        Self::run(cmd, "SQL")
    }

    /// Sistem veritabanları hariç.
    pub fn databases(&self) -> Result<Vec<String>, String> {
        Ok(self
            .query("SHOW DATABASES")?
            .lines()
            .map(str::trim)
            .filter(|d| !d.is_empty() && !SYSTEM_DBS.contains(d))
            .map(String::from)
            .collect())
    }

    /// `name` valid_name'den geçmiş proje adından türetildiği için SQL'e güvenle girer.
    pub fn create(&self, name: &str) -> Result<(), String> {
        self.query(&format!(
            "CREATE DATABASE IF NOT EXISTS `{name}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci"
        ))
        .map(|_| ())
    }

    /// CREATE DATABASE dahil tam döküm; tutarlılık için tek işlemde (InnoDB kilitlemeden).
    pub fn dump(&self, name: &str, out: &Path) -> Result<(), String> {
        let mut cmd = self.client(&["mariadb-dump.exe", "mysqldump.exe"]);
        cmd.args([
            "--single-transaction",
            "--routines",
            "--triggers",
            "--events",
            &format!("--result-file={}", out.display()),
            "--databases",
            name,
        ]);
        Self::run(cmd, &format!("{name} yedeği")).map(|_| ())
    }

    pub fn import(&self, file: &Path) -> Result<(), String> {
        let mut cmd = self.client(&["mariadb.exe", "mysql.exe"]);

        cmd.stdin(io(fs::File::open(file), file)?);
        Self::run(cmd, "Veritabanı geri yükleme").map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dirs() {
        let h = Path::new("H");
        assert_eq!(data_dir(h, "mysql-8.4.3-winx64"), h.join("data/mysql-8.4"));
        assert_eq!(data_dir(h, "mariadb-11.4.2-winx64"), h.join("data/mariadb-11.4"));
        assert_eq!(db_name("my-blog"), "my_blog");
    }
}
