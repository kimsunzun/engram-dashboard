# TRD — Tray follow-ups (S55)

- Status: reviewed 0.6 · 2026-12-06 (PRD+TRD review rounds 1–5 applied; §3-3 simplified to inline reconcile + local-disk-only probes; the sign-in edge class is held, §12 H8; the unload liveness class is held, §12 H7) · PRD: `prd.md` 0.3 (R1–R12 · AC1–AC11) · canonical ADRs: ADR-0443 (amended — the UI can be unloaded again, §5) · ADR-0444 (amended — decision 1 menu table, decision 9 LLM paths, §6) · ADR-0451 (Quit stays off the LLM surface) · ADR-0446 / failure-reporting conventions · ADR-0281 (tray boxes do not block the main thread) · ADR-0266 (OS code in `platform`) · ADR-0372/0373 (UI text) · user decisions of 2026-12-05 in `README.md`.

## 1. Scope and relation to the PRD

| PRD | Where |
|---|---|
| R1–R5 per-install sign-in entry, move/copy, cleanup, migration | §3 · U1 |
| R6 status-text padding | §4 · U2 |
| R7 tray menu | §6 · U3 |
| R8 Close windows | §5 · U3 |
| R9 first-hide notice | §7 · U4 |
| R10 Quit confirmation | §8 · U4 |
| R11 bus commands | §5-5 · §8-3 |
| R12 en/ko texts | each unit |

## 2. Facts this design rests on (read in code, 2026-12-06)

