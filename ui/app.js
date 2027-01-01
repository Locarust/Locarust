"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

// ---------- Theme: same as Windows, light or dark; kept in this window's storage ----------

const darkQuery = matchMedia("(prefers-color-scheme: dark)");
function applyTheme() {
  const pick = localStorage.getItem("theme") || "system";
  document.documentElement.dataset.theme = pick === "system" ? (darkQuery.matches ? "dark" : "light") : pick;
  for (const r of document.querySelectorAll('input[name="theme"]')) r.checked = r.value === pick;
}
darkQuery.addEventListener("change", applyTheme);
document.addEventListener("change", (e) => {
  if (e.target.name === "theme") { localStorage.setItem("theme", e.target.value); applyTheme(); }
});
applyTheme();

// ---------- Translations ----------
// The English text is the key; lang/<code>.json maps it. Missing entries stay English.

let dict = {};
let locale = "en";

/** t("{name} restarted.", { name }) */
function t(text, vars = {}) {
  const out = dict[text] || text;
  return out.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? vars[k] : m));
}

/** Translates the static page: text nodes plus title, placeholder and aria-label. */
function translatePage() {
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const key = node.nodeValue.trim();
    if (key && dict[key]) node.nodeValue = node.nodeValue.replace(key, dict[key]);
  }
  for (const el of document.querySelectorAll("[title], [placeholder], [aria-label]")) {
    for (const attr of ["title", "placeholder", "aria-label"]) {
      const key = el.getAttribute(attr);
      if (key && dict[key]) el.setAttribute(attr, dict[key]);
    }
  }
}

const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
let number = new Intl.NumberFormat("en", { maximumFractionDigits: 1 });
function bytes(n) {
  if (!n) return "0 MB";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
  return `${number.format(n / 1024 ** i)} ${units[i]}`;
}
const icon = (name) => `<svg class="icon" aria-hidden="true"><use href="#i-${name}"/></svg>`;

let phase = "stopped";
let overview = null;

/** Every message is shown in a dialog (and kept in the status bar). No tone = a job is running. */
function say(text, tone = "") {
  const el = $("message");
  el.textContent = text;
  el.dataset.tone = tone;
  const dialog = $("msg-dialog");
  dialog.dataset.tone = tone;
  $("msg-title").textContent = tone === "error" ? t("Error") : tone === "ok" ? t("Information") : t("Please wait…");
  $("msg-text").textContent = text;
  $("msg-progress").hidden = tone !== "";
  if (tone === "") showJobProgress(null);
  $("msg-close").textContent = tone === "" ? t("Hide") : t("OK");
  if (!dialog.open) dialog.showModal();
}

function showJobProgress(pct) {
  if (pct === null || pct === undefined) $("msg-bar").removeAttribute("value");
  else $("msg-bar").value = pct;
  $("msg-pct").textContent = pct === null || pct === undefined ? "" : `${pct}%`;
}
listen("progress", (e) => {
  showJobProgress(e.payload.pct);
  $("msg-step").textContent = e.payload.text;
});

/** Runs a command with the button marked busy; writes the result to the status bar. */
async function run(button, command, args, pending) {
  if (button) { button.disabled = true; button.setAttribute("aria-busy", "true"); }
  if (pending) { $("msg-step").textContent = ""; say(pending); }
  try {
    const result = await invoke(command, args);
    if (typeof result === "string") say(result, "ok");
    return result;
  } catch (e) {
    say(String(e), "error");
    throw e;
  } finally {
    // A job that ends without a message (cancelled, nothing to report) leaves no dialog behind.
    if (pending && $("msg-dialog").dataset.tone === "") $("msg-dialog").close();
    if (button) { button.disabled = false; button.removeAttribute("aria-busy"); }
  }
}

// ---------- Services ----------

async function refreshServices() {
  const data = await invoke("services");
  phase = data.phase;
  const running = phase === "running";
  const down = data.items.filter((s) => running && !s.ok && !s.paused).length;
  const paused = data.items.filter((s) => running && s.paused).length;

  $("services").innerHTML = data.items.map((s) => {
    const state = phase === "starting" ? "starting" : !running || s.paused ? "off" : s.ok ? "on" : "down";
    const label = { on: t("running"), off: s.paused ? t("stopped") : t("off"), starting: t("starting"), down: t("recovering") }[state];
    const restartLabel = s.paused ? t("Start") : t("Restart");
    const actions = running ? `<span class="plate-actions">
        <button class="icon-btn" type="button" data-svc="restart" data-name="${esc(s.id)}" title="${esc(restartLabel)}" aria-label="${esc(`${restartLabel}: ${s.name}`)}">${icon(s.paused ? "power" : "refresh")}</button>
        ${s.id === "MySQL" && !s.paused ? `<button class="icon-btn" type="button" data-dbopen="" title="${esc(t("Open the database manager"))}" aria-label="${esc(t("Open the database manager"))}">${icon("database")}</button>` : ""}
        ${s.id === "Mailpit" && !s.paused ? `<button class="icon-btn" type="button" data-open="mailpit" title="${esc(t("Open the inbox"))}" aria-label="${esc(t("Open the inbox"))}">${icon("mail")}</button>` : ""}
        ${s.stoppable && !s.paused ? `<button class="icon-btn" type="button" data-svc="stop" data-name="${esc(s.id)}" title="${esc(t("Stop"))}" aria-label="${esc(`${t("Stop")}: ${s.name}`)}">${icon("power")}</button>` : ""}
      </span>` : "";
    return `<li class="plate" data-state="${state}">
      <span class="lamp" role="img" aria-label="${esc(label)}"></span>
      <span class="plate-name">${esc(s.name)}</span>
      <span class="plate-role">${esc(s.role)}${s.paused ? ` · ${esc(t("stopped"))}` : ""}</span>
      <span class="plate-figures"><span class="plate-version">${esc(s.version || t("none"))}</span><span class="plate-port">:${esc(s.port)}</span></span>
      ${actions}
    </li>`;
  }).join("");

  const text = $("state-text");
  text.dataset.tone = down ? "warn" : "";
  text.textContent = phase === "starting" ? t("Starting…")
    : !running ? t("Services stopped")
    : down ? t("{count} service(s) recovering", { count: down })
    : paused ? t("Running · {count} service(s) stopped", { count: paused })
    : t("All services running");

  const master = $("master");
  master.dataset.running = String(running);
  master.disabled = phase === "starting";
  $("master-label").textContent = phase === "starting" ? t("Starting") : running ? t("Stop") : t("Start");
  $("r-memory").textContent = running ? bytes(data.memory) : "–";
}

$("master").addEventListener("click", async () => {
  const running = phase === "running";
  const pending = running ? t("Stopping the services gracefully…") : t("Starting the services…");
  try {
    await run(null, running ? "stop" : "start", {}, pending);
    say(running ? t("Services stopped.") : t("Services are running."), "ok");
  } catch { /* message already shown */ }
  refreshServices();
});

// ---------- Overview ----------

