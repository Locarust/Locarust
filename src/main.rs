#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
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

const AUTHOR_URL: &str = "https://comez.dev";
const GITHUB_URL: &str = "https://github.com/slaweally/Locarust";

struct Inner {
    settings: Settings,
    stack: Option<Stack>,
    starting: bool,
    update: Option<update::Release>,
}

struct AppState {
    home: PathBuf,
    inner: Mutex<Inner>,
    /// Only one long job (backup, restore, project creation...) at a time.
    busy: AtomicBool,
}

impl AppState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // The state stays readable even if a thread panicked.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn db(&self) -> Option<mysql::Db> {
        self.lock().stack.as_ref().and_then(|s| s.db.clone())
    }
}

/// Runs a long job on a worker thread so the UI never freezes.
async fn blocking<T: Send + 'static>(
    app: &AppHandle,
    job: impl FnOnce(&AppState) -> Res<T> + Send + 'static,
) -> Res<T> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || job(&app.state::<AppState>()))
        .await
        .map_err(|e| e.to_string())?
}

/// Like `blocking`, but one long job at a time: a second click is refused.
async fn exclusive<T: Send + 'static>(
    app: &AppHandle,
    job: impl FnOnce(&AppState) -> Res<T> + Send + 'static,
) -> Res<T> {
    let state = app.state::<AppState>();
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err(t!("Another task is running; wait for it to finish."));
    }
    let result = blocking(app, job).await;
    state.busy.store(false, Ordering::SeqCst);
    result
}

fn notice(app: &AppHandle, text: impl Into<String>) {
    let _ = app.emit("notice", json!({ "text": text.into(), "error": false }));
}

fn alert(app: &AppHandle, text: impl Into<String>) {
    let _ = app.emit("notice", json!({ "text": text.into(), "error": true }));
}

fn report(app: &AppHandle, result: Res<String>) {
    match result {
        Ok(msg) => notice(app, msg),
        Err(e) => alert(app, e),
    }
}

/// State changed: the UI refreshes and the tray menu is rebuilt.
fn changed(app: &AppHandle) {
    let _ = app.emit("changed", ());
    if let Err(e) = refresh_tray(app) {
        alert(app, t!("Could not update the tray menu: {error}", error = e));
    }
}

// ---------- services ----------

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
        json!({ "name": web_name, "role": t!("Web server"), "version": short_version(web_version), "port": s.port.to_string(), "ok": ok(web_name) }),
        json!({
            "name": "PHP",
            "role": if pools > 1 { t!("{count} versions × {workers} workers", count = pools, workers = PHP_WORKERS) } else { format!("FastCGI × {PHP_WORKERS}") },
            "version": short_version(&s.php),
            "port": format!("{PHP_BASE_PORT}–{}", PHP_BASE_PORT + pools as u16 * PHP_WORKERS - 1),
            "ok": ok("PHP"),
        }),
    ];
    let optional = [
        ("MySQL", t!("Database"), &s.mysql, s.db_port.to_string()),
        ("PostgreSQL", t!("Database"), &s.postgresql, s.pg_port.to_string()),
        ("Redis", t!("Cache"), &s.redis, s.redis_port.to_string()),
        ("Memcached", t!("Cache"), &s.memcached, s.memcached_port.to_string()),
        ("Mailpit", t!("Mail catcher"), &s.mailpit, format!("{} · smtp {}", s.mail_port, s.smtp_port)),
    ];
    for (name, role, version, port) in optional {
        if !version.is_empty() {
            let name = if name == "MySQL" && version.starts_with("mariadb") { "MariaDB" } else { name };
            let alive = ok(if name == "MariaDB" { "MySQL" } else { name });
            items.push(json!({ "name": name, "role": role, "version": short_version(version), "port": port, "ok": alive }));
        }
    }
    // Each plate gets: the service name inside Locarust (id), stopped by the user, stoppable alone.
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

/// Stops the services gracefully (MySQL can take a few seconds).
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