- Autostart today: `tauri_plugin_autostart::init(.., Some(["--hidden"]))` in `lib.rs`; the plugin writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\<productName>` = unquoted `<exe> --hidden`, deletes only the `Run` value on disable, and reads enabled = Run value present and `StartupApproved\Run` bytes not "disabled". `productName` is `engram-dashboard` (release, `tauri.conf.json`) and `engram-dashboard-dev` (dev overlay `tauri.dev.conf.json`). Shell seam: `tray/actions.rs` `trait AutostartEntry` / `PluginAutostart`; read in `tray/mod.rs` `current_view`; invoke `commands/autostart.rs`. No bus command. No plugin capability file exists.
- Single instance = bundle identifier mutex (`{identifier}-sim`, `lib.rs`, ADR-0137): one release and one dev instance per machine.
- The platform crate has `windows = "0.58"` without `Win32_System_Registry`; it already has `fs::file_identity` and `fs::path_key`. The shell may not depend on `windows`/`winreg` (CI platform gate 5). CI and release run on `windows-latest`; the release artifact is windows-x64 only. `platform` is linked by the daemon, agent and other crates whose exes carry no comctl32 v6 manifest.
- Data folder: `discovery/layout.rs` `default_data_dir`; shell files under `shell/config` (`settings.json`) and `shell/state` (`state.json` screen state). The saver (`state/saver.rs`) reads only the layout model; its requests are periodic save, `Resolve`, `Final`.
- Settings: `settings/registry.rs` `SETTINGS` (Choice kinds, every key LLM-visible through `settings.*`).
- UI host: `ui_host.rs` phases; `Built`/`Failed` are terminal ("one build per process", ADR-0443; `architecture.md` "its one UI build"). Main is never destroyed (`commands/popout.rs` `cleanup_popup_window` invariant 4). A pop-out's `CloseRequested`/`Destroyed` drops it from the layout model (`drop_window_in_model`). Creation checks (`require_ui`) run only when a creation starts; a spare build already running may finish (`commands/spare.rs`).
- Tauri `destroy()` is asynchronous: the label stays registered until its `Destroyed` event is handled (two event-loop hops); creating a window with that label before then fails with `WindowLabelAlreadyExists`. `destroy()` does not raise `CloseRequested`. Destroying the last window raises an exit request with no code, already prevented by `on_exit_request`.
- Restore ports are a `OnceLock` (`state/restore.rs`); a second `attach` logs a warning. Output subscriptions are made by the views (ADR-0046); a tray-only boot has an empty router.
- Hide: every hide (title-bar eye-slash = frontend `window.close` on main → invoke `window_control`, OS close of main, bus `window.hideAll`, invoke `hide_main_ui`, tray) ends in `tray::actions::hide_main_ui`.
- Quit: `tray/actions.rs` `quit_app` → `quit_in_order` on the main thread; no invoke or bus command (ADR-0451, test `no_registered_invoke_quits_the_app_or_stops_the_daemon`).
- Dialogs: `tauri-plugin-dialog` (rfd) message boxes, non-blocking (ADR-0281); no checkbox support. The shell exe carries the comctl32 v6 manifest (`build.rs`).
- Tray: `tray/core.rs` `MenuAction` (5 items) · pure `item_views(lang, MenuView)`; `tray/mod.rs` `TrayItems::render` is the only writer; `MenuView` has no window state. ADR-0444 decision 5: a click acts on what the person read.

## 3. Sign-in entry per install (U1 — R1–R5)

### 3-1. Boundaries
- `platform` gets a startup-entry module: list the values under a given HKCU key path (name + raw data), write a value, delete a value (an absent value counts as success), read/write/delete the matching `StartupApproved\Run` value, and tell whether a path's root (drive or UNC share) exists. The key paths are parameters (production = `Run` / `StartupApproved\Run`; tests use a scratch subkey). Windows = registry API (`Win32_System_Registry` feature); other OSes = `Unsupported`. No naming policy in `platform`.
- The shell owns the policy in a new `sign_in` module: identity file, value name, reconcile at start, enable/disable/is_enabled, behind `AutostartEntry`. When `platform` answers `Unsupported` (other OSes), the shell keeps the plugin path (the plugin stays registered for that case; on Windows it is never called).
- The reconcile is a pure function over ports (registry, path exists, root exists, same-file check, identity store, current exe) returning the list of actions, so every rule is unit-tested without the registry.

### 3-2. Data
- Identity file `<data>/shell/config/install.json` = `{ "id": "<12 lowercase hex>", "exe": "<absolute exe path>" }`. Written atomically.
- Value name `engram-dashboard::<id>` (dev and release alike); data = `"<exe>" --hidden` (exe path quoted).
- `StartupApproved\Run`: on enable, write the "enabled" bytes only if the key exists (as the plugin did); on disable, delete our value.
- Enabled = our Run value exists and our StartupApproved value is not "disabled" (same reading as the plugin, so Task Manager's disable still shows as off).
- Same file = `platform::fs::file_identity` equal; when either side cannot be read, fall back to `path_key` equality.

### 3-3. Reconcile at start (failures log a warning and never block start; nobody asked, so no box)
- Only local disks are ever probed: a path whose root is a UNC share or a network drive (`platform` tells the drive type) is never checked for existence, so no step can wait on the network. This keeps every step short enough to run inline.
- Steps 1–2 run synchronously in setup before the tray is built and before any window exists, so no tray click, render or invoke can race them (no worker, no lock wait).
  1. Identity: no file → new id, store current exe. Stored exe is the same file as the current exe (identity, or `path_key` when the stored path is not on a local disk) → keep. Stored exe on a local disk and missing → moved: keep id. Stored exe on a local disk, present and a different file → copy: new id (the copy starts off). Stored exe not on a local disk (network or unknown root) and not the current path → copy (new id) — never act on an entry that may belong to another install. Stored exe on a local drive whose root is absent (unplugged or unmounted volume) → moved (hold H3 default). In every branch but copy, if our entry is enabled and its data is not `"<current exe>" --hidden`, rewrite the data (a move or an alias). Then store the current exe — registry first, file second, so a failed write is retried next start.
  2. Migration: an old fixed-name value (`engram-dashboard` or `engram-dashboard-dev`) whose data equals, case-insensitively, `<current exe> --hidden` or `"<current exe>" --hidden` → write our new value with the same enabled state, then delete the old `Run` and `StartupApproved` values. Any other old value is left alone.
- Step 3 runs once on a worker after the tray is built:
  3. Cleanup: candidates = values whose name is exactly `engram-dashboard::` + 12 lowercase hex, not ours, whose exe (quoted data parsed exactly; unquoted = the data minus a trailing ` --hidden`) is on a local disk whose root exists and is missing. For each candidate, under the named mutex below: re-read the value, re-check the root exists and the exe is missing, and delete its `Run` and `StartupApproved` values only if the data is unchanged and both checks still hold. Network, absent-root or unparsable → skip.
- Every write to a sign-in value (enable, disable, rewrite, migration) and each cleanup re-check + delete run under one per-user named mutex shared by all installs (dev and release), owned by `platform` (global namespace, name keyed by the user SID). Each hold covers local registry and local disk work for one entry only. Writers on the tray toggle and invoke paths wait at most 2 s for it; on timeout the write fails through the existing failure path (tray box / invoke error) and the check keeps its state.

### 3-4. Not changed
- The tray item and invoke `get_autostart`/`set_autostart` keep their shape; only the implementation behind `AutostartEntry` changes. `tray/mod.rs` `current_view` reads through the same seam (no direct `app.autolaunch()`).

## 4. Status-text padding (U2 — R6)
- One shared style (a CSS class in the global stylesheet) = horizontal padding 8px + `text-align: center` (+ wrapping), applied at the five sites: `AgentList.tsx` empty list, `LayoutLeaf.tsx` connecting / no target / stopped (on the element that centers them), `.rg-status` in `referenceGraph.css` (`ReferenceGraphSlot.tsx`), `WindowLayout.tsx` `centerStyle` (boot failure, view loading). The local copies of the centering style are replaced by it where they match; `SlotErrorBoundary` already conforms and is left as is.

## 5. Close windows — unload the UI (U3 — R8)

### 5-1. Amends ADR-0443
- `UiHost` gains `Built → Unloading → Absent`. Only `Built` can unload. After `Absent` the existing build-on-demand path builds again exactly as from a tray-only boot (boot-only steps — the crash-copy question, `start_saver`, the tray, the daemon launch — are outside the build and are not repeated). A new ADR records the amendment (written after this review, before coding).

### 5-2. Requests per phase during `Unloading`
- `ui_gate` / `require_ui`: refuse every window creation (pop-out, spare, restore accept) with the existing "UI not open" error. The spare pool's unload mark also gates its "rebuild" answer, not only `reserve`.
- Show (tray, relaunch, `window.showAll`): queued; runs a normal build when `Absent` is reached, or shows the existing windows if the unload falls back to `Built`. When several Shows are queued, a tray click / relaunch activation wins over a no-steal show. `window.showAll` answers with the state at reply time (as for a Show during `Building`).
- Hide: no-op. `window.unloadAll` while `Unloading`: joins the running unload and replies with its outcome. In `Absent`, `Building`, `Failed`: refused with the current state.
- Request-table arms for `Unloading` are added wherever phases are matched (`ui_gate`, `decide`, `RequestFound` in `ui_host.rs`, `show_step` in `commands/window_ctl.rs`).

### 5-3. The unload sequence
- UI generation: `UiHost` keeps a generation number, bumped when an unload starts. Every window creation (spare, pop-out, restore accept) records the generation that admitted it; `UiHost` counts admitted creations still in flight per generation.
1. Main thread: phase `Unloading`; generation bumped; the spare pool gets an unload mark (no new spare starts, no rebuild). Every UI label (spares, pop-outs, main) goes into a per-label "unloading" set.
2. Destroy the spare(s) and every pop-out. Main is destroyed only after all of their `Destroyed` events have arrived and no creation of the old generation is in flight, so any failure before that leaves a valid `Built` with main intact.
3. Each label's `Destroyed`: the same per-label cleanup for main and pop-outs — Channel unregister, shown-window set, first-paint hold, chrome/frame records, deferred maximize, tab-drop ledger, pending webview-command replies of that host (failed at once) — **without** the model drop and tombstone, and without a spare rebuild, because the label is in the unloading set. Then the label leaves the set.
4. When the set is empty and no creation of an old generation is in flight: unsubscribe every output subscription and leave the router empty, set usage interest as a tray-only boot does, clear the spare pool's unload mark, phase `Absent`, re-render the tray, run a queued Show. These decisions are taken under the `UiCore` lock, so exactly one transition wins.
5. A `destroy()` call that itself returns `Err` means that window really remains: if main has not been destroyed yet, the unload fails — remaining labels leave the set (pop-outs whose `destroy()` returned Ok stay in it until their `Destroyed`), phase back to `Built`, the remaining windows hidden, the spare mark cleared, the failure reported (§5-4); "Close windows" stays enabled for a retry; pop-outs already destroyed stay in the model and come back at the next build. If main's own `destroy()` returns `Err` it is the same, main stays.
6. A `destroy()` that returned Ok is never cancelled (its message is queued), so labels stay in the set until their `Destroyed`, however late. A time limit of 4 s from step 2 only reports (log line; §5-4) and the phase stays `Unloading`.
- A window creation of an old generation destroys its own window when it completes, whatever the phase (also during the rebuild's `Building`), and leaves the in-flight count. A restore accept checks its generation before its commit; a stale accept fails without consuming the answer (the crash copy is kept) and reports through its own error path.
- The model is not changed by the unload, so no extra save is needed (the periodic save and `Final` stay as they are).
- Restore ports are not cleared; `attach` becomes idempotent (the warning is dropped for the same ports). `restore.answer` accept in `Absent` after an unload is refused as with no UI (ADR-0447).
- `Failed` on the rebuild after an unload stays terminal as at launch (hold H2, §12).

### 5-4. Failure reporting (failure-reporting conventions · ADR-0446)
- Tray "Close windows" (a person's action, no window may remain): a tray box naming the windows that did not close (step 5), or that the unload is still waiting after 4 s (step 6).
- `window.unloadAll` (a command's action): the error reply (with the state and the remaining labels) and a log line; no box.

### 5-5. Bus command
- `window.unloadAll` (args {} → ok { state }) replies when the unload ends (`Absent`), fails (error, state `Built`), or at the 4 s report (error, state `Unloading`, the unload continues) — inside the daemon's 7 s budget for an ordinary command (`command_delivery.rs`), counting the main-thread hop. `#[effect(Write)]`, a new catalog generation; documented in `prompts/engram-help.md`. `window.showAll` already builds from `Absent`.

