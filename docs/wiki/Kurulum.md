# Kurulum

## Gereksinimler

- Windows 10 veya 11, 64 bit.
- Temel kurulum için yaklaşık 300 MB disk; ek sürümler ve projeleriniz için daha fazlası.
- Yönetici yetkisi gerekmez. Windows yalnızca hosts dosyası düzenlenirken ve yerel HTTPS sertifikasına bir kez güvenirken onay ister.

## Kurulum

1. `Locarust-x.y.z-setup.exe` dosyasını [son sürüm](https://github.com/Locarust/Locarust/releases/latest) sayfasından indirin.
2. Çalıştırın. **Windows SmartScreen** uyarırsa **Ek bilgi → Yine de çalıştır**'a tıklayın: kurulum henüz kod imzalı değil.
3. Varsayılan klasör olan **`C:\Locarust`**'ı değiştirmeyin. Yolda boşluk veya Türkçe karakter olmamalı (nginx ve PostgreSQL bunlarda bozulur).
4. Bitirin. Locarust açılır ve ilk seferde dilinizi sorar.

Kurulum **nginx, PHP ve MySQL 8.4** ile gelir. Apache, diğer PHP sürümleri, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python ve Go sonradan **Bileşenler** sekmesinden indirilir.

## İlk açılış

Sağ üstteki **Başlat**'a basın. Bant **Tüm servisler çalışıyor** dediğinde tarayıcıda `http://localhost` adresini açın: `www` klasörünüzün listesini görürsünüz.

![Genel bakış](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/tr/overview.png)

Başlat bir portun kullanımda olduğunu söylerse (Laragon, XAMPP, IIS, Skype…) [Sorun giderme](Sorun-Giderme) sayfasına bakın.

## Güncellemeler

Locarust açılışta ve saatte bir GitHub'ı denetler. Yeni sürüm varsa bantta **Güncelle** düğmesi çıkar: tek tıkla indirilir, SHA-256 özeti doğrulanır ve kurulur. `www`, `data`, `backups` ve `etc` klasörlerinize dokunulmaz.

## Kaldırma

Windows Ayarlar → Uygulamalar → Locarust → Kaldır. `www`, `data`, `backups` ve `etc` klasörleri yerinde kalır; projeleriniz ve veritabanlarınız yanlışlıkla silinmez. Emin olduğunuzda `C:\Locarust` klasörünü kendiniz silin.
