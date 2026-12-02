# S53 — Tray-only launch without loading the UI

A `--hidden` launch (login autostart and a user-startable tray-only entry) shows only the tray icon and keeps the daemon up and connected, without creating any WebView window. The UI is built the first time the user opens it; from then on the existing window rules apply.

- Basis: `docs/research/tray-process-topology-survey-2026-12-02.md` (Ollama on Windows does this in one process).
- Tracking: T-81 (tray split — this topic keeps one process), T-85 (boot daemon start per window).
- Related ADRs: 0021 · 0025 · 0026 · 0029 · 0229 · 0283 · 0299 · 0302 · 0350.

## Documents
- `prd.md` — draft, awaiting user approval.
- `trd.md` — draft 0.3, revised after re-review round 2; awaiting re-review.
