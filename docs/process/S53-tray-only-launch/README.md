# S53 — Tray-only launch without loading the UI

A `--hidden` launch (login autostart and a user-startable tray-only entry) shows only the tray icon and keeps the daemon up and connected, without creating any WebView window. The app process starts the daemon at launch in every mode (setting "Start daemon on launch", default on); windows only attach. The UI is built the first time the user opens it; from then on the existing window rules apply.

- Basis: `docs/research/tray-process-topology-survey-2026-12-02.md` (Ollama on Windows does this in one process).
- Tracking: T-160 (this topic's open decisions), T-81 (tray split — this topic keeps one process), T-85 (boot daemon start per window — closed by this topic: the app process starts the daemon, windows attach).
- Related ADRs: 0021 · 0025 · 0026 · 0029 · 0134 · 0229 · 0283 · 0299 · 0302 · 0350 · 0352 · 0372 · 0430.

## Documents
- `prd.md` — draft 0.5.1, user decisions of 2026-12-03 applied; one decision open.
- `trd.md` — draft 0.5.2, review round 4 and round 5 (parts A and B) fixes applied; decision pending: S2-D7; awaiting re-review.
- `trd.html` — stale: it reflects TRD 0.1, not the current `trd.md`.
