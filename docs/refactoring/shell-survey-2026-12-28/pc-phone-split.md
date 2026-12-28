# Shell survey, theme D: is the PC / phone split sound?

Checkout: I:/engram-qa/shell-survey at 713d51ad9 (mobile branch tip). v0.5.0/feat/chrome-ui (480a0993b) is an ancestor of it, so its changes are included.
"Read" = opened in this run. "Inferred" is marked. No build, test or app run was made.
Paths are under src-tauri/src/ unless they start with src/, crates/ or .github/.

## Verdict
The split is sound and is the right base: one written rule, a strong parser-based test, an Android compile job in CI, and seams that are mostly traits that existed already.
What is left is small. Android is treated as "mobile", a few contracts between the two sides are held by hand, and the shared daemon link carries special cases of both sides.
None of it argues for holding the merge; do the follow-ups after it.

## The rule and what holds it (Q1)
- Rule: ADR-0551, pc/mod.rs head. Shared unless it needs a window beyond the first, the tray, or this machine's daemon and files. Shared code never names pc or mobile.
- Held by: tests/pc_boundary.rs (syn-parsed; path and cfg rules, with planted hits and misses); CI "android gate 1" (cargo check --lib for aarch64-linux-android); CI "platform gate 4" (fixed file list for OS cfg); src/device/phoneInvokes.test.ts (page invokes against the phone's list).
- Can break with nothing failing:
  - PC-only code written into shared files. Nothing asks "who uses this"; the test checks direction only.
  - The shape of an invoke both sides define (finding 2).
  - The phone's start order: mobile/run.rs, invokes.rs, background.rs and link/android.rs are cfg(not(test)), so they are compile-checked only. The android job does not run on ordinary branch pushes.
  - The ADR-0451 guard (pc/run.rs, no_registered_invoke_quits_the_app_or_stops_the_daemon) reads the shared list and the PC's, not mobile/run.rs. No such invoke is there today.
  - Known and stated in the test head: include! and paths a macro assembles.

## cfg outside pc/ and mobile/ (Q2)
- desktop / mobile: lib.rs only (two mod lines, run, entry attribute). Necessary.
- Other: main.rs windows_subsystem (cfg_attr on debug_assertions, not an OS branch); tests/stop_smoke.rs 151 and 173 (test only, listed in gate 4).
- No leftover. OS cfg in production shell code: none.

## Findings

### 1. "mobile" means Android; there is no place for iOS
- Where: mobile/link/mod.rs (mod android, pub(super) use self::android::{front, start}), mobile/link/android.rs, mobile/background.rs (jni_handle, moveTaskToBack), mobile/run.rs.
- Evidence (read): these are gated by cfg(not(test)) only, under cfg(mobile), which includes iOS. Cargo.toml already has an iOS table. The user's direction in S75 README plans android.rs and ios.rs per feature. ADR-0266, TRD rule R4 and CI platform gate 4 allow no target_os in src-tauri production code.
- Inferred: an iOS build does not compile; not tried.
- Cost: the first iOS or per-OS notification file hits a rule that forbids its mod line, and JNI calls sit in general files.
- Change: one mobile/os/ door (android.rs now, ios.rs later) for link start, network words, background; allow target_os on its mod lines only.
- Gain: notifications and iOS have a place before the pattern is copied.
- Size S. Risk low; guard = android gate 1, platform gate 4 updated. Status iii (files new in the mobile branch).
- User decision: yes, a narrow exception to ADR-0266 / ADR-0551 decision 2 (or JNI into the platform crate).

### 2. Ten invokes are defined twice and only their names are checked
- Where: pc/commands/* and mobile/invokes.rs: daemon_start, daemon_status, report_window_canvas, report_ui_metrics, report_window_min_width, webview_painted, window_role, window_frame, tab_drop, show_launch_blocked.
- Evidence (read): drift exists. PC daemon_start answers DaemonInfoDto, the phone's answers (); src/api/daemonControl.ts start() declares Promise<DaemonInfo> for both. The production callers I read ignore the value (connectionCommands.ts types it unknown), so there is no visible bug. DaemonStatusDto is two structs of one name; the TypeScript type is hand-written.
- Cost: a field or argument changed on the PC compiles everywhere and fails only on a phone.
- Change: share the answer types (as WindowFrame and WindowRoleReply already are); DaemonControl.start returns void; one test compares argument names and answer types of the pairs.
- Size S. Risk low; guard = phoneInvokes.test.ts, answers.rs tests. Status iii. User decision: no.

### 3. The link's identity type is PC-shaped and the phone fills it with something else
- Where: daemon_client/link/endpoint.rs Endpoint.daemon: ProcessIdentity; handshake.rs CredentialSlot; dialer.rs connected; connection.rs AttachedSink. Phone: mobile/link/mod.rs StoredPc::current and attached.
- Evidence (read): the phone sets pid 0 and puts its admission number in start_time, then reads it back.
- Cost: shared code that uses this as a process (log, liveness, kill) compiles and is wrong on a phone. Today shared code only carries it.
- Change: an opaque ticket (enum or generic) that the source issues and its sink reads; the PC keeps ProcessIdentity inside.
- Size S to M. Risk: launch admission on Quit (ADR-0445); guard = connection/tests.rs, pc/daemon/start/tests.rs, stop_smoke. Status iii. User decision: no.

### 4. A second window-host adapter that the new seam made unnecessary
- Where: pc/windows/popout.rs TauriWindowHost<'a> and OwnedWindowHost (11 forwarding methods); pc/commands/tab_drop.rs line 67; pc/commands/main_ui.rs line 20.
- Evidence (read): the port is now managed as Arc<dyn WindowHost>, and shared invokes take it as state. Outside the forwarder the borrowed type has one production user, tab_drop. main_ui.rs builds a TauriWindowControl the same way. ports.rs has to warn against default method bodies because the forwarder would swallow them, and record_placement has one.
- Change: one owned type; both invokes take the managed port.
- Gain: about 50 lines and one silent trap gone. A new WindowHost method is written once for the PC.
- Size S. Risk low; guard = popout.rs tests, a tab drag by hand. Status iii. User decision: no.

### 5. The shared connection driver holds both sides' special cases
- Where: daemon_client/connection.rs DriverCmd and Driver; link/route.rs BandView and start_order.
- Evidence (read): six commands only the PC's daemon start or stop sends (StartRefusal, HoldForBootStart, EndBootStartHold, StartBegan, StartFailed, StopReAdded); four only the phone sends (Hidden, InFront, NetworkChanged, Replace). The mobile branch added 371 lines to connection.rs and 150 to route.rs.
- Cost: a change to retry or bands has to be thought through for a start hold that a phone never has and a front/back state that a PC never has.
- Change: move the start status (hold, cause, drive refusal, order) and the ask-again state each into its own pure state type that the driver calls. Not into pc/ or mobile/: order on the actor matters.
- Size M. Risk medium to high (ordering); guard = connection/tests.rs, route.rs tests. Status iii, and chrome-ui edited both files.
- User decision: yes, on timing. TRD section 3 left the start steps in shared code on purpose. Do it with any split of connection.rs, not alone.

### 6. The PC's window events are inline in run() and tested by reading source text
- Where: pc/run.rs run() (366 lines), on_window_event, test the_destroyed_arm_hands_every_label_to_the_block_window_cleanup.
- Evidence (read): the Destroyed arm calls a chain of cleanups (nine calls) in a set order; its test searches the file's text. The survey of 2026-12-27 judged run() fine as start-up order; this is about the event handler only.
- Change: pc/windows/events.rs with one function per arm and a step port, as ui_host.rs does for the UI build.
- Gain: the order of the cleanups is tested by behaviour. Size S to M. Risk: order; guard = that test rewritten first. Status iii. User decision: no.

### 7. A few PC-only leftovers in shared files
- Where: ui_text.rs ui_failed_title, ui_failed_body, launch_blocked_title (users are in pc/windows only; CLAUDE.md puts such texts in pc/ui_text.rs); layout/window_ctl.rs WindowOps, run_action, run_unmodeled_action, show_one_no_steal; launch_block.rs window constants, view_of.
- Evidence: a name count over production sources (script uses.py; by name, so approximate) gives 37 public shared items that only pc/ uses, 1 that only mobile/ uses.
- Change: move the three texts now. Move WindowOps with its functions only when that file is touched. Leave the rest: ADR-0551 decision 5 and TRD section 3 keep multi-window and quit-hold code shared on purpose.
- Size S. Risk low. Status iii. User decision: no.

## Written twice? (Q3)
- Real differences: run phases (the PC loads before the builder, the phone needs an AppHandle for its folder), window hosts, starts, link sources, daemon_start.
- Small copy: tab_drop port assembly, about 20 lines, disappears mostly with finding 4. set_ui_language after connect: one line on each side.

## Seams (Q4)
Few and clear: Shell phases, ConnectParts (5), ShellSurface (3 methods), LinkParts (4), WindowHost, WindowControl, BlockWindowHost, RestoreWindows. HeldQuit is a pair of no-ops on the phone; acceptable.
Missing: per-OS door inside mobile (1), neutral link ticket (3).

## Page side (Q6)
One detector: src/device/phone.ts isPhone(), set by mobile/answers.rs DEVICE_SCRIPT and pinned by a test. Pointer questions are separate (src/device/pointer.ts), by rule.
isPhone() is asked in 14 production files besides phone.ts. That is still readable. No src/pc or src/mobile folder is needed before the phone screens are designed (S75 stage 4).
WindowHost::can_open() and the page's isPhone() both answer "can it open a window"; they agree today.

## After the merge / until the merge (Q5)
- After, in this order: 4, 7 (texts), 2, 3, 6. Finding 1 before notifications or iOS. Finding 5 only with a connection.rs split.
- Do not touch before: daemon_client/, shell.rs, lib.rs, launch_block.rs, layout/apply/, everything in pc/ and mobile/. On master the files now in pc/ still have their old paths, and the shared ones were changed by the branch, so an edit there becomes a conflict.
- Unfinished rather than wrong: registering a phone (provisional), phone screens (stage 4), private key as a plain file (T-325).

## Looked at and fine
cfg use; boundary test; Shell phases and the shared invoke macro; mobile/window.rs; mobile/starts.rs; mobile/link/rule.rs; PC_ONLY_COMMANDS against the daemon's rights table (the page says a test compares them; that test was not opened).

## Not looked at / unverified
mobile/link/{store,endpoint,tests}.rs beyond names; the Kotlin side; daemon phone code; the second half of pc/windows/*; whether an iOS build fails; whether the Android check prints dead-code warnings for shared PC-only items (it could become a cheap gate); behaviour on a device.