### 5-6. Not changed
- Hide stays hide (ADR-0229 / 0302). The daemon link, agents and the tray are untouched. State held only in a webview (an unsent draft) is lost on unload, as on Quit.

## 6. Tray menu (U3 — R7 · amends ADR-0444 decisions 1 and 9)
- `MenuAction` order: `toggle_main_window` (replaces `open_main_window`), `close_windows`, separator, `daemon_toggle`, separator, `toggle_autostart`, `toggle_start_on_launch`, separator, `quit_app`.
- `MenuView` gains the UI state: `Absent` | `Building` | `Shown` (main visible) | `Hidden` | `Unloading` | `Failed`. Window item label = "Hide main window" when `Shown`, else "Open main window". "Close windows" enabled only when `Shown` or `Hidden`.
- A click acts on the meaning last rendered (ADR-0444 decision 5): the tray remembers whether it last rendered "Hide" or "Open" and does that.
- Re-render triggers add: UI phase changes and shown/hidden changes of main.
- LLM paths (ADR-0444 decision 9): window item = `window.hideAll` / `window.showAll`; "Close windows" = `window.unloadAll`.
- Labels: en "Hide main window" / "Open main window" / "Close windows"; ko 「메인 창 숨기기」 / 「메인 창 열기」 / 「창 닫기」.

