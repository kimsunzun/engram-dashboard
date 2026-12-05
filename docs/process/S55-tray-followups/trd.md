# TRD — Tray follow-ups (S55)

- Status: draft 0.1 · 2026-12-06 · PRD: `prd.md` 0.1 (R1–R12 · AC1–AC11) · canonical ADRs: ADR-0443 (amended by this TRD — the UI can be unloaded again, §5) · ADR-0451 (Quit stays off the LLM surface) · ADR-0281 (tray boxes do not block the main thread) · ADR-0266 (OS code in `platform`) · ADR-0372/0373 (UI text) · user decisions of 2026-12-05 in `README.md`.

## 1. Scope and relation to the PRD

| PRD | Where |
|---|---|
| R1–R5 per-install sign-in entry, move/copy, cleanup, migration | §3 · U1 |
| R6 status-text padding | §4 · U2 |
| R7 tray menu | §6 · U3 |
| R8 Close windows | §5 · U3 |
| R9 first-hide notice | §7 · U4 |
| R10 Quit confirmation | §8 · U4 |
| R11 bus commands | §5-4 · §8-3 |
| R12 en/ko texts | each unit |

## 2. Facts this design rests on (read in code, 2026-12-06)

- Autostart today: `tauri_plugin_autostart::init(.., Some(["--hidden"]))` in `lib.rs`; the plugin writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\engram-dashboard` = unquoted `<exe> --hidden` (name = `productName`, same for dev and release), deletes only the `Run` value on disable, and reads enabled = Run value present and `StartupApproved\Run` bytes not "disabled". Shell seam: `tray/actions.rs` `trait AutostartEntry` / `PluginAutostart`; read in `tray/mod.rs` `current_view`; invoke `commands/autostart.rs`. No bus command.
- The platform crate has `windows = "0.58"` without `Win32_System_Registry`; the shell may not depend on `windows`/`winreg` (CI platform gate 5). CI and release run on `windows-latest` only.
- Data folder: `discovery/layout.rs` `default_data_dir`; shell files under `shell/config` (`settings.json`) and `shell/state` (`state.json` screen state).
- Settings: `settings/registry.rs` `SETTINGS` (Choice kinds, every key LLM-visible through `settings.*`).
- UI host: `ui_host.rs` phases; `Built`/`Failed` are terminal ("one build per process", ADR-0443). Main is never destroyed (`commands/popout.rs` `cleanup_popup_window` invariant 4). A popout's `CloseRequested`/`Destroyed` drops it from the layout model (`drop_window_in_model`).
- Hide: every hide (title-bar eye-slash = `window.close` on main, OS close of main, bus `window.hideAll`, tray) ends in `tray::actions::hide_main_ui`.
- Quit: `tray/actions.rs` `quit_app` → `quit_in_order` on the main thread; no invoke or bus command (ADR-0451, test `no_registered_invoke_quits_the_app_or_stops_the_daemon`).
- Dialogs: `tauri-plugin-dialog` (rfd) message boxes, non-blocking (ADR-0281); no checkbox support. The shell exe already carries the comctl32 v6 manifest (`build.rs`), so `TaskDialogIndirect` is available.
- Tray: `tray/core.rs` `MenuAction` (5 items) · pure `item_views(lang, MenuView)`; `tray/mod.rs` `TrayItems::render` is the only writer; `MenuView` has no window state.

## 3. Sign-in entry per install (U1 — R1–R5)

### 3-1. Boundaries
- `platform` gets a startup-entry module: list the values under HKCU `Run` with a given name prefix (name + raw data), write a value, delete a value, read/write/delete the matching `StartupApproved\Run` value, and tell whether a path's root (drive or UNC share) exists. Windows = registry API (`Win32_System_Registry` feature); other OSes = `Unsupported`. No naming policy in `platform`.
- The shell owns the policy in a new `sign_in` module: identity file, value name, reconcile at start, enable/disable/is_enabled. `PluginAutostart` is replaced by an implementation of `AutostartEntry` over this module; `tauri-plugin-autostart` is removed (dependency, init, capability).
- The reconcile is a pure function over ports (registry, path exists, root exists, identity store, current exe) returning the list of actions, so every rule is unit-tested without the registry.

### 3-2. Data
- Identity file `<data>/shell/config/install.json` = `{ "id": "<12 lowercase hex>", "exe": "<absolute exe path>" }`. Written atomically.
- Value name `engram-dashboard::<id>`; data = `"<exe>" --hidden` (exe path quoted).
- `StartupApproved\Run`: on enable, write the "enabled" bytes only if the key exists (as the plugin did); on disable, delete our value.
- Enabled = our Run value exists and our StartupApproved value is not "disabled" (same reading as the plugin, so Task Manager's disable still shows as off).

### 3-3. Reconcile at start (once, in setup, before the first tray render; failures log a warning and never block start)
1. Identity: no file → new id, store current exe. Stored exe == current exe → keep. Stored exe missing → moved: keep id, store current exe, and if our value exists rewrite its data to the current exe. Stored exe present and different → copy: new id, store current exe (the copy starts off).
2. Migration: an old fixed-name `engram-dashboard` value whose exe (quoted or unquoted) is the current exe → write our new value with the same enabled state, then delete the old `Run` and `StartupApproved` values. An old value pointing elsewhere is left alone.
3. Cleanup: every value whose name matches exactly `engram-dashboard::` + 12 lowercase hex, is not ours, whose root exists and whose exe is missing → delete its `Run` and `StartupApproved` values. Root absent → skip. Anything else (other names, unparsable data) → skip.
- Paths compare case-insensitively after normalization (Windows paths).

### 3-4. Not changed
- The tray item and invoke `get_autostart`/`set_autostart` keep their shape; only the implementation behind `AutostartEntry` changes.

## 4. Status-text padding (U2 — R6)
- One shared style (a CSS class in the global stylesheet) = horizontal padding 8px + `text-align: center` (+ wrapping), applied at the five sites: `AgentList.tsx` empty list, `LayoutLeaf.tsx` connecting / no target / stopped (on the element that centers them), `.rg-status` in `referenceGraph.css` (`ReferenceGraphSlot.tsx`), `WindowLayout.tsx` `centerStyle` (boot failure, view loading). The four local copies of the centering style are replaced by it where they match; `SlotErrorBoundary` already conforms and is left as is.

## 5. Close windows — unload the UI (U3 — R8)

### 5-1. Amends ADR-0443
- `UiHost` gains `Built → Unloading → Absent`. Only `Built` can unload; `Absent`, `Building`, `Unloading` and `Failed` refuse (the tray item is disabled outside `Built`; the bus command returns an error with the current state). After `Absent`, the existing build-on-demand path builds again exactly as from a tray-only boot. A new ADR records this amendment (written after the PRD+TRD review, before coding).

### 5-2. The unload sequence (main thread, one at a time)
1. Phase `Unloading` (requests that arrive now: Show is queued and runs a build after `Absent`; Hide is a no-op).
2. Write the screen state now (the saver's immediate write), so the layout and the open pop-outs are on disk.
3. Mark the destroy as an unload, so the window event handlers do **not** drop pop-outs from the model, do not tombstone them, do not rebuild a spare, and do not hide-on-close main.
4. Destroy the spare(s), then every pop-out, then main.
5. Clear what assumed live windows: output Channels, shown-window set, first-paint holds, chrome/frame records, usage interest (same marks as a tray-only boot), restore ports.
6. Phase `Absent`; re-render the tray.
- Boot-only steps (the session-restore question, first-run things) do not run again on the next build.
- If a step fails, log it and continue to `Absent` with whatever windows are left destroyed; a window that refuses to close is reported through the tray failure box (failure-reporting conventions: user-started action → a box).

### 5-3. Not changed
- Hide stays hide (ADR-0229 / 0302). The daemon link, agents and the tray are untouched.

### 5-4. Bus command
- `window.unloadAll` (args {} → ok { state }), `#[effect(Write)]`, a new catalog generation; documented in `prompts/engram-help.md`. `window.showAll` already builds from `Absent`.

