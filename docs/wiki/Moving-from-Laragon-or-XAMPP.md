# Moving from Laragon, XAMPP or WampServer

Locarust can **clone** your projects and databases from Laragon, XAMPP or WampServer. It copies them; it never moves or changes anything in the other program. Your old setup keeps working exactly as before. Try Locarust, and if you don't like it, keep using the old one.

## How to start

**LR Tools → Import**, then pick the program you are moving from.

1. Locarust looks for `C:\laragon`, `C:\xampp`, `C:\wamp64` and `C:\wamp` on every drive. If yours is somewhere else, type its folder or press **Choose folder…**.
2. You get a list of the **projects** (folders in `www` / `htdocs`) and the **databases**, grouped by database server.
3. Tick what you want, check the names, and press **Clone**.

Start Locarust's services first if you clone databases: they are imported into Locarust's running MySQL/MariaDB.

## What it reads from the other program

| | Laragon | XAMPP | WampServer |
|---|---|---|---|
| Projects folder | `usr\laragon.ini` (DocumentRoot) | `apache\conf\httpd.conf` (DocumentRoot) | `www` |
| PHP version | the PHP Laragon uses now | `php\php.exe` | per site (`FCGIPHPVERSION` in the virtual hosts), otherwise the default |
| Database servers | every data folder (`data\mysql-8.4`, `data\mariadb-10.6`…) with the matching `bin\mysql` version | `mysql\` and the data folder in `my.ini` | every `bin\mysql\*` and `bin\mariadb\*` version with its own data |
| Root password | `MYSQL_ROOT_PASSWORD` in `laragon.ini` | phpMyAdmin's `config.inc.php` | empty (Wamp's default); type it if you set one |
| Site names | virtual hosts (`sites-enabled`) | `httpd-vhosts.conf` | `httpd-vhosts.conf` |

## Projects

- **Name:** project names in Locarust are lowercase letters, digits and hyphens, so `Comez.dev` becomes `comez-dev` and `Şirket Sitesi` becomes `sirket-sitesi`. You can change every name before cloning.
- **PHP version:** each project gets the same PHP **major.minor** it had (8.3 → 8.3). If that line is not installed, it is downloaded from the catalog (verified). If it no longer exists (PHP 7.2, say), the closest newer one is used and the list says so.
- **Copying:** files keep their dates. Links inside the project (such as Laravel's `public\storage`) are recreated to point into the **copy**. A link that points outside the project is not followed, so the copy can never write into the old install.
- **Settings in the copy are adjusted** so the project works right away:
  - `wp-config.php`, `configuration.php` (Joomla), `.env` (Laravel and others, Symfony's `DATABASE_URL`, CodeIgniter 4): the database port, and root's password if the project signs in as root.
  - Laravel's `APP_URL` gets the new address.
  - **WordPress:** the old address (`http://localhost/blog`, `http://blog.test`…) is replaced with the new one everywhere in the database, including serialized widget settings and block editor content.

## Databases: how nothing gets lost

- **Server running:** the databases are exported from it directly (one consistent snapshot per database).
- **Server stopped (or crashed):** Locarust copies the data folder and starts that program's **own** MySQL/MariaDB on the copy. It runs privately, with no network and with a temporary account that exists only in the copy. If the copy does not start (for example after a crash), it is retried in InnoDB recovery mode, step by step. The original folder is never opened for writing.
- **Users:** accounts that use the cloned databases are created in Locarust with the **same password** and the same rights. If the password's hash type is not supported on the new server, the password from the project's config file is used. If none is found, the report says so.
- **MySQL ↔ MariaDB:** differences are adapted and listed in the report:
  - collations a server lacks (`utf8mb4_0900_ai_ci` ↔ `utf8mb4_uca1400_ai_ci`);
  - MySQL 8-only syntax in MariaDB;
  - Aria tables → InnoDB in MySQL;
  - UUID/INET6 columns → text in MySQL;
  - SQL modes the server doesn't know.
- **Ownership (`DEFINER`):** views, triggers and routines owned by an account that doesn't exist here are given to root.
- **Checked afterwards:** for every database, the tables, views, routines, triggers, events and the **exact row count of every table** are compared between the old server and Locarust.
- **Never overwrites:** a database that already exists in Locarust is skipped and reported.

## The report

At the end you get a report: what was cloned, what was adapted, and anything that needs your attention. It is saved in `logs\import-<date>.txt`.

## Good to know

- Locarust has one MySQL/MariaDB server at a time. Databases from several servers (Laragon's MySQL 8.4 *and* 9.4) can all be cloned into it.
- For the fewest differences, use the same family as the old server: MariaDB for XAMPP and Wamp's MariaDB, MySQL for Laragon's MySQL (Components → MySQL / MariaDB).
- You need free disk space for the copies, plus a copy of the data folder while a stopped server is read. Locarust checks this before it starts.
