# Uygulamalar

**Uygulamalar** sekmesi hazır web uygulamalarını tek seferde kurar; her biri kendi projesi, veritabanı ve yönetici hesabıyla.

![Uygulamalar](https://raw.githubusercontent.com/Megabre/Locarust/main/site/img/tr/apps.png)

| Uygulama | Nedir | Yönetici hesabı | Not |
|---|---|---|---|
| **WordPress** | Web sitesi ve blog platformu | ✔ | WordPress'in kendi kurulumuyla |
| **Joomla** | Çok dilli içerik yönetim sistemi | ✔ | PHP 8.3 veya üstü ister |
| **MediaWiki** | Wikipedia'nın wiki yazılımı | ✔ | PHP 8.2 veya üstü ister |
| **phpMyAdmin** | Tarayıcıda MySQL/MariaDB | — | root olarak kendiliğinden giriş yapar; PHP 8.3 veya altı ister |
| **Adminer** | Tek dosyalık veritabanı yöneticisi | — | root olarak kendiliğinden giriş yapar |
| **CPalius** | Symfony 7.4 üzerinde kurumsal uygulama çekirdeği | ✔ | PHP 8.4+; kurulum sihirbazında tamamlanır |
| **Drupal** | Büyük siteler için esnek CMS | ✔ | PHP 8.3+; kurulum sihirbazında tamamlanır |
| **phpBB** | Klasik açık kaynak forum | ✔ | PHP 8.4'e kadar; kurulum sihirbazında tamamlanır |
| **MyBB** | Basit, ücretsiz forum | ✔ | PHP 8.4'e kadar; kurulum sihirbazında tamamlanır |

*Kurulum sihirbazı* ile kurulanlar açılır ve veritabanları oluşturulur; pencere sihirbaza girilecek değerleri (sunucu 127.0.0.1, MySQL portu, kullanıcı root, parola boş) gösterir ve sihirbazı açar.

## Uygulama kurma

1. Servisleri başlatın (veritabanlı uygulamalar MySQL'in çalışmasını ister).
2. Bir kartta **Kur**'a basın.
3. Formu doldurun:

![Kurulum formu](https://raw.githubusercontent.com/Megabre/Locarust/main/site/img/tr/app-install.png)

- **Proje adı** — klasör ve adres (`ad.slw`).
- **PHP sürümü** — *En uygun sürüm*, uygulamanın desteklediği kurulu bir sürümü seçer. Uyan yoksa hangi sürümü kurmanız gerektiği söylenir.
- **Site başlığı, Yönetici, E-posta, Parola** — 16 karakterlik bir parola üretilir; **Yeni** başka bir tane üretir. En az 12 karakter; tırnak ve ters bölü kullanılamaz.

4. **Kur.** Arşiv resmi kaynağından indirilir (ya da indirme deposundan kullanılır) ve SHA-256 ile doğrulanır; veritabanı oluşturulur; uygulamanın kendi kurulumu çalışır.

## Giriş bilgileriniz

![Bilgiler](https://raw.githubusercontent.com/Megabre/Locarust/main/site/img/tr/app-credentials.png)

Kurulum bitince bir pencere site ve yönetim adreslerini, yönetici hesabını ve veritabanı bilgilerini gösterir.

- **Kopyala** simgeleri her değeri kopyalar.
- **.txt olarak kaydet** hepsini `İndirilenler\<proje>-credentials.txt` dosyasına yazar.
- **Kapat** pencereyi kapatır.

Aynı bilgiler projedeki `locarust.txt` dosyasına da yazılır; web sunucusu bu dosyayı asla sunmaz.

## Liste nereden geliyor

Uygulama listesi depodaki [`apps.json`](https://github.com/Megabre/Locarust/blob/main/apps.json) dosyasıdır: ad, sürüm, resmi indirme adresi, SHA-256 ve kurulum türü. **Kataloğu yenile** en güncel listeyi GitHub'dan alır.

## Uygulamalar ve Hızlı uygulama farkı

- **Uygulamalar** yönetici hesabıyla bitmiş uygulamalar kurar.
- **Hızlı uygulama** (Genel bakış → Yeni proje) Composer ile çatı iskeletleri (Laravel, Symfony, Drupal, CodeIgniter, CakePHP) ve WordPress kurar; sürümü siz seçersiniz. Bkz. [Projeler](Projeler).
