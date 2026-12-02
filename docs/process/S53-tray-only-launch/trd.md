# TRD — Tray-only launch without loading the UI (S53)

- Status: draft 0.2 · 2026-12-03 · canonical ADR: none yet — written after the PRD+TRD review (§13) · PRD: `prd.md` 0.4 (R1–R10 · AC1–AC9).

## 1. Scope and relation to the PRD

| PRD | Where |
|---|---|
| R1 no WebView window in a `--hidden` boot | §4 |
| R2 tray + daemon ensured + shell link up in that boot | §4 · §6 |
| R3 first UI open builds main + saved pop-outs like a launch; spare prewarm after the windows are built | §5 |
| R4 survive zero windows, exit only on explicit quit | §7 |
| R5 unchanged behavior once windows exist | §5-1 (phase `Built` = today's code path) · §5-2 (hide during a build) |
| R6 user-startable tray-only entry (D1 = `engram-tray.exe`) | §9 |
| R7 `--hidden` relaunch while running = no-op | §8 |
| R8 show-UI reachable by the LLM on the existing surface | §5-2 (`window.showAll` · invoke `show_main_ui`) |
| R9 `daemon.stop` on the shell side of the bus | §10 |
| R10 tray menu: Open item, one state-following daemon item | §9-1 · §6-1 |

Out of scope (PRD §2): splitting the tray process (T-81), freeing the UI again after it was opened, changing the per-window boot start of a normal launch (T-85 / ADR-0350 decision 5).

## 2. Facts this design rests on (read in code, 2026-12-03)

- F1. Boot setup builds main + every saved pop-out (`state::placement::restore_windows`), then the spare (`commands::spare::spawn_spare_build`), and a `--hidden` boot only hides them at the end of setup (`tray::actions::hide_main_ui`). The restore coordinator ports are attached after the restored pop-outs on purpose (`lib.rs` setup — `open_restored_popouts` is boot-only).
- F2. The shell never connects at boot (`TODO(T6/connect)` in `lib.rs` setup). Only a window's frontend starts and connects (`App.tsx` → `bootstrapDaemonIfNeeded` → `daemon_start` + `daemon_connect`), in every window (T-85).
- F3. tauri-runtime-wry 2.11.3: `RunEvent::ExitRequested { code: None }` is raised in exactly one place — a `Destroyed` window event that empties the runtime window table. `AppHandle::exit(c)` sends `Message::RequestExit(c)` → `ExitRequested { code: Some(c) }`. `ExitRequestApi::prevent_exit` is ignored only for `RESTART_EXIT_CODE` (tauri 2.11.3 `app.rs`). Starting with zero windows raises nothing. The shell never prevents exit today, and its `ExitRequested` arm marks the spare pool as exiting.
- F4. Every show path (tray left click, single-instance relaunch, bus `window.showAll`, invoke `show_main_ui`) ends in `tray::actions::show_main_ui`, which only iterates existing windows — with no window it does nothing.
- F5. `daemon.stop` (and `connection.status` · `connection.reconnect`) is registered in the frontend registry without `help`. `ViewCommandBridge::report` drops entries without `help.effect`, so these names are never advertised and a bus call for them is `UNKNOWN_COMMAND` even with the UI open. Today they are reachable only in-page (`window.__engramCmd` — cdp). R9 therefore puts `daemon.stop` on the bus for the first time.
- F6. A bus command reaches the shell through the daemon and its reply goes back through the same daemon (`send_command_outcome` on the connection it came on). The daemon's seat deadline is 7 s (`CommandDeliveries::DEFAULT_DEADLINE`); a `StopPlan::User` flight is bounded at 13 s and its outcome is known only once the daemon is gone. The `engram` CLI runs only inside daemon-spawned agents (`ENGRAM_TOKEN`), and a daemon stop ends those agents.
- F7. The tray 「Start daemon」 action = `discovery::ensure_daemon` (WMI spawn if absent) then `DaemonClient::ensure_in_background` (attach-only, retries in the background), on a `spawn_blocking` worker, then a tray icon refresh. It is not under the command path's `ensure_lock`; the daemon's folder lock (`daemon.json` held with a deny-write share — ADR-0134 · ADR-0135, `daemon/src/instance.rs`) keeps one daemon per data folder.
- F8. The boot band hold (`connection.rs` header) ends when main's boot start answers, when any handle connects, or after 60 s — a hidden boot with a shell connect ends it by "any handle connects".
- F9. ADR-0029 contains no sentence saying a `--hidden` boot keeps only the tray. That sentence is the `lib.rs` comment above `let hidden`, which cites ADR-0029. After this change the comment becomes true; it is re-anchored to the new ADR (§13).
- F10. `window.create` is plugged with `blocking_handler`, whose body runs during the first poll on the client runtime's async worker (`RuntimeSpawner`); `offloaded_handler` and `targeted_handler` run their bodies on the blocking pool (`layout/commands.rs` — the `offloaded_handler` doc). tokio names blocking-pool threads with the runtime's `thread_name`, so the client's async workers and its blocking threads are all named `engram-daemon-client`; a thread-name check cannot tell them apart. No other `blocking_handler` verb reaches `WindowHost::open` / `open_at` (`tab.create` only edits the model).
- F11. A main window the runtime could not create (missing WebView2 runtime) is still attached to Tauri's manager table: `build()` returns `Ok`, the runtime only logs the failure, and the entry is removed only on a runtime `Destroyed` that never comes (tauri 2.11.3 `manager/window.rs` `attach_window` · `app.rs` → `manager/mod.rs` `on_window_close`). A second build of `main` fails with `WindowLabelAlreadyExists`. In release builds tauri-runtime-wry shows its own "Could not find the WebView2 Runtime." dialog first (ADR-0283 Rationale).
- F12. The tray knows only liveness (`LivenessState`: last `alive` + a suppression window); no start or stop keeps an in-flight state. Each tray `MenuItem` has one fixed id, and `TrayItems::relabel(lang)` writes one fixed label per item. `quit_app` runs on the main thread and blocks up to the `StopPlan::Exit` bound (4 s) before `app.exit(0)`.

## 3. Module boundaries

| Module | Change |
|---|---|
| `src-tauri/src/ui_host.rs` (new) | `UiHost`: whether the WebView UI exists, and the one entry that builds it (`build_ui`). Pure phase/merge core + a thin Tauri shell (ADR-0012 seam for tests). |
| `src-tauri/src/lib.rs` | Setup split by boot mode (§4); the window-building block moves into `build_ui`; `run` callback exit policy (§7); single-instance callback (§8); invoke list loses `daemon_shutdown` (§10). |
| `state/placement.rs` | `restore_windows` takes the reveal mode instead of `boot_hidden`: pop-outs are held for first paint only when revealing (§5-3). `open_static` / `build_static` reused as they are. |
| `daemon_client/mod.rs` · `daemon_client/shutdown.rs` | The daemon operation in flight (`DaemonOp`, §6-1): the stopper publishes `Stopping` for a flight's life; a start guard publishes `Starting`. Boot band hold re-armed for a `Launch` build (§5-8). |
| `daemon_client/connection.rs` | Re-arming the boot band hold (§5-8). |
| `tray/actions.rs` · `tray/mod.rs` · `tray/core.rs` · `ui_text.rs` | `show_main_ui` asks `UiHost` first (§5-2); the start action is reachable from setup and holds the start guard (§6); `quit_app` waits for an in-flight start (§6-2); menu change and one render function (§9-1). |
| `commands/layout.rs` · `layout/commands.rs` | Pre-UI window-creating calls materialize the UI hidden first (§5-5); `window.create` re-plugged as `offloaded_handler` (§5-4); `daemon.stop` declared in the shell table with a stop port, async handler (§10). |
| `commands/state.rs` | invoke `restore_answer` waits for `Built` (§5-5). |
| `commands/discovery.rs` | `daemon_shutdown` invoke deleted (§10). |
| Frontend | `daemon.stop` registration, `shutdownDaemon`, the `connection.stopCmd` text (en · ko) and their tests deleted (§10). `bootstrapDaemonIfNeeded` unchanged. |
| `crates/engram-dashboard-tray-launch` (new crate) | bin `engram-tray`; std only, no workspace or Tauri dependency (§9). ★Adding a crate is reported to the user (CLAUDE.md).★ |
| `scripts/build-release.ps1` · `.github/workflows/ci.yml` · root `Cargo.toml` | ship `engram-tray.exe`; version gate; member count comment (§9). |

Untouched: daemon, protocol, agent, transport, command crates; wire formats; persisted formats.

## 4. Boot split (R1 · R2)

`hidden` = `--hidden` in argv (unchanged parse). The builder phase (plugins, managed state — ADR-0102) is identical in both modes; `UiHost` is managed there too, before any window, and receives the setup instances in setup (§5-1).

| Setup step | Normal boot | `--hidden` boot |
|---|---|---|
| spare paint gate · webview folder · saver · settings writes · theme control · liveness · output plane · view bridge · `DaemonClient` + command table | yes | yes (same order) |
| hand `UiHost` its build inputs (§5-1) | yes | yes |
| `build_ui(Reveal::Launch)` = ⑧ main · ⑨ pop-outs + theme push · titles · ⑩ resync · restore ports attach · spare build | yes, on the main thread inside setup; main failure → exit 1 (ADR-0283, unchanged) | **no** — `UiHost` stays `Absent` |
| mark every model window hidden in usage interest | no | yes (§5-6) |
| tray + liveness observer + `DaemonOp` subscriber (§9-1) | yes | yes |
| shell daemon start + attach | no (frontend does it, F2) | **yes** (§6) |
| final `hide_main_ui` | — | **deleted** (nothing to hide) |

Normal boot keeps today's order except that the spare build moves from after the tray into the tail of `build_ui` (it already runs on a worker, does not wait for first paint today, and the tray does not look at windows). R3's "spare after the windows are built" is that order.

## 5. UI presence and the one build entry (R3 · R5 · R8)

### 5-1. `UiHost` state
- Phases: `Absent` → `Building` → `Built`, or `Building` → `Failed` (§5-7). `Built` and `Failed` are terminal for the process (the UI is never freed — PRD non-goal), so every code path that runs today runs unchanged once `Built` (R5).
- Held with it: the pending intent while `Building` (the last of show / hide, §5-2), a completion signal waiters block on with a deadline, and an "exiting" flag (§5-9).
- Build inputs: `UiHost` captures, in setup, the same instances setup uses today — webview environment, layout state, theme control (one instance: a second would break the push-order lock in `EffectiveThemes`), router, daemon client, the restore coordinator and its ports. `build_ui` uses only these; nothing is re-created.
- Readers: `tray::actions::show_main_ui` and `hide_main_ui` (all show and hide paths), the bus window port (`OwnedWindowHost::open` / `open_at`), the bus `restore.answer` handler, invoke `restore_answer`, setup, the run callback (exiting flag). Per-window commands keep reading the OS window table as today.

### 5-2. Requests
| Request | From | `Absent` | `Building` | `Built` | `Failed` |
|---|---|---|---|---|---|
| `Show(TrayClick)` | tray left click · tray 「Open Engram」 · single-instance relaunch | start `build_ui(Reveal::Launch)` | pending intent = show | today's show path | restart box (§5-7) |
| `Show(NoSteal)` | bus `window.showAll` · invoke `show_main_ui` | start `build_ui(Reveal::Launch)` (focus = UD2) | pending intent = show | today's show path | reply `false`, log (no box — not a person's click) |
| `Hide` | main X · bus `window.hideAll` · invoke `hide_main_ui` | no-op | pending intent = hide | today's hide path | no-op |
| `Materialize` | pre-UI window-creating command (§5-5) | start `build_ui(Reveal::Hidden)`, wait | wait | return at once | `Err` at once, no box |