function renderProjects(list) {
  $("project-count").textContent = list.length ? `· ${list.length}` : "";
  const body = $("projects");
  // A refresh keeps the open project settings open (rebuilt with the new data).
  const openName = body.querySelector(".settings-row")?.previousElementSibling?.querySelector("[data-settings]")?.dataset.settings;
  if (!list.length) {
    body.innerHTML = `<tr class="empty"><td colspan="5"><strong>${esc(t("No projects yet."))}</strong>
      ${esc(t("Start with New project or put a folder in www; every folder opens at its own address."))}</td></tr>`;
    return;
  }
  body.innerHTML = list.map((p) => {
    const star = p.favorite ? t("Remove from favorites") : t("Add to favorites");
    return `<tr>
    <td><div class="p-cell"><button class="icon-btn fav" type="button" data-favorite="${esc(p.name)}" aria-pressed="${p.favorite}" title="${esc(star)}" aria-label="${esc(`${star}: ${p.name}`)}">${icon("star")}</button><div><span class="p-name">${esc(p.name)}</span>
      <span class="p-url" data-missing="${!p.hosts}">${p.hosts ? esc(p.url.replace(/^https?:\/\//, "").replace(/\/$/, "")) : esc(t("hosts entry missing"))}</span>
      ${p.share ? `<span class="p-share">${icon("globe")}<button class="link-btn" type="button" data-url="${esc(p.share)}" title="${esc(t("Open the shared address"))}">${esc(p.share.replace(/^https:\/\//, ""))}</button>
        <button class="icon-btn" type="button" data-copy="${esc(p.share)}" title="${esc(t("Copy"))}" aria-label="${esc(`${t("Copy")}: ${p.share}`)}">${icon("copy")}</button>
        <button class="btn btn-quiet btn-small" type="button" data-unshare="${esc(p.name)}">${esc(t("Stop sharing"))}</button></span>` : ""}</div></div></td>
    <td><span class="stack-tag"${p.dev ? ` title="${esc(t("Dev server running"))}"` : ""}>${p.dev ? '<span class="dev-dot"></span>' : ""}${p.proxy ? esc(t("Proxy → :{port}", { port: p.proxy })) : esc(p.stack)}</span></td>
    <td class="num">${esc(p.php)}</td>
    <td class="num">${bytes(p.size)}</td>
    <td><div class="p-actions">
      <button class="icon-btn" type="button" data-site="${esc(p.name)}" title="${esc(t("Open in browser"))}" aria-label="${esc(`${t("Open in browser")}: ${p.name}`)}">${icon("external")}</button>
      <button class="icon-btn" type="button" data-folder="${esc(p.name)}" title="${esc(t("Open folder"))}" aria-label="${esc(`${t("Open folder")}: ${p.name}`)}">${icon("folder")}</button>
      <button class="icon-btn" type="button" data-tool="cmd" data-project="${esc(p.name)}" title="${esc(t("Terminal (with this project's PHP)"))}" aria-label="${esc(`${t("Terminal (with this project's PHP)")}: ${p.name}`)}">${icon("terminal")}</button>
      ${overview.settings.mysql ? `<button class="icon-btn" type="button" data-dbopen="${esc(p.name)}" title="${esc(t("Open the database"))}" aria-label="${esc(`${t("Open the database")}: ${p.name}`)}">${icon("database")}</button>` : ""}
      ${p.server ? `<button class="icon-btn" type="button" data-deploy="${esc(p.name)}" title="${esc(t("Publish to the server"))}" aria-label="${esc(`${t("Publish to the server")}: ${p.name}`)}">${icon("upload")}</button>` : ""}
      ${overview.tools?.code ? `<button class="icon-btn" type="button" data-tool="code" data-project="${esc(p.name)}" title="${esc(t("Open in VS Code"))}" aria-label="${esc(`${t("Open in VS Code")}: ${p.name}`)}">${icon("code")}</button>` : ""}
      ${p.dev ? `<button class="icon-btn" type="button" data-dev-stop="${esc(p.name)}" title="${esc(t("Stop the dev server"))}" aria-label="${esc(`${t("Stop the dev server")}: ${p.name}`)}">${icon("stop")}</button>`
        : p.devCommand ? `<button class="icon-btn" type="button" data-dev-start="${esc(p.name)}" title="${esc(t("Start the dev server ({command})", { command: p.devCommand }))}" aria-label="${esc(`${t("Start the dev server ({command})", { command: p.devCommand })}: ${p.name}`)}">${icon("play")}</button>` : ""}
      ${p.share ? "" : `<button class="icon-btn" type="button" data-share="${esc(p.name)}" title="${esc(t("Share on the internet (temporary https address)"))}" aria-label="${esc(`${t("Share on the internet (temporary https address)")}: ${p.name}`)}">${icon("globe")}</button>`}
      <button class="icon-btn" type="button" data-backup="${esc(p.name)}" title="${esc(t("Back up (files + database)"))}" aria-label="${esc(`${t("Back up (files + database)")}: ${p.name}`)}">${icon("archive")}</button>
      <button class="icon-btn" type="button" data-settings="${esc(p.name)}" aria-expanded="false" title="${esc(t("Project settings"))}" aria-label="${esc(`${t("Project settings")}: ${p.name}`)}">${icon("settings")}</button>
    </div></td>
  </tr>`;
  }).join("");
  const reopen = openName && [...body.querySelectorAll("[data-settings]")].find((b) => b.dataset.settings === openName);
  if (reopen) toggleProjectSettings(reopen, openName);
}

function phpOptions(selected) {
  return overview.versions.php.map((v) =>
    `<option value="${esc(v)}"${v === selected ? " selected" : ""}>${esc(versionLabel(v))}${v === overview.settings.php ? ` (${esc(t("default"))})` : ""}</option>`).join("");
}

/** The settings row that opens under a project: PHP version, database, web server config. */
function toggleProjectSettings(button, name) {
  const row = button.closest("tr");
  const open = row.nextElementSibling?.classList.contains("settings-row");
  document.querySelectorAll(".settings-row").forEach((r) => r.remove());
  document.querySelectorAll("[data-settings]").forEach((b) => b.setAttribute("aria-expanded", "false"));
  if (open) return;
  const p = overview.projects.find((x) => x.name === name);
  const web = overview.web === "apache" ? "Apache" : "nginx";
  row.insertAdjacentHTML("afterend", `<tr class="settings-row"><td colspan="5"><div class="project-panel">
    <div class="panel-line" data-doctor-line><span class="panel-title">${esc(t("Check"))}</span><span class="hint">${esc(t("Checking…"))}</span></div>
    <form class="panel-line"><span class="panel-title">PHP</span><select name="php" aria-label="${esc(t("PHP version"))}">${phpOptions(p.phpFolder)}</select>
      <button class="btn btn-primary" type="submit">${esc(t("Apply"))}</button>
      <span class="hint">${esc(t("Only {name} runs on this version.", { name }))}</span></form>
    <div class="panel-line"><span class="panel-title">${esc(t("Open in"))}</span>
      <button class="btn" type="button" data-tool="cmd" data-project="${esc(name)}">${icon("terminal")}<span>${esc(t("Terminal"))}</span></button>
      ${overview.tools.bash ? `<button class="btn" type="button" data-tool="bash" data-project="${esc(name)}">${icon("terminal")}<span>Git Bash</span></button>` : ""}
      ${overview.tools.code ? `<button class="btn" type="button" data-tool="code" data-project="${esc(name)}">${icon("code")}<span>VS Code</span></button>` : ""}
      <span class="hint">${esc(t("php and composer use this project's PHP version there."))}</span>
    </div>
    <form class="panel-line" data-cmd-form><span class="panel-title">${esc(t("Commands"))}</span><span class="hint">${esc(t("Loading…"))}</span></form>
    <div class="panel-line"><span class="panel-title">${esc(t("Server"))}</span>
      ${p.server
        ? `<button class="btn btn-primary" type="button" data-deploy="${esc(name)}">${icon("upload")}<span>${esc(t("Changes and publish"))}</span></button><span class="hint">${esc(p.server)}</span>`
        : `<button class="btn" type="button" data-deploy="${esc(name)}">${icon("upload")}<span>${esc(t("Connect to a server (FTP / SFTP)"))}</span></button><span class="hint">${esc(t("Publish only the files you changed."))}</span>`}
    </div>
    <form class="panel-line" data-profile-form><span class="panel-title">${esc(t("Server profile"))}</span>
      <textarea name="profile" rows="4" spellcheck="false" class="profile-input" aria-label="${esc(t("Server profile"))}" placeholder="memory_limit = 128M&#10;upload_max_filesize = 8M&#10;disable_functions = exec,shell_exec&#10;extensions = curl, gd, intl, mbstring, mysqli"></textarea>
      <span class="profile-actions"><button class="btn" type="submit">${esc(t("Save"))}</button>
        <button class="btn btn-quiet" type="button" data-action="server-probe" title="${esc(t("Upload lr-probe.php to the live site and open it once: it shows this profile ready to paste here, then deletes itself."))}">${esc(t("Read from the server…"))}</button></span>
      <span class="hint">${esc(t("The live server's php.ini values, so the project runs here as it does there. extensions = … switches on only those. The project gets its own PHP processes with them."))}</span></form>
    <form class="panel-line" data-package-form><span class="panel-title">${esc(t("Hosting package"))}</span>
      <input name="url" type="url" maxlength="200" placeholder="https://example.com" aria-label="${esc(t("Live address"))}" class="cmd-input" spellcheck="false">
      <button class="btn" type="submit">${icon("archive")}<span>${esc(t("Create"))}</span></button>
      <span class="hint">${esc(t("Files + database (addresses changed to the live one) + README in one zip, to upload by hand."))}</span></form>
    <form class="panel-line" data-dev-form${p.devCommand || p.dev || p.proxy ? "" : " hidden"}><span class="panel-title">${esc(t("Dev server"))}</span>
      <input name="command" type="text" maxlength="500" placeholder="npm run dev" value="${esc(p.devCommand || "")}" aria-label="${esc(t("Command that starts the dev server"))}" class="cmd-input" spellcheck="false">
      ${p.dev ? `<button class="btn" type="submit">${esc(t("Restart"))}</button>
        <button class="btn btn-quiet" type="button" data-dev-stop="${esc(name)}">${icon("stop")}<span>${esc(t("Stop"))}</span></button>`
        : `<button class="btn btn-primary" type="submit">${icon("play")}<span>${esc(t("Start"))}</span></button>`}
      <button class="btn btn-quiet" type="button" data-dev-log="${esc(name)}">${esc(t("Output"))}</button>
      <span class="hint">${esc(t("Runs in the project folder with Locarust's Node and PHP; the port it prints becomes the proxy. Stops with the services."))}</span></form>
    <form class="panel-line" data-proxy-form><span class="panel-title">${esc(t("Proxy"))}</span>
      <input name="port" type="number" min="1" max="65535" placeholder="5173" value="${p.proxy || ""}" aria-label="${esc(t("Dev server port"))}" class="port-input">
      <button class="btn${p.proxy ? "" : " btn-primary"}" type="submit">${esc(p.proxy ? t("Change") : t("Apply"))}</button>
      ${p.proxy ? `<button class="btn btn-quiet" type="button" data-proxy-off="${esc(name)}">${esc(t("Back to PHP"))}</button>` : ""}
      <span class="hint">${esc(t("Send {host} to a dev server on this port (Vite, Node, Next.js…) instead of PHP; hot reload works.", { host: `${name}.${overview.tld}` }))}</span></form>
    <div class="panel-line" data-db-line><span class="panel-title">${esc(t("Database"))}</span><span class="hint">${esc(t("Loading…"))}</span></div>
    <form class="panel-line" data-dbpass-form hidden><span class="panel-title">${esc(t("Database password"))}</span>
      <input name="password" type="text" maxlength="64" autocomplete="off" spellcheck="false" class="cmd-input" placeholder="${esc(t("New password"))}" aria-label="${esc(t("New database password"))}" required>
      <button class="btn btn-quiet" type="button" data-pass-generate>${esc(t("Generate"))}</button>
      <label class="check"><input type="checkbox" name="files" checked> ${esc(t("Update .env / wp-config.php"))}</label>
      <button class="btn" type="submit">${esc(t("Set password"))}</button>
      <span class="hint">${esc(t("The site gets its own database user with this password and rights on this database only."))}</span></form>
    <div class="panel-line"><span class="panel-title">${esc(t("{server} config", { server: web }))}</span>
      <button class="btn" type="button" data-site-conf="${esc(name)}">${esc(t("Edit in Notepad"))}</button>
      <button class="btn" type="button" data-action="apply">${esc(t("Apply"))}</button>
      ${p.customConf ? `<button class="btn btn-quiet" type="button" data-site-reset="${esc(name)}">${esc(t("Back to generated"))}</button><span class="hint">${esc(t("A project-specific config is in use."))}</span>` : ""}
    </div>
    <div class="panel-line"><span class="panel-title">${esc(t("Delete"))}</span>
      ${overview.settings.mysql ? `<label class="check"><input type="checkbox" data-delete-db checked> ${esc(t("Also delete its database"))}</label>` : ""}
      <button class="btn btn-danger" type="button" data-delete-project="${esc(name)}">${icon("trash")}<span>${esc(t("Delete project"))}</span></button>
      <span class="hint">${esc(t("A backup of the files and the database is taken first."))}</span>
    </div></div></td></tr>`);
  renderProjectDb(row.nextElementSibling.querySelector("[data-db-line]"), name);
  renderProjectCommands(row.nextElementSibling.querySelector("[data-cmd-form]"), name);
  renderDoctor(row.nextElementSibling.querySelector("[data-doctor-line]"), name);
  button.setAttribute("aria-expanded", "true");
  const passForm = row.nextElementSibling.querySelector("[data-dbpass-form]");
  passForm.querySelector("[data-pass-generate]").addEventListener("click", () => {
    const letters = "abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    passForm.elements.password.value = Array.from(crypto.getRandomValues(new Uint32Array(20)), (n) => letters[n % letters.length]).join("");
  });
  passForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const msg = await run(event.submitter, "set_project_db_password", { name, password: passForm.elements.password.value.trim(), updateFiles: passForm.elements.files.checked });
      say(msg, "ok");
      renderProjectDb(passForm.previousElementSibling, name);
    } catch { /* message shown */ }
  });
  const profileForm = row.nextElementSibling.querySelector("[data-profile-form]");
  invoke("server_profile", { name }).then((text) => { profileForm.elements.profile.value = text; }).catch(() => {});
  profileForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const result = await run(event.submitter, "set_server_profile", { name, text: event.target.elements.profile.value });
      if (result.restart) await run(null, "restart", {}, t("Restarting with the server profile…"));
      const done = event.target.elements.profile.value.trim() ? t("{name} now runs with its server profile.", { name }) : t("{name} runs with the default PHP settings again.", { name });
      const warnings = [];
      if (result.phpMissing) warnings.push(t("PHP {version} is not installed: add it under Components, or remove the php line.", { version: result.phpMissing }));
      if (result.missing.length) warnings.push(t("Not available in this PHP: {list}.", { list: result.missing.join(", ") }));
      say([done, ...warnings].join(" "), warnings.length ? "error" : "ok");
    } catch { /* message shown */ }
  });
  row.nextElementSibling.querySelector("[data-package-form]").addEventListener("submit", async (event) => {
    event.preventDefault();
    const url = event.target.elements.url.value.trim();
    if (!url) { event.target.elements.url.focus(); return; }
    try {
      const msg = await run(event.submitter, "hosting_package", { name, url }, t("Preparing the hosting package…"));
      say(msg, "ok");
      await invoke("open", { target: "packages" });
    } catch { /* message shown */ }
  });
  row.nextElementSibling.querySelector("[data-dev-form]").addEventListener("submit", async (event) => {
    event.preventDefault();
    await startDev(event.submitter, name, event.target.elements.command.value);
  });
  row.nextElementSibling.querySelector("[data-proxy-form]").addEventListener("submit", async (event) => {
    event.preventDefault();
    const port = Number(event.target.elements.port.value);
    if (!port) return;
    try { await run(event.submitter, "set_project_proxy", { name, port }); } catch { /* message shown */ }
  });
  row.nextElementSibling.querySelector("form").addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const restart = await run(event.submitter, "set_project_php", { name, php: event.target.elements.php.value });
      if (restart) await run(null, "restart", {}, t("Restarting with the new PHP version…"));
      say(t("{name} now runs on {version}.", { name, version: versionLabel(event.target.elements.php.value) }), "ok");
      refreshOverview();
    } catch { /* message shown */ }
  });
}

/** Project doctor: what keeps the project from opening, each with a fix button. */
async function renderDoctor(line, name) {
  const title = `<span class="panel-title">${esc(t("Check"))}</span>`;
  let list;
  try { list = await invoke("project_doctor", { name }); } catch (e) { line.innerHTML = `${title}<span class="hint">${esc(String(e))}</span>`; return; }
  const again = `<span class="doctor-more"><button class="btn btn-quiet btn-small" type="button" data-doctor-again="${esc(name)}">${esc(t("Check again"))}</button>
    <button class="btn btn-quiet btn-small" type="button" data-linux-check="${esc(name)}" title="${esc(t("File names and table names whose letter case differs: works on Windows, breaks on a Linux server"))}">${esc(t("Linux check"))}</button>
    <button class="btn btn-quiet btn-small" type="button" data-compat-check="${esc(name)}" title="${esc(t("PHP version, extensions and folder permissions compared with the live server's profile"))}">${esc(t("Server compatibility"))}</button></span>`;
  if (!list.length) {
    line.innerHTML = `${title}<span class="doctor-ok">${esc(t("No problems found."))}</span>${again}`;
    return;
  }
  line.innerHTML = `${title}<ul class="doctor-list">${list.map((p) => `<li><span>${esc(p.text)}</span>${p.label
    ? `<button class="btn btn-small" type="button" data-doctor-fix="${esc(name)}"${p.action ? ` data-fix-action="${esc(p.action)}"` : ""}${p.command ? ` data-fix-command="${esc(p.command)}"` : ""}>${esc(p.label)}</button>` : ""}</li>`).join("")}</ul>${again}`;
}

/** A report (Linux check, server compatibility) listed under the doctor's line; an empty one shows `none`. */
function showReport(el, kind, list, none) {
  const line = el.closest("[data-doctor-line]");
  line.querySelector(`.report-${kind}`)?.remove();
  const items = list.length
    ? list.map((p) => `<li><span>${esc(p.text)}</span></li>`).join("")
    : `<li class="ok"><span>${esc(none)}</span></li>`;
  line.insertAdjacentHTML("beforeend", `<ul class="doctor-list report-${kind}">${items}</ul>`);
}

/** Linux check: letter-case differences. */
async function linuxCheck(el, name) {
  const list = await run(el, "linux_check", { name }, t("Checking file and table names…"));
  showReport(el, "linux", list, t("No letter-case differences: file and table names match as written."));
  say(list.length ? t("{count} letter-case differences found.", { count: list.length }) : t("No letter-case differences."), list.length ? "error" : "ok");
}

/** Server compatibility: this computer against the saved server profile. */
async function compatCheck(el, name) {
  const list = await run(el, "compat_report", { name });
  showReport(el, "compat", list, t("No differences found: PHP version, extensions and folder permissions match the live server's profile."));
  say(list.length ? t("{count} differences from the live server found.", { count: list.length }) : t("No differences from the live server."), list.length ? "error" : "ok");
}

