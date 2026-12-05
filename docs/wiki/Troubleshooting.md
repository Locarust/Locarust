# Troubleshooting

Start with the logs: **LR Tools → Logs** shows the end of every file live (`C:\Locarust\logs`).

![Logs](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/logs.png)

| Log | Written by |
|---|---|
| `nginx-error.log`, `nginx-access.log` | nginx |
| `apache-error.log`, `apache-access.log` | Apache |
| `php-error.log` | PHP |
| `mysql-error.log` | MySQL / MariaDB |
| `postgresql.log`, `redis.log`, `memcached.log`, `mailpit.log` | Other services |
| `quickapp.log` | New project / Apps installers (Composer output) |
| `cron.log` | Scheduled tasks |

## Port is used by another program

![Port doctor](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/port-doctor.png)

*"Port 80 is used by httpd.exe (PID 5880). LR Tools → Port doctor finds free ports in one click."*

Another web server or database already listens there: Laragon, XAMPP, WAMP, IIS, Skype, another Locarust. Either stop it, or open **LR Tools → Port doctor → Check ports**: it shows who holds each port, and **Use the suggested ports** saves free ones in one click.

## A service keeps crashing

A crashed service restarts by itself. After three crashes in a minute Locarust stops it and tells you, so the real error is not hidden. Read its log. The usual cause is a line you added to *Additional directives* or a `custom.*` file — remove it and start again.

## nginx / Apache "config error"

The message quotes the bad line. It is in *Additional directives*, `etc\nginx\custom.conf`, `etc\apache\custom.conf` or `etc\sites\<project>.*.conf`. Fix it and press **Apply**.

Apache only: *"the Visual C++ 2015-2026 x64 redistributable may be missing"* — install the latest *Microsoft Visual C++ Redistributable (x64)* from Microsoft.

## PHP exits right after starting

Check `php-error.log`. Usually an extension that does not exist for that PHP version or a wrong ini line. Each Locarust install uses its own opcache id, so another Locarust or Laragon running the same PHP build no longer crashes it.

## MySQL does not start

Read the end of `mysql-error.log`. Common causes: the port is taken; a bad line in `etc\mysql\custom.ini`; the disk is full. Never delete files in `data\` to "fix" it — make a copy of the folder first and ask in [Discussions](https://github.com/Locarust/Locarust/discussions).

## `project.slw` does not open

1. Is the project listed with *hosts entry missing*? Press **Sync the hosts file** and accept the admin prompt. Some antivirus programs block hosts changes — allow Locarust.
2. Using a port other than 80? Add it: `http://project.slw:8080`.
3. Browser shows a search page? Type the full address with `http://`.

## New project / app install fails

Read `quickapp.log`. Typical causes: no internet, the framework version needs a newer PHP (pick another PHP version in the form), or Composer could not reach Packagist.

## Windows SmartScreen blocks the installer

The installer is not code-signed yet. Click **More info → Run anyway**.

## Still stuck?

Ask in [Discussions](https://github.com/Locarust/Locarust/discussions) (Türkçe: [Türkçe kategori](https://github.com/Locarust/Locarust/discussions/categories/t%C3%BCrk%C3%A7e)) with your Locarust version, the service and version, and the last lines of the related log.
