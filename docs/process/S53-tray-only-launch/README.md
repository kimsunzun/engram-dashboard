# S53 — Tray-only launch without loading the UI

A `--hidden` launch (login autostart and the tray-only entry `engram-tray.exe`) shows only the tray icon and keeps the daemon up and connected, without creating any WebView window. The app process starts the daemon at launch in every mode (setting `daemon.startOnLaunch`, default on); windows only attach. The UI is built the first time the user opens it; from then on the existing window rules apply. The tray menu follows the daemon state, Quit stops the daemon this app started, and `daemon.stop` is a shell bus command that works with no UI.

- Canonical ADRs: ADR-0442 (daemon start ownership, `daemon.stop` on the shell) · ADR-0443 (no UI on a tray-only launch, `engram-tray.exe`, one on-demand UI build) · ADR-0444 (tray menu) · ADR-0445 (Quit vs the daemon this app started) · ADR-0446 (failure reporting by initiator) · ADR-0447 (with no UI, refuse window and webview commands) · ADR-0450 (coding-time deviations of U4–U6).
- Tracking: T-160 (this topic's open decisions and holds), T-81 (tray split — this topic keeps one process), T-85 (boot daemon start per window — closed by this topic).
- Related ADRs: 0021 · 0025 · 0026 · 0029 · 0134 · 0229 · 0283 · 0299 · 0302 · 0350 · 0352 · 0372 · 0430.
- Basis: `docs/research/tray-process-topology-survey-2026-12-02.md` (Ollama on Windows does this in one process).

## Documents
- `prd.md` — 0.5.2, user decisions of 2026-12-03 applied; no decision open.
- `trd.md` — Implemented (U1–U9), reviewed 0.5.5; per-unit status in §15.
- `trd.html` — stale: it reflects TRD 0.1, not the current `trd.md`.
