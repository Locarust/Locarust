# Locarust

Free, open-source local development environment for Windows, written in Rust. Runs Nginx or Apache, PHP (multiple versions, per project), MySQL, MariaDB, PostgreSQL, Redis, Memcached and Mailpit, with one-click WordPress, Laravel, Symfony, Drupal, CodeIgniter and CakePHP projects, local HTTPS, backups and a tray app.

No license fee, no pop-up ads, no online activation: what Laragon, XAMPP and WAMP do, without the strings. MIT licensed.

**[Website](https://locarust.github.io/)** · [Türkçe](README.tr.md) · **[Guide: what is managed where](docs/GUIDE.md)** · [Wiki](https://github.com/Locarust/Locarust/wiki) · [For AI agents and contributors](AGENTS.md) · [Discussions](https://github.com/Locarust/Locarust/discussions)

![Locarust: nginx, PHP and MySQL running, with two projects](site/img/overview.png)

## Download and install

Get `Locarust-x.y.z-setup.exe` from [Releases](https://github.com/Locarust/Locarust/releases/latest) and run it. No admin rights needed; the default folder is `C:\Locarust`.

The installer ships **nginx**, **PHP** and **MySQL 8.4**. Everything else (Apache, other PHP versions, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python, Go) is a click away in the **Components** tab, downloaded from the official source and verified with SHA-256.

## What it does

| Import from Laragon, XAMPP or WampServer | One-click apps | Versions from the official sources |
|---|---|---|
| ![Import](site/img/import.png) | ![Apps](site/img/apps.png) | ![Components](site/img/components.png) |

- **Version switching:** every folder under `bin\<service>\<version>` is a version; pick one in the Components tab and running services restart on it. The tray keeps a short menu of its own: status, start/stop and your sites.
- **Clone from Laragon, XAMPP or WampServer:** projects and databases are copied, never moved. Each project keeps its PHP version and its database users and passwords. Every database is checked table by table and row by row, and a stopped or crashed MySQL is read from a copy of its data. Your old setup keeps working.
- **Per-project PHP:** each project can run on its own PHP version, side by side.
- **Automatic sites:** every folder in `www` opens at `http://<folder>.slw` (and `https://` with local HTTPS on). A `public` folder (Laravel, Symfony) becomes the document root.
- **Quick app:** WordPress, Laravel, Symfony, Drupal, CodeIgniter and CakePHP. You pick the framework version and the PHP version; a progress bar follows the download and Composer install. The database and config file are prepared for you.
- **Apps:** WordPress, Joomla, MediaWiki, Drupal, CPalius, phpBB and MyBB installed in one go, Softaculous style: own project, database and administrator account, with the credentials shown at the end. The list lives in [`apps.json`](apps.json).
- **Configuration:** the everyday php.ini (per PHP version), MySQL, nginx and Apache settings in a form, plus free extra directives.
- **PHP extensions:** switch bundled extensions on and off, plus the optional ionCube Loader and Xdebug (step debugging on port 9003, started by the XDEBUG_TRIGGER cookie).
- **Download cache:** every downloaded component, app and Composer package is kept and reused, verified against its checksum.
- **Project delete:** files, database, hosts entry and certificate, always after a backup.
- **Backups:** project files **and** database in one zip, plus full database backups. Restoring never overwrites an existing project or database.
- **Import SQL:** a project's database line takes a .sql, .sql.gz or .zip export (phpMyAdmin, cPanel) and imports it, after backing up what is there.
- **New project from Git:** paste a repository address; it is cloned with Git for Windows, Composer packages are installed and a Laravel `.env` gets its key, database and migrations.
- **Share online:** the globe button gives a project a temporary `https://….trycloudflare.com` address through a Cloudflare quick tunnel (no account), for showing work to a client or testing on a phone. It closes when you stop it or the services.
- **Command palette (Ctrl+K):** type part of a project or action name ("shop terminal", "logs", "port") and press Enter: every project button, tab and LR Tools page is there.
- **Project doctor:** project settings open with a check of what keeps the project from working (not in hosts, PHP version outside composer.json's `require.php`, no `vendor` or `node_modules`, no `.env` or `APP_KEY`, missing database, wrong `DB_PORT`, dev server down), each with a one-click fix.
- **Server profile:** project settings → *Server profile*: the live server's php.ini values (`memory_limit`, `upload_max_filesize`, `disable_functions`…) and `extensions = …`, plus `php = 8.2` for the version. *Read from the server…* gives a small `lr-probe.php`: open it once on the live site and paste what it prints (it deletes itself). The project runs in its own PHP processes with them, so "it worked locally" surprises show up here first.
- **Hosting package:** project settings → *Hosting package*: enter the live address and get one zip with the files (without `.env`, `.git`, `node_modules`), `database.sql` with the local addresses changed to the live one (WordPress serialized values included; the local database is not touched) and a README with the upload steps. The dump imports into any hosting database: no `CREATE DATABASE`, `DEFINER` or MySQL-8-only collations.
- **Server compatibility:** with a saved server profile, the doctor's *Server compatibility* button compares this computer with the live server: its PHP version against the project's, the project's `composer.json` requirements (`php`, `ext-*`) against the server's PHP version and extensions, extensions the local PHP lacks, and folder permissions (`storage`, `bootstrap/cache`, `wp-content/uploads`…: can PHP write there on the server, or do they not exist there yet). `lr-probe.php` reports the folder permissions too, so read the profile again after updating.
- **Linux check:** before you move a project to a Linux server, the doctor's *Linux check* lists file references whose letter case differs from the disk (`Logo.png` vs `logo.png`: fine on Windows, 404 on Linux) and SQL table names written differently from the database (`FROM Users` when the table is `users`).
- **Project commands:** project settings list the project's npm and Composer scripts, Artisan and Symfony console commands; one click runs it in a console window with the project's PHP. Any other command works too.
- **Proxy to a dev server:** a project's address can go to a local port instead of PHP (Vite, Node, Next.js...), with WebSocket so hot reload works; `myapp.test` instead of `localhost:5173`. The play button starts the dev server (`npm run dev`) for you, sets the port it prints and stops it with the services.
- **Crash-proof:**
  - A crashed service restarts by itself.
  - MySQL is never killed (the number one cause of corrupted tables); it is always shut down gracefully.
  - Even if Locarust crashes, no orphan processes are left behind.
  - Leftovers from a previous session are cleaned up; other programs (e.g. Laragon) are never touched.
- **Safe hosts editing:** a backup first, then only Locarust's own tagged lines are added or removed, with a single admin prompt.
- **Your settings survive:** nginx, Apache, php.ini and my.ini are regenerated on every start. Your own settings live in `etc\*\custom.*` files that Locarust never touches.
- **Automatic updates:** when a new version is published on GitHub, the app offers it; one click downloads it, verifies its SHA-256 digest and installs it.
- **Dark theme:** Settings → Appearance: same as Windows, light or dark.
- **Languages:** English and Turkish built in. New languages come straight from the [`lang`](lang) folder on GitHub, no new release needed.

## Translations

Translations live in [`lang/`](lang): one JSON file per language. Copy `en.json`, translate the values and open a pull request. Missing entries fall back to English, so a partial translation is welcome. See [lang/README.md](lang/README.md).

## Folders

| Folder | Contents |
|---|---|
| `bin` | Service versions |
| `www` | Your projects |
| `data` | Database files (one folder per version line) |
| `backups` | Backup zips |
| `etc` | Generated config and your `custom.*` files |
| `logs` | Service logs |

Uninstalling never deletes `www`, `data`, `backups` or `etc`.

## Development

```powershell
cargo run                     # services run from the runtime\ folder inside the project
cargo test                    # unit tests; also keeps lang/en.json in sync with the code
cargo test -- --include-ignored --test-threads=1   # end-to-end tests with real nginx/PHP/MySQL
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1   # installer
```

Put the service versions used during development under `runtime\bin` (not tracked by git).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

Releases are built from this repository by [GitHub Actions](.github/workflows/release.yml); only those builds are signed.

- Committers and reviewers: [Ali Çömez](https://github.com/slaweally) ([members of the Locarust organization](https://github.com/orgs/Locarust/people))
- Approvers: [Ali Çömez](https://github.com/slaweally)

## Privacy

Locarust collects no personal data and sends nothing about you or your projects anywhere. It connects to the internet only for these:

- **GitHub** (github.com, api.github.com, raw.githubusercontent.com): to check for a new Locarust version, and to download the component catalog, the app catalog and translations.
- **Official download sites** of the components and apps you choose to install (for example nginx.org, windows.php.net, dev.mysql.com, wordpress.org), and Composer's package servers when you create a framework project.
- **Your own servers**, only when you publish a project over FTP, FTPS or SFTP.

These requests carry no identifier beyond what any web request does (your IP address and a User-Agent). Settings, passwords and logs stay on your computer; server passwords are encrypted for your Windows user.

## Sponsor

Locarust is sponsored by [Megabre](https://www.megabre.com).

## License

[MIT](LICENSE) © Ali Çömez ([slaweally](https://comez.dev))

The bundled nginx (BSD-2), PHP (PHP License) and MySQL (GPLv2) are distributed under their own licenses; their source code is on their official sites.
