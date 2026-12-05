# PRD — Tray-only launch without loading the UI (S53)

- Status: draft 0.5.2 · 2026-12-03 · direction approved by the user (one daemon + one client + one tray per data folder; tray-only via `--hidden`) · user decisions of 2026-12-03 applied (daemon start belongs to the app process, the setting, the tray menu, quit vs a starting daemon, quit vs a daemon that does not stop) · no decision open · tracking: T-160.

## 1. What · why
Today a `--hidden` launch (login autostart) still builds the main window, the restored pop-out windows and the prewarmed spare window, and only hides them (`src-tauri/src/lib.rs` boot setup, `state/placement.rs`). The user only sees a tray icon, but the whole UI (WebView2 processes, React app, layout restore) is loaded and stays resident. The user wants a tray-only state whose purpose is managing the daemon, without paying for the UI until they open it.

Today the daemon is started by every window's frontend at boot (`src/App.tsx` `bootstrapDaemonIfNeeded`), so a tray-only launch would have no daemon, and opening a window restarts a daemon the user stopped (T-85). The user decided that the app process (the tray) owns daemon start and the UI only attaches.

User decisions:
- 2026-12-02: keep one process (no separate tray process). A tray-only launch shows the icon and runs the daemon; opening the UI from there follows the existing rules unchanged.
- 2026-12-03: topology stays one daemon + one client + one tray per data folder (1:1). A central tray managing several daemons is not pursued (T-81 stays open).
- 2026-12-03 (session 2): the app process starts the daemon at launch in every launch mode when a new setting is on (default on); the UI never starts it on its own; the tray menu of R10; quit handles a daemon that is still starting (R13); requests during the first UI build get no special handling (R5).

## 2. Scope / non-goals
Scope:
- `--hidden` boot creates no WebView window.
- The shell starts (setting on) or attaches to the daemon at app start in every launch mode; windows never start it on their own (closes T-85).
- Opening the UI when no window exists builds it on demand.
- The app keeps running with zero windows.
- A user-startable tray-only entry.
- The setting "Start daemon on launch" and the tray menu of R10.

Non-goals:
- Splitting the tray into its own process (T-81 stays open).
- Changing what X does once the UI exists (ADR-0229 / 0302: X hides all windows).
- Freeing the UI again after it was opened (hide stays hide).
- A settings screen (none exists — ADR-0372; §5).