- Pending intent: the last request wins (show then hide = hide; hide then show = show). At completion `build_ui` applies it on the main thread through today's path. A `Launch` build with a pending show needs nothing (its first-paint gate shows the windows).
- Hide during a `Launch` build: the hide path runs at once on the windows that exist (today's path) and is recorded. Each window `build_ui` builds after that is built unheld (no first-paint hold), and at completion today's hide path runs once more over all windows, withdrawing any hold a window built before the hide still has. So no pop-out appears on its own after main X (ADR-0229).
- The show reply (`window.showAll` → main is foreground) is `false` while the build runs — a plain fact, as for a window waiting for first paint.

### 5-3. `build_ui(reveal)` — the one sequence
Order (today's setup ⑧ → spare, moved as one block): ⑧ main from the config declaration at the saved placement (`open_static` / `build_static`) → ⑨ saved pop-outs + one theme push (`open_restored_popouts` — still boot-only: it runs once per process, before any other window can exist) → OS titles (`sync_titles`) → ⑩ subscription resync → restore coordinator ports attached → `Built` published → pending intent applied → spare build.
- `Reveal::Launch`: main and pop-outs are held for first paint and shown by the first-paint gate, exactly like a visible boot today — unless a hide is pending (§5-2).
- `Reveal::Hidden`: main built hidden with `focused(false)` (today's `--hidden` main); pop-outs are **built unheld** instead of today's "hold, then withdraw with `hide_main_ui`" (the `lib.rs` setup comment tagged F13). The withdrawal only worked because setup ran on the main thread ahead of any first-paint show; from a worker it would race the first-paint notice. This also removes ADR-0283 known limit ③ (a hidden-boot pop-out flashing and taking the foreground for ~0.3 s).
- The restore ports stay attached after ⑨ (F1's ordering contract holds in both callers).
- Main failure: the caller decides — boot setup exits (ADR-0283); a runtime build applies §5-7.

### 5-4. Threads
- Boot (normal): `build_ui` runs inside setup on the main thread, as today.
- Runtime: `build_ui` runs on a `spawn_blocking` worker, the same way the spare is built (`commands::spare` — "building inside a synchronous IPC handler deadlocks on Windows"). Window builders and setters from that thread are posted to the main thread by Tauri. The tray handler, the single-instance callback (a main-thread window procedure answering a synchronous `SendMessageW` from the relaunching process) and main-thread jobs (`on_main_thread`) only post the request; they never build or wait.
- `Materialize` waiters: the contract is by handler kind, not by thread — only bodies plugged with `offloaded_handler` or `targeted_handler` (blocking pool) may call a port that can `Materialize`. `window.create` is re-plugged from `blocking_handler` to `offloaded_handler` (F10 — the only `blocking_handler` verb that reaches `WindowHost::open`). A test pins the handler kind of every verb that reaches `open` / `open_at`. No thread-name assertion (F10: it cannot tell an async worker from a blocking thread).
- [unverified — GUI] building the static main window from a worker thread at runtime. The spare and runtime pop-outs are built that way today; main differs only in being built from its config declaration.

### 5-5. Window-creating commands before the UI exists
Shell paths that create an OS window: the bus window port (`window.create`, a slot or tab moved or docked to a new window — `layout::apply` `create_window` · `move_slot` · `open_new_window`, all through `WindowHost::open` / `open_at`) and a restore accept (`RestoreWindows::open_hidden`). Before the UI exists they first run `Materialize` (= today's `--hidden` boot state: main + saved pop-outs hidden), then proceed unchanged.
- Why: a window opened before ⑨ would be opened again by ⑨ (its label is in the model), fail, and be removed from the model while its OS window stays (F1). Materializing first also keeps main in the window table for the rest of the process, so the last-window exit of F3 cannot be reached (§7).
- Rejected alternative: answer `CONFLICT` ("open the UI with `window.showAll` first") instead of materializing. It drops `Reveal::Hidden`, the wait and the waiter contract, at the cost of one extra LLM call and a verb that fails in one mode only. Kept materializing because the same command then behaves the same in both modes (CLAUDE.md 「LLM-우선 제어」) and `Reveal::Hidden` is today's hidden boot moved, not new behavior.
- Deadline per caller: the caller passes the time it may wait = daemon seat deadline (7 s) − hop margin (`VIEW_HOP_MARGIN`) − its own work after `Materialize` (`window.create`: one window build; `restore.answer` accept: the writer wait of up to 2 s plus its window builds). Past it the port returns `Err` ("the UI is still being built — retry") before the command changes anything; the build continues. A committed change never misses the seat deadline because of the wait.
- `restore.answer` with `accept = true` from the bus materializes first (the ports are attached inside `build_ui`); `accept = false` needs no window.
- invoke `restore_answer` (main's modal): main's webview can run while the worker is still in ⑨/⑩, before the ports are attached, where an accept answers `INTERNAL`. The invoke (async, offloaded) therefore waits for `Built` with the same bound before answering; past it, today's `INTERNAL` answer (copy kept, can answer again).
- Per-label window-state actions (`window.show` · `window.raise` · `window.maximize` …) before the UI exists keep today's "no OS window" answers; the LLM opens the UI with `window.showAll` first.

### 5-6. Usage interest and output routing
- Model windows with no OS window count as visible (`daemon_client/usage_interest.rs` header), which would keep the daemon usage subscription on in tray-only mode. The hidden boot marks every model window hidden (`usage_window_visibility(label, false)`, before the link comes up). A `Launch` build marks the model windows visible before building (show order: interest first, OS after — `for_each_ui_window`); if the build fails, it puts the hidden marks back. A `Hidden` build leaves the marks; a later show clears them through today's show path.
- Output routing (note, no change): in tray-only mode an LLM layout command still runs the subscription resync on each model change, so the router subscribes agent output for model windows that have no channel yet; the frames are dropped at the shell (no channel). Harmless traffic, bounded by the agents shown in model windows; it ends when the UI exists (H2).

### 5-7. Runtime build failure (main could not be created) — UD3 revised
ADR-0283 (exit 1) stays for a normal boot. "Return to `Absent` and retry on the next open" cannot work: a main the runtime did not create stays in Tauri's window table (F11), so every retry fails with `WindowLabelAlreadyExists` and the dead `main` entry is iterated by the show and hide paths. Provisional design (awaiting the user — §16 UD3):
- The runtime build enters `Failed`, terminal for the process. The tray and daemon management keep working (Start / Stop, autostart, Quit); the daemon link stays up.
- First failure: when the cause is the missing WebView2 runtime (`webview_version()` fails — the case where tauri-runtime-wry already showed its own dialog in a release build), the shell adds no box; for any other cause the shell shows one native box saying the UI could not open and to restart Engram (debug builds, which get no Tauri dialog, also get the shell box).
- Later person-initiated opens (`TrayClick` row): one shell box per open — "The Engram window could not be opened in this session. Restart Engram." (en · ko) — at most one box on screen at a time (a click while a box is open does nothing more). Per open, not once per process: a click with no visible answer is the frozen app ADR-0283 decision 5 rejected, and the box is cheap. LLM paths (`Show(NoSteal)`, `Materialize`) get no box; they answer at once (`false` / `Err` with the same sentence).
- Dead entry: show and hide paths skip `main` in `Failed` (they iterate an empty set).
- Relation to ADR-0283 decision 5: that decision rejected "continue with the tray alone" because a windowless process holding the locks looks frozen and relaunching does nothing. Here the tray is visible and still manages the daemon, and every person's open gets an answer naming the remedy (restart), so the process is not frozen; ending the app would also drop the daemon management the mode exists for. The new ADR cites the rejected alternative.
- Waiters get `Err` at once. Pop-out failures keep today's rule (removed from the model, logged). Usage marks are restored (§5-6).

### 5-8. Daemon start and the band on the first UI open
- Main's frontend still runs `bootstrapDaemonIfNeeded` when the UI is first built (R3 "exactly as a normal launch"; ADR-0025). If the daemon is running, `daemon_start` attaches and `daemon_connect` answers at once. If the user stopped it from the tray in this session, the first open starts it again (UD4).
- Band hold: the boot hold ends 60 s after the client is constructed (`BOOT_START_CAP`), so a UI opened hours later with no daemon link would show band ① until main's boot start answers, which a normal launch does not. A `Launch` build therefore re-arms the hold when the link is not connected at build start, with the boot bounds (until main's boot start answers, any handle connects, or the cap measured from the re-arm). With the link connected nothing changes.

### 5-9. Exit while building
`UiHost` sets its exiting flag on `ExitRequested { code: Some(_) }` (the same place as the spare marker, §7). From then on it starts no build, shows no §5-7 box and changes no model; a build already running stops before its next step. A relaunch's `WM_COPYDATA` arriving during `quit_app`'s bounded stop (main thread blocked up to 4 s) is handled after it, sees the flag set once `app.exit(0)` is requested, and does nothing. Window calls of a running build may block until the process ends; they are not retried.

## 6. Shell boot daemon start (R2)
- Where: the `TODO(T6/connect)` site in setup, after the tray and the observer (the action refreshes the tray icon when it ends), only when `hidden`.
- What: the tray start action itself (F7), holding the start guard of §6-1 — `ensure_daemon` + `ensure_in_background` on a `spawn_blocking` worker. No new starter, no new spawn rule: a boot connection is one of ADR-0021 decision 1's explicit spawn points. The command table is installed before it, so the first `LinkUp` registers the shell commands (`window.*` · `settings.*` · `restore.*` · `daemon.stop`).
- Hidden boot only (not every boot): a normal boot already has main's boot start, which the band hold watches (`BootStartWatch`); a second starter there would race it outside `ensure_lock` (a debug daemon flashes a console per losing spawn) and touches T-85 / ADR-0350 decision 5, which the PRD keeps out of scope.
- Duplicate-start safety: a hidden-boot start racing a fast first open (main's `daemon_start`) can WMI-spawn twice; the folder lock keeps one daemon and the loser exits (ADR-0134 · ADR-0135 — same accepted gap as tray Start vs boot start, `commands/discovery.rs` `ensure_lock` comment). The link attaches to the winner through `daemon.json`.
- Failure: logged; the link keeps retrying in the background; the tray icon shows the daemon down; no band (no window). No auto-restart (ADR-0021). The reason is not shown to the user until the UI is opened (hold H3).
- The `lib.rs` comment "App-startup connect is deferred to T6/connect" and the TODO are rewritten: normal boot = the frontend starts; hidden boot = the shell starts.


### 6-1. The daemon operation in flight (R10 source)
- `DaemonOp` = `Idle | Starting | Stopping`, one `watch` held by `DaemonClient` (the shell's one daemon authority; no Tauri, so it stays testable on the in-memory link).
- `Stopping`: set by the stopper for the life of a flight, whatever its origin — tray Stop, bus `daemon.stop` (§10), quit's `Exit` stop. Joiners do not change it.
- `Starting`: set by a guard the shell start action takes around `ensure_daemon` — tray Start and the §6 hidden-boot start (the same action). Released when `ensure_daemon` returns (daemon published or failed); the background attach after it is not "starting".
- Not counted: a window's `daemon_start` (main's boot start, the band's 「Reconnect」) — it is the frontend's start, bounded by its own search, and a tray click during it is safe (an ensure attaches, a stop joins nothing and runs its own flight).
- If both would apply (a start racing a stop), `Stopping` wins for display; the operations themselves are already safe together (flights join; a start after a stop is attach or spawn by `daemon.json`).

### 6-2. Quit during an in-flight start
`quit_app` takes the `Exit` flight's start instant at the click, then waits while `DaemonOp` is `Starting`, then runs the `Exit` stop. The wait eats the flight's time and never extends it (the rule `stop_daemon_blocking` already states for a slow spawn), so quit stays within today's 4 s bound. If the start publishes `daemon.json` inside the bound, the stop finds and stops it — a daemon spawned by this boot is not orphaned. If the bound runs out first, the stop runs with what is left (possibly `no_target`) and the app exits; the residual (a daemon publishing after the app exited) is logged as `timeout`/`no_target` like today's exit.

## 7. Zero-window survival (R4)
- `ExitRequested { code: None }` (last window destroyed — F3) → `prevent_exit`, always, in both boot modes. Only `code: Some(_)` (`app.exit` — tray Quit / `quit_app` · boot main failure) proceeds.
- The spare "app exiting" marker and `UiHost`'s exiting flag (§5-9) move to `ExitRequested { code: Some(_) }` and `Exit` — a prevented request is not an exit and the pool must keep rebuilding. This is the move the `run` callback comment already prescribes "if a blocking path appears".
- With §5-5, main exists whenever any window exists, so the `None` request is a defense line, not a normal path. Once main exists it is never destroyed (X = hide — ADR-0229 · ADR-0302).
- `RunEvent::Exit` (saver `Final`, run lock, exit code 1 after a boot main failure) is unchanged.

## 8. Single-instance callback (R7 · AC4 · AC7)
argv contains the exact token `--hidden` → no-op (one log line). Otherwise → `Show(TrayClick)` (a person's launch — today's branch). A relaunch with `--hidden` therefore never hides an open UI nor opens a closed one.

## 9. `engram-tray.exe` (R6 · D1)
- Place: new crate `crates/engram-dashboard-tray-launch`, bin target `engram-tray`. A bin in `src-tauri` would share that package's `tauri-build` manifest/resource step and Tauri dependency graph; a separate crate links std only.
- Behavior: resolve the sibling `engram-dashboard` + `std::env::consts::EXE_SUFFIX` next to `current_exe()` (the ADR-0100 co-location invariant), spawn it with `--hidden`, do not wait, exit 0. If the app already runs, the single-instance gate makes that launch a no-op (§8).
- No console window: `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`, the same attribute as `src-tauri/src/main.rs` (an attribute, not an OS branch in logic).
- Failure (sibling missing or spawn refused): exit code 1, no UI. std only — a message box would need a Windows API dependency.
- Release: `build-release.ps1` builds it with its own `cargo build --release -p engram-dashboard-tray-launch --bin engram-tray` (the script's one-package-per-call rule) and adds `engram-tray.exe` to `$ExpectedExes` (the co-location gate).
- Version: it is a shipped exe, so it joins the CI gate "product versions match the tag" (`.github/workflows/ci.yml`) with the same version policy as `engram-dashboard-cli`. Root `Cargo.toml` header "11 members" becomes 12. It is bin-only, so the messaging alternation gate needs no entry (ADR-0285).
- Autostart keeps registering `engram-dashboard.exe --hidden` (unchanged).

## 9-1. Tray menu (R10 — user decision 2026-12-03)
- Order: 「Open Engram」 · the daemon item · separator · autostart toggle · separator · quit.
- 「Open Engram」 (ko 「Engram 열기」) = `Show(TrayClick)`, the left-click action (§5-2).
- One daemon item replaces the 「Start daemon」 / 「Stop daemon」 pair. Precedent: Tailscale Linux systray shows one of Connect / Disconnect by state (`client/systray/systray.go`), Syncthing Tray flips one Start/Stop button.
- Item state = pure `(liveness, DaemonOp) → DaemonItem { action: Start | Stop, enabled }` in `tray/core.rs`: `Stopping` → Stop, disabled · `Starting` → Start, disabled · `Idle` + alive → Stop, enabled · `Idle` + dead or not yet probed → Start, enabled. Liveness = `LivenessState`'s last value (observer probe + the stop's immediate "down", ADR-0028).
- Label = pure `ui_text::tray_label(lang, item)` — "Stop daemon" / "Start daemon" (ko 「데몬 끄기」 / 「데몬 켜기」).
- One render function on the main thread, `TrayItems::render(lang, item)`, is the only writer of the daemon item's text and enabled state. It is called by the `ui.language` hook (with the current item) and by every item change (with the current language), so a language change can never reset the label to the other state's text.
- Item changes come from the `DaemonOp` watch (a subscriber posts a render when it changes) and from `publish_daemon_liveness` when the liveness value changes.
- One menu id (`daemon_toggle`). Click dispatch acts on the item last rendered — the action the user read: Start → the start action (§6), Stop → the tray stop (`StopPlan::User`). If `DaemonOp` is not `Idle` at click time (a stale click), the click is a no-op with a log line. A stale label is harmless either way: Stop with no daemon ends `no_target`; Start with a live daemon attaches. A fresh probe at click time is not used: it could turn a click on 「Stop daemon」 into a start.
- `MenuAction` gains `OpenUi` and `ToggleDaemon`; `StartDaemon` / `StopDaemon` leave the menu (their functions stay as the dispatch targets).
- LLM path: the same actions stay reachable — open = `window.showAll`, start = invoke `daemon_start`, stop = bus `daemon.stop` (ADR-0026 invariant 4); no new command.
- Stale text to fix (U7): `tray/core.rs` header and `build_tray` doc ("No menu item for UI show·hide"), ADR-0229 Context ("The tray menu has no 「UI 보이기·숨기기」 item").

## 10. `daemon.stop` on the shell side (R9)
- Registration: declared in the one shell declaration block (`layout/commands.rs` — "shell commands outside the layout also live here"), with a stop port on the ports struct; production = `DaemonClient::stop_daemon_with_reason(StopPlan::User, StopOrigin::Command)` (the one stop path, `daemon_client/shutdown.rs`). `CATALOG_VERSION` is bumped. Answer = `{ outcome, reason }` with the same words (`closed` · `killed` · `timeout` · `no_target`; snake_case reasons). Errors: none beyond the table's own.
- Handler kind: an async handler that awaits `stop_daemon_with_reason` on the client runtime (the kind `agent.spawnInto` uses). Not `offloaded_handler` + `stop_daemon_blocking`: that wrapper's debug assertion is a thread-name check that fires on the client runtime's blocking pool too (F10).
- `help`: tells the caller what to expect over the bus — the stop goes ahead, but the reply usually does not arrive: the daemon carrying it shuts down (it drains open seats and refuses — a cut or a refusal, not the outcome), and a caller inside one of that daemon's agents is ended with it. Read the result afterwards (`daemon_status` / the tray), do not retry on a cut.
- Removed: the frontend registration (`connectionCommands.ts` keeps `connection.status` · `connection.reconnect`), `shutdownDaemon` (`daemonControl.ts`), the `connection.stopCmd` text (en · ko), the invoke `daemon_shutdown` (its only caller was that registration — one surface, CLAUDE.md 「LLM-우선 제어」). The in-page cdp path `__engramCmd.run('daemon.stop')` goes away; the bus `daemon.stop` replaces it. `daemon.stop` becomes a reserved name for webview reports (`reserved_names` derives it from the shell declarations).
- `DaemonShutdownReply`: kept as the Rust answer type if the declaration macro can carry it; its ts-rs export is dropped once no TS file imports it (bindings gate).
- ★Reply delivery (UD1, default accepted)★: a bus caller reaches the shell through the daemon being stopped. The shell writes the reply after the flight ends, when that daemon is gone, so a bus caller gets a transport cut or the daemon's refusal/`TIMEOUT` instead of the outcome, and an agent caller is ended with the daemon. The stop itself happens (AC8 holds). The reply shape stays as fixed; it is observable only by in-process callers and tests.
- Tests that move: `connectionCommands.test.ts` `daemon.stop` cases → `tests/layout_commands.rs` (fake stop port: reply passthrough of each outcome/reason; no confirm); `daemonControl.test.ts` `shutdownDaemon` cases deleted; `commands/discovery.rs` reply-shape test moves with the type.

## 11. Data shapes
- Wire: the shell's command registration gains `daemon.stop` (catalog version bump). No protocol or persisted format change.
- In-memory: `UiHost` (phase · pending intent · completion signal · exiting flag · build inputs); `DaemonOp` watch; the last rendered `DaemonItem`. Not persisted.
- Process args: `--hidden` keeps its meaning; `engram-tray.exe` takes no arguments.

## 12. Concurrency summary
- Lock order: `UiHost` holds a leaf lock — no window call, log or other lock under it. `build_ui` takes the layout lock only inside existing functions (no OS call under it — `state/placement.rs` header). `WindowHost::open` / `open_at` are called with no layout lock held (`layout/apply.rs`), so a `Materialize` inside the port cannot deadlock on it.
- One build per process: the `Absent` → `Building` transition is the only start; concurrent show and hide requests merge into the pending intent (§5-2).
- Tray Quit during a build: §5-9.
- ⑨ still runs before any non-restored window exists (§5-5), so its boot-only contract holds.
- `DaemonOp` is written by the stopper and the start guard, read by the tray subscriber and `quit_app`; the menu render runs only on the main thread.

## 13. Docs
- New ADR after review (decisions later work leans on): hidden boot builds no window and the shell starts the daemon in that boot; on-demand UI build with one entry, the pending-intent and `Materialize` rules, the `Failed` phase; `ExitRequested { code: None }` prevented; single-instance `--hidden` = no-op; quit waits for an in-flight start; the tray menu (Open item, one daemon item from `DaemonOp`); `engram-tray.exe`; `daemon.stop` on the shell table. Split into two ADRs if review prefers (boot/UI/tray vs `daemon.stop`).
- Amended by it:
  - ADR-0025 (the shell is a second boot starter in a hidden boot) · ADR-0021 decision 5 surface (`daemon_shutdown` gone; bus `daemon.stop`).
  - ADR-0283 decision 2 sentence ("In a `--hidden` boot, main is created hidden") and decision 5 (a runtime build failure does not end the app — `Failed`, with the rejected alternative engaged, §5-7).
  - ADR-0229: the 2026-10-04 note (restored pop-outs hidden by the end-of-setup hide) and Context ("The tray menu has no 「UI 보이기·숨기기」 item").
  - ADR-0302 decision 5 exceptions: an LLM's first UI open takes the foreground like a launch (UD2 accepted); a show requested during a build is applied at completion.
  - ADR-0299 (the spare is built at the end of the first UI build in a hidden boot).
  - ADR-0100 (exe list gains `engram-tray.exe`).
  - ADR-0350 decision 3 (the LLM path no longer includes in-page `daemon.stop`) · ADR-0344 decision 7 (the stop is no longer reachable through `__engramCmd`; the bus `daemon.stop` replaces it) · ADR-0356 decision 4 and Consequences ("`daemon_shutdown` stays — it serves the LLM `daemon.stop`" no longer holds).
- ADR-0029: no wording fix needed in the ADR (F9). Fix the `lib.rs` comment that cites it.
- `src/commands/connectionCommands.ts` header (it cites ADR-0344 d7 · ADR-0345 d5 for keeping the three names off the bus) is rewritten for the two that stay.
- `docs/reference/architecture.md` 「Windows」: "the shell creates it at boot at the saved position" → "at boot, or at the first UI open after a `--hidden` boot (`ui_host`)". Crate dependency diagram: add `tray-launch ─▶ workspace deps 0`. Invariants: none.
- `CLAUDE.md` 「모듈」 gets the new crate (main writes it — Korean instruction file). qa binding 「모듈별 명령」 gets `cargo test -p engram-dashboard-tray-launch`.
- `docs/tracking.md` T-85: note that a first UI open after a tray-only boot runs main's boot start (§5-8).

## 14. Test plan
qa binding rows: Rust source (full regression) · frontend `src/**` (full regression + GUI) · Tauri command / IPC reply change — `daemon_shutdown` removed (full regression + GUI) · `src-tauri/src/daemon_client/shutdown.rs` (`DaemonOp` published by the stopper — full regression + shell real-daemon lane `stop_smoke`) · `.claude/skill-bindings/qa.md` edit (full regression). No claude · codex lane path is touched.

Automated (`cargo test -p engram-dashboard --test lib_unit` unless noted):
- `UiHost` core: request × phase table of §5-2 (four requests × five phases); pending intent last-wins (show→hide, hide→show); one build start under concurrent requests; pending show runs once.
- Hide during a `Launch` build: windows built after the hide are unheld; at completion the hide runs over all windows (seam host records holds and hides).
- Failure: `Failed` is terminal — a second `Show` / `Materialize` does not build again; `Materialize` answers `Err` at once; box decision (first failure with a missing runtime → no shell box; other cause → one box; later `TrayClick` → one box per open, none while one is open; `NoSteal` / `Materialize` → none); usage marks restored.
- Exiting flag: after `ExitRequested { Some }` no build starts and no box is shown.
- `build_ui` order through seams (extends the `open_boot_windows` tests): main → pop-outs → titles → resync → restore attach → `Built` → intent → spare; pop-outs held iff `Launch` and no hide pending; main failure stops before pop-outs.
- Boot plan per mode (§4 table as a pure function).
- Exit decision: `None` → prevent, no marker; `Some(0)` · `Some(1)` → proceed + markers.
- Single-instance argv decision.
- Materialize: a pre-UI `WindowHost::open` builds the UI first; caller deadline exceeded → `Err`, model unchanged (seam host); invoke `restore_answer` waits for `Built`.
- Handler kinds: every verb whose body reaches `WindowHost::open` / `open_at` is `offloaded_handler` or `targeted_handler` (`window.create` included).
- Band hold re-arm (`daemon_client_*` / `lib_unit` on the in-memory link): a `Launch` build with no link re-arms; with a link it does not.
- `DaemonOp`: the stopper shows `Stopping` for a flight's life (all origins), joiners do not change it; the start guard shows `Starting` and clears on success and failure.
- Quit: with `Starting` in flight, quit waits, then stops; total ≤ the `Exit` bound from the click (manual clock, seam client).
- Tray menu (pure, `tray/core.rs` · `ui_text.rs`): `(liveness, DaemonOp) → DaemonItem` table; labels exist and differ in en and ko; dispatch (`DaemonItem` × `DaemonOp` → start / stop / no-op); render keeps the item on a language change and the language on an item change; `MenuAction::ALL` and ids (`open_ui`, `daemon_toggle`, autostart, quit).
- `tests/layout_commands.rs`: `daemon.stop` declaration (help present, catalog, async kind), reply passthrough via a fake stop port, webview report of `daemon.stop` refused as reserved.
- Frontend: `connectionCommands.test.ts` keeps two commands; `daemonControl.test.ts` without `shutdownDaemon`.
- `cargo test -p engram-dashboard-tray-launch`: sibling path resolution, `--hidden` argument.
- Shell real-daemon lane: `stop_smoke`.

GUI (qa-verify, release build — daemon restart scenes are release-only; isolated data folder with a saved layout of main + 2 pop-outs):
| Scene | Checks |
|---|---|
| G1 hidden boot (AC1) | no `msedgewebview2.exe` in the app's descendant tree; app log shows tray built; daemon pid alive. |
| G2 shell link (AC2) | daemon log: the shell's registration on `LinkUp`; a shell command (`window.list`) answered from an agent's `engram` CLI. Channel = an agent left from a prior normal launch (agents outlive the app) — one claude turn (cost, qa announces); fallback evidence = the daemon log line. |
| G3 first open (AC3) | relaunch-equivalent and tray click: main + 2 pop-outs at saved places, first paint as a visible boot, spare built after. Tray click is a native click — [unknown] whether qa-verify can drive it; relaunch calls the same function and is the automated proxy. |
| G4 relaunch (AC4) | from G1, launch without `--hidden`: UI shows, one `engram-dashboard.exe`. |
| G5 survival (AC5) | G1 left 5 min: alive. After opening, main X: alive, windows hidden. Pre-UI `window.create` then close that pop-out: alive. |
| G6 memory (AC6) | below. |
| G7 tray entry (AC7) | UI open → run `engram-tray.exe`: window count and visibility unchanged. From nothing → `engram-tray.exe` = G1. |
| G8 stop (AC8) | G1 + `daemon.stop` from an agent's CLI: daemon gone, tray icon down, app alive, still no webview. |
| G9 regression | normal launch: first paint, restore modal after a crash copy, X hides all, tray click shows all. |
| G10 tray menu (AC9) | proxy = the app log line each render writes (`tray daemon item` · action · enabled · lang): G1 boot → Start disabled then Stop enabled; bus `daemon.stop` → Stop disabled then Start enabled; `settings.set ui.language ko` (from an agent) → Korean label of the same state. Native menu (Open item at the top, autostart and quit present, click behavior) = one manual check with a screenshot — the native popup is not cdp-clickable. |

AC6 memory method: release build, same data folder and saved layout for both runs. Launch per qa (`launch-detached.ps1`, take its `PID=`) with `--hidden`, idle 30 s, then sum `WorkingSetSize` over the app process and all its descendants (recursive `Win32_Process.ParentProcessId` walk from that PID — the WebView2 browser and its renderer/GPU children); the daemon is WMI-spawned and not a descendant, so it is excluded. Report app-only, WebView2-sum and total, median of 3 runs. Before = a build of the merge-base with master (`1c64af51`); after = the change. Also record the after-build total right after the first UI open (expected near the before number).

## 15. Implementation units
Each unit ends with its qa rows green. File overlap → sequential.
1. U1 — exit policy (§7) + single-instance argv (§8). `lib.rs` only, pure decisions + tests.
2. U2 — `UiHost` + `build_ui` extraction; normal boot calls it; behavior unchanged. `lib.rs` · `ui_host.rs` · `state/placement.rs`.
3. U3 — hidden boot (§4 · §5-6 · §6), show and hide paths through `UiHost` with the pending intent (§5-2), pop-out hold by reveal (§5-3), `Failed` (§5-7), exiting flag (§5-9), band hold re-arm (§5-8). `lib.rs` · `ui_host.rs` · `state/placement.rs` · `tray/actions.rs` · `tray/mod.rs` · `daemon_client/connection.rs` · `daemon_client/mod.rs`.
4. U4 — Materialize for pre-UI window-creating commands with per-caller deadlines; `window.create` re-plugged; invoke `restore_answer` waits (§5-4 · §5-5). `ui_host.rs` · `commands/layout.rs` · `layout/commands.rs` · `commands/state.rs`.
5. U5 — `DaemonOp` (§6-1), quit wait (§6-2), tray menu (§9-1). `daemon_client/mod.rs` · `daemon_client/shutdown.rs` · `tray/*` · `ui_text.rs` · `lib.rs`.
6. U6 — `daemon.stop` move (§10). `layout/commands.rs` · `commands/layout.rs` · `commands/discovery.rs` · `lib.rs` · frontend files · i18n · bindings.
7. U7 — `engram-tray` crate + release script + CI version gate + workspace member (§9). Files disjoint from U1–U6; may run in parallel.
8. U8 — ADR(s) and doc edits (§13, the stale texts of §9-1); comments anchored to the new ADR land with the code units.
Order: U1 → U2 → U3 → U4 → U5 → U6; U7 any time; GUI QA after U6 (+U7).

## 16. Decisions

### User decision needed
- UD1–UD4: defaults (a) accepted — the user raised no objection when told the defaults would be used (2026-12-03). UD3 is revised below and waits for the user again.
- UD1. `daemon.stop` over the bus cannot return its reply to a bus caller (F6 · §10): (a) **accepted** — keep R9 as fixed; the daemon stops, a CLI/MCP caller sees a cut or refusal and an agent caller is ended with the daemon · (b) answer "stopping" before the flight — reply shape changes (reopens R9) · (c) keep `daemon.stop` in-page only — AC8 dropped.
- UD2. An LLM's first UI open (`window.showAll` / invoke `show_main_ui` with no window): (a) **accepted** — the windows appear at first paint and take the foreground like a launch (R3 literal; an ADR-0302 exception, §13) · (b) no foreground steal — a non-activating first-paint show for main.
- UD3 — **revised, on hold**: (a) as written ("one box, stay in the tray, retry on the next open") is infeasible — a failed main stays in Tauri's window table, so a retry always fails (F11 · §5-7). Provisional default = `Failed` terminal for the process: tray and daemon management keep working; the first failure shows only Tauri's runtime dialog when it has shown one (else one shell box); every later open from a person shows one box "restart Engram"; LLM paths answer at once without a box · (b) end the app like the boot rule (ADR-0283) · (c) measure whether `destroy()` on the dead handle clears the entry, then retry (unverified, extra measurement). Awaiting the user.
- UD4. After 「Stop daemon」 in tray-only mode, the first UI open starts the daemon again (main's boot start, ADR-0025): (a) **accepted** — keep (same as opening the app; T-85 unchanged) · (b) skip main's boot start when the user stopped the daemon in this session.
- Hold H1 (provisional: current design). A show requested during a `Hidden` build (an LLM's `Materialize` in progress, then a tray click) runs today's show path on windows that were built unheld, so a window can appear for a moment before its content paints (ADR-0299 decision 3). Alternative: upgrade the build when the show merges — hold the windows not yet built and arm the built ones through the first-paint gate (`arm` keeps an early paint). Cost: a second hold path. Awaiting the user.
- Hold H2 (provisional: current design). In tray-only mode LLM layout commands still resubscribe agent output for model windows with no channel (§5-6 note). Alternative: skip the router resync until the UI exists. Cost: one more `UiHost` reader in the resync path. Awaiting the user.
- Hold H3 (provisional: current design). A hidden-boot daemon start that fails (e.g. an unwritable data folder — ADR-0134 decision 4 / ADR-0135 show the reason in the window) is only logged; the user sees a gray icon and no reason until the UI opens. Alternative: show the failure reason in the native refusal box once. Cost: a box at login when the folder is broken. Awaiting the user.

### Main decided (default)
- M1. Shell boot start only in a `--hidden` boot — no second starter beside main's in normal boot; T-85 untouched. Cost: two starters exist by mode.
- M2. That start = the tray start action as is (with the start guard) — no new path; not serialized with `ensure_lock` (folder lock keeps one daemon; debug console flash possible).
- M3. `UiHost` managed in the builder, captures setup's instances, read only by show/hide paths, the bus window port, `restore.answer` (bus and invoke) and the run callback.
- M4. One `build_ui` for boot and runtime (main thread vs worker) — one sequence; cost: the runtime-worker case of the static main is unmeasured.
- M5. Restore ports stay attached inside `build_ui` after ⑨; invoke `restore_answer` waits for `Built`.
- M6. Pre-UI window-creating commands materialize the UI hidden first (alternative `CONFLICT` rejected, §5-5) — same command behavior in both modes; cost: WebView memory once an LLM opens a window.
- M7. Hidden builds do not hold pop-outs (replaces hold + withdraw) — no first-paint race from a worker; removes ADR-0283 known limit ③.
- M8. Usage interest: hidden boot marks model windows hidden; `Launch` build marks them visible first and restores the marks on failure.
- M9. `ExitRequested { code: None }` always prevented; spare marker and `UiHost` exiting flag on `Some` + `Exit`. Cost: a future main destroy would leave a windowless app (tray still there).
- M10. Single-instance: `--hidden` = no-op, else `TrayClick` show.
- M11. Pending intent while building = last of show / hide wins; a hide also unholds later windows and re-hides at completion.
- M12. Runtime builds only on a worker; handlers only post. `Materialize` callers = `offloaded_handler` / `targeted_handler` bodies only (`window.create` re-plugged); no thread-name assertion.
- M13. `Materialize` deadline per caller (seat deadline − hop margin − the caller's own work); give up before changing anything.
- M14. A `Launch` build re-arms the boot band hold when the link is down — first open shows bands like a launch.
- M15. `DaemonOp` (`Idle | Starting | Stopping`) in `DaemonClient`: the stopper for every flight, a start guard for tray / hidden-boot starts; a window's `daemon_start` is not counted.
- M16. Daemon item click acts on the last rendered item, no-op while an operation runs; no fresh probe (it could turn a 「Stop」 click into a start).
- M17. One main-thread render of the daemon item from (language, item) — language and state changes cannot overwrite each other.
- M18. Quit waits for an in-flight start inside the `Exit` bound measured from the click; never longer than today.
- M19. `Failed` box: per person's open, at most one on screen; none for LLM paths.
- M20. `engram-tray` = separate std-only crate; sibling path; failure = exit code only; joins the CI version gate.
- M21. `daemon.stop` in the shell declaration block, async handler, help says the reply usually does not arrive; frontend registration, `shutdownDaemon`, `daemon_shutdown` invoke and its text removed — one surface.
- M22. Per-label window actions before the UI exists keep today's answers; only the show family builds.

## 17. Risks
- Building the static main from a worker at runtime is unmeasured (§5-4) — first GUI check in U3; fallback = post the build as one main-thread job from the top of the event loop.
- Tray click → first paint is several hundred ms later; whether Windows still lets that show take the foreground is unknown (GUI). Single-instance relaunch has the same gap today for a hidden UI.
- `Materialize` on a large saved layout can use up a caller's deadline (§5-5): the LLM gets "retry" while the UI finishes building; the retry succeeds.
- `daemon.stop` reply loss (UD1).
- Hidden-boot start vs a fast first open: two WMI spawns, one survives (§6).
- Quit with a start in flight longer than the `Exit` bound can still leave a daemon that publishes after the app exited (§6-2 residual).
- `prevent_exit` on `None` turns any future "destroy main" bug into a windowless resident app instead of an exit.
- The menu state follows liveness probed every 3 s; between a probe and an external daemon start or death the label can lag (a stale click is harmless, §9-1).
- The tray-launch crate adds a release artifact; the release gate (`$ExpectedExes`) catches a missing one.

## 18. Review record
- Pending.
