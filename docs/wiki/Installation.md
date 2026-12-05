# Installation

## Requirements

- Windows 10 or 11, 64-bit.
- About 300 MB of disk for the base install; more for extra versions and your projects.
- No administrator rights. Windows asks for approval only when the hosts file is edited and, once, when you trust the local HTTPS certificate.

## Install

1. Download `Locarust-x.y.z-setup.exe` from the [latest release](https://github.com/Locarust/Locarust/releases/latest).
2. Run it. If **Windows SmartScreen** warns, click **More info → Run anyway**: the installer is not code-signed yet.
3. Keep the default folder **`C:\Locarust`**. The path must not contain spaces or non-English characters (nginx and PostgreSQL break on them).
4. Finish. Locarust opens and asks for your language the first time.

The installer ships **nginx, PHP and MySQL 8.4**. Apache, other PHP versions, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python and Go are downloaded later from the [Components](Components-and-PHP-extensions) tab.

## First start

Press **Start** in the top right corner. When the band says **All services running**, open `http://localhost` in a browser: you see the list of your `www` folder.

![Overview](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/overview.png)

If Start reports that a port is in use (Laragon, XAMPP, IIS, Skype…), see [Troubleshooting](Troubleshooting#port-is-used-by-another-program).

## Updates

Locarust checks GitHub Releases at start and every hour. When a new version exists, an **Update** button appears in the band: one click downloads it, verifies its SHA-256 digest and installs it. Your `www`, `data`, `backups` and `etc` folders are never touched.

## Uninstall

Windows Settings → Apps → Locarust → Uninstall. The `www`, `data`, `backups` and `etc` folders stay, so you never lose projects or databases by accident; delete `C:\Locarust` yourself when you are sure.
