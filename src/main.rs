#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup;
mod catalog;
mod core;
mod mysql;
mod quickapp;
mod services;
mod ssl;
mod update;
mod win;

use crate::core::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

type Res<T> = Result<T, String>;

struct Inner {
    settings: Settings,
    stack: Option<Stack>,
    starting: bool,
    update: Option<update::Release>,
}

struct AppState {
    home: PathBuf,
    inner: Mutex<Inner>,
    /// Yedek, geri yükleme, proje oluşturma gibi uzun işlerden yalnızca biri aynı anda.
    busy: AtomicBool,
}

impl AppState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // Bir iş parçacığı panik yaptıysa bile durum okunabilir kalsın.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn db(&self) -> Option<mysql::Db> {
        self.lock().stack.as_ref().and_then(|s| s.db.clone())
    }
}

/// Uzun işi arayüzü dondurmadan ayrı iş parçacığında çalıştırır.
async fn blocking<T: Send + 'static>(
    app: &AppHandle,
    job: impl FnOnce(&AppState) -> Res<T> + Send + 'static,
) -> Res<T> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || job(&app.state::<AppState>()))
        .await
        .map_err(|e| e.to_string())?
}

/// `blocking` gibi, ama aynı anda tek uzun iş: ikinci tıklama reddedilir.
async fn exclusive<T: Send + 'static>(
    app: &AppHandle,
    job: impl FnOnce(&AppState) -> Res<T> + Send + 'static,
) -> Res<T> {
    let state = app.state::<AppState>();
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("Başka bir işlem sürüyor; bitmesini bekleyin.".into());
    }
    let result = blocking(app, job).await;
    state.busy.store(false, Ordering::SeqCst);
    result
}

fn notice(app: &AppHandle, text: impl Into<String>) {
    let _ = app.emit("notice", text.into());
}

/// Durum değişti: arayüz yenilensin, tepsi menüsü yeniden kurulsun.
fn changed(app: &AppHandle) {
    let _ = app.emit("changed", ());
    if let Err(e) = refresh_tray(app) {
        notice(app, format!("Tepsi menüsü güncellenemedi: {e}"));
    }
}

// ---------- servisler ----------

#[tauri::command]
fn services(state: tauri::State<'_, AppState>) -> Value {
    let mut inner = state.lock();
    let s = inner.settings.clone();
    let phase = if inner.starting {
        "starting"
    } else if inner.stack.is_some() {
        "running"
    } else {
        "stopped"
    };
    let health = inner.stack.as_mut().map(Stack::health).unwrap_or_default();
    let paused: Vec<String> = inner.stack.as_ref().map(|st| st.paused().to_vec()).unwrap_or_default();
    drop(inner);
    let ok = |name: &str| health.iter().any(|(n, alive)| *n == name && *alive);
    let pools = s.php_pools(&state.home).len();
    let apache = s.web == "apache";
    let (web_name, web_version) = if apache { ("Apache", &s.apache) } else { ("nginx", &s.nginx) };
    let mut items = vec![
        json!({ "name": web_name, "role": "Web sunucusu", "version": short_version(web_version), "port": s.port.to_string(), "ok": ok(web_name) }),
        json!({
            "name": "PHP",
            "role": if pools > 1 { format!("{pools} sürüm × {PHP_WORKERS} işçi") } else { format!("FastCGI × {PHP_WORKERS}") },
            "version": short_version(&s.php),
            "port": format!("{PHP_BASE_PORT}–{}", PHP_BASE_PORT + pools as u16 * PHP_WORKERS - 1),
            "ok": ok("PHP"),
        }),
    ];
    let optional = [
        ("MySQL", "Veritabanı", &s.mysql, s.db_port.to_string()),
        ("PostgreSQL", "Veritabanı", &s.postgresql, s.pg_port.to_string()),
        ("Redis", "Önbellek", &s.redis, s.redis_port.to_string()),
        ("Memcached", "Önbellek", &s.memcached, s.memcached_port.to_string()),
        ("Mailpit", "Posta yakalayıcı", &s.mailpit, format!("{} · smtp {}", s.mail_port, s.smtp_port)),
    ];
    for (name, role, version, port) in optional {
        if !version.is_empty() {
            let name = if name == "MySQL" && version.starts_with("mariadb") { "MariaDB" } else { name };
            let alive = ok(if name == "MariaDB" { "MySQL" } else { name });
            items.push(json!({ "name": name, "role": role, "version": short_version(version), "port": port, "ok": alive }));
        }
    }
    // Her plakaya: Locarust'taki servis adı (id), kullanıcı durdurdu mu, tek başına durdurulabilir mi.
    for item in &mut items {
        let name = item["name"].as_str().unwrap_or_default();
        let id = if name == "MariaDB" { "MySQL" } else { name }.to_string();
        item["paused"] = paused.contains(&id).into();
        item["stoppable"] = (!matches!(id.as_str(), "nginx" | "Apache" | "PHP")).into();
        item["id"] = id.into();
    }
    let memory: u64 = win::processes_under(&state.home.join("bin")).iter().map(|(pid, _)| win::working_set(*pid)).sum();
    json!({ "phase": phase, "items": items, "memory": memory })
}

/// "php-8.5.10-nts-Win32-vs17-x64" -> "8.5.10"
fn short_version(folder: &str) -> String {
    folder
        .split('-')
        .find(|p| p.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(folder)
        .to_string()
}

#[tauri::command]
async fn start(app: AppHandle) -> Res<()> {
    let settings = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        if inner.starting || inner.stack.is_some() {
            return Ok(());
        }
        inner.starting = true;
        inner.settings.clone()
    };
    changed(&app);
    let result = blocking(&app, move |state| Stack::start(&state.home, &settings)).await;
    let state = app.state::<AppState>();
    let mut inner = state.lock();
    inner.starting = false;
    let started = result.map(|stack| inner.stack = Some(stack));
    drop(inner);
    changed(&app);
    started
}