async function doctorFix(el, name) {
  const { fixAction: action, fixCommand: command } = el.dataset;
  if (command) {
    await run(el, "run_project_command", { name, command });
    say(t("{command} is running in a console window; check again when it is done.", { command }), "ok");
    return;
  }
  if (action === "hosts") await run(el, "fix_hosts", {}, t("Waiting for administrator approval…"));
  else if (action === "dev") await startDev(el, name, overview.projects.find((p) => p.name === name)?.devCommand || "");
  else if (action.startsWith("php:")) {
    const php = action.slice(4);
    const restart = await run(el, "set_project_php", { name, php });
    if (restart) await run(null, "restart", {}, t("Restarting with the new PHP version…"));
    say(t("{name} now runs on {version}.", { name, version: versionLabel(php) }), "ok");
  } else say(await run(el, "doctor_fix", { name, action }), "ok");
  // Rebuilds the open panel, so the check runs again.
  await refreshOverview();
}

/** Ready commands (npm, Composer, Artisan…) in a list, plus any command; each opens a console window. */
async function renderProjectCommands(form, name) {
  let list = [];
  try { list = await invoke("project_commands", { name }); } catch { /* none */ }
  const groups = [...new Set(list.map((c) => c.group))];
  const other = `<option value="">${esc(t("Other command…"))}</option>`;
  form.innerHTML = `<span class="panel-title">${esc(t("Commands"))}</span>
    ${list.length ? `<select name="pick" aria-label="${esc(t("Command"))}" class="cmd-input">${groups.map((g) => `<optgroup label="${esc(g)}">${list.filter((c) => c.group === g).map((c) => `<option>${esc(c.command)}</option>`).join("")}</optgroup>`).join("")}${other}</select>` : ""}
    <input name="command" type="text" maxlength="500" placeholder="php artisan make:model Post" aria-label="${esc(t("Command"))}" class="cmd-input" spellcheck="false"${list.length ? " hidden" : ""}>
    <button class="btn" type="submit">${icon("terminal")}<span>${esc(t("Run"))}</span></button>
    <span class="hint">${esc(t("Opens a console in the project folder with its PHP; the window stays open."))}</span>`;
  const pick = form.elements.pick;
  const input = form.elements.command;
  pick?.addEventListener("change", () => { input.hidden = pick.value !== ""; if (!input.hidden) input.focus(); });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const command = (pick && pick.value) || input.value.trim();
    if (!command) { input.focus(); return; }
    try { await run(event.submitter, "run_project_command", { name, command }); } catch { /* message shown */ }
  });
}

async function startDev(el, name, command) {
  try {
    const msg = await run(el, "start_dev", { name, command }, t("Starting the dev server for {name}…", { name }));
    say(msg, "ok");
  } catch { /* message shown */ }
}

/** Opens LR Tools → Logs on one file. */
async function openLog(file) {
  selectTab($("tab-tools"));
  showPane("logs");
  await refreshLogs();
  if ([...$("log-file").options].some((o) => o.value === file)) { $("log-file").value = file; await showLog(); }
}

async function renderProjectDb(line, name) {
  const title = `<span class="panel-title">${esc(t("Database"))}</span>`;
  try {
    const db = await invoke("project_db", { name });
    if (!db.available) {
      line.innerHTML = `${title}<span class="hint">${esc(db.name)} · ${esc(t("the database cannot be seen while the services are off."))}</span>`;
      return;
    }
    const passForm = line.nextElementSibling;
    passForm.hidden = !db.exists || !db.canOwn;
    const who = { user: db.user };
    const login = db.own ? t("user {user} · own password", who) : db.rootPassword ? t("user {user} · root password", who) : t("user {user} · empty password", who);
    line.innerHTML = db.exists
      ? `${title}<span><strong>${esc(db.name)}</strong> <span class="hint">${esc(db.engine)} · ${esc(db.server)} · ${esc(login)}</span></span>
         <button class="btn" type="button" data-dbopen="${esc(name)}">${icon("database")}<span>${esc(t("Open the database"))}</span></button>
         <button class="btn btn-quiet" type="button" data-backup="${esc(name)}">${esc(t("Back up"))}</button>
         <button class="btn btn-quiet" type="button" data-db-import="${esc(name)}" title="${esc(t("Import a .sql, .sql.gz or .zip export (backs up first)"))}">${esc(t("Import SQL…"))}</button>
         <button class="btn btn-danger" type="button" data-db-drop="${esc(name)}">${esc(t("Delete"))}</button>`
      : `${title}<span class="hint">${esc(t("{name} does not exist.", { name: db.name }))}</span>
         <button class="btn" type="button" data-db-create="${esc(name)}">${esc(t("Create"))}</button>
         <button class="btn btn-quiet" type="button" data-db-import="${esc(name)}" title="${esc(t("Import a .sql, .sql.gz or .zip export (backs up first)"))}">${esc(t("Import SQL…"))}</button>`;
  } catch (e) {
    line.innerHTML = `${title}<span class="hint">${esc(String(e))}</span>`;
  }
}

