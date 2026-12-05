# Components and PHP extensions

## Components

The **Components** tab lists every service with its versions. When the catalog has a newer patch release of an installed version (PHP 8.5.10 → 8.5.13), a band at the top offers it in one click; the selected version switches to it. Locarust checks every hour and tells you once.

![Components](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/components.png)

| Button | What it does |
|---|---|
| **Download** | Installs that version from its official source, verified with SHA-256, into `bin\<service>\<version>` |
| **Use** | Selects an installed version; running services restart on it |
| **Remove** | Deletes a version that is not in use (also not by any project) |
| **Make it the web server** | Switches between nginx and Apache |
| **Switch off** | Turns off an optional service (MySQL/MariaDB, PostgreSQL, Redis, Memcached, Mailpit) |
| 📁 | Opens that service's `bin` folder |
| **Refresh catalog** | Downloads the newest component list from GitHub |

The *default* badge marks the most stable version; *selected* marks the one in use.

Available: nginx, Apache, PHP 7.4–8.5, MySQL 8.4, MariaDB 10.11–11.8, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python, Go. The list lives in [`catalog.json`](https://github.com/Locarust/Locarust/blob/main/catalog.json).

**MySQL and MariaDB** share the *MySQL / MariaDB* slot: select either. Each major.minor line keeps its own data folder, so switching never mixes incompatible files.

**Your own build:** put any version folder into `bin\<service>\` by hand and it appears in the list (marked as local).

## Download cache

Every archive is kept in `C:\Locarust\cache` and reused next time — reinstalling a version, a second WordPress, Composer packages. A cached file with a known checksum is verified before reuse. **Settings → Download cache** shows the size and empties it.

## PHP extensions

**Components → PHP → Extensions.**

![Extensions](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/extensions.png)

Tick an extension to enable it for every PHP version; untick to disable. The services restart. Enabled by default: curl, fileinfo, gd, intl, mbstring, exif, mysqli, openssl, pdo_mysql, pdo_pgsql, pdo_sqlite, pgsql, sodium, sqlite3, zip, opcache.

### ionCube Loader

Tick **ionCube Loader** to run ionCube-encoded scripts. Locarust downloads the loader package matching each PHP build (TS/NTS, VS16/VS17) from ionCube's official site, copies the right DLL into that PHP's `ext` folder and loads it first, as ionCube requires. Supported for PHP 8.1–8.5; if ionCube has no loader for a version yet, you are told. ionCube publishes no checksum, so this download is verified by HTTPS only.

### Other extensions (Xdebug, Redis, APCu…)

Drop the matching `php_<name>.dll` into `bin\php\<version>\ext` and it appears in the list.