/// Servisleri düzgünce durdurur (MySQL'in kapanması birkaç saniye sürebilir).
#[tauri::command]
async fn stop(app: AppHandle) -> Res<()> {
    let stack = app.state::<AppState>().lock().stack.take();
    blocking(&app, move |_| {
        drop(stack);
        Ok(())
    })
    .await?;
    changed(&app);
    Ok(())
}

#[tauri::command]
async fn restart(app: AppHandle) -> Res<()> {
    stop(app.clone()).await?;
    start(app).await
}

/// Tek servis: "restart" (durdurulmuşsa başlatır), "stop", "start".
#[tauri::command]
async fn service_action(app: AppHandle, name: String, action: String) -> Res<String> {
    let label = name.clone();
    let result = blocking(&app, move |state| {
        let mut inner = state.lock();
        let stack = inner.stack.as_mut().ok_or("Servisler çalışmıyor; önce üstteki düğmeyle başlatın.")?;
        match action.as_str() {
            "stop" => stack.stop_service(&name),
            "restart" | "start" => stack.restart_service(&name),
            _ => Err("Bilinmeyen işlem.".into()),
        }
        .map(|_| action)
    })
    .await;
    changed(&app);
    let action = result?;
    Ok(match action.as_str() {
        "stop" => format!("{label} durduruldu."),
        "start" => format!("{label} başlatıldı."),
        _ => format!("{label} yeniden başlatıldı."),
    })
}

// ---------- genel görünüm ----------

#[tauri::command]
async fn overview(app: AppHandle) -> Res<Value> {
    blocking(&app, |state| {
        let home = &state.home;
        let (s, update) = {
            let inner = state.lock();
            (inner.settings.clone(), inner.update.clone())
        };
        let names = projects(home);
        let tagged = tagged_hosts();
        let list: Vec<Value> = names
            .iter()
            .map(|name| {
                let dir = home.join("www").join(name);
                json!({
                    "name": name,
                    "url": s.url(name),
                    "stack": detect_stack(&dir),
                    "php": short_version(s.php_for(name)),
                    "phpFolder": s.php_for(name),
                    "size": dir_size(&dir),
                    "hosts": host_registered(name),
                    "customConf": site_override(home, name, &s.web).is_file(),
                })
            })
            .collect();
        let www: u64 = list.iter().filter_map(|p| p["size"].as_u64()).sum();
        Ok(json!({
            "version": update::CURRENT,
            "projects": list,
            "disk": {
                "projects": www,
                "databases": dir_size(&home.join("data")),
                "backups": dir_size(&backup::backups_dir(home)),
            },
            "backups": backup::list(home),
            "staleHosts": tagged.iter().any(|t| !names.contains(t)),
            "settings": s.to_json(),
            "versions": {
                "nginx": versions(home, "nginx"),
                "php": versions(home, "php"),
                "mysql": versions(home, "mysql"),
            },
            "runAtLogon": run_at_logon(),
            "onPath": services::on_user_path(home),
            "ssl": s.ssl,
            "httpsPort": s.https_port,
            "caTrusted": ssl::ca_trusted(),
            "profiles": s.profiles.keys().collect::<Vec<_>>(),
            "web": s.web,
            "mailPort": s.mail_port,
            "update": update.map(|r| json!({ "version": r.version, "page": r.page })),
        }))
    })
    .await
}

/// Arayüzden gelen ayarları uygular: yalnızca bilinen anahtarlar, yalnızca kurulu sürümler.
/// Sürüm veya port değiştiyse ve servisler çalışıyorsa true döner (yeniden başlatılmalı).
#[tauri::command]
fn save_settings(app: AppHandle, state: tauri::State<'_, AppState>, settings: Value) -> Res<bool> {
    let mut inner = state.lock();
    let mut new = inner.settings.clone();
    if let Some(web) = settings["web"].as_str() {
        new.set_version("web", web.into());
    }
    for (service, optional) in SERVICES {
        if let Some(v) = settings[*service].as_str() {
            if v.is_empty() && !optional {
                continue;
            }
            if !v.is_empty() && !versions(&state.home, service).iter().any(|i| i == v) {
                return Err(format!("{v} kurulu değil."));
            }
            new.set_version(service, v.into());
        }
    }
    for (key, _) in PORTS {
        if let Some(p) = settings[*key].as_u64() {
            let port = u16::try_from(p).ok().filter(|p| *p != 0).ok_or("Port 1 ile 65535 arasında olmalı.")?;
            new.set_port(key, port);
        }
    }
    if let Some(on) = settings["autostart"].as_bool() {
        new.autostart = on;
    }
    new.save(&state.home)?;
    let old = std::mem::replace(&mut inner.settings, new.clone());
    let needs_restart = inner.stack.is_some() && Settings { autostart: old.autostart, ..new } != old;
    drop(inner);
    let _ = refresh_tray(&app);
    Ok(needs_restart)
}

// ---------- bileşenler ----------

#[tauri::command]
fn components(state: tauri::State<'_, AppState>) -> Value {
    let settings = state.lock().settings.clone();
    let mut catalog = catalog::with_state(&state.home);
    if let Some(list) = catalog["components"].as_array_mut() {
        for c in list {
            let id = c["id"].as_str().unwrap_or_default().to_string();
            c["selected"] = settings.version(&id).into();
            c["optional"] = SERVICES.iter().any(|(s, o)| *s == id && *o).into();
        }
    }
    catalog["web"] = settings.web.into();
    catalog
}

