# Android app — build, start, look inside

The phone app is the shell crate built for Android (ADR-0551); the Gradle project is `src-tauri/gen/android/`, committed with our changes in it (ADR-0556). Commands are for Git Bash at the repository root, on Windows.

## What has to be installed

- Android SDK with `platform-tools` and an `emulator`, NDK `27.2.12479018`, a JDK (Android Studio brings one). `scripts/build-android.mjs` looks in the usual folders; `ANDROID_HOME`, `NDK_HOME` and `JAVA_HOME` win over them.
- The Rust targets: `rustup target add aarch64-linux-android x86_64-linux-android`.
- `npm ci`.

## Build

```bash
node scripts/build-android.mjs                    # debug, arm64 (a phone)
node scripts/build-android.mjs --target x86_64    # debug, for the emulator
node scripts/build-android.mjs --release          # release, arm64, unsigned
```

- The path of the APK is the one line on stdout. A cold build takes several minutes and fills some GB in `target/`; Gradle downloads its parts the first time.
- "symbolic links are off" in the output is normal: Windows allows the last step of the Tauri CLI with Developer Mode only, and the script does that step itself.
- The script refuses `TAURI_CONFIG` and puts the tracked files in `src-tauri/gen/schemas/` back.
- Do not run `tauri android init` over the project: it would write its own files over ours.

Quick look at whether the shell compiles for a phone (what CI checks in the full run):

```bash
NDK=$(cygpath -m "$LOCALAPPDATA/Android/Sdk/ndk/27.2.12479018/toolchains/llvm/prebuilt/windows-x86_64/bin")
export CC_aarch64_linux_android="$NDK/aarch64-linux-android26-clang.cmd" CXX_aarch64_linux_android="$NDK/aarch64-linux-android26-clang++.cmd" AR_aarch64_linux_android="$NDK/llvm-ar.exe"
cargo check -p engram-dashboard --lib --target aarch64-linux-android
git restore src-tauri/gen/schemas/acl-manifests.json   # every cargo call for Android rewrites it
```

## Install and start

```bash
npm run android                               # debug app on the one ready device
ANDROID_SERIAL=emulator-5580 npm run android  # with several connected
```

It builds for the device's ABI. A phone has to have USB debugging on and this PC allowed.

## Look inside

Name the device in every call when more than one is connected.

```bash
D="adb -s emulator-5580"
P=$(sed -n 's/.*"applicationId": "\(.*\)".*/\1/p' src-tauri/gen/android/app/build/outputs/apk/universal/debug/output-metadata.json)
$D logcat -s RustStdoutStderr                      # the shell's log (warnings and up)
$D shell "run-as $P ls logs shell/state"           # the data folder of a debug app: logs, state, settings
$D exec-out screencap -p > shot.png
$D forward tcp:9333 localabstract:webview_devtools_remote_$($D shell pidof $P)
CDP_PORT=9333 node scripts/cdp.mjs eval "window.__engramCmd.run('connection.status')"
```

- The page of a debug app also opens in `chrome://inspect`.
- An app ended before its tabs were on screen for 10 s with no question open counts as a start that failed (`shell/state/unsettled-starts`); after three in a row the next one asks before it restores the tabs (ADR-0557, ADR-0561). Pressing Home first, with the tabs on screen, does not count.
- State and preset drafts are written about 0.7 s after the app left the screen (Android's own delay); an app ended inside that time loses its last change.
- A Rust panic ends the app; its reason is the last line in the log.

## The emulator

`emulator -no-window` can start the engine with a window, which then waits behind a dialog. Start the headless engine itself; it boots in about two minutes. `<avd>` = a virtual device with an x86_64 image, made in Android Studio.

```bash
export ANDROID_HOME=$(cygpath -m "$LOCALAPPDATA/Android/Sdk"); export ANDROID_SDK_ROOT="$ANDROID_HOME" ANDROID_EMULATOR_LAUNCHER_DIR="$ANDROID_HOME/emulator"
E=$(cygpath -u "$ANDROID_HOME/emulator"); PATH="$E/lib64:$E/lib64/qt/lib:$E/lib64/gles_swiftshader:$PATH" \
  "$E/qemu/windows-x86_64/qemu-system-x86_64-headless.exe" -avd <avd> -no-window -no-audio -no-boot-anim -no-snapshot \
  -port 5580 -accel on -gpu swiftshader_indirect -memory 3072 -cores 4
```

- `emulator -accel-check` can say that Hyper-V has to be off. It does not: the Windows hypervisor is used.
- Its WebGL draws one triangle of every two (`-gpu swiftshader_indirect`, seen 2026-12-28 in a page without xterm too), so the terminal shows half letters there. To read it, make `getContext` return null for `webgl` by `cdp.mjs`, then show the terminal's tab: it goes on without WebGL.
- Booted = `adb -s emulator-5580 shell getprop sys.boot_completed` prints 1. Off = `adb -s emulator-5580 emu kill`.

## A PC for the emulator

The emulator reaches the loopback of this PC as `10.0.2.2`. A debug daemon keeps its peer link on this machine when `ENGRAM_DEV_PEER_LOOPBACK=1` is set at its start: bound to 127.0.0.1 and dialing nothing else, no relay, no lookup server, no announcement, whatever its settings say (`link/peer/runtime.rs`; a release build does not read it). Give it a data folder of its own.

1. Start `target/debug/engram-dashboard-daemon.exe` through `scripts/launch-detached.ps1` with `-EnvVars 'ENGRAM_DATA_DIR=<folder>','ENGRAM_DEV_PEER_LOOPBACK=1'`.
2. As the PC's app, on that daemon: `peer.setNetwork {"direct": true, "port": "47199"}`, then `phone.setAccess {"enabled": true}`. For the scene "phone access is off" also `peer.setNetwork {"enabled": true}`: with both switches off the endpoint goes down, and the phone says "Could not connect" instead. Look that the port is bound on 127.0.0.1 only: `Get-NetUDPEndpoint -OwningProcess <pid>`.
3. On the phone: [Add PC], or Settings › PC connection, with the PC's ID and the address `10.0.2.2:47199`. By command: `node scripts/cdp.mjs eval "window.__engramCmd.run('phoneLink.setPc', { id: '<PC ID>', name: 'pc', address: '10.0.2.2:47199' })"`, `phoneLink.status`, `connection.status`.
4. In the PC's app: Settings › PC connection, [Add] beside the phone's ID. By command, as the PC's app: `phone.add {"id": "<phone ID>", "name": "emulator"}`. An agent, so `engram.exe` too, is refused here (ADR-0553).

Adding a PC turns Local network on in the app, and the emulator hands multicast on to the PC's network. Where that must not happen, close the way inside the emulator at every fresh boot, before the app starts (`adb root`, then an `iptables` rule on `OUTPUT` that lets only `10.0.2.0/24` through).

## What is not here

Signing for release and publishing are not decided.
