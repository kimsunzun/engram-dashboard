# Android build spike of the shell (S75, 2026-12-27)

Throwaway code in a separate worktree at commit ec1270d2, deleted afterwards; this report is what stays. Line numbers are of that commit. Emulator: API 35, x86_64. Feeds `trd-structure.md` and the TRD of stage 2.

## 1. Verdict
**Yes, one shell crate builds for both.** 14 source files (2 in the platform crate, 12 in the shell) needed small cfg edits, plus one stub file; no crate had to be
replaced, no Cargo.toml change. The real React page runs on the emulator (API 35, x86_64) with no Rust panic: tabs, slot menu,
layout saving, session restore, file log, rotation and Home/return work.
**Compiling is the easy half.** What breaks the app at run time is the one-window rule and the exit policy, neither of which the
compiler reports. Only the Android side was built after the edits; the PC build was not re-run.


## 2. Blockers

### 2a. Does not compile (26 errors in total: 2 in platform, 24 in the shell)
| # | File:line | Item | Shared caller? | On a phone |
|---|---|---|---|---|
| 1 | platform `fs/opened.rs:398-402` | `libc::__error` is Apple only; Android needs `__errno` | yes | real fix, one arm |
| 2 | platform `tray.rs:17` | `icon_click()` has no arm for android (on purpose, ADR-0541) | `ui_text.rs` and `tray/` | move the callers to pc/; do not invent an answer |
| 3 | `tray/mod.rs:20-21` | `tauri::menu`, `tauri::tray` do not exist | see 2c | none |
| 4 | `tray/actions.rs:289` | `tray_by_id` | see 2c | none |
| 5 | `lib.rs:208` | single-instance plugin is an empty crate on mobile | lib.rs only | none (activity is `singleTask`) |
| 6 | `lib.rs:234`, `sign_in/mod.rs:26,59,83` | autostart plugin is an empty crate on mobile | `commands/autostart.rs`, tray | none |
| 7 | `commands/window_ctl.rs:381,385,389,413` | minimize / maximize / unmaximize / unminimize | behind `WindowOps` | phone `WindowControl` |
| 8 | `state/placement.rs:554,565,727` | maximize / unmaximize | **yes**: boot, restore, first paint | split out placement |
| 9 | `ui_windows.rs:135`, `commands/launch_block.rs:272` | unminimize | show path | pc/ |
| 10 | `webview_env.rs:191,196` | builder `decorations`, `shadow` | **yes**: every window build | keep theme/script part shared, caption part pc/ (S79 file) |
| 11 | `commands/popout.rs:381`, `launch_block.rs:184-190` | builder `focused`, `decorations`, `maximizable`, `minimizable`, `parent` | window host | pc/ |
| 12 | `commands/local_os.rs:507-508` | dialog `set_parent`, `pick_folder` | invoke `os_pick_folder` | no local folder; needs a daemon-side picker or a refusal |

Suspects that were fine: `tray-icon` / `image-ico` features (tray-icon, muda, rfd are not in the Android graph), tokio `signal`,
`build.rs`, message boxes of tauri-plugin-dialog, opener, the rest of the platform crate, `transport` ws.
`#[cfg_attr(mobile, tauri::mobile_entry_point)]` and the cdylib crate type were already there.

### 2b. Compiles, but breaks or makes no sense at run time
| # | Where | What happened | What a phone needs |
|---|---|---|---|
| A | `commands/spare.rs:215` | **Spare window took over the screen.** A second webview replaces the first in the single activity; `main` stays alive but is covered | never build a spare; `claim_spare` = None |
| B | `layout/apply.rs:1224` `open_settings` | **"Open settings" opens a pop-out window** and covers main. Closing it leaves a dead page on screen; only killing the app helps | shared code must be able to put settings in a tab of main when the host has one window |
| C | same rule for pop out, `create_window`, launch-block, tab drop outside, saved pop-outs at restore | settings case seen; the others go through the same builder (inferred, not run) | `WindowHost::open*` refuses, and the UI hides the items |
| D | `lib.rs` `on_exit_request` | **Back key: blank app.** Back destroys the activity, the shell prevents the exit ("app keeps running"), reopening shows a white page for good | do not prevent on a phone (tested: reopen works) |
| E | same, with exit allowed | the process ends with SIGABRT (`exit()` races Android render threads); state was saved first | better: Back sends the app to the background (`moveTaskToBack` in MainActivity) - not tested |
| F | `state/boot.rs`, `boot_plugin.rs` | Android kills apps without an exit event, so a killed app asks **"Restore previous session?"** at the next start | restore silently; save on pause |
| G | `discovery/layout.rs:30` | data folder = next to the exe = `/system/bin/.engram-dev`, read-only. No panic: settings, state, lock silently unsaved, log fell back to cache | a data root given by the platform side, see 3 |
| H | `daemon_client/start.rs` `LocalEnsure`, `lib.rs` launch plan | looks for a daemon exe at launch and on **Reconnect**; the user reads "daemon exe not found: none of the 3 daemon exe candidates exist" | attach-only at launch, phone `DaemonEnsure` with its own text |
| I | `daemon_client/link/endpoint.rs` | looks for `daemon.json` every 0.5-10 s for ever | phone `EndpointSource`. Its `Endpoint` carries `ws://host:port` and a pid/start time, which an iroh peer does not have |
| J | `chrome/` min width, `Window::is_visible` / `is_focused` | warnings only: "failed to widen", "ignored on Android" | not compiled |
| K | `first_paint.rs` | the 1.5 s deadline always fired; harmless | show directly |
| L | `tray/` observer + op watch threads | with the tray stubbed they still poll every 3 s | not started |

