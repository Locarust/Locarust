# FAQ

**Is Locarust really free?**
Yes. MIT licensed, no paid edition, no ads, no account, no online activation. It is sponsored by [Megabre](https://www.megabre.com).

**How is it different from Laragon, XAMPP or WAMP?**
A PHP version per project, side by side; apps with admin accounts in one click; backups that include the database; databases that are never killed; configs regenerated on every start so they never break; one-click verified updates. And it is open source.

**Can I run it next to Laragon or XAMPP?**
Yes, on different ports: Settings → Ports (e.g. web 8080, MySQL 3307, PHP 19100). Locarust never touches other programs' processes.

**Can I move my Laragon/XAMPP projects?**
Copy the project folders into `C:\Locarust\www`; each becomes `name.slw`. Export the databases from the old tool (`mysqldump`) and import them with `mysql -u root name < name.sql`.

**Can I use `.test` instead of `.slw`?**
Yes: Settings → Project addresses → `.slw`, `.test` or `.local`. `.slw` is the default because it cannot clash with other tools' hosts entries. `http://localhost/<project>/` also works.

**Does it need administrator rights?**
No. Windows asks for approval only to edit the hosts file and once to trust the local HTTPS certificate.

**Where are my files?**
Projects in `C:\Locarust\www`, databases in `C:\Locarust\data`, backups in `C:\Locarust\backups`. Updates and uninstall never delete them.

**Can several projects use different PHP versions at the same time?**
Yes — Overview → project settings → PHP. Each version runs its own worker pool.

**Does it support Node.js, Python or Go?**
They can be installed from Components and are available in the terminal through the [command line](Command-line) shims. Running Node apps as sites is planned.

**Is my data sent anywhere?**
No. Locarust only contacts GitHub (updates, catalogs, translations) and the official download sites of the components you install.

**How do I report a bug or ask for a feature?**
Bugs: [Issues](https://github.com/Locarust/Locarust/issues/new). Questions and ideas: [Discussions](https://github.com/Locarust/Locarust/discussions).