/// One service: "restart" (starts it when stopped), "stop", "start".
#[tauri::command]
async fn service_action(app: AppHandle, name: String, action: String) -> Res<String> {
    let label = name.clone();
    let result = blocking(&app, move |state| {
        let mut inner = state.lock();
        let stack = inner.stack.as_mut().ok_or_else(|| t!("The services are not running; start them with the main button first."))?;
        match action.as_str() {
            "stop" => stack.stop_service(&name),
            "restart" | "start" => stack.restart_service(&name),
            _ => Err(t!("Unknown action.")),
        }
        .map(|_| action)
    })
    .await;
    changed(&app);
    let action = result?;
    Ok(match action.as_str() {
        "stop" => t!("{name} stopped.", name = label),
        "start" => t!("{name} started.", name = label),
        _ => t!("{name} restarted.", name = label),
    })
}

// ---------- overview ----------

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
                    "stack": match detect_stack(&dir) { "Static" => t!("Static"), s => s.to_string() },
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

/// Applies settings from the UI: known keys only, installed versions only.
/// Returns true when a version or port changed while the services run (restart needed).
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
                return Err(t!("{folder} is not installed.", folder = v));
            }
            new.set_version(service, v.into());
        }
    }
    for (key, _) in PORTS {
        if let Some(p) = settings[*key].as_u64() {
            let port = u16::try_from(p).ok().filter(|p| *p != 0).ok_or_else(|| t!("A port must be between 1 and 65535."))?;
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

// ---------- components ----------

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
    // The first installed version is used right away (optional services are switched on too).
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
            return Err(t!("{folder} is in use; select another version first.", folder = folder));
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

/// Selects a service version ("" = off) or switches the web server ("web" -> nginx/apache).
/// Saves it; restarts the services with the new choice when they run.
fn select_version(app: &AppHandle, service: &str, version: &str) -> Res<()> {
    let state = app.state::<AppState>();
    let running = {
        let mut inner = state.lock();
        let mut s = inner.settings.clone();
        let known = service == "web" || SERVICES.iter().any(|(id, optional)| *id == service && (*optional || !version.is_empty()));
        if !known || (service != "web" && !version.is_empty() && !versions(&state.home, service).iter().any(|v| v == version)) {
            return Err(t!("{folder} is not installed.", folder = version));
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
            notice(&app, t!("Restarting with the new choice…"));
            match restart(app.clone()).await {
                Ok(()) => notice(&app, t!("The services run with the new choice.")),
                Err(e) => alert(&app, e),
            }
        });
    }
    Ok(())
}

#[tauri::command]
fn set_service(app: AppHandle, service: String, version: String) -> Res<()> {
    select_version(&app, &service, &version)
}

// ---------- profiles ----------

#[tauri::command]
fn save_profile(app: AppHandle, state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(t!("A profile name must be 1-40 characters."));
    }
    let mut inner = state.lock();
    let mut s = inner.settings.clone();
    s.profiles.insert(name.clone(), s.snapshot());
    s.save(&state.home)?;
    inner.settings = s;
    drop(inner);
    changed(&app);
    Ok(t!("Profile {name} saved.", name = name))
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
                alert(&app, e);
            }
        });
    }
    Ok(match skipped.is_empty() {
        true => t!("Profile {name} applied.", name = name),
        false => t!("{name} applied; skipped because not installed: {list}", name = name, list = skipped.join(", ")),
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

// ---------- terminal and PATH ----------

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

// ---------- local HTTPS ----------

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
    Ok(if on { t!("HTTPS is on: projects open with https://.") } else { t!("HTTPS is off.") })
}

#[tauri::command]
async fn trust_ca(app: AppHandle) -> Res<String> {
    blocking(&app, |state| ssl::trust_ca(&state.home)).await?;
    Ok(t!("The local certificate authority is now trusted."))
}

// ---------- project database ----------

fn project_db_of(state: &AppState, name: &str) -> Res<(mysql::Db, String)> {
    if !valid_name(name) {
        return Err(t!("Invalid project name."));
    }
    let db = state.db().ok_or_else(|| t!("Start the services for database tasks (MySQL/MariaDB must be on)."))?;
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
        Ok(t!("Database {name} created.", name = database))
    })
    .await
}

