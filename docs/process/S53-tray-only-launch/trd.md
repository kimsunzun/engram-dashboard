# TRD — Tray-only launch without loading the UI (S53)

- Status: draft 0.5.2 · 2026-12-03 · decision pending: S2-D7 only (§16) — conflicts found while applying the decisions are listed in §16 for confirmation · canonical ADR: none yet — written after the PRD+TRD review (§13) · PRD: `prd.md` 0.5.1 (R1–R13 · AC1–AC12) · tracking: T-160 · applies the user decisions of 2026-12-03 (S2-D1 … S2-D10, §16).

## 1. Scope and relation to the PRD

| PRD | Where |
|---|---|
| R1 no WebView window in a `--hidden` boot | §4 |
| R2 the shell starts the daemon at app start in every launch mode (setting on) and links to it | §4 · §6 |
| R3 first UI open builds main + saved pop-outs like a launch; spare prewarm after the windows are built | §5 |
| R4 survive zero windows, exit only on explicit quit | §7 |
| R5 unchanged behavior once windows exist; requests during the first build act on the windows that exist | §5-1 · §5-2 |
| R6 user-startable tray-only entry (PRD D1 = `engram-tray.exe`) | §9 |
| R7 `--hidden` relaunch while running = no-op | §8 |
| R8 show-UI reachable by the LLM on the existing surface | §5-2 (`window.showAll` · invoke `show_main_ui`) |
| R9 `daemon.stop` on the shell side of the bus | §10 |
| R10 tray menu (Open main window, one four-state daemon item, two check items, quit) | §9-1 · §6-1 |
| R11 setting "Start daemon on launch" (default on): tray check item, settings key, LLM path, en · ko | §6-3 |
| R12 no UI path starts the daemon on its own; explicit start requests go to the shell's one start | §6-4 |
| R13 Quit vs a daemon still starting | §6-2 |

Out of scope (PRD §2): splitting the tray process (T-81), freeing the UI again after it was opened, a settings screen (none exists — §16 C1).

## 2. Facts this design rests on (read in code, 2026-12-03)

- F1. Boot setup builds main + every saved pop-out (`state::placement::restore_windows`), then the spare (`commands::spare::spawn_spare_build`), and a `--hidden` boot only hides them at the end of setup (`tray::actions::hide_main_ui`). The restore coordinator ports are attached after the restored pop-outs on purpose (`lib.rs` setup — `open_restored_popouts` is boot-only).
- F2. The shell never starts or connects at boot (`TODO(T6/connect)` in `lib.rs` setup). Every window's frontend starts the daemon at boot (`App.tsx` → `bootstrapDaemonIfNeeded` → `DaemonControl.start` = invoke `daemon_start` + `daemon_connect`), main, pop-outs and the spare alike (T-85). The complete list of spawn-capable paths is in §6-4.
- F3. tauri-runtime-wry 2.11.3: `RunEvent::ExitRequested { code: None }` is raised in exactly one place — a `Destroyed` window event that empties the runtime window table. `AppHandle::exit(c)` sends `Message::RequestExit(c)` → `ExitRequested { code: Some(c) }`. `ExitRequestApi::prevent_exit` is ignored only for `RESTART_EXIT_CODE` (tauri 2.11.3 `app.rs`). Starting with zero windows raises nothing. The shell never prevents exit today, and its `ExitRequested` arm marks the spare pool as exiting.
- F4. Every show path (tray left click, single-instance relaunch, bus `window.showAll`, invoke `show_main_ui`) ends in `tray::actions::show_main_ui`, which only iterates existing windows — with no window it does nothing. A second caller reaches the no-steal half directly: `window.raise` on a hidden window plans `ShowAllThenRaise` (`layout/window_ctl.rs`), which calls `show_main_ui_no_steal` through `TauriWindowControl`.
- F5. `daemon.stop` (and `connection.status` · `connection.reconnect`) is registered in the frontend registry without `help`. `ViewCommandBridge::report` drops entries without `help.effect`, so these names are never advertised and a bus call for them is `UNKNOWN_COMMAND` even with the UI open. Today they are reachable only in-page (`window.__engramCmd` — cdp). R9 therefore puts `daemon.stop` on the bus for the first time.
- F6. A bus command reaches the shell through the daemon and its reply goes back through the same daemon (`send_command_outcome` on the connection it came on). The daemon's seat deadline is 7 s (`CommandDeliveries::DEFAULT_DEADLINE`); a `StopPlan::User` flight is bounded at 13 s and its outcome is known only once the daemon is gone. The `engram` CLI runs only inside daemon-spawned agents (`ENGRAM_TOKEN`), and a daemon stop ends those agents.
- F7. Tray 「Start daemon」 = `discovery::ensure_daemon` (spawn if absent) then `DaemonClient::ensure_in_background` (attach-only), on a `spawn_blocking` worker, then a tray icon refresh. It is outside the command path's `ensure_lock` (`commands/discovery.rs` — that lock only serializes the window invokes); the daemon's folder lock (`daemon.json` held with a deny-write share — ADR-0134 · ADR-0135) keeps one daemon per data folder.
- F8. The boot band hold (`connection.rs` header) holds every band of a never-connected handle until main's boot start answers (`BootStartWatch` on main's `daemon_start` / `daemon_connect`), any handle connects, or 60 s from client construction.
- F9. ADR-0029 contains no sentence saying a `--hidden` boot keeps only the tray. That sentence is the `lib.rs` comment above `let hidden`, which cites ADR-0029. After this change the comment becomes true; it is re-anchored to the new ADR (§13).
- F10. `window.create` is plugged with `blocking_handler`, whose body runs during the first poll on the client runtime's async worker (`RuntimeSpawner`); `offloaded_handler` and `targeted_handler` run their bodies on the blocking pool (`layout/commands.rs` — the `offloaded_handler` doc). tokio names blocking-pool threads with the runtime's `thread_name`, so a thread-name check cannot tell the client's async workers from its blocking threads. No other `blocking_handler` verb reaches `WindowHost::open` / `open_at`.
- F11. A main window the runtime could not create (missing WebView2 runtime) stays attached to Tauri's manager table: `build()` returns `Ok`, the runtime only logs the failure, and the entry is removed only on a runtime `Destroyed` that never comes (tauri 2.11.3 `manager/window.rs` `attach_window` · `manager/mod.rs` `on_window_close`). A second build of `main` fails with `WindowLabelAlreadyExists`. In release builds tauri-runtime-wry shows its own modal "Could not find the WebView2 Runtime." dialog first (ADR-0283 Rationale); the app cannot suppress it.
- F12. The tray knows only liveness (`LivenessState`: last `alive` + a suppression window). The liveness probe (`discovery::daemon_status`) reports pid and port but not the daemon's start time; `force_daemon_down` suppresses every `alive` for 5 s whichever daemon it comes from. Each tray `MenuItem` has one fixed id and one fixed label per language (`ui_text::tray_label`); today's ko labels are 「데몬 켜기」 · 「데몬 끄기」 · 「부팅 시 자동 시작」 · 「완전 종료」. A `CheckMenuItem` flips its own check before the menu event is dispatched (muda 0.19.2 Windows menu). `quit_app` runs on the main thread and blocks up to the `StopPlan::Exit` bound (3 s + 1 s) before `app.exit(0)`; `Exit` never kills (ADR-0350 decision 3).
- F13. The daemon launch returns no identity: Windows = WMI `Win32_Process.Create`, of whose out-parameters only `ReturnValue` is read (platform `spawn/wmi.rs`); unix = a direct `setsid` spawn whose child handle goes to a reaper thread (platform `spawn.rs` `spawn_detached`). `spawn_outside_job` is documented "no pid, no waiting". `daemon.json` carries the daemon's pid and its process start time (`DaemonInfo.start_time`, scale of `platform::process::process_creation_time`; the daemon writes 0 when it cannot read its own start time — daemon `lib.rs` step 8), and `platform::process::terminate_if_same(pid, start_time)` is the identity-checked kill the `User` stop already uses.
- F14. A fresh daemon launches no agent before or after it publishes `daemon.json`: boot restore is off (daemon `lib.rs` step 9 — `restore_all` not called). So a daemon that has not published yet owns no agents.
- F15. Shell settings: one schema table (`settings/registry.rs` — key · kind · default · description), loaded read-only before the builder (`lib.rs` `SettingsService::load_from_dir`), written by `set_and_notify` / `reset_and_notify` from both the human path (invoke `settings_set`) and the LLM path (bus `settings.set` · `settings.get` · `settings.reset` · `settings.schema`); per-key change hooks are `SettingsEvents` methods (`theme_default_changed` · `ui_language_changed`). There is no settings screen (ADR-0372: settings are changed through the LLM settings commands). The sign-in autostart is not a setting: it is the autostart plugin's registry entry, read into the tray check at build and flipped by the tray toggle or invoke `set_autostart`.
- F16. Agent processes live in a per-agent group the daemon owns: Windows = an anonymous Job with `KILL_ON_JOB_CLOSE` created inside the daemon (agent `transport/spawn.rs` → platform `group`), so the daemon's exit — graceful or killed — closes the Job handle and the OS ends the agents (pinned by the ignored real-process test `ignored_daemon_kill_cleans_pty_child`, daemon `tests/ws_e2e.rs`). A graceful `StopDaemon` ends them too (`kill_agents` is ignored, always kill — daemon `connection_core.rs`). Unix = the agent's own process group, signalled by the owner's drop; a killed daemon runs no drop — what happens to unix agents then is not verified.

## 3. Module boundaries

| Module | Change |
|---|---|
| `src-tauri/src/ui_host.rs` (new) | `UiHost`: whether the WebView UI exists, and the one entry that builds it (`build_ui`). Pure phase core + a thin Tauri shell (ADR-0012 seam for tests). |
| `src-tauri/src/lib.rs` | Setup split by boot mode (§4); the window-building block moves into `build_ui`; the launch daemon start in every mode (§6); `run` callback exit policy (§7); single-instance callback (§8); invoke list loses `daemon_shutdown` (§10). |
| `state/placement.rs` | `restore_windows` takes the reveal mode instead of `boot_hidden`: pop-outs are held for first paint only when revealing (§5-3). |
| `daemon_client/mod.rs` · `daemon_client/shutdown.rs` (+ a new start module) | The one daemon start (§6-1): serialized, start tokens publish `Starting`, records the identity of each daemon it spawned until it publishes; `DaemonOp` (`Stopping` owned by the stopper's supervisor, the end of each flight with the stopped daemon's identity); the last start failure cause; the boot band hold ended by the launch start (§6). |
| `daemon_client/connection.rs` · `daemon_client/link/endpoint.rs` | The link loses its spawn: connect is attach-only (§6-4); the boot hold's end condition (§6). |
| `discovery/mod.rs` | The launch reports the spawned process identity and "spawn call in flight" to its caller (§6-2). |
| `crates/engram-dashboard-platform` `spawn.rs` · `spawn/wmi.rs` | `spawn_outside_job` returns the new process's identity `(pid, start time)` or "none" (Windows: the `ProcessId` out-parameter plus a new image + creation-time check; unix: the child's pid and start time before reaping) (§6-2). OS branches stay in this crate. |
| `settings/registry.rs` · `settings/mod.rs` · `commands/settings.rs` | New key `daemon.startOnLaunch` and its change hook (§6-3). |
| `tray/actions.rs` · `tray/mod.rs` · `tray/core.rs` · `ui_text.rs` | `show_main_ui` / `hide_main_ui` ask `UiHost` first (§5-2); the menu of §9-1 with one render function; the setting check item (§6-3); the stop-end down push scoped to the stopped daemon (§9-2); `quit_app` (§5-9 · §6-2). |
| `layout/apply.rs` | New-window paths call `WindowHost::ensure_ui` before label issue and phase A (§5-5). |
| `commands/layout.rs` · `layout/commands.rs` | Pre-UI window-creating calls materialize the UI hidden first (§5-5); `window.showAll` waits for a first build and answers the §5-2 reply shape (catalog bump); `window.create` re-plugged as `offloaded_handler` (§5-4); `daemon.stop` declared in the shell table with a stop port, async handler (§10). |
| `commands/state.rs` | invoke `restore_answer` waits for `Built` (§5-5). |
| `commands/tray.rs` | invoke `show_main_ui` becomes async (wait in `spawn_blocking`) and returns the §5-2 reply shape. |
| `commands/discovery.rs` | `daemon_start` = an explicit start request to the one start (§6-4); `discover_daemon` · `daemon_connect` attach only; `BootStartWatch` and `ensure_lock` removed (the one start serializes); `daemon_shutdown` deleted (§10). |
| Frontend | Window boot attaches only (`bootstrapDaemonIfNeeded` no longer starts — §6-4); the start failure cause comes from the shell's status (§6-1); `daemon.stop` registration, `shutdownDaemon`, the `connection.stopCmd` text and their tests deleted (§10). |
| `crates/engram-dashboard-tray-launch` (new crate) | bin `engram-tray`; std only, no workspace or Tauri dependency (§9). ★Adding a crate is reported to the user (CLAUDE.md).★ |
| `scripts/build-release.ps1` · `.github/workflows/ci.yml` · root `Cargo.toml` | ship `engram-tray.exe`; version gate; member count comment (§9). |

