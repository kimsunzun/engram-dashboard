# TRD — Tray follow-ups (S55)

- Status: reviewed 0.9 · 2026-12-06 — §5 rewritten after the user decided H7 (0.7), reviews applied (0.8, 0.9); the rest stays as reviewed in 0.6 · earlier: reviewed 0.6 (PRD+TRD review rounds 1–5 applied; §3-3 simplified to inline reconcile + local-disk-only probes; the sign-in edge class is held, §12 H8; the unload liveness class is held, §12 H7) · PRD: `prd.md` 0.3 (R1–R12 · AC1–AC11) · canonical ADRs: ADR-0443 (amended — the UI can be unloaded again, §5) · ADR-0444 (amended — decision 1 menu table, decision 9 LLM paths, §6) · ADR-0451 (Quit stays off the LLM surface) · ADR-0446 / failure-reporting conventions · ADR-0281 (tray boxes do not block the main thread) · ADR-0266 (OS code in `platform`) · ADR-0372/0373 (UI text) · user decisions of 2026-12-05 in `README.md`.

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

Status: rewritten 0.7 (2026-12-06) after the user's decision on H7 — keep the process and the tray, destroy every window, rebuild by the existing build-on-demand path; follow mature practice and drop the edge-case machinery of 0.6 (generation fence, roll back to `Built`, 4 s report box, per-label unloading set). 0.8 applies the 0.7 review; 0.9 the 0.8 delta review (restore and unload never overlap; classification inside the drop's lock; Absent and the queued Show in one step). Research: `docs/research/ui-teardown-close-windows-2026-12-06.md`. Code facts: `docs/process/S55-tray-followups/u3-code-facts.md`.