#[tauri::command]
async fn install_component(app: AppHandle, id: String, folder: String) -> Res<String> {
    let msg = exclusive(&app, {
        let (id, folder) = (id.clone(), folder.clone());
        move |state| catalog::install(&state.home, &id, &folder)
    })
    .await?;
    // İlk kurulan sürüm hemen kullanılsın (kapatılabilir servisler de açılır).
    let state = app.state::<AppState>();
    let unset = state.lock().settings.version(&id).is_empty();
    if unset {
        select_version(&app, &id, &folder)?;
    } else {
        changed(&app);
    }
    Ok(msg)
}

#[tauri::command]
async fn remove_component(app: AppHandle, id: String, folder: String) -> Res<String> {
    {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let s = &inner.settings;
        if s.version(&id) == folder || (id == "php" && s.project_php.values().any(|v| *v == folder)) {
            return Err(format!("{folder} kullanımda; önce başka bir sürüm seçin."));
        }
    }
    let msg = exclusive(&app, move |state| catalog::remove(&state.home, &id, &folder)).await?;
    changed(&app);
    Ok(msg)
}

#[tauri::command]
async fn refresh_catalog(app: AppHandle) -> Res<String> {
    let msg = blocking(&app, |state| catalog::refresh(&state.home)).await?;
    changed(&app);
    Ok(msg)
}

/// Bir servisin sürümünü seçer ("" = kapalı) veya web sunucusunu değiştirir ("web" -> nginx/apache).
/// Kaydeder; servisler çalışıyorsa yeni seçimle yeniden başlatır.
fn select_version(app: &AppHandle, service: &str, version: &str) -> Res<()> {
    let state = app.state::<AppState>();
    let running = {
        let mut inner = state.lock();
        let mut s = inner.settings.clone();
        let known = service == "web" || SERVICES.iter().any(|(id, optional)| *id == service && (*optional || !version.is_empty()));
        if !known || (service != "web" && !version.is_empty() && !versions(&state.home, service).iter().any(|v| v == version)) {
            return Err(format!("{version} kurulu değil."));
        }
        s.set_version(service, version.into());
        s.save(&state.home)?;
        let _ = services::write_shims(&state.home, &s);
        let differs = s != inner.settings;
        inner.settings = s;
        inner.stack.is_some() && differs && !matches!(service, "nodejs" | "python" | "go")
    };
    changed(app);
    if running {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            notice(&app, "Yeni seçimle yeniden başlatılıyor…");
            match restart(app.clone()).await {
                Ok(()) => notice(&app, "Servisler yeni seçimle çalışıyor."),
                Err(e) => notice(&app, e),
            }
        });
    }
    Ok(())
}

#[tauri::command]
fn set_service(app: AppHandle, service: String, version: String) -> Res<()> {
    select_version(&app, &service, &version)
}

// ---------- profiller ----------

#[tauri::command]
fn save_profile(app: AppHandle, state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > 40 {
        return Err("Profil adı 1-40 karakter olmalı.".into());
    }
    let mut inner = state.lock();
    let mut s = inner.settings.clone();
    s.profiles.insert(name.clone(), s.snapshot());
    s.save(&state.home)?;
    inner.settings = s;
    drop(inner);
    changed(&app);
    Ok(format!("{name} profili kaydedildi."))
}

#[tauri::command]
fn apply_profile(app: AppHandle, name: String) -> Res<String> {
    let state = app.state::<AppState>();
    let (running, skipped) = {
        let mut inner = state.lock();
        let mut s = inner.settings.clone();
        let skipped = s.apply_profile(&state.home, &name)?;
        s.save(&state.home)?;
        let _ = services::write_shims(&state.home, &s);
        let differs = s != inner.settings;
        inner.settings = s;
        (inner.stack.is_some() && differs, skipped)
    };
    changed(&app);
    if running {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = restart(app.clone()).await {
                notice(&app, e);
            }
        });
    }
    Ok(match skipped.is_empty() {
        true => format!("{name} profili uygulandı."),
        false => format!("{name} uygulandı; kurulu olmadığı için atlananlar: {}", skipped.join(", ")),
    })
}

#[tauri::command]
fn delete_profile(app: AppHandle, state: tauri::State<'_, AppState>, name: String) -> Res<()> {
    let mut inner = state.lock();
    let mut s = inner.settings.clone();
    s.profiles.remove(&name);
    s.save(&state.home)?;
    inner.settings = s;
    drop(inner);
    changed(&app);
    Ok(())
}

// ---------- terminal ve PATH ----------

#[tauri::command]
fn open_terminal(state: tauri::State<'_, AppState>) -> Res<()> {
    let settings = state.lock().settings.clone();
    services::write_shims(&state.home, &settings)?;
    services::open_terminal(&state.home)
}

#[tauri::command]
fn set_path(state: tauri::State<'_, AppState>, on: bool) -> Res<bool> {
    let settings = state.lock().settings.clone();
    services::write_shims(&state.home, &settings)?;
    services::set_user_path(&state.home, on)?;
    Ok(services::on_user_path(&state.home))
}

// ---------- yerel HTTPS ----------

#[tauri::command]
async fn set_ssl(app: AppHandle, on: bool) -> Res<String> {
    let running = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        let mut s = inner.settings.clone();
        s.ssl = on;
        s.save(&state.home)?;
        inner.settings = s;
        inner.stack.is_some()
    };
    if on && !ssl::ca_trusted() {
        blocking(&app, |state| ssl::trust_ca(&state.home)).await?;
    }
    if running {
        restart(app.clone()).await?;
    }
    changed(&app);
    Ok(if on { "HTTPS açık: projeler https:// ile açılır.".into() } else { "HTTPS kapatıldı.".into() })
}