## 7. First-hide notice (U4 — R9)
- A hide carries its origin: `User` (title-bar eye-slash, OS close of main, tray item) or `Command` (bus `window.hideAll`, in-page `run` / `__engramCmd` calls of `window.close`). The title-bar button runs the registry command `window.close` through `fireAndForget` → `runAsHuman`; that human mark is carried to the shell close/hide as `User`, and every other caller of the same command is `Command`.
- Hook: `hide_main_ui` with origin `User`, when it actually hid at least one window and the flag is not set. `Command` hides neither show nor set it.
- Flag file `<data>/shell/state/notices.json` = `{ "trayHide": true }` (internal; not a setting). Set before showing, so a crash never repeats it.
- Form (default, see §12 hold H1): a non-blocking native information box through the existing dialog plugin (ADR-0281 pattern), title "Engram", text en "Engram keeps running in the tray. Open it again from the tray icon; quit from the tray menu." / ko 「Engram은 트레이에서 계속 실행됩니다. 트레이 아이콘으로 다시 열고, 종료는 트레이 메뉴에서 합니다.」

## 8. Quit confirmation (U4 — R10)

### 8-1. Setting
- New settings key `app.confirmQuit` (Choice "true"/"false", default "true") in `SETTINGS`. It is LLM-visible on purpose: with no settings screen, `settings.set app.confirmQuit true` is how "ask again" is restored (OBS `ConfirmOnExit` / qBittorrent `confirmOnExit` are user settings too).

### 8-2. Dialog
- `platform` gets a confirm-with-opt-out dialog: title, heading, body, confirm label, cancel label, check label → { confirmed, checked }. Windows = `TaskDialogIndirect` with a verification check, no owner window, brought to the foreground; the function is looked up at run time (`comctl32` + `GetProcAddress`), never imported statically, so crates linking `platform` without the v6 manifest still start. Lookup failure or other OSes = `Unsupported`; the shell then falls back to a plain OK/Cancel box through the dialog plugin (no check).
- Texts: title "Quit Engram"; heading en "Quit Engram?" / ko 「Engram을 종료할까요?」; body en "The daemon and every agent it runs will stop too." / ko 「데몬과 데몬이 실행 중인 모든 에이전트도 함께 종료됩니다.」; buttons "Quit" / "Cancel" (「종료」 / 「취소」); check "Don't ask again" (「다시 묻지 않기」).
- Flow: Quit click → setting false → `quit_in_order` as today. Setting true → the dialog runs on its own thread (never blocks the main thread — ADR-0281); a second Quit click while it is open is ignored. Confirm → if checked, write `app.confirmQuit=false` (a write failure is logged and does not stop the quit) → post `quit_in_order` to the main thread. Cancel → nothing; the check is not saved.

