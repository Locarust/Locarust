# Locarust

PHP ile proje geliştirenler için Rust ile yazılmış, ömür boyu ücretsiz ve açık kaynak (MIT) yerel geliştirme ortamı. Laragon, XAMPP ve WAMP'ın yaptığı işi lisans ücreti, açılır reklam ve internet doğrulaması olmadan yapar.

**[Web sitesi](https://locarust.github.io/tr.html)** · [English](README.md) · **[Kılavuz: neyin nereden yönetildiği](docs/GUIDE.md)** (İngilizce) · **[Wiki (Türkçe)](https://github.com/Locarust/Locarust/wiki/Ana-Sayfa)** · [Türkçe tartışmalar](https://github.com/Locarust/Locarust/discussions/categories/t%C3%BCrk%C3%A7e)

![Locarust: nginx, PHP ve MySQL çalışıyor, iki proje](site/img/tr/overview.png)

## İndir ve kur

[Releases](https://github.com/Locarust/Locarust/releases/latest) sayfasından `Locarust-x.y.z-setup.exe` dosyasını indirip çalıştırın. Yönetici yetkisi gerekmez; varsayılan klasör `C:\Locarust`.

Paket **nginx**, **PHP** ve **MySQL 8.4** ile gelir. Apache, diğer PHP sürümleri, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python ve Go **Bileşenler** sekmesinden tek tıkla, resmi kaynağından indirilip SHA-256 ile doğrulanarak kurulur.

## Neler yapar

| Laragon, XAMPP ya da WampServer'dan içe aktarma | Tek tıkla uygulamalar | Resmî kaynaktan sürümler |
|---|---|---|
| ![İçe aktar](site/img/tr/import.png) | ![Uygulamalar](site/img/tr/apps.png) | ![Bileşenler](site/img/tr/components.png) |

- **Sürüm seçimi:** `bin\<servis>\<sürüm>` altındaki her klasör bir sürümdür; Bileşenler sekmesinden seçilir, servisler yeni sürümle yeniden başlar. Tepside kısa, kendine ait bir menü kalır: durum, başlat/durdur ve siteleriniz.
- **Laragon, XAMPP ya da WampServer'dan klonlama:** projeler ve veritabanları taşınmaz, kopyalanır. Her proje PHP sürümünü, veritabanı kullanıcılarını ve parolalarını korur. Her veritabanı tablo tablo ve satır satır doğrulanır; kapalı ya da çökmüş bir MySQL, veri klasörünün kopyasından okunur. Eski kurulumunuz çalışmaya devam eder.
- **Proje başına PHP:** her proje kendi PHP sürümüyle, yan yana çalışabilir.
- **Otomatik siteler:** `www` altındaki her klasör `http://<klasör>.slw` adresinde açılır (yerel HTTPS açıksa `https://` ile de). `public` klasörü varsa (Laravel, Symfony) site kökü odur.
- **Hızlı uygulama:** WordPress, Laravel, Symfony, Drupal, CodeIgniter ve CakePHP. Çatının sürümünü ve PHP sürümünü siz seçersiniz; indirme ve Composer kurulumu ilerleme çubuğuyla izlenir. Veritabanı ve ayar dosyası hazırlanır.
- **Uygulamalar:** WordPress, Joomla, MediaWiki, Drupal, CPalius, phpBB ve MyBB, Softaculous gibi tek seferde kurulur: kendi projesi, veritabanı ve yönetici hesabıyla; bilgiler kurulum sonunda gösterilir. Liste [`apps.json`](apps.json) dosyasında.
- **Yapılandırma:** php.ini (PHP sürümü başına), MySQL, nginx ve Apache'nin temel ayarları bir formda; ayrıca serbest ek ayarlar.
- **PHP eklentileri:** paketle gelen eklentiler açılıp kapatılır; isteğe bağlı ionCube Loader ve Xdebug (9003 portunda adım adım hata ayıklama, XDEBUG_TRIGGER çereziyle başlar).
- **İndirme deposu:** indirilen her bileşen, uygulama ve Composer paketi saklanır ve özetiyle doğrulanarak yeniden kullanılır.
- **Proje silme:** dosyalar, veritabanı, hosts kaydı ve sertifika; her zaman önce yedek alınarak.
- **Yedekleme:** proje dosyaları **ve** veritabanı tek zip'te; ayrıca tüm veritabanlarının tam yedeği. Geri yükleme var olan hiçbir proje veya veritabanının üzerine yazmaz.
- **SQL içe aktarma:** projenin veritabanı satırı .sql, .sql.gz ya da .zip dışa aktarımını (phpMyAdmin, cPanel) alır ve içe aktarır; önce mevcut veritabanını yedekler.
- **Git deposundan yeni proje:** depo adresini yapıştırın; Git for Windows ile klonlanır, Composer paketleri kurulur ve Laravel `.env` dosyası anahtarını, veritabanını ve migration'larını alır.
- **İnternette paylaşım:** dünya düğmesi projeye Cloudflare hızlı tüneliyle (hesap gerekmez) geçici bir `https://….trycloudflare.com` adresi verir; müşteriye göstermek ya da telefonda denemek için. Durdurduğunuzda ya da servisler kapandığında kapanır.
- **Komut paleti (Ctrl+K):** proje ya da eylem adının bir kısmını yazın ("magaza terminal", "log", "port") ve Enter'a basın; her proje butonu, sekme ve LR Tools sayfası orada.
- **Proje doktoru:** proje ayarları, projeyi çalıştırmayan sorunların kontrolüyle açılır (hosts'ta yok, PHP sürümü composer.json'daki `require.php`'ye uymuyor, `vendor` ya da `node_modules` yok, `.env` ya da `APP_KEY` yok, veritabanı yok, `DB_PORT` yanlış, geliştirme sunucusu kapalı); her birinin tek tıkla düzeltmesi var.
- **Sunucu profili:** proje ayarları → *Sunucu profili*: canlı sunucunun php.ini değerleri (`memory_limit`, `upload_max_filesize`, `disable_functions`…) ve `extensions = …`, sürüm için de `php = 8.2`. *Sunucudan oku…* küçük bir `lr-probe.php` verir: canlı sitede bir kez açıp çıkan metni yapıştırın (kendini siler). Proje bunlarla kendi PHP süreçlerinde çalışır, "localde çalışıyordu" sürprizleri burada çıkar.
- **Hosting paketi:** proje ayarları → *Hosting paketi*: canlı adresi girin, tek zip alın: dosyalar (`.env`, `.git`, `node_modules` hariç), yerel adresleri canlı adrese çevrilmiş `database.sql` (WordPress'in serileştirilmiş değerleri dahil; yerel veritabanına dokunulmaz) ve yükleme adımlarını anlatan README. Döküm her hosting veritabanına aktarılır: `CREATE DATABASE`, `DEFINER` ya da yalnız MySQL 8'de olan harmanlamalar yok.
- **Sunucu uyumluluğu:** kayıtlı bir sunucu profiliyle doktordaki *Sunucu uyumluluğu* düğmesi bu bilgisayarı canlı sunucuyla karşılaştırır: sunucunun PHP sürümü projeninkiyle, projenin `composer.json` gereksinimleri (`php`, `ext-*`) sunucunun PHP sürümü ve eklentileriyle, yerel PHP'de olmayan eklentiler ve klasör izinleri (`storage`, `bootstrap/cache`, `wp-content/uploads`…: PHP sunucuda oraya yazabiliyor mu, ya da orada henüz yok mu). `lr-probe.php` klasör izinlerini de bildirir; güncellemeden sonra profili yeniden okuyun.
- **Linux kontrolü:** projeyi Linux sunucuya taşımadan önce doktordaki *Linux kontrolü*, büyük/küçük harfi diskteki dosyadan farklı yazılmış yolları (`Logo.png` / `logo.png`: Windows'ta çalışır, Linux'ta 404) ve veritabanındakinden farklı yazılmış SQL tablo adlarını (`FROM Users`, tablo `users`) listeler.
- **Proje komutları:** proje ayarlarında projenin npm ve Composer script'leri, Artisan ve Symfony console komutları listelenir; tek tıkla projenin PHP'siyle bir konsol penceresinde çalışır. Başka bir komut da yazılabilir.
- **Geliştirme sunucusuna proxy:** projenin adresi PHP yerine yerel bir porta (Vite, Node, Next.js...) gidebilir; WebSocket geçtiği için anlık yenileme çalışır. `localhost:5173` yerine `uygulamam.test`. Oynat butonu geliştirme sunucusunu (`npm run dev`) sizin için başlatır, yazdığı portu ayarlar ve servislerle birlikte durdurur.
- **Çökmeye dayanıklı:**
  - Çöken servis otomatik yeniden başlatılır.
  - MySQL hiçbir zaman öldürülerek kapatılmaz (tablo bozulmasının bir numaralı nedeni).
  - Locarust çökse bile arkada sahipsiz süreç kalmaz.
  - Önceki oturumdan kalan süreçler temizlenir; başka programlara (ör. Laragon) dokunulmaz.
- **Güvenli hosts düzenleme:** önce yedek alınır, yalnızca Locarust'ın kendi etiketli satırları eklenir/silinir; tek yönetici onayıyla eşitlenir.
- **Ayarlar asla bozulmaz:** nginx, Apache, php.ini ve my.ini her başlatmada yeniden üretilir. Kendi ayarlarınız `etc\*\custom.*` dosyalarında kalır.
- **Otomatik güncelleme:** yeni sürüm GitHub'da yayımlanınca arayüzde bildirim çıkar; tek tıkla indirilir, SHA-256 özeti doğrulanır ve kurulur.
- **Koyu tema:** Ayarlar → Görünüm: Windows ile aynı, açık ya da koyu.
- **Diller:** İngilizce ve Türkçe hazır gelir. Yeni diller GitHub'daki [`lang`](lang) klasöründen, yeni sürüm beklemeden gelir.

## Çeviriler

Çeviriler [`lang/`](lang) klasöründe, her dil için bir JSON dosyası. `en.json`'u kopyalayın, değerleri çevirin ve pull request gönderin. Eksik kalan cümleler İngilizce görünür; yarım çeviri de kabul. Ayrıntılar: [lang/README.md](lang/README.md).

## Kod imzalama ve gizlilik

Ücretsiz kod imzası [SignPath.io](https://about.signpath.io) tarafından, sertifika [SignPath Foundation](https://signpath.org) tarafından sağlanır. Sürümler bu depodan GitHub Actions ile derlenir; yalnızca bu derlemeler imzalanır. Ayrıntılar ve gizlilik politikası: [README (İngilizce)](README.md#code-signing-policy).

Locarust hiçbir kişisel veri toplamaz. İnternete yalnızca güncelleme ve katalog denetimi (GitHub), kurmayı seçtiğiniz bileşenlerin resmî indirme siteleri ve FTP/SFTP ile yayınladığınız kendi sunucularınız için bağlanır.

## Sponsor

Locarust, [Megabre](https://www.megabre.com) sponsorluğunda geliştirilmektedir.

## Lisans

[MIT](LICENSE) © Ali Çömez ([slaweally](https://comez.dev))
