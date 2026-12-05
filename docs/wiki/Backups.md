# Backups

![Backups](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/backups.png)

## Kinds of backup

| Backup | How | File |
|---|---|---|
| **One project** | Archive icon in the Overview's project table | `backups\<project>_<time>.zip` — the project folder + `database.sql` |
| **All databases** | Backups → **Back up all databases** | `backups\_databases_<time>.zip` — one `.sql` per database |
| **Before deleting** | Automatic: delete project / delete database | Same formats |

- The project's database is included when MySQL is running and the database exists.
- `node_modules` is skipped (it can be reinstalled).
- Dumps are taken in one transaction, so the copy is consistent while sites keep running.

## Restore

**Backups → Restore** next to a backup.

- A project backup brings back the folder **and** its database.
- A databases backup brings back every database that does not exist.
- **Nothing is ever overwritten:** if the folder or database already exists, the restore stops (or skips existing databases) and tells you. Move or rename the existing one first.

Restored projects become sites immediately.

## Where backups live

`C:\Locarust\backups` — the **Open folder** button opens it. Backups are plain zip files: copy them to another drive or the cloud for safety. The uninstaller never deletes this folder.