### 8-3. LLM surface
- Quit stays off the LLM surface (ADR-0451 exception unchanged); the setting is reachable through `settings.*`.

## 9. Docs
- `docs/reference/architecture.md`: the "its one UI build (`ui_host`)" sentence becomes "built on demand, unloaded by Close windows" (U3).
- Comments made false by U3 are rewritten in the same unit: `ui_host.rs` module head, `state/placement.rs` (one-build remark), `commands/popout.rs` invariant 4.
- `docs/reference/llm-command-conventions.md`: unchanged (no new exception).
- `prompts/engram-help.md`: `window.unloadAll`, `app.confirmQuit`.

## 10. Test plan
- U1: unit tests of the reconcile function (first run, same file via another path string with the entry on (data rewritten), moved with entry on / off / Task-Manager-disabled (not rewritten), moved with a failed registry write retried, copy, old names release and dev → this exe / other exe / unquoted path with spaces, cleanup: dead, alive, root absent, network path skipped, unparsable, name near-misses, own entry, already-deleted value, value repaired or exe back before the re-check; stored exe on a network path leaves the identity unchanged); platform registry test against a scratch subkey under HKCU (not `Run`) — write/list/delete/StartupApproved bytes/delete-absent; existing `AutostartEntry` tests keep passing. QA: `reg query` before/after with release builds in two folders run one after the other (AC1–AC5).
- U2: frontend test that each site carries the shared class; GUI: narrow slot screenshot (AC6).
- U3: `ui_host` request-table tests with `Unloading` (every request × phase); unload sequence over fake ports: destroy order, no model drop or tombstone on `Destroyed` of an unloading label, no spare rebuild, main destroyed only after the other labels' `Destroyed`, `Absent` only after the last `Destroyed` and no stale creation in flight, queued Show runs after `Absent`, a `destroy()` `Err` before main returns to `Built` with main, the 4 s report keeps `Unloading` and a late `Destroyed` still skips the model drop, a creation of an old generation destroys itself also during the next `Building`, spare mark cleared at `Absent` (the rebuild prewarms a spare), a stale restore accept keeps the crash copy, router emptied; `restore.answer` accept refused after an unload; `item_views` tests for the new items, labels per UI state, disabled state, click acting on the rendered meaning; `layout_commands` test that `window.unloadAll` reaches the port and replies after completion; GUI: unload with an agent running, then reopen — layout and pop-outs restored, agent still alive, WebView2 processes of the destroyed windows gone (also an immediate reopen right after the unload) (AC7–AC8, AC11).
- U4: notice logic over a fake flag store (User vs Command origin, once; the title-bar `runAsHuman` path is `User`, an in-page `run` of `window.close` is `Command`); quit decision over fakes (setting false → no dialog; confirm/cancel/checked; dialog Unsupported → plain box); `SETTINGS` schema test; i18n parity tests; QA: the daemon and platform test exes start (no static `TaskDialogIndirect` import); GUI/manual: Quit dialog confirm/cancel/check, restart (AC9–AC10). The tray menu click itself is checked by the user's manual test.

## 11. Implementation units
- U1 sign-in entry (platform + shell `sign_in`). Parallel with U2 (no shared files). — Implemented
- U2 status-text padding (frontend only). — Implemented
- U3 unload + `window.unloadAll` + tray menu (after U1 — shares `tray/*`, `lib.rs`, `ui_text.rs`).
- U4 notice + Quit confirmation (after U3 — shares `tray/actions.rs`, `ui_text.rs`, `platform`).
- Each unit ends with build and tests green.

## 12. Decisions

### User decided (2026-12-05, `README.md`)
- Per-install value name, ID + exe path in the data folder, move vs copy rule; delete StartupApproved on disable; prune own dead entries (exact names only); migrate the old name.
- Title bar unchanged; tray menu layout; "Close windows" = unload UI only, no parenthesis; first-hide notice once per data folder, persisted; Quit always confirms the daemon stop, with "Don't ask again", persisted.