#[tauri::command]
async fn trust_ca(app: AppHandle) -> Res<String> {
    blocking(&app, |state| ssl::trust_ca(&state.home)).await?;
    Ok("Yerel sertifika otoritesi güvenilir olarak eklendi.".into())
}

// ---------- proje veritabanı ----------

fn project_db_of(state: &AppState, name: &str) -> Res<(mysql::Db, String)> {
    if !valid_name(name) {
        return Err("Geçersiz proje adı.".into());
    }
    let db = state.db().ok_or("Veritabanı işlemleri için servisleri başlatın (MySQL/MariaDB açık olmalı).")?;
    Ok((db, mysql::db_name(name)))
}

#[tauri::command]
async fn project_db(app: AppHandle, name: String) -> Res<Value> {
    blocking(&app, move |state| {
        let settings = state.lock().settings.clone();
        let Ok((db, database)) = project_db_of(state, &name) else {
            return Ok(json!({ "available": false, "name": mysql::db_name(&name) }));
        };
        let exists = db.databases()?.contains(&database);
        Ok(json!({
            "available": true, "exists": exists, "name": database,
            "server": format!("127.0.0.1:{}", settings.db_port), "user": "root",
            "engine": if settings.mysql.starts_with("mariadb") { "MariaDB" } else { "MySQL" },
        }))
    })
    .await
}

#[tauri::command]
async fn create_project_db(app: AppHandle, name: String) -> Res<String> {
    exclusive(&app, move |state| {
        let (db, database) = project_db_of(state, &name)?;
        db.create(&database)?;
        Ok(format!("{database} veritabanı oluşturuldu."))
    })
    .await
}

/// Önce yedek alır, sonra siler: yanlış tıklama veri kaybettirmez.
#[tauri::command]
async fn drop_project_db(app: AppHandle, name: String) -> Res<String> {
    exclusive(&app, move |state| {
        let (db, database) = project_db_of(state, &name)?;
        let backup = backup::backup_database(&state.home, &db, &database)?;
        db.query(&format!("DROP DATABASE `{database}`"))?;
        Ok(format!("{database} silindi (önce yedeklendi: {}).", backup.file_name().unwrap_or_default().to_string_lossy()))
    })
    .await
    .inspect(|_| changed(&app))
}

// ---------- ayar dosyalarını Not Defteri ile düzenleme ----------

fn notepad(path: &std::path::Path) -> Res<()> {
    std::process::Command::new("notepad.exe").arg(path).spawn().map(|_| ()).map_err(|e| format!("Not Defteri açılamadı: {e}"))
}

/// Projenin web sunucusu ayarını düzenlemeye açar. İlk seferde şu anki üretilmiş blok
/// etc/sites/<proje>.<web>.conf olarak kopyalanır; bundan sonra Locarust onu ezmez.
#[tauri::command]
fn edit_site_conf(state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    if !valid_name(&name) || !state.home.join("www").join(&name).is_dir() {
        return Err(format!("{name} projesi bulunamadı."));
    }
    let settings = state.lock().settings.clone();
    let web = settings.web.clone();
    let file = site_override(&state.home, &name, &web);
    if !file.exists() {
        let block = if web == "apache" { services::apache_site(&state.home, &settings, &name) } else { nginx_site(&state.home, &settings, &name) };
        let header = format!("# {name} için projeye özel {web} ayarı. Kaydedip Locarust'ta \"Uygula\"ya basın.\n# Silerseniz Locarust otomatik ayara döner.\n");
        std::fs::create_dir_all(file.parent().unwrap_or(&state.home)).map_err(|e| e.to_string())?;
        std::fs::write(&file, header + &block).map_err(|e| e.to_string())?;
    }
    notepad(&file)?;
    Ok(format!("{} düzenleniyor; kaydedince \"Uygula\"ya basın.", file.file_name().unwrap_or_default().to_string_lossy()))
}

#[tauri::command]
async fn reset_site_conf(app: AppHandle, name: String) -> Res<String> {
    {
        let state = app.state::<AppState>();
        let web = state.lock().settings.web.clone();
        let file = site_override(&state.home, &name, &web);
        if valid_name(&name) && file.is_file() {
            std::fs::remove_file(&file).map_err(|e| e.to_string())?;
        }
    }
    apply_configs(app).await?;
    Ok(format!("{name} otomatik ayara döndü."))
}

/// Düzenlenen ayarları uygular: web sunucusu yeniden yüklenir (nginx kesintisiz).
#[tauri::command]
async fn apply_configs(app: AppHandle) -> Res<String> {
    blocking(&app, |state| {
        if let Some(stack) = state.lock().stack.as_mut() {
            stack.reload()?;
            Ok("Ayarlar uygulandı.".to_string())
        } else {
            Ok("Kaydedildi; servisler başlayınca uygulanır.".to_string())
        }
    })
    .await
}

