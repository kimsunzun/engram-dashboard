# PRD — Tray-only launch without loading the UI (S53)

- Status: draft 0.4 · 2026-12-03 · direction approved by the user (one daemon + one client + one tray per data folder; tray-only via `--hidden`).

## 1. What · why
Today a `--hidden` launch (login autostart) still builds the main window, the restored pop-out windows and the prewarmed spare window, and only hides them (`src-tauri/src/lib.rs` boot setup, `state/placement.rs`). The user only sees a tray icon, but the whole UI (WebView2 processes, React app, layout restore) is loaded and stays resident. The user wants a tray-only state whose purpose is managing the daemon, without paying for the UI until they open it.

User decisions:
- 2026-12-02: keep one process (no separate tray process). A tray-only launch shows the icon and runs the daemon; opening the UI from there follows the existing rules unchanged.
- 2026-12-03: topology stays one daemon + one client + one tray per data folder (1:1). A central tray managing several daemons is not pursued (T-81 stays open).

## 2. Scope / non-goals
Scope:
- `--hidden` boot creates no WebView window.
- The shell itself ensures and connects the daemon in that boot (today only a window's frontend does — `src/App.tsx` `bootstrapDaemonIfNeeded`).
- Opening the UI when no window exists builds it on demand.
- The app keeps running with zero windows.
- A user-startable tray-only entry.

Non-goals:
- Splitting the tray into its own process (T-81 stays open).
- Changing what X does once the UI exists (ADR-0229 / 0302: X hides all windows).
- Freeing the UI again after it was opened (hide stays hide).
- Changing per-window boot daemon start for normal launches (T-85 / ADR-0350 decision 5) beyond what tray-only needs.

## 3. Requirements
- R1. A `--hidden` boot creates no WebView window: not main, not restored pop-outs, not the spare.
- R2. (basis: `docs/research/daemon-starter-layer-2026-12-02.md`) In that boot the tray appears, the daemon is ensured (started if not running), and the shell connects to it so shell-side bus commands (window.*, settings.*, …) and the tray's daemon status work without a window.
- R3. Opening the UI when no window exists — tray click / tray "show UI", launching the app again without `--hidden` (single instance), and the LLM's show-UI command — builds main and the saved pop-outs exactly as a normal launch would, then shows them. The spare prewarm starts after the windows are built, as in a normal boot (it does not wait for their first paint).
- R4. The app keeps running with zero windows. It exits only through an explicit quit (tray "quit", the quit command).
- R5. Once windows exist, current behavior is unchanged (X hides all windows to the tray, show/hide order, first-paint rules).
- R6. A user can start the tray-only mode directly, not only through login autostart (mechanism = decision D1).
- R7. Launching the tray-only entry while the app already runs does nothing (does not hide an open UI).
- R8. The show-UI path stays reachable by the LLM through the existing command surface (no second surface).
- R9. The LLM `daemon.stop` works with no webview: its registration moves from the frontend registry (`src/commands/connectionCommands.ts`) to the shell side of the bus; it keeps calling the shell's one stop path (`daemon_client::shutdown`). Its reply shape does not change.
- R10. Tray menu (user decision 2026-12-03): add an "open the UI" item at the top (same action as the left click); replace the two daemon items with one item whose label follows the daemon state — "Stop daemon" when running, "Start daemon" when not, disabled while starting/stopping. Autostart toggle and quit stay. Labels in both languages (English is the default UI language).

## 4. Acceptance criteria
- AC1. After a `--hidden` boot, the process tree has no `msedgewebview2.exe` under the app process; the tray icon is present.
- AC2. After a `--hidden` boot with no daemon running, the daemon is running and `engram` CLI / MCP shell commands (e.g. a window or settings query) answer without opening the UI.
- AC3. From a `--hidden` boot, a tray click shows main plus the pop-outs saved in the layout, at their saved places; first paint behaves as in a normal launch.
- AC4. From a `--hidden` boot, launching the app normally shows the UI (same result as AC3) and does not start a second process.
- AC5. With no window ever opened, the app stays alive until an explicit quit; after the UI was opened, X hides it and the app stays alive.
- AC6. Memory: the app's total working set (app process + its WebView2 children) after a `--hidden` boot is measured before and after the change and both numbers are reported.
- AC7. Starting the tray-only entry (D1) while the UI is open leaves the UI as it is.
- AC8. After a `--hidden` boot, the LLM `daemon.stop` (through `engram` CLI / MCP) stops the daemon without opening the UI.
- AC9. The tray menu has 「Open Engram」 at the top (same result as a left click); one daemon item reads 「Stop daemon」 while the daemon runs and 「Start daemon」 while it does not, is disabled while a start or stop is in progress (including a hidden-boot start and an LLM `daemon.stop`), and keeps the right state after a `ui.language` change (en · ko); the autostart toggle and quit remain.

## 5. Open decisions
- D1 (user — decided 2026-12-03: (a) `engram-tray.exe`). How the user starts tray-only mode. The release is a portable folder with no installer and no shortcut creation (ADR-0100).
  - (a) **(recommended)** A second small launcher in the folder, e.g. `engram-tray.exe`, that starts the app with `--hidden`. Visible next to the main exe, moves with the folder. Cost: one more binary target to build and ship.
  - (b) The app creates Start-menu shortcuts on first run ("Engram", "Engram (tray only)"). Ollama creates its login shortcut on first run the same way. Cost: shortcuts outlive a deleted portable folder; a shortcut-writing path to maintain.
  - (c) No separate entry: tray-only only through login autostart. Cost: does not meet R6.
- Main defaults (reported, not asked):
  - The first UI open after a tray-only boot restores the saved pop-outs too (same as a normal launch — R3).
  - Zero windows never quits the app (R4).
  - Tray-only boot always ensures the daemon (it is the point of the mode); a user-stopped daemon stays stopped only within one session (as today).
  - Relaunch with `--hidden` while running = no-op (R7).

## 6. Risks
- Boot daemon ensure moves partly into the shell; it overlaps T-85 / ADR-0350 decision 5 (main-only boot start, not landed). Two starters (shell + a window) must not race into two daemons (the singleton lock should hold — to confirm).
- Restore code assumes it runs once at boot with no windows (`restore_windows`, `open_restored_popouts`); the crash-restore handler is wired after it on purpose. Running it later needs a new ordering.
- Main-window creation failure currently ends the app (ADR-0283); at runtime it needs its own policy.
- Building windows from a tray or single-instance handler: main-thread constraints, not measured.
- Tauri quits when the last window is destroyed unless `ExitRequested` is prevented — any path that destroys a window (an LLM-created pop-out) could end a tray-only app today.
- The `lib.rs` comment above `let hidden` (citing ADR-0029) says a boot launch keeps "only the tray resident, without a window"; the code does not do that today. ADR-0029 itself has no such sentence (TRD F9); the comment is re-anchored to the new ADR.
