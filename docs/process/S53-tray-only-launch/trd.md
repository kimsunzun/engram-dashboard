# TRD — Tray-only launch without loading the UI (S53)

- Status: draft 0.1 · 2026-12-03 · canonical ADR: none yet — written after the PRD+TRD review (§13) · PRD: `prd.md` 0.2 (approved; R1–R9 · AC1–AC8 fixed).

## 1. Scope and relation to the PRD

| PRD | Where |
|---|---|
| R1 no WebView window in a `--hidden` boot | §4 |
| R2 tray + daemon ensured + shell link up in that boot | §4 · §6 |
| R3 first UI open builds main + saved pop-outs like a launch, then the spare | §5 |
| R4 survive zero windows, exit only on explicit quit | §7 |
| R5 unchanged behavior once windows exist | §5-1 (phase `Built` = today's code path) |
| R6 user-startable tray-only entry (D1 = `engram-tray.exe`) | §9 |
| R7 `--hidden` relaunch while running = no-op | §8 |
| R8 show-UI reachable by the LLM on the existing surface | §5-2 (`window.showAll` · invoke `show_main_ui`) |
| R9 `daemon.stop` on the shell side of the bus | §10 |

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

## 3. Module boundaries

| Module | Change |
|---|---|
| `src-tauri/src/ui_host.rs` (new) | `UiHost`: whether the WebView UI exists, and the one entry that builds it (`build_ui`). Pure phase/merge core + a thin Tauri shell (ADR-0012 seam for tests). |
| `src-tauri/src/lib.rs` | Setup split by boot mode (§4); the window-building block moves into `build_ui`; `run` callback exit policy (§7); single-instance callback (§8); invoke list loses `daemon_shutdown` (§10). |
| `state/placement.rs` | `restore_windows` takes the reveal mode instead of `boot_hidden`: pop-outs are held for first paint only when revealing (§5-3). `open_static` / `build_static` reused as they are. |
| `tray/actions.rs` · `tray/mod.rs` · `tray/core.rs` · `ui_text.rs` | `show_main_ui` asks `UiHost` first (§5-2). The tray Start action is reachable from setup (§6). Menu change (§9-1). |
| `commands/layout.rs` · `layout/commands.rs` | Pre-UI window-creating calls materialize the UI hidden first (§5-5); `daemon.stop` declared in the shell table with a stop port (§10). |
| `commands/discovery.rs` | `daemon_shutdown` invoke deleted (§10). |
| Frontend | `daemon.stop` registration, `shutdownDaemon`, the `connection.stopCmd` text (en · ko) and their tests deleted (§10). `bootstrapDaemonIfNeeded` unchanged. |
| `crates/engram-dashboard-tray-launch` (new crate) | bin `engram-tray`; std only, no workspace or Tauri dependency (§9). ★Adding a crate is reported to the user (CLAUDE.md).★ |
| `scripts/build-release.ps1` | builds and ships `engram-tray.exe` (§9). |

Untouched: daemon, protocol, agent, transport, command crates; wire formats; persisted formats.

## 4. Boot split (R1 · R2)

`hidden` = `--hidden` in argv (unchanged parse). The builder phase (plugins, managed state — ADR-0102) is identical in both modes; `UiHost` is managed there too, before any window.

| Setup step | Normal boot | `--hidden` boot |
|---|---|---|
| spare paint gate · webview folder · saver · settings writes · theme control · liveness · output plane · view bridge · `DaemonClient` + command table | yes | yes (same order) |
| `build_ui(Reveal::Launch)` = ⑧ main · ⑨ pop-outs + theme push · titles · ⑩ resync · restore ports attach · spare build | yes, on the main thread inside setup; main failure → exit 1 (ADR-0283, unchanged) | **no** — `UiHost` stays `Absent` |
| mark every model window hidden in usage interest | no | yes (§5-6) |
| tray + liveness observer | yes | yes |
| shell daemon start + attach | no (frontend does it, F2) | **yes** (§6) |
| final `hide_main_ui` | — | **deleted** (nothing to hide) |

Normal boot keeps today's order except that the spare build moves from after the tray into the tail of `build_ui` (it already runs on a worker and the tray does not look at windows).

## 5. UI presence and the one build entry (R3 · R5 · R8)

### 5-1. `UiHost` state
- Phases: `Absent` → `Building` → `Built`; a failed build returns to `Absent`. `Built` is terminal for the process (the UI is never freed — PRD non-goal), so every code path that runs today runs unchanged once `Built` (R5).
- Held with it: the pending show (the strongest `Activation` requested while `Building`) and a completion signal waiters can block on with a bound.
- Readers: `tray::actions::show_main_ui` (all show paths), the bus window port (`OwnedWindowHost::open` / `open_at`), the bus `restore.answer` handler, setup. Nothing else reads it — per-window commands keep reading the OS window table as today.

### 5-2. Requests
| Request | From | `Absent` | `Building` | `Built` |
|---|---|---|---|---|
| `Show(TrayClick)` | tray left click · single-instance relaunch | start `build_ui(Reveal::Launch)` | remember the show | today's show path |
| `Show(NoSteal)` | bus `window.showAll` · invoke `show_main_ui` | start `build_ui(Reveal::Launch)` (focus = UD2) | remember the show | today's show path |
| `Materialize` | pre-UI window-creating command (§5-5) | start `build_ui(Reveal::Hidden)`, wait | wait | return at once |

- A remembered show is run after the build completes, through today's show path on the main thread. A `Launch` build needs none (its first-paint gate shows the windows).
- `window.hideAll` · tray hide before the UI exists = no-op (nothing to hide), as today with zero windows.
- The show reply (`window.showAll` → main is foreground) is `false` while the build runs — a plain fact, as for a window waiting for first paint.

### 5-3. `build_ui(reveal)` — the one sequence
Order (today's setup ⑧ → spare, moved as one block): ⑧ main from the config declaration at the saved placement (`open_static` / `build_static`) → ⑨ saved pop-outs + one theme push (`open_restored_popouts` — still boot-only: it runs once per process, before any other window can exist) → OS titles (`sync_titles`) → ⑩ subscription resync → restore coordinator ports attached → spare build.
- `Reveal::Launch`: main and pop-outs are held for first paint and shown by the first-paint gate, exactly like a visible boot today.
- `Reveal::Hidden`: main built hidden with `focused(false)` (today's `--hidden` main); pop-outs are **built unheld** instead of today's "hold, then withdraw with `hide_main_ui`" (the `lib.rs` setup comment tagged F13). The withdrawal only worked because setup ran on the main thread ahead of any first-paint show; from a worker it would race the first-paint notice. This also removes ADR-0283 known limit ③ (a hidden-boot pop-out flashing and taking the foreground for ~0.3 s).
- The restore ports stay attached after ⑨ (F1's ordering contract holds in both callers).
- Main failure: the caller decides — boot setup exits (ADR-0283); a runtime build applies §5-7.

### 5-4. Threads
- Boot (normal): `build_ui` runs inside setup on the main thread, as today.
- Runtime: `build_ui` runs on a `spawn_blocking` worker, the same way the spare is built (`commands::spare` — "building inside a synchronous IPC handler deadlocks on Windows"). Window builders and setters from that thread are posted to the main thread by Tauri. The tray handler, the single-instance callback (a main-thread window procedure) and main-thread jobs (`on_main_thread`) only post the request; they never build or wait.
- `Materialize` waiters block only on threads that may block (the bus handlers are offloaded — `offloaded_handler` · `blocking_handler` contract); a debug assertion forbids the main thread and the client runtime thread, like `stop_daemon_blocking`.
- [unverified — GUI] building the static main window from a worker thread at runtime. The spare and runtime pop-outs are built that way today; main differs only in being built from its config declaration.

### 5-5. Window-creating commands before the UI exists
Shell paths that create an OS window: the bus window port (`window.create`, a slot or tab moved or docked to a new window — `layout::apply` `create_window` · `move_slot` · `open_new_window`, all through `WindowHost::open` / `open_at`) and a restore accept (`RestoreWindows::open_hidden`). Before the UI exists they first run `Materialize` (= today's `--hidden` boot state: main + saved pop-outs hidden), then proceed unchanged.
- Why: a window opened before ⑨ would be opened again by ⑨ (its label is in the model), fail, and be removed from the model while its OS window stays (F1). Materializing first also keeps main in the window table for the rest of the process, so the last-window exit of F3 cannot be reached (§7).
- Bound: the wait is shorter than the daemon seat deadline (7 s) minus the hop margin; past it the port returns `Err` ("the UI is still being built") and the command fails with its usual code without changing the model. The build continues.
- `restore.answer` with `accept = true` from the bus materializes first (the ports are attached inside `build_ui`); `accept = false` needs no window. The invoke `restore_answer` can come only from a webview, so the UI exists.
- Per-label window-state actions (`window.show` · `window.raise` · `window.maximize` …) before the UI exists keep today's "no OS window" answers; the LLM opens the UI with `window.showAll` first.

### 5-6. Usage interest
Model windows with no OS window count as visible (`daemon_client/usage_interest.rs` header), which would keep the daemon usage subscription on in tray-only mode. The hidden boot marks every model window hidden (`usage_window_visibility(label, false)`, before the link comes up). A `Launch` build marks the model windows visible before building (show order: interest first, OS after — `for_each_ui_window`). A `Hidden` build leaves the marks; a later show clears them through today's show path.

### 5-7. Runtime build failure (main could not be created)
ADR-0283 (exit 1) stays for a normal boot. For a runtime build (UD3 — default shown): log the error, return `UiHost` to `Absent` so the next open retries, keep the tray and the daemon link, and show one native error box per process per wording (the refusal-box mechanism, `daemon_client/refusal.rs` · ADR-0270 · ADR-0281). Waiters get `Err`. Pop-out failures keep today's rule (removed from the model, logged).

### 5-8. Daemon start on the first UI open
Main's frontend still runs `bootstrapDaemonIfNeeded` when the UI is first built (R3 "exactly as a normal launch"; ADR-0025). If the daemon is running, `daemon_start` attaches and `daemon_connect` answers at once. If the user stopped it from the tray in this session, the first open starts it again (UD4).

## 6. Shell boot daemon start (R2)
- Where: the `TODO(T6/connect)` site in setup, after the tray and the observer (the action refreshes the tray icon when it ends), only when `hidden`.
- What: the tray 「Start daemon」 action itself (F7) — `ensure_daemon` + `ensure_in_background` on a `spawn_blocking` worker. No new starter, no new spawn rule: a boot connection is one of ADR-0021 decision 1's explicit spawn points. The command table is installed before it, so the first `LinkUp` registers the shell commands (`window.*` · `settings.*` · `restore.*` · `daemon.stop`).
- Hidden boot only (not every boot): a normal boot already has main's boot start, which the band hold watches (`BootStartWatch`); a second starter there would race it outside `ensure_lock` (a debug daemon flashes a console per losing spawn) and touches T-85 / ADR-0350 decision 5, which the PRD keeps out of scope.
- Duplicate-start safety: a hidden-boot start racing a fast first open (main's `daemon_start`) can WMI-spawn twice; the folder lock keeps one daemon and the loser exits (ADR-0134 · ADR-0135 — same accepted gap as tray Start vs boot start, `commands/discovery.rs` `ensure_lock` comment). The link attaches to the winner through `daemon.json`.
- Failure: logged; the link keeps retrying in the background; the tray icon shows the daemon down; no band (no window). No auto-restart (ADR-0021).
- The `lib.rs` comment "App-startup connect is deferred to T6/connect" and the TODO are rewritten: normal boot = the frontend starts; hidden boot = the shell starts.

## 7. Zero-window survival (R4)
- `ExitRequested { code: None }` (last window destroyed — F3) → `prevent_exit`, always, in both boot modes. Only `code: Some(_)` (`app.exit` — tray Quit / `quit_app` · boot main failure) proceeds.
- The spare "app exiting" marker moves to `ExitRequested { code: Some(_) }` and `Exit` — a prevented request is not an exit and the pool must keep rebuilding. This is the move the `run` callback comment already prescribes "if a blocking path appears".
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
- Autostart keeps registering `engram-dashboard.exe --hidden` (unchanged).

## 10. `daemon.stop` on the shell side (R9)
- Registration: declared in the one shell declaration block (`layout/commands.rs` — "shell commands outside the layout also live here"), with a stop port on the ports struct; production = `DaemonClient::stop_daemon_with_reason(StopPlan::User, StopOrigin::Command)` (the one stop path, `daemon_client/shutdown.rs`, unchanged). `CATALOG_VERSION` is bumped. Answer = `{ outcome, reason }` with the same words (`closed` · `killed` · `timeout` · `no_target`; snake_case reasons). Errors: none beyond the table's own.
- `help`: summary states that the reply is the stop's end and that a caller inside an agent of that daemon is ended with it (F6).
- Removed: the frontend registration (`connectionCommands.ts` keeps `connection.status` · `connection.reconnect`), `shutdownDaemon` (`daemonControl.ts`), the `connection.stopCmd` text (en · ko), the invoke `daemon_shutdown` (its only caller was that registration — one surface, CLAUDE.md 「LLM-우선 제어」). `daemon.stop` becomes a reserved name for webview reports (`reserved_names` derives it from the shell declarations).
- `DaemonShutdownReply`: kept as the Rust answer type if the declaration macro can carry it; its ts-rs export is dropped once no TS file imports it (bindings gate).
- ★Reply delivery (UD1)★: a bus caller reaches the shell through the daemon being stopped. The shell writes the reply after the flight ends, when that daemon is gone, so a bus caller gets a transport cut or the daemon's `TIMEOUT` instead of the outcome, and an agent caller is ended with the daemon. The stop itself happens (AC8 holds). The reply shape stays as fixed; it is observable only by in-process callers and tests.
- Tests that move: `connectionCommands.test.ts` `daemon.stop` cases → `tests/layout_commands.rs` (fake stop port: reply passthrough of each outcome/reason; no confirm); `daemonControl.test.ts` `shutdownDaemon` cases deleted; `commands/discovery.rs` reply-shape test moves with the type.

## 9-1. Tray menu (R10 — user decision 2026-12-03)
- Order: "Open Engram" · separator-free daemon item · separator · autostart toggle · separator · quit.
- "Open Engram" (ko "Engram 열기") = `Show(TrayClick)`, the left-click action (§5-2).
- One daemon item replaces `StartDaemon` / `StopDaemon` in the menu: label "Stop daemon" / "Start daemon" (ko "데몬 끄기" / "데몬 켜기") from the daemon liveness the tray observer already tracks (ADR-0028); disabled while a start or stop is in flight. The click maps to the existing start / stop actions — no new daemon path. Precedent: Tailscale Linux systray shows one of Connect / Disconnect by state (`client/systray/systray.go`), Syncthing Tray flips one Start/Stop button.
- Labels live in `ui_text::tray_label` (en is the default `ui.language`); menu ids stay stable per action (`tray/core.rs`).
- LLM path: the menu items stay wired to the same commands (ADR-0026 invariant 4); no new command.

## 11. Data shapes
- Wire: the shell's command registration gains `daemon.stop` (catalog version bump). No protocol or persisted format change.
- In-memory: `UiHost` (phase · pending show · completion signal). Not persisted.
- Process args: `--hidden` keeps its meaning; `engram-tray.exe` takes no arguments.

## 12. Concurrency summary
- Lock order: `UiHost` holds a leaf lock — no window call, log or other lock under it. `build_ui` takes the layout lock only inside existing functions (no OS call under it — `state/placement.rs` header).
- One build per process: the `Absent` → `Building` transition is the only start; concurrent show requests merge (§5-2).
- Tray Quit during a build: `app.exit(0)` → `code: Some` → exit proceeds; the worker's late window calls fail and are logged.
- ⑨ still runs before any non-restored window exists (§5-5), so its boot-only contract holds.

## 13. Docs
- New ADR after review (one ADR, decisions that later work leans on): hidden boot builds no window and the shell starts the daemon in that boot (amends ADR-0025 · ADR-0283 decisions 2 and 5 · ADR-0229 note · ADR-0299 boot build); on-demand UI build with one entry and the Materialize rule; `ExitRequested { code: None }` prevented; single-instance `--hidden` = no-op; `engram-tray.exe` (amends ADR-0100 exe list); `daemon.stop` on the shell table (amends ADR-0350 · ADR-0021 decision 5 surface). Split into two ADRs if review prefers (boot/UI vs `daemon.stop`).
- ADR-0029: no wording fix needed in the ADR (F9). Fix the `lib.rs` comment that cites it.
- ADR-0229's 2026-10-04 note (restored pop-outs hidden by the end-of-setup hide) and ADR-0283 decision 2 sentence ("In a `--hidden` boot, main is created hidden") get a "superseded by ADR-XXXX" note.
- `docs/reference/architecture.md` 「Windows」: "the shell creates it at boot at the saved position" → "at boot, or at the first UI open after a `--hidden` boot (`ui_host`)". Crate dependency diagram: add `tray-launch ─▶ workspace deps 0`. Invariants: none.
- `CLAUDE.md` 「모듈」 gets the new crate (main writes it — Korean instruction file). qa binding 「모듈별 명령」 gets `cargo test -p engram-dashboard-tray-launch`.
- `docs/tracking.md` T-85: note that a first UI open after a tray-only boot runs main's boot start (§5-8).

## 14. Test plan
qa binding rows: Rust source (full regression) · frontend `src/**` (full regression + GUI) · Tauri command / IPC reply change — `daemon_shutdown` removed (full regression + GUI) · `.claude/skill-bindings/qa.md` edit (full regression). `shutdown.rs` is not edited, so the table does not switch on the shell real-daemon lane; it is run anyway because the `daemon.stop` entry moves (`stop_smoke`, main decided). No claude · codex lane path is touched.

Automated (`cargo test -p engram-dashboard --test lib_unit` unless noted):
- `UiHost` core: request × phase table of §5-2; failure → `Absent` and waiters `Err`; one build start under concurrent requests; remembered show runs once.
- `build_ui` order through seams (extends the `open_boot_windows` tests): main → pop-outs → titles → resync → restore attach → spare; pop-outs held iff `Launch`; main failure stops before pop-outs.
- Boot plan per mode (§4 table as a pure function).
- Exit decision: `None` → prevent, no spare marker; `Some(0)` · `Some(1)` → proceed + marker.
- Single-instance argv decision.
- Materialize: a pre-UI `WindowHost::open` builds the UI first; bound exceeded → `Err`, model unchanged (seam host).
- `tests/layout_commands.rs`: `daemon.stop` declaration (help present, catalog), reply passthrough via a fake stop port, webview report of `daemon.stop` refused as reserved.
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

AC6 memory method: release build, same data folder and saved layout for both runs. Launch per qa (`launch-detached.ps1`, take its `PID=`) with `--hidden`, idle 30 s, then sum `WorkingSetSize` over the app process and all its descendants (recursive `Win32_Process.ParentProcessId` walk from that PID — the WebView2 browser and its renderer/GPU children); the daemon is WMI-spawned and not a descendant, so it is excluded. Report app-only, WebView2-sum and total, median of 3 runs. Before = a build of the branch base (`69f93e2a`); after = the change. Also record the after-build total right after the first UI open (expected near the before number).

## 15. Implementation units
Each unit ends with its qa rows green. File overlap → sequential.
1. U1 — exit policy (§7) + single-instance argv (§8). `lib.rs` only, pure decisions + tests.
2. U2 — `UiHost` + `build_ui` extraction; normal boot calls it; behavior unchanged. `lib.rs` · `ui_host.rs` · `state/placement.rs`.
3. U3 — hidden boot (§4 · §5-6 · §6) and show paths through `UiHost` (§5-2); pop-out hold by reveal (§5-3); runtime failure policy (§5-7). `lib.rs` · `ui_host.rs` · `state/placement.rs` · `tray/actions.rs` · `tray/mod.rs`.
4. U4 — Materialize for pre-UI window-creating commands (§5-5). `ui_host.rs` · `commands/layout.rs` · `layout/commands.rs`.
5. U5 — `daemon.stop` move (§10). `layout/commands.rs` · `commands/layout.rs` · `commands/discovery.rs` · `lib.rs` · frontend files · i18n · bindings.
6. U6 — `engram-tray` crate + release script + workspace member (§9). Files disjoint from U1–U5; may run in parallel.
7. U7 — ADR(s) and doc edits (§13); comments anchored to the new ADR land with the code units.
Order: U1 → U2 → U3 → U4 → U5; U6 any time; GUI QA after U5 (+U6).

## 16. Decisions

### User decision needed
- UD1–UD4: defaults (a) accepted — the user raised no objection when told the defaults would be used (2026-12-03).
- UD1. `daemon.stop` over the bus cannot return its reply to a bus caller (F6 · §10): (a) **default** — keep R9 as fixed; the daemon stops, a CLI/MCP caller sees a cut or `TIMEOUT` and an agent caller is ended with the daemon · (b) answer "stopping" before the flight — the caller gets an answer, but the reply shape changes (reopens R9) · (c) keep `daemon.stop` in-page only — no bus reach, AC8 dropped.
- UD2. An LLM's first UI open (`window.showAll` / invoke `show_main_ui` with no window): (a) **default** — the windows appear at first paint and take the foreground like a launch (R3 literal) · (b) no foreground steal (ADR-0302 decision 5) — needs a non-activating first-paint show for main, extra work and a maximize path to re-check.
- UD3. The UI cannot be built at runtime (e.g. WebView2 runtime missing): (a) **default** — one native error box, stay in the tray with the daemon, retry on the next open · (b) end the app like the boot rule (ADR-0283). Convention not looked up yet — main checks before asking (CLAUDE.md).
- UD4. After 「Stop daemon」 in tray-only mode, the first UI open starts the daemon again (main's boot start, ADR-0025): (a) **default** — keep (same as opening the app; T-85 unchanged) · (b) skip main's boot start when the user stopped the daemon in this session — needs a shell flag the frontend reads; overlaps T-85.

### Main decided (default)
- M1. Shell boot start only in a `--hidden` boot — no second starter beside main's in normal boot; T-85 untouched. Cost: two starters exist by mode.
- M2. That start = the tray Start action as is — no new path; not serialized with `ensure_lock` (folder lock keeps one daemon; debug console flash possible).
- M3. `UiHost` managed in the builder, read only by show paths, the bus window port and `restore.answer` — one place for "UI built?"; per-window commands unchanged.
- M4. One `build_ui` for boot and runtime (main thread vs worker) — one sequence; cost: the runtime-worker case of the static main is unmeasured.
- M5. Restore ports stay attached inside `build_ui` after ⑨ — keeps the boot-only contract of `open_restored_popouts`.
- M6. Pre-UI window-creating commands materialize the UI hidden first — LLM control keeps working; cost: WebView memory once an LLM opens a window.
- M7. Hidden builds do not hold pop-outs (replaces hold + withdraw) — no first-paint race from a worker; removes ADR-0283 known limit ③.
- M8. Hidden boot marks model windows hidden in usage interest; `Launch` build marks them visible first — no usage polling in tray-only mode.
- M9. `ExitRequested { code: None }` always prevented; spare marker on `Some` + `Exit` — explicit quit stays the only exit; cost: a future main destroy would leave a windowless app (tray still there).
- M10. Single-instance: `--hidden` = no-op, else `TrayClick` show.
- M11. A show requested during a hidden build runs today's show path after the build.
- M12. Runtime builds only on a worker; handlers only post — avoids the synchronous-handler deadlock class.
- M13. `engram-tray` = separate std-only crate; sibling path; failure = exit code only.
- M14. `daemon.stop` in the shell declaration block with a stop port; frontend registration, `shutdownDaemon`, `daemon_shutdown` invoke and its text removed — one surface.
- M15. Per-label window actions before the UI exists keep today's answers; only the show family builds.
- M16. Run the shell real-daemon lane (`stop_smoke`) although the table does not require it.

## 17. Risks
- Building the static main from a worker at runtime is unmeasured (§5-4) — first GUI check in U3; fallback = post the build as one main-thread job from the top of the event loop.
- Tray click → first paint is several hundred ms later; whether Windows still lets that show take the foreground is unknown (GUI). Single-instance relaunch has the same gap today for a hidden UI.
- Materialize on a large saved layout may exceed the bus bound (§5-5): the LLM gets an error while the UI finishes building; a retry succeeds.
- `daemon.stop` reply loss (UD1).
- Hidden-boot start vs a fast first open: two WMI spawns, one survives (§6).
- `prevent_exit` on `None` turns any future "destroy main" bug into a windowless resident app instead of an exit.
- The tray-launch crate adds a release artifact; the release gate (`$ExpectedExes`) catches a missing one.

## 18. Review record
- Pending.
