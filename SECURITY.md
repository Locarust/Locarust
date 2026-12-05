# Security policy

## Supported versions

Only the latest release receives security fixes. Locarust updates itself in one click (and checks GitHub every hour), so please update before reporting.

| Version | Supported |
|---|---|
| Latest release | ✅ |
| Older releases | ❌ |

## Reporting a vulnerability

**Please do not open a public issue or discussion for security problems.**

Report privately through GitHub: **[Report a vulnerability](https://github.com/Locarust/Locarust/security/advisories/new)** (Security tab → *Report a vulnerability*). Only the maintainers can see it.

Include, as far as you can:

- the Locarust version (bottom right of the window) and Windows version,
- what an attacker can do and under which conditions,
- steps or a proof of concept to reproduce it.

What to expect:

- an acknowledgement within **7 days**,
- a fix or a plan within **30 days** for confirmed issues, released as a new version through the built-in updater,
- credit in the release notes if you wish.

## Scope

Locarust is a **local development environment**. These are in scope:

- the Locarust program and its installer and updater,
- anything that lets another machine on the network reach the services (they listen on `127.0.0.1` only),
- the elevated hosts-file helper (it must only add or remove lines tagged `# locarust`),
- download verification (components and apps are checked against SHA-256 checksums; updates against GitHub's digest),
- the local HTTPS certificate authority (its key never leaves `etc\ssl`).

Out of scope:

- vulnerabilities in nginx, Apache, PHP, MySQL, MariaDB, PostgreSQL, Redis, Memcached, Mailpit, Composer or the apps Locarust installs — report them to their projects; Locarust ships their fixes by updating the catalog,
- the development defaults that are local by design: MySQL `root` without a password and PostgreSQL trust authentication, reachable only from `127.0.0.1`,
- attacks that already require control of the user's Windows account.

Thank you for helping keep Locarust users safe.
