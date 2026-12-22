# Tray process topology — how other desktop apps place the tray icon (survey)

- Status: medium · 2026-12-02 · 3 collectors (Claude: 1× worker-scout-sonnet, 2× worker-scout) + main grounding spot-checks + 1 cross-family review (GPT via codex exec, effort high, verdict **fail** on the first draft → findings applied below; counter-examples re-checked by main against source). No decision yet — input for revisiting ADR-0026 (ADR-0023 → 0026 history).
- Confidence legend: certain (source read, cross-checked) / likely (single source or inferred from exe names) / uncertain. The "Implications" section is main's inference, one level lower.

## Bottom line
1. **Mainstream = pattern A: the tray lives in the GUI host process; the engine is a separate process.** Source-read: Rancher Desktop and Podman Desktop (Electron main process), current Ollama on Windows ("ollama app.exe" = Win32 tray + WebView2 window, child "ollama.exe serve"), SyncTrayzor (WPF tray + CefSharp window, child syncthing.exe). Likely: Docker Desktop, Tailscale Windows (tailscale-ipn.exe GUI holds the tray, tailscaled service), Discord/Slack (Electron main), Steam (steam.exe holds the tray; a Wine process trace puts top-level windows in steamwebhelper — native Windows ownership not checked). Our current topology (Tauri app = tray + windows, detached daemon) is this pattern.
2. **Pattern B — tray-only process with no rich GUI** exists: Ollama v0.5.0 (tray-only "ollama app.exe" spawning the server), Tailscale's Linux "tailscale systray" (LocalAPI client, reconnect every 3 s). When Ollama gained a window it went into the tray's process (A), not a third process (certain; authors' reason unknown).
3. **Pattern C — the tray process is separate from a rich GUI process does exist** (the first draft said "none found"; refuted by the reviewer, re-checked by main):
   - **Windhawk (Windows, certain):** the engine runs as a Windows service which spawns `windhawk.exe -tray-only` into every user session (service.cpp:262-263, 422-423 at v1.7.3). That native ATL process owns the tray (main_window.cpp:234-235) and launches the rich UI — a bundled VSCodium (Electron) — as a separate process on demand (ui_control.cpp:162-173). Shape = ADR-0023 (native tray + on-demand web GUI + engine).
   - **Microsoft PowerToys (Windows, certain):** `PowerToys.exe` (runner) owns the tray *and* hosts the modules; the Settings/dashboard UI is a separate WinUI 3 process, and the runner tells it `{"ShowYourself":"Dashboard"}` over a two-way named pipe (doc/devdocs/core/runner.md). Tray = engine host, GUI separate on demand.
   - **KDE Connect (Linux; Windows builds likely the same, not checked):** `kdeconnectd` daemon, `kdeconnect-indicator` tray (KStatusNotifierItem, talks to the daemon over D-Bus — indicator/main.cpp), `kdeconnect-app` GUI as a separate target (likely).
   - Common trait of all three: the resident part (tray) is light native code, and the heavy GUI is **launched on demand and not kept resident**. Prevalence vs pattern A: not measured.
4. **The headless engine binaries examined have no tray** (tailscaled, ollama serve, syncthing — certain). Exceptions: Syncthing Tray can embed the engine in its UI process (its README discourages this because the UI may become "slow/unresponsive" — certain), and PowerToys' runner is both tray and module host.
5. **Web-UI process crashes do not kill the host process in pattern A, but tray *usability* after them is not established.** WebView2: renderer exit → error page; browser-process exit → controls closed and must be recreated by the host (Microsoft docs, certain). Electron delivers `render-process-gone`/`unresponsive` to main (certain). But no source tests tray actions afterwards: in the Steam report the tray was present yet ordinary interaction only produced a "Steamwebhelper is not responding" dialog (likely). Anything that blocks the host's main thread freezes the tray — in Tauri the tray is built and serviced on the main thread (tauri-2.11.3/src/tray/mod.rs ~357-369, certain).

## Per-app evidence
| App | Pattern | Tray owner | GUI process | Engine / transport | Evidence | Confidence |
|---|---|---|---|---|---|---|
| Rancher Desktop | A | Electron main | renderers | VM managed from main, in-process | main/tray.ts L32, background.ts L176-179 | certain |
| Podman Desktop | A | Electron main | renderers | external podman | packages/main/src/main.ts L170-176; Windows close→hide default (mainWindow.ts L197-217) | certain |
| Docker Desktop (Win) | A | Docker Desktop.exe (Electron) | same | com.docker.backend; com.docker.service via //./pipe/dockerBackendV2 | third-party + docs.docker.com permissions page | likely |
| Ollama (current, Win) | A | "ollama app.exe" | same (WebView2) | child "ollama.exe serve", restart after 1 s; HTTP | app/cmd/app/app_windows.go:168; app/server/server.go:25,178,212 | certain |
| SyncTrayzor | A | SyncTrayzor.exe (WPF) | same (CefSharp) | child syncthing.exe supervised; REST | SyncthingProcessRunner.cs:59,74-76 | certain |
| Syncthing Tray | A (or external browser window) | Qt process | same, or Chromium app-mode | external syncthing (in-process mode discouraged); REST | README ~108-117, ~387-407 | certain |
| Tailscale (Win) | A | tailscale-ipn.exe (closed) | same | tailscaled service; LocalAPI over protected named pipe | version/exename.go:20, paths/paths.go:24-28, KB 1088 | likely |
| Steam | A? | steam.exe | steamwebhelper (CEF) | — | Steam Client Beta thread; Wine trace (typester/sake docs/runtime.md) | likely / uncertain |
| Discord / Slack | A | Electron main | renderers | — | Electron Tray = "Process: Main" | likely |
| JetBrains Toolbox | A? | parent | jetbrains-toolbox-cef.exe | — | issue reports | uncertain |
| Ollama v0.5.0 (Win) | B | tray-only "ollama app.exe" | none | child server; HTTP | v0.5.0 app/lifecycle/lifecycle.go | certain |
| Tailscale Linux systray | B | "tailscale systray" | none (browser) | tailscaled; LocalAPI unix socket | client/systray/systray.go:525-538 | certain |
| **Windhawk** | **C** | `windhawk.exe -tray-only` (native) | VSCodium, on demand | Windows service spawns the tray per session | service.cpp:262,422; main_window.cpp:234; ui_control.cpp:162 (v1.7.3) | certain |
| **PowerToys** | **C** | PowerToys.exe runner (also module host) | PowerToys Settings (WinUI 3), on demand | modules in runner; named pipe JSON to Settings | doc/devdocs/core/runner.md | certain |
| **KDE Connect** | **C** | kdeconnect-indicator | kdeconnect-app | kdeconnectd; D-Bus | indicator/main.cpp; app/daemon CMakeLists | likely |

## Failure-behavior notes
- Tailscale Windows: with no GUI/CLI client connected and Unattended Mode off, tailscaled disconnects (ipn/ipnlocal/local.go:5263-5310) (certain) — the engine's behavior depends on whether a UI client is present.
- Ollama: no job object; an orphaned server is cleaned up at next start via a pid file (server.go:109-140) (certain for the cleanup code).
- Tauri/wry (our stack): wry 0.55.1 / tauri 2.11.3 register no WebView2 `ProcessFailed`/`BrowserProcessExited` handler (certain; checked by the collector and the reviewer). Third-party Tauri apps report a blank window with the process still running after a WebView2 crash (likely, issue titles). Upstream wry PR #1862 (per-webview failure handler) is open. Our ADR-0305 only withdrew using `ProcessFailed` to detect a new window's first-paint failure; it is not a decision about WebView2 recovery in general.
- Reviewer-cited, not checked by main: a WebView2 initialization stall inside a synchronous wait on the host UI thread (MicrosoftEdge/WebView2Feedback#5706) — a path that would freeze the tray in pattern A.

## Implications for us (main's inference — one level lower)
- Pattern A (ours) is the mainstream shape; pattern C is a real, shipped alternative, and Windhawk is nearly our old ADR-0023 shape. So "no precedent" (ADR-0026 rationale) no longer holds as stated; the remaining ADR-0026 reasons (window-control IPC, the tray outside the LLM control surface, the memory saving not mattering on a workstation) are unaffected by this survey.
- What pattern C buys, by failure mode:
  - host main-thread hang/crash in the Tauri app → a separate tray keeps working (needs its own actions — e.g. daemon stop/restart, relaunch GUI — implemented independently of the GUI);
  - WebView renderer/browser crash → the host survives already; the actual gap is the missing WebView2 recovery (blank window), which a split does not fix;
  - resident memory → a split lets the GUI be launched on demand (the ADR-0023 rationale; ADR-0026 accepted the cost).
- What it costs: an additional tray↔GUI window-control path (on top of the existing app↔daemon link), a separate bus client so tray actions stay on the LLM command surface, plus single-instance/autostart/updater re-wiring (ADR-0023 §Consequences).

## Fit table (main's inference)
| Option | LLM control surface | Additional IPC | Survives GUI-host hang/crash | Resident memory | Precedent |
|---|---|---|---|---|---|
| A — keep (current) | in-process, on the bus | none beyond app↔daemon | no | WebView2 resident while hidden | mainstream |
| C — native tray process + on-demand Tauri GUI | tray needs its own bus client | tray↔GUI window control | yes (if tray actions do not depend on the GUI) | only tray resident until opened | Windhawk, PowerToys, KDE Connect |
| Tray in daemon (PowerToys-like) | daemon already on the bus | daemon↔GUI window control | yes | daemon gains a GUI message loop | PowerToys (runner = module host); rejected in ADR-0023 (daemon is windowless) |

## Review findings (codex, GPT) and disposition
1. Omission — split-tray precedents (Windhawk, PowerToys, KDE Connect): **accepted**, main re-checked Windhawk and PowerToys in source/docs.
2. Ambiguous process boundary (external browser windows, Steam ownership): **accepted** — table adds GUI-process column; Steam lowered.
3. Tray-usability overclaim after web crashes: **accepted** — bottom line 5 rewritten.
4. Failure modes conflated: **accepted** — implications split by failure mode; WebView2 init stall kept as reviewer-cited, not checked.
5. Omitted memory tradeoff / IPC overstated: **accepted**.
6. "Engine never owns the tray" refuted (Syncthing Tray embedded mode): **accepted**, narrowed.
7. ADR-0305 scope misattributed: **accepted**.
- Reviewer claims about our own code (daemon start/stop already via spawn_blocking, src-tauri/src/tray/mod.rs:227; panic policy may exit the shell) — not re-checked here.

## Limits / gaps
- Closed-source GUIs (Docker, Tailscale Win, Steam, Discord, Slack, Toolbox): ownership inferred from exe names/forums.
- Prevalence of pattern C vs A not measured (sample ~15).
- Not checked: Dropbox/OneDrive (forum level only), password managers (1Password, Bitwarden), GPU/peripheral control software (NVIDIA app, Logitech G HUB), KDE Connect on Windows.
- No crash tests were run on our app.
