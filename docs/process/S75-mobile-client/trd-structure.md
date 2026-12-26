# TRD - stage 1: the shell's PC-only code moves to `pc/` (S75)

**Status:** reviewed · 2026-12-27 · canonical ADR: ADR-0551 (one shell crate for PC and phone, split by folder; amends 0266; touches 0102, 0541).

What to build is settled in `README.md` ("Direction from the user") and `structure.html` (approved 2026-12-27). No PRD of its own. This stage changes no behaviour of the PC app; it only decides where code lives and which way it points.

## 1. Scope

- **In:** `src-tauri/` (all of it), the tray answer in `crates/engram-dashboard-platform` that keeps the crate from compiling for Android, and every gate, test and document that names a moved path.
- **Out:** `src/` (the page; after S79) · `src-tauri/src/mobile/` beyond a stub module (stage 2) · the phone link (stage 3) · any change of an invoke name, a bus command, a wire type, a settings key or a log line.

## 2. The rule

| # | Rule | Held by |
|---|---|---|
| R1 | `src-tauri/src/pc/` is compiled under `cfg(desktop)`, `src-tauri/src/mobile/` under `cfg(mobile)`: a build has one of them, never both. `pc` is a `pub mod`, because the integration tests use it. | the two `mod` lines of `lib.rs` |
| R2 | `desktop` and `mobile` in any `cfg`, `cfg_attr` or `cfg!` appear in `lib.rs` only: the two `mod` lines, the body of `run` and Tauri's entry attribute on it. `Cargo.toml` target tables and the `platforms` key of a capability file are the only other places that tell the two apart. | the boundary test (section 6) |
| R3 | Production code outside `pc/`, `mobile/` and `lib.rs` never names a path into `pc` or `mobile`, and `lib.rs` re-exports nothing from them. What shared code needs from them comes in through a trait object or a value handed over at start. Code compiled only for tests may name `crate::pc` (tests run on a PC only). | the boundary test; the Android check of stage 2 is the wall behind it |
| R4 | OS branches (`cfg(windows)`, `target_os`) stay in the platform crate as before (ADR-0266). `desktop` / `mobile` pick a module of the shell, not an OS call. | platform gate 4 of `ci.yml` (its rule stays, its file list follows the move) |

## 3. Where things go

Shared code keeps its present path. **Items that sit inside a file that moves, but are shared:**

| Item | Comes from | Shared place |
|---|---|---|
| pop-out label prefix, run marker, `popup_label`, `PopupCounter`, `is_popup_label` | `commands/popout.rs` | `layout/labels.rs` |
| `MonitorArea`, `Landing`, `Fallback`, `locate`, `to_px`, `saved_bounds`, `land`, `usable_size`, `resolve_place`, `fit_min_width` | `state/placement.rs` | `state/landing.rs` |
| `FrameGeom`, `FrameSeen`, `FrameBook`, `frame_insets`, `window_frame` (the function), `push_frame`, `pull_frame`, wire types `WindowFrame`, `CaptionChrome` | `tab_drop/` | `window_facts.rs` |
| `DataLayout` with its folder and file names | `discovery/layout.rs` | `data_layout.rs` |
| `VolumeRefusal` | `discovery/mod.rs` | next to `Band` in `daemon_client/mod.rs` |
| `mark_model_windows` and the steps after a window exists: titles, subscription resync, restore ports (the `RestoreWindows` is an argument) | `ui_host.rs` | `ui_build.rs` |
| `ensure_in_background` | `daemon_client/shutdown.rs` | `daemon_client/mod.rs` |
| `AccountRefusal`, `CheckFailure`, `dial_failure` and their texts · `Endpoint`, `Current`, `EndpointSource`, `endpoint_of` | `daemon_client/link/account.rs`, `endpoint.rs` (their PC half goes to `pc/daemon/`) | stay where they are |
| `control()`, its action and outcome types, `NoSubs`, the invoke `window_control` | `commands/window_ctl.rs` | stay; the Tauri adapter leaves, and so do the invokes `show_main_ui` and `hide_main_ui` |
| the invoke `move_slot_to_window` | `commands/popout.rs` | `commands/layout.rs` |
| `WindowRole`, `WindowRoleReply` | `spare/wire.rs` | `window_facts.rs` |
| `DaemonBlockedSource`, `daemon_answer` | `commands/launch_block.rs` | stay; the block window's host, its placing (`place_block_window` and its types in `launch_block.rs`) and its three invokes leave |
| `daemon_connect`, `daemon_ensure`, `daemon_close`, `daemon_connection_state` | `commands/discovery.rs` | `commands/daemon_link.rs` |

