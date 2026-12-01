"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const number = new Intl.NumberFormat("tr-TR", { maximumFractionDigits: 1 });
function bytes(n) {
  if (!n) return "0 MB";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
  return `${number.format(n / 1024 ** i)} ${units[i]}`;
}
const icon = (name) => `<svg class="icon" aria-hidden="true"><use href="#i-${name}"/></svg>`;

let phase = "stopped";
let overview = null;

function say(text, tone = "") {
  const el = $("message");
  el.textContent = text;
  el.dataset.tone = tone;
}

/** Bir işlemi düğmeyi meşgul göstererek çalıştırır; sonucu durum çubuğuna yazar. */
async function run(button, command, args, pending) {
  if (button) { button.disabled = true; button.setAttribute("aria-busy", "true"); }
  if (pending) say(pending);
  try {
    const result = await invoke(command, args);
    if (typeof result === "string") say(result, "ok");
    return result;
  } catch (e) {
    say(String(e), "error");
    throw e;
  } finally {
    if (button) { button.disabled = false; button.removeAttribute("aria-busy"); }
  }
}

// ---------- Servisler ----------

async function refreshServices() {
  const data = await invoke("services");
  phase = data.phase;
  const running = phase === "running";
  const down = data.items.filter((s) => running && !s.ok && !s.paused).length;
  const paused = data.items.filter((s) => running && s.paused).length;

  $("services").innerHTML = data.items.map((s) => {
    const state = phase === "starting" ? "starting" : !running || s.paused ? "off" : s.ok ? "on" : "down";
    const label = { on: "çalışıyor", off: s.paused ? "durduruldu" : "kapalı", starting: "başlatılıyor", down: "toparlanıyor" }[state];
    const actions = running ? `<span class="plate-actions">
        <button class="icon-btn" type="button" data-svc="restart" data-name="${esc(s.id)}" title="${s.paused ? "Başlat" : "Yeniden başlat"}" aria-label="${esc(s.name)} ${s.paused ? "başlat" : "yeniden başlat"}">${icon(s.paused ? "power" : "refresh")}</button>
        ${s.stoppable && !s.paused ? `<button class="icon-btn" type="button" data-svc="stop" data-name="${esc(s.id)}" title="Durdur" aria-label="${esc(s.name)} durdur">${icon("power")}</button>` : ""}
      </span>` : "";
    return `<li class="plate" data-state="${state}">
      <span class="lamp" role="img" aria-label="${label}"></span>
      <span class="plate-name">${esc(s.name)}</span>
      <span class="plate-role">${esc(s.role)}${s.paused ? " · durduruldu" : ""}</span>
      <span class="plate-figures"><span class="plate-version">${esc(s.version || "yok")}</span><span class="plate-port">:${esc(s.port)}</span></span>
      ${actions}
    </li>`;
  }).join("");

  const text = $("state-text");
  text.dataset.tone = down ? "warn" : "";
  text.textContent = phase === "starting" ? "Başlatılıyor…"
    : !running ? "Servisler durdu"
    : down ? `${down} servis toparlanıyor`
    : paused ? `Çalışıyor · ${paused} servis durduruldu`
    : "Tüm servisler çalışıyor";

  const master = $("master");
  master.dataset.running = String(running);
  master.disabled = phase === "starting";
  $("master-label").textContent = phase === "starting" ? "Başlatılıyor" : running ? "Durdur" : "Başlat";
  $("r-memory").textContent = running ? bytes(data.memory) : "–";
}

$("master").addEventListener("click", async () => {
  const running = phase === "running";
  const pending = running ? "Servisler düzgünce durduruluyor…" : "Servisler başlatılıyor…";
  try {
    await run(null, running ? "stop" : "start", {}, pending);
    say(running ? "Servisler durduruldu." : "Servisler çalışıyor.", "ok");
  } catch { /* mesaj zaten yazıldı */ }
  refreshServices();
});

// ---------- Genel görünüm ----------