/// Backs up first, then deletes: a wrong click never loses data.
#[tauri::command]
async fn drop_project_db(app: AppHandle, name: String) -> Res<String> {
    exclusive(&app, move |state| {
        let (db, database) = project_db_of(state, &name)?;
        let backup = backup::backup_database(&state.home, &db, &database)?;
        db.query(&format!("DROP DATABASE `{database}`"))?;
        Ok(t!("{name} deleted (backed up first: {file}).", name = database, file = backup.file_name().unwrap_or_default().to_string_lossy()))
    })
    .await
    .inspect(|_| changed(&app))
}

// ---------- editing config files in Notepad ----------

fn notepad(path: &std::path::Path) -> Res<()> {
    std::process::Command::new("notepad.exe").arg(path).spawn().map(|_| ()).map_err(|e| t!("Could not open Notepad: {error}", error = e))
}

/// Opens the project's web server config for editing. The first time, the current generated
/// block is copied to etc/sites/<project>.<web>.conf; from then on Locarust never overwrites it.
#[tauri::command]
fn edit_site_conf(state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    if !valid_name(&name) || !state.home.join("www").join(&name).is_dir() {
        return Err(t!("Project {name} was not found.", name = name));
    }
    let settings = state.lock().settings.clone();
    let web = settings.web.clone();
    let file = site_override(&state.home, &name, &web);
    if !file.exists() {
        let block = if web == "apache" { services::apache_site(&state.home, &settings, &name) } else { nginx_site(&state.home, &settings, &name) };
        let header = format!("# {web} config for {name} only. Save, then press \"Apply\" in Locarust.\n# Delete this file to go back to the generated config.\n");
        std::fs::create_dir_all(file.parent().unwrap_or(&state.home)).map_err(|e| e.to_string())?;
        std::fs::write(&file, header + &block).map_err(|e| e.to_string())?;
    }
    notepad(&file)?;
    Ok(t!("Editing {file}; press \"Apply\" after saving.", file = file.file_name().unwrap_or_default().to_string_lossy()))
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
    Ok(t!("{name} is back on the generated config.", name = name))
}

/// Applies edited configs: the web server reloads (nginx without downtime).
#[tauri::command]
async fn apply_configs(app: AppHandle) -> Res<String> {
    blocking(&app, |state| {
        if let Some(stack) = state.lock().stack.as_mut() {
            stack.reload()?;
            Ok(t!("Settings applied."))
        } else {
            Ok(t!("Saved; applied when the services start."))
        }
    })
    .await
}

/// Global config files: php, mysql, nginx, apache (the user's own files) and hosts (elevated).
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
        _ => return Err(t!("Unknown config file.")),
    };
    if !file.exists() {
        let comment = if target == "php" || target == "mysql" { ";" } else { "#" };
        std::fs::create_dir_all(file.parent().unwrap_or(home)).map_err(|e| e.to_string())?;
        std::fs::write(&file, format!("{comment} Your own settings; Locarust never touches this file.\n")).map_err(|e| e.to_string())?;
    }
    notepad(&file)
}

// ---------- PHP extensions ----------

#[tauri::command]
fn php_extensions(state: tauri::State<'_, AppState>) -> Value {
    let s = state.lock().settings.clone();
    let dir = state.home.join("bin/php").join(&s.php);
    core::php_extensions(&dir, &s).into_iter().map(|(name, on)| json!({ "name": name, "on": on })).collect()
}

/// Switches an extension on/off (for every PHP version); restarts the services when they run.
#[tauri::command]
async fn set_php_extension(app: AppHandle, name: String, on: bool) -> Res<String> {
    let running = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        let mut s = inner.settings.clone();
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(t!("Invalid extension name."));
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
    Ok(if on { t!("{name} enabled.", name = name) } else { t!("{name} disabled.", name = name) })
}

