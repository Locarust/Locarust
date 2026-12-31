# Locarust

**Windows için ücretsiz yerel PHP geliştirme ortamı.** Laragon, XAMPP ve WampServer'a açık kaynak bir alternatif: lisans ücreti, reklam ve aktivasyon yok.

**[⬇ İndir](https://github.com/Locarust/Locarust/releases/latest)** · [Web sitesi](https://locarust.github.io/tr.html) · [Wiki](https://github.com/Locarust/Locarust/wiki/Ana-Sayfa) · [Tartışmalar](https://github.com/Locarust/Locarust/discussions/categories/t%C3%BCrk%C3%A7e) · [English](README.md)

![Locarust: nginx, PHP ve MySQL çalışıyor, iki proje](site/img/tr/overview.png)

## Neden Locarust?

- **Dakikalar içinde hazır.** Kurulum dosyasını çalıştırın, yönetici yetkisi gerekmez. nginx, PHP ve MySQL içinde gelir.
- **Risksiz taşınma.** Laragon, XAMPP ya da WampServer'daki projeler ve veritabanları taşınmaz, kopyalanır. Eski kurulumunuz çalışmaya devam eder.
- **Her klasör bir site.** `www\shop` klasörü `http://shop.slw` adresinde açılır; isterseniz yerel HTTPS ile.
- **Proje başına PHP sürümü**, hepsi yan yana.
- **Tek tıkla uygulama ve çatı:** WordPress, Laravel, Symfony, Drupal, Joomla ve daha fazlası.
- **Gerektikçe ekleyin:** Apache, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python ve Go; resmî kaynağından indirilir ve doğrulanır.
- **Güvenli.** MySQL her zaman düzgün kapatılır, yedekte dosyalar ve veritabanı birlikte durur, kendi ayar dosyalarınızın üzerine yazılmaz.
- **Canlı sunucuya hazır:** uyumluluk ve Linux kontrolleri, hosting paketi, FTP/SFTP ile yayınlama.

## Ekran görüntüleri

| Eski kurulumdan içe aktarma | Tek tıkla uygulamalar |
|---|---|
| ![İçe aktar](site/img/tr/import.png) | ![Uygulamalar](site/img/tr/apps.png) |
| **Bileşenler** | **Proje ayarları** |
| ![Bileşenler](site/img/tr/components.png) | ![Proje ayarları](site/img/tr/project-settings.png) |

## Başlayın

1. [Releases](https://github.com/Locarust/Locarust/releases/latest) sayfasından `Locarust-x.y.z-setup.exe` dosyasını indirip çalıştırın.
2. **Başlat**'a basın.
3. Proje oluşturun ya da `www` içine bir klasör koyun.

Ayrıntılar: [Hızlı başlangıç](https://github.com/Locarust/Locarust/wiki/H%C4%B1zl%C4%B1-Ba%C5%9Flang%C4%B1%C3%A7) · [Kılavuz](docs/GUIDE.md) (İngilizce)

## Katkı

Hata bildirimi, fikir ve pull request'lere açığız. Kod için [AGENTS.md](AGENTS.md), yeni dil için [lang/README.md](lang/README.md).

Locarust işinize yarıyorsa bir ⭐ vermeniz bizi çok mutlu eder.

## Kod imzalama ve gizlilik

Ücretsiz kod imzası [SignPath.io](https://about.signpath.io), sertifika [SignPath Foundation](https://signpath.org) tarafından sağlanır. Yalnızca bu depodan GitHub Actions ile derlenen sürümler imzalanır. Locarust kişisel veri toplamaz. Ayrıntılar: [kod imzalama ve gizlilik politikası](README.md#code-signing-policy) (İngilizce).

## Lisans

[MIT](LICENSE) © Ali Çömez ([slaweally](https://comez.dev)). Sponsor: [Megabre](https://www.megabre.com).

Paketle gelen nginx (BSD-2), PHP (PHP License), MySQL (GPLv2) ve 7-Zip (LGPL) kendi lisanslarıyla dağıtılır.