**Invokes the phone will write itself** (a few lines over shared code; the PC version stays whole in `pc/commands/`): `report_window_canvas` and `report_ui_metrics` (the PC first asks the pre-warmed windows, then calls `layout/apply.rs`), `window_frame` (the phone answers "no caption buttons"), `window_role`, `webview_painted`, `report_window_min_width`, `tab_drop` (reorder and dock without the cursor of a PC), `daemon_start` and `daemon_status` (the page calls both; a phone attaches). Every other invoke of `pc/commands/` is absent on the phone; stage 2 decides how the page treats that.

```text
src-tauri/src/pc/
  mod.rs · run.rs          the PC's run(): plugins, tray-only launch, window events, exit, its part of the invoke list
  app_exit.rs · ui_text.rs quitting · tray, start, sign-in, first-hide and quit texts (both languages)
  tray/ · sign_in/ · chrome/ · spare/ · discovery/
  daemon/                  LocalDaemon (D3), start, shutdown, op, control, stop link, local endpoint, account check
  windows/                 ui_host, ui_windows, first_paint, placement, popout, window control adapter, block window, caption styling
  commands/                invokes only the PC has: daemon, autostart, local_os, tab_drop, spare, snap_overlay, first_paint, window measures, launch block, quit drafts
```

- **`tab_drop/` stays shared.** Two of its three targets (reorder in the tab bar, dock into a split) work inside one window, and the code is pure. Only the invoke that reads the cursor and the other windows goes to `pc/commands/`.
- **`webview_env.rs` stays shared.** `pc/run.rs` passes in the folder check it uses today, whole: `discovery`'s check with its reason mapping, which also makes a missing folder (`base::writable` alone would refuse a fresh install). The three tests of that mapping go with it, and one for a missing folder is added.
- **Caption styling has one door.** `pc/windows/` gets one function that wraps `finish` and adds the styling; both PC callers use only that one, so no window can miss it.
- **Left in shared code on purpose** (harmless with one window; cutting them costs more than it gives): the layout model's support for several windows, the spare-window part of `WindowHost` with a "none" answer, the start-of-the-daemon steps of the connection state machine (`connection.rs`, `route.rs`), `LaunchBlocks` without its window, settings rows only a PC uses, the quit hold inside the preset drafts store.

## 4. Decisions

| # | Decision | Basis · what was rejected |
|---|---|---|
| D1 | One folder and one `cfg` pair, no crate. | User 2026-12-27 (structure approved). Rejected: a shared-shell crate - more moving for the same split; `cfg` lines at each item - scatters the branch over 28 files. |
| D2 | One trait `ShellSurface` for pushes from shared code to something only a PC has (section 4.1). It replaces `TrayMenuText`. | Three calls: the OS title, the tray redraw (two of its nine callers stay shared), the tray texts. Rejected: Tauri events - other order and thread; one trait per push - three traits with one implementation each. |
| D3 | `LocalDaemon` owns the starter and the stopper and holds the client (section 4.2). `DaemonClient` keeps the link only. | Today the client owns both, so any build with a client carries process control. Rejected: inert ports for the phone - it would still compile the PID, kill and WMI code. |
| D4 | `WindowHost` and `WindowControl` are managed as trait objects, in setup, before the first window; invokes take them as state instead of building the Tauri types in place. | Both traits exist and the bus table already takes them this way; no new trait. |
| D5 | `shell.rs` has the start-up shared by both, as phases (section 4.3). | One call cannot serve a PC that loads before the builder and a phone that learns its folder from an `AppHandle`. |
| D6 | The invoke list is one macro with the shared entries that takes extra ones; `pc/run.rs` adds the PC's. | A second `invoke_handler` call replaces the first; two full lists would drift. |
| D7 | Every invoke keeps its name and argument names. | The page is not touched in this stage. |
| D8 | `tauri-plugin-single-instance` and `tauri-plugin-autostart` move to a `cfg(not(any(target_os = "android", target_os = "ios")))` table of `Cargo.toml`; `popup.json` and `launch-blocked.json` get `"platforms"` with the three PC systems. | Both crates are empty on mobile; the windows named there do not exist on a phone. |
| D9 | `platform::tray::icon_click` gets explicit `android` and `ios` arms (`MenuOnly`: there is no icon to click). Any other target stays a compile error. `platform` `fs/opened.rs` reads errno through Android's own function (one more arm). | ADR-0541: one arm per OS and no fallback. The two are all that stops the platform crate on Android (`android-spike.md` 2a). |

