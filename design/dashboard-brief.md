# Surface brief: main window (dashboard)

Scope: the main Locarust window opened from the tray. Mode: **Operate**. Compact, glanceable, closes back to the tray.
Audience: Windows PHP/web developers. Task: confirm the stack is healthy, find and open a project, start/stop, create a project, back up. Frequency: many short glances per day.
Constraints: Tauri WebView2, no web fonts (offline), English copy with translations from lang/*.json, window ~760×600 and must hold at 640×480.

## Direction contract

THESIS: The window is the machine's nameplate. It refuses the category default of a grey list with green dots; state is read from riveted spec-plate rows whose stamped figures (version, port) never move.

OWN-WORLD: Milk-white ground (#fafafa, user-pinned) with white plates outlined in warm grey from the logo's slate L, a committed rust-orange band (the logo's gear) carrying the brand and the one master switch, off-white stamped figures in tabular numerals, rust lamp on each running plate, amber for degraded, signal red only for a crash. System UI face (Segoe UI Variable), one family.

STORY: In one glance the visitor sees whether everything runs, which projects exist and what they are built with, and how much disk and memory the stack costs; one click opens a project or flips the stack on or off.

FIRST VIEWPORT: Rust band on top: logo, product name, overall state, master Start/Stop on the right. Below, left column: service plates (name, version, port, state lamp). Right/below: projects table (name/address, stack, PHP, size, open). Bottom strip: disk (projects, databases, backups) and memory figures. Primary action: master switch in the band.

FORM: Machine nameplate, position 1 of 7 on the grounded list. seed: none (unavailable)

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
