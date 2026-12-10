# S53 — Tray-only launch without loading the UI

A `--hidden` launch (login autostart and the tray-only entry `engram-tray.exe`) shows only the tray icon and keeps the daemon up and connected, without creating any WebView window. The app process starts the daemon at launch in every mode (setting `daemon.startOnLaunch`); the UI is built the first time the user opens it. Quit stops the daemon this app started; `daemon.stop` is a shell bus command that works with no UI.

- Canonical ADRs: ADR-0442 – ADR-0447, ADR-0450 (coding-time deviations of U4–U6).
- Tracking: T-160 (open decisions and holds), T-81 (tray split — this topic keeps one process).

## Documents
- `prd.md` — 0.5.2, user decisions of 2026-12-03 applied; no decision open.
- `trd.md` — Implemented (U1–U9), reviewed 0.5.5.
- `trd.html` — stale: it reflects TRD 0.1, not the current `trd.md`.