Untouched: daemon, protocol, agent, transport, command crates; wire formats. Persisted: one new shell settings key (§11).

## 4. Boot split (R1 · R2)

`hidden` = `--hidden` in argv (unchanged parse). The builder phase (plugins, managed state — ADR-0102) is identical in both modes; `UiHost` is managed there too, before any window, and receives the setup instances in setup (§5-1).

| Setup step | Normal boot | `--hidden` boot |
|---|---|---|
| spare paint gate · webview folder · saver · settings writes · theme control · liveness · output plane · view bridge · `DaemonClient` + command table | yes | yes (same order) |
| hand `UiHost` its build inputs (§5-1) | yes | yes |
| `build_ui(Reveal::Launch)` = ⑧ main · ⑨ pop-outs + theme push · titles · ⑩ resync · restore ports attach · spare build | yes, on the main thread inside setup; main failure → exit 1 (ADR-0283, unchanged) | **no** — `UiHost` stays `Absent` |
| mark every model window hidden in usage interest | no | yes (§5-6) |
| tray + liveness observer + `DaemonOp` subscriber (§9-1) | yes | yes |
| launch daemon start (setting on) or attach only (setting off) — §6 | **yes** | **yes** |
| window boot start | **removed** — windows attach only (§6-4) | — (no window) |
| final `hide_main_ui` | — | **deleted** (nothing to hide) |

Normal boot keeps today's order except that the spare build moves from after the tray into the tail of `build_ui` (it already runs on a worker, does not wait for first paint today, and the tray does not look at windows). R3's "spare after the windows are built" is that order.

## 5. UI presence and the one build entry (R3 · R5 · R8)