function renderProjects(list) {
  $("project-count").textContent = list.length ? `· ${list.length}` : "";
  const body = $("projects");
  if (!list.length) {
    body.innerHTML = `<tr class="empty"><td colspan="5"><strong>Henüz proje yok.</strong>
      Yeni proje ile başlayın ya da www klasörüne bir klasör koyun; her klasör kendi adresinde açılır.</td></tr>`;
    return;
  }
  body.innerHTML = list.map((p) => `<tr>
    <td><span class="p-name">${esc(p.name)}</span>
      <span class="p-url" data-missing="${!p.hosts}">${p.hosts ? esc(p.url.replace(/^http:\/\//, "").replace(/\/$/, "")) : "hosts kaydı eksik"}</span></td>
    <td><span class="stack-tag">${esc(p.stack)}</span></td>
    <td class="num">${esc(p.php)}</td>
    <td class="num">${bytes(p.size)}</td>
    <td><div class="p-actions">
      <button class="icon-btn" type="button" data-site="${esc(p.name)}" title="Tarayıcıda aç" aria-label="${esc(p.name)} sitesini aç">${icon("external")}</button>
      <button class="icon-btn" type="button" data-folder="${esc(p.name)}" title="Klasörü aç" aria-label="${esc(p.name)} klasörünü aç">${icon("folder")}</button>
      <button class="icon-btn" type="button" data-backup="${esc(p.name)}" title="Yedekle (dosyalar + veritabanı)" aria-label="${esc(p.name)} projesini yedekle">${icon("archive")}</button>
      <button class="icon-btn" type="button" data-settings="${esc(p.name)}" aria-expanded="false" title="Proje ayarları" aria-label="${esc(p.name)} ayarları">${icon("settings")}</button>
    </div></td>
  </tr>`).join("");
}

/** Proje satırının altında açılan ayar satırı: PHP sürümü. */
function toggleProjectSettings(button, name) {
  const row = button.closest("tr");
  const open = row.nextElementSibling?.classList.contains("settings-row");
  document.querySelectorAll(".settings-row").forEach((r) => r.remove());
  document.querySelectorAll("[data-settings]").forEach((b) => b.setAttribute("aria-expanded", "false"));
  if (open) return;
  const p = overview.projects.find((x) => x.name === name);
  const options = overview.versions.php.map((v) =>
    `<option value="${esc(v)}"${v === p.phpFolder ? " selected" : ""}>${esc(versionLabel(v))}${v === overview.settings.php ? " (varsayılan)" : ""}</option>`).join("");
  const web = overview.web === "apache" ? "Apache" : "nginx";
  row.insertAdjacentHTML("afterend", `<tr class="settings-row"><td colspan="5"><div class="project-panel">
    <form class="panel-line"><span class="panel-title">PHP</span><select name="php" aria-label="PHP sürümü">${options}</select>
      <button class="btn btn-primary" type="submit">Uygula</button>
      <span class="hint">Yalnızca ${esc(name)} bu sürümle çalışır.</span></form>
    <div class="panel-line" data-db-line><span class="panel-title">Veritabanı</span><span class="hint">Yükleniyor…</span></div>
    <div class="panel-line"><span class="panel-title">${web} ayarı</span>
      <button class="btn" type="button" data-site-conf="${esc(name)}">Not Defteri'nde düzenle</button>
      <button class="btn" type="button" data-action="apply">Uygula</button>
      ${p.customConf ? `<button class="btn btn-quiet" type="button" data-site-reset="${esc(name)}">Otomatiğe dön</button><span class="hint">Projeye özel ayar kullanılıyor.</span>` : ""}
    </div></div></td></tr>`);
  renderProjectDb(row.nextElementSibling.querySelector("[data-db-line]"), name);
  button.setAttribute("aria-expanded", "true");
  row.nextElementSibling.querySelector("form").addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const restart = await run(event.submitter, "set_project_php", { name, php: event.target.elements.php.value });
      if (restart) await run(null, "restart", {}, "Yeni PHP sürümüyle yeniden başlatılıyor…");
      say(`${name} artık ${versionLabel(event.target.elements.php.value)} ile çalışıyor.`, "ok");
      refreshOverview();
    } catch { /* mesaj yazıldı */ }
  });
}

