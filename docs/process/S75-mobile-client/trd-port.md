# TRD - stage 2: the PC screens run on Android (S75)

**Status:** Implemented · 2026-12-28 · builds on `trd-structure.md` (stage 1, ADR-0551). ADRs to write after the review: how the Android project is kept and built (amends 0137 for the debug identifier) · a phone restores its screen without asking (the restore question of S21-storage) · settings without a second window (amends 0462 d3 and 0508 d3 for a host with one window).

What to build is settled in `README.md`: the PC screens as they are; long press = right click, one tap = double click; changes to screens beyond that belong to stage 4. The link comes in stage 3; until then the app starts, keeps tabs and settings, and says that no PC is added. Conventions: `docs/research/mobile-port-and-link-conventions-2026-12-27.md` (called MC with its question number), `docs/conventions/ui-conventions.md` C32 - C53. Facts about Android: `android-spike.md` (called SP).

## 1. Scope

- **In:** `src-tauri/src/mobile/` · the Android project `src-tauri/gen/android/` · a build script and a CI job · the page's touch layer and system-bar insets · what one window and an app ended by the system need in shared code.
- **Out:** link, "Add PC", folder picker (stage 3) · phone layout, bottom bar, dragging by touch, notifications, file preview, keeping typed chat text over an app end (stage 4; the PC app loses it too, by a comment in `RichSlot.tsx`) · iOS · signing for release and publishing (a release decision; the script builds an unsigned release APK and a debug one) · the light and e-ink themes beyond what they do already.

## 2. The phone's shell (`src-tauri/src/mobile/`)

| File | Holds |
|---|---|
| `run.rs` | builder: opener, dialog, boot wrapper; `load` → `manage` → `boot` → `connect` in the first plugin's setup, one window `main` in setup, events, its part of the invoke list |
| `window.rs` | `WindowHost`: `open` refuses, `can_open` answers no, `claim_spare` none · `WindowControl`: every plan applied without effect, state = shown and focused between Resumed and Suspended · `RestoreWindows` for one window |
| `invokes.rs` | the invokes stage 1 listed for the phone: window measures, `window_frame` (no caption buttons, not maximized), `window_role` = main, `webview_painted`, `report_window_min_width` (accepted, ignored), `tab_drop` (targets inside the window), `daemon_start` (a person asks the PC: one new connect, after another try of an endpoint that failed), `daemon_status`, and one of its own: `app_to_background` |
| `no_link.rs` | endpoint source that answers "no PC added"; stage 3 replaces it. The shared endpoint answer and the state band get that value ("No PC added yet"), and the driver does not retry on it: today a missing endpoint reads "Could not connect to the daemon" and is asked for again for ever (SP 2b I) |

- **Data folder:** `app_data_dir()` of Tauri's path API, read in the first plugin's setup, before any window. Nothing falls back to the executable's folder (SP 2b G: an app that saves nothing and does not say so). The start checks that the folder can be written; if not, the notice band says "Engram cannot save on this phone. Tabs are lost when the app closes, and settings cannot be changed." (own text and own value in `restore.status`; the existing "not saving" text speaks of a session that ended badly).
- **Exit policy:** no prevented exit. Back never reaches it (section 4).
- **Not on the phone:** tray, sign-in start, pre-warmed window, first-paint gate, window bounds, title, launch-block window (its bus command answers `CONFLICT`, as a refusing host does today).
- **Invokes the phone does not have**, and what the page does instead:

| Invoke | On a phone |
|---|---|
| `draft_quit_held`, `draft_quit_cancel` | the quit question is not mounted: nothing quits a phone |
| `show_launch_blocked` and its two companions | not called; nothing can be launched before stage 3, which shows the reasons as a dialog in main |
| `os_pick_folder` | not called: a phone asks in the page (stage 3, L5b); until then the button was disabled |
| `os_open_path`, `os_reveal` | "Open" and "Show in folder" are not shown; a tap on a library file opens its detail pane |
| `show_main_ui`, `hide_main_ui`, autostart, pre-warmed window, snap overlay, `discover_daemon`, `read_daemon_info` | not called: their controls are hidden (section 5) |