### 5-1. `UiHost` state
- Phases: `Absent` → `Building` → `Built`, or `Building` → `Failed` (§5-7). `Built` and `Failed` are terminal for the process (the UI is never freed — PRD non-goal), so every code path that runs today runs unchanged once `Built` (R5).
- Held with it: the build's reveal mode, a pending show while a `Hidden` build runs (with the strongest show `Activation` requested — `TrayClick` over `NoSteal`), a completion signal waiters block on with a deadline, and an "exiting" flag (§5-9).
- Build inputs: `UiHost` captures, in setup, the same instances setup uses today — webview environment, layout state, theme control (one instance: a second would break the push-order lock in `EffectiveThemes`), router, daemon client, the restore coordinator and its ports. `build_ui` uses only these; nothing is re-created.
- Readers: `tray::actions::show_main_ui`, `show_main_ui_no_steal` and `hide_main_ui` (all show and hide paths, `window.raise`'s `ShowAllThenRaise` included — the gate sits in `show_main_ui_no_steal` itself, so that path follows §5-2 too and skips the dead main in `Failed`), the bus window port (`OwnedWindowHost::open` / `open_at` via `ensure_ui`), the bus `restore.answer` handler, invoke `restore_answer`, setup, the run callback (exiting flag). Per-window commands keep reading the OS window table as today.

### 5-2. Requests (S2-D1)
Show and hide requests that arrive while a build runs act on the windows that exist at that moment, through today's show and hide paths; windows built later follow the normal reveal of that build. There is no hide record and no hold withdrawal beyond what today's hide path does to the windows it sees.

| Request | From | `Absent` | `Building` | `Built` | `Failed` |
|---|---|---|---|---|---|
| `Show(TrayClick)` | tray left click · tray 「Open main window」 · single-instance relaunch | start `build_ui(Reveal::Launch)` | today's show path on the existing windows; a `Hidden` build also keeps a pending show | today's show path | restart box (§5-7) |
| `Show(NoSteal)` | bus `window.showAll` · invoke `show_main_ui` · `window.raise` (`ShowAllThenRaise`) | start `build_ui(Reveal::Launch)` (focus = UD2); the LLM caller waits for the outcome (below) | as above; the LLM caller waits for the outcome | today's show path | error reply, log (no box — S2-D9) |
| `Hide` | main X · bus `window.hideAll` · invoke `hide_main_ui` | no-op | today's hide path on the existing windows; clears a pending show | today's hide path | no-op |
| `Materialize` | pre-UI window-creating command (§5-5) | start `build_ui(Reveal::Hidden)`, wait | wait | return at once | `Err` at once, no box |

Four requests × four phases; the exiting flag (§5-9) overrides every cell with "nothing". Footnote: `window.raise` reaches this table only through `ShowAllThenRaise`, which it plans for a window that has an OS window and is hidden — so it never reaches the `Absent` column; before the UI exists `window.raise` keeps today's "no OS window" answer (§5-5).
- One build per process: only `Absent` starts a build; a show during a build never starts a second one.
- Show-merge (`Hidden` build only): a `Launch` build reveals its windows at first paint by itself, so a show during it needs nothing kept. A `Hidden` build builds its windows unheld and hidden, so a show during it is kept (strongest `Activation`) and applied by the completion job over all windows (today's show path, H1).
- Show and hide requests and the completion job all run on the main thread (tray and X handlers, the single-instance callback, `TauriWindowControl` main-thread jobs, the completion job of §5-3), so they are totally ordered: a show is either before the completion job (kept as the pending show) or after it (takes the `Built` path).
- Known limit (S2-D1): a hide during a `Launch` build hides only the windows that exist then; a pop-out built after it is revealed at its first paint. The user hides again or clicks the icon. Precedent: Electron `menubar` has no guard for clicks or hides during its lazy build.
- LLM show while the UI is not built (S2-D9): the bus `window.showAll` / invoke `show_main_ui` caller waits for the build outcome with the same bounded wait as `Materialize` — the caller's deadline, §5-5: bus = seat deadline (7 s) − `VIEW_HOP_MARGIN`; invoke = the same bound, for parity. The wait sits only in command bodies on a blocking-pool thread (the §5-4 waiter contract); the `UiHost` gate inside `show_main_ui_no_steal` runs on the main thread and never waits — it only starts the build or applies the show. Person paths (tray, relaunch) are unchanged: they only post.
- Reply contract (machine-readable; `CATALOG_VERSION` bumped, `help` rewritten):
  - `window.showAll` ok shape = `{ focused, ui }` with `ui` = `"shown"` (the UI exists and today's show ran; `focused` as today — `false` until main's first paint) or `"building"` (the first build did not finish within the wait; nothing failed — call again; `focused` = `false`).
  - Failed (`UiHost` is `Failed`, or the build failed during the wait) = error `CONFLICT` (retry never) with the §5-7 sentence ("The Engram window could not be opened in this session. Restart Engram.") and `args: { ui: "failed" }`. `window.showAll` declares `errors [CONFLICT]` (today: none).
  - invoke `show_main_ui` becomes an async command whose wait runs in `spawn_blocking` (the shape of invoke `window_control`) and returns the same `{ focused, ui }`; failure = `Err` with the same sentence. Today it is a sync command — it would run, and wait, on the main thread.
  - The help text says: "ui=building → the UI is still being built; call again. CONFLICT with args.ui=failed → the UI cannot open in this app session; a person must restart Engram."

### 5-3. `build_ui(reveal)` — the one sequence
Order (today's setup ⑧ → spare, moved as one block): ⑧ main from the config declaration at the saved placement (`open_static` / `build_static`) → ⑨ saved pop-outs + one theme push (`open_restored_popouts` — still boot-only: it runs once per process, before any other window can exist) → OS titles (`sync_titles`) → ⑩ subscription resync → restore coordinator ports attached → **completion job** on the main thread (one job: publish `Built`, take the pending show, apply it — §5-2) → spare build.
- `Reveal::Launch`: main and pop-outs are held for first paint and shown by the first-paint gate, exactly like a visible boot today.
- `Reveal::Hidden`: main built hidden with `focused(false)` (today's `--hidden` main); pop-outs are **built unheld** instead of today's "hold, then withdraw with `hide_main_ui`" (the `lib.rs` setup comment tagged F13 there). The withdrawal only worked because setup ran on the main thread ahead of any first-paint show; from a worker it would race the first-paint notice. This also removes ADR-0283 known limit ③ (a hidden-boot pop-out flashing and taking the foreground for ~0.3 s).
- The restore ports stay attached after ⑨ (F1's ordering contract holds in both callers).
- In a normal boot (setup on the main thread, before any event) the completion job runs inline; there is no pending show.
- Main failure: the caller decides — boot setup exits (ADR-0283); a runtime build applies §5-7.

### 5-4. Threads
- Boot (normal): `build_ui` runs inside setup on the main thread, as today.
- Runtime: `build_ui` runs on a `spawn_blocking` worker, the same way the spare is built (`commands::spare` — "building inside a synchronous IPC handler deadlocks on Windows"). Window builders and setters from that thread are posted to the main thread by Tauri. The tray handler, the single-instance callback (a main-thread window procedure answering a synchronous `SendMessageW` from the relaunching process) and main-thread jobs (`on_main_thread`) only post the request; they never build or wait.
- `Materialize` waiters: the contract is by handler kind, not by thread — only bodies plugged with `offloaded_handler` or `targeted_handler` (blocking pool) may call a port that can `Materialize`. `window.create` is re-plugged from `blocking_handler` to `offloaded_handler` (F10 — the only `blocking_handler` verb that reaches `WindowHost::open`). A test pins the handler kind of every verb that reaches `open` / `open_at`. No thread-name assertion (F10: it cannot tell an async worker from a blocking thread).
- Show waiters: bus `window.showAll` (its handler body — already an `offloaded_handler`, blocking pool) and invoke `show_main_ui` (async command, wait in `spawn_blocking` — `commands/tray.rs`) wait for the build outcome there; the gate in `show_main_ui_no_steal` (main thread) never waits (§5-2).
- [unverified — GUI] building the static main window from a worker thread at runtime. The spare and runtime pop-outs are built that way today; main differs only in being built from its config declaration.

### 5-5. Window-creating commands before the UI exists
Shell paths that create an OS window: the bus window port (`window.create`, a slot or tab moved or docked to a new window — `layout::apply` `create_window` · `move_slot` · `open_new_window`, all through `WindowHost::open` / `open_at`) and a restore accept (`RestoreWindows::open_hidden`). Before the UI exists they first run `Materialize` (= today's `--hidden` boot state: main + saved pop-outs hidden), then proceed unchanged.
- Where the wait happens: at the start of each new-window path, before anything changes — a new port method (`WindowHost::ensure_ui(deadline)`) that `layout::apply` calls before the new label is issued (`new_window_label` — it also claims a prewarm window) and before phase A. For `move_slot` to a new window that is before `prepare_detached_view` and its subscription resync; for docking, after the read-only plan and before either branch — `Create` (before `open_new_window`) and `Reuse` (before `reuse_source_window`, whose source window has no OS window before the UI exists); for `create_window`, before the label. `open` / `open_at` themselves never wait. A timeout therefore returns `Err` with the model, the subscriptions and the prewarm pool untouched (no rollback needed).
- Why: a window opened before ⑨ would be opened again by ⑨ (its label is in the model), fail, and be removed from the model while its OS window stays (F1). Materializing first also keeps main in the window table for the rest of the process, so the last-window exit of F3 cannot be reached (§7).
- Rejected alternative: answer `CONFLICT` ("open the UI with `window.showAll` first") instead of materializing. It drops `Reveal::Hidden`, the wait and the waiter contract, at the cost of one extra LLM call and a verb that fails in one mode only. Kept materializing because the same command then behaves the same in both modes (CLAUDE.md 「LLM-우선 제어」) and `Reveal::Hidden` is today's hidden boot moved, not new behavior.
- Deadline per caller: the caller passes the time it may wait = daemon seat deadline (7 s) − hop margin (`VIEW_HOP_MARGIN`) − its own work after `Materialize` (`window.create`: one window build; `restore.answer` accept: the writer wait of up to 2 s plus its window builds). Past it `ensure_ui` returns `Err` ("the UI is still being built — retry") before the command changes anything; the build continues. A committed change never misses the seat deadline because of the wait.
- `restore.answer` with `accept = true` from the bus materializes first, in the verb before it hands the answer to the coordinator (the ports are attached inside `build_ui`); `accept = false` needs no window.
- invoke `restore_answer` (main's modal): main's webview can run while the worker is still in ⑨/⑩, before the ports are attached, where an accept answers `INTERNAL`. The invoke (async, offloaded) therefore waits for `Built` with the same bound before answering; past it, today's `INTERNAL` answer (copy kept, can answer again).
- The wait is the only blocking point a window-creating command gains; it runs on the caller's blocking-pool thread with no layout lock held (§12).
- Per-label window-state actions (`window.show` · `window.raise` · `window.maximize` …) before the UI exists keep today's "no OS window" answers; the LLM opens the UI with `window.showAll` first.

### 5-6. Usage interest and output routing
- Model windows with no OS window count as visible (`daemon_client/usage_interest.rs` header), which would keep the daemon usage subscription on in tray-only mode. The hidden boot marks every model window hidden (`usage_window_visibility(label, false)`, before the link comes up). A `Launch` build marks the model windows visible before building (show order: interest first, OS after — `for_each_ui_window`); if the build fails, it puts the hidden marks back. A `Hidden` build leaves the marks; a later show clears them through today's show path.
- Output routing (note, no change): in tray-only mode an LLM layout command still runs the subscription resync on each model change, so the router subscribes agent output for model windows that have no channel yet; the frames are dropped at the shell (no channel). Harmless traffic, bounded by the agents shown in model windows; it ends when the UI exists (H2).

### 5-7. Runtime build failure (main could not be created) — S2-D8 · S2-D9
ADR-0283 (exit 1) stays for a normal boot. "Return to `Absent` and retry on the next open" cannot work: a main the runtime did not create stays in Tauri's window table (F11), so every retry fails with `WindowLabelAlreadyExists`, and for a missing runtime tauri-runtime-wry decides "not installed" once per process anyway. Decided (S2-D8 — a UI failure does not end the tray; the user is told):
- The runtime build enters `Failed`, terminal for the process. The tray and daemon management keep working (daemon item, check items, Quit); the daemon link stays up.
- First failure caused by a person's open (the `TrayClick` row): when the cause is the missing WebView2 runtime in a release build (`webview_version()` fails — tauri-runtime-wry has already shown its own dialog), the shell adds no box; for any other cause, and in debug builds (no Tauri dialog), the shell shows one native box: "The Engram window could not be opened in this session. Restart Engram." (en · ko).
- First failure caused by an LLM or bus request (`Show(NoSteal)`, `Materialize`): no shell box; the waiting caller gets the error reply with the same sentence (§5-2 — `CONFLICT`, `args.ui = "failed"`; a caller whose deadline already passed got `ui: "building"` and learns the failure on its next call); the next person's open shows the restart box (S2-D9 — VS Code UX guidelines, Notifications: no modal dialog for an action the user did not start; project pattern ADR-0270 · ADR-0281 · ADR-0302).
- Later person-initiated opens: one restart box per open, at most one on screen at a time (a click while a box is open does nothing more). Per open, not once per process: a click with no visible answer is the frozen app ADR-0283 decision 5 rejected, and the box is cheap. LLM paths never get a box.
- Known limit: Tauri's own release missing-runtime dialog is a modal raised inside window creation on the main thread; while it is open the event loop waits — tray clicks and Quit included — until the user closes it. The app cannot suppress it (tauri-runtime-wry `WebviewRuntimeNotInstalled` handling), and it appears whoever caused the build, an LLM's `Materialize` included. Same as boot today; new inside a tray-only session.
- Dead entry: show and hide paths skip `main` in `Failed` (they iterate an empty set).
- Relation to ADR-0283 decision 5: that decision rejected "continue with the tray alone" because a windowless process holding the locks looks frozen and relaunching does nothing. Here the tray is visible and still manages the daemon, and every person's open gets an answer naming the remedy (restart), so the process is not frozen; ending the app would also drop the daemon management the mode exists for. The new ADR cites the rejected alternative.
- Waiters get `Err` at once. Pop-out failures keep today's rule (removed from the model, logged). Usage marks are restored (§5-6).

### 5-8. The daemon and the band on a UI open (S2-D2)
- Opening the UI never starts the daemon (§6-4): the windows' frontends attach only. With a daemon running the new windows see the shell's link as it is; with none they show today's disconnected state (band ① in every window, with 「Reconnect」 in main).
- No band re-arm: the boot hold belongs to the launch start (§6), not to a window, so a UI opened later shows the link's current status at once, as any window does today after a stop. A UI opened while the launch start still runs sees no band (the hold is still on).
- The reason of a failed start (an unwritable data folder — ADR-0134 decision 4) reaches the windows with the shell's connection status (§6-1), so a UI opened after a failed launch start shows that cause under band ① (H3).

### 5-9. Exit while building
- The exiting flag is set in two places: at the start of `quit_app` (the click, before the quit's daemon handling of §6-2) and on `ExitRequested { code: Some(_) }` (other exits — boot failure; the same place as the spare marker, §7). Setting it at the click matters: a relaunch's `WM_COPYDATA` is a cross-process sent message and a tray click is queued input, and both are dispatched before tao's posted `RequestExit` that `app.exit(0)` sends — so a flag set only at `ExitRequested` would let them start a build during quit.
- From then on `UiHost` starts no build, shows no §5-7 box and changes no model; a running build stops before its next step.
- Model writes inside a running build: `open_restored_popouts` removes a pop-out whose `open` failed from the model. Once the flag is set, failures are exit failures, not pop-out failures: the removal checks the flag right before it writes and skips it, so a build cut by quit never drops the saved pop-outs from the layout the saver writes at `RunEvent::Exit`.
- Window calls of a running build may block until the process ends; they are not retried.
- Known limit: a relaunch during Quit's daemon handling (§6-2, on the main thread) stays blocked in its `SendMessageW` until the main thread returns to the event loop, is then handled as a no-op (exiting flag), and the app exits — the person's relaunch shows nothing and they launch again.

## 6. Daemon start belongs to the app process (R2 · R11 · R12 — S2-D2)
- Rule: the shell (the app process, which owns the tray) owns daemon start. It starts the daemon once at app process start, in every launch mode — normal launch, `--hidden`, `engram-tray.exe` (which launches `--hidden`), sign-in autostart — when `daemon.startOnLaunch` is on (default, §6-3). The UI never starts or stops the daemon on its own (§6-4).
- Where: setup, at the `TODO(T6/connect)` site after the tray and the observer (the start refreshes the tray icon when it ends), the same place in both boot modes. The command table is installed before it, so the first `LinkUp` registers the shell commands (`window.*` · `settings.*` · `restore.*` · `daemon.stop`).
- What: setting on → the one start of §6-1 with origin `Launch` (token taken on the main thread in setup, ensure and attach on a `spawn_blocking` worker). Setting off → attach only (`ensure_in_background`): a daemon left running from an earlier session (agents outlive the app) is still linked; none is started.
- The setting is read once, there, from the settings loaded before the builder; a change takes effect at the next launch (the tray check follows at once — §6-3).
- Boot band hold: it now covers the launch start instead of main's boot start — every band of a never-connected handle is held from client construction until the launch start answers (its ensure failed, or the attach after it answered), any handle connects, or the cap (60 s from construction). Setting off → no launch start; the hold ends in setup and a window opened with no daemon shows ① at once. `BootStartWatch` (main's `daemon_start` / `daemon_connect` hooks) is deleted.
- Retry (parity with today's window boot start, which `bootstrapDaemonIfNeeded` retries with `retryAsync` defaults): the launch start makes up to 4 attempts with 150 · 300 · 600 ms between them; each attempt is a full pass of the one start, so it goes through the launch admission (§6-2) and stops once Quit has closed it. The boot hold ends when the last attempt answers.
- Failure (all attempts): logged; the link keeps retrying attach in the background; the tray icon shows the daemon down; the cause is kept for the windows (§6-1 — H3). Nobody is waiting at launch, so no box (failure-reporting rule c). No auto-restart (ADR-0021).
- One starter per process also closes T-85 (a new window starting a daemon the user stopped) and the "launch start racing a window start" double spawn.
- Convention: Podman Desktop (engine autostart at app start, setting default true), SyncTrayzor (`StartSyncthingAutomatically`, default true), Rancher Desktop (always at app start); Syncthing Tray has the same option defaulting to false. None starts the service when a window opens; none restarts a user-stopped service on reopen.
- The `lib.rs` comment "App-startup connect is deferred to T6/connect" and the TODO are rewritten: the shell starts (setting) or attaches at launch; windows attach.

### 6-1. The one start and the daemon operation in flight
- One start entry, `DaemonClient`-side, around `discovery::ensure_daemon`, with origins `Launch` (§6) · `Tray` (the daemon item) · `Request` (invoke `daemon_start` — §6-4). It takes a start token as an argument (no ensure without one), serializes ensures process-wide (a second start waits for the first, then finds the published daemon and attaches — this replaces `ensure_lock` and now covers the tray too, so the tray-vs-window double spawn of F7 is gone), runs the ensure, records spawned identities (§6-2), attaches on success (attach-only add), and on failure keeps the cause and logs.
- Token handover: callers on a non-async thread (setup, the tray menu handler) take the token on the dispatching thread and move it into the worker, so the item shows `Starting` before the worker runs; invoke `daemon_start` takes it on entry.
- `DaemonOp` = `Idle | Starting | Stopping`, one `watch` held by `DaemonClient` (no Tauri, testable on the in-memory link). `Starting` = at least one start token alive (a counter), held until the ensure returns (daemon published or failed); the background attach after it is not "starting".
- `Stopping`: set by the stopper's supervisor when it starts a flight, whatever its origin — tray Stop, bus `daemon.stop` (§10), quit's `Exit` stop; joiners do not change it. Cleared by the supervisor on every end — outcome, flight-deadline expiry (it aborts the flight task) and task failure — and by a drop guard if the supervisor itself is dropped (runtime shutdown), so an expired flight never leaves the item disabled. The watch also carries the end of the last flight: a monotonically increasing sequence number, the outcome, and the stopped daemon's identity (pid + start time as resolved at flight start) — §9-2.
- If both would apply (a start racing a stop), `Stopping` wins for display; the operations themselves are already safe together (flights join; a start after a stop is attach or spawn by `daemon.json`).
- Display only (ADR-0352 decision 2 stays for behavior): `DaemonOp` refuses no ensure, makes nothing wait and holds no band. Behavior attached to it: the tray item (§9-1) and quit (§6-2).
- Start failure cause: the shell's connection status (`ConnectionStatus`) carries the cause of the last failed start (the untranslated cause band ① shows — ADR-0134 decision 4). Rules:
  - It is part of the status's change key: routing emits when `(state, band, cause)` changes, so a cause that changes while state and band stay the same still reaches open windows.
  - It is written only through the routing actor (the single `ConnectionStatus` emitter): the start entry sends "start began" / "start failed with cause" to the actor as steps; it never emits itself.
  - A failed start's cause is written before that start's end of the boot hold (same actor order), so the first band a window sees after the hold already carries it.
  - It is cleared when a new start attempt begins (today's rule — TRD S21 trd-3-2-u5 R14: a new attempt drops the previous attempt's cause) and when a link connects.
  - The type stops being `Copy` (it holds text); its ts-rs binding is regenerated.
- The frontend's `connectionError` takes the cause from the status; `DaemonControl.start` no longer records it itself — one writer, the shell, whichever start failed (launch, tray, request).

### 6-2. Quit vs a daemon still starting (R13 — S2-D6)
- Ready = `daemon.json` names the daemon this app spawned (pid and start time equal the captured identity) and it is live. A stale `daemon.json` from an older daemon never matches → not ready. A record naming our pid with start time 0 (F13 — the daemon could not read its own start time) counts as published by that daemon.
- Capture at spawn — the platform launch returns `(pid, start time)` or "none", established inside the platform crate right away (OS branches stay there — CLAUDE.md 「플랫폼 중립」; the rule is platform-neutral):
  - Windows: `Win32_Process.Create`'s `ProcessId` out-parameter (read with `ReturnValue`); then, at once, a new platform function opens that pid and accepts it only if its image is the daemon exe and its creation time is not later than the instant `Create` returned. The image comparison is by file identity (the platform crate's `fs::identity` — volume + file id), or else case-insensitive after canonicalizing both paths, so spelling differences (case, 8.3, junctions) never reject our own daemon. "The instant `Create` returned" is read with the precise system clock (`GetSystemTimePreciseAsFileTime`, the same scale as the creation time), so a coarse clock tick never puts our own daemon's creation after it. A child that already ended and whose pid another program took fails the image check or is created after that instant → none.
  - Unix: the child's pid and its start time, read before the child handle goes to the reaper thread — an unreaped child's pid cannot be reused.
  - "None" (identity not established, process already gone) is recorded as such and is never killed. Residual: WMI can fail on its own return after creating the process (no `ProcessId`); that daemon has no identity, and a Quit before it publishes leaves it running (§17).
- Launch admission — one leaf lock in the start entry guards a `closed` flag, the number of launch calls in flight and the spawned, not-published identities:
  - Right before the platform launch call, a start re-checks `closed` and increments the count in one locked step. Closed → it logs and spawns nothing (that ensure fails with "the app is quitting").
  - When the launch returns, one locked step records the identity (or "none" / the launch failure) and decrements the count.
  - Every start passes this check, wherever it queued: the launch start at setup and its retries (§6), the tray Start worker queued on the blocking pool, request starts (band 「Reconnect」, invoke `daemon_start`, LLM `connection.reconnect`) queued behind the start serialization.
  - An identity leaves the not-published list when `daemon.json` names it, when the link attaches to it (it may have published after its ensure timed out, and may own agents by then), or when the process is gone.
- Hung launch call (S2-D6 keeps no cutoff): a launch call still pending after 10 s logs a warning (a WMI `Create` normally returns within a second; 10 s is twice the ensure's own 5 s bound, so a launch that slow is broken, not slow). The tray stays 「Starting daemon…」 (its token is still held).
- Quit, after setting the exiting flag (§5-9), on the main thread:
  1. Close admission (`closed` = true, under the lock). If launch calls are in flight, log one line, then wait until the count is zero — no fixed cutoff. From here on no start spawns.
  2. Re-read `daemon.json` and classify it for each recorded not-published identity that is still alive:
     - Names it (pid and start time, or our pid with start time 0) → published: no kill; step 3 stops it.
     - Does not name it — a record naming another daemon, no file, an empty (0-byte) file, or one that does not parse (a write in progress or an old daemon's leftovers) → kill it (identity-checked — `terminate_if_same(pid, start time)`, one log line).
     - A real I/O error reading it → no kill; go to step 3. Os error 32 is such an error, and it does not come from a publishing daemon: the daemon holds the file with `FILE_SHARE_READ` and our reader opens permissively (daemon `instance.rs` header — ADR-0135), so 32 means a third party (antivirus, backup, an indexer) opened it with a narrow share.
     This kill is an exception to "`Exit` never kills" (ADR-0350 decision 3 — §13).
  3. The `Exit` stop as today for the live daemon `daemon.json` names (graceful, joining a flight in flight). What happens when it does not stop in time or the request cannot be delivered is S2-D7 (§16, open).
- Accepted residuals (known limits, not fixed further — user decision 2026-12-03: keep this Quit-kill design and its residuals):
  - (a) Windows pid reuse by the same exe: while WMI `Create` is still pending, our new daemon would have to exit and another Engram daemon (same exe) take its pid inside that window; the image and creation-time checks cannot tell them apart. Bazel accepts the same class (below).
  - (b) Publication between step 2's re-read and the terminate: the daemon has started no agents — the daemon starts none at boot (boot restore off, daemon `lib.rs` step 9 — F14), an agent starts only on a client command, and no client has the daemon's port and token until it has read the record. So the outcome is the abrupt exit of an empty daemon; the record it leaves names a dead pid and is read as dead on the next read (`check_acceptable` — ADR-0196).
  - (c) WMI failing on its own return after creating the process (no identity — above).
- Removed: `START_WAIT_CUTOFF` (+1.5 s) and its derivation from the `Exit` grace and `DIAL_RESERVE`, the earlier "creation time not earlier than a pre-launch instant" identity rule, and the residual "a daemon published after the cutoff outlives the app".
- Precedent: Bazel kills a server it cannot reach by pid after checking the process start time against a recorded value (bazel `src/main/cpp/blaze.cc` · `blaze_util_windows.cc` — start time vs `server/server.starttime`, then `TerminateProcess`) — the class this design uses, residual (a) included. The Ollama app keeps the server handle from spawn (terminate, then kill after 5 s); SyncTrayzor ignores a stop unless the process is running, then kills it. A "stop marker" alternative (the app writes "stop" for a starting daemon to read) was checked and has no established precedent (Gradle's `DaemonStopEvent` is a record written after a stop; Kotlin's alive flag tracks client liveness) — not adopted.

### 6-3. Setting "Start daemon on launch" (R11 — S2-D3)
- Storage: one row in the shell settings schema table — key `daemon.startOnLaunch`, kind choice `true` | `false` (the table has no boolean kind; a choice covers it), default `true`, description "start the local daemon when the app starts (any launch mode): the string \"true\" or \"false\"; takes effect at the next app start" — `settings.set` takes the value as a string, so the description names the two strings. It lives in the shell settings file next to `ui.language`.
- Reader at startup: setup reads the effective value from the settings service loaded before the builder (read-only, before any window), at the launch start site (§6). Nothing else reads it at startup.
- Tray check item 「Start daemon on launch」 (ko 「시작 시 데몬 켜기」): initial check = the effective value at tray build. muda flips a check item's mark before the click is dispatched (F12), so the mark at dispatch is not the setting: a click enqueues one toggle; toggles run one at a time on one worker queue per check item (off the main thread — the write waits for the disk), each as one operation: read the effective value → write `!effective` (never `!is_checked()`) through the same write as `settings.set` (`set_and_notify`) → re-render the check from the effective value, on success and on failure. So two rapid clicks apply two toggles in order (on → off → on), never two writes of the same value. A failed write is a failure of a person's click with no window necessarily open: one native box with the cause (failure-reporting rule a; non-blocking — §9-1), plus a log line. The "Start at sign-in" item follows the same pattern against the autostart registry state.
- Change hook: a new `SettingsEvents` method beside `ui_language_changed`, fired when this key's effective value changes from any writer (tray click, invoke `settings_set`, bus `settings.set` · `settings.reset`); the tray side posts `set_checked` to the main thread, as the language relabel does.
- LLM path: the existing settings commands — `settings.get daemon.startOnLaunch`, `settings.set daemon.startOnLaunch false`, `settings.reset`, `settings.schema`. No new command (CLAUDE.md 「LLM-우선 제어」).
- Settings screen: none exists (ADR-0372) — §16 C1.
- Off: the tray comes up alone; the daemon starts only through the tray daemon item or an explicit start request (§6-4). A daemon already running is still attached.

### 6-4. UI paths attach only (R12 — S2-D2)
Every daemon-spawn-capable path reachable from a window, the tray or a command, read in code:

| Path | Today | After |
|---|---|---|
| Window boot: `App.tsx` boot effect → `bootstrapDaemonIfNeeded` → `DaemonControl.start` (invoke `daemon_start`, then `TauriTransport.start` → invoke `daemon_connect`) — every window | spawns | **attach only**: the boot attaches (`ensureReady` → invoke `daemon_ensure`) and pulls the status; it never calls `daemon_start`. |
| invoke `daemon_connect` → `DaemonClient::connect` → link `connect` → `EndpointSource::ensure` → `discovery::ensure_daemon` | spawns | **attach only**: `connect` keeps "already live → `Ok`" and otherwise adds an attach-only handle; `EndpointSource::ensure` is deleted — the link has no spawn path left. |
| invoke `discover_daemon` → `ensure_internal` (only caller: `WsTransport.start`, the test/trace carrier) | spawns | **attach only**: answers the live daemon's address, or "no daemon running". |
| invoke `daemon_start` → `ensure_internal` | spawns | **stays, as an explicit start request**: it runs the one start (§6-1, origin `Request`). |
| Its callers: band 「Reconnect」 (main only), LLM in-page `connection.reconnect`, cdp `window.__ENGRAM_DAEMON__.start()` | spawn | **stay** — a person's or an LLM's explicit request, executed by the shell (ADR-0350 decision 2 · ADR-0021 decision 1). §16 C2. |
| Tray daemon item (Start) | spawns | stays — the shell's own start (origin `Tray`). |
| Launch start | — | new (§6). |
| Tray attach after a start · the `User` stop's re-add · link redials · the command path (`ensureReady` / `daemon_ensure`) · agent commands · `layout::apply` new-window paths and `ensure_ui` (a UI build, not a daemon start) | attach only | unchanged. |

- So opening the UI — tray click, the Open item, relaunch, `window.showAll` / invoke `show_main_ui`, a pre-UI `Materialize` — never starts the daemon.
- LLM start paths: with the UI open, invoke `daemon_start` or in-page `connection.reconnect`. In tray-only mode with no daemon there is none: the bus lives in the daemon and cdp needs a webview; the start is the tray item only (known limit, §17).

## 7. Zero-window survival (R4)
- `ExitRequested { code: None }` (last window destroyed — F3) → `prevent_exit`, always, in both boot modes. Only `code: Some(_)` (`app.exit` — tray Quit / `quit_app` · boot main failure) proceeds.
- The spare "app exiting" marker and `UiHost`'s exiting flag (§5-9) move to `ExitRequested { code: Some(_) }` and `Exit` — a prevented request is not an exit and the pool must keep rebuilding. This is the move the `run` callback comment already prescribes "if a blocking path appears".
- With §5-5, main exists whenever any window exists, so the `None` request is a defense line, not a normal path. Once main exists it is never destroyed (X = hide — ADR-0229 · ADR-0302).
- `RunEvent::Exit` (saver `Final`, run lock, exit code 1 after a boot main failure) is unchanged.

## 8. Single-instance callback (R7 · AC4 · AC7)
argv contains the exact token `--hidden` → no-op (one log line). Otherwise → `Show(TrayClick)` (a person's launch — today's branch). A relaunch with `--hidden` therefore never hides an open UI nor opens a closed one. During Quit a relaunch is a no-op and the app exits (§5-9 known limit).

## 9. `engram-tray.exe` (R6 · PRD D1)
- Place: new crate `crates/engram-dashboard-tray-launch`, bin target `engram-tray`. A bin in `src-tauri` would share that package's `tauri-build` manifest/resource step and Tauri dependency graph; a separate crate links std only.
- Behavior: resolve the sibling `engram-dashboard` + `std::env::consts::EXE_SUFFIX` next to `current_exe()` (the ADR-0100 co-location invariant), spawn it with `--hidden`, do not wait, exit 0. If the app already runs, the single-instance gate makes that launch a no-op (§8).
- No console window: `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`, the same attribute as `src-tauri/src/main.rs` (an attribute, not an OS branch in logic).
- Failure (sibling missing or spawn refused): exit code 1, no UI. std only — a message box would need a Windows API dependency. This is a recorded exception to failure-reporting rule a (`docs/reference/failure-reporting-conventions.md` 「Exceptions」).
- Release: `build-release.ps1` builds it with its own `cargo build --release -p engram-dashboard-tray-launch --bin engram-tray` (the script's one-package-per-call rule) and adds `engram-tray.exe` to `$ExpectedExes` (the co-location gate).
- Version: it is a shipped exe, so it joins the CI gate "product versions match the tag" (`.github/workflows/ci.yml`) with the same version policy as `engram-dashboard-cli`. Root `Cargo.toml` header "11 members" becomes 12. It is bin-only, so the messaging alternation gate needs no entry (ADR-0285).
- Autostart keeps registering `engram-dashboard.exe --hidden` (unchanged).

## 9-1. Tray menu (R10 — S2-D4)
| Order | en | ko | Kind |
|---|---|---|---|
| 1 | Open main window | 메인 창 열기 | item = `Show(TrayClick)`; left click does the same |
| 2 | Start daemon · Starting daemon… · Stop daemon · Stopping daemon… | 데몬 켜기 · 데몬 켜는 중… · 데몬 끄기 · 데몬 끄는 중… | one item, four states (the two "…" states disabled) |
| — | separator | | |
| 3 | Start at sign-in | 로그인 시 시작 | check item (existing; today's ko label 「부팅 시 자동 시작」 — §16 C3) |
| 4 | Start daemon on launch | 시작 시 데몬 켜기 | check item (new, §6-3) |
| — | separator | | |
| 5 | Quit Engram | Engram 종료 | item (existing; today's ko label 「완전 종료」 — §16 C3) |

- Item state = pure `(liveness, DaemonOp) → DaemonItem` in `tray/core.rs`: `Stopping` → Stopping (disabled) · `Starting` → Starting (disabled) · `Idle` + alive → Stop · `Idle` + dead or not yet probed → Start. Liveness = `LivenessState`'s last value (observer probe + the stop-end down push, §9-2).
- Labels = pure `ui_text` functions per item and state, both languages; names follow Rancher Desktop ("Open main window" / 「메인 창 열기」, "Quit Rancher Desktop") and Ollama ("Quit Ollama"); the display name stays "Engram".
- One render function on the main thread is the only writer of every menu item's text and enabled state, and the only code that sets a check mark. It is called by the `ui.language` hook (with the current item), by every item change (with the current language) and by the check hooks and after every check-item click (§6-3), so a language change can never reset a state label. A check mark can still change outside it: muda flips it on the click itself (F12); the render after the click puts back the effective value.
- Item changes come from the `DaemonOp` watch (a subscriber posts a render when it changes) and from `publish_daemon_liveness` when the liveness value changes.
- One menu id (`daemon_toggle`). A click acts on the item last rendered — the action the user read: Start → the one start (origin `Tray`), Stop → the tray stop (`StopPlan::User`). A tray Start that fails is a person's click (failure-reporting rule a): when no UI window is visible — no window built, or all hidden (after X or a hide) — one native box per click with the cause text (and the log line); when a window is visible, band ① in it carries the cause (§6-1) — no box.
- Every native box the tray opens (tray Start failure, a check-item write failure) is non-blocking: shown with the dialog plugin's `show` only, never `blocking_show` (the ADR-0281 refusal-box pattern, `daemon_client/refusal.rs`), and opened after the start token and the start serialization are released, so a box left open never holds `Starting` or another start. A start refused because Quit closed launch admission (§6-2) shows no box (log line only). If `DaemonOp` is not `Idle` at click time (a stale click), it is a no-op with a log line. A stale label is harmless: Stop with no daemon ends `no_target`; Start with a live daemon attaches. A fresh probe at click time is not used: it could turn a click on 「Stop daemon」 into a start.
- Precedent for one state-following item and the disabled transitional states: SyncTrayzor (CanStart / CanStop), WireGuard (disabled while Activating), Rancher Desktop (a "starting" state line), Tailscale Linux systray (one of Connect / Disconnect).
- `MenuAction` gains `OpenMainWindow`, `ToggleDaemon`, `ToggleStartOnLaunch`; `StartDaemon` / `StopDaemon` leave the menu (their functions stay as the dispatch targets).
- LLM paths for every item: open = `window.showAll`; start = invoke `daemon_start` / in-page `connection.reconnect` (UI open — §6-4); stop = bus `daemon.stop`; start at sign-in = invoke `set_autostart` / `get_autostart` (existing, cdp); start daemon on launch = `settings.set` (§6-3); quit = invoke `quit_app`.
- Stale text to fix (U9): `tray/core.rs` header and `build_tray` doc ("No menu item for UI show·hide"), ADR-0229 Context ("The tray menu has no 「UI 보이기·숨기기」 item").

## 9-2. The stop-end "down" push carries the stopped daemon (S2-D5)
- Each flight end carries a monotonically increasing sequence number. The `DaemonOp` subscriber remembers the last sequence it applied and never re-applies it. A `watch` can coalesce two ends before the subscriber wakes: when the value it reads is more than one past the last applied, it applies only that latest end (identity-tagged) and then re-probes, which settles whatever the skipped end would have shown.
- For `Closed` / `Killed` it pushes "daemon X is down" with X = the stopped daemon's identity; other ends trigger a probe. Whatever the stop's origin (tray, bus `daemon.stop`, quit). This replaces the tray-only `AfterStop::ForceDown` branch.
- From one watch value the subscriber first applies the down push (or probe), then renders the menu — so the render sees the liveness that end produced, never a state between the two.
- Liveness carries identity: the probe reports the live daemon's pid and start time (`daemon_status` also returns the start time it read from `daemon.json`); `LivenessState` keeps the last observation with its identity and the suppression window with the identity it is for.
- The push for X is ignored when the last known live daemon is a different one (Y): it is about a daemon the tray is not showing. Otherwise it publishes down and suppresses `alive` observations of X only, for the existing window (5 s); an `alive` observation of any other identity passes at once and ends the suppression.
- So a window or tray start of daemon B while A's stop finishes cannot leave the item on 「Start daemon」 while B runs, and a flight end applied twice changes nothing.
- The transitional states of §9-1 stay.

## 10. `daemon.stop` on the shell side (R9)
- Registration: declared in the one shell declaration block (`layout/commands.rs` — "shell commands outside the layout also live here"), with a stop port on the ports struct; production = `DaemonClient::stop_daemon_with_reason(StopPlan::User, StopOrigin::Command)` (the one stop path, `daemon_client/shutdown.rs`). `CATALOG_VERSION` is bumped. Answer = `{ outcome, reason }` with the same words (`closed` · `killed` · `timeout` · `no_target`; snake_case reasons). Errors: none beyond the table's own.
- Handler kind: an async handler that awaits `stop_daemon_with_reason` on the client runtime (the kind `agent.spawnInto` uses). Not `offloaded_handler` + `stop_daemon_blocking`: that wrapper's debug assertion is a thread-name check that fires on the client runtime's blocking pool too (F10).
- `help`: tells the caller what to expect over the bus — the stop goes ahead, but the reply usually does not arrive: the daemon carrying it shuts down (it drains open seats and refuses — a cut or a refusal, not the outcome), and a caller inside one of that daemon's agents is ended with it. Read the result afterwards (`daemon_status` / the tray), do not retry on a cut.
- Removed: the frontend registration (`connectionCommands.ts` keeps `connection.status` · `connection.reconnect`), `shutdownDaemon` (`daemonControl.ts`), the `connection.stopCmd` text (en · ko), the invoke `daemon_shutdown` (its only caller was that registration — one surface, CLAUDE.md 「LLM-우선 제어」). The in-page cdp path `__engramCmd.run('daemon.stop')` goes away; the bus `daemon.stop` replaces it. `daemon.stop` becomes a reserved name for webview reports (`reserved_names` derives it from the shell declarations).
- `DaemonShutdownReply`: kept as the Rust answer type if the declaration macro can carry it; its ts-rs export is dropped once no TS file imports it (bindings gate).
- ★Reply delivery (UD1, default accepted)★: a bus caller reaches the shell through the daemon being stopped. The shell writes the reply after the flight ends, when that daemon is gone, so a bus caller gets a transport cut or the daemon's refusal/`TIMEOUT` instead of the outcome, and an agent caller is ended with the daemon. The stop itself happens (AC8 holds). The reply shape stays as fixed; it is observable only by in-process callers and tests.
- Tests that move: `connectionCommands.test.ts` `daemon.stop` cases → `tests/layout_commands.rs` (fake stop port: reply passthrough of each outcome/reason; no confirm); `daemonControl.test.ts` `shutdownDaemon` cases deleted; `commands/discovery.rs` reply-shape test moves with the type.

## 11. Data shapes
- Wire: the shell's command registration gains `daemon.stop` and the `window.showAll` reply gains `ui` (`"shown"` · `"building"`) with a declared `CONFLICT` (`args.ui = "failed"`) — catalog version bump. invoke `show_main_ui` returns the same shape (was no value). No protocol change.
- Persisted: the shell settings file may hold the new key `daemon.startOnLaunch` (additive; written only when set). No other persisted change.
- Shell ↔ own frontend (same build, not persisted): `ConnectionStatus` gains the last start failure cause, part of its change key (§6-1); `DaemonShutdownReply` as §10.
- Platform API: the detached launch returns the new process's identity (pid + start time) or "none"; a new Windows function checks a pid's image path and creation time (§6-2).
- In-memory: `UiHost` (phase · reveal · pending show with its strongest `Activation` · completion signal · exiting flag · build inputs); the start entry (serialization · admission lock with the `closed` flag, launch calls in flight and spawned, not-published identities · last failure cause); `DaemonOp` watch (op · start-token count · last stop end = sequence number, outcome, stopped identity); `LivenessState` (last observation with identity · suppression with identity); the last rendered menu state. Not persisted.
- Process args: `--hidden` keeps its meaning; `engram-tray.exe` takes no arguments.

## 12. Concurrency summary
- Lock order: `UiHost` holds a leaf lock — no window call, log or other lock under it. `build_ui` takes the layout lock only inside existing functions (no OS call under it — `state/placement.rs` header).
- The `Materialize` wait: `WindowHost::ensure_ui` is called by each `layout::apply` new-window path before the label is issued and before phase A, with no layout lock held, on the blocking-pool thread of an `offloaded_handler` / `targeted_handler` body (§5-4 · §5-5). It is the only new blocking wait in a command path; `open` / `open_at` never wait, so a `Materialize` cannot deadlock on the layout lock or on the client runtime's async workers.
- One build per process: the `Absent` → `Building` transition is the only start; show and hide requests during a build act on existing windows (§5-2).
- Show, hide and the completion job are main-thread steps, totally ordered (§5-2); no first-paint call is made under the `UiHost` lock.
- The one start: one ensure at a time process-wide; the serialization is held across the ensure's poll on a blocking worker (or the invoke's `spawn_blocking`), never on the main thread — setup and the tray handler only take the token there.
- Launch admission (§6-2): a leaf lock, taken by a start only for its two short steps around the platform launch call (re-check `closed` + count up; record identity + count down) and by Quit to set `closed` and read the count. No launch call, log or other lock under it. Quit waits on the main thread only for the count to reach zero (a condition signalled by the second step), which no main-thread work holds up.
- LLM show wait (§5-2): the bus `window.showAll` caller waits in its `offloaded_handler` body and invoke `show_main_ui` in `spawn_blocking` (it becomes async), like `Materialize`; the show itself is a main-thread post and the gate in `show_main_ui_no_steal` never waits. No wait on the main thread or on a client-runtime async worker.
- Check-item toggles: one worker queue per check item runs read → write → re-render as one operation; the re-render is a main-thread post.
- `DaemonOp` is written by the stopper's supervisor and the start tokens, read by the tray subscriber and `quit_app`; the menu render runs only on the main thread. `LivenessState`'s locks stay leaves (no `set_icon` / emit under them — ADR-0006).
- Settings: the tray check writes on a worker; the hook only posts to the main thread.
- Tray Quit during a build: §5-9. ⑨ still runs before any non-restored window exists (§5-5), so its boot-only contract holds.

## 13. Docs
- New ADR after review (decisions later work leans on): the app process owns daemon start (start at launch in every mode per setting; UI attaches only; explicit start requests go to the one serialized start); the setting `daemon.startOnLaunch`; the tray menu (Open main window, four-state daemon item, two check items); hidden boot builds no window; on-demand UI build with one entry, the request rules during a build, `Materialize`, `Failed`; `ExitRequested { code: None }` prevented; single-instance `--hidden` = no-op; quit vs a daemon still starting (spawn identity, kill of a not-yet-published daemon); the stop-end down push scoped to the stopped daemon; `engram-tray.exe`; `daemon.stop` on the shell table. Split into two ADRs if review prefers (start ownership + tray vs UI build).
- Amended by it:
  - ADR-0025 (replaced in substance): "the UI ensures once at boot" → "the app process starts the daemon at launch (setting); the UI only attaches". ADR-0024 C3 ("the UI must not ensure") returns in this form; ADR-0025's rejected alternative is re-engaged with the setting as the answer to its "UI on but no daemon" concern.
  - ADR-0021 decision 1 (explicit spawn moments: app launch per setting, the tray item, explicit start requests — no longer "opening the dashboard" or a window's boot connection) and its Consequences lines on `bootstrapDaemonIfNeeded`; decision 5 surface (`daemon_shutdown` gone; bus `daemon.stop`).
  - ADR-0350 decision 2 (「Reconnect」 still starts — now through the shell's one start), decision 3 and its Consequences ("`Exit` never kills" gains the not-yet-published exception — §6-2; S2-D7 may change more), decision 5 (main-only boot start → no window boot start).
  - ADR-0134 decision 4 (the start failure reason reaches the window through the shell's status, from any start).
  - ADR-0352 decision 2 (a published `DaemonOp` exists; the tray item shows Starting / Stopping disabled — display only).
  - ADR-0430 (and ADR-0271 if it fixes the launch signature): the detached launch returns the process id.
  - ADR-0283 decision 2 sentence ("In a `--hidden` boot, main is created hidden") and decision 5 (a runtime build failure does not end the app — `Failed`, §5-7).
  - ADR-0229: the 2026-10-04 note (restored pop-outs hidden by the end-of-setup hide) and Context (no UI item in the tray menu).
  - ADR-0302 decision 5 exceptions: an LLM's first UI open takes the foreground like a launch (UD2); a show requested during a `Hidden` build is applied at completion.
  - ADR-0299 (the spare is built at the end of the first UI build in a hidden boot).
  - ADR-0100 (exe list gains `engram-tray.exe`).
  - ADR-0344 decision 7 · ADR-0356 decision 4 and Consequences (the in-page `daemon.stop` / `daemon_shutdown` go; the bus `daemon.stop` replaces them).
  - ADR-0026: no decision text changes (Quit stays the real exit); its line "the tray menu (daemon on/off · UI show/hide · full exit)" now matches the menu again. Its Consequences line "ADR-0024 · 0025 (boot ensure) remain valid — now the merged app is the actor for that ensure/stop" is updated: 0025 is replaced; the app process is the only actor for start (at launch per setting, the tray item, explicit requests) and stop.
  - ADR-0373 decision 5 (the one serialized `ui.language` hook ends with tray `set_text`): the hook's tray step becomes a call to the one menu render (§9-1) with the current item state, so it never writes a fixed label.
  - ADR-0352 Consequences ("ADR-0350's other decisions hold: … boot start in the main window"): no window boot start any more (§6-4).
  - ADR-0037 D5 (`ensure_lock` kept until it is dead): fulfilled — `ensure_lock` is removed; the one start's serialization replaces it (§6-1). A status note, no decision change.
- ADR-0029: no wording fix needed (F9). Fix the `lib.rs` comment that cites it.
- `src/commands/connectionCommands.ts` header (cites ADR-0344 d7 · ADR-0345 d5 for keeping the three names off the bus) is rewritten for the two that stay; `src/api/agentClient.ts` "exactly one writer — `DaemonControl.start()`" of the connection error becomes the shell's status; `commands/discovery.rs` `ensure_lock` comment goes with the lock.
- `docs/reference/architecture.md`: 「Windows」 "the shell creates it at boot at the saved position" → "at boot, or at the first UI open after a `--hidden` boot (`ui_host`)"; the daemon start owner (app process at launch; windows attach); crate dependency diagram: add `tray-launch ─▶ workspace deps 0`.
- `CLAUDE.md` 「모듈」 gets the new crate (main writes it — Korean instruction file). qa binding 「모듈별 명령」 gets `cargo test -p engram-dashboard-tray-launch`.
- `docs/reference/failure-reporting-conventions.md` 「Exceptions」: the `engram-tray.exe` launcher failure (exit code only — std only, no box possible) is listed (§9).
- `docs/tracking.md`: T-85 closes with this change (no window starts the daemon); T-160 is this topic's open-decision entry.

## 14. Test plan
qa binding rows: Rust source (full regression) · frontend `src/**` (full regression + GUI) · Tauri command / IPC reply change — `daemon_shutdown` removed, `ConnectionStatus` field (full regression + GUI) · `src-tauri/src/daemon_client/shutdown.rs` (`DaemonOp` published by the stopper — full regression + shell real-daemon lane `stop_smoke`) · platform crate `spawn` (full regression + the ignored real-launch tests `real_wmi_*`) · `.claude/skill-bindings/qa.md` edit (full regression). No claude · codex lane path is touched.

Automated (`cargo test -p engram-dashboard --test lib_unit` unless noted):
- `UiHost` core: request × phase table of §5-2 (four requests × four phases, plus the exiting flag overriding all); one build start under concurrent requests; a show during a `Launch` build runs today's show path on the existing windows and keeps nothing; a show during a `Hidden` build is applied once at completion with the strongest `Activation`; a hide during a `Hidden` build clears it; a request after the completion job takes the `Built` path. `window.raise`'s `ShowAllThenRaise` goes through the same gate (in `Failed` it skips the dead main).
- LLM show wait (bus `window.showAll` and invoke `show_main_ui`, both outcomes each): `ui: "shown"` after `Built`; error `CONFLICT` with `args.ui = "failed"` (invoke: `Err` with the sentence), no box, after `Failed` — also when the build fails during the wait; `ui: "building"` when the deadline passes first; the main-thread gate never waits (seam: the gate called with a build in progress returns at once); a tray click and a relaunch never wait. `tests/layout_commands.rs`: the `window.showAll` declaration lists `CONFLICT` and the new `ui` field; catalog version bumped.
- Failure: `Failed` is terminal — a second `Show` / `Materialize` does not build again; `Materialize` answers `Err` at once; box decision (person's first open with a missing runtime → no shell box; other cause → one box; first failure from `NoSteal` / `Materialize` → no box and the next `TrayClick` shows the restart box; later `TrayClick` → one box per open, none while one is open); usage marks restored.
- Exiting flag: set at `quit_app` entry and at `ExitRequested { Some }`; afterwards no build starts and no box is shown; a relaunch or tray click handled during quit does nothing; `open_restored_popouts` skips its model removal when the flag is set.
- `build_ui` order through seams (extends the `open_boot_windows` tests): main → pop-outs → titles → resync → restore attach → completion job → spare; pop-outs held iff `Launch`; main failure stops before pop-outs.
- Boot plan per mode × setting (§4 table + §6 as a pure function): start or attach-only; no window boot start in either mode.
- Exit decision: `None` → prevent, no marker; `Some(0)` · `Some(1)` → proceed + markers. Single-instance argv decision.
- Materialize: each new-window path calls `ensure_ui` before label issue (dock `Reuse` included, before `reuse_source_window`), and never while the layout lock is held (seam host that asserts the lock is free when `ensure_ui` is called); a timeout returns `Err` and never reaches phase A (no `prepare_detached_view`, no resync, no prewarm claim); `restore.answer` accept materializes before the coordinator; invoke `restore_answer` waits for `Built`. Handler kinds: every verb reaching `open` / `open_at` is `offloaded_handler` or `targeted_handler`.
- The one start (seam spawner + manual clock): token required (type-level); two concurrent starts spawn once; the second attaches; `Starting` shows from the dispatching thread before the worker runs and clears on success and failure. The launch start retries up to 4 attempts (150 · 300 · 600 ms) and stops retrying once admission is closed.
- Start failure cause (routing actor, in-memory link): a cause change with `(state, band)` unchanged still emits; the cause is written before the boot-hold end; a new start attempt clears it; a connect clears it; no other writer than the actor.
- Launch admission: a start admitted before Quit closes it is waited for and its identity recorded; a start reaching the launch after Quit closed it spawns nothing — for each queue point (launch start and its retry, tray Start worker queued on the blocking pool, a request start queued behind the serialization); the count drops only after the identity (or none / failure) is recorded; a launch pending past 10 s logs the warning once.
- No spawn from UI paths (counting spawner): `daemon_connect`, `discover_daemon`, `daemon_ensure` and the link's redials never call the spawner; only the one start does. Frontend: the boot effect never invokes `daemon_start` (it invokes `daemon_ensure`); 「Reconnect」 and `connection.reconnect` still invoke `daemon_start`; `connectionError` follows the status's cause.
- Boot band hold: held until the launch start answers (fails, or its attach answers), any handle connects, or the cap; setting off → no hold.
- Spawn identity (fake platform): our own daemon is accepted when its image path differs only in spelling (case, 8.3, junction) and when its creation time equals the "`Create` returned" instant; a reused pid (the child ended, another program took the pid — other image path, or created after `Create` returned) yields "none" and is never killed; a WMI failure on return yields "none"; a stale `daemon.json` never matches; a record with our pid and start time 0 counts as published; a published matching record, or the link attaching to that daemon, clears the not-published entry.
- Quit (manual clock, seam client): admission is closed first, then in-flight launch calls are waited for (a log line before the wait); step 2 re-reads `daemon.json`: a record naming another daemon, an absent file, a 0-byte file and a partial (unparseable) record each → kill of the recorded not-published live identity; a record naming it (incl. our pid with start time 0) → no kill; a real I/O error (incl. os error 32 from a third party's narrow-share open) → no kill, straight to the `Exit` stop; a published live daemon gets the `Exit` stop; no fixed cutoff remains.
- `DaemonOp` stopping: the supervisor shows `Stopping` for a flight's life (all origins) and clears it on outcome, expiry and task failure; joiners do not change it; the flight end carries id, outcome and the stopped identity.
- Stop-end push (§9-2, pure `LivenessState` core): a `Closed` end for A while the last live identity is B → ignored; for A while A is shown → down + suppression of A only; an alive of B during A's suppression passes; the same sequence twice → applied once; two ends coalesced (sequence +2) → the latest applied, then a probe; `Timeout` / `NoTarget` → probe; the push is applied before the render of the same watch value.
- Tray menu (pure, `tray/core.rs` · `ui_text.rs`): `(liveness, DaemonOp) → DaemonItem` table (four states); labels of every item and state exist and differ in en and ko; dispatch (item × `DaemonOp` → start / stop / no-op); render keeps the state on a language change and the language on a state change; `MenuAction::ALL`, ids and order of §9-1.
- Setting: the key's schema row (choices `"true"` · `"false"`, default `"true"`, the description names the strings); its hook fires on a changing set and reset of that key only; the tray check follows the hook; the launch reads the effective value. Check-item click (seam with a pre-flipped mark, as muda does): it writes `!effective`, and the mark is re-rendered from the effective value after a successful and after a failed write; a failed write shows one box; two clicks queued before the first write finishes apply two toggles (the value ends where it started).
- Person-initiated failure boxes (seam box port): tray Start failure with no window → one box per click; with all windows hidden (after X) → one box; with a visible window → no box (band); setting write failure → one box; a start refused by closed admission → no box; the box is opened after the token and the serialization are released (non-blocking port).
- `tests/layout_commands.rs`: `daemon.stop` declaration (help present, catalog, async kind), reply passthrough via a fake stop port, webview report of `daemon.stop` refused as reserved.
- Platform crate (`cargo test -p engram-dashboard-platform`): the unix launch returns the child's pid and start time; the Windows identity check rejects a pid whose image is another exe or whose creation time is later than the given instant; the ignored real WMI launch returns an identity naming the daemon exe.
- Frontend: `connectionCommands.test.ts` keeps two commands; `daemonControl.test.ts` without `shutdownDaemon` and without the cause write; `clientFactory.test.ts` boot attach-only.
- `cargo test -p engram-dashboard-tray-launch`: sibling path resolution, `--hidden` argument.
- Shell real-daemon lane: `stop_smoke`.

GUI (qa-verify, release build — daemon restart scenes are release-only; isolated data folder with a saved layout of main + 2 pop-outs):
| Scene | Checks |
|---|---|
| G1 hidden boot (AC1 · AC2) | setting on, no daemon: no `msedgewebview2.exe` in the app's descendant tree; tray built; daemon pid alive; the item read 「Starting daemon…」 then 「Stop daemon」 (render log). |
| G2 shell link (AC2) | daemon log: the shell's registration on `LinkUp`; a shell command (`window.list`) answered from an agent's `engram` CLI (an agent left from a prior normal launch — one claude turn, qa announces; fallback = the daemon log line). |
| G3 first open (AC3) | relaunch-equivalent and tray click: main + 2 pop-outs at saved places, first paint as a visible boot, spare built after. Tray click is a native click — [unknown] whether qa-verify can drive it; relaunch calls the same function and is the automated proxy. |
| G4 relaunch (AC4) | from G1, launch without `--hidden`: UI shows, one `engram-dashboard.exe`. |
| G5 survival (AC5) | G1 left 5 min: alive. After opening, main X: alive, windows hidden. Pre-UI `window.create` then close that pop-out: alive. |
| G6 memory (AC6) | below. |
| G7 tray entry (AC7) | UI open → run `engram-tray.exe`: window count and visibility unchanged. From nothing → `engram-tray.exe` = G1. |
| G8 stop (AC8 · AC11) | G1 + `daemon.stop` from an agent's CLI: daemon gone, tray icon down, item 「Start daemon」, app alive, still no webview. Then the first UI open (tray click / relaunch): main shows band ① with 「Reconnect」 and no new daemon pid appears — the new build path, where an implicit start could come back. |
| G9 regression (normal launch) | the daemon starts once (one spawn in the shell log, none from a window); first paint; restore modal after a crash copy; X hides all; tray click shows all. |
| G10 tray menu (AC9) | proxy = the render log line (item · state · enabled · lang): G1 boot → Starting then Stop; bus `daemon.stop` → Stopping then Start; `settings.set ui.language ko` → Korean labels of the same state. Native menu (order of §9-1, check marks, click behavior) = one manual check with a screenshot — the native popup is not cdp-clickable. |
| G11 setting off (AC10) | `settings.set daemon.startOnLaunch false` (check mark clears), quit (daemon stopped), `--hidden` launch: no daemon, gray icon, 「Start daemon」; normal launch: band ① in main; set it back `true`: check mark set. |
| G12 reopen after stop (AC11) | normal launch, tray 「Stop daemon」, X, tray click: windows show band ①; no daemon process appears. |
| G13 quit during start (AC12) | debug build may be used for this scene only (slow publish): launch with no daemon and quit at once: no daemon process remains; app log shows the not-published kill or the `Exit` stop. |

AC6 memory method: release build, same data folder and saved layout for both runs. Launch per qa (`launch-detached.ps1`, take its `PID=`) with `--hidden`, idle 30 s, then sum `WorkingSetSize` over the app process and all its descendants (recursive `Win32_Process.ParentProcessId` walk from that PID — the WebView2 browser and its renderer/GPU children); the daemon is WMI-spawned and not a descendant, so it is excluded. Report app-only, WebView2-sum and total, median of 3 runs. Before = a build of the merge-base with master (`1c64af51`); after = the change. Also record the after-build total right after the first UI open (expected near the before number).

## 15. Implementation units
Each unit ends with its qa rows green. File overlap → sequential.
1. U1 — exit policy (§7) + single-instance argv (§8). `lib.rs` only, pure decisions + tests.
2. U2 — `UiHost` + `build_ui` extraction; normal boot calls it; behavior unchanged. `lib.rs` · `ui_host.rs` · `state/placement.rs`.
3. U3 — daemon start ownership (§6 · §6-1 starting half · §6-2 capture · §6-3 key and launch read · §6-4): platform launch returns the pid; the one start with tokens, serialization, spawn identities and the failure cause; the launch start in every mode; windows attach only; the link loses its spawn; the boot hold tied to the launch start. Normal launch behavior changes here (G9). Platform `spawn.rs` · `spawn/wmi.rs` · `process.rs` · `discovery/mod.rs` · `daemon_client/*` · `commands/discovery.rs` · `tray/mod.rs` (`spawn_daemon_action` calls `discovery::ensure_daemon` directly today) · `settings/*` · `lib.rs` · frontend `App.tsx` · `api/*` · `ConnectionNotice.tsx`.
4. U4 — hidden boot (§4 · §5-6), show and hide through `UiHost` (§5-2), pop-out hold by reveal (§5-3), `Failed` (§5-7), exiting flag (§5-9). `lib.rs` · `ui_host.rs` · `state/placement.rs` · `tray/actions.rs` · `tray/mod.rs`.
5. U5 — Materialize for pre-UI window-creating commands with per-caller deadlines, `ensure_ui` before label issue and phase A; `window.create` re-plugged; invoke `restore_answer` waits (§5-4 · §5-5); the LLM show wait and its reply shape for bus `window.showAll` and invoke `show_main_ui` (§5-2). `ui_host.rs` · `layout/apply.rs` · `commands/layout.rs` · `commands/popout.rs` · `layout/commands.rs` · `commands/state.rs` · `commands/tray.rs`.
6. U6 — tray: menu of §9-1 with the render function, the setting check item and its hook (§6-3), supervisor-owned `Stopping` and the flight end (§6-1), the stop-end push with its sequence (§9-2), quit (§6-2 — closing admission, the re-read, the kill), the person-initiated failure boxes (§6-3 · §9-1). `daemon_client/shutdown.rs` · `daemon_client/mod.rs` · `tray/*` · `ui_text.rs` · `discovery/mod.rs` (status start time) · `commands/settings.rs` · `lib.rs`.
7. U7 — `daemon.stop` move (§10). `layout/commands.rs` · `commands/layout.rs` · `commands/discovery.rs` · `lib.rs` · frontend files · i18n · bindings.
8. U8 — `engram-tray` crate + release script + CI version gate + workspace member (§9). Files disjoint from U1–U7; may run in parallel.
9. U9 — ADR(s) and doc edits (§13, the stale texts of §9-1); comments anchored to the new ADR land with the code units.
Order: U1 → U2 → U3 → U4 → U5 → U6 → U7; U8 any time; GUI QA after U7 (+U8). U6's quit step 3 lands with today's `Exit` behavior; S2-D7's answer, if it changes `Exit`, is a delta to U6.

## 16. Decisions

### User decisions 2026-12-03 (session 2) — applied in this revision
- S2-D1. Requests during a UI build get no special handling: they act on the windows that exist; later windows follow the build's reveal (§5-2). Removed: hide record, hold withdrawal by check, register-then-check, pending hide intent. Kept: one build per process, show-merge for a `Hidden` build. Known limit written (§5-2).
- S2-D2. The app process owns daemon start: start once at app process start in every launch mode when the setting is on; the UI never starts or stops the daemon on its own; opening the UI never starts it (§6 · §6-4). UD4 is moot.
- S2-D3. Setting "Start daemon on launch", default on: tray check item, settings key with the LLM path on the existing settings commands, en · ko (§6-3); settings screen — C1.
- S2-D4. Tray menu exactly as §9-1 (labels, four daemon states, order, left click = Open main window).
- S2-D5. The stop-end down push carries the stopped daemon's identity, is ignored when the known live daemon differs, and is consumed once (§9-2).
- S2-D6. Quit vs a daemon still starting: identity captured at spawn; published → graceful; spawned, not published → identity-checked kill; launch call in flight → wait for it (Quit first closes launch admission); `START_WAIT_CUTOFF` removed (§6-2). Follow-up decision (user, 2026-12-03, after a convention check — Bazel): keep this pid-kill design with its accepted residuals; no "stop marker" alternative.
- S2-D8. UD3: `Failed` terminal; tray and daemon keep working; person-initiated opens show the restart box; Tauri's own WebView2 modal = known limit (§5-7).
- S2-D9. H5: a first failure caused by an LLM / bus request shows no shell box; the caller gets the error; the next person-initiated open shows the restart box (§5-7).
- S2-D10. H1–H4 keep the provisional designs (below, now decided).
- Earlier (2026-12-03, session 1): UD1 (a) accepted — `daemon.stop` over the bus keeps R9's reply shape although a bus caller usually gets a cut or refusal instead of the outcome (§10); UD2 (a) accepted — an LLM's first UI open (`window.showAll` / invoke `show_main_ui` with no window) shows the windows at first paint and takes the foreground like a launch (an ADR-0302 exception, §13).

### Hold — awaiting the user
- S2-D7. Quit vs a ready daemon that does not stop in time, or whose stop request was not delivered. Today: `Exit` = 3 s graceful + 1 s, never kills — a request that could not be delivered (dial failure) leaves the daemon running after Quit; a delivered but slow stop lets it exit on its own later (only a hung daemon remains).
  - Default (proposed, **awaiting the user**): `Exit` reuses the `User` plan's kill rule within `Exit`'s bound — graceful first; if the daemon is still alive at the graceful bound, or the stop request could not be delivered, kill with the same checks as `User`: only the identity resolved at flight start, never with `start_time == 0`, and never on a no-target outcome (`NoTarget` and its reasons — dead pid, broken record, a newer daemon: ADR-0343 / ADR-0356 keep a newer daemon running). Note `Exit`'s grace is 3 s against `User`'s 10 s, so a daemon that needs longer to shut down cleanly is killed sooner on Quit than on 「Stop daemon」. Precedent: Ollama app — terminate, kill after 5 s; SyncTrayzor — kill after 2 s.
  - Quit joining a running stop (tray 「Stop daemon」 or bus `daemon.stop`, `User` plan, already in flight): at Quit's own bound Quit kills the identity the joined flight resolved, with the same checks, and reserves time for that kill inside Quit's 4 s (the kill is started early enough to finish before the bound), instead of exiting while the joined flight still owns its 10 s grace.
  - Unix: the kill stays behind a real-process test that pins what happens to agents after a daemon kill on unix (unverified today — F16); until that test exists, unix keeps "never kills" for `Exit`. Windows: agents end with the daemon's Job (F16).
  - What a kill does to agents (F16): on Windows the agents end with the daemon either way — they sit in a `KILL_ON_JOB_CLOSE` Job the daemon owns, and a graceful stop ends them too (`kill_agents` ignored). The difference is the daemon's own orderly shutdown (exit broadcasts, its shutdown steps) that a kill skips. On unix a killed daemon runs no group-owner drop, so whether its agents end is not verified.
  - Alternative: keep "never kills" (today) — a stuck or unreachable daemon outlives the app.

### Decided holds (S2-D10 · S2-D9)
- H1 (decided: current design). A show requested during a `Hidden` build runs today's show path on windows that were built unheld, so a window can appear for a moment before its content paints (ADR-0299 decision 3). Electron's docs allow show-immediately with a background color for heavy apps.
- H2 (decided: current design). In tray-only mode LLM layout commands still resubscribe agent output for model windows with no channel (§5-6 note).
- H3 (decided: current design). A launch start that fails (e.g. an unwritable data folder) is logged; the tray icon stays gray; the cause shows under band ① when the UI is opened (§6-1 · §5-8). Matches the failure-reporting convention (no box for a failure the user did not start at that moment).
- H4 (decided: current design). A bus `restore.answer` accept before the UI exists has under 2 s left for a cold `Materialize`, so in practice the first pre-UI accept answers "retry" (nothing changes; the retry succeeds). GUI scenes expect it.
- H5 → S2-D9.

### Conflicts found while applying the decisions (reported, not decided)
- C1. S2-D3 asks for the setting on "the settings screen" too; there is no settings screen (ADR-0372 — settings change through the LLM settings commands; a language picker screen was deferred by the user). This revision ships the tray item and the settings key; a screen item waits for a settings screen.
- C2. S2-D2 says the UI never starts the daemon. Three explicit start requests exist today and are kept, executed by the shell's one start: the band 「Reconnect」 (main), the LLM in-page `connection.reconnect` and cdp `__ENGRAM_DAEMON__.start()` (ADR-0350 decision 2; S2-D3 itself names "UI/LLM explicit start paths that exist today"). If the literal reading is wanted, they become attach-only and band ① points to the tray item.
- C3. S2-D4 lists 「로그인 시 시작」 and 「Engram 종료」 as existing labels; today's ko labels are 「부팅 시 자동 시작」 and 「완전 종료」 (en labels match). This revision changes the ko labels to the decided text.
- C4. S2-D6 names ADR-0026 for the "Exit never kills" amendment; that rule is ADR-0350 decision 3 (and its Consequences). §13 amends ADR-0350; ADR-0026 needs no text change.

### Main decided (default)
- M1. The launch start runs in both boot modes at one setup site, after the tray and the observer; setting off = attach only.
- M2. One start entry for every start (launch, tray, explicit request): token, process-wide serialization (replaces `ensure_lock`), spawn identity record, failure cause; the link keeps no spawn path.
- M3. `UiHost` managed in the builder, captures setup's instances, read only by show/hide paths, the bus window port, `restore.answer` (bus and invoke) and the run callback.
- M4. One `build_ui` for boot and runtime (main thread vs worker); cost: the runtime-worker case of the static main is unmeasured.
- M5. Restore ports stay attached inside `build_ui` after ⑨; invoke `restore_answer` waits for `Built`.
- M6. Pre-UI window-creating commands materialize the UI hidden first (alternative `CONFLICT` rejected, §5-5); cost: WebView memory once an LLM opens a window.
- M7. Hidden builds do not hold pop-outs (replaces hold + withdraw); removes ADR-0283 known limit ③.
- M8. Usage interest: hidden boot marks model windows hidden; a `Launch` build marks them visible first and restores the marks on failure.
- M9. `ExitRequested { code: None }` always prevented; spare marker on `Some` + `Exit`; `UiHost` exiting flag at `quit_app` entry and on `Some`; `open_restored_popouts` skips its model removal once exiting. Cost: a future main destroy would leave a windowless app (tray still there).
- M10. Single-instance: `--hidden` = no-op, else `TrayClick` show.
- M11. During a build, show and hide act on existing windows; only a `Hidden` build keeps a pending show (strongest `Activation`), applied by the one main-thread completion job; a hide clears it.
- M12. Runtime builds only on a worker; handlers only post. `Materialize` callers = `offloaded_handler` / `targeted_handler` bodies only (`window.create` re-plugged); no thread-name assertion.
- M13. `Materialize` deadline per caller (seat deadline − hop margin − the caller's own work); give up before changing anything; the wait sits in `WindowHost::ensure_ui` before label issue and phase A.
- M14. The boot band hold is tied to the launch start; no re-arm on a later UI open.
- M15. `DaemonOp` (`Idle | Starting | Stopping`) in `DaemonClient`, display only (ADR-0352 decision 2 behavior kept); `Stopping` owned by the stopper's supervisor and cleared on every end; the flight end carries the stopped identity.
- M16. Daemon item click acts on the last rendered item, no-op while an operation runs; no fresh probe.
- M17. One main-thread render of every menu item from (language, item, checks).
- M18. The start failure cause travels in the shell's connection status (one writer); the frontend no longer records it.
- M19. Spawn identity is established inside the platform crate with the launch (Windows: image path + creation time not later than `Create`'s return; unix: start time read before reaping); "none" is never killed. The Windows image check compares by file identity (or case-insensitively after canonicalizing) and the "`Create` returned" instant is read with the precise system clock. Quit closes launch admission under one lock before it waits, re-reads `daemon.json` before any kill, kills when the record does not name the identity (absent, empty or unparseable included) and skips the kill only on a real I/O error. Precedent: Bazel's start-time-checked kill of a server it cannot reach. Class decided by the user on 2026-12-03 (keep the pid-kill design; residuals (a)–(c) of §6-2 accepted).
- M24. The launch start retries like today's window boot start (4 attempts, 150 · 300 · 600 ms), each attempt through launch admission.
- M25. A hung launch call warns after 10 s; no cutoff (S2-D6).
- M26. Stop-flight ends carry a sequence number; coalesced ends → apply the latest, then probe.
- M27. Person-initiated failures follow failure-reporting rule a: tray Start failure with no visible window (hidden counts as not visible) and a setting write failure → one non-blocking native box, opened after the start token and serialization are released; with a visible window → the band; a start refused by closed admission → no box. The `engram-tray.exe` launcher is a recorded exception (exit code only).
- M20. `engram-tray` = separate std-only crate; sibling path; failure = exit code only; joins the CI version gate.
- M21. `daemon.stop` in the shell declaration block, async handler, help says the reply usually does not arrive; frontend registration, `shutdownDaemon`, `daemon_shutdown` invoke and its text removed.
- M22. Per-label window actions before the UI exists keep today's answers; only the show family builds. An LLM `window.showAll` / invoke `show_main_ui` before the UI exists waits for the build outcome with the `Materialize` bound and answers `ui: "shown" | "building"` or `CONFLICT` (`args.ui = "failed"`); invoke `show_main_ui` becomes async; `window.raise`'s show-all goes through the same `UiHost` gate.
- M23. The setting is a choice `"true"` | `"false"` row in the existing schema table; a check click enqueues one toggle (read → write `!effective` → re-render, serialized per item) and the mark is always re-rendered from the effective value.

## 17. Risks
- Building the static main from a worker at runtime is unmeasured (§5-4) — first GUI check in U4; fallback = post the build as one main-thread job from the top of the event loop.
- Tray click → first paint is several hundred ms later; whether Windows still lets that show take the foreground is unknown (GUI). Single-instance relaunch has the same gap today for a hidden UI.
- `Materialize` on a large saved layout can use up a caller's deadline (§5-5): the LLM gets "retry" while the UI finishes building; the retry succeeds.
- `daemon.stop` reply loss (UD1).
- A launch call that never returns (a hung WMI service) makes Quit wait with it (§6-2 has no cutoff by decision); it is logged after 10 s and again when Quit starts waiting; the user can end the process.
- WMI can fail on its return after it created the process (no `ProcessId`): that daemon has no identity, so a Quit before it publishes leaves it running (§6-2).
- Quit's kill of a not-yet-published daemon can race its publication by microseconds; the daemon is empty then (§6-2 residual (b), accepted).
- Windows pid reuse by another Engram daemon of the same exe while WMI `Create` is pending passes the identity check (§6-2 residual (a), accepted — the same class Bazel accepts).
- Quit with a ready daemon that does not stop: S2-D7 open; until decided, today's residual (the daemon may outlive the app).
- Normal launches change behavior in U3 (no window boot start; one shell start): a regression there shows as "daemon not started" in every window — G9 covers it.
- In tray-only mode with no daemon the LLM has no start path (§6-4).
- `prevent_exit` on `None` turns any future "destroy main" bug into a windowless resident app instead of an exit.
- The menu follows liveness probed every 3 s; between a probe and an external daemon start or death the label can lag (a stale click is harmless, §9-1).
- The tray-launch crate adds a release artifact; the release gate (`$ExpectedExes`) catches a missing one.

## 18. Review record
- Pending.
