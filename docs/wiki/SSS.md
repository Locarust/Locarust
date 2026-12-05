# Sık sorulan sorular

**Locarust gerçekten ücretsiz mi?**
Evet. MIT lisanslı; ücretli sürümü, reklamı, hesap zorunluluğu ya da internet doğrulaması yok. [Megabre](https://www.megabre.com) sponsorluğunda geliştirilir.

**Laragon, XAMPP veya WAMP'tan farkı ne?**
Yan yana çalışan proje başına PHP sürümü; yönetici hesabıyla tek tıkla uygulamalar; veritabanını da içeren yedekler; asla öldürülmeyen veritabanları; her başlatmada yeniden üretildiği için bozulmayan ayarlar; doğrulanmış tek tık güncellemeler. Üstelik açık kaynak.

**Laragon ya da XAMPP ile yan yana çalışır mı?**
Evet, farklı portlarla: Ayarlar → Portlar (ör. web 8080, MySQL 3307, PHP 19100). Locarust başka programların süreçlerine asla dokunmaz.

**Laragon/XAMPP projelerimi taşıyabilir miyim?**
Proje klasörlerini `C:\Locarust\www` içine kopyalayın; her biri `ad.slw` olur. Veritabanlarını eski araçtan dışa aktarın (`mysqldump`) ve `mysql -u root ad < ad.sql` ile içe aktarın.

**`.slw` yerine `.test` kullanabilir miyim?**
Evet: Ayarlar → Proje adresleri → `.slw`, `.test` ya da `.local`. Varsayılan `.slw`'dir çünkü başka araçların hosts kayıtlarıyla çakışmaz. `http://localhost/<proje>/` de çalışır.

**Yönetici yetkisi gerekir mi?**
Hayır. Windows yalnızca hosts dosyasını düzenlerken ve bir kez yerel HTTPS sertifikasına güvenirken onay ister.

**Dosyalarım nerede?**
Projeler `C:\Locarust\www`, veritabanları `C:\Locarust\data`, yedekler `C:\Locarust\backups`. Güncelleme ve kaldırma bunları asla silmez.

**Projeler aynı anda farklı PHP sürümleri kullanabilir mi?**
Evet — Genel bakış → proje ayarları → PHP. Her sürüm kendi işçi havuzuyla çalışır.

**Node.js, Python veya Go destekliyor mu?**
Bileşenler'den kurulabilir ve komut satırı kısayollarıyla terminalde kullanılabilir. Node uygulamalarını site olarak çalıştırmak planlanıyor.

**Verilerim bir yere gönderiliyor mu?**
Hayır. Locarust yalnızca GitHub'a (güncellemeler, kataloglar, çeviriler) ve kurduğunuz bileşenlerin resmi indirme sitelerine bağlanır.

**Hata ya da öneriyi nereye yazarım?**
Hatalar: [Issues](https://github.com/Locarust/Locarust/issues/new). Sorular ve öneriler: [Türkçe kategori](https://github.com/Locarust/Locarust/discussions/categories/t%C3%BCrk%C3%A7e).
