# ADR-0578: Zoom scales one window's whole page; the page converts to window pixels where it sends them, and the level is saved per window

- Status: Accepted (2026-12-29, basis: TRD trd-view-keys.md, passed in review, and measurements of 2026-12-29; the user asked for all agreed keys by convention, quoted in ADR-0568) · partly replaced by ADR-0589 (decisions 1 and 3: Ctrl+0 goes back to the default zoom, not to 100%, and a new window starts at it) · partly replaced by ADR-0595 (decision 1: Ctrl+wheel zooms the window too) · partly replaced by ADR-0596 (decision 2: the zoom steps are the 17 percentages of Chrome, not 1.2^level)
- Related: ADR-0568 (the keys and their bar) · ADR-0265 (window attributes live with the window entry) · ADR-0302 (window state is a bus command) · ADR-0564 (one resize step) · `docs/process/S90-shell-refactor/trd-view-keys.md` D · `docs/process/S90-shell-refactor/measured-zoom-fullscreen.md` · Amended by ADR-0589 (decisions 1 and 3: Ctrl+0 goes back to the default zoom, not to 100%, and a new window starts at it) · Amended by ADR-0595 (decision 1: Ctrl+wheel zooms the window too) · Amended by ADR-0596 (decision 2: the zoom steps are the 17 percentages of Chrome, not 1.2^level)

## Context
Ctrl+Plus, Ctrl+Minus and Ctrl+0 zoom in every browser and in VS Code; here they did nothing. The shell counted page pixels and window pixels as the same, which is true only at 100%.

## Decision
1. Ctrl+=, Ctrl+Shift+= and numpad plus zoom in, Ctrl+- and numpad minus out, Ctrl+0 and numpad 0 back to 100%; once per press; no Ctrl+wheel.
2. **It scales the whole page of one window**, terminals and the title row included: factor 1.2^level, levels -3 to 6 (58% to 299%).
3. The level belongs to the window and is saved with its entry. A window made from a tab or slot of another starts with that window's level, any other new window at 0.
4. **The shell takes and gives window pixels only. The page multiplies by its factor at the place where it sends a value**, and divides what it gets from another window. Values that are compared within one window (canvas, bands, ratios) stay page pixels.
5. An LLM reads and sets the level with `window.getZoom` / `window.setZoom`.

## Rejected alternatives
- **Zoom only the terminal font** (Windows Terminal, GNOME Terminal, Konsole) — the app shows chats, trees and settings beside terminals; VS Code zooms the whole window also from its terminal. Grounds: code.
- **Keep the title row at full size below 100%** (VS Code) — it needs a second pixel unit inside the page: tab widths, tab drag, dialog edge and minimum size. herdr-app scales all of it. Grounds: review, code.
- **Convert in the shell** — a torn-off window would come out larger by the factor, because the page already mixes in values that are window pixels. Grounds: review, code.
- **One level for the whole app** — VS Code zooms per window by default (`window.zoomPerWindow`). Grounds: code.

## Rationale
- VS Code: 20% steps, saved per window, a part torn off keeps the zoom, a new window does not (`docs/research/focus-zoom-fullscreen-2026-12-28.md` C, `pane-fill-fullscreen-zoom-2026-12-29.md` 6). herdr-app: the whole app, 0.5 to 3.
- Measured: page rectangles and `clientX` are page pixels at every factor, `screen.avail*` and `screenX` stay window pixels.

## Consequences / invariants
- A new value that crosses from the page to the shell in pixels says which unit it is and is converted in the page.
- `set_zoom` reports no failure: the level is clamped before the call.
- No zoom indicator yet: a new screen element, to be proposed to the user with pictures.
- Each step resizes the consoles of the shown terminals once (T-358 names what a column change can lose).
