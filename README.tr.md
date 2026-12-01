# Locarust

PHP ile proje geliştirenler için Rust ile yazılmış, ömür boyu ücretsiz ve açık kaynak (MIT) yerel geliştirme ortamı. Laragon, XAMPP ve WAMP'ın yaptığı işi lisans ücreti, açılır reklam ve internet doğrulaması olmadan yapar.

[English](README.md)

## İndir ve kur

[Releases](https://github.com/slaweally/Locarust/releases/latest) sayfasından `Locarust-x.y.z-setup.exe` dosyasını indirip çalıştırın. Yönetici yetkisi gerekmez; varsayılan klasör `C:\Locarust`.

Paket **nginx**, **PHP** ve **MySQL 8.4** ile gelir. Apache, diğer PHP sürümleri, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python ve Go **Bileşenler** sekmesinden tek tıkla, resmi kaynağından indirilip SHA-256 ile doğrulanarak kurulur.

## Neler yapar

- **Sürüm seçimi:** `bin\<servis>\<sürüm>` altındaki her klasör bir sürümdür; arayüzden ya da tepsi menüsünden seçilir, servisler yeni sürümle yeniden başlar.
- **Proje başına PHP:** her proje kendi PHP sürümüyle, yan yana çalışabilir.
- **Otomatik siteler:** `www` altındaki her klasör `http://<klasör>.slw` adresinde açılır (yerel HTTPS açıksa `https://` ile de). `public` klasörü varsa (Laravel, Symfony) site kökü odur.
- **Hızlı uygulama:** WordPress, Laravel, Symfony, Drupal, CodeIgniter ve CakePHP. Çatının sürümünü ve PHP sürümünü siz seçersiniz; indirme ve Composer kurulumu ilerleme çubuğuyla izlenir. Veritabanı ve ayar dosyası hazırlanır.
- **Yedekleme:** proje dosyaları **ve** veritabanı tek zip'te; ayrıca tüm veritabanlarının tam yedeği. Geri yükleme var olan hiçbir proje veya veritabanının üzerine yazmaz.
- **Çökmeye dayanıklı:**
  - Çöken servis otomatik yeniden başlatılır.
  - MySQL hiçbir zaman öldürülerek kapatılmaz (tablo bozulmasının bir numaralı nedeni).
  - Locarust çökse bile arkada sahipsiz süreç kalmaz.
  - Önceki oturumdan kalan süreçler temizlenir; başka programlara (ör. Laragon) dokunulmaz.
- **Güvenli hosts düzenleme:** önce yedek alınır, yalnızca Locarust'ın kendi etiketli satırları eklenir/silinir; tek yönetici onayıyla eşitlenir.
- **Ayarlar asla bozulmaz:** nginx, Apache, php.ini ve my.ini her başlatmada yeniden üretilir. Kendi ayarlarınız `etc\*\custom.*` dosyalarında kalır.
- **Otomatik güncelleme:** yeni sürüm GitHub'da yayımlanınca arayüzde bildirim çıkar; tek tıkla indirilir, SHA-256 özeti doğrulanır ve kurulur.
- **Diller:** İngilizce ve Türkçe hazır gelir. Yeni diller GitHub'daki [`lang`](lang) klasöründen, yeni sürüm beklemeden gelir.

## Çeviriler

Çeviriler [`lang/`](lang) klasöründe, her dil için bir JSON dosyası. `en.json`'u kopyalayın, değerleri çevirin ve pull request gönderin. Eksik kalan cümleler İngilizce görünür; yarım çeviri de kabul. Ayrıntılar: [lang/README.md](lang/README.md).

## Lisans

[MIT](LICENSE) © Ali Çömez ([slaweally](https://comez.dev))