/** "blog_2026-12-01_14-30-05.zip" -> { name: "blog", when: localized date and time } */
function parseBackup(file) {
  const m = file.match(/^(.*)_(\d{4})-(\d{2})-(\d{2})_(\d{2})-(\d{2})-\d{2}\.zip$/);
  if (!m) return { name: file, when: "" };
  const name = m[1] === "_databases" ? t("All databases") : m[1];
  const date = new Date(+m[2], +m[3] - 1, +m[4], +m[5], +m[6]);
  return { name, when: date.toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" }) };
}

function renderBackups(list) {
  const el = $("backups");
  if (!list.length) {
    el.innerHTML = `<li class="empty-line">${esc(t("No backups yet. The archive button in the projects table backs up that project's files and database together."))}</li>`;
    return;
  }
  el.innerHTML = list.map((file) => {
    const b = parseBackup(file);
    return `<li><span><span class="b-name">${esc(b.name)}</span><span class="b-when">${esc(b.when || file)}</span></span>
      <button class="btn" type="button" data-restore="${esc(file)}">${icon("restore")}${esc(t("Restore"))}</button></li>`;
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
  document.querySelectorAll(".suffix").forEach((el) => { el.textContent = `.${overview.tld}`; });
  document.querySelector('[data-tool="bash"]:not([data-project])').hidden = !overview.tools.bash;
  document.querySelector('[data-tool="code"]:not([data-project])').hidden = !overview.tools.code;
  renderCron();
  const admins = [["", t("None")], ["phpmyadmin", "phpMyAdmin"], ["adminer", "Adminer"], ["heidisql", "HeidiSQL"], ["dbeaver", "DBeaver"]];
  $("s-dbadmin").innerHTML = admins.map(([id, label]) => `<option value="${id}"${id === (overview.settings.dbadmin || "") ? " selected" : ""}>${esc(label)}</option>`).join("");
  if ($("new-form").hidden) {
    $("new-php").innerHTML = phpOptions(overview.settings.php);
    updateNewForm();
  }

  const s = overview.settings;
  const form = $("settings").elements;
  // A background refresh must not wipe what the user is typing.
  if (!$("settings").contains(document.activeElement)) {
    for (const radio of form.web) radio.checked = radio.value === s.web;
    for (const key of "port db_port pg_port redis_port memcached_port mail_port smtp_port https_port php_port".split(" ")) form[key].value = s[key];
    form.autostart.checked = s.autostart;
    form.www.value = s.www;
    form.www.placeholder = overview.wwwDefault;
    form.tld.innerHTML = overview.tlds.map((x) => `<option value="${esc(x)}"${x === overview.tld ? " selected" : ""}>.${esc(x)}</option>`).join("");
  }
  $("s-logon").checked = overview.runAtLogon;
  $("s-path").checked = overview.onPath;
  $("s-ssl").checked = overview.ssl;
  $("trust-ca").hidden = !overview.ssl || overview.caTrusted;
  $("profiles").innerHTML = overview.profiles.length
    ? overview.profiles.map((name) => `<li><span>${esc(name)}</span><span class="row">
        <button class="btn" type="button" data-profile-apply="${esc(name)}">${esc(t("Apply"))}</button>
        <button class="btn btn-quiet" type="button" data-profile-delete="${esc(name)}">${esc(t("Delete"))}</button></span></li>`).join("")
    : `<li class="hint">${esc(t("No profiles yet."))}</li>`;

  $("cache-size").textContent = t("Now: {size}.", { size: bytes(overview.disk.cache) });
  $("update-hint").textContent = overview.update
    ? t("Version {version} is available; you have {current}.", { version: overview.update.version, current: overview.version })
    : t("You have version {current}. Locarust checks GitHub when it starts and every hour.", { current: overview.version });
  const update = $("update-btn");
  update.hidden = !overview.update;
  if (overview.update) update.textContent = t("v{version} ready · Update", { version: overview.update.version });
}

// ---------- Interactions ----------

document.addEventListener("click", async (event) => {
  const el = event.target.closest("button, a[data-open], input[data-ext]");
  if (!el) return;
  if (el.tagName === "A") event.preventDefault();
  const d = el.dataset;
  try {
    if (d.dbopen !== undefined) await openDatabase(el, d.dbopen);
    else if (d.dbadmin !== undefined) { await run(el, "set_dbadmin", { id: d.dbadmin }); refreshComponents(); }
    else if (d.dbsite) await invoke("open", { target: "dbadmin-site", name: d.dbsite });
    else if (d.deploy) await openDeploy(d.deploy, false);
    else if (d.deployClone !== undefined) await openDeploy("", true);
    else if (d.tool) await invoke("open_tool", { tool: d.tool, name: d.project || null });
    else if (d.site) await invoke("open", { target: "site", name: d.site });
    else if (d.folder) await invoke("open", { target: "folder", name: d.folder });
    else if (d.open) await invoke("open", { target: d.open });
    else if (d.svc) {
      const pending = { restart: t("Restarting {name}…", { name: d.name }), stop: t("Stopping {name}…", { name: d.name }), start: t("Starting {name}…", { name: d.name }) }[d.svc];
      await run(el, "service_action", { name: d.name, action: d.svc }, pending);
      refreshServices();
    }
    else if (d.settings) toggleProjectSettings(el, d.settings);
    else if (d.favorite) {
      await run(el, "set_favorite", { name: d.favorite, on: el.getAttribute("aria-pressed") !== "true" });
      await refreshOverview();
      // The row moved and was redrawn: keep the keyboard on its star.
      document.querySelector(`[data-favorite="${d.favorite}"]`)?.focus();
    }
    else if (d.backup) { await run(el, "backup_project", { name: d.backup }, t("Backing up {name}…", { name: d.backup })); refreshOverview(); }
    else if (d.restore) { await run(el, "restore", { zip: d.restore }, t("Restoring…")); refreshOverview(); }
    else if (d.action === "backup-dbs") { await run(el, "backup_databases", {}, t("Backing up the databases…")); refreshOverview(); }
    else if (d.install) {
      await run(el, "install_component", { id: d.id, folder: d.install }, t("Downloading and verifying {name}…", { name: d.install }));
      // A database manager is served by the web server: apply the config, and pick it if none is chosen.
      if (["phpmyadmin", "adminer"].includes(d.id)) {
        if (!overview.settings.dbadmin) await run(null, "set_dbadmin", { id: d.id });
        if (phase === "running") await run(null, "apply_configs", {});
        await refreshOverview();
      }
      refreshComponents();
    }
    else if (d.use !== undefined) { await run(el, "set_service", { service: d.id, version: d.use }); say(d.use ? t("{name} selected.", { name: d.use }) : t("Switched off."), "ok"); refreshComponents(); }
    else if (d.remove) { await run(el, "remove_component", { id: d.id, folder: d.remove }, t("Removing {name}…", { name: d.remove })); refreshComponents(); }
    else if (d.action === "refresh-catalog") { await run(el, "refresh_catalog", {}, t("Downloading the catalog…")); refreshComponents(); }
    else if (d.action === "port-doctor") await portDoctor(el);
    else if (d.action === "port-fix") await fixPorts(el);
    else if (d.cronDelete) { await saveCron(overview.cron.filter((_, i) => i !== Number(d.cronDelete))); }
    else if (d.update) {
      await run(el, "install_component", { id: d.id, folder: d.update }, t("Downloading and verifying {name}…", { name: d.update }));
      if (d.old && overview.settings[d.id] === d.old) await run(null, "set_service", { service: d.id, version: d.update });
      say(t("{name} installed.", { name: d.update }), "ok");
      refreshComponents();
      refreshOverview();
    }
    else if (d.profileApply) { await run(el, "apply_profile", { name: d.profileApply }); refreshOverview(); }
    else if (d.profileDelete) { await run(el, "delete_profile", { name: d.profileDelete }); say(t("Profile deleted."), "ok"); refreshOverview(); }
    else if (d.siteConf) await run(el, "edit_site_conf", { name: d.siteConf });
    else if (d.siteReset) { await run(el, "reset_site_conf", { name: d.siteReset }); refreshOverview(); }
    else if (d.action === "apply") await run(el, "apply_configs", {}, t("Applying…"));
    else if (d.edit) await invoke("edit_config", { target: d.edit });
    else if (d.dbCreate) { await run(el, "create_project_db", { name: d.dbCreate }); renderProjectDb(el.closest("[data-db-line]"), d.dbCreate); }
    else if (d.share) {
      const url = await run(el, "share_project", { name: d.share }, t("Opening a public address for {name}… The first time cloudflared is downloaded.", { name: d.share }));
      let copied = true;
      try { await navigator.clipboard.writeText(url); } catch { copied = false; }
      say(copied ? t("{name} is on the internet at {url} (copied). Anyone with the address can open it.", { name: d.share, url })
        : t("{name} is on the internet at {url}. Anyone with the address can open it.", { name: d.share, url }), "ok");
    }
    else if (d.proxyOff) await run(el, "set_project_proxy", { name: d.proxyOff, port: 0 });
    else if (d.devStart) await startDev(el, d.devStart, overview.projects.find((p) => p.name === d.devStart)?.devCommand || "");
    else if (d.devStop) { await run(el, "stop_dev", { name: d.devStop }); say(t("Dev server stopped."), "ok"); }
    else if (d.devLog) await openLog(`dev-${d.devLog}.log`);
    else if (d.doctorFix) await doctorFix(el, d.doctorFix);
    else if (d.doctorAgain) await renderDoctor(el.closest("[data-doctor-line]"), d.doctorAgain);
    else if (d.linuxCheck) await linuxCheck(el, d.linuxCheck);
    else if (d.compatCheck) await compatCheck(el, d.compatCheck);
    else if (d.action === "server-probe") { await run(el, "save_server_probe", {}); say(t("lr-probe.php is in the opened folder: upload it to the live site, open https://your-site/lr-probe.php once and paste the text into Server profile."), "ok"); }
    else if (d.unshare) { await run(el, "unshare_project", { name: d.unshare }); say(t("Sharing stopped."), "ok"); }
    else if (d.dbImport) {
      if (await run(el, "import_sql", { name: d.dbImport })) renderProjectDb(el.closest("[data-db-line]"), d.dbImport);
    }
    else if (d.dbDrop) {
      // Two-step confirmation: the first click warns, the second deletes (after a backup).
      if (el.dataset.confirm !== "1") { el.dataset.confirm = "1"; el.textContent = t("Are you sure? Delete"); return; }
      await run(el, "drop_project_db", { name: d.dbDrop }, t("Backing up and deleting…"));
      renderProjectDb(el.closest("[data-db-line]"), d.dbDrop);
    }
    else if (d.ext) { await run(null, "set_php_extension", { name: d.ext, on: el.checked }, t("Applying…")); }
    else if (d.deleteProject) {
      if (el.dataset.confirm !== "1") { el.dataset.confirm = "1"; el.lastChild.textContent = t("Are you sure? Delete"); return; }
      const withDb = !!el.closest(".panel-line").querySelector("[data-delete-db]")?.checked;
      await run(el, "delete_project", { name: d.deleteProject, withDb }, t("Backing up and deleting…"));
      refreshOverview();
    }
    else if (d.bin) await invoke("open", { target: "bin", name: d.bin });
    else if (d.action === "check-update") {
      const found = await run(el, "check_update", {}, t("Checking for updates…"));
      say(found ? t("A new version is ready: v{version}", { version: found }) : t("Locarust is up to date (v{version}).", { version: overview.version }), "ok");
      refreshOverview();
    }
    else if (d.action === "clear-cache") { await run(el, "clear_cache", {}); refreshOverview(); }
    else if (d.app) openAppForm(d.app);
    else if (d.copy !== undefined) { await navigator.clipboard.writeText(d.copy); say(t("Copied."), "ok"); }
    else if (d.url) await invoke("open", { target: "url", name: d.url });
    else if (d.action === "fix-hosts") { await run(el, "fix_hosts", {}, t("Waiting for administrator approval…")); refreshOverview(); }
  } catch (e) {
    if (!$("message").textContent) say(String(e), "error");
  }
});

// ---------- New project ----------

let templates = [];

/** Shows the fields that fit the chosen template and loads its versions. */
async function updateNewForm() {
  const id = $("new-template").value || "blank";
  const tpl = templates.find((x) => x.id === id);
  const blank = id === "blank";
  const git = id === "git";
  $("new-db-wrap").hidden = !(blank || git) || !overview?.settings.mysql;
  $("new-repo-wrap").hidden = !git;
  $("new-repo").required = git;
  $("new-hint").textContent = blank
    ? t("Lowercase letters, digits and hyphens. The folder, database and hosts entry are created together.")
    : git
      ? t("Cloned with Git for Windows; Composer packages are installed and a Laravel .env is prepared. Private repositories ask for your Git sign-in.")
      : t("Downloaded and installed with its database and config. Pick the version and the PHP version it runs on.");
  const wrap = $("new-version-wrap");
  const select = $("new-version");
  wrap.hidden = blank || git;
  if (blank || git || select.dataset.for === id) return;
  select.dataset.for = id;
  select.disabled = true;
  select.innerHTML = `<option value="">${esc(t("Loading versions…"))}</option>`;
  try {
    const list = await invoke("template_versions", { template: id });
    if (select.dataset.for !== id) return;
    select.innerHTML = `<option value="">${esc(t("Latest"))}</option>` +
      list.map((v) => `<option value="${esc(v.value)}">${esc(`${tpl?.name || id} ${v.label}`)}</option>`).join("");
  } catch (e) {
    select.innerHTML = `<option value="">${esc(t("Latest"))}</option>`;
    say(String(e), "error");
    select.dataset.for = "";
  } finally {
    select.disabled = false;
  }
}

invoke("templates").then((list) => {
  templates = list;
  $("new-template").innerHTML = list.map((x) => `<option value="${esc(x.id)}">${esc(x.name)}</option>`).join("");
});
$("new-template").addEventListener("change", updateNewForm);
// The project name follows the repository name until the user types one.
$("new-repo").addEventListener("input", () => {
  const name = $("new-name");
  if (name.value && name.dataset.auto !== name.value) return;
  const last = $("new-repo").value.trim().replace(/\.git$/, "").split(/[\/:]/).pop() || "";
  name.value = name.dataset.auto = last.toLowerCase().replace(/[^a-z0-9-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 63);
});

$("new-project").addEventListener("click", () => {
  $("new-form").hidden = false;
  updateNewForm();
  $("new-name").focus();
});
$("new-cancel").addEventListener("click", () => { $("new-form").hidden = true; });

listen("progress", (e) => {
  const { pct, text } = e.payload;
  const bar = $("new-bar");
  if (pct === null || pct === undefined) bar.removeAttribute("value");
  else bar.value = pct;
  $("new-step").textContent = text;
});

$("new-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const form = event.target;
  const name = $("new-name").value.trim();
  const template = $("new-template").value || "blank";
  const label = $("new-template").selectedOptions[0]?.textContent || template;
  const controls = [...form.querySelectorAll("input, select, button")];
  controls.forEach((c) => { c.disabled = true; });
  $("new-bar").removeAttribute("value");
  $("new-step").textContent = "";
  $("new-progress").hidden = false;
  try {
    await run(null, "quick_app", {
      template, name,
      version: template === "blank" || template === "git" ? "" : $("new-version").value,
      repo: template === "git" ? $("new-repo").value.trim() : "",
      php: $("new-php").value,
      withDb: $("new-db").checked && !$("new-db-wrap").hidden,
    }, t("Installing {template}: {name}…", { template: label, name }));
    $("new-name").value = "";
    $("new-repo").value = "";
    form.hidden = true;
    refreshOverview();
  } catch { /* message shown, the form stays open */ }
  finally {
    controls.forEach((c) => { c.disabled = false; });
    $("new-progress").hidden = true;
  }
});

// ---------- Settings ----------

$("settings").addEventListener("submit", async (event) => {
  event.preventDefault();
  const f = event.target.elements;
  const settings = { web: f.web.value, autostart: f.autostart.checked, tld: f.tld.value, www: f.www.value };
  const newSuffix = f.tld.value !== overview.tld;
  for (const key of "port db_port pg_port redis_port memcached_port mail_port smtp_port https_port php_port".split(" ")) settings[key] = Number(f[key].value);
  try {
    const restart = await run(event.submitter, "save_settings", { settings });
    say(t("Settings saved."), "ok");
    if (newSuffix && overview.projects.length) await run(null, "fix_hosts", {}, t("Waiting for administrator approval…")).catch(() => {});
    if (restart) {
      await run(null, "restart", {}, t("Restarting with the new settings…"));
      say(t("The services run with the new settings."), "ok");
    }
    refreshOverview();
  } catch { /* message shown */ }
});

$("www-browse").addEventListener("click", async () => {
  const input = $("settings").elements.www;
  try {
    const path = await invoke("pick_folder", { start: input.value.trim() || overview.wwwDefault, projects: true });
    if (path) input.value = path;
  } catch (e) { say(String(e), "error"); }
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
    say(event.target.checked ? t("Tools added to PATH; usable in newly opened terminals.") : t("Tools removed from PATH."), "ok");
  } catch (e) {
    say(String(e), "error");
    event.target.checked = !event.target.checked;
  }
});

$("s-ssl").addEventListener("change", async (event) => {
  try {
    await run(null, "set_ssl", { on: event.target.checked }, event.target.checked ? t("Preparing certificates (Windows may ask for confirmation)…") : t("Turning HTTPS off…"));
    refreshOverview();
    refreshSsl().catch(reportError);
  } catch { event.target.checked = !event.target.checked; }
});
$("trust-ca").addEventListener("click", (event) => run(event.currentTarget, "trust_ca", {}, t("Waiting for Windows confirmation…")).then(refreshOverview).catch(() => {}));

$("profile-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await run(event.submitter, "save_profile", { name: $("profile-name").value });
    $("profile-name").value = "";
    refreshOverview();
  } catch { /* message shown */ }
});

$("s-lang").addEventListener("change", async (event) => {
  try {
    await invoke("set_language", { code: event.target.value });
    location.reload();
  } catch (e) { say(String(e), "error"); }
});

// ---------- Server: FTP / FTPS / SFTP ----------

/** state -> [label, side]: "publish" (local change), "download" (server change), "both" (pick one). */
const DEPLOY_STATES = {
  added: ["New", "publish"], modified: ["Changed", "publish"], deleted: ["Deleted here; delete on the server", "publish"],
  server_added: ["New on the server", "download"], server_modified: ["Changed on the server", "download"],
  server_deleted: ["Deleted on the server; delete here", "download"],
  conflict: ["Changed on both sides", "both"], differs: ["Different, never synced", "both"],
};
// Listed so lang/en.json picks them up; DEPLOY_STATES holds the English keys.
void [t("New"), t("Changed"), t("Deleted here; delete on the server"), t("New on the server"), t("Changed on the server"),
  t("Deleted on the server; delete here"), t("Changed on both sides"), t("Different, never synced")];
let deploy = { name: "", clone: false, changes: [] };

function deployFields() {
  const proto = $("dp-protocol").value;
  document.querySelectorAll("#deploy-form [data-proto]").forEach((el) => { el.hidden = el.dataset.proto !== proto; });
  if (["", "21", "22"].includes($("dp-port").value)) $("dp-port").value = proto === "sftp" ? 22 : 21;
}
$("dp-protocol").addEventListener("change", deployFields);

function deployView(view) {
  $("deploy-form").hidden = view !== "form";
  $("deploy-changes").hidden = view !== "changes";
}

function deployBusy(on) {
  $("dp-progress").hidden = !on;
  if (on) { $("dp-bar").removeAttribute("value"); $("dp-step").textContent = t("Connecting…"); }
  document.querySelectorAll("#deploy-dialog button").forEach((b) => { if (b.closest("form")?.method !== "dialog") b.disabled = on; });
  if (!on) updateDeployButtons();
}

async function openDeploy(name, clone) {
  deploy = { name, clone, changes: [] };
  const info = clone ? null : await invoke("deploy_info", { name });
  const r = info?.remote || { protocol: "sftp", host: "", port: 22, user: "", path: "", key_file: "", insecure_tls: false };
  $("deploy-title").textContent = clone ? t("New project from a server") : t("{name} · server", { name });
  document.querySelectorAll("#deploy-form [data-clone-only]").forEach((el) => { el.hidden = !clone; });
  $("dp-name").required = clone;
  $("dp-name").value = "";
  $("dp-protocol").value = r.protocol;
  $("dp-host").value = r.host;
  $("dp-port").value = r.port || "";
  $("dp-user").value = r.user;
  deploy.path = r.path; // kept as saved; new connections use the server's login folder
  $("dp-key").value = r.key_file;
  $("dp-insecure").checked = r.insecure_tls;
  $("dp-pass").value = "";
  $("dp-pass").placeholder = info?.hasPassword ? t("(saved)") : "";
  $("dp-submit").textContent = clone ? t("Download the site") : t("Save and test");
  $("dp-forget").hidden = !info;
  $("dp-server").textContent = info ? `${r.protocol}://${r.user}@${r.host}${r.path}` : "";
  deployFields();
  $("dp-progress").hidden = true;
  deployView(info ? "changes" : "form");
  $("dp-list").innerHTML = "";
  $("deploy-dialog").showModal();
  if (info) await refreshDeploy();
  else (clone ? $("dp-name") : $("dp-host")).focus();
}

function remoteFromForm() {
  return {
    protocol: $("dp-protocol").value, host: $("dp-host").value.trim(), port: Number($("dp-port").value) || 0,
    user: $("dp-user").value.trim(), path: deploy.path || "", key_file: $("dp-key").value.trim(),
    insecure_tls: $("dp-insecure").checked,
  };
}

