#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup;
mod core;
mod mysql;
mod update;
mod win;

use crate::core::*;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

fn main() -> eframe::Result {
    // Yükseltilmiş yardımcı mod: yalnızca hosts kayıtlarını düzenler ve çıkar.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--hosts") {
        std::process::exit(if hosts_helper(&args[1..]).is_ok() { 0 } else { 1 });
    }
    if !win::single_instance(&home()) {
        win::message_box("Locarust zaten açık.");
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([720.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native("Locarust", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

type Task = Receiver<Result<String, String>>;

struct App {
    home: PathBuf,
    settings: Settings,
    nginx_versions: Vec<String>,
    php_versions: Vec<String>,
    mysql_versions: Vec<String>,
    stack: Option<Stack>,
    /// Servisler arka planda başlatılıyor (ilk MySQL kurulumu saniyeler sürer).
    starting: Option<Receiver<Result<Stack, String>>>,
    /// hosts, yedek, geri yükleme gibi uzun iş; aynı anda bir tane.
    task: Option<Task>,
    projects: Vec<(String, bool)>,
    backups: Vec<String>,
    new_name: String,
    new_with_db: bool,
    message: String,
    run_at_logon: bool,
    /// hosts'ta klasörü artık olmayan projelere ait kayıt var.
    stale_hosts: bool,
    /// Yayımlanmış yeni sürüm (varsa) ve arka plan denetimi.
    update: Option<update::Release>,
    update_check: Option<Receiver<Result<Option<update::Release>, String>>>,
    /// Güncelleme indiriliyor; bitince kurulum başlatılıp program kapanır.
    update_download: Option<Receiver<Result<PathBuf, String>>>,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let home = home();
        let mut app = App {
            settings: Settings::load(&home),
            nginx_versions: Vec::new(),
            php_versions: Vec::new(),
            mysql_versions: Vec::new(),
            stack: None,
            starting: None,
            task: None,
            projects: Vec::new(),
            backups: Vec::new(),
            new_name: String::new(),
            new_with_db: true,
            message: String::new(),
            run_at_logon: run_at_logon(),
            stale_hosts: false,
            update: None,
            update_check: None,
            update_download: None,
            home,
        };
        app.refresh();
        app.check_update(ctx);
        if app.settings.autostart {
            app.start(ctx);
        }
        app
    }

    fn refresh(&mut self) {
        self.nginx_versions = versions(&self.home, "nginx");
        self.php_versions = versions(&self.home, "php");
        self.mysql_versions = versions(&self.home, "mysql");
        self.backups = backup::list(&self.home);
        self.projects = projects(&self.home)
            .into_iter()
            .map(|p| {
                let registered = host_registered(&p);
                (p, registered)
            })
            .collect();
        let names: Vec<&String> = self.projects.iter().map(|(p, _)| p).collect();
        self.stale_hosts = tagged_hosts().iter().any(|t| !names.contains(&t));
    }

    fn start(&mut self, ctx: &egui::Context) {
        self.stack = None; // önce eskisi düzgünce kapanır (portlar boşalsın)
        let (tx, rx) = channel();
        self.starting = Some(rx);
        self.message = "Servisler başlatılıyor…".into();
        let (home, settings, ctx) = (self.home.clone(), self.settings.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Stack::start(&home, &settings));
            ctx.request_repaint();
        });
    }

    fn busy(&self) -> bool {
        self.task.is_some() || self.starting.is_some()
    }

    fn run_task(&mut self, ctx: &egui::Context, job: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let (tx, rx) = channel();
        self.task = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn db(&self) -> Option<mysql::Db> {
        self.stack.as_ref().and_then(|s| s.db.clone())
    }

    fn create(&mut self, ctx: &egui::Context) {
        let name = self.new_name.trim().to_string();
        let with_db = self.new_with_db && !self.settings.mysql.is_empty();
        let (db, home) = (self.db(), self.home.clone());
        if with_db && db.is_none() {
            self.message = "Veritabanlı proje için önce servisleri başlatın.".into();
            return;
        }
        if let Err(e) = create_php_project(&self.home, &name, &self.settings, with_db) {
            self.message = e;
            return;
        }
        self.new_name.clear();
        if let Some(Err(e)) = self.stack.as_ref().map(Stack::reload) {
            self.message = e;
        }
        self.refresh();
        self.message = format!("{name} oluşturuluyor…");
        self.run_task(ctx, move || {
            if let (true, Some(db)) = (with_db, db) {
                db.create(&mysql::db_name(&name))?;
            }
            sync_hosts(&home)?;
            Ok(format!("{name} oluşturuldu."))
        });
    }

    fn version_picker(ui: &mut egui::Ui, label: &str, all: &[String], selected: &mut String, optional: bool) {
        ui.label(label);
        let shown = if selected.is_empty() { "Kapalı" } else { selected.as_str() };
        egui::ComboBox::from_id_salt(label)
            .width(320.0)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if optional {
                    ui.selectable_value(selected, String::new(), "Kapalı");
                }
                for v in all {
                    ui.selectable_value(selected, v.clone(), v);
                }
            });
        ui.end_row();
    }

    fn open_folder(&mut self, dir: PathBuf) {
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = std::process::Command::new("explorer").arg(dir).spawn() {
            self.message = e.to_string();
        }
    }

    fn check_update(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        self.update_check = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::check());
            ctx.request_repaint();
        });
    }

    /// Güncelleme indirildiyse servisleri düzgünce durdurur, kurulumu başlatır ve kapanır.
    fn poll_update(&mut self, ctx: &egui::Context) {
        if let Some(Ok(result)) = self.update_check.as_ref().map(Receiver::try_recv) {
            self.update_check = None;
            match result {
                Ok(found) => {
                    if found.is_none() && self.message.starts_with("Güncellemeler denetleniyor") {
                        self.message = format!("Locarust güncel (v{}).", update::CURRENT);
                    }
                    self.update = found;
                }
                Err(e) => self.message = e,
            }
        }
        if let Some(Ok(result)) = self.update_download.as_ref().map(Receiver::try_recv) {
            self.update_download = None;
            match result.and_then(|setup| {
                self.stack = None; // veritabanı düzgün kapansın
                update::install(&setup)
            }) {
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => self.message = e,
            }
        }
    }

    fn update_banner(&mut self, ui: &mut egui::Ui) {
        let Some(release) = self.update.clone() else { return };
        egui::Frame::group(ui.style()).fill(egui::Color32::from_rgb(225, 240, 255)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(20, 60, 140),
                    format!("Yeni sürüm hazır: v{} (kurulu: v{})", release.version, update::CURRENT),
                );
                if self.update_download.is_some() {
                    ui.spinner();
                    ui.label("İndiriliyor ve doğrulanıyor…");
                } else if ui.button("Şimdi güncelle").on_hover_text("Servisler durdurulur, güncelleme kurulur ve Locarust yeniden açılır").clicked() {
                    let (tx, rx) = channel();
                    self.update_download = Some(rx);
                    let (ctx, release) = (ui.ctx().clone(), release.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(update::download(&release));
                        ctx.request_repaint();
                    });
                }
                ui.hyperlink_to("Neler yeni?", &release.page);
            });
        });
    }

    /// Arka plan işlerinin sonuçlarını alır ve çöken servisleri yeniden başlatır.
    fn poll(&mut self) {
        if let Some(Ok(result)) = self.starting.as_ref().map(Receiver::try_recv) {
            self.starting = None;
            match result {
                Ok(stack) => {
                    self.stack = Some(stack);
                    self.message = "Servisler çalışıyor.".into();
                }
                Err(e) => self.message = e,
            }
        }
        if let Some(Ok(result)) = self.task.as_ref().map(Receiver::try_recv) {
            self.task = None;
            self.message = result.unwrap_or_else(|e| e);
            self.refresh();
            // Geri yüklenen proje gibi yeni klasörler hemen siteye dönüşsün.
            if let Some(Err(e)) = self.stack.as_ref().map(Stack::reload) {
                self.message = e;
            }
        }
        if let Some(stack) = &mut self.stack {
            match stack.watch() {
                Ok(revived) if !revived.is_empty() => {
                    self.message = format!("{} çöktü ve otomatik olarak yeniden başlatıldı.", revived.join(", "));
                }
                Ok(_) => {}
                Err(e) => {
                    self.stack = None;
                    self.message = e;
                }
            }
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        // Veritabanı düzgün kapansın diye Stack burada açıkça düşürülür.
        self.stack = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.poll_update(&ctx);
        ctx.request_repaint_after(Duration::from_secs(1));

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Locarust");
                ui.weak(format!("v{}", update::CURRENT));
                if self.update.is_none() && self.update_check.is_none() && ui.small_button("Güncellemeleri denetle").clicked() {
                    self.message = "Güncellemeler denetleniyor…".into();
                    self.check_update(&ctx);
                }
            });
            self.update_banner(ui);
            let before = self.settings.clone();
            ui.add_enabled_ui(self.starting.is_none(), |ui| {
                egui::Grid::new("settings").num_columns(2).show(ui, |ui| {
                    Self::version_picker(ui, "Nginx", &self.nginx_versions, &mut self.settings.nginx, false);
                    Self::version_picker(ui, "PHP", &self.php_versions, &mut self.settings.php, false);
                    Self::version_picker(ui, "MySQL / MariaDB", &self.mysql_versions, &mut self.settings.mysql, true);
                    ui.label("Web portu");
                    ui.add(egui::DragValue::new(&mut self.settings.port).range(1..=65535));
                    ui.end_row();
                    ui.label("Veritabanı portu");
                    ui.add(egui::DragValue::new(&mut self.settings.db_port).range(1..=65535));
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut self.settings.autostart, "Locarust açılınca servisleri başlat");
                    ui.end_row();
                    ui.label("");
                    if ui.checkbox(&mut self.run_at_logon, "Windows açılınca Locarust'ı başlat").changed() {
                        if let Err(e) = set_run_at_logon(self.run_at_logon) {
                            self.message = e;
                        }
                        self.run_at_logon = run_at_logon();
                    }
                    ui.end_row();
                });
            });
            if before != self.settings {
                if let Err(e) = self.settings.save(&self.home) {
                    self.message = e;
                }
                // Çalışırken sürüm değişirse yeni sürümle yeniden başlat.
                let s = &self.settings;
                let versions_changed = before.nginx != s.nginx || before.php != s.php || before.mysql != s.mysql;
                if versions_changed && self.stack.is_some() {
                    self.start(&ctx);
                }
            }

            ui.horizontal(|ui| {
                if self.starting.is_some() {
                    ui.spinner();
                    ui.label("Başlatılıyor…");
                } else if self.stack.is_none() {
                    if ui.button("▶ Başlat").clicked() {
                        self.start(&ctx);
                    }
                    ui.label("Durdu");
                } else {
                    if ui.button("■ Durdur").clicked() {
                        self.stack = None;
                        self.message = "Servisler durduruldu.".into();
                    }
                    ui.colored_label(egui::Color32::from_rgb(40, 160, 70), "Çalışıyor");
                    if ui.button("Yeniden başlat").clicked() {
                        self.start(&ctx);
                    }
                }
                if ui.button("Yenile").clicked() {
                    self.refresh();
                }
                if ui.button("www").clicked() {
                    self.open_folder(self.home.join("www"));
                }
                if ui.button("Loglar").clicked() {
                    self.open_folder(self.home.join("logs"));
                }
            });

            ui.horizontal(|ui| {
                let db = self.db();
                let can = db.is_some() && !self.busy();
                if ui.add_enabled(can, egui::Button::new("Tüm veritabanlarını yedekle")).clicked() {
                    if let Some(db) = db {
                        let home = self.home.clone();
                        self.message = "Veritabanları yedekleniyor…".into();
                        self.run_task(&ctx, move || {
                            let out = backup::backup_databases(&home, &db)?;
                            Ok(format!("Yedek alındı: {}", out.display()))
                        });
                    }
                }
                if ui.button("Yedekler klasörü").clicked() {
                    self.open_folder(backup::backups_dir(&self.home));
                }
                if self.task.is_some() {
                    ui.spinner();
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Yeni PHP projesi:");
                let edit = ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("proje-adi"));
                ui.label(format!(".{TLD}"));
                if !self.settings.mysql.is_empty() {
                    ui.checkbox(&mut self.new_with_db, "Veritabanı");
                }
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let free = !self.busy();
                if (ui.add_enabled(free, egui::Button::new("Oluştur")).clicked() || enter) && free {
                    self.create(&ctx);
                }
            });

            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            ui.separator();

            let mut add_host = None;
            let mut backup_of = None;
            let mut restore = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.projects.is_empty() {
                    ui.weak("Henüz proje yok. www klasöründeki her klasör burada görünür.");
                }
                let free = !self.busy();
                for (name, registered) in &self.projects {
                    ui.horizontal(|ui| {
                        let url = self.settings.url(name);
                        ui.hyperlink_to(&url, &url);
                        if ui.button("Klasör").clicked() {
                            let dir = self.home.join("www").join(name);
                            if let Err(e) = std::process::Command::new("explorer").arg(dir).spawn() {
                                self.message = e.to_string();
                            }
                        }
                        if ui.add_enabled(free, egui::Button::new("Yedekle"))
                            .on_hover_text("Proje dosyaları + aynı adlı veritabanı (servisler çalışıyorsa) tek zip")
                            .clicked()
                        {
                            backup_of = Some(name.clone());
                        }
                        if !registered {
                            ui.colored_label(egui::Color32::from_rgb(200, 120, 0), "hosts kaydı yok");
                            add_host = Some(());
                        }
                    });
                }

                ui.add_space(8.0);
                egui::CollapsingHeader::new(format!("Yedekler ({})", self.backups.len())).show(ui, |ui| {
                    if self.backups.is_empty() {
                        ui.weak("Henüz yedek yok.");
                    }
                    for zip in &self.backups {
                        ui.horizontal(|ui| {
                            ui.label(zip);
                            if ui.add_enabled(free, egui::Button::new("Geri yükle"))
                                .on_hover_text("Var olan proje veya veritabanının üzerine asla yazmaz")
                                .clicked()
                            {
                                restore = Some(zip.clone());
                            }
                        });
                    }
                });
            });

            if add_host.is_some() || self.stale_hosts {
                ui.separator();
                if ui.add_enabled(!self.busy(), egui::Button::new("hosts dosyasını eşitle"))
                    .on_hover_text("Eksik kayıtları ekler, silinmiş projelerin kayıtlarını kaldırır (tek yönetici onayı)")
                    .clicked()
                {
                    let home = self.home.clone();
                    self.run_task(&ctx, move || {
                        sync_hosts(&home).map(|_| "hosts dosyası eşitlendi.".to_string())
                    });
                }
            }
            if let Some(name) = backup_of {
                let (home, db) = (self.home.clone(), self.db());
                self.message = format!("{name} yedekleniyor…");
                self.run_task(&ctx, move || {
                    let out = backup::backup_project(&home, &name, db.as_ref())?;
                    let note = if db.is_none() { " (servisler kapalı olduğu için veritabanı dahil edilmedi)" } else { "" };
                    Ok(format!("Yedek alındı: {}{note}", out.display()))
                });
            }
            if let Some(zip) = restore {
                let (home, db) = (self.home.clone(), self.db());
                self.message = format!("{zip} geri yükleniyor…");
                self.run_task(&ctx, move || backup::restore(&home, &zip, db.as_ref()));
            }
        });
    }
}