async function renderProjectDb(line, name) {
  const title = `<span class="panel-title">Veritabanı</span>`;
  try {
    const db = await invoke("project_db", { name });
    if (!db.available) {
      line.innerHTML = `${title}<span class="hint">${esc(db.name)} · servisler kapalıyken veritabanı görülemez.</span>`;
      return;
    }
    line.innerHTML = db.exists
      ? `${title}<span><strong>${esc(db.name)}</strong> <span class="hint">${esc(db.engine)} · ${esc(db.server)} · kullanıcı ${esc(db.user)} · parola boş</span></span>
         <button class="btn btn-quiet" type="button" data-backup="${esc(name)}">Yedekle</button>
         <button class="btn btn-danger" type="button" data-db-drop="${esc(name)}">Sil</button>`
      : `${title}<span class="hint">${esc(db.name)} yok.</span>
         <button class="btn" type="button" data-db-create="${esc(name)}">Oluştur</button>`;
  } catch (e) {
    line.innerHTML = `${title}<span class="hint">${esc(String(e))}</span>`;
  }
}

/** "blog_2026-12-01_14-30-05.zip" -> { name: "blog", when: "1.12.2026 14:30" } */
function parseBackup(file) {
  const m = file.match(/^(.*)_(\d{4})-(\d{2})-(\d{2})_(\d{2})-(\d{2})-\d{2}\.zip$/);
  if (!m) return { name: file, when: "" };
  const name = m[1] === "_databases" ? "Tüm veritabanları" : m[1];
  return { name, when: `${+m[4]}.${+m[3]}.${m[2]} ${m[5]}:${m[6]}` };
}

function renderBackups(list) {
  const el = $("backups");
  if (!list.length) {
    el.innerHTML = `<li class="empty-line">Henüz yedek yok. Projeler tablosundaki arşiv düğmesi o projenin dosyalarını ve veritabanını birlikte yedekler.</li>`;
    return;
  }
  el.innerHTML = list.map((file) => {
    const b = parseBackup(file);
    return `<li><span><span class="b-name">${esc(b.name)}</span><span class="b-when">${esc(b.when || file)}</span></span>
      <button class="btn" type="button" data-restore="${esc(file)}">${icon("restore")}Geri yükle</button></li>`;
  }).join("");
}

/** "php-8.5.10-nts-Win32-vs17-x64" -> "PHP 8.5.10 · NTS", "mysql-8.4.3-winx64" -> "MySQL 8.4.3" */
function versionLabel(folder) {
  const names = { php: "PHP", mysql: "MySQL", mariadb: "MariaDB", nginx: "nginx", apache: "Apache", httpd: "Apache" };
  const [kind] = folder.split("-");
  const version = (folder.match(/\d+(\.\d+)+/) || [folder])[0];
  const nts = /-nts-/i.test(folder) ? " · NTS" : "";
  return `${names[kind.toLowerCase()] || kind} ${version}${nts}`;
}


async function refreshOverview() {
  overview = await invoke("overview");
  renderProjects(overview.projects);
  renderBackups(overview.backups);
  $("r-projects").textContent = bytes(overview.disk.projects);
  $("r-databases").textContent = bytes(overview.disk.databases);
  $("r-backups").textContent = bytes(overview.disk.backups);
  $("hosts-warning").hidden = !(overview.staleHosts || overview.projects.some((p) => !p.hosts));
  $("version").textContent = `v${overview.version}`;
  $("new-db-wrap").hidden = !overview.settings.mysql;

  const s = overview.settings;
  const form = $("settings").elements;
  // Kullanıcı formda değişiklik yaparken arka plan yenilemesi girdiyi silmesin.
  if (!$("settings").contains(document.activeElement)) {
    for (const radio of form.web) radio.checked = radio.value === s.web;
    for (const key of "port db_port pg_port redis_port memcached_port mail_port smtp_port https_port".split(" ")) form[key].value = s[key];
    form.autostart.checked = s.autostart;
  }
  $("s-logon").checked = overview.runAtLogon;
  $("s-path").checked = overview.onPath;
  $("s-ssl").checked = overview.ssl;
  $("trust-ca").hidden = !overview.ssl || overview.caTrusted;
  $("profiles").innerHTML = overview.profiles.length
    ? overview.profiles.map((name) => `<li><span>${esc(name)}</span><span class="row">
        <button class="btn" type="button" data-profile-apply="${esc(name)}">Uygula</button>
        <button class="btn btn-quiet" type="button" data-profile-delete="${esc(name)}">Sil</button></span></li>`).join("")
    : `<li class="hint">Henüz profil yok.</li>`;

  const update = $("update-btn");
  update.hidden = !overview.update;
  if (overview.update) update.textContent = `v${overview.update.version} hazır · Güncelle`;
}

