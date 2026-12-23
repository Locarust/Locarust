# Locarust guide

How Locarust works and where each thing is managed. Written for people using Locarust and for AI assistants helping them: if you are an agent, read [For AI assistants](#for-ai-assistants) before suggesting any change.

Locarust is a local web server stack for Windows (nginx or Apache, PHP, MySQL/MariaDB, PostgreSQL, Redis, Memcached, Mailpit) with a desktop window and a tray icon. Everything lives in one folder, `C:\Locarust` by default.

- [Folders](#folders)
- [The window](#the-window)
- [Where is it managed?](#where-is-it-managed)
- [Generated files and your own files](#generated-files-and-your-own-files)
- [Projects and addresses](#projects-and-addresses)
- [Databases](#databases)
- [Ports](#ports)
- [Apps and Quick app](#apps-and-quick-app)
- [Components and the download cache](#components-and-the-download-cache)
- [Command line](#command-line)
- [Local HTTPS](#local-https)
- [Backups](#backups)
- [Updates and languages](#updates-and-languages)
- [Troubleshooting](#troubleshooting)
- [For AI assistants](#for-ai-assistants)
- [Source code map](#source-code-map)

## Folders

| Path | What it holds | Who writes it |
|---|---|---|
| `locarust.exe` | The program | Installer / updater |
| `locarust.json` | All settings (versions, ports, languages, per-project PHP, basic config values, profiles) | Locarust; change it from the window |
| `bin\<service>\<version>\` | One folder per installed version: `bin\php\php-8.5.13-nts-Win32-vs17-x64`, `bin\mysql\mysql-8.4.3-winx64`… | Installer and the Components tab |
| `bin\shims\` | `php.cmd`, `composer.cmd`, `mysql.cmd`, `node.cmd`… pointing to the selected versions | Locarust |
| `bin\composer\composer.phar` | Composer, downloaded on first use and checked against its published hash | Locarust |
| `www\<project>\` | Your projects; every folder is a site. Settings → Projects folder can move `www` to another folder (this guide then means that folder) | You |
| `www\<project>\locarust.txt` | The project's address, folder, PHP version and database details (blocked from the browser, kept out of git) | Locarust |
| `data\mysql-8.4\`, `data\mariadb-11.4\` | Database files, one folder per major.minor line | MySQL / MariaDB |
| `data\postgresql-<major>\`, `data\redis\`, `data\mailpit\` | Data of the other services | The services |
| `backups\` | Backup zips | Locarust |
| `packages\` | Hosting packages (files + database with the live address + README) | Locarust |
| `cache\` | Downloaded archives and Composer packages, reused instead of downloaded again | Locarust |
| `etc\` | Generated config files and **your own** `custom.*` files (see below) | Both |
| `etc\sites\<project>.<nginx|apache>.conf` | Your hand-written web server config for one project | You |
| `etc\ssl\` | The local certificate authority and per-project certificates | Locarust |
| `etc\lang\`, `etc\catalog.json`, `etc\apps.json` | Fresh copies of translations and catalogs from GitHub | Locarust |
| `logs\` | Service logs (see [Troubleshooting](#troubleshooting)) | The services |
| `temp\` | Temporary files, PHP sessions, uploads, opcache file cache | The services |

Uninstalling never deletes `www`, `data`, `backups` or `etc`. Updates never touch them either.

## The window

| Tab | What you do there |
|---|---|
| **Overview** | Start/stop everything (top right). Each service plate shows version, port and state, with restart/stop buttons (Mailpit also opens its inbox). The projects table: open, folder, backup and the settings row (PHP version, database create/delete, per-project web server config, **delete project**). **New project** creates a blank PHP project, a Quick app or a clone of a Git repository. |
| **Apps** | One-click applications (WordPress, Joomla, MediaWiki, Drupal, CPalius, phpBB, MyBB). Drupal, CPalius, phpBB and MyBB finish in their own setup wizard; their database is created for them. After installing, a dialog shows the address, administrator and database details, with **Save as .txt**. |
| **Configuration** | Everyday settings of PHP (per version), MySQL, nginx and Apache in a form, plus free “additional directives”. Buttons to open your own `custom.*` files in Notepad. |
| **Backups** | Back up all databases; restore any backup. |
| **Components** | Install, select, remove versions of every service; turn optional services on and off; PHP extensions (including the optional ionCube Loader and Xdebug); open each component's folder. |
| **Settings** | Language, web server (nginx or Apache), ports, startup options, local HTTPS, command line (PATH), profiles, updates, download cache, folders. |

The **tray icon** has a short menu: status, open the window, start/stop/restart, the list of sites and quit. Closing the window only hides it; quit from the tray.

## Where is it managed?

| I want to… | In the window | Behind it |
|---|---|---|
| Switch nginx ↔ Apache | Settings → Web server, or Components → “Make it the web server” | `locarust.json` → `web` |
| Use another PHP / MySQL / … version | Components → Use | `locarust.json` → `php`, `mysql`… |
| Run one project on another PHP version | Overview → project settings → PHP | `locarust.json` → `projects.<name>.php` |
| Change memory_limit, upload size, timezone… | Configuration → PHP (pick the version) | `locarust.json` → `conf["php:<version>"]` |
| Tune MySQL (buffer pool, max connections…) | Configuration → MySQL | `locarust.json` → `conf.mysql` |
| Upload limit / timeouts / gzip of the web server | Configuration → Nginx or Apache | `locarust.json` → `conf.nginx`, `conf.apache` |
| Anything not in those forms | Configuration → “Additional directives”, or your own file | `conf.<section>.extra`, or `etc\php\custom.ini`, `etc\mysql\custom.ini`, `etc\nginx\custom.conf`, `etc\apache\custom.conf` |
| A special server block for one project | Overview → project settings → “Edit in Notepad” | `etc\sites\<project>.<web>.conf` |
| Enable a PHP extension, ionCube or Xdebug | Components → PHP → Extensions | `locarust.json` → `php_ext` |
| Change a port | Settings → Ports | `locarust.json` → `port`, `db_port`… |
| Start services with Locarust / with Windows | Settings → Startup | `autostart` / the Windows Run key |
| Use php, composer, mysql… in any terminal | Settings → Command line | `bin\shims` on the user PATH |
| Fix `<project>.slw` not opening | Overview → “Sync the hosts file” | `C:\Windows\System32\drivers\etc\hosts` (lines tagged `# locarust`) |
| Import a .sql / .sql.gz / .zip export into a project's database | Overview → project settings → Database → Import SQL… | Backup of the existing database first (backups folder) |
| Start a project from a Git repository | Overview → New project → From a Git repository | Needs Git for Windows; `locarust.txt` goes into `.git\info\exclude`, not `.gitignore` |
| Show a project on the internet (temporary https address) | Overview → globe button on the project row | Cloudflare quick tunnel; `logs\share-<project>.log` |
| Send a project's address to a dev server (Vite, Node…) | Overview → project settings → Proxy | `locarust.json` → `projects.<name>.proxy` |
| Find and fix what keeps a project from working | Overview → project settings → Check (runs when the panel opens) | Nothing stored; fixes edit hosts, `.env` (`DB_*` only), the project's PHP choice or create the database |
| Run a project with the live server's PHP settings | Overview → project settings → Server profile | `locarust.json` → `projects.<name>.server`; the project gets its own PHP pool and `etc\php\<version>@<project>.ini` (generated: the profile goes after `custom.ini`). *Read from the server…* writes `packages\lr-probe.php` |
| Make a zip to upload to hosting by hand | Overview → project settings → Hosting package | `packages\<project>_<time>_hosting.zip`; the database goes through a temporary `lrpkg_*` copy that is dropped |
| Compare this computer with the live server (PHP version, extensions, folder permissions, composer.json needs) | Overview → project settings → Check → Server compatibility | Nothing stored; reads the saved server profile (`php`, `php_version`, `extensions`, `writable`, `readonly`; the last four only describe the server and never reach php.ini) and the project's `composer.json` |
| Find letter-case problems before moving to Linux | Overview → project settings → Check → Linux check | Nothing stored; scans the project's own code (not vendor, node_modules, wp-admin, wp-includes), up to 4000 files |
| Run a project command (npm / Composer script, Artisan…) | Overview → project settings → Commands | Nothing stored; the command opens in a console window (`cmd /K`) in the project folder |
| Start a project's dev server (`npm run dev`) | Overview → play button, or project settings → Dev server | `locarust.json` → `projects.<name>.dev` (only when not the package.json default); output in `logs\dev-<name>.log` |
| Delete a project | Overview → project settings → Delete project | Backup first, then folder, database, hosts entry, certificate |

After saving in Configuration, running services restart automatically. After editing a `custom.*` file yourself, press **Apply** (Configuration tab).

## Generated files and your own files

Locarust **regenerates** these on every start; edits made in them are lost:

| Generated (do not edit) | Put your changes in |
|---|---|
| `etc\nginx\nginx.conf` | Configuration → Nginx, `etc\nginx\custom.conf`, or `etc\sites\<project>.nginx.conf` |
| `etc\apache\httpd.conf` | Configuration → Apache, `etc\apache\custom.conf`, or `etc\sites\<project>.apache.conf` |
| `etc\php\<version>.ini` | Configuration → PHP, or `etc\php\custom.ini` (applies to every PHP version) |
| `etc\mysql\my.ini` | Configuration → MySQL, or `etc\mysql\custom.ini` |

Order inside each generated file: Locarust's base settings → the Configuration form values → its additional directives → your `custom.*` file. Later values win, so your own file always has the last word.

Each `etc\php\<version>.ini` starts from that PHP's `php.ini-development`, sets paths, the extensions you enabled, the Mailpit mail settings (when Mailpit is on) and its own opcache id.

## Projects and addresses

- Every valid folder in `www` is a project. Names: lowercase letters, digits and hyphens (`my-shop`), up to 63 characters.
- Address: `http://<project>.slw` (plus the port when it is not 80, e.g. `http://blog.slw:8080`). Subdomains work too: `*.blog.slw`. Settings → Project addresses switches the suffix to `.test` or `.local`; the hosts file and certificates follow.
- `http://localhost` lists the `www` folder and its contents, like XAMPP/WAMP; `http://localhost/<project>/` runs PHP there (with the default PHP version). Unknown `.slw` names answer 404. Both also work over `https://` when local HTTPS is on.
- **Database manager** (Components → Database manager, or Settings): phpMyAdmin or Adminer (components in `bin\`, downloaded once and verified, served at `localhost/phpmyadmin` and `localhost/adminer`, signed in automatically), or the desktop HeidiSQL or DBeaver if installed. The database icons (MySQL plate, each project row and Database line) open the chosen one on that database. Change it any time.
- **Root password:** Configuration → MySQL. Applied to the running server and to everything Locarust generates (managers, new apps, backups); a MySQL/MariaDB version used for the first time gets it too. Existing projects' own config files are yours to update.
- Document root: the project's `public` folder (Laravel, Symfony), `web` (Drupal) or `webroot` (CakePHP) when it contains `index.php`, otherwise the project folder itself.
- The hosts file is edited only through a single Windows admin prompt, only on lines tagged `# locarust`; a backup is kept as `hosts.locarust.bak` next to it.
- Files starting with a dot and `locarust.txt` are never served.

## Databases

| | MySQL / MariaDB | PostgreSQL |
|---|---|---|
| Host | `127.0.0.1` | `127.0.0.1` |
| Port | 3306 (Settings → Ports) | 5432 |
| User | `root` | `postgres` |
| Password | empty | none (trust, local only) |

- A project's database has the project's name with `-` turned into `_` (`my-shop` → `my_shop`). The project's settings row can give it its own user and password (user = database name, rights on that database only), see [Databases](wiki/Databases.md); it also updates `.env` / `wp-config.php` when they name that database.
- MySQL/MariaDB data lives in `data\<engine>-<major.minor>`: upgrading 8.4.3 → 8.4.5 keeps the data, switching 8.0 ↔ 8.4 uses a separate folder (their files are not compatible).
- Locarust never kills a database: it always asks for a clean shutdown first.

## Ports

| Setting | Default | Used by |
|---|---|---|
| `port` | 80 | Web server (http) |
| `https_port` | 443 | Web server (https, when local HTTPS is on) |
| `php_port` | 9100 | PHP FastCGI: 4 workers per PHP version (9100–9103, next version 9104–9107…) |
| `db_port` | 3306 | MySQL / MariaDB |
| `pg_port` | 5432 | PostgreSQL |
| `redis_port` | 6379 | Redis |
| `memcached_port` | 11211 | Memcached |
| `mail_port` / `smtp_port` | 8025 / 1025 | Mailpit inbox / SMTP (PHP's `mail()` goes there) |

All services listen on `127.0.0.1` only. If a port is taken (Laragon, XAMPP, IIS, Skype…), Locarust refuses to start and names the port; change it in Settings → Ports.

## Apps and Quick app

- **Apps tab:** complete applications from [`apps.json`](../apps.json). Each gets its own project, database and administrator account; the credentials appear in a dialog (Save as .txt) and are also written to the project's `locarust.txt`. phpMyAdmin and Adminer sign in to Locarust's MySQL as root automatically. If an app needs a PHP version range (phpBB and MyBB: up to 8.4; CPalius: 8.4+), the best installed match is picked or you are told what to install.
- **Quick app (Overview → New project):** framework skeletons through Composer (Laravel, Symfony, Drupal, CodeIgniter, CakePHP) or WordPress, with the version and PHP version you choose; output is logged to `logs\quickapp.log`.
- **From a Git repository:** `git clone` of an https:// or git@ address (private repositories sign in through Git Credential Manager), then `composer install` when there is a `composer.json`. For Laravel, `.env.example` becomes `.env` with the project's database, `key:generate` and `migrate` (a failed migration keeps the clone).
- **Share online (globe button):** `cloudflared tunnel --url http://127.0.0.1:<port> --http-host-header <project>.<suffix>` gives a random `https://….trycloudflare.com` address; anyone with it can open the site. cloudflared is pinned in `catalog.json` (`cloudflared`), downloaded from Cloudflare's GitHub release and verified with SHA-256 into `bin\cloudflared\<version>`. The tunnel ends with Stop sharing, when the services stop or when Locarust quits. Sites that store their own address (WordPress `siteurl`) redirect to the local name; plain PHP and Laravel work as they are.
- **Proxy (project settings):** the project's address goes to `127.0.0.1:<port>`, falling back to `[::1]:<port>` (Node's `localhost` may listen only on IPv6), instead of PHP. WebSocket upgrades pass, so hot reload works. The dev server gets `Host: localhost:<port>` (Vite's host check passes) plus `X-Forwarded-Host`; Apache uses mod_proxy_http with `upgrade=websocket`. A project with its own `etc/sites` file keeps that file.
- **Dev server (project settings):** runs the command (default from package.json: `dev`, then `start`, then `serve` script) with `cmd /C` in the project folder, with Locarust's PATH (Node, PHP shims), `PORT` set to the proxy port and `BROWSER=none`. The first `localhost:<port>` it prints becomes the proxy. The process tree sits in a job object: *Stop*, stopping the services, deleting the project or quitting Locarust ends node and everything it started. Output: `logs\dev-<name>.log`.

## Components and the download cache

- [`catalog.json`](../catalog.json) lists every downloadable version with its official URL and SHA-256. “Refresh catalog” pulls the newest list (and `apps.json`) from GitHub.
- Every download is kept in `cache\` and checked against its SHA-256 before reuse. Settings → Download cache shows the size and empties it.
- ionCube Loader comes from ionCube's official site (they publish no checksum) and is copied into each PHP version's `ext` folder.
- Xdebug comes from xdebug.org, the build matching each PHP version (major.minor, NTS/TS), verified with the SHA-256 listed in `catalog.json` (`xdebug`), and is copied into its `ext` folder as `php_xdebug.dll`. When on, php.ini gets `xdebug.mode = debug`, `start_with_request = trigger`, `client_port = 9003`; `custom.ini` can override them.

## Command line

Settings → Command line adds `bin\shims` to the **user** PATH once: `php`, `composer`, `mysql`, `mysqldump`, `psql`, `pg_dump`, `redis-cli`, `node`, `npm`, `npx`, `python`, `go`… always point to the versions selected in Locarust. “Open terminal” starts a window in `www` with the shims first on PATH. Each project row also opens a terminal, Git Bash or VS Code in that project's folder, where `php` and `composer` are that project's PHP version (shims in `bin\shims-php\<version>`). The shims also work in Git Bash.

## Local HTTPS

LR Tools → SSL certificates → "Also serve projects over https://" creates a local certificate authority (`etc\ssl\ca.crt`) and a certificate per project; Windows asks once to trust it (user store, no admin rights). Projects then also open at `https://<project>.slw`. Firefox is set to trust the Windows store too (`security.enterprise_roots.enabled` in each profile's `user.js`); restart Firefox once. With the switch off, HTTPS can be turned on for single projects in the same table (`locarust.json` → `projects.<name>.ssl`); **Renew** makes a new certificate for a project.

## Ports and the port doctor

LR Tools → Port doctor lists every port Locarust needs, the program holding it (name and PID) and a free alternative; “Use the suggested ports” saves them. When a start fails on a busy port, the message already names the program.

## Logs and scheduled tasks

- LR Tools → Logs shows the end of any file in `logs\` and follows it live (filter box, follow checkbox).
- LR Tools → Scheduled tasks runs a command in a project folder every N minutes while the services are on, with that project's PHP (e.g. `php artisan schedule:run` every minute). Output goes to `logs\cron.log`. Stored in `locarust.json` (`cron`).
- Components shows patch releases of installed versions (PHP 8.4.27 → 8.4.28, never a new minor line); Locarust checks the catalog every hour and tells you once.

## Cloning from Laragon, XAMPP or WampServer

- LR Tools → **Import**: pick the program (Laragon, XAMPP, WampServer). Locarust finds `C:\laragon`, `C:\xampp`, `C:\wamp64` and `C:\wamp` on every drive, or takes a typed or chosen folder (Windows folder picker). It lists the projects and the databases, grouped by database server / data folder.
- The source is only read. Projects are copied into `www\<name>` (names made valid: `Comez.dev` -> `comez-dev`), with the same PHP major.minor (downloaded from the catalog when missing). Links (junctions) inside a project point into the copy; links leading outside are skipped.
- Databases come from one of two places:
  - the running server;
  - or the install's own `mysqld`, started on a **copy** of its data folder (`temp\import-*`: no network, named pipe, a temporary account in the copy; InnoDB recovery 1-6 if it will not start).
- The dump is adapted to Locarust's server: collations, MySQL 8 / MariaDB-only syntax, Aria, sql_mode and missing DEFINERs. Then it is imported. Existing databases are never overwritten.
- Accounts the databases use are created with the same password hash (or the plain password from the project's config) and their grants.
- After the import, tables, views, routines, triggers, events and the row count of every table are compared.
- The copies' `wp-config.php` / `.env` / `configuration.php` get Locarust's port and root password. WordPress addresses are replaced in the database, serialized data included.
- Report: `logs\import-<time>.txt`. Code: `src/import.rs`.

## Publishing to a server (FTP / FTPS / SFTP)

- Project settings → Server → **Connect to a server**: protocol, host, port, user, password (or an SFTP RSA key file). No folder is asked: Locarust works in the folder the server opens for the account (FTP `PWD`, SFTP `realpath(".")`), saved as `path`. **Save and test** connects before saving.
- **Changes and publish** compares the project with the server against the last-sync state: new / changed / deleted here (to publish), new / changed / deleted on the server (to download), and files changed on both sides (you pick the direction). Only ticked files move; deletions are never ticked by default.
- Before a server file is overwritten its current copy goes to `backups\<project>_server_<time>\`; local files replaced by a download go to `backups\<project>_local_<time>\`.
- **From a server** (next to New project) downloads a whole site into a new project.
- `.locarustignore` in the project (created on first connect) lists patterns that never move: `.env`, `wp-config.php`, `configuration.php`, `LocalSettings.php`, caches, logs. `.git` and `node_modules` are always skipped.
- Stored in `etc\deploy\<project>.json` (connection, last-sync state) and `<project>.secret` (password, DPAPI-encrypted for the Windows user). SFTP pins the server key on first connect and refuses a changed key.
- Databases are not synced; export and import them yourself.

## Backups

- Project backup: `backups\<project>_<time>.zip` with the project folder and `database.sql` (when the database exists and MySQL runs). `node_modules` is skipped.
- Database backup: `backups\_databases_<time>.zip`, one `.sql` per database.
- Restoring never overwrites an existing project or database; existing ones are skipped or reported.
- Deleting a project or a project's database always takes a backup first.

## Updates and languages

- Locarust checks GitHub Releases of `Locarust/Locarust` at start and every hour; the band shows “Update” when a new version exists. The installer is verified against GitHub's SHA-256 digest before it runs.
- Languages are JSON files in [`lang/`](../lang); missing sentences show in English. See [lang/README.md](../lang/README.md).

## Troubleshooting

| Symptom | Look at | Usual cause / fix |
|---|---|---|
| “Port N is used by another program” | — | Laragon/XAMPP/IIS running. Stop it or change the port in Settings → Ports. |
| A service plate stays red / “crashed 3 times” | `logs\<service>.log`, `logs\nginx-error.log`, `logs\apache-error.log`, `logs\mysql-error.log`, `logs\php-error.log`, `logs\postgresql.log` | Read the last lines; often a bad line in a `custom.*` file or Additional directives. |
| nginx/Apache “config error” when saving | The message itself | A typo in Additional directives or `etc\sites\*.conf`. Fix it and press Apply. |
| `<project>.slw` does not open | hosts file | Press “Sync the hosts file” and accept the admin prompt; antivirus can block it. |
| Quick app or app install fails | `logs\quickapp.log` | Network, or a PHP version the framework does not support. |
| PHP exits right after start | `logs\php-error.log` | A wrong extension or ini line. Each install has its own opcache id, so another Locarust/Laragon running the same PHP build no longer conflicts. |
| Windows SmartScreen warns about the installer | — | The installer is not code-signed yet: “More info → Run anyway”. |

## For AI assistants

When you help someone with Locarust:

1. **Never edit generated files** (`etc\nginx\nginx.conf`, `etc\apache\httpd.conf`, `etc\php\<version>.ini`, `etc\mysql\my.ini`): they are rewritten on every start. Use the Configuration tab, the `custom.*` files or `etc\sites\<project>.<web>.conf`, then press Apply.
2. **Prefer the window over editing `locarust.json`.** If you must edit it, close Locarust first (it writes the file on every change) and keep valid JSON.
3. **Never kill `mysqld.exe` / `mariadbd.exe`**; stop services from the window (clean shutdown) — killing corrupts InnoDB tables.
4. **Database access:** host `127.0.0.1`, port from Settings → Ports (default 3306), user `root`, empty password; database name = project name with `-` → `_`.
5. **Addresses:** `http://<project>.slw[:port]`, or `http://localhost[:port]/<project>/`. Don't tell users to edit the hosts file by hand; use “Sync the hosts file”.
6. **PHP version per project** is set in the project's settings row, not by changing PATH.
7. **Use the shims** (`php`, `composer`, `mysql`…) for command-line work so the versions match what the site runs.
8. Locarust only manages processes inside its own folder; never stop other programs (Laragon, XAMPP) on the user's behalf without asking.
9. Logs are in `logs\`; read them before guessing.

Working on Locarust's source code? See [AGENTS.md](../AGENTS.md).

## Source code map

| File | Responsibility |
|---|---|
| `src/main.rs` | Window commands (Tauri), tray, update and language startup |
| `src/core.rs` | Settings, projects, hosts, nginx config, php.ini, the process supervisor (`Stack`) |
| `src/services.rs` | Apache, PostgreSQL, Redis, Memcached, Mailpit, ionCube, shims/PATH/terminal |
| `src/mysql.rs` | MySQL/MariaDB data folder, my.ini, clean shutdown, SQL and dumps |
| `src/apps.rs` + `apps.json` | Apps tab installers |
| `src/quickapp.rs` | Quick app (Composer skeletons, WordPress) |
| `src/catalog.rs` + `catalog.json` | Component catalog and installer |
| `src/cache.rs` | Download cache and progress |
| `src/backup.rs` | Backups and restore |
| `src/import.rs` | Cloning from Laragon / XAMPP / WampServer: detection, config parsing, data-folder copy and private server, dump rewriting, users, verification |
| `src/deploy.rs` | Publishing over FTP/FTPS/SFTP: change detection, upload/download, server backups, `.locarustignore` |
| `src/ssl.rs` | Local certificate authority |
| `src/update.rs` | GitHub Releases updater |
| `src/i18n.rs` + `lang/` | Translations |
| `src/win.rs` | Windows API (Job Object, processes, registry) |
| `ui/` | The window (plain HTML/CSS/JS) |