### 2c. Shared code that calls PC-only modules (this decides the cut)
- `tray::post_render` from `ui_host`, `ui_windows`, `state/boot_plugin`, `commands/settings`; `tray::TauriTrayText` from `commands/settings`;
  `tray::notices` from `ui_windows`; `tray::core` types from `ui_text.rs` (S79 file).
- `chrome::mark_opening / lift_min / push_title` from `state/placement`, `commands/popout`, `commands/layout`.
- `spare::*` from `first_paint` (even `elapsed_ms`), `ui_host`, `ui_windows`, `commands/popout`, `commands/layout`.
- `launch_block::*` from `layout/commands.rs`, `commands/agent.rs`, `commands/library_view.rs`, `commands/preset_drafts.rs`, `lib.rs` LayoutAgentNames.
- `discovery::DataLayout` from `lib.rs`, `state/boot_plugin`, `webview_env`: the folder layout is shared, only finding the root is PC.

## 3. Advice for the stage 1 cut
1. Take `DataLayout` out of `discovery`; pass the root into `run()`. Settings and keybindings load **before** `tauri::Builder`, so Tauri's
   path API (needs an app handle) is too late. The spike read the package name from `/proc/self/cmdline`; a real one should
   get `filesDir` from Kotlin/JNI or load the settings inside `setup`.
2. Replace direct `tray::` / `chrome::` calls in shared code with one "shell state changed" hook the PC side subscribes to.
3. Split `lib.rs::run()` into shared assembly + platform parts: plugins, exit policy, window events, tray/sign-in/observer start,
   launch-daemon plan. Exit policy and "start the daemon" are the two easy ones to miss.
4. `WindowHost` is the right seam but must also answer "can you open another window?"; `open_settings` branches on it.
5. `state/placement.rs` mixes building main (shared) with bounds / monitors / maximize (PC). Same split in `webview_env.rs`.
6. `generate_handler!` is one list; commands of PC-only modules need `#[cfg]` on their entries (the snap-overlay entry already does this).
7. Once pc/ is cfg'd out, expect dead-code warnings on Android: this spike had 59, mostly tray and quit text.