/// Genel ayar dosyaları: php, mysql, nginx, apache (kullanıcının dosyaları) ve hosts (yönetici).
#[tauri::command]
fn edit_config(state: tauri::State<'_, AppState>, target: String) -> Res<()> {
    let home = &state.home;
    let file = match target.as_str() {
        "php" => home.join("etc/php/custom.ini"),
        "mysql" => home.join("etc/mysql/custom.ini"),
        "nginx" => home.join("etc/nginx/custom.conf"),
        "apache" => home.join("etc/apache/custom.conf"),
        "hosts" => {
            let script = format!("Start-Process notepad.exe -ArgumentList '{}' -Verb RunAs", hosts_path().display());
            return hidden(&mut std::process::Command::new("powershell"))
                .args(["-NoProfile", "-Command", &script])
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
        _ => return Err("Bilinmeyen ayar dosyası.".into()),
    };
    if !file.exists() {
        let comment = if target == "php" || target == "mysql" { ";" } else { "#" };
        std::fs::create_dir_all(file.parent().unwrap_or(home)).map_err(|e| e.to_string())?;
        std::fs::write(&file, format!("{comment} Kendi ayarlarınız; Locarust bu dosyaya dokunmaz.\n")).map_err(|e| e.to_string())?;
    }
    notepad(&file)
}

// ---------- PHP eklentileri ----------

#[tauri::command]
fn php_extensions(state: tauri::State<'_, AppState>) -> Value {
    let s = state.lock().settings.clone();
    let dir = state.home.join("bin/php").join(&s.php);
    core::php_extensions(&dir, &s).into_iter().map(|(name, on)| json!({ "name": name, "on": on })).collect()
}

/// Eklentiyi açar/kapatır (tüm PHP sürümleri için); servisler çalışıyorsa yeniden başlatır.
#[tauri::command]
async fn set_php_extension(app: AppHandle, name: String, on: bool) -> Res<String> {
    let running = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        let mut s = inner.settings.clone();
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("Geçersiz eklenti adı.".into());
        }
        s.php_ext.insert(name.clone(), on);
        s.save(&state.home)?;
        inner.settings = s;
        inner.stack.is_some()
    };
    if running {
        restart(app.clone()).await?;
    }
    changed(&app);
    Ok(format!("{name} {}.", if on { "açıldı" } else { "kapatıldı" }))
}

/// Projenin PHP sürümünü değiştirir; boş = varsayılan. Servisler çalışıyorsa yeniden başlatılmalı (true).
#[tauri::command]
fn set_project_php(state: tauri::State<'_, AppState>, name: String, php: String) -> Res<bool> {
    if !valid_name(&name) || !state.home.join("www").join(&name).is_dir() {
        return Err(format!("{name} projesi bulunamadı."));
    }
    if !php.is_empty() && !versions(&state.home, "php").contains(&php) {
        return Err(format!("{php} kurulu değil."));
    }
    let mut inner = state.lock();
    let mut settings = inner.settings.clone();
    if php.is_empty() || php == settings.php {
        settings.project_php.remove(&name);
    } else {
        settings.project_php.insert(name, php);
    }
    settings.save(&state.home)?;
    let changed = settings != inner.settings;
    inner.settings = settings;
    Ok(changed && inner.stack.is_some())
}

#[tauri::command]
fn set_logon(on: bool) -> Res<bool> {
    set_run_at_logon(on)?;
    Ok(run_at_logon())
}

// ---------- projeler, yedekler, hosts ----------

#[tauri::command]
async fn create_project(app: AppHandle, name: String, with_db: bool) -> Res<String> {
    exclusive(&app, move |state| {
        let (settings, db) = (state.lock().settings.clone(), state.db());
        let with_db = with_db && !settings.mysql.is_empty();
        if with_db && db.is_none() {
            return Err("Veritabanlı proje için önce servisleri başlatın.".into());
        }
        create_php_project(&state.home, &name, &settings, with_db)?;
        if let Some(stack) = state.lock().stack.as_mut() {
            stack.reload()?;
        }
        if let (true, Some(db)) = (with_db, db) {
            db.create(&mysql::db_name(&name))?;
        }
        sync_hosts(&state.home)?;
        Ok(format!("{name}.{TLD} oluşturuldu."))
    })
    .await
    .inspect(|_| changed(&app))
}

/// Hızlı uygulama: şablondan projeyi kurar, nginx'e ekler ve hosts kaydını yapar.
#[tauri::command]
async fn quick_app(app: AppHandle, template: String, name: String) -> Res<String> {
    exclusive(&app, move |state| {
        let (settings, db) = (state.lock().settings.clone(), state.db());
        let msg = quickapp::create(&state.home, &template, &name, &settings, db.as_ref())?;
        if let Some(stack) = state.lock().stack.as_mut() {
            stack.reload()?;
        }
        sync_hosts(&state.home)?;
        Ok(msg)
    })
    .await
    .inspect(|_| changed(&app))
}

#[tauri::command]
fn templates() -> Value {
    quickapp::TEMPLATES.iter().map(|t| json!({ "id": t.id, "name": t.name, "db": t.needs_db })).collect()
}

#[tauri::command]
async fn backup_project(app: AppHandle, name: String) -> Res<String> {
    exclusive(&app, move |state| {
        let db = state.db();
        let out = backup::backup_project(&state.home, &name, db.as_ref())?;
        let file = out.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(match db {
            Some(_) => format!("Yedek alındı: {file}"),
            None => format!("Yedek alındı: {file} (servisler kapalı olduğu için veritabanı dahil edilmedi)"),
        })
    })
    .await
}

#[tauri::command]
async fn backup_databases(app: AppHandle) -> Res<String> {
    exclusive(&app, |state| {
        let db = state.db().ok_or("Veritabanı yedeği için önce servisleri başlatın.")?;
        let out = backup::backup_databases(&state.home, &db)?;
        Ok(format!("Yedek alındı: {}", out.file_name().unwrap_or_default().to_string_lossy()))
    })
    .await
}

#[tauri::command]
async fn restore(app: AppHandle, zip: String) -> Res<String> {
    exclusive(&app, move |state| {
        let msg = backup::restore(&state.home, &zip, state.db().as_ref())?;
        // Geri yüklenen proje hemen siteye dönüşsün.
        if let Some(stack) = state.lock().stack.as_mut() {
            stack.reload()?;
        }
        Ok(msg)
    })
    .await
}

#[tauri::command]
async fn fix_hosts(app: AppHandle) -> Res<String> {
    exclusive(&app, |state| {
        Ok(match sync_hosts(&state.home)? {
            true => "hosts dosyası eşitlendi.".into(),
            false => "hosts dosyası zaten güncel.".into(),
        })
    })
    .await
}

