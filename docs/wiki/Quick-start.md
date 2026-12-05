# Quick start

Five minutes from install to a working site.

## 1. Start the services

Press **Start** (top right). The plates on the left turn on: web server, PHP, MySQL.

## 2. Create a project

**Overview → New project.**

![New project](https://raw.githubusercontent.com/Locarust/Locarust/main/site/img/new-project.png)

- **Type:** *Blank PHP*, or a framework: Laravel, Symfony, Drupal, CodeIgniter, CakePHP, WordPress.
- **Version:** the framework release line (read live from Packagist / wordpress.org).
- **PHP version:** the PHP this project runs on.
- **Name:** lowercase letters, digits and hyphens, e.g. `shop`.

Press **Create**. The progress bar follows the download and every Composer step. Windows may ask for approval once to add `shop.slw` to the hosts file.

## 3. Open it

Click the ↗ icon in the project row, or browse to `http://shop.slw` (add `:port` if your web port is not 80). The project folder is `C:\Locarust\www\shop`; its address, folder, PHP version and database details are in `locarust.txt` inside it.

## 4. Install a complete app instead

**Apps → WordPress → Install** gives you a ready site with an administrator account; the credentials appear in a dialog. See [Apps](Apps).

## 5. Next steps

- Different PHP for this project: [Projects → PHP per project](Projects#php-per-project).
- Raise upload limits: [Configuration](Configuration).
- Use `php`, `composer`, `mysql` in a terminal: [Command line](Command-line).
- `https://shop.slw`: [Local HTTPS](Local-HTTPS).
