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
  const down = data.items.filter((s) => running && !s.ok).length;

  $("services").innerHTML = data.items.map((s) => {
    const state = phase === "starting" ? "starting" : !running ? "off" : s.ok ? "on" : "down";
    const label = { on: "çalışıyor", off: "kapalı", starting: "başlatılıyor", down: "toparlanıyor" }[state];
    return `<li class="plate" data-state="${state}">
      <span class="lamp" role="img" aria-label="${label}"></span>
      <span class="plate-name">${esc(s.name)}</span>
      <span class="plate-role">${esc(s.role)}</span>
      <span class="plate-figures"><span class="plate-version">${esc(s.version || "yok")}</span><span class="plate-port">:${esc(s.port)}</span></span>
    </li>`;
  }).join("");

  const text = $("state-text");
  text.dataset.tone = down ? "warn" : "";
  text.textContent = phase === "starting" ? "Başlatılıyor…"
    : !running ? "Servisler durdu"
    : down ? `${down} servis toparlanıyor`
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
    </div></td>
  </tr>`).join("");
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

function fillSelect(select, options, value, optional) {
  const items = (optional ? [["", "Kapalı"]] : []).concat(options.map((v) => [v, versionLabel(v)]));
  select.innerHTML = items.map(([v, label]) => `<option value="${esc(v)}"${v === value ? " selected" : ""}>${esc(label)}</option>`).join("");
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
  fillSelect($("s-nginx"), overview.versions.nginx, s.nginx, false);
  fillSelect($("s-php"), overview.versions.php, s.php, false);
  fillSelect($("s-mysql"), overview.versions.mysql, s.mysql, true);
  $("s-port").value = s.port;
  $("s-dbport").value = s.dbPort;
  $("s-autostart").checked = s.autostart;
  $("s-logon").checked = overview.runAtLogon;

  const update = $("update-btn");
  update.hidden = !overview.update;
  if (overview.update) update.textContent = `v${overview.update.version} hazır · Güncelle`;
}

// ---------- Etkileşimler ----------

document.addEventListener("click", async (event) => {
  const el = event.target.closest("button");
  if (!el) return;
  const d = el.dataset;
  try {
    if (d.site) await invoke("open", { target: "site", name: d.site });
    else if (d.folder) await invoke("open", { target: "folder", name: d.folder });
    else if (d.open) await invoke("open", { target: d.open });
    else if (d.backup) { await run(el, "backup_project", { name: d.backup }, `${d.backup} yedekleniyor…`); refreshOverview(); }
    else if (d.restore) { await run(el, "restore", { zip: d.restore }, "Geri yükleniyor…"); refreshOverview(); }
    else if (d.action === "backup-dbs") { await run(el, "backup_databases", {}, "Veritabanları yedekleniyor…"); refreshOverview(); }
    else if (d.action === "fix-hosts") { await run(el, "fix_hosts", {}, "Yönetici onayı bekleniyor…"); refreshOverview(); }
  } catch (e) {
    if (!$("message").textContent) say(String(e), "error");
  }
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
    await run(button, "create_project", { name, withDb: $("new-db").checked && !$("new-db-wrap").hidden }, `${name} oluşturuluyor…`);
    $("new-name").value = "";
    $("new-form").hidden = true;
    refreshOverview();
  } catch { /* mesaj yazıldı, form açık kalır */ }
});

$("settings").addEventListener("submit", async (event) => {
  event.preventDefault();
  const f = event.target.elements;
  const settings = {
    nginx: f.nginx.value, php: f.php.value, mysql: f.mysql.value,
    port: Number(f.port.value), dbPort: Number(f.dbPort.value), autostart: f.autostart.checked,
  };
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
listen("changed", () => { refreshServices(); refreshOverview(); });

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