/// Changes the project's PHP version; empty = default. true: the services must restart.
#[tauri::command]
fn set_project_php(state: tauri::State<'_, AppState>, name: String, php: String) -> Res<bool> {
    if !valid_name(&name) || !state.home.join("www").join(&name).is_dir() {
        return Err(t!("Project {name} was not found.", name = name));
    }
    if !php.is_empty() && !versions(&state.home, "php").contains(&php) {
        return Err(t!("{folder} is not installed.", folder = php));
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

// ---------- projects, backups, hosts ----------

/// New project from a template (blank PHP included) on the chosen PHP version, with progress
/// events while it downloads. Adds it to the web server and the hosts file.
#[tauri::command]
async fn quick_app(app: AppHandle, template: String, name: String, version: String, php: String, with_db: bool) -> Res<String> {
    let emitter = app.clone();
    let (msg, restart_needed) = exclusive(&app, move |state| {
        let mut settings = state.lock().settings.clone();
        if !php.is_empty() && php != settings.php {
            settings.project_php.insert(name.clone(), php.clone());
        }
        let req = quickapp::Request { php: settings.php_for(&name).to_string(), template, name, version, with_db };
        let db = state.db();
        let progress = |pct: Option<u64>, text: String| {
            let _ = emitter.emit("progress", json!({ "pct": pct, "text": text }));
        };
        let msg = quickapp::create(&state.home, &req, &settings, db.as_ref(), &progress)?;
        // A new PHP version needs its own pool: a full restart instead of a reload.
        let new_pool = settings.project_php.contains_key(&req.name) && !state.lock().settings.php_pools(&state.home).contains(&req.php);
        {
            let mut inner = state.lock();
            inner.settings.project_php = settings.project_php.clone();
            inner.settings.save(&state.home)?;
        }
        let running = state.lock().stack.is_some();
        if running && !new_pool {
            if let Some(stack) = state.lock().stack.as_mut() {
                stack.reload()?;
            }
        }
        sync_hosts(&state.home)?;
        Ok((msg, running && new_pool))
    })
    .await?;
    if restart_needed {
        restart(app.clone()).await?;
    }
    changed(&app);
    Ok(msg)
}

#[tauri::command]
fn templates() -> Value {
    let name = |t: &quickapp::Template| if t.id == "blank" { t!("Blank PHP") } else { t.name.to_string() };
    quickapp::TEMPLATES.iter().map(|t| json!({ "id": t.id, "name": name(t), "db": t.needs_db })).collect()
}

/// Versions the user can pick for a template (needs internet), newest first.
#[tauri::command]
async fn template_versions(app: AppHandle, template: String) -> Res<Value> {
    let list = blocking(&app, move |_| quickapp::versions(&template)).await?;
    Ok(list.into_iter().map(|(value, label)| json!({ "value": value, "label": label })).collect())
}

#[tauri::command]
async fn backup_project(app: AppHandle, name: String) -> Res<String> {
    exclusive(&app, move |state| {
        let db = state.db();
        let out = backup::backup_project(&state.home, &name, db.as_ref())?;
        let file = out.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(match db {
            Some(_) => t!("Backup saved: {file}", file = file),
            None => t!("Backup saved: {file} (the database was not included because the services are off)", file = file),
        })
    })
    .await
}

#[tauri::command]
async fn backup_databases(app: AppHandle) -> Res<String> {
    exclusive(&app, |state| {
        let db = state.db().ok_or_else(|| t!("Start the services before backing up databases."))?;
        let out = backup::backup_databases(&state.home, &db)?;
        Ok(t!("Backup saved: {file}", file = out.file_name().unwrap_or_default().to_string_lossy()))
    })
    .await
}

#[tauri::command]
async fn restore(app: AppHandle, zip: String) -> Res<String> {
    exclusive(&app, move |state| {
        let msg = backup::restore(&state.home, &zip, state.db().as_ref())?;
        // A restored project becomes a site right away.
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
            true => t!("The hosts file is in sync."),
            false => t!("The hosts file was already up to date."),
        })
    })
    .await
}

/// Opens only known folders and project addresses; never a free path coming from the UI.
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
            page.ok_or_else(|| t!("No update information."))?.into()
        }
        ("author", _) => AUTHOR_URL.into(),
        ("github", _) => GITHUB_URL.into(),
        ("translate", _) => format!("{GITHUB_URL}/tree/main/lang").into(),
        _ => return Err(t!("Unknown target.")),
    };
    std::process::Command::new("explorer").arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// ---------- languages ----------