## 3. Requirements
- R1. A `--hidden` boot creates no WebView window: not main, not restored pop-outs, not the spare.
- R2. (basis: `docs/research/daemon-starter-layer-2026-12-02.md`) At app process start, in every launch mode (normal launch, `--hidden`, the tray-only entry, sign-in autostart), the shell starts the daemon if the setting of R11 is on (attach if it runs, start it if not) and connects to it, so shell-side bus commands (window.*, settings.*, …) and the tray's daemon status work without a window. With the setting off the shell only attaches to a daemon that already runs.
- R3. Opening the UI when no window exists — tray click / tray 「Open main window」, launching the app again without `--hidden` (single instance), and the LLM's show-UI command — builds main and the saved pop-outs exactly as a normal launch would, then shows them. The spare prewarm starts after the windows are built, as in a normal boot (it does not wait for their first paint). Opening the UI does not start the daemon (R12).
- R4. The app keeps running with zero windows. It exits only through an explicit quit (tray quit, the quit command).
- R5. Once windows exist, current behavior is unchanged (X hides all windows to the tray, show/hide order, first-paint rules). A show or hide that arrives while the first UI build runs acts on the windows that exist at that moment; windows built later follow that build's normal reveal (known limit: a pop-out built after a hide may appear; the user hides again or clicks the icon).
- R6. A user can start the tray-only mode directly, not only through login autostart (mechanism = decision D1).
- R7. Launching the tray-only entry while the app already runs does nothing (does not hide an open UI).
- R8. The show-UI path stays reachable by the LLM through the existing command surface (no second surface).
- R9. The LLM `daemon.stop` works with no webview: its registration moves from the frontend registry (`src/commands/connectionCommands.ts`) to the shell side of the bus; it keeps calling the shell's one stop path (`daemon_client::shutdown`). Its reply shape does not change.
- R10. Tray menu (user decision 2026-12-03), in this order: 「Open main window」 (ko 「메인 창 열기」 — same action as the left click) · one daemon item that follows the daemon state: 「Start daemon」 (데몬 켜기) · 「Starting daemon…」 (데몬 켜는 중…, disabled) · 「Stop daemon」 (데몬 끄기) · 「Stopping daemon…」 (데몬 끄는 중…, disabled) · separator · check 「Start at sign-in」 (로그인 시 시작) · check 「Start daemon on launch」 (시작 시 데몬 켜기) · separator · 「Quit」 (종료). Labels follow `ui.language` (English is the default).
- R11. Setting "Start daemon on launch", default on: a tray check item (R10), a shell settings key reachable by the LLM through the existing settings commands (no new surface), en · ko text. Off = the tray comes up alone; the daemon starts only through the tray daemon item or an explicit start request (R12). A change takes effect at the next launch.
- R12. No UI path starts the daemon on its own: a window's boot, opening the UI (tray, relaunch, LLM window commands, a window an LLM command builds before the UI exists) only attach; with no daemon the UI shows its existing disconnected state. The explicit start requests that exist today — the band's 「Reconnect」, the LLM in-page `connection.reconnect` — stay and are carried out by the shell's one start.
- R13. Quit and a daemon that is still starting: from the moment quit begins no new daemon launch starts; a launch call still running is waited for (no fixed time cutoff); a daemon this app spawned that has not published yet is ended (identity-checked, and only when its record shows it has not published); a running daemon that has published is stopped gracefully, and killed (identity-checked) if it is still running at quit's bound or could not be reached (Windows; unix keeps today's "never kills" until a real-process test exists).

## 4. Acceptance criteria
- AC1. After a `--hidden` boot, the process tree has no `msedgewebview2.exe` under the app process; the tray icon is present.
- AC2. After a launch in any mode with the setting on and no daemon running, the daemon is running and `engram` CLI / MCP shell commands (e.g. a window or settings query) answer without opening the UI.
- AC3. From a `--hidden` boot, a tray click shows main plus the pop-outs saved in the layout, at their saved places; first paint behaves as in a normal launch.
- AC4. From a `--hidden` boot, launching the app normally shows the UI (same result as AC3) and does not start a second process.
- AC5. With no window ever opened, the app stays alive until an explicit quit; after the UI was opened, X hides it and the app stays alive.
- AC6. Memory: the app's total working set (app process + its WebView2 children) after a `--hidden` boot is measured before and after the change and both numbers are reported.
- AC7. Starting the tray-only entry (D1) while the UI is open leaves the UI as it is.
- AC8. After a `--hidden` boot, the LLM `daemon.stop` (through `engram` CLI / MCP) stops the daemon without opening the UI.
- AC9. The tray menu shows the items of R10 in that order; the daemon item reads 「Start daemon」 / 「Stop daemon」 by state and 「Starting daemon…」 / 「Stopping daemon…」 (disabled) while a start or stop runs (including the launch start and an LLM `daemon.stop`); after `settings.set ui.language ko` every item shows its Korean label in the same state; 「Open main window」 gives the same result as a left click.
- AC10. With `daemon.startOnLaunch` off, a `--hidden` launch with no daemon running leaves the daemon stopped (gray icon, 「Start daemon」) and a normal launch shows the disconnected band; clicking the tray check flips `settings.get daemon.startOnLaunch`, and `settings.set` from the LLM flips the check.
- AC11. After tray 「Stop daemon」, opening the UI (tray click, relaunch, `window.showAll`) — including the first open after a tray-only launch — does not start a daemon; the main window shows the disconnected band with 「Reconnect」.
- AC12. Quit right after a launch start (and a tray 「Start daemon」 clicked just before quit) leaves no daemon process this app started (the app log names the graceful stop or the identity-checked end); quit with a running daemon stops it, ending it at quit's bound if it does not stop (Windows).

