---
world: machine-nameplate
mode: operate
source: ui/app.css
---

# Locarust design system

**World: machine nameplate.** The window reads like the spec plate riveted to a machine. The ground is warm graphite steel taken from the logo's slate "L". A committed rust-orange band (the logo's gear) carries the brand and the master switch. Every service is a plate with stamped figures. Dark theme by scene: the app is glanced at from the tray beside a dark IDE.

## Tokens (ui/app.css `:root`)

| Token | Value | Use |
|---|---|---|
| `--ground` | #1d1b19 | window ground |
| `--panel` | #23201d | tabs, table head, status bar, inline forms |
| `--plate` | #2a2724 | service plates, buttons, row hover |
| `--line` / `--line-strong` | #3a3530 / #4a443d | dividers / control borders |
| `--text` / `--muted` / `--faint` | #ece6dd / #a89f94 / #7d756b | primary / secondary / labels |
| `--rust` / `--rust-deep` | #b8481b / #9a3a14 | brand band, primary button |
| `--on-rust` / `--on-rust-muted` | #fff6ee / #f6d4c1 | text on the band |
| `--lamp` | #ef6c2f | running lamp, selected tab, checkbox accent |
| `--amber` | #e0a53e | recovering / starting / warnings |
| `--red` | #ef5350 | errors only |
| `--focus` | #f4a36f | focus ring |
| `--radius` | 4px | every box |

Type: one family, `Segoe UI Variable Text` / `Segoe UI`. 14px base. Headings 13px/650, the brand 16px/650, labels 12px. All figures (versions, ports, sizes) use `tabular-nums`; no monospace costume.

## Components

- **Band**: rust field, logo 34×32, name and live state line, optional update button (outlined), master switch (light plate when stopped → "Başlat", dark rust when running → "Durdur").
- **Service plate**: full border, inset top highlight, leading 10px square lamp (hollow = off, rust = on, blinking amber = starting, amber = recovering), name + role on the left, version + port stamped right-aligned. Never a one-sided colour bar.
- **Facts grid**: 2×2 hairline grid for disk and memory; label above value. Not hero metrics.
- **Projects table**: name + address (amber when the hosts entry is missing), stack as an outlined pill, PHP, size, three icon buttons (open site, folder, back up). The PHP column hides below 720px.
- **Buttons**: default (plate), primary (rust), quiet (transparent), icon (28px). States: hover, focus ring, disabled, `aria-busy`.
- **Inline forms instead of modals** (new project opens above the table).
- **Status bar**: one live message (`role=status`), error tone red, version on the right.
- Icons: authored 16px SVG symbols, 1.6 stroke, round caps (`#i-*` in index.html).

## Rules

- Rust orange is the brand: band, primary action, lamps, selection. State colours sit on top only where they carry meaning.
- Motion only for state (150–250ms ease-out, lamp blink while starting); honours `prefers-reduced-motion`.
- Selection, caret, scrollbars and focus rings are themed from the palette.
- Must hold at the 640×480 minimum window.