/// Yalnızca bilinen klasörler ve proje adresleri açılır; arayüzden gelen serbest yol açılmaz.
#[tauri::command]
fn open(state: tauri::State<'_, AppState>, target: String, name: Option<String>) -> Res<()> {
    let home = &state.home;
    let folder = |p: PathBuf| {
        let _ = std::fs::create_dir_all(&p);
        p.into_os_string()
    };
    let arg = match (target.as_str(), name) {
        ("www" | "logs" | "etc", _) => folder(home.join(&target)),
        ("backups", _) => folder(backup::backups_dir(home)),
        ("sites", _) => folder(home.join("etc/sites")),
        ("bin", Some(n)) if SERVICES.iter().any(|(s, _)| *s == n) => folder(home.join("bin").join(n)),
        ("folder", Some(n)) if valid_name(&n) => home.join("www").join(n).into_os_string(),
        ("site", Some(n)) if valid_name(&n) => state.lock().settings.url(&n).into(),
        ("mailpit", _) => format!("http://127.0.0.1:{}/", state.lock().settings.mail_port).into(),
        ("release", _) => {
            let page = state.lock().update.as_ref().map(|r| r.page.clone());
            page.ok_or("Güncelleme bilgisi yok.")?.into()
        }
        _ => return Err("Bilinmeyen hedef.".into()),
    };
    std::process::Command::new("explorer").arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// ---------- güncelleme ----------

#[tauri::command]
async fn check_update(app: AppHandle) -> Res<Option<String>> {
    let found = blocking(&app, |_| update::check()).await?;
    let version = found.as_ref().map(|r| r.version.clone());
    app.state::<AppState>().lock().update = found;
    Ok(version)
}

/// İndirir ve doğrular, servisleri düzgünce durdurur, kurulumu başlatır ve programı kapatır.
#[tauri::command]
async fn install_update(app: AppHandle) -> Res<()> {
    let release = app.state::<AppState>().lock().update.clone().ok_or("Yüklenecek güncelleme yok.")?;
    let setup = exclusive(&app, move |_| update::download(&release)).await?;
    stop(app.clone()).await?;
    update::install(&setup)?;
    app.exit(0);
    Ok(())
}

// ---------- pencere ve tepsi ----------

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Servisleri düzgünce kapatıp programdan çıkar.
fn quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let stack = app.state::<AppState>().lock().stack.take();
        drop(stack);
        app.exit(0);
    });
}

fn toggle_services(app: &AppHandle) {
    let app = app.clone();
    let running = app.state::<AppState>().lock().stack.is_some();
    tauri::async_runtime::spawn(async move {
        let result = if running { stop(app.clone()).await } else { start(app.clone()).await };
        if let Err(e) = result {
            notice(&app, e);
        }
    });
}