### 5-1. Amends ADR-0443
- `UiPhase` gains `Unloading`: `Built → Unloading → Absent`. Only `Built` can unload (not `Building` — a build's `run_claimed` would overwrite the phase; not `Failed`). After `Absent` the existing build-on-demand path builds again exactly as from a tray-only boot (boot-only steps stay outside the build). A new ADR records the amendment (after this review, before coding): it amends ADR-0443 decisions 3 and 4 ("terminal", "one build per process"), notes that a pending Show returns in the form of 5-5, and amends ADR-0447 decision 3 (restore accept is refused during `Building`).

### 5-2. One gate refuses creations
- `ui_gate` refuses `Unloading` like `Absent` (`UI_NOT_OPEN`). Every creation already passes it (pop-out open/claim/move, spare build worker, window_ctl apply, layout moves, restore accept on the bus). The human `restore_answer` invoke (`commands/state.rs`) gets the same `require_ui` check.
- A creation that passed the gate before the unload began finishes later. `build_window` (`commands/popout.rs`) — the one builder of every runtime window (fresh pop-outs, spares, restore `open_hidden`, restored pop-outs) — re-checks the phase after `build()` returns (the label is then in Tauri's list) and destroys the window when the phase is not `Building`/`Built`; the caller takes its existing failure path (`withdraw_new_window`, `SpareBuild::Failed`, restore `destroy_all`). A window that lands after `Absent` while a queued Show already moved the phase to `Building` stays as a window of the new build (the single spare slot prevents a second spare) — accepted.
- Every place that matches phases exhaustively gets an `Unloading` arm (`ui_gate`, `decide`, `request_seen`, `RequestFound`, `request_llm_show`, `show_step`) and the per-phase test tables grow; `build` / `run_claimed` / `fail_claimed` need no change (no build overlaps `Unloading`). `show_ran` maps a skipped job to `Quitting` only when exiting; otherwise to `Building`.

### 5-3. The unload
1. Main thread: refused while the crash-copy question is unresolved (from the boot until its answer has finished — the restore service's own state, read before the UiHost lock, which stays a leaf); otherwise phase `Unloading` under the UiHost lock. So a restore and an unload never overlap: no restore can commit a layout the unload trims (`forget_vanished`), and no accept can run during a later rebuild. Restore accept itself requires `Built` on both callers (bus and invoke); a refused accept leaves the copy awaiting.
2. `destroy()` every webview window (main, pop-outs, spare) — order does not matter. A `destroy()` error is logged; nothing is rolled back.
3. Each `Destroyed` runs the existing per-window cleanup in `lib.rs` unchanged, with one exception: while the phase is `Unloading`, `drop_window_in_model` decides inside its own layout lock whether the label is a live model window (not closing) and then keeps it (model entry, number and tombstone stay) so the rebuild reopens it — deciding in the same lock means a new-window commit lands either before (kept, reopened) or after (tombstone refuses it, rolled back). Other labels (a pop-out the user closed just before, a window never inserted) take the normal path. Channel unregister stays outside the skip. `destroy()` emits no `CloseRequested`, so the Destroyed path is the only model-drop path an unload reaches.
- The model is not changed by the unload; no extra save is needed.

### 5-4. All gone → `Absent`
- When the last window's `Destroyed` empties the store, Tauri raises `ExitRequested { code: None }`; the handler already prevents it. While the phase is `Unloading` it then, in this order: under the layout lock empties the output router and sends Unsubscribe for the agents it held (router first, as `drop_window_in_model` does, so a replay request taken in between finds no target); releases the lock; marks every model window hidden for usage (`mark_model_windows(false)`, which takes the layout lock itself) — the state a tray-only boot has; then, under one UiHost lock, sets `Absent` and, if a Show was remembered and the app is not exiting, claims the rebuild with that Show's activation (no other request can claim `Building` in between); re-renders the tray. Doing this at `Absent` rather than at the start means a first-paint reveal or restore `set_shown` during `Unloading` cannot leave a window marked visible.
- Tauri frees a label before our `Destroyed` handler runs, so the rebuild can reuse main's and the pop-outs' labels. The restore ports are attached once; a rebuild skips re-attaching them (no "twice" warning).

### 5-5. Requests during `Unloading`
- Show (tray, relaunch, `window.showAll`): remembered once, with the strongest activation asked; runs at `Absent`. Hide: no-op. "Close windows" / `window.unloadAll` again: destroys any window that is still there (retry) and clears a remembered Show.

### 5-6. Replies and failure reporting (failure-reporting conventions · ADR-0446)
- Tray "Close windows": no box. A `destroy()` error is a log line; the item stays enabled during `Unloading` (§6), so pressing it again retries.
- `window.unloadAll` answers at once with the state, like `window.showAll` (ADR-0443), after the main thread took the admission decision of 5-3 step 1 (it does not wait for `Absent`): `Built` → starts the unload, ok `{ state: "unloading" }`, or, when the crash-copy question is unresolved, error `CONFLICT` that names it and the commands that clear it (`restore.status` / `restore.answer`); `Unloading` → retry, ok `{ state: "unloading" }`; `Absent` → ok `{ state: "absent" }`; `Building` / `Failed` / quitting → error naming the state. No waiter, no timeout.

### 5-7. Bus command
- `window.unloadAll` (args {} → ok { state }) as 5-6. `#[effect(Write)]`, a new catalog generation; documented in `prompts/engram-help.md`. `window.showAll` already builds from `Absent`.

### 5-8. Not handled on purpose (mature practice — research report)
- No roll back to `Built` on a `destroy()` error (it fails only when the window message queue cannot take a post); the phase stays `Unloading`, "Close windows" retries, Quit still works.
- No generation fence; the builder re-check (5-2) covers late creations.
- No "still waiting" box and no wait in `window.unloadAll`.
- Tauri keeps JS-listener entries keyed by a webview label (tauri `event/listener.rs`); a reused label carries a few stale ids per cycle, as a page reload does. QA looks at the console after Close → Open.

### 5-9. Risk carried to QA
- Reopening at once while the WebView2 browser process of the destroyed windows is still exiting may fail main's creation (WebView2Feedback #2495; research report) → phase `Failed` (terminal; Quit recovers). Not reproduced. QA runs Close → Open and Close → relaunch the exe immediately, many times; a fallback is designed only if it reproduces.

### 5-10. Not changed
- Hide stays hide (ADR-0229 / 0302). The daemon link, agents and the tray are untouched. State held only in a webview (an unsent draft) is lost on unload, as on Quit.
- Stale comments that say main lives as long as the app (`commands/popout.rs` cleanup, `lib.rs` Destroyed arm, `view_commands.rs`) are rewritten in the same change.

## 6. Tray menu (U3 — R7 · amends ADR-0444 decisions 1 and 9)
- `MenuAction` order: `toggle_main_window` (replaces `open_main_window`), `close_windows`, separator, `daemon_toggle`, separator, `toggle_autostart`, `toggle_start_on_launch`, separator, `quit_app`.
- `MenuView` gains the UI state: `Absent` | `Building` | `Shown` (main visible) | `Hidden` | `Unloading` | `Failed`. Window item label = "Hide main window" when `Shown`, else "Open main window". "Close windows" enabled when `Shown`, `Hidden` or `Unloading` (the retry of §5-6); greyed out in `Absent`, `Building` and `Failed`. `Shown` / `Hidden` come from `ShownWindows` (ADR-0450 decision 4), not OS visibility. "Close windows" is also greyed out while the crash-copy question is unresolved (§5-3); the tray re-renders when it is resolved.
- A click acts on the meaning last rendered (ADR-0444 decision 5): the tray remembers whether it last rendered "Hide" or "Open" and does that.
- `MenuView` also takes "crash-copy question unresolved". Re-render triggers add: UI phase changes, shown/hidden changes of main, and the crash-copy question resolved (`RestoreNotifier`, after the restore lock is released).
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
- U3: `ui_host` request-table tests with `Unloading` (every request × phase; `show_ran` Skipped → `Building` unless exiting); `build_window` re-check over a fake phase (destroys in `Unloading`/`Absent`, keeps in `Building`/`Built`); `Destroyed` skip: a live model pop-out keeps its entry, number and no tombstone while unloading, a closing or never-inserted label takes the normal path, Channel unregister always runs; `Absent` step order (router emptied before Unsubscribe, usage marked hidden, then `Absent` with the remembered Show's claim in the same UiHost lock; exiting wins); unload refused while the crash-copy question is unresolved (and the tray item greyed out); restore accept refused unless `Built` on both callers (copy stays awaiting);  `window.unloadAll` replies per phase at once; a second unload clears a remembered Show; `item_views` tests for the new items, labels per UI state, enabled in `Unloading`, click acting on the rendered meaning; `layout_commands` test that `window.unloadAll` reaches the port. GUI: unload with an agent running, then reopen — layout and pop-outs restored, agent still alive, WebView2 processes of the destroyed windows gone; Close → Open and Close → relaunch immediately, repeated (§5-9); console after reopen (stale listener ids, §5-8) (AC7–AC8, AC11).
- U4: notice logic over a fake flag store (User vs Command origin, once; the title-bar `runAsHuman` path is `User`, an in-page `run` of `window.close` is `Command`); quit decision over fakes (setting false → no dialog; confirm/cancel/checked; dialog Unsupported → plain box); `SETTINGS` schema test; i18n parity tests; QA: the daemon and platform test exes start (no static `TaskDialogIndirect` import); GUI/manual: Quit dialog confirm/cancel/check, restart (AC9–AC10). The tray menu click itself is checked by the user's manual test.

## 11. Implementation units
- U1 sign-in entry (platform + shell `sign_in`). Parallel with U2 (no shared files). — Implemented
- U2 status-text padding (frontend only). — Implemented
- U3 unload + `window.unloadAll` + tray menu (after U1 — shares `tray/*`, `lib.rs`, `ui_text.rs`). — Implemented (tray-click checks in the user checklist)
- U4 notice + Quit confirmation (after U3 — shares `tray/actions.rs`, `ui_text.rs`, `platform`). — Implemented (Quit dialog checks in the user checklist)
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
- H7 — closed 2026-12-06 by the user: keep the app process and the tray, destroy only the UI and rebuild it — 「앱 프로세스는 놔두고 … 아이콘은 놔두고 UI만 파괴했다가 살리고 하면 되는거잖아」; and follow mature apps rather than handling every case — 「성숙한 것들 보고 무시할건 무시하고 말건 말고」. The process-restart alternative (recommended by main) was rejected. §5 rewritten 0.7 accordingly.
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
- 2026-12-06 · §5–§6 0.7→0.9 · deep (lead + lifetime lens + Codex gpt-6.2-sol high) · PASS — reviewed text = this commit.
- 2026-12-06 · deep (lead + lifecycle lens + Codex gpt-6.2-sol high) · PASS with holds H1–H8 — remaining musts of the unload class moved to H7 and of the sign-in edge class to H8 per the same-class rule; U3 waits for the H7 answer · reviewed text = this commit.
