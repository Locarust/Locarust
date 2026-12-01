# Local HTTPS

Serve every project on `https://<project>.slw` with a certificate your browser trusts.

## Turn it on

**Settings → Local HTTPS → Also serve projects over https://**.

1. Locarust creates a local certificate authority (`etc\ssl\ca.crt`) — once.
2. Windows asks you to trust it (current user only, no admin rights). Accept.
3. Every project gets its own certificate for `name.slw` and `*.name.slw`; new projects get one automatically.
4. Services restart; projects open on `https://` (port 443 by default, Settings → Ports → HTTPS).

If you declined the prompt, press **Trust the certificate**.

## Firefox

Firefox uses its own certificate store. Open `about:config` and set `security.enterprise_roots.enabled` to `true`, then restart Firefox.

## Notes

- Works with nginx and Apache.
- The CA key stays in `etc\ssl` on your machine; it is never uploaded anywhere. Do not share that folder.
- PHP sees `HTTPS=on` on https requests, so frameworks generate https links.
