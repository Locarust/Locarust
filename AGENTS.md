# Working on Locarust (for AI agents and contributors)

Helping a **user** of Locarust? Read [docs/GUIDE.md](docs/GUIDE.md): where everything is managed and what never to touch.

This file is for changing Locarust's **source code**.

## Build and test

```powershell
cargo run          # dev build; services run from .\runtime (LOCARUST_HOME, see .cargo/config.toml)
cargo test         # unit tests; also regenerates lang/en.json when UI/message texts change (run twice)
cargo test -- --ignored --test-threads=1   # end-to-end with real nginx/PHP/MySQL from runtime\bin
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1   # installer (Inno Setup 6)
```

Put development service versions in `runtime\bin\<service>\<version>` (not in git). Use ports that do not clash with a real Locarust or Laragon on the same machine (Settings `port`, `db_port`, `php_port`).

## Rules

- **Texts:** every user-facing string is English and goes through `t!("…")` in Rust or `t("…")` in `ui/app.js`; HTML text is translated automatically. Placeholders look like `{name}`. After changing texts run `cargo test` and add the Turkish to `lang/tr.json` (stale keys fail the test).
- **Generated config** (nginx.conf, httpd.conf, php.ini, my.ini) is rebuilt on every start from `Settings`; user changes live in `custom.*` files, `etc/sites/*.conf` and `Settings.conf`. Never write into a user file.
- **Processes:** only kill processes whose exe is under Locarust's own `bin`. Databases are stopped gracefully (`mysql::stop`, `pg_ctl -m fast`), never killed first.
- **Locks:** never call `state.lock()` twice in one expression (`(state.lock().x, state.db())` deadlocks); take values in separate statements.
- **Long work** runs in `blocking`/`exclusive` (worker thread), never on the UI thread.
- **Downloads** go through `cache::fetch` with a SHA-256 whenever the source publishes one (catalog.json, apps.json).
- **Trust boundaries:** values from the UI are validated before they reach a command line, a config file or SQL (`valid_name`, `valid_conf_value`, folder checks).
- **Pull requests:** every change goes through a branch and a pull request (squash merge); nothing is pushed to `main` directly. One topic per PR.
- **Commits:** plain messages, no AI co-author lines.

## Adding an app

Add an entry to `apps.json` (id, name, category, version, url, sha256, root folder inside the archive, `installer`, `db`, `admin` path, optional `php_min`/`php_max`, `description.en`/`description.tr`). A new `installer` value needs a branch in `apps::install`. Verify with `cargo test install_every_app -- --ignored --test-threads=1`.