$("deploy-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const remote = remoteFromForm();
  const password = $("dp-pass").value;
  deployBusy(true);
  try {
    if (deploy.clone) {
      await run(null, "deploy_clone", { name: $("dp-name").value, remote, password });
      $("deploy-dialog").close();
      refreshOverview();
      return;
    }
    await run(null, "deploy_save", { name: deploy.name, remote, password: password || null });
    const saved = (await invoke("deploy_info", { name: deploy.name }))?.remote || remote;
    deploy.path = saved.path;
    $("dp-server").textContent = `${saved.protocol}://${saved.user}@${saved.host}${saved.path}`;
    $("dp-forget").hidden = false;
    deployView("changes");
    refreshOverview();
    deployBusy(false);
    await refreshDeploy();
  } catch { /* message shown */ } finally { deployBusy(false); }
});

async function refreshDeploy() {
  deployBusy(true);
  try {
    deploy.changes = await run(null, "deploy_status", { name: deploy.name });
    renderDeployList();
    say(deploy.changes.length ? t("{count} differences found.", { count: deploy.changes.length }) : t("Everything is in sync."), "ok");
  } catch (e) {
    $("dp-list").innerHTML = `<p class="hint dp-empty">${esc(String(e))}</p>`;
  } finally { deployBusy(false); }
}

function renderDeployList() {
  const rows = (side) => deploy.changes.filter((c) => [side, "both"].includes(DEPLOY_STATES[c.state][1])).map((c) => {
    // Only plain local or server changes are ticked; deletions and conflicts need a deliberate choice.
    const checked = ["added", "modified", "server_added", "server_modified"].includes(c.state);
    return `<label class="dp-item" data-state="${esc(c.state)}"><input type="checkbox" data-side="${side}" data-path="${esc(c.path)}"${checked ? " checked" : ""}>
      <span class="dp-path">${esc(c.path)}</span><span class="dp-state">${esc(t(DEPLOY_STATES[c.state][0]))}</span><span class="num">${bytes(c.size)}</span></label>`;
  }).join("");
  const publish = rows("publish");
  const download = rows("download");
  $("dp-list").innerHTML = !deploy.changes.length
    ? `<p class="dp-empty">${icon("refresh")} ${esc(t("Everything is in sync."))}</p>`
    : (publish ? `<h3>${esc(t("Changed here · to publish"))}</h3>${publish}` : "")
      + (download ? `<h3>${esc(t("Changed on the server · to download"))}</h3>${download}` : "");
  updateDeployButtons();
}

function deployChecked(side) {
  return [...document.querySelectorAll(`#dp-list input[data-side="${side}"]:checked`)].map((x) => x.dataset.path);
}

function updateDeployButtons() {
  const up = deployChecked("publish").length;
  const down = deployChecked("download").length;
  $("dp-publish").querySelector("span").textContent = t("Publish ({count})", { count: up });
  $("dp-download").querySelector("span").textContent = t("Download ({count})", { count: down });
  $("dp-publish").disabled = !up;
  $("dp-download").disabled = !down;
}

// A file changed on both sides can go one way only.
$("dp-list").addEventListener("change", (event) => {
  const box = event.target;
  if (box.checked) {
    const other = box.dataset.side === "publish" ? "download" : "publish";
    document.querySelectorAll(`#dp-list input[data-side="${other}"]`).forEach((x) => { if (x.dataset.path === box.dataset.path) x.checked = false; });
  }
  updateDeployButtons();
});

async function deployRun(command, side) {
  const paths = deployChecked(side);
  deployBusy(true);
  try { await run(null, command, { name: deploy.name, paths }); } catch { /* message shown */ }
  deployBusy(false);
  const note = $("message").textContent;
  await refreshDeploy();
  say(note, "ok");
}
$("dp-publish").addEventListener("click", () => deployRun("deploy_publish", "publish"));
$("dp-download").addEventListener("click", () => deployRun("deploy_download", "download"));
$("dp-refresh").addEventListener("click", () => refreshDeploy());
$("dp-settings").addEventListener("click", () => deployView("form"));
$("dp-forget").addEventListener("click", async (event) => {
  const el = event.currentTarget;
  if (el.dataset.confirm !== "1") { el.dataset.confirm = "1"; el.textContent = t("Are you sure? Remove"); return; }
  el.dataset.confirm = "";
  el.textContent = t("Remove the connection");
  await run(el, "deploy_forget", { name: deploy.name });
  $("deploy-dialog").close();
  refreshOverview();
});
listen("deploy-progress", (e) => {
  const { pct, text } = e.payload;
  if (pct === null || pct === undefined) $("dp-bar").removeAttribute("value"); else $("dp-bar").value = pct;
  $("dp-step").textContent = text;
});
// No closing with Esc during a transfer.
$("deploy-dialog").addEventListener("cancel", (e) => { if (!$("dp-progress").hidden) e.preventDefault(); });

// ---------- Clone from Laragon / XAMPP / WampServer ----------
// The other program is only read: folders are copied, databases are exported (from a copy of the
// data folder when the server is stopped) and checked after the import.

// The programs Locarust can import from, with the folder they usually install to.
const IMPORT_KINDS = { laragon: ["Laragon", "C:\\laragon"], xampp: ["XAMPP", "C:\\xampp"], wamp: ["WampServer", "C:\\wamp64"] };
let imp = null;
let importFound = null; // installs found on this computer: [{ kind, root }]
let importKind = "";

function importView(view) {
  for (const id of ["im-review", "im-done"]) $(id).hidden = id !== `im-${view}`;
  $("im-progress").hidden = view !== "busy";
}

const foundRoots = (kind) => (importFound || []).filter((f) => f.kind === kind).map((f) => f.root);

async function showImportPane() {
  if (!importFound) {
    $("im-kinds").innerHTML = `<p class="hint">${esc(t("Looking for installs…"))}</p>`;
    try { importFound = await invoke("import_sources"); } catch { importFound = []; }
  }
  renderImportKinds();
}

function renderImportKinds() {
  $("im-kinds").innerHTML = Object.entries(IMPORT_KINDS).map(([id, [name]]) => {
    const roots = foundRoots(id);
    const note = roots.length ? t("Found: {path}", { path: roots.join(", ") }) : t("Not found in the usual folders");
    return `<button type="button" class="im-source im-kind" data-kind="${id}" aria-pressed="${id === importKind}"><strong>${esc(name)}</strong><span>${esc(note)}</span></button>`;
  }).join("");
  $("im-where").hidden = !importKind;
}

$("im-kinds").addEventListener("click", (e) => {
  const b = e.target.closest("[data-kind]");
  if (!b) return;
  importKind = b.dataset.kind;
  const [name, guess] = IMPORT_KINDS[importKind];
  const roots = foundRoots(importKind);
  renderImportKinds();
  $("im-where-hint").textContent = roots.length
    ? t("{name} was found here. Scan it, or choose another folder.", { name })
    : t("{name} is not in its usual folder. Choose the folder it is installed in.", { name });
  $("im-path").value = roots[0] || guess;
  $("im-path").placeholder = guess;
  $("im-path").focus();
});
$("im-browse").addEventListener("click", async () => {
  try {
    const path = await invoke("pick_folder", { start: $("im-path").value.trim() });
    if (path) $("im-path").value = path;
  } catch (e) { say(String(e), "error"); }
});
$("im-folder").addEventListener("submit", (e) => { e.preventDefault(); const p = $("im-path").value.trim(); if (p) scanImport(p); });
$("im-back").addEventListener("click", () => $("import-dialog").close());
$("im-logs").addEventListener("click", () => invoke("open", { target: "logs" }).catch((e) => say(String(e), "error")));

async function scanImport(root) {
  importView("busy");
  if (!$("import-dialog").open) $("import-dialog").showModal();
  $("im-bar").removeAttribute("value");
  $("im-step").textContent = t("Reading {path}…", { path: root });
  try {
    imp = await invoke("import_scan", { root });
  } catch (e) {
    $("import-dialog").close();
    say(String(e), "error");
    return;
  }
  renderImport();
  importView("review");
  document.querySelector("#im-review .im-scroll").scrollTop = 0;
}

const sameName = (a, b) => (a || "").toLowerCase() === (b || "").toLowerCase();

/** "blog, shop" for the projects that use a database. */
function importUsers(db) {
  return imp.projects.filter((p) => sameName(p.database, db)).map((p) => p.folder).join(", ");
}

/** Ticks a project's database (on the server in use, otherwise the first one that has it). */
function tickDatabase(name) {
  if (!name) return;
  const order = [...imp.servers.keys()].sort((a, b) => imp.servers[b].main - imp.servers[a].main);
  for (const i of order) {
    const j = imp.servers[i].databases.findIndex((d) => sameName(d.name, name));
    if (j >= 0) {
      const box = document.querySelector(`#im-servers input[data-s="${i}"][data-db="${j}"]`);
      if (box) box.checked = true;
      return;
    }
  }
}

function renderImport() {
  const tld = overview.settings?.tld || "slw";
  $("im-summary").textContent = t("{source} in {path}: {projects} project folders, {servers} database servers.",
    { source: imp.label, path: imp.root, projects: imp.projects.length, servers: imp.servers.length });
  $("im-projects").innerHTML = imp.projects.map((p, i) => {
    const target = p.php ? versionLabel(p.php) : t("default PHP");
    let php = p.phpSource ? `PHP ${p.phpSource} → ${target}` : target;
    if (p.phpInstall) php += ` · ${t("will be downloaded")}`;
    if (p.phpSource && !p.phpExact) php += ` · ${t("closest available")}`;
    const notes = [];
    if (p.database) notes.push(t("database {name}", { name: p.database }));
    if (p.domains.length) notes.push(p.domains.join(", "));
    return `<div class="im-row">
      <input type="checkbox" data-p="${i}"${p.checked ? " checked" : ""} aria-label="${esc(p.folder)}">
      <div><b>${esc(p.folder)}</b> <span class="im-meta">${esc(p.stack)} · ${bytes(p.size)}</span>
        <div class="im-meta">${esc(php)}${notes.length ? ` · ${esc(notes.join(" · "))}` : ""}</div>
        ${p.root ? `<div class="im-meta im-note">${esc(t("Served from {path} there; Locarust picks the web folder itself (public, web or the project folder).", { path: p.root }))}</div>` : ""}</div>
      <label class="field-inline"><input data-name="${i}" value="${esc(p.name)}" spellcheck="false" autocomplete="off" aria-label="${esc(t("Project name"))}"><span class="suffix">.${esc(tld)}</span></label>
    </div>`;
  }).join("") || `<p class="hint dp-empty">${esc(t("No project folders."))}</p>`;

  $("im-servers").innerHTML = imp.servers.map((s, i) => {
    const state = s.running ? t("running, read directly") : t("stopped, a copy of its data ({size}) will be read", { size: bytes(s.dataSize) });
    const dbs = s.databases.map((d, j) => {
      const used = importUsers(d.name);
      return `<label class="im-db" title="${esc(d.name)}"><input type="checkbox" data-s="${i}" data-db="${j}">
        <span class="im-dbname">${esc(d.name)}</span>${used ? `<span class="im-used">${esc(used)}</span>` : ""}<span class="num">${bytes(d.size)}</span></label>`;
    }).join("");
    return `<div class="im-server">
      <div class="im-server-head">
        <strong>${esc(s.label)}</strong>
        <span class="im-meta grow">${esc(state)}${s.main ? ` · ${esc(t("in use"))}` : ""}</span>
        ${s.running ? `<label class="row"><span class="im-meta">${esc(t("root password"))}</span><input type="password" data-pw="${i}" value="${esc(s.password)}" autocomplete="off"></label>` : ""}
        <button class="btn btn-quiet" type="button" data-all="${i}">${esc(t("Select all"))}</button>
        <button class="btn btn-quiet" type="button" data-none="${i}">${esc(t("Clear"))}</button>
      </div>
      <div class="im-dbs">${dbs || `<span class="hint">${esc(t("No databases."))}</span>`}</div>
    </div>`;
  }).join("") || `<p class="hint">${esc(t("No MySQL/MariaDB data was found."))}</p>`;
  imp.projects.forEach((p) => { if (p.checked) tickDatabase(p.database); });
  updateImport();
}

function importPlan() {
  const projects = [...document.querySelectorAll("#im-projects input[data-p]:checked")].map((box) => {
    const p = imp.projects[box.dataset.p];
    return { folder: p.folder, name: document.querySelector(`#im-projects input[data-name="${box.dataset.p}"]`).value.trim(), php: p.php };
  });
  const servers = imp.servers.map((s, i) => ({
    id: s.id,
    password: document.querySelector(`#im-servers input[data-pw="${i}"]`)?.value ?? s.password,
    databases: [...document.querySelectorAll(`#im-servers input[data-s="${i}"]:checked`)].map((box) => s.databases[box.dataset.db].name),
  })).filter((s) => s.databases.length);
  return { root: imp.root, projects, servers };
}