## 6. Tray menu (U3 — R7)
- `MenuAction` order: `toggle_main_window` (replaces `open_main_window`), `close_windows`, separator, `daemon_toggle`, separator, `toggle_autostart`, `toggle_start_on_launch`, separator, `quit_app`.
- `MenuView` gains the UI state: `Absent` | `Building` | `Shown` (main visible) | `Hidden` | `Unloading` | `Failed`. Window item label = "Hide main window" when `Shown`, else "Open main window". "Close windows" enabled only when `Shown` or `Hidden`.
- Click on the window item acts on the state at click time (shown → hide, otherwise open), not on the rendered label.
- Re-render triggers add: UI phase changes and shown/hidden changes of main.
- Labels: en "Hide main window" / "Open main window" / "Close windows"; ko 「메인 창 숨기기」 / 「메인 창 열기」 / 「창 닫기」.

## 7. First-hide notice (U4 — R9)
- Hook: `hide_main_ui` when it actually hid at least one window and the flag is not set.
- Flag file `<data>/shell/state/notices.json` = `{ "trayHide": true }` (internal; not a setting). Set before showing, so a crash never repeats it.
- Form (default, see §12 holds): a non-blocking native information box through the existing dialog plugin (ADR-0281 pattern), title "Engram", text en "Engram keeps running in the tray. Open it again from the tray icon; quit from the tray menu." / ko 「Engram은 트레이에서 계속 실행됩니다. 트레이 아이콘으로 다시 열고, 종료는 트레이 메뉴에서 합니다.」

