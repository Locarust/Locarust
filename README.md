# Locarust

**A free local PHP development environment for Windows.** An open-source alternative to Laragon, XAMPP and WampServer: no license fee, no ads, no activation.

**[⬇ Download](https://github.com/Locarust/Locarust/releases/latest)** · [Website](https://locarust.github.io/) · [Wiki](https://github.com/Locarust/Locarust/wiki) · [Discussions](https://github.com/Locarust/Locarust/discussions) · [Türkçe](README.tr.md)

![Locarust with nginx, PHP and MySQL running and two projects](site/img/overview.png)

## Why Locarust?

- **Ready in minutes.** Run the installer, no admin rights needed. nginx, PHP and MySQL are included.
- **Move in without risk.** Projects and databases from Laragon, XAMPP or WampServer are copied, never moved. Your old setup keeps working.
- **Every folder is a site.** `www\shop` opens at `http://shop.slw`, with local HTTPS if you want it.
- **A PHP version per project**, side by side.
- **One-click apps and frameworks:** WordPress, Laravel, Symfony, Drupal, Joomla and more.
- **What you need, when you need it:** Apache, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Node.js, Python and Go, downloaded from the official sources and checksum-verified.
- **Safe by design.** MySQL is always shut down gracefully, backups hold files and database together, and your own config files are never overwritten.
- **Ready for the live server:** compatibility and Linux checks, a hosting package, FTP/SFTP publishing.

## Screenshots

| Import your old setup | One-click apps |
|---|---|
| ![Import](site/img/import.png) | ![Apps](site/img/apps.png) |
| **Components** | **Project settings** |
| ![Components](site/img/components.png) | ![Project settings](site/img/project-settings.png) |

## Get started

1. Download `Locarust-x.y.z-setup.exe` from [Releases](https://github.com/Locarust/Locarust/releases/latest) and run it.
2. Press **Start**.
3. Create a project, or put a folder in `www`.

Details: [Quick start](https://github.com/Locarust/Locarust/wiki/Quick-start) · [Guide: what is managed where](docs/GUIDE.md)

## Contributing

Bug reports, ideas and pull requests are welcome. To change the code, read [AGENTS.md](AGENTS.md). To add a language, see [lang/README.md](lang/README.md).

If Locarust is useful to you, please give it a ⭐.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

Releases are built from this repository by [GitHub Actions](.github/workflows/release.yml); only those builds are signed.

- Committers and reviewers: [Ali Çömez](https://github.com/slaweally) ([members of the Locarust organization](https://github.com/orgs/Locarust/people))
- Approvers: [Ali Çömez](https://github.com/slaweally)

## Privacy

Locarust collects no personal data and sends nothing about you or your projects anywhere. It connects to the internet only for these:

- **GitHub** (github.com, api.github.com, raw.githubusercontent.com): update checks, the component and app catalogs, translations.
- **Official download sites** of the components and apps you choose to install, and Composer's package servers when you create a framework project.
- **Your own servers**, only when you publish a project over FTP, FTPS or SFTP.
- **Cloudflare**, only when you share a project online.

These requests carry no identifier beyond what any web request does (your IP address and a User-Agent). Settings, passwords and logs stay on your computer; server passwords are encrypted for your Windows user.

## License

[MIT](LICENSE) © Ali Çömez ([slaweally](https://comez.dev)). Sponsored by [Megabre](https://www.megabre.com).

The bundled nginx (BSD-2), PHP (PHP License), MySQL (GPLv2) and 7-Zip (LGPL) keep their own licenses.