/// Laragon'daki gibi tepsi menüsü: projeler, hızlı uygulama, araçlar, sürüm seçimi.
fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let state = app.state::<AppState>();
    let (settings, running) = {
        let inner = state.lock();
        (inner.settings.clone(), inner.stack.is_some() || inner.starting)
    };
    let home = &state.home;
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let menu = Menu::new(app)?;
    let about = Submenu::new(app, "Locarust", true)?;
    about.append(&MenuItem::with_id(app, "version", format!("Locarust v{}", update::CURRENT), false, None::<&str>)?)?;
    about.append(&item("show", "Pencereyi aç")?)?;
    about.append(&item("update:check", "Güncellemeleri denetle")?)?;
    about.append(&item("url:github", "GitHub sayfası")?)?;
    menu.append(&about)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let www = Submenu::new(app, "www", true)?;
    for name in projects(home) {
        www.append(&item(&format!("site:{name}"), &format!("{name}.{TLD}"))?)?;
    }
    www.append(&PredefinedMenuItem::separator(app)?)?;
    www.append(&item("open:www", "www klasörünü aç")?)?;
    menu.append(&www)?;

    let quick = Submenu::new(app, "Hızlı uygulama", true)?;
    for t in quickapp::TEMPLATES {
        quick.append(&item(&format!("quick:{}", t.id), t.name)?)?;
    }
    menu.append(&quick)?;

    let tools = Submenu::new(app, "Araçlar", true)?;
    tools.append(&item("terminal", "Terminal")?)?;
    tools.append(&item("tool:hosts", "hosts dosyasını eşitle")?)?;
    tools.append(&item("edit:hosts", "hosts dosyasını düzenle (yönetici)")?)?;
    tools.append(&item("tool:catalog", "Bileşen kataloğunu yenile")?)?;
    tools.append(&item("options:components", "Bileşenler…")?)?;
    tools.append(&CheckMenuItem::with_id(app, "tool:path", "Araçları PATH'e ekle", true, services::on_user_path(home), None::<&str>)?)?;
    tools.append(&PredefinedMenuItem::separator(app)?)?;
    tools.append(&item("open:logs", "Günlükler")?)?;
    tools.append(&item("open:etc", "Ayar dosyaları")?)?;
    tools.append(&item("open:backups", "Yedekler")?)?;
    menu.append(&tools)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let labels = [
        ("nginx", "Nginx"), ("apache", "Apache"), ("mysql", "MySQL / MariaDB"), ("postgresql", "PostgreSQL"),
        ("mailpit", "Mailpit"), ("go", "Go"), ("nodejs", "Node.js"), ("php", "PHP"), ("python", "Python"),
        ("memcached", "Memcached"), ("redis", "Redis"),
    ];
    for (i, (service, label)) in labels.iter().enumerate() {
        if matches!(i, 4 | 5 | 9) {
            menu.append(&PredefinedMenuItem::separator(app)?)?;
        }
        let optional = SERVICES.iter().any(|(s, o)| s == service && *o);
        let current = settings.version(service);
        let installed = versions(home, service);
        let on = match *service {
            "nginx" | "apache" => settings.web == *service,
            _ => !current.is_empty(),
        };
        let sub = Submenu::new(app, *label, true)?;
        if matches!(*service, "nginx" | "apache") {
            sub.append(&CheckMenuItem::with_id(app, format!("ver:web:{service}"), "Web sunucusu olarak kullan", !installed.is_empty(), on, None::<&str>)?)?;
            sub.append(&PredefinedMenuItem::separator(app)?)?;
        }
        if optional {
            sub.append(&CheckMenuItem::with_id(app, format!("ver:{service}:"), "Kapalı", true, current.is_empty(), None::<&str>)?)?;
        }
        for v in &installed {
            sub.append(&CheckMenuItem::with_id(app, format!("ver:{service}:{v}"), v, true, v == current, None::<&str>)?)?;
        }
        if installed.is_empty() {
            sub.append(&item("options:components", "Kurulu değil — İndir…")?)?;
        }
        if *service == "mailpit" && on {
            sub.append(&PredefinedMenuItem::separator(app)?)?;
            sub.append(&item("open:mailpit", "Gelen kutusunu aç")?)?;
        }
        sub.append(&PredefinedMenuItem::separator(app)?)?;
        match *service {
            "nginx" | "apache" => {
                sub.append(&CheckMenuItem::with_id(app, "ssl:toggle", "SSL (https)", true, settings.ssl, None::<&str>)?)?;
                sub.append(&item(&format!("edit:{service}"), "Genel ayar dosyası (custom.conf)")?)?;
                sub.append(&item("open:sites", "Projeye özel ayarlar klasörü")?)?;
            }
            "php" => {
                let ext = Submenu::new(app, "Eklentiler", !current.is_empty())?;
                for (name, enabled) in core::php_extensions(&home.join("bin/php").join(current), &settings) {
                    ext.append(&CheckMenuItem::with_id(app, format!("ext:{name}"), &name, true, enabled, None::<&str>)?)?;
                }
                sub.append(&ext)?;
                sub.append(&item("edit:php", "php.ini (özel ayarlar)")?)?;
            }
            "mysql" => sub.append(&item("edit:mysql", "my.ini (özel ayarlar)")?)?,
            _ => {}
        }
        let stack_name = match *service {
            "nginx" => Some("nginx"),
            "apache" => Some("Apache"),
            "php" => Some("PHP"),
            "mysql" => Some("MySQL"),
            "postgresql" => Some("PostgreSQL"),
            "redis" => Some("Redis"),
            "memcached" => Some("Memcached"),
            "mailpit" => Some("Mailpit"),
            _ => None,
        };
        let web_active = !matches!(*service, "nginx" | "apache") || settings.web == *service;
        if let (Some(n), true, true) = (stack_name, running && on, web_active) {
            sub.append(&item(&format!("svc:restart:{n}"), "Yeniden başlat")?)?;
            if !matches!(n, "nginx" | "Apache" | "PHP") {
                sub.append(&item(&format!("svc:stop:{n}"), "Durdur (geçici)")?)?;
                sub.append(&item(&format!("svc:start:{n}"), "Başlat")?)?;
            }
        }
        sub.append(&item(&format!("bin:{service}"), "Klasörü aç")?)?;
        menu.append(&sub)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&item("toggle", if running { "Hepsini durdur" } else { "Hepsini başlat" })?)?;
    if running {
        menu.append(&item("restart", "Yeniden başlat")?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let profiles = Submenu::new(app, "Profil", true)?;
    for name in settings.profiles.keys() {
        profiles.append(&item(&format!("profile:{name}"), name)?)?;
    }
    if !settings.profiles.is_empty() {
        profiles.append(&PredefinedMenuItem::separator(app)?)?;
    }
    profiles.append(&item("options:settings", "Profilleri yönet…")?)?;
    menu.append(&profiles)?;
    menu.append(&item("terminal", "Terminal")?)?;
    menu.append(&item("options", "Seçenekler…")?)?;
    menu.append(&item("quit", "Çıkış")?)?;
    Ok(menu)
}

fn refresh_tray(app: &AppHandle) -> tauri::Result<()> {
    if let Some(tray) = app.tray_by_id("main") {
        tray.set_menu(Some(tray_menu(app)?))?;
    }
    Ok(())
}

fn on_tray_menu(app: &AppHandle, id: &str) {
    let open_target = |target: &str, name: Option<String>| {
        if let Err(e) = open(app.state::<AppState>(), target.into(), name) {
            notice(app, e);
        }
    };
    match id.split_once(':') {
        Some(("site", name)) => open_target("site", Some(name.into())),
        Some(("open", target)) => open_target(target, None),
        Some(("quick", template)) => {
            show_window(app);
            let _ = app.emit("navigate", json!({ "quick": template }));
        }
        Some(("ver", rest)) => {
            if let Some((service, version)) = rest.split_once(':') {
                if let Err(e) = select_version(app, service, version) {
                    notice(app, e);
                }
            }
        }
        Some(("svc", rest)) => {
            if let Some((action, name)) = rest.split_once(':') {
                let (app, action, name) = (app.clone(), action.to_string(), name.to_string());
                tauri::async_runtime::spawn(async move {
                    match service_action(app.clone(), name, action).await {
                        Ok(msg) | Err(msg) => notice(&app, msg),
                    }
                });
            }
        }
        Some(("ssl", _)) => {
            let on = !app.state::<AppState>().lock().settings.ssl;
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                match set_ssl(app.clone(), on).await {
                    Ok(msg) | Err(msg) => notice(&app, msg),
                }
            });
        }
        Some(("ext", name)) => {
            let state = app.state::<AppState>();
            // Kilit tek sefer alınır (aynı ifadede ikinci kez almak kilitlenmeye yol açar).
            let settings = state.lock().settings.clone();
            let dir = state.home.join("bin/php").join(&settings.php);
            let currently = core::php_extensions(&dir, &settings).iter().any(|(n, on)| n == name && *on);
            let on = !currently;
            let (app, name) = (app.clone(), name.to_string());
            tauri::async_runtime::spawn(async move {
                match set_php_extension(app.clone(), name, on).await {
                    Ok(msg) | Err(msg) => notice(&app, msg),
                }
            });
        }
        Some(("edit", target)) => {
            if let Err(e) = edit_config(app.state::<AppState>(), target.into()) {
                notice(app, e);
            }
        }
        Some(("bin", service)) => open_target("bin", Some(service.into())),
        Some(("url", "github")) => {
            let _ = std::process::Command::new("explorer").arg("https://github.com/slaweally/Locarust").spawn();
        }
        Some(("update", _)) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                match check_update(app.clone()).await {
                    Ok(Some(v)) => notice(&app, format!("Yeni sürüm hazır: v{v}")),
                    Ok(None) => notice(&app, format!("Locarust güncel (v{}).", update::CURRENT)),
                    Err(e) => notice(&app, e),
                }
                changed(&app);
            });
        }
        Some(("tool", "catalog")) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                match refresh_catalog(app.clone()).await {
                    Ok(msg) | Err(msg) => notice(&app, msg),
                }
            });
        }
        Some(("tool", "path")) => {
            let state = app.state::<AppState>();
            let on = !services::on_user_path(&state.home);
            match set_path(state, on) {
                Ok(_) => notice(app, if on { "Araçlar PATH'e eklendi." } else { "Araçlar PATH'ten çıkarıldı." }),
                Err(e) => notice(app, e),
            }
            changed(app);
        }
        Some(("profile", name)) => match apply_profile(app.clone(), name.into()) {
            Ok(msg) | Err(msg) => notice(app, msg),
        },
        Some(("options", tab)) => {
            show_window(app);
            let _ = app.emit("navigate", json!({ "tab": tab }));
        }
        Some(("tool", "hosts")) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                match fix_hosts(app.clone()).await {
                    Ok(msg) | Err(msg) => notice(&app, msg),
                }
            });
        }
        _ => match id {
            "show" => show_window(app),
            "toggle" => toggle_services(app),
            "restart" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    match restart(app.clone()).await {
                        Ok(()) => notice(&app, "Servisler yeniden başlatıldı."),
                        Err(e) => notice(&app, e),
                    }
                });
            }
            "terminal" => {
                if let Err(e) = open_terminal(app.state::<AppState>()) {
                    notice(app, e);
                }
            }
            "options" => {
                show_window(app);
                let _ = app.emit("navigate", json!({ "tab": "settings" }));
            }
            "quit" => quit(app),
            _ => {}
        },
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let menu = tray_menu(app.handle())?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Locarust")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_tray_menu(app, event.id.as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Saniyede bir: çöken servisi yeniden başlatır, sürekli çökeni durdurup kullanıcıya söyler.
fn watch(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let state = app.state::<AppState>();
        // Kilit yalnızca kontrol süresince tutulur: changed() menüyü kurarken kilidi yeniden ister.
        let (message, failed) = {
            let mut inner = state.lock();
            let Some(stack) = inner.stack.as_mut() else { continue };
            match stack.watch() {
                Ok(revived) if !revived.is_empty() => {
                    (format!("{} çöktü ve otomatik olarak yeniden başlatıldı.", revived.join(", ")), None)
                }
                Ok(_) => continue,
                Err(e) => (e, inner.stack.take()),
            }
        };
        // Sürekli çöken yığın kilit dışında kapatılır (MySQL'in düzgün kapanması zaman alır).
        drop(failed);
        notice(&app, message);
        changed(&app);
    }
}