## 8. Quit confirmation (U4 — R10)

### 8-1. Setting
- New settings key `app.confirmQuit` (Choice "true"/"false", default "true") in `SETTINGS`. It is LLM-visible on purpose: with no settings screen, `settings.set app.confirmQuit true` is how "ask again" is restored (OBS `ConfirmOnExit` / qBittorrent `confirmOnExit` are user settings too).

### 8-2. Dialog
- `platform` gets a confirm-with-opt-out dialog: title, heading, body, confirm label, cancel label, check label → { confirmed, checked }. Windows = `TaskDialogIndirect` with a verification check, no owner window, brought to the foreground. Other OSes = `Unsupported`; the shell then falls back to a plain OK/Cancel box through the dialog plugin (no check).
- Texts: title "Quit Engram"; heading en "Quit Engram?" / ko 「Engram을 종료할까요?」; body en "The daemon and every agent it runs will stop too." / ko 「데몬과 데몬이 실행 중인 모든 에이전트도 함께 종료됩니다.」; buttons "Quit" / "Cancel" (「종료」 / 「취소」); check "Don't ask again" (「다시 묻지 않기」).
- Flow: Quit click → setting false → `quit_in_order` as today. Setting true → the dialog runs on its own thread (never blocks the main thread — ADR-0281); a second Quit click while it is open is ignored. Confirm → if checked, write `app.confirmQuit=false` (a write failure is logged and does not stop the quit) → post `quit_in_order` to the main thread. Cancel → nothing; the check is not saved.

### 8-3. LLM surface
- Quit stays off the LLM surface (ADR-0451 exception unchanged); the setting is reachable through `settings.*`.

## 9. Docs
- Reference file this work changes: `docs/reference/architecture.md` only if it states the "UI built once per process" rule (U3 fixes the sentence); otherwise none.
- `docs/reference/llm-command-conventions.md`: unchanged (no new exception).
- `prompts/engram-help.md`: `window.unloadAll`, `app.confirmQuit`.