// ---------- Etkileşimler ----------

document.addEventListener("click", async (event) => {
  const el = event.target.closest("button, input[data-ext]");
  if (!el) return;
  const d = el.dataset;
  try {
    if (d.site) await invoke("open", { target: "site", name: d.site });
    else if (d.folder) await invoke("open", { target: "folder", name: d.folder });
    else if (d.open) await invoke("open", { target: d.open });
    else if (d.svc) {
      const verb = { restart: "yeniden başlatılıyor", stop: "durduruluyor", start: "başlatılıyor" }[d.svc];
      await run(el, "service_action", { name: d.name, action: d.svc }, `${d.name} ${verb}…`);
      refreshServices();
    }
    else if (d.settings) toggleProjectSettings(el, d.settings);
    else if (d.backup) { await run(el, "backup_project", { name: d.backup }, `${d.backup} yedekleniyor…`); refreshOverview(); }
    else if (d.restore) { await run(el, "restore", { zip: d.restore }, "Geri yükleniyor…"); refreshOverview(); }
    else if (d.action === "backup-dbs") { await run(el, "backup_databases", {}, "Veritabanları yedekleniyor…"); refreshOverview(); }
    else if (d.install) { await run(el, "install_component", { id: d.id, folder: d.install }, `${d.install} indiriliyor ve doğrulanıyor…`); refreshComponents(); }
    else if (d.use !== undefined) { await run(el, "set_service", { service: d.id, version: d.use }); say(d.use ? `${d.use} seçildi.` : "Kapatıldı.", "ok"); refreshComponents(); }
    else if (d.remove) { await run(el, "remove_component", { id: d.id, folder: d.remove }, `${d.remove} kaldırılıyor…`); refreshComponents(); }
    else if (d.action === "refresh-catalog") { await run(el, "refresh_catalog", {}, "Katalog indiriliyor…"); refreshComponents(); }
    else if (d.action === "terminal") await invoke("open_terminal");
    else if (d.profileApply) { await run(el, "apply_profile", { name: d.profileApply }); refreshOverview(); }
    else if (d.profileDelete) { await run(el, "delete_profile", { name: d.profileDelete }); say("Profil silindi.", "ok"); refreshOverview(); }
    else if (d.siteConf) await run(el, "edit_site_conf", { name: d.siteConf });
    else if (d.siteReset) { await run(el, "reset_site_conf", { name: d.siteReset }); refreshOverview(); }
    else if (d.action === "apply") await run(el, "apply_configs", {}, "Uygulanıyor…");
    else if (d.edit) await invoke("edit_config", { target: d.edit });
    else if (d.dbCreate) { await run(el, "create_project_db", { name: d.dbCreate }); renderProjectDb(el.closest("[data-db-line]"), d.dbCreate); }
    else if (d.dbDrop) {
      // İki adımlı onay: ilk tık uyarır, ikinci tık siler (silmeden önce yedek alınır).
      if (el.dataset.confirm !== "1") { el.dataset.confirm = "1"; el.textContent = "Emin misiniz? Sil"; return; }
      await run(el, "drop_project_db", { name: d.dbDrop }, "Yedekleniyor ve siliniyor…");
      renderProjectDb(el.closest("[data-db-line]"), d.dbDrop);
    }
    else if (d.ext) { await run(null, "set_php_extension", { name: d.ext, on: el.checked }, "Uygulanıyor…"); }
    else if (d.action === "fix-hosts") { await run(el, "fix_hosts", {}, "Yönetici onayı bekleniyor…"); refreshOverview(); }
  } catch (e) {
    if (!$("message").textContent) say(String(e), "error");
  }
});

invoke("templates").then((list) => {
  $("new-template").innerHTML = list.map((t) => `<option value="${esc(t.id)}" data-db="${t.db}">${esc(t.name)}</option>`).join("");
});
$("new-template").addEventListener("change", (event) => {
  const blank = event.target.value === "blank";
  $("new-db-wrap").hidden = !blank || !overview?.settings.mysql;
  $("new-hint").textContent = blank
    ? "Küçük harf, rakam ve tire. Klasör, veritabanı ve hosts kaydı birlikte oluşur."
    : "İndirilip kurulur, veritabanı ve ayar dosyası hazırlanır. Birkaç dakika sürebilir.";
});

