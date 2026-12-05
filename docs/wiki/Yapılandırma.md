# Yapılandırma

**Yapılandırma** sekmesi PHP, MySQL/MariaDB (root parolası dahil), nginx, Apache, PostgreSQL, Redis, Memcached ve Mailpit'in günlük ayarlarını dosya açmadan düzenler.

![Yapılandırma](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/tr/config-php.png)

## Formu kullanma

1. Sağ üstten **PHP**, **MySQL**, **Nginx** veya **Apache**'yi seçin. PHP ayarları sürüm başınadır: aşağıdan sürümü seçin.
2. Bir alanı değiştirin. Her alan ne işe yaradığını ve varsayılanını gösterir.
3. Formda olmayan her şeyi **Ek ayarlar** alanına, dosyanın kendisine yazar gibi yazın.
4. **Kaydet ve uygula.** Çalışan servisler yeni değerlerle yeniden başlar.

Değerlerde yalnızca harf, rakam ve `. _ : / + -` kullanılabilir.

## Alanlar

| Bölüm | Alan | Varsayılan | Anlamı |
|---|---|---|---|
| PHP | `memory_limit` | 512M | Bir betiğin kullanabileceği bellek |
| PHP | `max_execution_time` | 300 | Bir betiğin çalışabileceği saniye |
| PHP | `max_input_time` | 60 | POST/GET verisini işleme süresi |
| PHP | `max_input_vars` | 3000 | Formdaki en fazla alan sayısı |
| PHP | `post_max_size` | 128M | En büyük POST verisi |
| PHP | `upload_max_filesize` | 128M | En büyük yüklenen dosya |
| PHP | `date.timezone` | UTC | Varsayılan saat dilimi (ör. Europe/Istanbul) |
| PHP | `display_errors` | On | Hataları sayfada göster |
| MySQL | `max_connections` | 151 | Aynı anda bağlantı sayısı |
| MySQL | `innodb_buffer_pool_size` | 256M | InnoDB önbelleği — MySQL'in en önemli ayarı |
| MySQL | `max_allowed_packet` | 256M | En büyük sorgu/satır (büyük içe aktarmada artırın) |
| MySQL | `wait_timeout` | 28800 | Boştaki bağlantının açık kaldığı saniye |
| Nginx | `client_max_body_size` | 128m | En büyük istek gövdesi (yüklemeler) |
| Nginx | `fastcgi_read_timeout` | 300 | nginx'in PHP'yi beklediği saniye |
| Nginx | `keepalive_timeout` | 65 | Boştaki tarayıcı bağlantısı |
| Nginx | `gzip` | on | Metin yanıtlarını sıkıştır |
| Apache | `Timeout` | 300 | Apache'nin istek/PHP beklediği saniye |
| Apache | `KeepAliveTimeout` | 5 | Boştaki tarayıcı bağlantısı |
| Apache | `LimitRequestBody` | 0 | Bayt cinsinden en büyük istek (0 = sınırsız) |

**Yükleme sınırı:** PHP'de `upload_max_filesize` ile `post_max_size`'ı ve nginx'te `client_max_body_size`'ı birlikte artırın.

## Üretilen dosyalar ve sizin dosyalarınız

Locarust şunları her başlatmada yeniden yazar; elle yapılan değişiklikler kaybolur:

| Üretilen — düzenlemeyin | Değişikliklerinizi buraya yazın |
|---|---|
| `etc\php\<sürüm>.ini` | bu form ya da `etc\php\custom.ini` (tüm PHP sürümleri) |
| `etc\mysql\my.ini` | bu form ya da `etc\mysql\custom.ini` |
| `etc\nginx\nginx.conf` | bu form, `etc\nginx\custom.conf` ya da `etc\sites\<proje>.nginx.conf` |
| `etc\apache\httpd.conf` | bu form, `etc\apache\custom.conf` ya da `etc\sites\<proje>.apache.conf` |

Üretilen dosyanın içindeki sıra: temel ayarlar → form değerleri → ek ayarlar → sizin `custom.*` dosyanız. **Son söz her zaman sizin dosyanızındır.**

**Kendi ayar dosyalarınız** düğmeleri bu dosyaları Not Defteri'nde (hosts dosyasını yönetici olarak) ve projeye özel ayarlar klasörünü açar. Düzenledikten sonra **Uygula**'ya basın.

nginx veya Apache bir satırı reddederse hata mesajı o satırı gösterir; düzeltip tekrar Uygula'ya basın.