#[tauri::command]
fn languages(state: tauri::State<'_, AppState>) -> Value {
    let current = state.lock().settings.lang.clone();
    let list: Vec<Value> = i18n::available(&state.home).into_iter().map(|(code, name)| json!({ "code": code, "name": name })).collect();
    json!({ "current": current, "list": list })
}

/// The current language's table for the UI (English needs none: the keys are English).
#[tauri::command]
fn translations(state: tauri::State<'_, AppState>) -> Value {
    let lang = state.lock().settings.lang.clone();
    Value::Object(i18n::table(&state.home, if lang.is_empty() { "en" } else { &lang }))
}

#[tauri::command]
fn set_language(app: AppHandle, state: tauri::State<'_, AppState>, code: String) -> Res<()> {
    if !i18n::available(&state.home).iter().any(|(c, _)| *c == code) {
        return Err(t!("Unknown language."));
    }
    let mut inner = state.lock();
    inner.settings.lang = code.clone();
    inner.settings.save(&state.home)?;
    drop(inner);
    i18n::set(&state.home, &code);
    let _ = refresh_tray(&app);
    Ok(())
}

// ---------- updates ----------

#[tauri::command]
async fn check_update(app: AppHandle) -> Res<Option<String>> {
    let found = blocking(&app, |_| update::check()).await?;
    let version = found.as_ref().map(|r| r.version.clone());
    app.state::<AppState>().lock().update = found;
    Ok(version)
}

/// Downloads and verifies, stops the services gracefully, starts the setup and exits.
#[tauri::command]
async fn install_update(app: AppHandle) -> Res<()> {
    let release = app.state::<AppState>().lock().update.clone().ok_or_else(|| t!("There is no update to install."))?;
    let setup = exclusive(&app, move |_| update::download(&release)).await?;
    stop(app.clone()).await?;
    update::install(&setup)?;
    app.exit(0);
    Ok(())
}

// ---------- window and tray ----------

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Stops the services gracefully and exits.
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
            alert(&app, e);
        }
    });
}

