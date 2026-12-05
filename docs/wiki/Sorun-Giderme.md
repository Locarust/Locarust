# Sorun giderme

Önce günlüklere bakın: **LR Tools → Günlükler** her dosyanın sonunu canlı gösterir (`C:\Locarust\logs`).

![Günlükler](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/tr/logs.png)

| Günlük | Yazan |
|---|---|
| `nginx-error.log`, `nginx-access.log` | nginx |
| `apache-error.log`, `apache-access.log` | Apache |
| `php-error.log` | PHP |
| `mysql-error.log` | MySQL / MariaDB |
| `postgresql.log`, `redis.log`, `memcached.log`, `mailpit.log` | Diğer servisler |
| `quickapp.log` | Yeni proje / Uygulamalar kurulumları (Composer çıktısı) |
| `cron.log` | Zamanlanmış görevler |

## "Port başka bir program tarafından kullanılıyor"

![Port doktoru](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/tr/port-doctor.png)

O portta başka bir web sunucusu ya da veritabanı çalışıyor: Laragon, XAMPP, WAMP, IIS, Skype, başka bir Locarust. Hata mesajı programın adını ve PID'sini söyler. **LR Tools → Port doktoru → Portları denetle** her portu kimin tuttuğunu gösterir; **Önerilen portları kullan** boş portları tek tıkla kaydeder.

## Bir servis sürekli çöküyor

Çöken servis kendiliğinden yeniden başlar. Bir dakikada üç kez çökerse Locarust onu durdurur ve size söyler; böylece asıl hata gizlenmez. Günlüğünü okuyun. En sık neden *Ek ayarlar*'a ya da bir `custom.*` dosyasına eklenen bir satırdır — kaldırıp yeniden başlatın.

## nginx / Apache "ayar hatası"

Mesaj hatalı satırı gösterir. Satır *Ek ayarlar*'da, `etc\nginx\custom.conf`, `etc\apache\custom.conf` ya da `etc\sites\<proje>.*.conf` içindedir. Düzeltin ve **Uygula**'ya basın.

Yalnızca Apache: *"Visual C++ 2015-2026 x64 yeniden dağıtılabilir paketi eksik olabilir"* — Microsoft'tan güncel *Microsoft Visual C++ Redistributable (x64)* paketini kurun.

## PHP başlar başlamaz kapanıyor

`php-error.log`'a bakın. Genellikle o PHP sürümünde olmayan bir eklenti ya da hatalı bir ini satırıdır. Her Locarust kurulumu kendi opcache kimliğini kullanır; aynı PHP'yi çalıştıran başka bir Locarust ya da Laragon artık onu çökertmez.

## MySQL açılmıyor

`mysql-error.log`'un sonunu okuyun. Sık nedenler: port dolu; `etc\mysql\custom.ini` içinde hatalı satır; disk dolu. "Düzeltmek" için `data\` içindeki dosyaları asla silmeyin — önce klasörün bir kopyasını alın ve [Türkçe kategoride](https://github.com/Locarust/Locarust/discussions/categories/t%C3%BCrk%C3%A7e) sorun.

## `proje.slw` açılmıyor

1. Projede *hosts kaydı eksik* mi yazıyor? **hosts dosyasını eşitle**'ye basın ve yönetici onayını kabul edin. Bazı antivirüs programları hosts değişikliğini engeller — Locarust'a izin verin.
2. 80 dışında bir port mu kullanıyorsunuz? Ekleyin: `http://proje.slw:8080`.
3. Tarayıcı arama sayfası mı açıyor? Adresi `http://` ile tam yazın.

## Yeni proje / uygulama kurulumu başarısız

`quickapp.log`'u okuyun. Tipik nedenler: internet yok, çatı sürümü daha yeni bir PHP istiyor (formda başka PHP seçin) ya da Composer Packagist'e ulaşamadı.

## SmartScreen kurulumu engelliyor

Kurulum henüz kod imzalı değil. **Ek bilgi → Yine de çalıştır**'a tıklayın.

## Hâlâ çözemediniz mi?

[Türkçe kategoride](https://github.com/Locarust/Locarust/discussions/categories/t%C3%BCrk%C3%A7e) sorun: Locarust sürümünüzü, ilgili servis ve sürümünü ve ilgili günlüğün son satırlarını ekleyin.
