# Projeler

`C:\Locarust\www` içindeki her geçerli klasör bir projedir ve kendi adresini alır. Projeyi pencereden oluşturabilir ya da bir klasörü `www` içine kopyalayabilirsiniz.

## Favoriler

Bir projenin yanındaki yıldıza basın: listede ve tepsideki Siteler menüsünde en üstte durur.

## Adlar

Küçük harf (a-z), rakam ve tire; en fazla 63 karakter, tireyle başlamaz ve bitmez: `blog`, `magaza`, `api2`.

## Adresler

| Adres | Ne sunar |
|---|---|
| `http://<proje>.slw` | Proje, kendi PHP sürümüyle. Alt alan adları da çalışır: `*.blog.slw`. |
| `https://<proje>.slw` | Aynısı, yerel HTTPS açıkken. |
| `http://localhost` | `www` klasörünün listesi (XAMPP/WAMP gibi). |
| `http://localhost/<proje>/` | Proje klasörü localhost üzerinden, varsayılan PHP sürümüyle. |

Port varsayılan değilse ekleyin (`http://blog.slw:8080`). Bilinmeyen `.slw` adresleri 404 verir.

**Site kökü:** `index.php` içeriyorsa `public` (Laravel, Symfony), `web` (Drupal) veya `webroot` (CakePHP) klasörü; yoksa proje klasörünün kendisi.

**Asla sunulmaz:** nokta ile başlayan dosyalar (`.env`, `.git`) ve `locarust.txt`.

## Proje tablosu

![Proje ayarları](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/tr/project-settings.png)

| Simge | İşlem |
|---|---|
| ↗ | Tarayıcıda aç |
| 📁 | Klasörü aç |
| 🗄 | Dosyalar + veritabanını yedekle |
| ⚙ | Proje ayarları (aşağıda) |

## Proje başına PHP

Proje ayarları → **PHP** → sürüm seçin → **Uygula**. Yalnızca bu proje değişir; servisler yeniden başlar. Başka sürümleri **Bileşenler**'den kurun. Her PHP sürümü kendi 4 FastCGI işçisiyle çalışır.

## Veritabanı

Ayar satırı projenin veritabanını (`my-shop` → `my_shop`), bağlantı bilgisini ve **Yedekle**, **Sil** (önce yedek alır) ya da **Oluştur** düğmelerini gösterir.

## Projeye özel web sunucusu ayarı

**Not Defteri'nde düzenle**, bu projenin üretilmiş nginx/Apache bloğunu `etc\sites\<proje>.<nginx|apache>.conf` olarak kopyalar ve açar. Düzenleyin, kaydedin, **Uygula**'ya basın. Bundan sonra bu proje için sizin dosyanız kullanılır. **Otomatiğe dön** onu siler.

## Projeyi silme

Proje ayarları → **Projeyi sil** → onaylamak için tekrar tıklayın. Locarust:

1. dosyaları ve veritabanını `backups\<proje>_<zaman>.zip` olarak yedekler,
2. klasörü siler,
3. *Veritabanını da sil* işaretliyse veritabanını siler,
4. hosts kaydını (tek yönetici onayı), sertifikayı ve projeye özel ayarları kaldırır.

İstediğiniz zaman **LR Tools → Yedekler** bölümünden geri yükleyebilirsiniz.

## hosts dosyası

Locarust her proje için `127.0.0.1 <proje>.slw # locarust` satırını ekler, silinen projelerinkini kaldırır; tek yönetici onayıyla. Yalnızca `# locarust` etiketli satırlara dokunur ve `hosts.locarust.bak` yedeğini tutar. Bir projede *hosts kaydı eksik* yazıyorsa **hosts dosyasını eşitle**'ye basın.