function updateImport() {
  const plan = importPlan();
  const dbCount = plan.servers.reduce((n, s) => n + s.databases.length, 0);
  const names = plan.projects.map((p) => p.name);
  const valid = /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/;
  let warn = "";
  if (names.some((n) => !valid.test(n))) warn = t("A project name may only contain lowercase letters (a-z), digits and hyphens.");
  else if (new Set(names).size !== names.length) warn = t("Two projects have the same name.");
  else if (dbCount && !imp.target.running) warn = t("Start the services first: databases are imported into Locarust's running MySQL/MariaDB.");
  const toMaria = /mariadb/i.test(imp.target.mysql || "");
  const mixed = plan.servers.some((s) => imp.servers.find((x) => x.id === s.id).mariadb !== toMaria);
  const info = !warn && mixed ? t("MySQL and MariaDB differ in places; what had to be adapted is listed in the report.") : "";
  const projectBytes = plan.projects.reduce((n, p) => n + imp.projects.find((x) => x.folder === p.folder).size, 0);
  const dbBytes = plan.servers.reduce((n, s) => {
    const server = imp.servers.find((x) => x.id === s.id);
    return n + server.databases.filter((d) => s.databases.includes(d.name)).reduce((m, d) => m + d.size, 0);
  }, 0);
  $("im-size").textContent = t("About {size} will be copied (projects {projects}, databases {databases}).",
    { size: bytes(projectBytes + dbBytes), projects: bytes(projectBytes), databases: bytes(dbBytes) });
  $("im-warn").textContent = warn || info;
  $("im-warn").hidden = !(warn || info);
  $("im-start").disabled = !!warn || (!plan.projects.length && !dbCount);
  $("im-start").querySelector("span").textContent = t("Clone {projects} projects and {databases} databases", { projects: plan.projects.length, databases: dbCount });
}

$("im-projects").addEventListener("change", (e) => {
  const box = e.target.closest("input[data-p]");
  if (box?.checked) tickDatabase(imp.projects[box.dataset.p].database);
  updateImport();
});
$("im-projects").addEventListener("input", updateImport);
for (const [id, on] of [["im-pall", true], ["im-pnone", false]]) {
  $(id).addEventListener("click", () => {
    document.querySelectorAll("#im-projects input[data-p]").forEach((box) => {
      box.checked = on;
      if (on) tickDatabase(imp.projects[box.dataset.p].database);
    });
    updateImport();
  });
}
$("im-servers").addEventListener("change", updateImport);
$("im-servers").addEventListener("click", (e) => {
  const all = e.target.closest("[data-all]");
  const none = e.target.closest("[data-none]");
  const i = (all || none)?.dataset.all ?? (all || none)?.dataset.none;
  if (i === undefined) return;
  document.querySelectorAll(`#im-servers input[data-s="${i}"]`).forEach((box) => { box.checked = !!all; });
  updateImport();
});

$("im-start").addEventListener("click", async () => {
  const plan = importPlan();
  importView("busy");
  $("im-bar").value = 0;
  $("im-step").textContent = t("Starting…");
  try {
    const result = await invoke("import_run", { plan });
    $("im-report").textContent = result.report;
    importView("done");
    say(t("Cloning finished; the report is saved in the logs folder."), "ok");
    refreshOverview();
  } catch (e) {
    importView("review");
    say(String(e), "error");
  }
});
listen("import-progress", (e) => {
  const { pct, text } = e.payload;
  if (pct === null || pct === undefined) $("im-bar").removeAttribute("value"); else $("im-bar").value = pct;
  $("im-step").textContent = text;
});
// No closing with Esc while it works.
$("import-dialog").addEventListener("cancel", (e) => { if (!$("im-progress").hidden) e.preventDefault(); });

// ---------- Database manager ----------

/** Opens the chosen manager; with none chosen, shows where to choose one. */
async function openDatabase(button, project) {
  if (!overview.settings.dbadmin) {
    selectTab($("tab-components"));
    await refreshComponents();
    document.getElementById("comp-dbadmin")?.scrollIntoView({ block: "start" });
    say(t("Choose a database manager first: download phpMyAdmin or Adminer, or pick HeidiSQL or DBeaver."), "error");
    return;
  }
  await run(button, "open_db", { name: project || null });
}

function renderDbAdmins(list, chosen) {
  return `<section class="comp-group" id="comp-dbadmin"><h3>${esc(t("Database manager"))}</h3>
    <p class="hint">${esc(t("Opened by the database buttons. You can change it at any time."))}</p>
    ${list.map((m) => {
      const use = m.installed && !m.selected ? `<button class="btn" type="button" data-dbadmin="${esc(m.id)}">${esc(t("Use"))}</button>` : "";
      const off = m.selected ? `<button class="btn btn-quiet" type="button" data-dbadmin="">${esc(t("Stop using"))}</button>` : "";
      const get = m.kind === "desktop" && !m.installed ? `<button class="btn btn-quiet" type="button" data-dbsite="${esc(m.id)}">${icon("external")}${esc(t("Get it"))}</button>` : "";
      const state = m.selected ? t("In use") : m.installed ? t("Ready") : m.kind === "web" ? t("Not downloaded") : t("Not installed");
      const where = m.kind === "web" ? `localhost/${m.id}` : t("Desktop program");
      const versions = m.kind === "web" ? (window.__catalog.components.find((c) => c.id === m.id)?.versions || []).map((v) =>
        `<li><span class="comp-ver">${esc(v.version)}<small>${v.installed ? esc(t("installed")) : ""}</small></span><span class="comp-actions">${!v.installed
          ? `<button class="btn" type="button" data-id="${esc(m.id)}" data-install="${esc(v.folder)}">${esc(t("Download"))}</button>`
          : v.local ? "" : `<button class="btn btn-quiet" type="button" data-id="${esc(m.id)}" data-remove="${esc(v.folder)}">${esc(t("Remove"))}</button>`}</span></li>`).join("") : "";
      return `<div class="comp"><div class="comp-head"><span><span class="comp-name">${esc(m.name)}</span>
        <span class="comp-state" data-on="${m.selected}">${esc(state)} · ${esc(where)}</span></span><span class="row">${use}${off}${get}</span></div>
        ${versions ? `<ul class="comp-rows">${versions}</ul>` : ""}</div>`;
    }).join("")}</section>`;
}

$("s-dbadmin").addEventListener("change", async (event) => {
  try { await run(null, "set_dbadmin", { id: event.target.value }); refreshOverview(); } catch { refreshOverview(); }
});

$("dbpass-show").addEventListener("change", (e) => { $("dbpass").type = e.target.checked ? "text" : "password"; });
$("dbpass-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await run(event.submitter, "set_db_password", { password: $("dbpass").value }, t("Changing the password…"));
    refreshOverview();
  } catch { /* message shown */ }
});

// ---------- Port doctor ----------

const PORT_NAMES = {
  port: "Web", https_port: "HTTPS", php_port: "PHP (FastCGI)", db_port: "MySQL / MariaDB", pg_port: "PostgreSQL",
  redis_port: "Redis", memcached_port: "Memcached", mail_port: "Mailpit web UI", smtp_port: "Mailpit SMTP",
};
let portRows = [];

async function portDoctor(button) {
  portRows = await run(button, "port_doctor", {}, t("Checking ports…"));
  $("port-list").innerHTML = portRows.map((r) => {
    const state = r.status === "free" ? t("free")
      : r.status === "ours" ? t("in use by Locarust")
      : t("used by {program} (PID {pid})", { program: r.program, pid: r.pid });
    const fix = r.suggestion ? ` → <strong>${esc(r.suggestion)}</strong>` : "";
    return `<li data-status="${esc(r.status)}"><span>${esc(t(PORT_NAMES[r.key]))}</span><span class="num">${esc(r.port)}</span><span>${esc(state)}${fix}</span></li>`;
  }).join("");
  const busy = portRows.filter((r) => r.suggestion);
  document.querySelector('[data-action="port-fix"]').hidden = !busy.length;
  say(busy.length ? t("{count} ports are taken by other programs.", { count: busy.length }) : t("No other program uses the ports Locarust needs."), busy.length ? "error" : "ok");
}

async function fixPorts(button) {
  const settings = {};
  for (const r of portRows) if (r.suggestion) settings[r.key] = r.suggestion;
  const restart = await run(button, "save_settings", { settings });
  if (restart) await run(null, "restart", {}, t("Restarting with the new settings…"));
  say(t("Free ports saved."), "ok");
  await refreshOverview();
  await portDoctor(null);
}

// ---------- Scheduled tasks ----------

function renderCron() {
  $("cron-project").innerHTML = overview.projects.map((p) => `<option value="${esc(p.name)}">${esc(p.name)}</option>`).join("");
  $("cron-list").innerHTML = overview.cron.length
    ? overview.cron.map((j, i) => `<li><span><strong>${esc(j.project)}</strong> · ${esc(t("every {n} min", { n: j.every }))} · <code>${esc(j.command)}</code></span>
        <button class="btn btn-quiet" type="button" data-cron-delete="${i}">${esc(t("Delete"))}</button></li>`).join("")
    : `<li class="hint">${esc(t("No scheduled tasks."))}</li>`;
}

async function saveCron(jobs) {
  await run(null, "save_cron", { jobs });
  await refreshOverview();
}

$("cron-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const job = { project: $("cron-project").value, every: Number($("cron-every").value), command: $("cron-command").value.trim() };
  try {
    await saveCron([...overview.cron, job]);
    $("cron-command").value = "";
    say(t("Scheduled task added."), "ok");
  } catch { /* message shown */ }
});

// ---------- LR Tools ----------

const logsOpen = () => !$("view-tools").hidden && !$("pane-logs").hidden;

function showPane(name) {
  for (const b of document.querySelectorAll(".tool-nav [data-pane]")) {
    if (b.dataset.pane === name) b.setAttribute("aria-current", "page"); else b.removeAttribute("aria-current");
    $(`pane-${b.dataset.pane}`).hidden = b.dataset.pane !== name;
  }
  if (name === "logs") refreshLogs().catch(reportError);
  if (name === "ssl") refreshSsl().catch(reportError);
  if (name === "import") showImportPane();
  watchLogs();
}
document.querySelector(".tool-nav").addEventListener("click", (e) => {
  const b = e.target.closest("[data-pane]");
  if (b) showPane(b.dataset.pane);
});

// ---------- SSL certificates ----------

async function refreshSsl() {
  const ssl = await invoke("ssl_projects");
  $("ssl-projects").innerHTML = ssl.projects.map((p) => {
    const made = p.made ? t("made {date}", { date: new Date(p.made * 1000).toLocaleDateString(locale, { dateStyle: "medium" }) }) : t("none yet");
    const box = ssl.all
      ? `<span class="hint">${esc(t("on (all projects)"))}</span>`
      : `<label class="check"><input type="checkbox" data-ssl-project="${esc(p.name)}" aria-label="${esc(`HTTPS: ${p.name}`)}"${p.on ? " checked" : ""}> ${esc(t("on"))}</label>`;
    return `<tr><td><span class="p-name">${esc(p.name)}</span><span class="p-url">${esc(p.url)}</span>${p.own ? `<span class="p-url">${esc(t("Uses its own config file: add the HTTPS lines there."))}</span>` : ""}</td>
      <td>${box}</td><td class="hint">${esc(made)}</td>
      <td><button class="btn btn-quiet" type="button" data-ssl-renew="${esc(p.name)}"${p.made ? "" : " disabled"}>${icon("refresh")}${esc(t("Renew"))}</button></td></tr>`;
  }).join("") || `<tr><td colspan="4" class="hint">${esc(t("No projects yet."))}</td></tr>`;
}

$("ssl-projects").addEventListener("change", async (e) => {
  const box = e.target.closest("[data-ssl-project]");
  if (!box) return;
  try {
    await run(null, "set_project_ssl", { name: box.dataset.sslProject, on: box.checked },
      box.checked ? t("Preparing certificates (Windows may ask for confirmation)…") : t("Turning HTTPS off…"));
  } catch { box.checked = !box.checked; }
  refreshSsl().catch(reportError);
});
$("ssl-projects").addEventListener("click", async (e) => {
  const b = e.target.closest("[data-ssl-renew]");
  if (!b) return;
  try { await run(b, "renew_cert", { name: b.dataset.sslRenew }, t("Making a new certificate…")); } catch { /* message shown */ }
  refreshSsl().catch(reportError);
});

// ---------- Logs ----------

let logTimer = null;

async function refreshLogs() {
  const list = await invoke("logs");
  const select = $("log-file");
  const current = select.value;
  select.innerHTML = list.map((l) => `<option value="${esc(l.name)}">${esc(l.name)} · ${bytes(l.size)}</option>`).join("");
  if (list.some((l) => l.name === current)) select.value = current;
  await showLog();
}

async function showLog() {
  const name = $("log-file").value;
  const box = $("log-text");
  if (!name) { box.textContent = t("No log files yet. They appear once the services have run."); return; }
  const text = await invoke("log_tail", { name });
  const filter = $("log-filter").value.trim().toLowerCase();
  const shown = filter ? text.split("\n").filter((l) => l.toLowerCase().includes(filter)).join("\n") : text;
  if (box.textContent !== shown) {
    box.textContent = shown;
    if ($("log-follow").checked) box.scrollTop = box.scrollHeight;
  }
}

function watchLogs() {
  clearInterval(logTimer);
  if (!logsOpen() || document.hidden) return;
  logTimer = setInterval(() => showLog().catch(() => {}), 2000);
}

$("log-file").addEventListener("change", () => showLog().catch(reportError));
$("log-filter").addEventListener("input", () => showLog().catch(reportError));
document.addEventListener("visibilitychange", watchLogs);

// ---------- Components ----------

const GROUPS = [["web", "Web server"], ["php", "PHP"], ["database", "Database"], ["dbadmin", "Database manager"], ["cache", "Cache"], ["mail", "Mail"], ["runtime", "Runtimes"]];
// Listed so lang/en.json picks them up; GROUPS holds the English keys.
void [t("Web server"), t("Database"), t("Cache"), t("Mail"), t("Runtimes")];