### Main decided (default)
- Registry access in `platform`, policy in the shell; plugin kept only as the other-OS path.
- Identity file in `shell/config/install.json`; notice flag in `shell/state/notices.json`; Quit opt-out as the setting `app.confirmQuit` (LLM-visible so it can be turned back on).
- Unload phases, UI generation fence, main destroyed last, wait for every `Destroyed` (4 s limit only reports), failure back to `Built` only on a `destroy()` error (§5); bus name `window.unloadAll`.
- Window item acts on the rendered meaning (ADR-0444 decision 5).
- Notice only for hides a person started.
- Quit dialog = `TaskDialogIndirect` (run-time lookup) with a verification check; check saved only on confirm.
- Both old names (release and dev) migrate; exact-string match against this exe.
- Same-exe test by file identity.

### Asked in the closing report (hold — default applied)
- H1. First-hide notice form: default = native info box (no new dependency). Convention in qBittorrent (tray balloon) and Signal is an OS notification; that needs a notification channel the app does not have.
- H2. A failed rebuild after an unload: default = terminal `Failed` as at launch (recovery only by Quit, which stops the daemon); alternative = back to `Absent` so the next open retries.
- H3. Stored exe missing because its drive is absent (copied off a USB stick, then unplugged): default = treated as a move (the user's rule: missing exe → moved; the two installs then share one ID); alternative = an absent drive counts as a copy.
- H4. An old fixed-name value whose exe is gone is never cleaned (cleanup matches only the new names, per the user's "exact names only"): default = left alone.
- H5. Drive-letter reuse: another volume taking a removed USB install's letter makes that install's entry look dead to other installs' cleanup: default = accepted.
- H7. Unload liveness class (review rounds 1–3 each found new cases where the unload in §5 waits for an event that may not come or misses a late window: async `destroy()`, the time limit, a window Tauri lists but never created, a stale creation finishing after the label snapshot, a restore accept racing the generation bump, a late `window.unloadAll` joiner). Per the review rule the class is raised as a user choice instead of patching case by case. Default = §5 as written (cases open: never-created windows block the unload; stale creations must be tracked until their `Destroyed`; the restore accept's generation check must sit inside its commit under the layout lock; late joiners get an immediate reply; the in-flight count needs a release-on-every-exit guard; step 4's lock wording must keep layout → `UiCore` order). Alternative = "Close windows" ends the app process without stopping the daemon and starts a fresh tray-only instance (`--hidden`) once the old one has exited: no in-process unload, the tray icon disappears for a moment.
- H8. Sign-in edge class (review rounds 2–5 each found new environment cases in §3-3: UNC waits, cross-install races, lock waits on the UI path, links to network targets, unknown roots). The design was simplified (inline reconcile, local-disk-only probes, one bounded named mutex) and the last gaps closed by the safe side (unknown root = copy; 2 s bound) without a further review round. Default = accept the remaining exotic cases (a link from a local path to a network share; a suspended process holding the mutex up to the 2 s bound). Alternative = drop the cross-install cleanup (step 3) and keep only our own entry.
- H6. Quit dialog alternative raised by review: three plugin buttons (Quit / Quit and don't ask again / Cancel), no platform code, every OS; default = the check box the user chose.

### Not in scope
- A bus command for the sign-in toggle (not a new action; invoke only today).
- Narrower Quit confirmation by busy agents (after agent-harness-plugins).

## 13. Risks
- Two exes sharing one data folder (`ENGRAM_DATA_DIR`) alternate the "copy" rule and each start mints a new ID; values pointing at a live exe are not cleaned. Unsupported topology; logged at info when a copy is detected.
- Unloading: a per-window registry missed in §5-3 step 3 leaks or routes to a dead window; the coder lists every registry keyed by window label before coding.
- WebView2: the browser process may outlive the last webview, and recreating webviews on the same user-data folder while it exits may fail main's creation; measured in QA (immediate reopen).
- TaskDialog with no owner may open behind other windows; foreground is requested from the tray click context.
- Sign-in probes classify the root only; a local path that is a link to a network target can still wait on the network inside a probe (accepted limit, hold H8).

## 14. Review record
- 2026-12-06 · deep (lead + lifecycle lens + Codex gpt-6.2-sol high) · PASS with holds H1–H8 — remaining musts of the unload class moved to H7 and of the sign-in edge class to H8 per the same-class rule; U3 waits for the H7 answer · reviewed text = this commit.