## 5. Open decisions
- D1 (user — decided 2026-12-03: (a) `engram-tray.exe`). How the user starts tray-only mode. The release is a portable folder with no installer and no shortcut creation (ADR-0100).
  - (a) **(chosen)** A second small launcher in the folder, `engram-tray.exe`, that starts the app with `--hidden`. Visible next to the main exe, moves with the folder. Cost: one more binary target to build and ship.
  - (b) The app creates Start-menu shortcuts on first run ("Engram", "Engram (tray only)"). Ollama creates its login shortcut on first run the same way. Cost: shortcuts outlive a deleted portable folder; a shortcut-writing path to maintain.
  - (c) No separate entry: tray-only only through login autostart. Cost: does not meet R6.
- Decided 2026-12-03 (session 2) — recorded in the TRD §16 (S2-D1 … S2-D10): requests during the first build (R5), daemon start ownership (R2 · R12), the setting (R11), the tray menu (R10), the stop-end tray update, quit vs a starting daemon (R13), runtime UI build failure, the first failure caused by an LLM request, and the earlier holds.
- Decided (user, 2026-12-03, TRD §16 S2-D7): **quit vs a ready daemon that does not stop in time, or whose stop request cannot be delivered** — graceful within the quit bound (3 s + 1 s), then a kill with the same safety checks as 「Stop daemon」 (only the daemon identified at the start of the stop; never a newer daemon or one with no recorded start time); a quit that joins a stop already running kills that stop's daemon at quit's bound; unix keeps "never kills" until a real-process test shows what happens to agents. On Windows the agents end with the daemon either way; a kill skips only the daemon's orderly shutdown. Whether 3 s is enough with agents running is measured before release (TRD §14 G14; raise the bound if not — Ollama 5 s, SyncTrayzor 2 s, `docker stop` 10 s).
- Reported for confirmation (TRD §16 C1–C4): no settings screen exists, so the setting ships as a tray item + settings key only; the band 「Reconnect」 and the LLM `connection.reconnect` stay as explicit start requests; the ko labels of the two existing items change (「부팅 시 자동 시작」 → 「로그인 시 시작」, 「완전 종료」 → 「종료」, and the en quit label "Quit Engram" → "Quit" — user decision 2026-12-03); the "quit never kills" rule to amend lives in ADR-0350 decision 3.
- Main defaults (reported, not asked):
  - The first UI open after a tray-only boot restores the saved pop-outs too (same as a normal launch — R3).
  - Zero windows never quits the app (R4).
  - A daemon the user stopped stays stopped until an explicit start (tray item, 「Reconnect」, LLM) or the next app launch with the setting on.
  - Relaunch with `--hidden` while running = no-op (R7).

## 6. Risks
- Daemon start moves from the windows to the shell for every launch mode, so normal launches change too: a fault there shows as "no daemon" in every window. One starter per process removes the shell-vs-window double start.
- Restore code assumes it runs once at boot with no windows (`restore_windows`, `open_restored_popouts`); the crash-restore handler is wired after it on purpose. Running it later needs a new ordering.
- Main-window creation failure currently ends the app (ADR-0283); at runtime the app keeps the tray and tells the user to restart (TRD §5-7). Tauri's own missing-WebView2 dialog is modal and blocks the tray until closed (known limit).
- Building windows from a tray or single-instance handler: main-thread constraints, not measured.
- Tauri quits when the last window is destroyed unless `ExitRequested` is prevented — any path that destroys a window (an LLM-created pop-out) could end a tray-only app today.
- With the daemon stopped and no window open, the LLM has no path to start it (the bus lives in the daemon; cdp needs a window); only the tray item starts it.
- The `lib.rs` comment above `let hidden` (citing ADR-0029) says a boot launch keeps "only the tray resident, without a window"; the code does not do that today. ADR-0029 itself has no such sentence (TRD F9); the comment is re-anchored to the new ADR.