async function refreshComponents() {
  const catalog = await invoke("components");
  const band = $("comp-updates");
  band.hidden = !catalog.updates.length;
  band.innerHTML = `<span>${esc(t("Patch releases are available:"))}</span><span class="row">${catalog.updates.map((u) =>
    `<button class="btn" type="button" data-id="${esc(u.id)}" data-update="${esc(u.newFolder)}" data-old="${esc(u.folder)}">${esc(u.name)} ${esc(u.from)} → ${esc(u.to)}</button>`).join("")}</span>`;
  window.__catalog = catalog;
  $("components").innerHTML = GROUPS.map(([kind, title]) => {
    if (kind === "dbadmin") return renderDbAdmins(catalog.dbadmins, catalog.dbadmin);
    const comps = catalog.components.filter((c) => c.kind === kind);
    if (!comps.length) return "";
    return `<section class="comp-group"><h3>${esc(t(title))}</h3>${comps.map((c) => renderComponent(c, catalog.web)).join("")}</section>`;
  }).join("");
  const php = [...document.querySelectorAll(".comp")].find((el) => el.querySelector(".comp-name")?.textContent === "PHP");
  if (php) {
    const list = await invoke("php_extensions");
    php.insertAdjacentHTML("beforeend", `<div class="ext-title">${esc(t("Extensions (every PHP version; the services restart on change)"))}</div>
      <div class="ext-grid">${list.map((x) => `<label class="check"><input type="checkbox" data-ext="${esc(x.name)}"${x.on ? " checked" : ""}> ${esc(x.label || x.name)}</label>`).join("")}</div>
      <p class="hint">${esc(t("Xdebug: debugging on port 9003, started by the XDEBUG_TRIGGER cookie (Xdebug browser extension). Other modes go in custom.ini."))}</p>`);
  }
}

function renderComponent(c, web) {
  const selected = c.selected;
  const isWeb = c.kind === "web";
  const on = isWeb ? web === c.id && !!selected : !!selected;
  const state = isWeb ? (web === c.id ? t("In use") : t("Standby"))
    : on ? `${c.optional ? t("On") : t("Selected")} · ${esc(versionLabel(selected))}` : c.optional ? t("Off") : t("Not installed");
  const toggle = isWeb && web !== c.id && c.versions.some((v) => v.installed)
    ? `<button class="btn" type="button" data-id="web" data-use="${esc(c.id)}">${esc(t("Make it the web server"))}</button>`
    : c.optional && on ? `<button class="btn btn-quiet" type="button" data-id="${esc(c.id)}" data-use="">${esc(t("Switch off"))}</button>` : "";
  const rows = c.versions.map((v) => {
    const inUse = v.folder === selected;
    const tags = (v.default ? `<span class="badge">${esc(t("default"))}</span>` : "") + (inUse ? `<span class="badge in-use">${esc(t("selected"))}</span>` : "");
    const actions = !v.installed
      ? `<button class="btn" type="button" data-id="${esc(c.id)}" data-install="${esc(v.folder)}">${esc(t("Download"))}</button>`
      : inUse ? "" : `<button class="btn" type="button" data-id="${esc(c.id)}" data-use="${esc(v.folder)}">${esc(t("Use"))}</button>
        ${v.local ? "" : `<button class="btn btn-quiet" type="button" data-id="${esc(c.id)}" data-remove="${esc(v.folder)}">${esc(t("Remove"))}</button>`}`;
    return `<li><span class="comp-ver">${esc(v.version)}${tags}<small>${v.installed ? esc(t("installed")) : ""}</small></span><span class="comp-actions">${actions}</span></li>`;
  }).join("");
  return `<div class="comp"><div class="comp-head"><span><span class="comp-name">${esc(c.name)}</span>
    <span class="comp-state" data-on="${on}">${state}</span></span><span class="row">${toggle}${c.versions.some((v) => v.installed) ? `<button class="icon-btn" type="button" data-bin="${esc(c.id)}" title="${esc(t("Open folder"))}" aria-label="${esc(t("Open folder"))}">${icon("folder")}</button>` : ""}</span></div><ul class="comp-rows">${rows}</ul></div>`;
}

// ---------- Configuration ----------

/** What each basic setting does (php.ini, my.ini, nginx, Apache). */
const CONF_HELP = {
  memory_limit: "Sets the maximum amount of memory that a script is allowed to allocate.",
  max_execution_time: "Sets the maximum time in seconds a script is allowed to run before it is terminated.",
  max_input_time: "Sets the maximum time in seconds a script is allowed to parse input data, like POST and GET.",
  max_input_vars: "Sets the limit of the number of inputs for posting forms.",
  post_max_size: "Maximum size of POST data that PHP will accept.",
  upload_max_filesize: "The maximum size of an uploaded file.",
  "date.timezone": "Default time zone for date functions (e.g. UTC, Europe/Istanbul).",
  display_errors: "Show PHP errors in the page (On) or only in the log (Off).",
  max_connections: "Maximum number of simultaneous client connections.",
  shared_buffers: "Memory PostgreSQL uses for its cache (e.g. 128MB, 1GB).",
  work_mem: "Memory per sort or hash operation before it spills to disk.",
  timezone: "The server's time zone (e.g. UTC, Europe/Istanbul).",
  maxmemory: "Memory limit (e.g. 256mb); 0 means no limit.",
  "maxmemory-policy": "What to evict at the limit: noeviction, allkeys-lru, volatile-lru…",
  databases: "Number of databases (SELECT 0…n-1).",
  appendonly: "Write every change to disk (yes) or only snapshots (no).",
  memory: "Memory for items, in megabytes.",
  connections: "Maximum simultaneous connections.",
  item_size: "Largest item (e.g. 1m, 4m).",
  threads: "Worker threads.",
  max: "Messages kept; older ones are deleted (0 keeps all).",
  innodb_buffer_pool_size: "Memory InnoDB uses to cache tables and indexes; the most important MySQL setting.",
  max_allowed_packet: "Largest single query or row; raise it for big imports.",
  wait_timeout: "Seconds an idle connection stays open.",
  client_max_body_size: "Largest request body (uploads); 0 means no limit.",
  fastcgi_read_timeout: "Seconds nginx waits for PHP to answer.",
  keepalive_timeout: "Seconds an idle browser connection stays open.",
  gzip: "Compress text responses (on or off).",
  Timeout: "Seconds Apache waits for a request and for PHP to answer.",
  KeepAliveTimeout: "Seconds an idle browser connection stays open.",
  LimitRequestBody: "Largest request body in bytes (uploads); 0 means no limit.",
};
// Listed so lang/en.json picks them up; CONF_HELP holds the English keys.
void [t("Memory PostgreSQL uses for its cache (e.g. 128MB, 1GB)."), t("Memory per sort or hash operation before it spills to disk."),
  t("The server's time zone (e.g. UTC, Europe/Istanbul)."), t("Memory limit (e.g. 256mb); 0 means no limit."),
  t("What to evict at the limit: noeviction, allkeys-lru, volatile-lru…"), t("Number of databases (SELECT 0…n-1)."),
  t("Write every change to disk (yes) or only snapshots (no)."), t("Memory for items, in megabytes."), t("Maximum simultaneous connections."),
  t("Largest item (e.g. 1m, 4m)."), t("Worker threads."), t("Messages kept; older ones are deleted (0 keeps all).")];
void [t("Sets the maximum amount of memory that a script is allowed to allocate."), t("Sets the maximum time in seconds a script is allowed to run before it is terminated."),
  t("Sets the maximum time in seconds a script is allowed to parse input data, like POST and GET."), t("Sets the limit of the number of inputs for posting forms."),
  t("Maximum size of POST data that PHP will accept."), t("The maximum size of an uploaded file."), t("Default time zone for date functions (e.g. UTC, Europe/Istanbul)."),
  t("Show PHP errors in the page (On) or only in the log (Off)."), t("Maximum number of simultaneous client connections."),
  t("Memory InnoDB uses to cache tables and indexes; the most important MySQL setting."), t("Largest single query or row; raise it for big imports."),
  t("Seconds an idle connection stays open."), t("Largest request body (uploads); 0 means no limit."), t("Seconds nginx waits for PHP to answer."),
  t("Seconds an idle browser connection stays open."), t("Compress text responses (on or off)."), t("Seconds Apache waits for a request and for PHP to answer."),
  t("Largest request body in bytes (uploads); 0 means no limit.")];

function confKind() {
  return document.querySelector('input[name="conf-kind"]:checked').value;
}

function confSection() {
  return confKind() === "php" ? `php:${$("conf-version").value}` : confKind();
}

async function refreshConfig() {
  const kind = confKind();
  $("conf-version-wrap").hidden = kind !== "php";
  if (kind === "php" && !$("conf-version").options.length) $("conf-version").innerHTML = phpOptions(overview.settings.php);
  const data = await invoke("conf", { section: confSection() });
  $("conf-fields").innerHTML = data.fields.map((f) => `<label class="conf-field">
      <span class="conf-key">${esc(f.key)}</span>
      <input name="${esc(f.key)}" value="${esc(f.value)}" maxlength="64" spellcheck="false">
      <span class="hint">${esc(t(CONF_HELP[f.key] || ""))} ${esc(t("Default: {value}", { value: f.default }))}</span>
    </label>`).join("");
  $("conf-extra").value = data.extra;
  $("conf-extra").placeholder = {
    php: "opcache.enable = 1", mysql: "slow_query_log = 1", nginx: "proxy_buffer_size 16k;", apache: "LogLevel info",
    postgresql: "log_min_duration_statement = 500", redis: "notify-keyspace-events Ex", memcached: "-v", mailpit: "--max-age 7d",
  }[kind];
  $("dbpass-form").hidden = kind !== "mysql";
  if (kind === "mysql") $("dbpass").value = overview.settings.db_password || "";
}

const reportError = (e) => say(String(e), "error");
/** Only the config files of the service being edited. */
function showOwnConfigFiles() {
  const kind = confKind();
  document.querySelectorAll("#conf-own [data-for]").forEach((b) => { b.hidden = !b.dataset.for.split(" ").includes(kind); });
}
showOwnConfigFiles();
document.querySelectorAll('input[name="conf-kind"]').forEach((r) => r.addEventListener("change", () => { showOwnConfigFiles(); refreshConfig().catch(reportError); }));
$("conf-version").addEventListener("change", () => refreshConfig().catch(reportError));
$("tab-config").addEventListener("click", () => refreshConfig().catch(reportError));
$("conf-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const values = {};
  for (const input of $("conf-fields").querySelectorAll("input")) values[input.name] = input.value;
  try {
    const restart = await run(event.submitter, "set_conf", { section: confSection(), values, extra: $("conf-extra").value });
    say(t("Settings saved."), "ok");
    if (restart) {
      await run(null, "restart", {}, t("Restarting with the new settings…"));
      say(t("The services run with the new settings."), "ok");
    }
    refreshConfig();
  } catch { /* message shown */ }
});

// ---------- Apps ----------

let appList = [];

async function refreshApps() {
  appList = await invoke("apps");
  $("apps").innerHTML = appList.map((a) => `<li class="app-card">
      <div class="app-head"><span class="app-name">${esc(a.name)}</span><span class="badge">${esc(a.category)}</span></div>
      <p class="app-desc">${esc(a.description)}</p>
      <div class="app-foot"><span class="hint">${esc(t("Version {version}", { version: a.version }))}</span>
        <button class="btn" type="button" data-app="${esc(a.id)}">${esc(t("Install"))}</button></div>
    </li>`).join("");
}

async function openAppForm(id) {
  const a = appList.find((x) => x.id === id);
  if (!a) return;
  const form = $("app-form");
  form.dataset.app = id;
  $("app-form-title").textContent = `${a.name} ${a.version}`;
  const taken = new Set(overview.projects.map((p) => p.name));
  let name = id;
  for (let i = 2; taken.has(name); i++) name = `${id}-${i}`;
  $("app-name").value = name;
  $("app-php").innerHTML = `<option value="">${esc(t("Best fit"))}</option>` + phpOptions("");
  for (const el of form.querySelectorAll("[data-admin]")) el.hidden = !a.admin;
  $("app-title").value = a.name;
  $("app-user").value = "admin";
  $("app-email").value = `admin@${name}.${overview.tld}`;
  $("app-pass").value = await invoke("new_password");
  form.hidden = false;
  document.querySelector("main").scrollTo({ top: 0 });
  $("app-name").focus();
}

let lastCreds = null;

/** The credentials as plain text, the way they appear in the dialog. */
function credentialsText(c) {
  const line = (label, value) => `${label.padEnd(20)}: ${value === "" ? t("(empty)") : value}`;
  return [
    t("{app} is installed", { app: `${c.app} ${c.version}` }), "",
    line(t("Site"), c.url), line(t("Admin page"), c.adminUrl),
    ...(c.user ? [line(t("Administrator"), c.user), line(t("Password"), c.password), line(t("Email"), c.email)] : []),
    ...(c.dbName ? [line(t("Database"), c.dbName)] : []),
    line(t("Database server"), c.dbHost), line(t("Database user"), c.dbUser), line(t("Database password"), c.dbPassword),
    line("PHP", versionLabel(c.php)), "",
  ].join("\n");
}

$("app-save").addEventListener("click", (event) => {
  if (lastCreds) run(event.currentTarget, "save_credentials", { project: lastCreds.project, text: credentialsText(lastCreds) }).catch(() => {});
});

