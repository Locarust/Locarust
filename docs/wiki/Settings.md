# Settings

![Settings](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/settings.png)

## Language

English and Turkish are built in. New languages are downloaded from GitHub at start, so they arrive without an update. Missing sentences show in English. Want to add one? See [Contributing](Contributing#translations).

## Web server

**nginx** (fast, the default) or **Apache** (if you need `.htaccess`). Switching restarts the services.

## Ports

| Field | Default | Used by |
|---|---|---|
| Web | 80 | http |
| HTTPS | 443 | https (when local HTTPS is on) |
| MySQL / MariaDB | 3306 | database |
| PostgreSQL | 5432 | database |
| Redis | 6379 | cache |
| Memcached | 11211 | cache |
| Mailpit web UI / SMTP | 8025 / 1025 | mail catcher |
| PHP (FastCGI) | 9100 | 4 workers per PHP version: 9100–9103, next version 9104–9107… |

Change a port when another program already uses it. **Save** applies and restarts.

## Project addresses

**Domain suffix:** `.slw` (default), `.test` or `.local`. Projects open at `name.suffix`; the hosts file (one admin prompt) and HTTPS certificates follow.

## Projects folder

By default projects live in `www` inside Locarust. **Settings → Projects folder** points Locarust at any other folder (for example `D:\Sites`): every folder in it is a project. Leave it empty for the default. Saving restarts the running services and the hosts file follows on the next start. Projects already in the old folder are not moved: move their folders yourself.

It can be a folder or a whole drive (`D:\`). It may not be inside the Locarust folder or contain it (its `bin`, `data`, `etc` would turn into projects or be readable through `localhost`). With a whole drive, `http://localhost` lists that drive (on this computer only).

## Port doctor

![Port doctor](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/port-doctor.png)

**Check ports** lists every port Locarust needs with the program holding it (name and PID) and a free alternative. **Use the suggested ports** saves them and restarts.

## Scheduled tasks

![Scheduled tasks](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/scheduled-tasks.png)

A command that runs in a project folder every N minutes (1–1440) while the services are on, with that project's PHP — e.g. `php artisan schedule:run` every minute. Output goes to `logs\cron.log`, readable in the **Logs** tab. A task still running is not started again.

## Startup

- **Start the services when Locarust opens.**
- **Start Locarust in the tray when Windows starts** (no admin rights; uses your user's Run key).

## More

![More settings](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/settings-more.png)

| Block | What it does |
|---|---|
| **Local HTTPS** | See [Local HTTPS](Local-HTTPS) |
| **Command line** | See [Command line](Command-line) |
| **Profiles** | Save the current set of versions (web server, PHP, databases, caches, Node, Python, Go) under a name; **Apply** switches everything back in one click |
| **Community and support** | Ask a question, report a bug, open the guide |
| **Updates** | Check now; Locarust also checks at start and every hour |
| **Download cache** | Size of saved downloads; **Empty the cache** frees the space |
| **Folders** | projects folder (www), logs, config files; **Sync the hosts file** |

## The tray icon

Closing the window keeps Locarust in the tray next to the clock. Left-click opens the window. Right-click menu: status, **Open Locarust**, **Start all / Stop all**, **Restart**, **Sites** (open any project) and **Quit** (stops every service cleanly and exits).

## Where settings are stored

`C:\Locarust\locarust.json`. Change them from the window; if you ever edit the file by hand, close Locarust first and keep it valid JSON.
