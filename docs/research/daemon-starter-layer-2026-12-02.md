# Which layer starts the daemon — UI code or the native host (light survey)

- Status: light · 2026-12-02 · 1 collector (worker-scout) · main grounding spot-checks (Ollama app.go / start_windows.go, tmux client.c — supported). No cross-family review (light). Feeds S53 (`docs/process/S53-tray-only-launch/prd.md` R2).
- Starting point: ADR-0021 already settled *when* (on-demand ensure, no auto-restart; tmux · wezterm · emacs · gpg-agent · LSP) and ADR-0025 *that* the client ensures at boot. This survey only asks *which layer inside the client* does it.

## Findings
1. **The native host starts the server; UI/renderer code never does** (certain for tmux, zellij, Ollama, Syncthing Tray). Ollama — the closest shape to ours (Go host + WebView2 UI + separate server) — starts the server from the host (`app/cmd/app/app.go:250-254`), not from the web UI.
2. **The server starts regardless of whether a window is shown.** Ollama starts it before the hidden/visible branch is read (`app.go:356`) (certain). Syncthing Tray's optional launcher autostarts syncthing before creating the tray icons (`tray/application/main.cpp:170`, when enabled) (certain). Docker Desktop: likely the same (search snippets, original not checked).
3. **Several starters are normal; duplicates are prevented at the server side.** Ollama's CLI does not start the server itself — it launches the app with `--hide` (`cmd/start_windows.go:50`), and the app starts the server. tmux takes a `<socket>.lock` flock and retries the connect (`client.c:78-164`). Ollama uses a pid file plus a port-bind failure (`server.go:113-220`). zellij checks the session name.
4. **Contrast with ADR-0021:** Ollama's host supervises and auto-restarts its server (`server.go:192-226`). Our no-auto-restart rule (ADR-0021) is a choice, not the only practice.

## Implication for S53 (main's inference)
- Moving the boot ensure from the React UI into the Rust shell matches every checked precedent; keeping it in the UI is what blocks a tray-only mode.
- Multiple starters (shell boot, UI, tray "start daemon") converge on one daemon as long as the daemon's singleton guard holds.

## Gaps
Docker Desktop engine starter; wezterm duplicate-server guard; concurrent zellij clients — not found.