$("new-project").addEventListener("click", () => {
  $("new-form").hidden = false;
  $("new-name").focus();
});
$("new-cancel").addEventListener("click", () => { $("new-form").hidden = true; });
$("new-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const button = event.submitter;
  const name = $("new-name").value.trim();
  try {
    const template = $("new-template").value || "blank";
    if (template === "blank") {
      await run(button, "create_project", { name, withDb: $("new-db").checked && !$("new-db-wrap").hidden }, `${name} oluşturuluyor…`);
    } else {
      const label = $("new-template").selectedOptions[0].textContent;
      await run(button, "quick_app", { template, name }, `${label} kuruluyor: ${name} (indirme birkaç dakika sürebilir)…`);
    }
    $("new-name").value = "";
    $("new-form").hidden = true;
    refreshOverview();
  } catch { /* mesaj yazıldı, form açık kalır */ }
});

$("settings").addEventListener("submit", async (event) => {
  event.preventDefault();
  const f = event.target.elements;
  const settings = { web: f.web.value, autostart: f.autostart.checked };
  for (const key of "port db_port pg_port redis_port memcached_port mail_port smtp_port https_port".split(" ")) settings[key] = Number(f[key].value);
  try {
    const restart = await run(event.submitter, "save_settings", { settings });
    say("Ayarlar kaydedildi.", "ok");
    if (restart) {
      await run(null, "restart", {}, "Yeni ayarlarla yeniden başlatılıyor…");
      say("Servisler yeni ayarlarla çalışıyor.", "ok");
    }
    refreshOverview();
  } catch { /* mesaj yazıldı */ }
});

$("s-logon").addEventListener("change", async (event) => {
  try {
    event.target.checked = await invoke("set_logon", { on: event.target.checked });
  } catch (e) {
    say(String(e), "error");
    event.target.checked = !event.target.checked;
  }
});

$("s-path").addEventListener("change", async (event) => {
  try {
    event.target.checked = await invoke("set_path", { on: event.target.checked });
    say(event.target.checked ? "Araçlar PATH'e eklendi; yeni açılan terminallerde kullanılabilir." : "Araçlar PATH'ten çıkarıldı.", "ok");
  } catch (e) {
    say(String(e), "error");
    event.target.checked = !event.target.checked;
  }
});

$("s-ssl").addEventListener("change", async (event) => {
  try {
    await run(null, "set_ssl", { on: event.target.checked }, event.target.checked ? "Sertifikalar hazırlanıyor (Windows onay isteyebilir)…" : "HTTPS kapatılıyor…");
    refreshOverview();
  } catch { event.target.checked = !event.target.checked; }
});
$("trust-ca").addEventListener("click", (event) => run(event.currentTarget, "trust_ca", {}, "Windows onayı bekleniyor…").then(refreshOverview).catch(() => {}));

$("profile-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await run(event.submitter, "save_profile", { name: $("profile-name").value });
    $("profile-name").value = "";
    refreshOverview();
  } catch { /* mesaj yazıldı */ }
});

// ---------- Bileşenler ----------

const GROUPS = [["web", "Web sunucusu"], ["php", "PHP"], ["database", "Veritabanı"], ["cache", "Önbellek"], ["mail", "Posta"], ["runtime", "Çalışma ortamları"]];

async function refreshComponents() {
  const catalog = await invoke("components");
  $("components").innerHTML = GROUPS.map(([kind, title]) => {
    const comps = catalog.components.filter((c) => c.kind === kind);
    if (!comps.length) return "";
    return `<section class="comp-group"><h3>${esc(title)}</h3>${comps.map((c) => renderComponent(c, catalog.web)).join("")}</section>`;
  }).join("");
  const php = [...document.querySelectorAll(".comp")].find((el) => el.querySelector(".comp-name")?.textContent === "PHP");
  if (php) {
    const list = await invoke("php_extensions");
    php.insertAdjacentHTML("beforeend", `<div class="ext-title">Eklentiler (tüm PHP sürümleri; değişince servisler yeniden başlar)</div>
      <div class="ext-grid">${list.map((x) => `<label class="check"><input type="checkbox" data-ext="${esc(x.name)}"${x.on ? " checked" : ""}> ${esc(x.name)}</label>`).join("")}</div>`);
  }
}