### 4.1 `ShellSurface`

```rust
pub trait ShellSurface: Send + Sync {
    fn tabs_changed(&self, payload: &WindowTabsPayload) {}
    fn status_changed(&self) {}
    fn language_changed(&self, lang: Lang) {}
}
```

- No `AppHandle` in the methods: the language hook and its tests run without Tauri. The PC's implementation receives the handle once, first thing in the boot plugin's setup; a call before that does nothing, as the tray redraw does today before the tray exists.
- Managed in the builder, before any plugin. The calls stay on the lines where the direct calls are now: title after the page's tab event, language inside the hook's lock, redraw posted to the main thread by the implementation. The boot plugin itself is a thin wrapper owned by `pc/run.rs`: it gives the handle to the surface, then calls the shared `boot`. "Call without a layout lock held" moves from `push_title` to the trait's doc.
- PC code that redraws the tray keeps calling the tray directly.

### 4.2 `LocalDaemon`

Construction, in this order: runtime and clock → `LaunchAdmission` (it is the `AttachedSink`) → `DaemonClient` from (runtime, clock, dialer, endpoint source, sink, event port, refusal box, router, registry, names) → `DaemonOps`, shared by → `Stopper` (needs the link's control handle) and `Starter` (needs the admission) → the boot hold → `LocalDaemon` is managed. The client is managed by `connect` (4.3).

- The runtime is made by one shared function next to the client (today inside its constructor) and handed in; the client owns it as today and is alive until the process ends. A failed runtime leaves the app running without a client, as today.
- The boot hold belongs to `LocalDaemon` and is armed before any window exists. A client without a `LocalDaemon` has none.
- The command table is installed before the first link comes up. The launch start, or attach only, stays where it is: after the UI decision, the tray and the observers.
- Quit is unchanged: draft question → `UiHost::mark_exiting` (ADR-0443 decision 9; the spare pool's mark comes with `ExitRequested`) → close admission → wait for a start in flight → end an unpublished daemon → bounded stop over the live link → `exit` → final state write and lock release at `RunEvent::Exit`. It never relies on a `Drop`: the command table keeps the client alive in a cycle today, and still does.

### 4.3 Phases of `shell.rs`

| Phase | Does | May not | PC calls it | Phone calls it (stage 2) |
|---|---|---|---|---|
| `load(root)` | layout, state session, restore, settings, keybindings from the given `DataLayout` | write to disk | before the builder (the single-instance gate has not decided yet) | in the first plugin's setup, with the folder the OS gave |
| `manage` | registers the state that exists before a window: everything `load` made, themes, webview environment, reasons of refused launches, the surface. One list written over a small trait with two implementations, `tauri::Builder` and `AppHandle`. The webview environment comes in ready, because the PC gives it its folder check | create windows | on the builder (ADR-0102) | on the `AppHandle`, before a window exists |
| `boot` | what the boot plugin does: log, lock, state file, model | run before the single-instance gate | the plugin right after single instance, given the root | the same function after `load` |
| `connect(parts)` | writers on, output router, view bridge, client, launch blocks, preset drafts, command table; manages each of them and the two ports of D4 | dial · subscribe to the peer state · send the UI language by itself: the runner does these | in setup, after sign-in reconciliation and the first-hide flag, before the UI build and the tray | after `boot` |
| `shutdown` | final write of the screen state, lock release | run twice (the session closes) | `RunEvent::Exit`, after its own exiting marks (`spare`, `ui_host`), which it may set again as today | see section 8 |

- **`parts` holds a factory, not ready values:** it gets the runtime handle and the clock and returns dialer, endpoint source and attached sink, because the PC's sink needs both before the client exists. The runner keeps its own `Arc` of that admission: `Starter` must get the very instance the link reports to, or a published daemon looks unpublished to Quit. The other parts are plain: window host, window control, block-window host, the surface, the held-quit pair.
- **`connect` returns** the router, the `ThemeControl` over the one `EffectiveThemes` (it holds the lock that keeps the push order) and the client, or no client when the runtime failed: a normal result, the app runs on without one. Router, view bridge and the two ports of D4 are managed in both cases (the drawn caption buttons work without a daemon); only launch blocks, drafts and the command table need the client. `pc/run.rs` builds `LocalDaemon` and the UI inputs from these.

`DataLayout::resolve` (environment, debug workspace, else beside the exe) moves to `pc/` unchanged. Shared code takes the root as an argument; PC invokes and the tray go on asking `pc/discovery`.

## 5. Pieces (one after the other; build and tests green after each)

| Piece | Contents | Behaviour risk |
|---|---|---|
| P1 | The shared places of section 3 (old paths re-exported; the data-root test and its lock move together with `DataLayout`); `UiPhase` as a parameter of the peer watch becomes a bool; `webview_env.rs` as described (the check, its mapping and their tests wait in `discovery/` until P3) | none: moves |
| P2 | D2, D3 (`LocalDaemon` in `daemon_client/local.rs` until P3; the runtime function in `daemon_client/mod.rs` for good), D4; every production caller and test harness of start and stop switches in this piece. The preset drafts get a value with **both** halves of the held quit: go on (on the main thread, after the hold is taken) and re-arm when the post fails - without the second every later Quit click is ignored | construction order (4.2) |
| P3 | `pc/` is created and the files move with `git mv`; temporary re-exports at the old paths; all path lists in the same commit; the PC texts and the `tray::core` import leave `ui_text.rs` | gates that skip silently when a path is stale |
| P4 | D5, D6, D8, D9; `lib.rs` keeps the module list and `run`; the re-exports go and the integration tests name the new paths; the boundary test; documents | order inside setup |

**Path lists** (P3, and P4 where `lib.rs` is meant):
- `ci.yml`: platform gate 4's file list · shell gate 4 scans `pc/daemon/` for the files that leave `daemon_client/link/` as well, so they stay behind the wall (ADR-0310).
- `scripts/harness-word-gate.txt` · `scripts/check-hangul.mjs` and its test (second text file) · `.claude/skill-bindings/qa.md` (change table and lanes: shell real-daemon, old-daemon handshake).
- Tests that read source: the shown-windows scan in `ui_windows.rs` · the two in `lib.rs`: the ADR-0451 guard reads the shared list **and** the PC's extra entries, the block-window cleanup guard reads the `Destroyed` arm where it is now · `tests/layout_commands.rs`.
- `src-tauri/tests/{stop_smoke,layout_commands,layout_apply}.rs` · relative `include_str!` / `include_bytes!` · `src-tauri/gen/schemas/capabilities.json` (generated, tracked; D8 changes it).
- Comments and documents: `scripts/*.ps1`, the tray-launch crate, daemon `lib.rs`, protocol `handshake.rs`, `src/theme/firstPaint.ts`, `TitleRow.test.tsx`, `docs/architecture.md`, `docs/conventions/failure-reporting-conventions.md`, `docs/workflow/testing-strategy.md`, `CLAUDE.md` (where shell texts live), the `drawn-from` lists of `docs/human/{tray-daemon,architecture}.html`.

- Files S79 changes (`theme.rs`, `webview_env.rs`, `ui_text.rs`, `layout/types.rs`, `layout/commands.rs`) are neither moved nor reordered; only what sections 3 and 5 name leaves two of them.
- A moved file changes only its `use` lines, its `super::` paths and what D2 to D5 ask for. No rewording, no reformatting beyond `cargo fmt`.

## 6. Test plan

- Test names by cargo target and qualified name before and after, with a map of the moved modules: none lost (before: 2564 listed, 2555 pass, 9 ignored). A test whose subject is replaced (the `TrayMenuText` fakes, the frame assertions of `webview_env.rs`) is rewritten and listed as such.
- Affected set of the qa binding after each piece; shell real-daemon lane after P2, P3 and P4; `cargo check --features snap-overlay`.
- **Boundary test** (R2, R3, comes with P4): parses the sources (`syn` 2, already in `Cargo.lock`; and `proc-macro2` for the macro tokens; both new direct dev dependencies of the shell), so comments and strings do not count; skips items under `cfg(test)`, modules declared under it and files reached only through them; follows grouped, relative and aliased `use` and looks at the tokens inside macros; matches every form of `cfg` that names `desktop` or `mobile`; asserts that `lib.rs` re-exports nothing from `pc`. Planted hits and misses prove it, as in the repository's other source gates.
- New unit tests: `ShellSurface` sequences (event → title; language under the hook's lock; nothing before the handle) · `LocalDaemon`: the admission `Starter` holds sees the first attach, the boot hold is armed before a window can ask, a start in flight is waited for on Quit · both halves of the held quit.
- GUI after P4 on Windows: start with and without `--hidden` · **second launch with and without `--hidden`** · tray menu and icon click · **start-at-sign-in toggle** · close to tray with the **first-hide notice**, show · **Close windows, then reopen** · pop-out create, move, close, and restore after a restart · tab drag into another window and into a new one · theme and language change with the tray menu following · daemon start and stop from the tray · quit with an unsaved preset draft, cancelled and gone through · launch-block window.
- `cargo check` of the shell library for `x86_64-linux-android` after P4 with the `mobile/` stub. It becomes a CI job in stage 2.

## 7. Risks

- The Android spike (`android-spike.md`) built and ran this shell on an emulator with small cuts at the places section 3 names. Its run-time findings (exit policy, restore question, data folder, one window) are stage 2 work; the seams they need are the ones of sections 4 and 8.
- `daemon_client/connection/tests.rs` drives daemon starts through the client. It stays where it is and builds a `LocalDaemon` in its harness (R3 allows it).
- S79 merges first or second; whoever is second resolves. Pure moves are followed by git, so P3 is a commit of moves with as few content lines as possible.

## 8. Known gaps this stage leaves open on purpose

Each has its place in the cut; nothing has to move again for it.

| Gap | Where it is filled |
|---|---|
| Settings opens a new window when no settings slot exists; with one window it needs "a tab in main" | stage 2: `WindowHost` says whether it can open windows, `layout/apply.rs` branches |
| A paused phone app may be ended without `Exit`: it needs a write that does not close the state session | stage 2: a checkpoint beside `StateSession::shutdown`, a new request of the saver (the clean mark is written only by the final one today) that is taken back on resume |
| A phone must not take the PC app's command names on the daemon, nor decide the language of the PC's dialogs (the settings hook sends it on every change), nor draw the approval questions to itself | stage 3: the daemon knows a phone's connection and leaves these three to the PC app |
| A phone must keep trying while it waits for Add on the PC, and dial at once when it comes back to the front | stage 3: retry and nudge in the shared driver |

## Reference

`docs/architecture.md` (crates, where to look, invariants that name shell paths) · head comments of `lib.rs`, `shell.rs`, `pc/mod.rs` · `CLAUDE.md` "Modules" (shell line), "Language" (shell texts) and "Platform neutrality" (one clause).

## Review record

Passed 2026-12-27 · full (Claude lead + Codex, checked by a third reviewer) · PASS · reviewed version = the commit that adds this file.