- **LLM path:** the page's `__engramCmd` registry works as on the PC; the shell's bus commands have no caller until stage 3, which decides that agents do not move a phone's screen (exception to ADR-0307 to record there).

## 3. One window and an app that the system ends (shared code)

| # | Decision | Basis · rejected |
|---|---|---|
| E1 | `WindowHost` gets `can_open(&self) -> bool`. Where it is false: "open settings" makes a tab in main (or shows the one that is there); `window.create`, moving a slot without a target window and docking a tab into a new window are refused before the model changes, and the page hides those items | SP 2b A - C; the four callers of `open` in `layout/apply.rs`. Rejected: letting each call fail - settings would be out of reach. A saved state with several windows cannot occur on a phone and gets no code |
| E2 | **The phone restores without asking, unless starts fail in a row.** A small file beside the state counts starts that did not settle: read at boot, then +1 written at once. **A start settles (count 0) when main has shown its tabs for 10 s with no restore question open, whichever screen that is** (restored, empty, after Yes or No), or when the app is suspended while its tabs are shown and no restore question is open, however short that was. The page reports three things: tabs shown, tabs could not be loaded, the error page took over; only the first settles, the last two never do. If the count read is 0 to 2 the saved state is restored whatever its clean-exit mark says; from 3 on the PC's rule applies (empty screen, copy aside, question). An unreadable count reads as 0; if it cannot be written the start goes on. An unanswered copy still asks first, as on the PC | MC 8: Android ends apps as a matter of course and expects the same screen back. Firefox counts crashes since the last clean start the same way and shows its restore page only on repeated ones (`SessionStore.sys.mjs`, `recentCrashes`, `#needsRestorePage`, read 2026-12-27). Rejected: using the clean-exit mark - only the final write sets it, a phone has none; never asking - a state that kills the app would come back for ever. Three starts: tried on the emulator, leaving at once twice in a row happens on a healthy app with a slow start. 10 s: unverified value |
| E3 | On `Suspended` the screen state **and the preset drafts** are written at once, without the delay and without closing the session; no mark is set | MC 8. Drafts wait 1 to 5 s today (`preset_drafts` `CHECKPOINT_DELAY`, `CHECKPOINT_MAX_INTERVAL`) |
| E4 | The page learns the form factor from `data-device="phone"` on `<html>`, set by the same kind of start script that sets theme and language; one module of the page (`src/device/`) reads it. CSS asks for touch with `pointer: coarse` / `hover: none`, not for the device | C32: size and input decide, not the device type; the attribute is only for what a window cannot do (open a second one, caption buttons, local files). Rejected: a new global handle - forbidden by the control-surface rule |

## 4. Android project