function renderComponent(c, web) {
  const selected = c.selected;
  const isWeb = c.kind === "web";
  const on = isWeb ? web === c.id && !!selected : !!selected;
  const state = isWeb ? (web === c.id ? "Kullanımda" : "Bekliyor")
    : on ? `${c.optional ? "Açık" : "Seçili"} · ${esc(versionLabel(selected))}` : c.optional ? "Kapalı" : "Kurulu değil";
  const toggle = isWeb && web !== c.id && c.versions.some((v) => v.installed)
    ? `<button class="btn" type="button" data-id="web" data-use="${esc(c.id)}">Web sunucusu yap</button>`
    : c.optional && on ? `<button class="btn btn-quiet" type="button" data-id="${esc(c.id)}" data-use="">Kapat</button>` : "";
  const rows = c.versions.map((v) => {
    const inUse = v.folder === selected;
    const tags = (v.default ? `<span class="badge">varsayılan</span>` : "") + (inUse ? `<span class="badge in-use">seçili</span>` : "");
    const actions = !v.installed
      ? `<button class="btn" type="button" data-id="${esc(c.id)}" data-install="${esc(v.folder)}">İndir</button>`
      : inUse ? "" : `<button class="btn" type="button" data-id="${esc(c.id)}" data-use="${esc(v.folder)}">Kullan</button>
        ${v.local ? "" : `<button class="btn btn-quiet" type="button" data-id="${esc(c.id)}" data-remove="${esc(v.folder)}">Kaldır</button>`}`;
    return `<li><span class="comp-ver">${esc(v.version)}${tags}<small>${v.installed ? "kurulu" : ""}</small></span><span class="comp-actions">${actions}</span></li>`;
  }).join("");
  return `<div class="comp"><div class="comp-head"><span><span class="comp-name">${esc(c.name)}</span>
    <span class="comp-state" data-on="${on}">${state}</span></span>${toggle}</div><ul class="comp-rows">${rows}</ul></div>`;
}

$("tab-components").addEventListener("click", () => refreshComponents().catch((e) => say(String(e), "error")));

$("update-btn").addEventListener("click", (event) => {
  run(event.currentTarget, "install_update", {}, "Güncelleme indiriliyor ve doğrulanıyor…").catch(() => {});
});

// Sekmeler: tıklama ve ok tuşları.
const tabs = [...document.querySelectorAll('[role="tab"]')];
function selectTab(tab) {
  for (const t of tabs) {
    const on = t === tab;
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
    $(t.getAttribute("aria-controls")).hidden = !on;
  }
  tab.focus();
}
tabs.forEach((tab, i) => {
  tab.addEventListener("click", () => selectTab(tab));
  tab.addEventListener("keydown", (e) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step) selectTab(tabs[(i + step + tabs.length) % tabs.length]);
  });
});

// ---------- Canlı güncelleme ----------

listen("notice", (e) => say(e.payload, /çöktü|durduruldu|hata|başarısız/i.test(e.payload) ? "error" : "ok"));
listen("changed", () => {
  refreshServices();
  refreshOverview();
  if (!$("view-components").hidden) refreshComponents();
});
// Tepsi menüsünden: "Seçenekler…" ayarları, "Hızlı uygulama → X" formu o şablonla açar.
listen("navigate", (e) => {
  const { tab, quick } = e.payload;
  if (tab) selectTab($(`tab-${tab}`));
  if (quick) {
    selectTab($("tab-overview"));
    $("new-template").value = quick;
    $("new-template").dispatchEvent(new Event("change"));
    $("new-form").hidden = false;
    $("new-name").focus();
  }
});

let timer = null;
function poll() {
  clearInterval(timer);
  if (document.hidden) return; // pencere tepsideyken boşuna çalışmasın
  refreshServices().catch(() => {});
  timer = setInterval(() => refreshServices().catch(() => {}), 2000);
}
document.addEventListener("visibilitychange", () => {
  poll();
  if (!document.hidden) refreshOverview().catch((e) => say(String(e), "error"));
});

$("projects").innerHTML = Array.from({ length: 3 }, () =>
  `<tr class="skeleton">${"<td><span></span></td>".repeat(5)}</tr>`).join("");
poll();
refreshOverview().catch((e) => say(String(e), "error"));
