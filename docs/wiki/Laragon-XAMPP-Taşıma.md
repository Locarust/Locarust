# Laragon, XAMPP ya da WampServer'dan geçiş

Locarust, Laragon, XAMPP ya da WampServer'daki projelerinizi ve veritabanlarınızı **klonlar**. Yani kopyalar; diğer programdaki hiçbir şeyi taşımaz ya da değiştirmez. Eski kurulumunuz aynen çalışmaya devam eder. Locarust'u deneyin; beğenmezseniz eskisini kullanmaya devam edin.

## Nasıl başlanır

**LR Tools → İçe aktar**, ardından geldiğiniz programı seçin.

1. Locarust her sürücüde `C:\laragon`, `C:\xampp`, `C:\wamp64` ve `C:\wamp` klasörlerini arar. Sizinki başka bir yerdeyse klasörünü yazın ya da **Klasör seç…** ile gösterin.
2. **Projeler** (`www` / `htdocs` içindeki klasörler) ve veritabanı sunucusuna göre gruplanmış **veritabanları** listelenir.
3. İstediklerinizi işaretleyin, adlara göz atın ve **Klonla** deyin.

Veritabanı klonlayacaksanız önce Locarust servislerini başlatın; veritabanları Locarust'un çalışan MySQL/MariaDB sunucusuna aktarılır.

## Diğer programdan neler okunur

| | Laragon | XAMPP | WampServer |
|---|---|---|---|
| Proje klasörü | `usr\laragon.ini` (DocumentRoot) | `apache\conf\httpd.conf` (DocumentRoot) | `www` |
| PHP sürümü | Laragon'un o an kullandığı PHP | `php\php.exe` | site başına (sanal sunuculardaki `FCGIPHPVERSION`), yoksa varsayılan |
| Veritabanı sunucuları | her veri klasörü (`data\mysql-8.4`, `data\mariadb-10.6`…) ve eşleşen `bin\mysql` sürümü | `mysql\` ve `my.ini`'deki veri klasörü | her `bin\mysql\*` ve `bin\mariadb\*` sürümü, kendi verisiyle |
| Root parolası | `laragon.ini` içindeki `MYSQL_ROOT_PASSWORD` | phpMyAdmin'in `config.inc.php` dosyası | boş (Wamp'ın varsayılanı); koyduysanız yazın |
| Site adları | sanal sunucular (`sites-enabled`) | `httpd-vhosts.conf` | `httpd-vhosts.conf` |

## Projeler

- **Ad:** Locarust'ta proje adları küçük harf, rakam ve tireden oluşur. Bu yüzden `Comez.dev` → `comez-dev`, `Şirket Sitesi` → `sirket-sitesi` olur. Klonlamadan önce her adı değiştirebilirsiniz.
- **PHP sürümü:** her proje eskisiyle aynı PHP **ana.alt** sürümünü alır (8.3 → 8.3). Kurulu değilse katalogdan indirilir ve doğrulanır. O sürüm artık hiç yoksa (örneğin PHP 7.2), en yakın yeni sürüm seçilir ve listede belirtilir.
- **Kopyalama:** dosyaların tarihleri korunur. Proje içindeki bağlantılar (Laravel'in `public\storage` bağlantısı gibi) **kopyayı** gösterecek şekilde yeniden kurulur. Proje dışını gösteren bir bağlantı izlenmez; böylece kopya hiçbir zaman eski kuruluma yazamaz.
- **Kopyadaki ayarlar düzeltilir**, proje hemen çalışır:
  - `wp-config.php`, `configuration.php` (Joomla), `.env` (Laravel ve diğerleri, Symfony'nin `DATABASE_URL`'i, CodeIgniter 4): veritabanı portu ve proje root ile bağlanıyorsa root parolası.
  - Laravel'in `APP_URL` değeri yeni adres olur.
  - **WordPress:** eski adres (`http://localhost/blog`, `http://blog.test`…) veritabanının her yerinde yenisiyle değiştirilir; serileştirilmiş bileşen ayarları ve blok düzenleyici içeriği de dahil.

## Veritabanları: neden hiçbir şey kaybolmaz

- **Sunucu çalışıyorsa:** veritabanları doğrudan ondan dışa aktarılır (her veritabanı için tutarlı tek bir anlık görüntü).
- **Sunucu kapalıysa (ya da çökmüşse):** Locarust veri klasörünü kopyalar ve o programın **kendi** MySQL/MariaDB'sini bu kopya üzerinde başlatır. Bu sunucu ağa kapalıdır ve yalnızca kopyada var olan geçici bir hesapla çalışır. Kopya açılmazsa (örneğin bir çökmeden sonra), InnoDB kurtarma modunda adım adım yeniden denenir. Asıl klasör hiçbir zaman yazmak için açılmaz.
- **Kullanıcılar:** klonlanan veritabanlarını kullanan hesaplar Locarust'ta **aynı parolayla** ve aynı yetkilerle oluşturulur. Parolanın özet türü yeni sunucuda desteklenmiyorsa projenin ayar dosyasındaki parola kullanılır. O da bulunamazsa raporda belirtilir.
- **MySQL ↔ MariaDB:** farklılıklar uyarlanır ve raporda listelenir:
  - sunucuda olmayan collation'lar (`utf8mb4_0900_ai_ci` ↔ `utf8mb4_uca1400_ai_ci`);
  - MariaDB'de yalnızca MySQL 8'e özgü sözdizimi;
  - MySQL'de Aria tabloları → InnoDB;
  - MySQL'de UUID/INET6 sütunları → metin;
  - sunucunun tanımadığı SQL modları.
- **Sahiplik (`DEFINER`):** sahibi burada olmayan view, trigger ve rutinler root'a verilir.
- **Sonradan doğrulanır:** her veritabanı için tablolar, view'lar, rutinler, trigger'lar, olaylar ve **her tablonun tam satır sayısı** eski sunucuyla Locarust arasında karşılaştırılır.
- **Üzerine yazmaz:** Locarust'ta zaten var olan bir veritabanı atlanır ve raporda belirtilir.

## Rapor

Sonunda bir rapor çıkar: neyin klonlandığı, neyin uyarlandığı ve ilgilenmeniz gereken noktalar. Rapor `logs\import-<tarih>.txt` dosyasına kaydedilir.

## Bilmekte fayda var

- Locarust'ta aynı anda bir MySQL/MariaDB sunucusu çalışır. Birden çok sunucudaki veritabanları (örneğin Laragon'un MySQL 8.4 *ve* 9.4'ü) hepsi ona klonlanabilir.
- En az farklılık için eski sunucuyla aynı aileyi kullanın: XAMPP ve Wamp'ın MariaDB'si için MariaDB, Laragon'un MySQL'i için MySQL (Bileşenler → MySQL / MariaDB).
- Kopyalar için diskte boş yer gerekir; kapalı bir sunucu okunurken veri klasörünün bir kopyası da yer kaplar. Locarust başlamadan önce bunu kontrol eder.