## 4. What works, start to end (Git Bash, from the worktree root)
Environment: ANDROID_HOME, NDK_HOME (27.2.12479018), JAVA_HOME (Android Studio jbr, 17.0.11), CC/CXX/AR and
CARGO_TARGET_*_LINKER per target (`<triple>24-clang.cmd`, `llvm-ar`). cargo-ndk is not installed and not needed; the tauri CLI sets its own.
1. `npm ci`
2. `cargo check -p engram-dashboard --target x86_64-linux-android` (quick loop, needs that environment)
3. `npx tauri android init --ci --skip-targets-install`
4. `a script`, which does:
   - `npx tauri android build --debug --apk --target x86_64 --ci` -> builds everything, then **fails at the symlink step**
     ("Creation symbolic link is not allowed"): Windows Developer Mode is off;
   - copy the `.so` into `app/src/main/jniLibs/x86_64/` and `tauri.conf.json` into `app/src/main/assets/`;
   - `./gradlew assembleX86_64Debug -x rustBuildX86_64Debug -PabiList=x86_64 -ParchList=x86_64 -PtargetList=x86_64`.
   With Developer Mode on, the first command alone should do (not tested; a system setting, so the user's choice).
5. Emulator: `emulator -accel-check` says Hyper-V must be disabled. That is wrong here: WHPX works.
   `emulator -no-window` started the GUI engine, which sat idle behind a dialog. Starting
   `emulator/qemu/windows-x86_64/qemu-system-x86_64-headless.exe` directly boots in about 2 min:
   `-avd s75_api35 -no-window -no-audio -no-boot-anim -no-snapshot -port 5580 -accel on -gpu swiftshader_indirect -memory 3072 -cores 4`,
   with `emulator/lib64`, `lib64/qt/lib`, `lib64/gles_swiftshader` on PATH and ANDROID_EMULATOR_LAUNCHER_DIR = the emulator folder.
6. `adb -s emulator-5580 install -r <apk>`; `am start -n com.engram.dashboard/.MainActivity`; Rust stdout = logcat tag `RustStdoutStderr`.
   DevTools: forward `localabstract:webview_devtools_remote_<pid>`; this can carry the LLM/QA path on a phone.

## 5. What `tauri android init` generates (`src-tauri/gen/android/`)
- compileSdk 36, targetSdk 36, **minSdk 24**, AGP 8.11.0, Kotlin 1.9.25, Gradle 8.14.3, versionCode 4000 from version 0.4.0.
- Workspace member + root `target/` just works. The lib name comes from `[lib] name` (`libengram_dashboard_lib.so`).
- **Commit:** build.gradle.kts (root, app, buildSrc), settings.gradle, gradle.properties, gradlew*, gradle/wrapper/*, buildSrc/**/*.kt,
  AndroidManifest.xml, MainActivity.kt, res/**, proguard-rules.pro, the .gitignore files, .editorconfig.
- **Ignored by its own .gitignore:** java/**/generated, jniLibs/**/*.so, assets/tauri.conf.json, tauri.build.gradle.kts,
  tauri.properties, proguard-tauri.pro, tauri.settings.gradle, build/, .gradle, local.properties, key files.
- Also new: `gen/schemas/android-schema.json`, `mobile-schema.json` (their desktop siblings are tracked).
- **Edit after init:** `kotlin.incremental=false` in gradle.properties (cargo registry on C:, project on I: -> "different roots"
  stack traces and a slow fallback; the build still passes); icons are Tauri's default, not `src-tauri/icons/android`.
- **Dev overlay does not work:** `--config src-tauri/tauri.dev.conf.json` stops at once: package folder `com/engram/dashboard/dev`
  does not exist, because the identifier is baked into the Java folders. `scripts/tauri-cli.mjs` also skips the overlay for
  `android dev`. Likely way: `applicationIdSuffix = ".dev"` on the Gradle debug type (not tested).

## 6. iroh
- `cargo check -p engram-dashboard-transport --features iroh,ws` passes for x86_64 and aarch64 Android, no code changes, no warnings
  from the code. Compile only; no connection was tried.
- DNS: iroh reads Android's DNS through JNI and needs `iroh::dns::install_android_jni_context` **before** the endpoint is made. Without
  it, it catches a panic and uses fallback name servers. The shell's own panic hook (ADR-0292) ends the process on panics outside
  marked sites, so this must be installed or it may kill the app (from reading the sources, not run).
- TLS: relay roots are embedded (webpki-roots) by default, so nothing is needed.
- Network changes (wifi to mobile data) are invisible to native code on Android: Kotlin must report them (`Endpoint::network_change`).
- mDNS (LAN lookup) normally needs a multicast lock and permission on Android (general knowledge, not tested).

## 7. Measurements (the PC was at or near 100 % CPU from other sessions; treat times as upper bounds)
| What | Value |
|---|---|
| `cargo check` until the first full pass | 2m37 + 4m11 + 3m46 over three runs |
| First debug APK | 8m35 CLI (vite 1m55, cargo 5m09, check output already present) + 11m31 Gradle with downloads |
| Rebuild after a shell edit, no frontend | cargo 1m32 to 5m45 + Gradle 49 s to 1m57 |
| Release arm64 | cargo 11m41 (LTO) + Gradle 1m51 |
| Debug APK x86_64 | 332 MB (unstripped .so 325 MB) |
| **Release APK arm64, unsigned** | **16.8 MB** (.so 14.2 MB); built, not run |
| Cold start, debug, emulator | 2.5 to 8.5 s to first frame |
| `target/` after all this | 7.7 GB |

## 8. Surprises
1. The first launch looked fine but was the wrong page: only the window label in the log (`slot-popup-...`) gave the spare away.
2. Settings, a feature the phone keeps, is a separate window today.
3. **The tab strip is out of reach.** The page draws under the status bar (128 px); taps on tabs, +, gear never arrive. It needs
   safe-area insets, and the minimize / maximize / hide buttons must go. Settings is also cut off under the notice band.
4. Long press already opens the slot menu, so splitting by touch works without new code.
5. A wrong data folder is silent: the app runs normally and saves nothing.
6. File locking, atomic state writes and the log file work unchanged on Android.
7. One real tap on "Restore session" did not close the dialog; a scripted click did. Cause not found.

## 9. Not tested

A real phone, the keyboard, terminal and chat with a daemon, the light theme, long background time, starting the release APK.
