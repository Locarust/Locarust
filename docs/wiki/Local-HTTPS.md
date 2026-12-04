# Local HTTPS

Serve every project on `https://<project>.slw` with a certificate your browser trusts.

## Turn it on

**LR Tools → SSL certificates → Also serve projects over https://**.

1. Locarust creates a local certificate authority (`etc\ssl\ca.crt`) — once.
2. Windows asks you to trust it (current user only, no admin rights). Accept.
3. Every project gets its own certificate for `name.slw` and `*.name.slw`; new projects get one automatically.
4. Services restart; projects open on `https://` (port 443 by default, Settings → Ports → HTTPS).

If you declined the prompt, press **Trust the certificate**.

## Only some projects

Leave the switch off and tick **HTTPS** next to the projects you want in the same table. Only those get a certificate and open on `https://`; the rest stay on `http://`.

**Renew** throws a project's certificate away and makes a new one (for example after you changed the domain suffix, or a browser keeps an old one).

## Firefox

Firefox uses its own certificate store. Locarust sets `security.enterprise_roots.enabled` in each Firefox profile's `user.js`, so Firefox trusts the Windows store as well. Restart Firefox once. (If it still warns, open `about:config` and check that the setting is `true`.)

## Notes

- Works with nginx and Apache.
- The CA key stays in `etc\ssl` on your machine; it is never uploaded anywhere. Do not share that folder.
- PHP sees `HTTPS=on` on https requests, so frameworks generate https links.
