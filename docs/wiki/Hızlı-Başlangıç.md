# Hızlı başlangıç

Kurulumdan çalışan bir siteye beş dakika.

## 1. Servisleri başlatın

Sağ üstteki **Başlat**'a basın. Soldaki plakalar yanar: web sunucusu, PHP, MySQL.

## 2. Proje oluşturun

**Genel bakış → Yeni proje.**

![Yeni proje](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/tr/new-project.png)

- **Tür:** *Boş PHP* ya da bir çatı: Laravel, Symfony, Drupal, CodeIgniter, CakePHP, WordPress.
- **Sürüm:** çatının sürüm hattı (Packagist / wordpress.org'dan canlı okunur).
- **PHP sürümü:** projenin çalışacağı PHP.
- **Ad:** küçük harf, rakam ve tire, ör. `magaza`.

**Oluştur**'a basın. İlerleme çubuğu indirmeyi ve her Composer adımını izler. Windows, `magaza.slw` adresini hosts dosyasına eklemek için bir kez onay isteyebilir.

## 3. Açın

Proje satırındaki ↗ simgesine tıklayın ya da `http://magaza.slw` adresine gidin (web portu 80 değilse `:port` ekleyin). Proje klasörü `C:\Locarust\www\magaza`; adres, klasör, PHP sürümü ve veritabanı bilgileri içindeki `locarust.txt` dosyasında.

## 4. Ya da hazır bir uygulama kurun

**Uygulamalar → WordPress → Kur** size yönetici hesabıyla hazır bir site verir; bilgiler bir pencerede gösterilir. Bkz. [Uygulamalar](Uygulamalar).

## 5. Sonraki adımlar

- Bu projeye farklı PHP: [Projeler → Proje başına PHP](Projeler#proje-başına-php).
- Yükleme sınırını artırma: [Yapılandırma](Yapılandırma).
- Terminalde `php`, `composer`, `mysql`: Ayarlar → Komut satırı ([Command line](Command-line)).
- `https://magaza.slw`: LR Tools → SSL sertifikaları ([Local HTTPS](Local-HTTPS)).
