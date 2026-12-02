# Apps

The **Apps** tab installs complete web applications in one go, each in its own project with its own database and administrator account.

![Apps](https://raw.githubusercontent.com/Megabre/Locarust/main/site/img/apps.png)

| App | What it is | Admin account | Notes |
|---|---|---|---|
| **WordPress** | Website and blog platform | ✔ | Installed with WordPress' own installer |
| **Joomla** | Multilingual CMS | ✔ | Needs PHP 8.3 or newer |
| **MediaWiki** | The wiki behind Wikipedia | ✔ | Needs PHP 8.2 or newer |
| **phpMyAdmin** | MySQL/MariaDB in the browser | — | Signs in as root automatically; needs PHP 8.3 or older |
| **Adminer** | Single-file database manager | — | Signs in as root automatically |
| **CPalius** | Enterprise application core on Symfony 7.4 | ✔ | PHP 8.4+; finish in its setup wizard |
| **Drupal** | Flexible CMS for large sites | ✔ | PHP 8.3+; finish in its setup wizard |
| **phpBB** | Classic open-source forum | ✔ | Up to PHP 8.4; finish in its setup wizard |
| **MyBB** | Simple free forum | ✔ | Up to PHP 8.4; finish in its setup wizard |

Apps marked *setup wizard* are unpacked and get their database; the dialog shows the values to enter (server 127.0.0.1, the MySQL port, user root, empty password) and opens the wizard.

## Install an app

1. Start the services (apps with a database need MySQL running).
2. **Apps → Install** on a card.
3. Fill in the form:

![Install form](https://raw.githubusercontent.com/Megabre/Locarust/main/site/img/app-install.png)

- **Project name** — folder and address (`name.slw`).
- **PHP version** — *Best fit* picks an installed version the app supports. If none fits, you are told which version to install.
- **Site title, Administrator, Email, Password** — a 16-character password is generated; **New** makes another. At least 12 characters; quotes and backslashes are not allowed.

4. **Install.** The archive is downloaded from the official source (or reused from the download cache) and checked against its SHA-256; the database is created; the app's own installer runs.

## Your credentials

![Credentials](https://raw.githubusercontent.com/Megabre/Locarust/main/site/img/app-credentials.png)

When the install finishes, a dialog shows the site and admin addresses, the administrator account and the database details.

- **Copy** icons copy each value.
- **Save as .txt** writes everything to `Downloads\<project>-credentials.txt`.
- **Close** closes the dialog.

The same details are saved in the project's `locarust.txt`, which the web server never serves.

## Where the list comes from

The app list is [`apps.json`](https://github.com/Megabre/Locarust/blob/main/apps.json) in the repository: name, version, official download URL, SHA-256 and the installer to use. **Refresh catalog** pulls the newest list from GitHub. Want another app? See [Contributing](Contributing#adding-an-app).

## Apps vs. Quick app

- **Apps** install finished applications with an admin account.
- **Quick app** (Overview → New project) creates framework skeletons through Composer (Laravel, Symfony, Drupal, CodeIgniter, CakePHP) and WordPress, with the version you choose. See [Projects](Projects).
