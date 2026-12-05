# Sunucuya yayınlama (FTP / FTPS / SFTP)

`proje.slw` üzerinde çalışın, hostinginize **yalnızca değiştirdiğiniz dosyaları** gönderin — Git gibi, Git olmadan.

![Değişiklikler ve yayınla](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/tr/deploy.png)

## Projeyi bağlayın

Genel bakış → proje ayarları → **Sunucu → Sunucuya bağla (FTP / SFTP)**. Protokol (**SFTP** ya da **FTPS** önerilir), sunucu, port (SFTP 22, FTP 21), kullanıcı ve parola. Klasör sorulmaz: Locarust, sunucunun bu hesabı giriş yaptığında açtığı klasörde çalışır. **Kaydet ve dene** önce bağlanır, çalışırsa kaydeder. Parola Windows kullanıcınıza özel şifrelenir; SFTP sunucu anahtarı hatırlanır ve değişirse bağlanılmaz.

Paylaşımlı hostingte FTPS sertifikası çoğu zaman sunucunun kendi adına verilmiştir; sertifika hatası alırsanız *Başka bir ad için verilmiş sertifikayı kabul et* kutusunu işaretleyin.

## Değişiklikler ve yayınla

Proje satırındaki yükleme simgesi projeyi son eşitlemedeki duruma göre sunucuyla karşılaştırır:

- **Burada değişenler · yayınlanacak:** yeni ve değişmiş dosyalar (işaretli), burada silinenler (işaretsiz).
- **Sunucuda değişenler · indirilecek:** sunucuda yeni ve değişmiş dosyalar (işaretli), sunucuda silinenler (işaretsiz).
- **İki tarafta da değişmiş** dosyalar iki grupta da görünür; hangi yöne gideceğini siz seçersiniz.

**Yayınla** işaretlileri yükler, **İndir** indirir. Tıklamadan hiçbir şey taşınmaz.

## Güvenlik ağı

- Sunucudaki bir dosyanın üzerine yazılmadan önce mevcut hâli `backups\<proje>_server_<zaman>\` klasörüne indirilir.
- İndirme yerel bir dosyanın yerini alacaksa, yereldeki önce `backups\<proje>_local_<zaman>\` klasörüne kopyalanır.
- Eşitleme durumu her dosyadan sonra kaydedilir; yarıda kalan bir yayın yeniden başlatılabilir.

## .locarustignore

İlk bağlantıda proje klasörüne yazılır; buradaki dosyalar hiçbir yönde taşınmaz. Varsayılanlar: `.env`, `wp-config.php`, `configuration.php`, `LocalSettings.php`, editör klasörleri, günlükler ve önbellekler. `.git` ve `node_modules` her zaman atlanır.

## Sunucudan yeni proje

**Sunucudan al** (Yeni proje'nin yanında) siteyi tümüyle yeni bir projeye indirir. Yerel ayarları (ör. `wp-config.php` içindeki veritabanı) düzenleyin; `.locarustignore` sayesinde bunlar sunucuya gitmez.

## Veritabanı

Eşitlenmez. Bir tarafta dışa aktarıp diğer tarafta içe aktarın (phpMyAdmin, Adminer ya da terminalde `mysqldump` / `mysql`).