## 10. Test plan
- U1: unit tests of the reconcile function (first run, same exe, moved with entry on/off, copy, old name → this exe / other exe, cleanup: dead, alive, root absent, name near-misses, own entry); platform registry test against a test-only subkey under HKCU (not `Run`) — write/list/delete/StartupApproved bytes; existing `AutostartEntry` tests keep passing. QA: `reg query` before/after with a release build in two folders (AC1–AC5) in an isolated data folder.
- U2: frontend test that each site carries the shared class; GUI: narrow slot screenshot (AC6).
- U3: `ui_host` request-table tests extended with `Unloading` and the `Built→Absent→Building` path; unload-sequence test over fake ports (order, no model drop, no spare rebuild, state written first); `item_views` tests for the new items, labels per UI state, disabled state; `layout_commands` test that `window.unloadAll` reaches the port; GUI: unload with an agent running, then reopen — layout and pop-outs restored, agent still alive, WebView2 renderer processes of the destroyed windows gone (AC7–AC8, AC11).
- U4: notice-once logic over a fake flag store; quit decision over fakes (setting false → no dialog; confirm/cancel/checked); `SETTINGS` schema test; i18n parity tests; GUI/manual: Quit dialog confirm/cancel/check, restart (AC9–AC10). The tray menu click itself is checked by the user's manual test.

## 11. Implementation units
- U1 sign-in entry (platform + shell `sign_in` + plugin removal). Parallel with U2 (no shared files).
- U2 status-text padding (frontend only).
- U3 unload + `window.unloadAll` + tray menu (after U1 — shares `tray/*`, `lib.rs`, `ui_text.rs`).
- U4 notice + Quit confirmation (after U3 — shares `tray/actions.rs`, `ui_text.rs`, `platform`).
- Each unit ends with build and tests green.

## 12. Decisions

### User decided (2026-12-05, `README.md`)
- Per-install value name, ID + exe path in the data folder, move vs copy rule; delete StartupApproved on disable; prune own dead entries; migrate the old name.
- Title bar unchanged; tray menu layout; "Close windows" = unload UI only, no parenthesis; first-hide notice once per data folder, persisted; Quit always confirms the daemon stop, with "Don't ask again", persisted.

### Main decided (default)
- Registry access in `platform`, policy in the shell; plugin removed (one owner of the value, no fight over names).
- Identity file in `shell/config/install.json`; notice flag in `shell/state/notices.json`; Quit opt-out as the setting `app.confirmQuit` (LLM-visible so it can be turned back on).
- Unload sequence and states (§5); bus name `window.unloadAll`.
- Window item acts on the state at click time.
- Quit dialog = `TaskDialogIndirect` with a verification check (the dialog plugin has no check); check saved only on confirm.
- Cleanup also accepts quoted and unquoted data; UNC root unreachable = skip.

### Asked in the closing report (hold — default applied)
- First-hide notice form: default = native info box (no new dependency). Convention in qBittorrent (tray balloon) and Signal is an OS notification; that needs a notification channel the app does not have (toast registration for an unpackaged exe or our own notify icon).

### Not in scope
- A bus command for the sign-in toggle (not a new action; invoke only today).
- Narrower Quit confirmation by busy agents (after agent-harness-plugins).

## 13. Risks
- Two exes sharing one data folder (`ENGRAM_DATA_DIR`) alternate the "copy" rule and each start mints a new ID; old values pointing at a live exe are not cleaned. Unsupported topology (one client per data folder); logged at info when a copy is detected.
- Unloading: any per-window registry not cleared in §5-2 step 5 leaks or routes output to a dead window; coder lists every registry keyed by window label before coding.
- Destroying main breaks code that assumed main always exists (`get_webview_window("main")` callers): callers must handle `None` as in a tray-only boot.
- WebView2 browser process may outlive the last webview; measured in QA, reported if it does.
- TaskDialog with no owner may open behind other windows; foreground is requested from the tray click context.

## 14. Review record
- (none yet)