/// Tray menu: projects, quick app, tools, version selection per service.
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
    about.append(&item("show", &t!("Open window"))?)?;
    about.append(&item("update:check", &t!("Check for updates"))?)?;
    about.append(&item("open:github", &t!("GitHub page"))?)?;
    menu.append(&about)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let www = Submenu::new(app, "www", true)?;
    for name in projects(home) {
        www.append(&item(&format!("site:{name}"), &format!("{name}.{TLD}"))?)?;
    }
    www.append(&PredefinedMenuItem::separator(app)?)?;
    www.append(&item("open:www", &t!("Open the www folder"))?)?;
    menu.append(&www)?;

    let quick = Submenu::new(app, t!("Quick app"), true)?;
    for t in quickapp::TEMPLATES {
        let name = if t.id == "blank" { t!("Blank PHP") } else { t.name.to_string() };
        quick.append(&item(&format!("quick:{}", t.id), &name)?)?;
    }
    menu.append(&quick)?;

    let tools = Submenu::new(app, t!("Tools"), true)?;
    tools.append(&item("terminal", &t!("Terminal"))?)?;
    tools.append(&item("tool:hosts", &t!("Sync the hosts file"))?)?;
    tools.append(&item("edit:hosts", &t!("Edit the hosts file (admin)"))?)?;
    tools.append(&item("tool:catalog", &t!("Refresh the component catalog"))?)?;
    tools.append(&item("options:components", &t!("Components…"))?)?;
    tools.append(&CheckMenuItem::with_id(app, "tool:path", t!("Add tools to PATH"), true, services::on_user_path(home), None::<&str>)?)?;
    tools.append(&PredefinedMenuItem::separator(app)?)?;
    tools.append(&item("open:logs", &t!("Logs"))?)?;
    tools.append(&item("open:etc", &t!("Config files"))?)?;
    tools.append(&item("open:backups", &t!("Backups"))?)?;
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
            sub.append(&CheckMenuItem::with_id(app, format!("ver:web:{service}"), t!("Use as web server"), !installed.is_empty(), on, None::<&str>)?)?;
            sub.append(&PredefinedMenuItem::separator(app)?)?;
        }
        if optional {
            sub.append(&CheckMenuItem::with_id(app, format!("ver:{service}:"), t!("Off"), true, current.is_empty(), None::<&str>)?)?;
        }
        for v in &installed {
            sub.append(&CheckMenuItem::with_id(app, format!("ver:{service}:{v}"), v, true, v == current, None::<&str>)?)?;
        }
        if installed.is_empty() {
            sub.append(&item("options:components", &t!("Not installed — download…"))?)?;
        }
        if *service == "mailpit" && on {
            sub.append(&PredefinedMenuItem::separator(app)?)?;
            sub.append(&item("open:mailpit", &t!("Open the inbox"))?)?;
        }
        sub.append(&PredefinedMenuItem::separator(app)?)?;
        match *service {
            "nginx" | "apache" => {
                sub.append(&CheckMenuItem::with_id(app, "ssl:toggle", "SSL (https)", true, settings.ssl, None::<&str>)?)?;
                sub.append(&item(&format!("edit:{service}"), &t!("Global config file (custom.conf)"))?)?;
                sub.append(&item("open:sites", &t!("Per-project config folder"))?)?;
            }
            "php" => {
                let ext = Submenu::new(app, t!("Extensions"), !current.is_empty())?;
                for (name, enabled) in core::php_extensions(&home.join("bin/php").join(current), &settings) {
                    ext.append(&CheckMenuItem::with_id(app, format!("ext:{name}"), &name, true, enabled, None::<&str>)?)?;
                }
                sub.append(&ext)?;
                sub.append(&item("edit:php", &t!("php.ini (your settings)"))?)?;
            }
            "mysql" => sub.append(&item("edit:mysql", &t!("my.ini (your settings)"))?)?,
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
            sub.append(&item(&format!("svc:restart:{n}"), &t!("Restart"))?)?;
            if !matches!(n, "nginx" | "Apache" | "PHP") {
                sub.append(&item(&format!("svc:stop:{n}"), &t!("Stop (temporarily)"))?)?;
                sub.append(&item(&format!("svc:start:{n}"), &t!("Start"))?)?;
            }
        }
        sub.append(&item(&format!("bin:{service}"), &t!("Open folder"))?)?;
        menu.append(&sub)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&item("toggle", &if running { t!("Stop all") } else { t!("Start all") })?)?;
    if running {
        menu.append(&item("restart", &t!("Restart"))?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let profiles = Submenu::new(app, t!("Profile"), true)?;
    for name in settings.profiles.keys() {
        profiles.append(&item(&format!("profile:{name}"), name)?)?;
    }
    if !settings.profiles.is_empty() {
        profiles.append(&PredefinedMenuItem::separator(app)?)?;
    }
    profiles.append(&item("options:settings", &t!("Manage profiles…"))?)?;
    menu.append(&profiles)?;
    menu.append(&item("terminal", &t!("Terminal"))?)?;
    menu.append(&item("options", &t!("Options…"))?)?;
    menu.append(&item("quit", &t!("Quit"))?)?;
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
            alert(app, e);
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
                    alert(app, e);
                }
            }
        }
        Some(("svc", rest)) => {
            if let Some((action, name)) = rest.split_once(':') {
                let (app, action, name) = (app.clone(), action.to_string(), name.to_string());
                tauri::async_runtime::spawn(async move {
                    report(&app, service_action(app.clone(), name, action).await);
                });
            }
        }
        Some(("ssl", _)) => {
            let on = !app.state::<AppState>().lock().settings.ssl;
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                report(&app, set_ssl(app.clone(), on).await);
            });
        }
        Some(("ext", name)) => {
            let state = app.state::<AppState>();
            // Take the lock once (taking it twice in one expression deadlocks).
            let settings = state.lock().settings.clone();
            let dir = state.home.join("bin/php").join(&settings.php);
            let currently = core::php_extensions(&dir, &settings).iter().any(|(n, on)| n == name && *on);
            let on = !currently;
            let (app, name) = (app.clone(), name.to_string());
            tauri::async_runtime::spawn(async move {
                report(&app, set_php_extension(app.clone(), name, on).await);
            });
        }
        Some(("edit", target)) => {
            if let Err(e) = edit_config(app.state::<AppState>(), target.into()) {
                alert(app, e);
            }
        }
        Some(("bin", service)) => open_target("bin", Some(service.into())),
        Some(("update", _)) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                match check_update(app.clone()).await {
                    Ok(Some(v)) => notice(&app, t!("A new version is ready: v{version}", version = v)),
                    Ok(None) => notice(&app, t!("Locarust is up to date (v{version}).", version = update::CURRENT)),
                    Err(e) => alert(&app, e),
                }
                changed(&app);
            });
        }
        Some(("tool", "catalog")) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                report(&app, refresh_catalog(app.clone()).await);
            });
        }
        Some(("tool", "path")) => {
            let state = app.state::<AppState>();
            let on = !services::on_user_path(&state.home);
            match set_path(state, on) {
                Ok(_) => notice(app, if on { t!("Tools added to PATH.") } else { t!("Tools removed from PATH.") }),
                Err(e) => alert(app, e),
            }
            changed(app);
        }
        Some(("profile", name)) => report(app, apply_profile(app.clone(), name.into())),
        Some(("options", tab)) => {
            show_window(app);
            let _ = app.emit("navigate", json!({ "tab": tab }));
        }
        Some(("tool", "hosts")) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                report(&app, fix_hosts(app.clone()).await);
            });
        }
        _ => match id {
            "show" => show_window(app),
            "toggle" => toggle_services(app),
            "restart" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    match restart(app.clone()).await {
                        Ok(()) => notice(&app, t!("The services were restarted.")),
                        Err(e) => alert(&app, e),
                    }
                });
            }
            "terminal" => {
                if let Err(e) = open_terminal(app.state::<AppState>()) {
                    alert(app, e);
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

/// Every second: restarts a crashed service; stops a stack that keeps crashing and tells the user.
fn watch(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let state = app.state::<AppState>();
        // The lock is held only for the check: changed() takes it again while building the menu.
        let (message, failed) = {
            let mut inner = state.lock();
            let Some(stack) = inner.stack.as_mut() else { continue };
            match stack.watch() {
                Ok(revived) if !revived.is_empty() => {
                    (t!("{names} crashed and was restarted automatically.", names = revived.join(", ")), None)
                }
                Ok(_) => continue,
                Err(e) => (e, inner.stack.take()),
            }
        };
        // A stack that keeps crashing is stopped outside the lock (MySQL takes time to shut down).
        drop(failed);
        alert(&app, message);
        changed(&app);
    }
}

fn main() {
    // Elevated helper mode: edits the hosts entries and exits.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--hosts") {
        std::process::exit(if hosts_helper(&args[1..]).is_ok() { 0 } else { 1 });
    }
    let in_tray = args.iter().any(|a| a == "--tray");
    let home = home();
    let settings = Settings::load(&home);
    let autostart = settings.autostart;
    i18n::set(&home, &settings.lang);

    tauri::Builder::default()
        // A second launch brings the running window forward instead of a new copy.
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
            refresh_catalog, set_service, save_profile, apply_profile, delete_profile, open_terminal, set_path, save_settings, set_project_php, set_logon,
            quick_app, templates, template_versions, backup_project, backup_databases, restore, fix_hosts, open, check_update, install_update,
            languages, translations, set_language
        ])
        .on_window_event(|window, event| {
            // The close button hides to the tray; quitting is in the tray menu.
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
            // Fresh translations from GitHub; picked up by the tray now and the window on its next load.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let state = handle.state::<AppState>();
                if i18n::refresh(&state.home).is_ok() {
                    let lang = state.lock().settings.lang.clone();
                    i18n::set(&state.home, &lang);
                    let _ = refresh_tray(&handle);
                }
            });
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if autostart {
                    if let Err(e) = start(handle.clone()).await {
                        alert(&handle, e);
                    }
                }
                if let Ok(Some(version)) = check_update(handle.clone()).await {
                    notice(&handle, t!("A new version is ready: v{version}", version = version));
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Locarust failed to start");
}