- `tauri android init` once; the generated project is committed (list in SP 5), because our changes live in it. Changed: minSdk 26, backup off with data-extraction rules (MC 9), our icons, `kotlin.incremental=false` (SP 5), the `VIBRATE` permission, `gradlew` with LF line ends in `.gitattributes`, debug build with `applicationIdSuffix ".dev"` so that a debug app stands beside a release one, as on the PC.
- `MainActivity`: bottom padding = keyboard inset while it is visible; system bars reach the page as `env(safe-area-inset-*)` with `viewport-fit=cover`, native padding on WebViews older than 140 (MC 5, after Capacitor). Back: the page listens only while a layer is open (section 5); otherwise `MainActivity`'s own callback sends the task to the background (`moveTaskToBack`) and the process stays (SP 2b D, E: a finished activity leaves a blank app or ends in a crash). `app_to_background` is the same action for the page and the LLM path. The call itself was not tried in the spike: first thing to check in Q1.
- One activity, `singleTask`; rotation, fold and split screen do not recreate it (`configChanges`, as the template has).
- **Build:** `scripts/build-android.mjs [--release] [--target arm64|x86_64]`. **The Tauri CLI goes on doing everything it does** (page build, feature `custom-protocol`, generated Kotlin, plugin projects, proguard rules, version, library); only its last step needs symbolic links, which Windows allows with Developer Mode only (SP 4). The script:
  1. refuses an inherited `TAURI_CONFIG`, sets the NDK variables, notes the content of the tracked files under `gen/schemas/`;
  2. runs `tauri android build`. If it ends well, done. If it ends with the symbolic-link message and nothing else, it copies the library to `jniLibs/` and the config to `assets/` and runs Gradle's assemble task without the `rustBuild` tasks (the spike's way, proven);
  3. any other failure is a failure;
  4. puts the tracked `gen/schemas` files back, so an Android build does not flip them; the two Android schema files are git-ignored.
  ABIs: arm64-v8a, x86_64 for the emulator (MC 9). `npm run android` builds the debug app, installs it on the one connected device and starts it. Rejected: own `cargo build` plus Gradle - it would have to repeat eight things the CLI does and follow each of its versions.
- **CI:** `cargo check` of the shell library for `aarch64-linux-android` as a job of the full run (the push run stays at gates and frontend, ADR-0544), with a pinned NDK. It is the wall behind the folder rule of ADR-0551.

## 5. The page

New code stands in `src/device/`; existing components change by one line where a rule applies to them.

| Topic | Rule | Basis |
|---|---|---|
| Long press | the browser's own `contextmenu` event, time and tolerance are the phone's. Rows, tabs and empty slots: the menu; they get `user-select: none` on touch. **On chat text selection wins** (also in the DOM viewer). In the terminal the hold opens the menu: xterm draws on a canvas and has no text to select by touch. Every filled slot shows a "⋮" in its corner under `pointer: coarse` that opens the slot menu. Tabs have no menu today and get one on touch: Rename, Move left, Move right, "Move into split…", Close. One haptic tick when a menu opens (`navigator.vibrate`, 10 ms: unverified value) | C37, MC 1 |
| One tap = double click | on a tap (`pointerType: touch`), rows that open on double click select and open; the expand arrow only expands; a second tap within 300 ms and the double click after a touch are ignored, so a double tap does not enter a folder and then open what lies there | user; MC 2. 300 ms: Android's double-tap timeout |
| HTML5 dragging | off when the pointer is coarse and no fine one exists; what it did gets a menu item on touch (table below) | MC 3; dragging by touch is stage 4 |
| Splitter bars | work by touch already; touch area 24 px, also for the library's own bars | MC 3 |
| Back | **a list of open layers of its own** (`src/device/backLayers.ts`), not the popup registry of ADR-0530: that one feeds the PC's Esc key, and a notice registered there would take Esc from a terminal. The newest layer closes, a dialog closes as [Cancel], a question that must be answered stays. `Modal` and `FloatingLayer` get a **required** answer to Back (close, must be answered, or "not a layer" for tooltips and the detail card), so a new popup cannot be left out. The popups with their own Esc handler (`UnsavedDrafts`, `AddItemsPopover`, `NewAgentPresetPicker`, `LaunchNoticePopup`, `FolderSection`, the PC dialogs) and the usage popup register there too. No made-up Esc key: in the chat Esc interrupts the agent | MC 4 |
| Controls shown on hover | always visible under `hover: none` | C-row of MC 6 |
| Sizes | rows and icon buttons 48 px high under `pointer: coarse` where only padding changes, never under 24; no page zoom, no shrinking | MC 7 |
| Insets | title row and bottom edge get the safe-area padding | SP 8.3 |
| Hidden on a phone | minimize, maximize, close to tray, "new window", pop-out, "Open", "Show in folder", start-with-Windows and other rows that only a PC has | E1 |

