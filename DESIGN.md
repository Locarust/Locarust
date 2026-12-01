---
world: machine-nameplate
mode: operate
source: ui/app.css
---

# Locarust design system

**World: machine nameplate.** The window reads like the spec plate riveted to a machine. A dark slate band (the logo's L, `--band` #2b343b) with a 3px rust rule carries the brand and the master switch, so the orange logo stays visible (user request); every service is a white plate with stamped figures. Light theme on a milk-white ground (`#fafafa`), pinned by the user.

## Tokens (ui/app.css `:root`)

| Token | Value | Use |
|---|---|---|
| `--ground` | #fafafa | window ground |
| `--panel` | #f3f2f0 | tabs, table head, status bar, inline forms |
| `--plate` / `--plate-hover` | #ffffff / #f5f3f0 | plates, buttons, facts / hover |
| `--line` / `--line-strong` | #e4e1dd / #d2cdc7 | dividers / control borders |
| `--text` / `--muted` / `--faint` | #1f1c19 / #5d564f / #756c63 | primary / secondary / labels |
| `--rust` / `--rust-deep` | #b8481b / #9a3a14 | brand band, primary button |
| `--on-rust` / `--on-rust-muted` | #fff6ee / #fbe0d0 | text on the band |
| `--lamp` | #dd5a1f | running lamp, selected tab, checkbox accent |
| `--amber` | #d69a2d | recovering / starting / warnings |
| `--red` | #d63b3b | errors only |
| `--focus` | #c2531f | focus ring |
| `--radius` | 4px | every box |

Type: one family, `Segoe UI Variable Text` / `Segoe UI`. 14px base. Headings 13px/650, the brand 16px/650, labels 12px. All figures (versions, ports, sizes) use `tabular-nums`; no monospace costume.

## Components

- **Band**: slate field with rust bottom rule, logo 34×32, name and live state line, optional update button (outlined), master switch (rust "Start" when stopped, outlined "Stop" when running).
- **Components tab**: groups (web, PHP, databases, caches, mail, runtimes); each component a bordered block with head (name, state) and version rows (default/selected badges; Download / Use / Remove).
- **Service plate**: full border, inset top highlight, leading 10px square lamp (hollow = off, rust = on, blinking amber = starting, amber = recovering), name + role on the left, version + port stamped right-aligned. Never a one-sided colour bar.
- **Facts grid**: 2×2 hairline grid for disk and memory; label above value. Not hero metrics.
- **Projects table**: name + address (amber when the hosts entry is missing), stack as an outlined pill, PHP, size, four icon buttons (open site, folder, back up, settings). Settings open an inline row under the project (per-project PHP). The PHP column hides below 720px.
- **New project form**: template select (Blank PHP, WordPress, Laravel, Symfony, Drupal, CodeIgniter, CakePHP) + version + PHP version + name + `.slw`; a native progress bar with the current step while installing.
- **Buttons**: default (plate), primary (rust), quiet (transparent), icon (28px). States: hover, focus ring, disabled, `aria-busy`.
- **Inline forms instead of modals** (new project opens above the table).
- **Status bar**: one live message (`role=status`), error tone red, version on the right.
- Icons: authored 16px SVG symbols, 1.6 stroke, round caps (`#i-*` in index.html).

## Rules

- Rust orange is the brand: band rule, primary action, lamps, selection. State colours sit on top only where they carry meaning.
- Motion only for state (150–250ms ease-out, lamp blink while starting); honours `prefers-reduced-motion`.
- Selection, caret, scrollbars and focus rings are themed from the palette.
- Must hold at the 640×480 minimum window.