fn main() {
    // Yükseltilmiş yardımcı mod: yalnızca hosts kayıtlarını düzenler ve çıkar.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--hosts") {
        std::process::exit(if hosts_helper(&args[1..]).is_ok() { 0 } else { 1 });
    }
    let in_tray = args.iter().any(|a| a == "--tray");
    let home = home();
    let settings = Settings::load(&home);
    let autostart = settings.autostart;

    tauri::Builder::default()
        // İkinci kez açılırsa yeni kopya yerine mevcut pencere öne gelir.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_window(app)))
        .manage(AppState {
            home,
            inner: Mutex::new(Inner { settings, stack: None, starting: false, update: None }),
            busy: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            services, service_action, start, stop, restart, overview, set_ssl, trust_ca, project_db, create_project_db,
            drop_project_db, edit_site_conf, reset_site_conf, apply_configs, edit_config, php_extensions,
            set_php_extension, components, install_component, remove_component,
            refresh_catalog, set_service, save_profile, apply_profile, delete_profile, open_terminal, set_path, save_settings, set_project_php, set_logon, create_project,
            quick_app, templates, backup_project, backup_databases, restore, fix_hosts, open, check_update, install_update
        ])
        .on_window_event(|window, event| {
            // Kapat düğmesi programı kapatmaz, tepsiye indirir; çıkış tepsi menüsündendir.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            build_tray(app)?;
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(handle));
            if !in_tray {
                show_window(app.handle());
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if autostart {
                    if let Err(e) = start(handle.clone()).await {
                        notice(&handle, e);
                    }
                }
                if let Ok(Some(version)) = check_update(handle.clone()).await {
                    notice(&handle, format!("Yeni sürüm hazır: v{version}"));
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Locarust başlatılamadı");
}