| Drag today | Menu item on touch |
|---|---|
| tab along the tab bar | tab menu: Move left, Move right |
| tab into a split | tab menu: "Move into split…" → left, right, top, bottom of the tab **that was visible before the press** (pressing a tab shows it; the mouse drag remembers the earlier one the same way), or, if that is the pressed tab or it is gone, the neighbour the mouse drag would show (`succession`); not offered with one tab. Goes through the phone's `tab_drop` invoke, as Move left and Move right do |
| slot or tab into a new window | none: one window |
| agent under another agent | agent menu: "Move under…" → list of agents, "Top level" |
| rows of a preset | row menu: Move up, Move down (today Alt + arrows) |

- `minWindowSize` and the split clamp use the phone's real size; a tab saved with more splits than fit keeps them (the PC's rule), scrolling inside slots. One slot per page is stage 4.

## 6. Pieces

| Piece | Contents | Needs |
|---|---|---|
| Q1 | Android project, build script, `mobile/` with the start-up, "no PC" answer, CI check: the app starts from a fresh clone and shows the page; Back sends it to the background | stage 1 |
| Q2 | E1 - E3 in shared code with tests on the PC, and the three page reports of E2 (a small edit in `WindowLayout.tsx` and `RootErrorBoundary.tsx`, allowed before S79 lands) | after Q1 (they meet in `mobile/window.rs`, `invokes.rs` and `run.rs`) |
| Q3 | page: `src/device/`, section 5 | S79 in master, or its files left alone (below) |

S79 changes nearly every screen file until it lands. If it is not in master when Q3 starts, Q3 does only what lives in new files and its own CSS (insets, touch sizes, hover, the drag switch, reading the device); the back list with its required answers, "⋮", the tab menu, the row menu items and the tap rule wait for the merge.

## 7. Test plan

- Unit: `can_open` false in the four callers · the start count: settled, two unsettled in a row (no question), three in a row, then Yes and then No (the next start does not ask again), first start ever, tabs not loaded, error page, suspended before the tabs are shown, 1 s after, and with the question open, an unanswered copy, an unreadable count · state and drafts on `Suspended` · every `Modal` and `FloatingLayer` user answers Back; order; a question that must be answered · tap, double tap, double click with a mouse · on the PC, Esc in a terminal with a notice open still reaches the terminal · drag switch by pointer kind · each menu item of the drag table, holding the visible tab included · every invoke the page calls exists on the phone or is in the table of section 2.
- Build: a fresh clone builds the debug app; an x86_64 release APK signed with the debug key is installed on the emulator and starts; the tracked schema files are unchanged after both.
- Emulator (API 35, x86_64): start, tabs, splits, long-press menu, settings as a tab, rotation, Home and return, kill and start (no question), Back from menu, dialog and page, keyboard over a text field, status bar and gesture bar free, theme change. Through DevTools over `adb` (SP 4.6) and screenshots.
- PC: affected set and the GUI scenes of stage 1 that touch windows, settings and restore.
- A real phone: rows in `docs/unverified-tests.md` for the user.

## 8. Risks

- HTML5 drag and the context menu on the same element disagree in the sources (MC 3): tried on the emulator in Q3 before the rule is final.
- WebView versions: one old and one new WebView to test; the emulator has one. The old one stays unverified.
- Tauri recreates the activity badly (tauri#16668); `configChanges` avoids it for the common cases, "Don't keep activities" is not covered.

## Reference

`docs/architecture.md` (processes: the phone app; where to look: `mobile/`, `gen/android/`) · `CLAUDE.md` "Modules" · `docs/workflow/` one page on building and running the Android app.

## Review record

Passed 2026-12-27 · full, one family (Claude lead, checked by a second Claude reviewer; no Codex by the user's scope setting) · PASS · reviewed version = the commit that adds this line.
