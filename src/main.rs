#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod apps;
mod archive;
mod backup;
mod cache;
mod casecheck;
mod catalog;
mod dbadmin;
mod deploy;
mod devserver;
mod doctor;
mod core;
mod import;
mod mysql;
mod package;
mod projectcmd;
mod quickapp;
mod services;
mod share;
mod ssl;
mod update;
mod win;

use crate::core::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

type Res<T> = Result<T, String>;

const AUTHOR_URL: &str = "https://comez.dev";
const SPONSOR_URL: &str = "https://www.megabre.com";
const GITHUB_URL: &str = "https://github.com/Locarust/Locarust";

struct Inner {
    settings: Settings,
    stack: Option<Stack>,
    starting: bool,
    update: Option<update::Release>,
    /// Projects shared through a Cloudflare tunnel; stopped with the services.
    shares: HashMap<String, share::Share>,
    /// Dev servers Locarust started (npm run dev…); stopped with the services.
    devs: HashMap<String, devserver::DevServer>,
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
    let pool_ids = s.php_pools(&state.home);
    let pools = pool_ids.len();
    // Projects with a server profile have their own pool, on a version that may already be in use.
    let php_versions = pool_ids.iter().map(|p| pool_version(p)).collect::<std::collections::BTreeSet<_>>().len();
    let apache = s.web == "apache";
    let (web_name, web_version) = if apache { ("Apache", &s.apache) } else { ("nginx", &s.nginx) };
    let mut items = vec![
        json!({ "name": web_name, "role": t!("Web server"), "version": short_version(web_version), "port": s.port.to_string(), "ok": ok(web_name) }),
        json!({
            "name": "PHP",
            "role": match (php_versions, pools) {
                (1, 1) => format!("FastCGI × {PHP_WORKERS}"),
                (1, _) => t!("{count} pools × {workers} workers", count = pools, workers = PHP_WORKERS),
                _ => t!("{count} versions × {workers} workers", count = php_versions, workers = PHP_WORKERS),
            },
            "version": short_version(&s.php),
            "port": format!("{}–{}", s.php_port, s.php_port + pools as u16 * PHP_WORKERS - 1),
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
    let shares = std::mem::take(&mut app.state::<AppState>().lock().shares);
    let devs = std::mem::take(&mut app.state::<AppState>().lock().devs);
    let stack = app.state::<AppState>().lock().stack.take();
    blocking(&app, move |_| {
        drop(shares);
        drop(devs);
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
        let (s, update, shared) = {
            let mut inner = state.lock();
            inner.shares.retain(|_, share| share.alive());
            inner.devs.retain(|_, dev| dev.alive());
            let shared: HashMap<String, String> = inner.shares.iter().map(|(k, v)| (k.clone(), v.url.clone())).collect();
            let running: Vec<String> = inner.devs.keys().cloned().collect();
            (inner.settings.clone(), inner.update.clone(), (shared, running))
        };
        let (shared, running) = shared;
        let mut names = projects(home);
        s.favorites_first(&mut names);
        let tagged = tagged_hosts();
        let list: Vec<Value> = names
            .iter()
            .map(|name| {
                let dir = www_dir(home).join(name);
                json!({
                    "name": name,
                    "favorite": s.favorites.contains(name),
                    "url": s.url(name),
                    "stack": match detect_stack(&dir) { "Static" => t!("Static"), s => s.to_string() },
                    "proxy": s.proxy.get(name),
                    "dev": running.contains(name),
                    "devCommand": s.dev.get(name).cloned().or_else(|| devserver::default_command(&dir)),
                    "php": short_version(s.php_for(name)),
                    "phpFolder": s.php_for(name),
                    "size": dir_size(&dir),
                    "hosts": host_registered(name),
                    "customConf": site_override(home, name, &s.web).is_file(),
                    "share": shared.get(name),
                    "server": deploy::load(home, name).map(|c| format!("{}://{}{}", c.remote.protocol, c.remote.host, c.remote.path)),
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
                "cache": cache::size(home),
            },
            "backups": backup::list(home),
            "staleHosts": tagged.iter().any(|t| !names.iter().any(|n| *t == format!("{n}.{}", tld()))),
            "settings": s.to_json(),
            "versions": {
                "nginx": versions(home, "nginx"),
                "php": versions(home, "php"),
                "mysql": versions(home, "mysql"),
            },
            "runAtLogon": run_at_logon(),
            "tools": { "code": services::vs_code().is_some(), "bash": services::git_bash().is_some() },
            "tld": tld(),
            "wwwDefault": home.join("www"),
            "tlds": TLDS,
            "cron": s.cron.iter().map(|j| json!({ "project": j.project, "every": j.every, "command": j.command })).collect::<Vec<_>>(),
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
    if let Some(t) = settings["tld"].as_str() {
        if !TLDS.contains(&t) {
            return Err(t!("Unknown domain suffix."));
        }
        new.tld = t.into();
        set_tld(t);
    }
    if let Some(w) = settings["www"].as_str() {
        let w = w.trim().replace('/', "\\");
        let w = w.trim_end_matches('\\');
        let default = state.home.join("www").to_string_lossy().to_lowercase();
        new.www = if w.is_empty() || w.to_lowercase() == default {
            String::new()
        } else if w.ends_with(':') {
            format!("{w}\\") // a whole drive keeps its backslash
        } else {
            w.to_string()
        };
        if !new.www.is_empty() {
            if !valid_www(&state.home, &new.www) {
                return Err(t!("Choose a drive or folder that does not contain Locarust itself (for example D:\\ or D:\\Sites)."));
            }
            std::fs::create_dir_all(&new.www).map_err(|e| t!("Could not create {path}: {error}", path = new.www, error = e))?;
        }
    }
    new.save(&state.home)?;
    set_www(&new.www);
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
    catalog["dbadmins"] = dbadmin::list(&state.home, &settings).into();
    catalog["dbadmin"] = settings.dbadmin.clone().into();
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
    // (Database managers are chosen separately: Components → Database manager.)
    let unset = SERVICES.iter().any(|(s, _)| *s == id) && state.lock().settings.version(&id).is_empty();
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
    let msg = blocking(&app, |state| {
        let msg = catalog::refresh(&state.home)?;
        apps::refresh(&state.home)?;
        Ok(msg)
    })
    .await?;
    changed(&app);
    Ok(msg)
}

// ---------- apps ----------

#[tauri::command]
fn apps(state: tauri::State<'_, AppState>) -> Value {
    let lang = state.lock().settings.lang.clone();
    apps::list(&state.home, &lang)
}

/// Saves an installed app's details to Downloads\<project>-credentials.txt and shows it in Explorer.
#[tauri::command]
fn save_credentials(project: String, text: String) -> Res<String> {
    if !valid_name(&project) || text.len() > 16_384 {
        return Err(t!("Invalid project name."));
    }
    let dir = std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let file = dir.join(format!("{project}-credentials.txt"));
    // BOM + CRLF: opens right in every Windows editor.
    std::fs::write(&file, format!("\u{feff}{}", text.replace("\r\n", "\n").replace('\n', "\r\n"))).map_err(|e| format!("{}: {e}", file.display()))?;
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", file.display())).spawn();
    Ok(t!("Saved: {path}", path = file.display()))
}

#[tauri::command]
fn new_password() -> String {
    apps::random_password()
}

/// Installs an app as a new project with progress events; returns the credentials to show.
#[tauri::command]
async fn install_app(
    app: AppHandle,
    id: String,
    name: String,
    title: String,
    user: String,
    email: String,
    password: String,
    php: String,
) -> Res<Value> {
    let emitter = app.clone();
    let (creds, restart_needed) = exclusive(&app, move |state| {
        let settings = state.lock().settings.clone();
        let db = state.db();
        let progress = |pct: Option<u64>, text: String| {
            let _ = emitter.emit("progress", json!({ "pct": pct, "text": text }));
        };
        let req = apps::Request { app: id, name, title, user, email, password, php };
        let creds = apps::install(&state.home, &req, &settings, db.as_ref(), &progress)?;
        let php = creds["php"].as_str().unwrap_or_default().to_string();
        let new_pool = php != settings.php && !settings.php_pools(&state.home).contains(&php);
        {
            let mut inner = state.lock();
            if php != inner.settings.php {
                inner.settings.project_php.insert(req.name.clone(), php);
                inner.settings.save(&state.home)?;
            }
        }
        let running = state.lock().stack.is_some();
        if running && !new_pool {
            if let Some(stack) = state.lock().stack.as_mut() {
                stack.reload_with(&settings.project_php)?;
            }
        }
        // The project is installed either way; a declined hosts prompt is only a warning.
        if let Err(e) = sync_hosts(&state.home) {
            alert(&emitter, e);
        }
        Ok((creds, running && new_pool))
    })
    .await?;
    if restart_needed {
        restart(app.clone()).await?;
    }
    changed(&app);
    Ok(creds)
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

/// Marks or unmarks a project as a favorite (listed first).
#[tauri::command]
fn set_favorite(app: AppHandle, state: tauri::State<'_, AppState>, name: String, on: bool) -> Res<()> {
    if !valid_name(&name) || !www_dir(&state.home).join(&name).is_dir() {
        return Err(t!("Invalid project name."));
    }
    let mut inner = state.lock();
    if on {
        inner.settings.favorites.insert(name);
    } else {
        inner.settings.favorites.remove(&name);
    }
    inner.settings.save(&state.home)?;
    drop(inner);
    let _ = refresh_tray(&app);
    Ok(())
}

// ---------- terminal and PATH ----------

/// tool: "cmd", "bash" or "code"; with a project it opens in that folder with that project's PHP.
#[tauri::command]
fn open_tool(state: tauri::State<'_, AppState>, tool: String, name: Option<String>) -> Res<()> {
    if name.as_deref().is_some_and(|n| !valid_name(n) || !www_dir(&state.home).join(n).is_dir()) {
        return Err(t!("Invalid project name."));
    }
    let settings = state.lock().settings.clone();
    services::open_tool(&state.home, &settings, &tool, name.as_deref())
}

/// Problems that keep a project from opening, each with a one-click fix.
#[tauri::command]
async fn project_doctor(app: AppHandle, name: String) -> Res<Value> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    blocking(&app, move |state| {
        let dir = www_dir(&state.home).join(&name);
        if !dir.is_dir() {
            return Err(t!("Unknown project."));
        }
        let (settings, dev_running) = {
            let mut inner = state.lock();
            inner.devs.retain(|_, dev| dev.alive());
            (inner.settings.clone(), inner.devs.contains_key(&name))
        };
        let db = state.db();
        let databases = db.as_ref().and_then(|d| d.databases().ok()).unwrap_or_default();
        let ctx = doctor::Context {
            db: db.as_ref(),
            databases,
            dev_running,
            dev_command: settings.dev.get(&name).cloned().or_else(|| devserver::default_command(&dir)),
        };
        Ok(Value::Array(doctor::check(&state.home, &settings, &name, &ctx)))
    })
    .await
}

/// Letter-case differences a Linux server would trip over (files and table names).
#[tauri::command]
async fn linux_check(app: AppHandle, name: String) -> Res<Value> {
    blocking(&app, move |state| {
        let db = state.db();
        Ok(Value::Array(doctor::linux_check(&state.home, &name, db.as_ref())?))
    })
    .await
}

/// One zip to upload to a hosting account: files, database with the live address, README.
#[tauri::command]
async fn hosting_package(app: AppHandle, name: String, url: String) -> Res<String> {
    let emitter = app.clone();
    exclusive(&app, move |state| {
        let settings = state.lock().settings.clone();
        let db = state.db();
        let progress = |pct: Option<u64>, text: String| {
            let _ = emitter.emit("progress", json!({ "pct": pct, "text": text }));
        };
        package::build(&state.home, &settings, &name, &url, db.as_ref(), &progress).map(|(_, summary)| summary)
    })
    .await
}

/// A project's server profile as `key = value` lines.
#[tauri::command]
fn server_profile(state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    let s = state.lock().settings.clone();
    let Some(profile) = s.server.get(&name) else { return Ok(String::new()) };
    let mut text = String::new();
    // A profile saved before the server's PHP was kept: the project's own version stands in.
    if !profile.contains_key("php") {
        let version = short_version(s.php_for(&name));
        text = format!("php = {}\n", version.split('.').take(2).collect::<Vec<_>>().join("."));
    }
    text.extend(profile.iter().map(|(k, v)| format!("{k} = {v}\n")));
    Ok(text)
}

/// What differs between this computer and the live server of the project's saved profile.
#[tauri::command]
async fn compat_report(app: AppHandle, name: String) -> Res<Value> {
    blocking(&app, move |state| {
        let settings = state.lock().settings.clone();
        Ok(Value::Array(doctor::compat(&state.home, &settings, &name)?))
    })
    .await
}

/// Writes the server probe (lr-probe.php) to the packages folder and opens it.
#[tauri::command]
fn save_server_probe(state: tauri::State<'_, AppState>) -> Res<()> {
    let dir = package::packages_dir(&state.home);
    let file = dir.join("lr-probe.php");
    write(&file, include_str!("server-probe.php"))?;
    win::shell_open(&dir.to_string_lossy())
}

/// Saves a project's server profile (empty text removes it). true: the services must restart,
/// because the project moves to or from its own PHP pool.
#[tauri::command]
fn set_server_profile(state: tauri::State<'_, AppState>, name: String, text: String) -> Res<Value> {
    if !valid_name(&name) || !www_dir(&state.home).join(&name).is_dir() {
        return Err(t!("Project {name} was not found.", name = name));
    }
    let profile = parse_profile(&text)?;
    let mut settings = state.lock().settings.clone();
    // `php = 8.2`: the project moves to the newest installed 8.2 (the line stays, it is what the
    // compatibility report compares with). Not installed: the project keeps its PHP.
    let mut php_missing = String::new();
    if let Some(minor) = profile.get("php") {
        match doctor::installed_php(&state.home, minor) {
            Some(folder) if folder == settings.php => {
                settings.project_php.remove(&name);
            }
            Some(folder) => {
                settings.project_php.insert(name.clone(), folder);
            }
            None => php_missing = minor.clone(),
        }
    }
    // Extensions the server has that this PHP has neither as a DLL nor built in.
    let missing = profile.get("extensions").map(|list| doctor::missing_extensions(&state.home, &settings, &name, list)).unwrap_or_default();
    if profile.is_empty() {
        settings.server.remove(&name);
    } else {
        settings.server.insert(name.clone(), profile);
    }
    settings.save(&state.home)?;
    let mut inner = state.lock();
    // What PHP is started with: the project's version and the profile without the lines that only describe the server.
    let effect = |s: &Settings| {
        let values = s.server.get(&name).map(|p| p.iter().filter(|(k, _)| !PROFILE_INFO.contains(&k.as_str())).collect::<Vec<_>>());
        (s.project_php.get(&name).cloned(), values.map(|v| v.into_iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>()))
    };
    let changed = effect(&settings) != effect(&inner.settings);
    inner.settings = settings;
    Ok(json!({ "restart": changed && inner.stack.is_some(), "missing": missing, "phpMissing": php_missing }))
}

/// Runs a doctor fix that has no command of its own (.env, database, DB_PORT).
#[tauri::command]
async fn doctor_fix(app: AppHandle, name: String, action: String) -> Res<String> {
    exclusive(&app, move |state| {
        let settings = state.lock().settings.clone();
        let db = state.db();
        doctor::fix(&state.home, &settings, &name, &action, db.as_ref())
    })
    .await
}

/// Ready commands for a project: npm and Composer scripts, Artisan, Symfony console.
#[tauri::command]
fn project_commands(state: tauri::State<'_, AppState>, name: String) -> Res<Value> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    let list = projectcmd::list(&www_dir(&state.home).join(&name));
    Ok(list.into_iter().map(|(group, command)| json!({ "group": group, "command": command })).collect())
}

/// Runs a command in a console window in the project folder.
#[tauri::command]
fn run_project_command(state: tauri::State<'_, AppState>, name: String, command: String) -> Res<()> {
    let settings = state.lock().settings.clone();
    projectcmd::run(&state.home, &settings, &name, &command)
}

// ---------- publishing over FTP / FTPS / SFTP ----------

fn deploy_progress(app: &AppHandle) -> impl Fn(Option<u64>, String) + use<> {
    let app = app.clone();
    move |pct, text| {
        let _ = app.emit("deploy-progress", json!({ "pct": pct, "text": text }));
    }
}

fn checked_remote(mut remote: deploy::Remote) -> Res<deploy::Remote> {
    if remote.port == 0 {
        remote.port = if remote.protocol == "sftp" { 22 } else { 21 };
    }
    remote.host = remote.host.trim().to_string();
    remote.path = format!("/{}", remote.path.trim().trim_matches('/'));
    deploy::validate(&remote)?;
    Ok(remote)
}

#[tauri::command]
fn deploy_info(state: tauri::State<'_, AppState>, name: String) -> Value {
    match deploy::load(&state.home, &name) {
        Some(c) => json!({ "remote": c.remote, "hasPassword": deploy::has_secret(&state.home, &name), "synced": c.files.len() }),
        None => Value::Null,
    }
}

#[tauri::command]
async fn deploy_save(app: AppHandle, name: String, remote: deploy::Remote, password: Option<String>) -> Res<String> {
    let remote = checked_remote(remote)?;
    exclusive(&app, move |state| deploy::configure(&state.home, &name, remote, password.as_deref())).await
}

#[tauri::command]
fn deploy_forget(state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    deploy::forget(&state.home, &name);
    Ok(t!("The server connection was removed."))
}

#[tauri::command]
async fn deploy_status(app: AppHandle, name: String) -> Res<Vec<Value>> {
    let progress = deploy_progress(&app);
    exclusive(&app, move |state| deploy::status(&state.home, &name, &progress)).await
}

#[tauri::command]
async fn deploy_publish(app: AppHandle, name: String, paths: Vec<String>) -> Res<String> {
    let progress = deploy_progress(&app);
    exclusive(&app, move |state| deploy::publish(&state.home, &name, &paths, &progress)).await
}

#[tauri::command]
async fn deploy_download(app: AppHandle, name: String, paths: Vec<String>) -> Res<String> {
    let progress = deploy_progress(&app);
    let result = exclusive(&app, move |state| deploy::download(&state.home, &name, &paths, &progress)).await;
    changed(&app);
    result
}

/// A new project downloaded from a server.
#[tauri::command]
async fn deploy_clone(app: AppHandle, name: String, remote: deploy::Remote, password: String) -> Res<String> {
    let remote = checked_remote(remote)?;
    let progress = deploy_progress(&app);
    let emitter = app.clone();
    let result = exclusive(&app, move |state| {
        let msg = deploy::clone(&state.home, &name, remote, &password, &progress)?;
        if let Err(e) = sync_hosts(&state.home) {
            alert(&emitter, e);
        }
        Ok(msg)
    })
    .await;
    changed(&app);
    result
}

// ---------- cloning from Laragon, XAMPP, WampServer ----------

/// Laragon, XAMPP and WampServer installs found on this computer.
#[tauri::command]
async fn import_sources(app: AppHandle) -> Res<Value> {
    blocking(&app, |_| Ok(json!(import::detect()))).await
}

/// A Windows dialog through PowerShell (no extra dependency): `make` builds $d, whose result is
/// `field`. The title and start folder go in as environment variables, never into the script text.
fn windows_dialog(make: &str, field: &str, title: String, start: &str) -> Res<Option<String>> {
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; [Console]::OutputEncoding = [Text.Encoding]::UTF8; {make}; \
         $owner = New-Object System.Windows.Forms.Form -Property @{{ TopMost = $true }}; \
         if ($d.ShowDialog($owner) -eq 'OK') {{ [Console]::Out.Write($d.{field}) }}"
    );
    let out = hidden(
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .env("LR_TITLE", title)
            .env("LR_START", start),
    )
    .output()
    .map_err(|e| format!("powershell: {e}"))?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!path.is_empty()).then_some(path))
}

/// Windows' own folder picker. None when cancelled.
#[tauri::command]
async fn pick_folder(app: AppHandle, start: String, projects: Option<bool>) -> Res<Option<String>> {
    let projects = projects == Some(true);
    blocking(&app, move |_| {
        windows_dialog(
            &format!(
                "$d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = $env:LR_TITLE; $d.ShowNewFolderButton = ${projects}; \
                 if ($env:LR_START -and (Test-Path -LiteralPath $env:LR_START)) {{ $d.SelectedPath = $env:LR_START }}"
            ),
            "SelectedPath",
            if projects { t!("Choose the folder for your projects") } else { t!("Choose the folder the program is installed in") },
            &start,
        )
    })
    .await
}

/// Picks an SQL dump (.sql, .sql.gz or .zip) and imports it into the project's database; an existing
/// database is backed up first. None when the dialog is cancelled.
#[tauri::command]
async fn import_sql(app: AppHandle, name: String) -> Res<Option<String>> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    let file = blocking(&app, |_| {
        windows_dialog(
            "$d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = $env:LR_TITLE; $d.Filter = 'SQL (*.sql, *.sql.gz, *.zip)|*.sql;*.gz;*.zip'",
            "FileName",
            t!("Choose the SQL file to import"),
            "",
        )
    })
    .await?;
    let Some(file) = file.map(PathBuf::from) else { return Ok(None) };
    exclusive(&app, move |state| {
        let (db, database) = project_db_of(state, &name)?;
        let backup = if db.databases()?.contains(&database) {
            Some(backup::backup_database(&state.home, &db, &database)?)
        } else {
            db.create(&database)?;
            None
        };
        let sql = mysql::plain_dump(&state.home, &file)?;
        let result = db.import_into(&database, &sql);
        let _ = std::fs::remove_dir_all(state.home.join("temp/sql-import"));
        result?;
        let shown = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Some(match backup {
            Some(b) => t!("{file} imported into {name} (backed up first: {backup}).", file = shown, name = database, backup = b.file_name().unwrap_or_default().to_string_lossy()),
            None => t!("{file} imported into {name}.", file = shown, name = database),
        }))
    })
    .await
    .inspect(|_| changed(&app))
}

/// What an install holds: projects (with their PHP and database), database servers and databases.
#[tauri::command]
async fn import_scan(app: AppHandle, root: String) -> Res<Value> {
    blocking(&app, move |state| {
        let mut scan = import::scan_json(&state.home, std::path::Path::new(root.trim()))?;
        let s = state.lock().settings.clone();
        let running = state.db().is_some();
        scan["target"] = json!({ "mysql": s.mysql, "running": running, "php": s.php, "port": s.db_port });
        Ok(scan)
    })
    .await
}

/// Clones the chosen projects and databases; the source install is only read.
#[tauri::command]
async fn import_run(app: AppHandle, plan: import::Plan) -> Res<Value> {
    let emitter = app.clone();
    let (outcome, restart_needed) = exclusive(&app, move |state| {
        let settings = state.lock().settings.clone();
        let db = state.db();
        let progress = |pct: Option<u64>, text: String| {
            let _ = emitter.emit("import-progress", json!({ "pct": pct, "text": text }));
        };
        let outcome = import::run(&state.home, &settings, db.as_ref(), &plan, &progress)?;
        let pools = settings.php_pools(&state.home);
        let new_pool = outcome.project_php.values().any(|v| !pools.contains(v));
        let project_php = {
            let mut inner = state.lock();
            inner.settings.project_php.extend(outcome.project_php.clone());
            inner.settings.save(&state.home)?;
            inner.settings.project_php.clone()
        };
        let running = state.lock().stack.is_some();
        if running && !new_pool {
            if let Some(stack) = state.lock().stack.as_mut() {
                stack.reload_with(&project_php)?;
            }
        }
        if !plan.projects.is_empty() {
            if let Err(e) = sync_hosts(&state.home) {
                alert(&emitter, e);
            }
        }
        Ok((outcome, running && new_pool))
    })
    .await?;
    if restart_needed {
        restart(app.clone()).await?;
    }
    changed(&app);
    Ok(json!({ "report": outcome.report, "file": outcome.file.display().to_string() }))
}

// ---------- database manager and root password ----------

/// Opens the chosen database manager, on the project's database when a project is named.
#[tauri::command]
async fn open_db(app: AppHandle, name: Option<String>) -> Res<String> {
    blocking(&app, move |state| {
        let s = state.lock().settings.clone();
        if s.mysql.is_empty() || state.db().is_none() {
            return Err(t!("Start the services for database tasks (MySQL/MariaDB must be on)."));
        }
        let database = name.filter(|n| valid_name(n)).map(|n| mysql::db_name(&n));
        dbadmin::open(&state.home, &s, database.as_deref())
    })
    .await
}

/// Chooses the database manager ("" = none). A web one must be downloaded first.
#[tauri::command]
fn set_dbadmin(app: AppHandle, state: tauri::State<'_, AppState>, id: String) -> Res<String> {
    if !id.is_empty() && !DB_ADMINS.contains(&id.as_str()) {
        return Err(t!("Unknown database manager."));
    }
    let mut inner = state.lock();
    inner.settings.dbadmin = id.clone();
    inner.settings.save(&state.home)?;
    drop(inner);
    changed(&app);
    Ok(if id.is_empty() { t!("No database manager selected.") } else { t!("{name} opens your databases.", name = dbadmin::name(&id)) })
}

/// Changes root's password on the running MySQL/MariaDB and everywhere Locarust uses it.
#[tauri::command]
async fn set_db_password(app: AppHandle, password: String) -> Res<String> {
    if !valid_db_password(&password) {
        return Err(t!("The password may not contain spaces, quotes, backslashes or |."));
    }
    exclusive(&app, move |state| {
        let db = state.db().ok_or_else(|| t!("Start the services for database tasks (MySQL/MariaDB must be on)."))?;
        db.set_password(&password)?;
        let settings = {
            let mut inner = state.lock();
            inner.settings.db_password = password.clone();
            if let Some(stack) = inner.stack.as_mut() {
                stack.set_db_password(&password);
            }
            inner.settings.clone()
        };
        settings.save(&state.home)?;
        dbadmin::sync(&state.home, &settings)?;
        Ok(if password.is_empty() {
            t!("The root password was removed.")
        } else {
            t!("The root password was changed. Projects that connect as root (wp-config.php, .env) need the new password.")
        })
    })
    .await
}

// ---------- port doctor ----------

/// Every port Locarust needs with the settings now: free, held by Locarust, or held by another
/// program (with its name and a free port to use instead).
#[tauri::command]
async fn port_doctor(app: AppHandle) -> Res<Value> {
    blocking(&app, |state| {
        let s = state.lock().settings.clone();
        let ours = state.home.join("bin").to_string_lossy().to_lowercase();
        let pools = s.php_pools(&state.home).len().max(1) as u16;
        let wanted = [
            ("port", 1, true),
            ("https_port", 1, s.any_https()),
            ("php_port", pools * PHP_WORKERS, true),
            ("db_port", 1, !s.mysql.is_empty()),
            ("pg_port", 1, !s.postgresql.is_empty()),
            ("redis_port", 1, !s.redis.is_empty()),
            ("memcached_port", 1, !s.memcached.is_empty()),
            ("mail_port", 1, !s.mailpit.is_empty()),
            ("smtp_port", 1, !s.mailpit.is_empty()),
        ];
        let taken: Vec<u16> = PORTS.iter().map(|(k, _)| s.port_of(k)).collect();
        let free = |p: u16| win::port_owner(p).is_none() && !port_busy(p);
        let mut rows = Vec::new();
        for (key, count, _) in wanted.into_iter().filter(|w| w.2) {
            let first = s.port_of(key);
            let holder = (first..first.saturating_add(count)).find_map(|p| win::port_user(p).map(|u| (p, u)));
            let (status, program, pid, port) = match &holder {
                None => ("free", String::new(), 0, first),
                Some((p, (pid, name))) => {
                    let mine = win::exe_path(*pid).is_some_and(|e| e.to_string_lossy().to_lowercase().starts_with(&ours));
                    (if mine { "ours" } else { "busy" }, name.clone(), *pid, *p)
                }
            };
            // A free run of `count` ports, starting from the usual alternatives.
            let suggestion = if status == "busy" {
                let start = match key {
                    "port" => 8080,
                    "https_port" => 8443,
                    _ => first.saturating_add(count),
                };
                (start..u16::MAX - count).find(|p| (*p..p + count).all(|q| free(q) && !taken.contains(&q)))
            } else {
                None
            };
            rows.push(json!({ "key": key, "port": port, "status": status, "program": program, "pid": pid, "suggestion": suggestion }));
        }
        Ok(Value::Array(rows))
    })
    .await
}

// ---------- logs ----------

fn log_file(home: &std::path::Path, name: &str) -> Res<PathBuf> {
    let ok = name.ends_with(".log") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    let path = home.join("logs").join(name);
    if ok && path.is_file() { Ok(path) } else { Err(t!("Unknown log file.")) }
}

#[tauri::command]
fn logs(state: tauri::State<'_, AppState>) -> Value {
    let mut list: Vec<Value> = std::fs::read_dir(state.home.join("logs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let size = e.metadata().ok().filter(|m| m.is_file())?.len();
            log_file(&state.home, &name).ok().map(|_| json!({ "name": name, "size": size }))
        })
        .collect();
    list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Value::Array(list)
}

/// The end of a log file (last 256 KB), read while the service keeps writing to it.
#[tauri::command]
fn log_tail(state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    use std::io::{Read, Seek, SeekFrom};
    let path = log_file(&state.home, &name)?;
    let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(256 * 1024);
    file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    // Cut a partial first line.
    Ok(if start > 0 { text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default() } else { text.into_owned() })
}

// ---------- scheduled tasks ----------

#[tauri::command]
fn save_cron(state: tauri::State<'_, AppState>, jobs: Vec<CronJob>) -> Res<()> {
    if let Some(bad) = jobs.iter().find(|j| !j.valid()) {
        return Err(t!("Invalid scheduled task: {command}", command = bad.command));
    }
    let mut inner = state.lock();
    inner.settings.cron = jobs;
    inner.settings.save(&state.home)
}

/// Once a minute while the services run: starts the tasks that are due, each in its project
/// folder with that project's PHP; output goes to logs\cron.log. A task still running is not started again.
fn cron(app: AppHandle) {
    use std::io::Write;
    let mut running: BTreeMap<usize, std::process::Child> = BTreeMap::new();
    loop {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        std::thread::sleep(Duration::from_secs(60 - now.as_secs() % 60));
        let minute = now.as_secs() / 60 + 1;
        let state = app.state::<AppState>();
        let (settings, on) = {
            let inner = state.lock();
            (inner.settings.clone(), inner.stack.is_some())
        };
        running.retain(|_, child| matches!(child.try_wait(), Ok(None)));
        if !on {
            continue;
        }
        for (i, job) in settings.cron.iter().enumerate() {
            let dir = www_dir(&state.home).join(&job.project);
            if minute % job.every as u64 != 0 || running.contains_key(&i) || !dir.is_dir() {
                continue;
            }
            let log = state.home.join("logs/cron.log");
            let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&log) else { continue };
            let _ = writeln!(file, "[{}] {}: {}", win::stamp(), job.project, job.command);
            let (Ok(out), Ok(err)) = (file.try_clone(), file.try_clone()) else { continue };
            let Ok(path) = services::project_path(&state.home, &settings, Some(&job.project)) else { continue };
            // As typed: /S strips only the outer quotes, so the command's own quotes reach cmd intact.
            use std::os::windows::process::CommandExt;
            let child = hidden(std::process::Command::new("cmd.exe").args(["/D", "/S", "/C"]).raw_arg(format!("\"{}\"", job.command)))
                .current_dir(&dir)
                .env("PATH", path)
                .stdin(std::process::Stdio::null())
                .stdout(out)
                .stderr(err)
                .spawn();
            match child {
                Ok(c) => {
                    running.insert(i, c);
                }
                Err(e) => {
                    let _ = writeln!(file, "  {e}");
                }
            }
        }
    }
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
    if on {
        ssl::firefox_use_windows_roots();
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

/// Every project's HTTPS state and certificate date (LR Tools → SSL).
#[tauri::command]
async fn ssl_projects(app: AppHandle) -> Res<Value> {
    blocking(&app, |state| {
        let s = state.lock().settings.clone();
        let list: Vec<Value> = projects(&state.home)
            .into_iter()
            .map(|name| {
                let (crt, _) = ssl::site_files(&state.home, &name);
                let made = std::fs::metadata(&crt)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs());
                let own = site_override(&state.home, &name, &s.web).is_file();
                json!({ "name": name, "on": s.https(&name), "url": s.url(&name), "made": made, "own": own })
            })
            .collect();
        Ok(json!({ "all": s.ssl, "caTrusted": ssl::ca_trusted(), "projects": list }))
    })
    .await
}

/// Regenerates the web server config when the services run (certificates are made there too).
fn reload_web(state: &AppState) -> Res<()> {
    match state.lock().stack.as_mut() {
        Some(stack) => stack.reload(),
        None => Ok(()),
    }
}

/// Sends a project's address to a local dev server on `port` instead of PHP; 0 turns it off.
#[tauri::command]
async fn set_project_proxy(app: AppHandle, name: String, port: u16) -> Res<String> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    let n = name.clone();
    let own_conf = blocking(&app, move |state| {
        if !www_dir(&state.home).join(&n).is_dir() {
            return Err(t!("Unknown project."));
        }
        {
            let mut inner = state.lock();
            let mut s = inner.settings.clone();
            if port != 0 && (port == s.port || port == s.https_port) {
                return Err(t!("Port {port} is the web server's own port; use the dev server's port.", port = port));
            }
            if port == 0 { s.proxy.remove(&n) } else { s.proxy.insert(n.clone(), port) };
            s.save(&state.home)?;
            if let Some(stack) = inner.stack.as_mut() {
                stack.set_proxy(&s.proxy);
            }
            inner.settings = s;
        }
        reload_web(state)?;
        let web = state.lock().settings.web.clone();
        Ok(site_override(&state.home, &n, &web).is_file())
    })
    .await?;
    changed(&app);
    if own_conf && port != 0 {
        return Ok(t!("{name} uses its own config file (etc\\sites); the proxy applies once it is back to the generated config.", name = name));
    }
    Ok(if port == 0 {
        t!("{name} runs on PHP again.", name = name)
    } else {
        t!("{name} now goes to the dev server on port {port}.", name = name, port = port)
    })
}

/// HTTPS for one project while the global switch is off.
#[tauri::command]
async fn set_project_ssl(app: AppHandle, name: String, on: bool) -> Res<String> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    if on && !ssl::ca_trusted() {
        blocking(&app, |state| ssl::trust_ca(&state.home)).await?;
    }
    let n = name.clone();
    blocking(&app, move |state| {
        {
            let mut inner = state.lock();
            let mut s = inner.settings.clone();
            if on { s.ssl_projects.insert(n.clone()) } else { s.ssl_projects.remove(&n) };
            s.save(&state.home)?;
            if let Some(stack) = inner.stack.as_mut() {
                stack.set_ssl_projects(&s.ssl_projects);
            }
            inner.settings = s;
        }
        if on {
            ssl::firefox_use_windows_roots();
            ssl::ensure_all(&state.home, &[n])?;
        }
        reload_web(state)
    })
    .await?;
    changed(&app);
    Ok(if on { t!("{name} now opens with https://.", name = name) } else { t!("HTTPS is off for {name}.", name = name) })
}

/// Throws the project's certificate away and makes a new one.
#[tauri::command]
async fn renew_cert(app: AppHandle, name: String) -> Res<String> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    let n = name.clone();
    blocking(&app, move |state| {
        let (crt, key) = ssl::site_files(&state.home, &n);
        let _ = (std::fs::remove_file(crt), std::fs::remove_file(key));
        ssl::ensure_all(&state.home, &[n])?;
        reload_web(state)
    })
    .await?;
    changed(&app);
    Ok(t!("A new certificate was made for {name}.", name = name))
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
        // A project with its own account signs in with it; otherwise with root.
        let own = exists && db.has_project_user(&database);
        Ok(json!({
            "available": true, "exists": exists, "name": database,
            "server": format!("127.0.0.1:{}", settings.db_port), "user": if own { database.as_str() } else { "root" },
            "own": own, "rootPassword": !settings.db_password.is_empty(), "canOwn": mysql::project_user(&database).is_some(),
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
        db.drop_project_user(&database);
        Ok(t!("{name} deleted (backed up first: {file}).", name = database, file = backup.file_name().unwrap_or_default().to_string_lossy()))
    })
    .await
    .inspect(|_| changed(&app))
}

/// Gives the project's database its own account (named like the database, rights on that
/// database only) with this password, or changes the password of the account it has. The
/// project's .env / wp-config.php follow when asked and when they name this database.
#[tauri::command]
async fn set_project_db_password(app: AppHandle, name: String, password: String, update_files: bool) -> Res<String> {
    exclusive(&app, move |state| {
        let (db, database) = project_db_of(state, &name)?;
        if !db.databases()?.contains(&database) {
            return Err(t!("{name} does not exist.", name = database));
        }
        let user = db.set_project_user(&database, &password)?;
        let conf = import::db_config(&www_dir(&state.home).join(&name)).filter(|c| update_files && c.database == database);
        Ok(match conf {
            Some(conf) => t!("Database user {user} has the new password; {file} was updated.", user = user, file = import::set_login(&conf, &user, &password)?),
            None => t!("Database user {user} has the new password. Use it in the project's settings (DB_USERNAME / DB_PASSWORD, wp-config.php…).", user = user),
        })
    })
    .await
}

// ---------- editing config files in Notepad ----------

fn notepad(path: &std::path::Path) -> Res<()> {
    std::process::Command::new("notepad.exe").arg(path).spawn().map(|_| ()).map_err(|e| t!("Could not open Notepad: {error}", error = e))
}

/// Opens the project's web server config for editing. The first time, the current generated
/// block is copied to etc/sites/<project>.<web>.conf; from then on Locarust never overwrites it.
#[tauri::command]
fn edit_site_conf(state: tauri::State<'_, AppState>, name: String) -> Res<String> {
    if !valid_name(&name) || !www_dir(&state.home).join(&name).is_dir() {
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
    let ioncube = json!({ "name": "ioncube", "label": "ionCube Loader", "on": s.php_ext.get("ioncube") == Some(&true) });
    let xdebug = json!({ "name": "xdebug", "label": "Xdebug", "on": s.php_ext.get("xdebug") == Some(&true) });
    [ioncube, xdebug]
        .into_iter()
        .chain(core::php_extensions(&dir, &s).into_iter().filter(|(name, _)| name != "xdebug").map(|(name, on)| json!({ "name": name, "on": on })))
        .collect()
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
    // ionCube and Xdebug are not shipped with PHP: fetch them for every installed version first.
    let mut missing = Vec::new();
    if (name == "ioncube" || name == "xdebug") && on {
        let xdebug = name == "xdebug";
        missing = blocking(&app, move |state| {
            Ok(versions(&state.home, "php")
                .into_iter()
                .filter_map(|v| if xdebug { services::ensure_xdebug(&state.home, &v) } else { services::ensure_ioncube(&state.home, &v) }.err())
                .collect::<Vec<_>>())
        })
        .await?;
    }
    if running {
        restart(app.clone()).await?;
    }
    changed(&app);
    let msg = if on { t!("{name} enabled.", name = name) } else { t!("{name} disabled.", name = name) };
    Ok(if missing.is_empty() { msg } else { format!("{msg} {}", missing.join(" ")) })
}

// ---------- basic settings (php.ini, my.ini, nginx, Apache) ----------

/// "php:<installed folder>", "mysql", "nginx" or "apache".
fn conf_section_ok(home: &std::path::Path, section: &str) -> bool {
    match section.split_once(':') {
        Some(("php", folder)) => versions(home, "php").iter().any(|v| v == folder),
        None => CONF_SECTIONS.contains(&section),
        _ => false,
    }
}

#[tauri::command]
fn conf(state: tauri::State<'_, AppState>, section: String) -> Res<Value> {
    if !conf_section_ok(&state.home, &section) {
        return Err(t!("Unknown config file."));
    }
    let s = state.lock().settings.clone();
    let fields: Vec<Value> =
        s.conf_values(&section).into_iter().map(|(key, value, default)| json!({ "key": key, "value": value, "default": default })).collect();
    Ok(json!({ "fields": fields, "extra": s.conf_extra(&section) }))
}

/// Saves a section; values equal to the default are not stored. true: running services must restart.
#[tauri::command]
fn set_conf(state: tauri::State<'_, AppState>, section: String, values: BTreeMap<String, String>, extra: String) -> Res<bool> {
    if !conf_section_ok(&state.home, &section) {
        return Err(t!("Unknown config file."));
    }
    let mut inner = state.lock();
    let mut s = inner.settings.clone();
    let mut stored = BTreeMap::new();
    for (key, _, default) in s.conf_values(&section) {
        let Some(value) = values.get(key).map(|v| v.trim()) else { continue };
        if !valid_conf_value(value) {
            return Err(t!("Invalid value for {key}: letters, digits and . _ : / + - only.", key = key));
        }
        if value != default {
            stored.insert(key.to_string(), value.to_string());
        }
    }
    if !extra.trim().is_empty() {
        stored.insert("extra".into(), extra.replace("\r\n", "\n").trim().to_string());
    }
    if stored.is_empty() {
        s.conf.remove(&section);
    } else {
        s.conf.insert(section, stored);
    }
    s.save(&state.home)?;
    let changed = s != inner.settings;
    inner.settings = s;
    Ok(changed && inner.stack.is_some())
}

/// Changes the project's PHP version; empty = default. true: the services must restart.
#[tauri::command]
fn set_project_php(state: tauri::State<'_, AppState>, name: String, php: String) -> Res<bool> {
    if !valid_name(&name) || !www_dir(&state.home).join(&name).is_dir() {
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
async fn quick_app(app: AppHandle, template: String, name: String, version: String, php: String, with_db: bool, repo: String) -> Res<String> {
    let emitter = app.clone();
    let (msg, restart_needed) = exclusive(&app, move |state| {
        let mut settings = state.lock().settings.clone();
        if !php.is_empty() && php != settings.php {
            settings.project_php.insert(name.clone(), php.clone());
        }
        let req = quickapp::Request { php: settings.php_for(&name).to_string(), template, name, version, with_db, repo: repo.trim().to_string() };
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
                stack.reload_with(&settings.project_php)?;
            }
        }
        // The project is installed either way; a declined hosts prompt is only a warning.
        if let Err(e) = sync_hosts(&state.home) {
            alert(&emitter, e);
        }
        Ok((msg, running && new_pool))
    })
    .await?;
    if restart_needed {
        restart(app.clone()).await?;
    }
    changed(&app);
    Ok(msg)
}

/// Deletes a project. A backup (files + database) is always taken first, so a wrong click loses nothing.
/// Also removes its database (when asked), PHP choice, web server override, certificate and hosts entry.
#[tauri::command]
async fn delete_project(app: AppHandle, name: String, with_db: bool) -> Res<String> {
    let emitter = app.clone();
    exclusive(&app, move |state| {
        let dir = www_dir(&state.home).join(&name);
        if !valid_name(&name) || !dir.is_dir() {
            return Err(t!("Project {name} was not found.", name = name));
        }
        // A running dev server keeps files open in the folder.
        let dev = state.lock().devs.remove(&name);
        drop(dev);
        let db = state.db();
        let progress = |pct: Option<u64>, text: String| {
            let _ = emitter.emit("progress", json!({ "pct": pct, "text": text }));
        };
        let backup = backup::backup_project(&state.home, &name, db.as_ref(), &progress)?;
        std::fs::remove_dir_all(&dir).map_err(|e| t!("Could not delete {path}: {error}", path = dir.display(), error = e))?;
        deploy::forget(&state.home, &name);
        if let (true, Some(db)) = (with_db, &db) {
            let database = mysql::db_name(&name);
            if db.databases()?.contains(&database) {
                db.query(&format!("DROP DATABASE `{database}`"))?;
                db.drop_project_user(&database);
            }
        }
        for web in ["nginx", "apache"] {
            let _ = std::fs::remove_file(site_override(&state.home, &name, web));
        }
        let (crt, key) = ssl::site_files(&state.home, &name);
        let _ = (std::fs::remove_file(crt), std::fs::remove_file(key));
        {
            let mut inner = state.lock();
            if inner.settings.project_php.remove(&name).is_some() | inner.settings.ssl_projects.remove(&name) | inner.settings.proxy.remove(&name).is_some() | inner.settings.dev.remove(&name).is_some() | inner.settings.server.remove(&name).is_some() | inner.settings.favorites.remove(&name) {
                inner.settings.save(&state.home)?;
            }
        }
        // The PHP pool list is unchanged by a delete, so a reload is enough.
        if let Some(stack) = state.lock().stack.as_mut() {
            stack.reload()?;
        }
        let file = backup.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(match sync_hosts(&state.home) {
            Ok(_) => t!("{name} deleted (backed up first: {file}).", name = name, file = file),
            Err(e) => format!("{} {e}", t!("{name} deleted (backed up first: {file}).", name = name, file = file)),
        })
    })
    .await
    .inspect(|_| changed(&app))
}

/// Empties cache/ (downloaded archives and Composer packages); they are fetched again when needed.
#[tauri::command]
async fn clear_cache(app: AppHandle) -> Res<String> {
    exclusive(&app, |state| cache::clear(&state.home).map(|_| t!("The download cache was emptied."))).await
}

#[tauri::command]
fn templates() -> Value {
    let name = |t: &quickapp::Template| match t.id {
        "blank" => t!("Blank PHP"),
        "git" => t!("From a Git repository"),
        _ => t.name.to_string(),
    };
    quickapp::TEMPLATES.iter().map(|t| json!({ "id": t.id, "name": name(t), "db": t.needs_db })).collect()
}

/// Versions the user can pick for a template (needs internet), newest first.
#[tauri::command]
async fn template_versions(app: AppHandle, template: String) -> Res<Value> {
    let list = blocking(&app, move |_| quickapp::versions(&template)).await?;
    Ok(list.into_iter().map(|(value, label)| json!({ "value": value, "label": label })).collect())
}

/// Opens a public https address for the project through a Cloudflare quick tunnel.
#[tauri::command]
async fn share_project(app: AppHandle, name: String) -> Res<String> {
    let emitter = app.clone();
    let url = blocking(&app, move |state| {
        let existing = {
            let mut inner = state.lock();
            inner.shares.retain(|_, share| share.alive());
            inner.shares.get(&name).map(|share| share.url.clone())
        };
        if let Some(url) = existing {
            return Ok(url);
        }
        if state.lock().stack.is_none() {
            return Err(t!("Start the services first."));
        }
        let settings = state.lock().settings.clone();
        let progress = |pct: Option<u64>, text: String| {
            let _ = emitter.emit("progress", json!({ "pct": pct, "text": text }));
        };
        let share = share::start(&state.home, &settings, &name, &progress)?;
        let url = share.url.clone();
        state.lock().shares.insert(name, share);
        Ok(url)
    })
    .await?;
    changed(&app);
    Ok(url)
}

#[tauri::command]
async fn unshare_project(app: AppHandle, name: String) -> Res<()> {
    let share = app.state::<AppState>().lock().shares.remove(&name);
    blocking(&app, move |_| {
        drop(share);
        Ok(())
    })
    .await?;
    changed(&app);
    Ok(())
}

/// Starts the project's dev server and points its address at the port it prints.
/// `command` is remembered when it differs from the package.json default.
#[tauri::command]
async fn start_dev(app: AppHandle, name: String, command: String) -> Res<String> {
    if !valid_name(&name) {
        return Err(t!("Invalid project name."));
    }
    let command = command.trim().to_string();
    let n = name.clone();
    let port = blocking(&app, move |state| {
        let dir = www_dir(&state.home).join(&n);
        let old = {
            let mut inner = state.lock();
            inner.devs.retain(|_, dev| dev.alive());
            inner.devs.remove(&n)
        };
        drop(old);
        let mut s = state.lock().settings.clone();
        let default = devserver::default_command(&dir);
        if command.is_empty() || Some(&command) == default.as_ref() {
            s.dev.remove(&n);
        } else {
            s.dev.insert(n.clone(), command.clone());
        }
        let command = if command.is_empty() { default.unwrap_or_default() } else { command };
        let configured = s.proxy.get(&n).copied();
        let server = devserver::start(&state.home, &s, &n, &command, configured)?;
        let port = server.port;
        if let Some(p) = port.filter(|p| Some(*p) != configured && *p != s.port && *p != s.https_port) {
            s.proxy.insert(n.clone(), p);
        }
        let proxy_changed = s.proxy != state.lock().settings.proxy;
        s.save(&state.home)?;
        {
            let mut inner = state.lock();
            if let Some(stack) = inner.stack.as_mut() {
                stack.set_proxy(&s.proxy);
            }
            inner.settings = s;
            inner.devs.insert(n.clone(), server);
        }
        if proxy_changed {
            reload_web(state)?;
        }
        Ok(port)
    })
    .await?;
    changed(&app);
    let host = format!("{name}.{}", tld());
    Ok(match port {
        Some(port) => t!("The dev server is running on port {port}; {host} goes to it.", port = port, host = host),
        None => t!("The dev server started but did not print its port (logs\\dev-{name}.log); enter it under Proxy.", name = name),
    })
}

#[tauri::command]
async fn stop_dev(app: AppHandle, name: String) -> Res<()> {
    let dev = app.state::<AppState>().lock().devs.remove(&name);
    blocking(&app, move |_| {
        drop(dev);
        Ok(())
    })
    .await?;
    changed(&app);
    Ok(())
}

#[tauri::command]
async fn backup_project(app: AppHandle, name: String) -> Res<String> {
    let emitter = app.clone();
    exclusive(&app, move |state| {
        let db = state.db();
        let progress = |pct: Option<u64>, text: String| {
            let _ = emitter.emit("progress", json!({ "pct": pct, "text": text }));
        };
        let out = backup::backup_project(&state.home, &name, db.as_ref(), &progress)?;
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
        ("www", _) => folder(www_dir(home)),
        ("logs" | "etc", _) => folder(home.join(&target)),
        ("backups", _) => folder(backup::backups_dir(home)),
        ("packages", _) => folder(package::packages_dir(home)),
        ("sites", _) => folder(home.join("etc/sites")),
        ("ssl", _) => folder(ssl::ssl_dir(home)),
        ("bin", Some(n)) if SERVICES.iter().any(|(s, _)| *s == n) => folder(home.join("bin").join(n)),
        ("folder", Some(n)) if valid_name(&n) => www_dir(home).join(n).into_os_string(),
        ("site", Some(n)) if valid_name(&n) => state.lock().settings.url(&n).into(),
        ("mailpit", _) => format!("http://127.0.0.1:{}/", state.lock().settings.mail_port).into(),
        ("release", _) => {
            let page = state.lock().update.as_ref().map(|r| r.page.clone());
            page.ok_or_else(|| t!("No update information."))?.into()
        }
        // Only local project addresses (an installed app's admin page) and shared tunnel addresses.
        ("url", Some(u)) if (u.starts_with("http://") || u.starts_with("https://"))
            && u.split('/').nth(2).and_then(|h| h.split(':').next()).is_some_and(|h| {
                h.ends_with(&format!(".{}", tld())) || (u.starts_with("https://") && h.ends_with(".trycloudflare.com"))
            }) => u.into(),
        ("author", _) => AUTHOR_URL.into(),
        ("sponsor", _) => SPONSOR_URL.into(),
        ("github", _) => GITHUB_URL.into(),
        ("guide", _) => format!("{GITHUB_URL}/blob/main/docs/GUIDE.md").into(),
        ("community", _) => format!("{GITHUB_URL}/discussions").into(),
        ("issues", _) => format!("{GITHUB_URL}/issues/new").into(),
        ("translate", _) => format!("{GITHUB_URL}/tree/main/lang").into(),
        ("dbadmin-site", Some(id)) if !dbadmin::website(&id).is_empty() => dbadmin::website(&id).into(),
        _ => return Err(t!("Unknown target.")),
    };
    win::shell_open(&arg.to_string_lossy())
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

/// Release notes of the versions since the last one shown, newest first, in the interface language.
#[tauri::command]
fn whats_new(state: tauri::State<'_, AppState>) -> Value {
    let s = state.lock().settings.clone();
    let notes: Value = serde_json::from_str(include_str!("../notes.json")).unwrap_or_default();
    let current = version_key(update::CURRENT);
    let seen = if s.notes_seen.is_empty() { None } else { Some(version_key(&s.notes_seen)) };
    let mut out: Vec<(Vec<u32>, Value)> = notes
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(v, _)| {
            let k = version_key(v);
            // Before 0.8.0 nothing was recorded: show only this version then.
            k <= current && seen.as_ref().map_or(k == current, |seen| k > *seen)
        })
        .map(|(v, n)| {
            let items = n.get(&s.lang).filter(|x| x.is_array()).unwrap_or(&n["en"]).clone();
            (version_key(v), json!({ "version": v, "items": items }))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    json!(out.into_iter().map(|(_, v)| v).collect::<Vec<_>>())
}

/// The release notes were shown; they appear again only after the next update.
#[tauri::command]
fn notes_seen(state: tauri::State<'_, AppState>) -> Res<()> {
    let mut inner = state.lock();
    inner.settings.notes_seen = update::CURRENT.to_string();
    inner.settings.save(&state.home)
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
    // The window shows each step: download (with percent), verify, stop the services, install.
    let report = |app: &AppHandle, stage: &str, pct: Option<u64>, text: String| {
        let _ = app.emit("update-progress", json!({ "stage": stage, "pct": pct, "text": text }));
    };
    let emitter = app.clone();
    let setup = exclusive(&app, move |_| {
        update::download(&release, &|pct, text| {
            let stage = if text == t!("Verifying the download…") { "verify" } else { "download" };
            report(&emitter, stage, pct, text);
        })
    })
    .await?;
    report(&app, "stop", None, t!("Stopping the services safely…"));
    stop(app.clone()).await?;
    report(&app, "install", None, t!("Installing; Locarust reopens by itself in a moment."));
    update::install(&setup)?;
    // Lets the window draw the last step before the setup closes it.
    let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(Duration::from_millis(1500))).await;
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

/// First size: about 80% of the screen's work area (taskbar excluded), at most 1280 x 860, centered.
/// A small laptop screen gets a window that fits; a large one does not get a huge window.
fn fit_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let Ok(Some(monitor)) = window.current_monitor().or_else(|_| window.primary_monitor()) else { return };
    let scale = monitor.scale_factor();
    let area = monitor.work_area().size.to_logical::<f64>(scale);
    let width = (area.width * 0.8).clamp(720.0_f64.min(area.width), 1280.0);
    let height = (area.height * 0.85).clamp(520.0_f64.min(area.height), 860.0);
    let _ = window.set_size(tauri::LogicalSize::new(width, height));
    let _ = window.center();
}

/// Stops the services gracefully and exits.
fn quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let shares = std::mem::take(&mut app.state::<AppState>().lock().shares);
        drop(shares);
        let devs = std::mem::take(&mut app.state::<AppState>().lock().devs);
        drop(devs);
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

/// Locarust's own compact tray menu: the state at a glance, the master switch and the sites.
/// Everything else lives in the main window.
fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let state = app.state::<AppState>();
    let (running, starting) = {
        let inner = state.lock();
        (inner.stack.is_some(), inner.starting)
    };
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let status = if starting {
        t!("Starting…")
    } else if running {
        t!("Services are running.")
    } else {
        t!("Services stopped")
    };
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "status", format!("Locarust v{} · {status}", update::CURRENT), false, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&item("show", &t!("Open Locarust"))?)?;
    menu.append(&item("toggle", &if running || starting { t!("Stop all") } else { t!("Start all") })?)?;
    if running {
        menu.append(&item("restart", &t!("Restart"))?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let sites = Submenu::new(app, t!("Sites"), true)?;
    let settings = state.lock().settings.clone();
    let mut names = projects(&state.home);
    settings.favorites_first(&mut names);
    for name in names {
        sites.append(&item(&format!("site:{name}"), settings.url(&name).trim_end_matches('/'))?)?;
    }
    sites.append(&PredefinedMenuItem::separator(app)?)?;
    sites.append(&item("open:www", &t!("Open the www folder"))?)?;
    menu.append(&sites)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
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
    let result = match id.split_once(':') {
        Some(("site", name)) => open(app.state::<AppState>(), "site".into(), Some(name.into())),
        Some(("open", target)) => open(app.state::<AppState>(), target.into(), None),
        _ => {
            match id {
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
                "quit" => quit(app),
                _ => {}
            }
            Ok(())
        }
    };
    if let Err(e) = result {
        alert(app, e);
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
    let mut settings = Settings::load(&home);
    // 0.6.2 downloaded phpMyAdmin to apps\phpmyadmin: it becomes the component, chosen as before.
    if dbadmin::migrate(&home) && settings.dbadmin.is_empty() {
        settings.dbadmin = "phpmyadmin".into();
        let _ = settings.save(&home);
    }
    let autostart = settings.autostart;
    i18n::set(&home, &settings.lang);

    let builder = tauri::Builder::default();
    // A second launch brings the running window forward instead of a new copy. Not in dev
    // builds, so one can run next to an installed Locarust.
    #[cfg(not(debug_assertions))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_window(app)));
    builder
        .manage(AppState {
            home,
            inner: Mutex::new(Inner { settings, stack: None, starting: false, update: None, shares: HashMap::new(), devs: HashMap::new() }),
            busy: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            services, service_action, start, stop, restart, overview, set_ssl, trust_ca, ssl_projects, set_project_ssl, set_project_proxy, renew_cert, project_db, create_project_db,
            drop_project_db, set_project_db_password, edit_site_conf, reset_site_conf, apply_configs, edit_config, php_extensions,
            set_php_extension, components, install_component, remove_component,
            refresh_catalog, set_service, save_profile, apply_profile, delete_profile, open_tool, set_path, save_settings, set_project_php, set_logon,
            quick_app, templates, template_versions, backup_project, backup_databases, restore, fix_hosts, open, check_update, install_update,
            languages, translations, set_language, conf, set_conf, delete_project, clear_cache, apps, new_password, install_app, save_credentials,
            port_doctor, logs, log_tail, save_cron,
            deploy_info, deploy_save, deploy_forget, deploy_status, deploy_publish, deploy_download, deploy_clone, open_db,
            set_dbadmin, set_db_password, import_sources, import_scan, import_run, pick_folder, import_sql, share_project, unshare_project, start_dev, stop_dev, project_commands, run_project_command, project_doctor, doctor_fix, linux_check, hosting_package, server_profile, set_server_profile, compat_report, save_server_probe, whats_new, notes_seen, set_favorite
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
            fit_window(app.handle());
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(handle));
            let handle = app.handle().clone();
            std::thread::spawn(move || cron(handle));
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
                // At start, then every hour while Locarust stays open in the tray (it can run for days).
                // Each new version is announced once; the band button stays until it is installed.
                let mut announced = String::new();
                let mut announced_components = String::new();
                loop {
                    if let Ok(Some(version)) = check_update(handle.clone()).await {
                        if version != announced {
                            notice(&handle, t!("A new version is ready: v{version}", version = version));
                            changed(&handle);
                            announced = version;
                        }
                    }
                    // Patch releases of installed components (PHP 8.4.27 -> 8.4.28), from a fresh catalog.
                    let found = blocking(&handle, |state| {
                        let _ = catalog::refresh(&state.home);
                        let _ = apps::refresh(&state.home);
                        Ok(catalog::updates(&state.home))
                    })
                    .await
                    .unwrap_or_default();
                    let list: Vec<String> = found.iter().map(|u| format!("{} {}", u["name"].as_str().unwrap_or_default(), u["to"].as_str().unwrap_or_default())).collect();
                    let list = list.join(", ");
                    if !list.is_empty() && list != announced_components {
                        notice(&handle, t!("Component updates are available: {list}. See Components.", list = list));
                        changed(&handle);
                    }
                    announced_components = list;
                    let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(Duration::from_secs(3600))).await;
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Locarust failed to start");
}