$("app-newpass").addEventListener("click", async () => { $("app-pass").value = await invoke("new_password"); });
$("app-cancel").addEventListener("click", () => { $("app-form").hidden = true; });
$("app-name").addEventListener("input", () => { $("app-email").value = `admin@${$("app-name").value}.${overview.tld}`; });

listen("progress", (e) => {
  const { pct, text } = e.payload;
  const bar = $("app-bar");
  if (pct === null || pct === undefined) bar.removeAttribute("value");
  else bar.value = pct;
  $("app-step").textContent = text;
});

function credential(label, value) {
  const shown = value === "" ? t("(empty)") : value;
  return `<div class="cred"><dt>${esc(label)}</dt><dd><code>${esc(shown)}</code>
    ${value ? `<button class="icon-btn" type="button" data-copy="${esc(value)}" title="${esc(t("Copy"))}" aria-label="${esc(`${t("Copy")}: ${label}`)}">${icon("copy")}</button>` : ""}</dd></div>`;
}

$("app-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const form = event.target;
  const controls = [...form.querySelectorAll("input, select, button")];
  controls.forEach((c) => { c.disabled = true; });
  $("app-bar").removeAttribute("value");
  $("app-step").textContent = "";
  $("app-progress").hidden = false;
  try {
    const c = await run(null, "install_app", {
      id: form.dataset.app, name: $("app-name").value.trim(), title: $("app-title").value.trim(),
      user: $("app-user").value.trim(), email: $("app-email").value.trim(), password: $("app-pass").value, php: $("app-php").value,
    }, t("Installing {app}…", { app: $("app-form-title").textContent }));
    form.hidden = true;
    lastCreds = c;
    const rows = [
      credential(t("Site"), c.url), credential(t("Admin page"), c.adminUrl),
      ...(c.user ? [credential(t("Administrator"), c.user), credential(t("Password"), c.password), credential(t("Email"), c.email)] : []),
      ...(c.dbName ? [credential(t("Database"), c.dbName)] : []),
      credential(t("Database server"), c.dbHost), credential(t("Database user"), c.dbUser), credential(t("Database password"), c.dbPassword),
      credential("PHP", versionLabel(c.php)),
    ];
    $("app-dialog-title").textContent = c.wizard
      ? t("{app} is ready: finish the setup in the browser", { app: `${c.app} ${c.version}` })
      : t("{app} is installed", { app: `${c.app} ${c.version}` });
    // Setup wizards ask for these values; the database already exists.
    $("app-creds").innerHTML = (c.wizard
      ? `<p class="hint creds-wide">${esc(t("Enter in the setup wizard: database server 127.0.0.1, port {port}, user root, empty password, database {db}.", { port: c.dbPort, db: c.dbName }))}</p>`
      : "") + rows.join("");
    $("app-links").innerHTML = `<button class="btn" type="button" data-url="${esc(c.adminUrl)}">${icon("external")}${esc(c.wizard ? t("Open the setup wizard") : t("Open the admin page"))}</button>
        <button class="btn btn-quiet" type="button" data-url="${esc(c.url)}">${esc(t("Open the site"))}</button>
        <button class="btn btn-quiet" type="button" data-folder="${esc(c.project)}">${icon("folder")}${esc(t("Open folder"))}</button>`;
    $("msg-dialog").close();
    $("app-dialog").showModal();
    refreshOverview();
  } catch { /* message shown, the form stays open */ }
  finally {
    controls.forEach((c) => { c.disabled = false; });
    $("app-progress").hidden = true;
  }
});

$("tab-apps").addEventListener("click", () => refreshApps().catch(reportError));

$("tab-components").addEventListener("click", () => refreshComponents().catch((e) => say(String(e), "error")));

// ---------- Update ----------

const UPDATE_STEPS = ["download", "verify", "stop", "install"];

function showUpdateStep(stage, pct, text) {
  const dialog = $("update-dialog");
  const index = UPDATE_STEPS.indexOf(stage);
  dialog.querySelectorAll("[data-step]").forEach((li, i) => {
    li.dataset.state = i < index ? "done" : i === index ? "active" : "";
  });
  // Download fills the bar to 85%; the quick steps after it take the rest.
  const value = stage === "download" ? Math.round((pct ?? 0) * 0.85) : [85, 92, 100][index - 1];
  const bar = dialog.querySelector(".update-bar");
  bar.dataset.indeterminate = stage === "download" && pct == null;
  bar.setAttribute("aria-valuenow", value);
  $("update-fill").style.width = `${value}%`;
  $("update-pct").textContent = stage === "download" && pct == null ? "" : `${value}%`;
  if (text) $("update-text").textContent = text;
}

$("update-btn").addEventListener("click", async (event) => {
  const dialog = $("update-dialog");
  dialog.dataset.failed = "false";
  $("update-close").hidden = true;
  $("update-title").textContent = t("Updating Locarust to v{version}", { version: overview.update.version });
  showUpdateStep("download", 0, t("Connecting to GitHub…"));
  dialog.showModal();
  try {
    await invoke("install_update");
  } catch (e) {
    dialog.dataset.failed = "true";
    $("update-text").textContent = String(e);
    $("update-close").hidden = false;
  }
});
// The dialog cannot be dismissed with Esc while the update runs.
$("update-dialog").addEventListener("cancel", (e) => { if ($("update-close").hidden) e.preventDefault(); });
listen("update-progress", (e) => showUpdateStep(e.payload.stage, e.payload.pct, e.payload.text));

// Tabs: click and arrow keys.
const tabs = [...document.querySelectorAll('[role="tab"]')];
function selectTab(tab) {
  for (const x of tabs) {
    const on = x === tab;
    x.setAttribute("aria-selected", String(on));
    x.tabIndex = on ? 0 : -1;
    $(x.getAttribute("aria-controls")).hidden = !on;
  }
  tab.focus();
  if (tab.id === "tab-tools" && logsOpen()) refreshLogs().catch(reportError);
  if (tab.id === "tab-tools" && !$("pane-ssl").hidden) refreshSsl().catch(reportError);
  watchLogs();
}
tabs.forEach((tab, i) => {
  tab.addEventListener("click", () => selectTab(tab));
  tab.addEventListener("keydown", (e) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step) selectTab(tabs[(i + step + tabs.length) % tabs.length]);
  });
});

// ---------- Live updates ----------

listen("notice", (e) => say(e.payload.text, e.payload.error ? "error" : "ok"));
listen("changed", () => {
  refreshServices();
  refreshOverview();
  if (!$("view-components").hidden) refreshComponents();
});
let timer = null;
function poll() {
  clearInterval(timer);
  if (document.hidden) return; // no work while the window sits in the tray
  refreshServices().catch(() => {});
  timer = setInterval(() => refreshServices().catch(() => {}), 2000);
}
document.addEventListener("visibilitychange", () => {
  poll();
  if (!document.hidden) refreshOverview().catch((e) => say(String(e), "error"));
});

/** Loads the language, fills the pickers and asks for a language on first run. */
async function startLanguage() {
  const [langs, table] = await Promise.all([invoke("languages"), invoke("translations")]);
  dict = table;
  locale = langs.current || "en";
  document.documentElement.lang = locale;
  number = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
  translatePage();
  const options = (current) => langs.list.map((l) =>
    `<option value="${esc(l.code)}"${l.code === current ? " selected" : ""}>${esc(l.name)}</option>`).join("");
  $("s-lang").innerHTML = options(locale);
  if (!langs.current) {
    // First run: suggest the system language when Locarust has it.
    const guess = (navigator.language || "en").toLowerCase();
    const match = langs.list.find((l) => l.code === guess) || langs.list.find((l) => l.code === guess.split("-")[0]);
    $("lang-first").innerHTML = options(match ? match.code : "en");
    const dialog = $("lang-dialog");
    // Saved only on a real "Continue": the window starts hidden and WebView2 may close the
    // dialog by itself then, so it is simply opened again once the window is visible.
    const ask = () => { if (!document.hidden && !dialog.open) dialog.showModal(); };
    dialog.addEventListener("cancel", (e) => e.preventDefault());
    dialog.querySelector("form").addEventListener("submit", async (e) => {
      e.preventDefault();
      await invoke("set_language", { code: $("lang-first").value }).catch(() => {});
      location.reload();
    });
    document.addEventListener("visibilitychange", ask);
    window.addEventListener("focus", ask);
    ask();
  } else {
    showWhatsNew(); // not on the first run: the language is chosen first
  }
}

// ---------- What's new (once, after an update) ----------

async function showWhatsNew() {
  const notes = await invoke("whats_new").catch(() => []);
  if (!notes.length) return;
  $("notes-title").textContent = t("What's new in Locarust {version}", { version: notes[0].version });
  $("notes-list").innerHTML = notes.map((n) => `${notes.length > 1 ? `<h3>${esc(n.version)}</h3>` : ""}<ul>${n.items.map((i) =>
    `<li><strong>${esc(i.title)}</strong><span>${esc(i.text)}</span></li>`).join("")}</ul>`).join("");
  const dialog = $("notes-dialog");
  dialog.addEventListener("close", () => invoke("notes_seen").catch(() => {}), { once: true });
  // The window may start hidden in the tray: open it when it is actually seen.
  const open = () => { if (!document.hidden && !dialog.open) { dialog.showModal(); requestAnimationFrame(() => { $("notes-list").scrollTop = 0; }); document.removeEventListener("visibilitychange", open); } };
  document.addEventListener("visibilitychange", open);
  open();
}

$("projects").innerHTML = Array.from({ length: 3 }, () =>
  `<tr class="skeleton">${"<td><span></span></td>".repeat(5)}</tr>`).join("");
startLanguage()
  .catch((e) => say(String(e), "error"))
  .finally(() => {
    poll();
    refreshOverview().catch((e) => say(String(e), "error"));
  });

// ---------- Command palette (Ctrl+K) ----------

/** Everything the palette can do: project buttons (taken from the rows, so they are already
 *  translated and always in step), the tabs, the LR Tools pages and the header actions. */
function paletteEntries() {
  const entries = [];
  const label = (el) => el.getAttribute("title") || el.textContent.trim();
  for (const p of overview?.projects || []) {
    const row = [...document.querySelectorAll("#projects [data-settings]")].find((b) => b.dataset.settings === p.name)?.closest("tr");
    if (!row) continue;
    for (const b of row.querySelectorAll(".p-actions button")) {
      entries.push({ text: label(b), group: p.name, run: () => { selectTab($("tab-overview")); b.click(); } });
    }
  }
  for (const tab of tabs) entries.push({ text: tab.textContent.trim(), group: t("Go to"), run: () => selectTab(tab) });
  for (const b of document.querySelectorAll(".tool-nav [data-pane]")) {
    entries.push({ text: b.textContent.trim(), group: $("tab-tools").textContent.trim(), run: () => { selectTab($("tab-tools")); showPane(b.dataset.pane); } });
  }
  for (const b of [$("master"), $("new-project"), document.querySelector("[data-deploy-clone]")]) {
    if (b) entries.push({ text: b.textContent.trim(), group: "Locarust", run: () => { selectTab($("tab-overview")); b.click(); } });
  }
  return entries;
}

let paletteItems = [];
let paletteIndex = 0;

function renderPalette() {
  const words = $("palette-input").value.toLocaleLowerCase(locale).split(/\s+/).filter(Boolean);
  const all = paletteEntries();
  paletteItems = all.filter((e) => {
    const hay = `${e.group} ${e.text}`.toLocaleLowerCase(locale);
    return words.every((w) => hay.includes(w));
  }).slice(0, 60);
  paletteIndex = Math.min(paletteIndex, Math.max(0, paletteItems.length - 1));
  $("palette-list").innerHTML = paletteItems.length
    ? paletteItems.map((e, i) => `<li role="option" id="pl-${i}" data-index="${i}" aria-selected="${i === paletteIndex}"><span>${esc(e.text)}</span><span class="pl-group">${esc(e.group)}</span></li>`).join("")
    : `<li class="pl-empty">${esc(t("Nothing found."))}</li>`;
  $("palette-input").setAttribute("aria-activedescendant", paletteItems.length ? `pl-${paletteIndex}` : "");
  $(`pl-${paletteIndex}`)?.scrollIntoView({ block: "nearest" });
}

function openPalette() {
  const dialog = $("palette");
  if (dialog.open) return;
  $("palette-input").value = "";
  paletteIndex = 0;
  renderPalette();
  dialog.showModal();
  $("palette-input").focus();
}

function runPalette(i) {
  const entry = paletteItems[i];
  if (!entry) return;
  $("palette").close();
  entry.run();
}

$("palette-open").addEventListener("click", openPalette);
$("palette-input").addEventListener("input", () => { paletteIndex = 0; renderPalette(); });
$("palette-input").addEventListener("keydown", (e) => {
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const n = paletteItems.length;
    if (n) { paletteIndex = (paletteIndex + (e.key === "ArrowDown" ? 1 : -1) + n) % n; renderPalette(); }
  } else if (e.key === "Enter") {
    e.preventDefault();
    runPalette(paletteIndex);
  }
});
$("palette-list").addEventListener("click", (e) => {
  const li = e.target.closest("[data-index]");
  if (li) runPalette(Number(li.dataset.index));
});
// A click on the backdrop (outside the box) closes it.
$("palette").addEventListener("click", (e) => { if (e.target === $("palette")) $("palette").close(); });
document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
    e.preventDefault();
    if ($("palette").open) $("palette").close(); else openPalette();
  }
});
