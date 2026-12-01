# Locarust

Free, open-source local development environment for Windows, written in Rust. Runs Nginx or Apache, PHP (multiple versions, per project), MySQL, MariaDB, PostgreSQL, Redis, Memcached and Mailpit, with one-click WordPress, Laravel and Symfony projects, local HTTPS, backups and a tray app.

PHP ile proje geliştirenler için Rust ile yazılmış, ömür boyu ücretsiz ve açık kaynak (MIT) yerel geliştirme ortamı. Laragon, XAMPP ve WAMP'ın yaptığı işi lisans ücreti, açılır reklam ve internet doğrulaması olmadan yapar.

## İndir ve kur

[Releases](https://github.com/slaweally/Locarust/releases/latest) sayfasından `Locarust-x.y.z-setup.exe` dosyasını indirip çalıştırın. Yönetici yetkisi gerekmez; varsayılan klasör `C:\Locarust`.

Paket şunlarla gelir: **nginx 1.30**, **PHP 8.5 ve 8.3**, **MySQL 8.4**.

## Neler yapar

- **Sürüm seçimi:** `bin\<servis>\<sürüm>` altındaki her klasör bir sürümdür; arayüzden seçilir, çalışırken değiştirilirse servisler yeni sürümle yeniden başlar.
- **Otomatik siteler:** `www` altındaki her klasör `http://<klasör>.slw` adresinde açılır. `public` klasörü varsa (Laravel, Symfony) site kökü odur.
- **Proje sihirbazı:** klasörü, isteğe bağlı aynı adlı veritabanını ve hosts kaydını tek tıkla oluşturur; bağlantı bilgileri projedeki `locarust.txt` dosyasına yazılır (dışarıdan erişilemez, git'e girmez).
- **Yedekleme:** proje dosyaları **ve** veritabanı tek zip'te; ayrıca tüm veritabanlarının tam yedeği. Geri yükleme var olan hiçbir proje veya veritabanının üzerine yazmaz.
- **Çökmeye dayanıklı:**
  - Çöken servis otomatik yeniden başlatılır.
  - MySQL hiçbir zaman öldürülerek kapatılmaz (tablo bozulmasının bir numaralı nedeni).
  - Locarust çökse bile arkada sahipsiz süreç kalmaz.
  - Önceki oturumdan kalan süreçler temizlenir; başka programlara (ör. Laragon) dokunulmaz.
- **Güvenli hosts düzenleme:** önce yedek alınır, yalnızca Locarust'ın kendi etiketli satırları eklenir/silinir; tek yönetici onayıyla eşitlenir.
- **Ayarlar asla bozulmaz:** nginx, php.ini ve my.ini her başlatmada yeniden üretilir. Kendi ayarlarınız `etc\php\custom.ini` ve `etc\mysql\custom.ini` dosyalarında kalır.
- **Otomatik güncelleme:** yeni sürüm GitHub'da yayımlanınca arayüzde bildirim çıkar; tek tıkla indirilir, SHA-256 özeti doğrulanır ve kurulur.

## Klasörler

| Klasör | İçerik |
|---|---|
| `bin` | Servis sürümleri (nginx, php, mysql) |
| `www` | Projeleriniz |
| `data` | Veritabanı dosyaları (sürüm başına ayrı) |
| `backups` | Yedek zip'leri |
| `etc` | Üretilen ayarlar ve sizin `custom.ini` dosyalarınız |
| `logs` | Servis günlükleri |

Kaldırma işlemi `www`, `data`, `backups` ve `etc` klasörlerini silmez.

## Geliştirme

```powershell
cargo run                     # servisler proje içindeki runtime\ klasöründen çalışır
cargo test -- --include-ignored --test-threads=1   # gerçek nginx/PHP/MySQL ile uçtan uca testler
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1   # kurulum paketi
```

`runtime\bin` altına geliştirmede kullanılacak servis sürümleri konur (git'e girmez).

## Lisans

[MIT](LICENSE) © Ali Çömez (slaweally)

Paketle gelen nginx (BSD-2), PHP (PHP License) ve MySQL (GPLv2) kendi lisanslarıyla dağıtılır; kaynak kodları resmi sitelerindedir.
