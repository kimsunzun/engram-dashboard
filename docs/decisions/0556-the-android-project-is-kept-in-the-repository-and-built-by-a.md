# ADR-0556: The Android project is kept in the repository and built by a script around the Tauri CLI

- Status: Accepted (2026-12-27, basis: main session's judgment within the user's order of 2026-12-27, reviewed (one model family))
- Related: Amends ADR-0137 (decision 2 the debug identifier on Android) · ADR-0551 · ADR-0544 (what a push runs) · ADR-0543 (recorded cargo builds) · `docs/process/S75-mobile-client/trd-port.md` section 4 · `docs/process/S75-mobile-client/android-spike.md`

## Context

The shell builds for Android (spike, 2026-12-27). `tauri android init` generates a Gradle project that we have to change: keyboard insets, Back, backup, icons, permissions. `tauri android build` compiles everything and then fails on this PC, because its last step makes a symbolic link, which Windows allows with Developer Mode only.

## Decision

1. **`src-tauri/gen/android/` is committed**, without what its own ignore files name.
2. **`scripts/build-android.mjs` runs the Tauri CLI and replaces only the step that needs the link:** when the CLI ends with exactly that message, the script copies the library and the config and runs Gradle's assemble task without the tasks that call the CLI again. Any other failure is a failure.
3. The script puts tracked files under `gen/schemas/` back, so an Android build does not change them.
4. **The debug app has its own identifier by a Gradle suffix (`.dev`),** not by the config overlay of the PC: the package name stands in the Java folders.
5. CI checks that the shell library compiles for Android in the full run; it builds no app.

## Rejected alternatives

- **Generating the project at build time** - our changes would have to be patched in each time. Grounds: code.
- **Our own `cargo build` plus Gradle** - it would repeat eight things the CLI does (page feature, generated Kotlin, plugin projects, proguard rules, version, assets, linkers, config) and follow each of its versions. Grounds: code.
- **Asking for Developer Mode** - a system setting of the user's PC; where it is on, the script's first step is enough. Grounds: weak.
- **An Android check on every push** - a cross build of the whole shell does not fit the push run (ADR-0544). Grounds: code.

## Rationale

- The spike built and started the app this way; measurements in `android-spike.md` section 7.

## Consequences / invariants

- After a Tauri CLI update the message of step 2 and the generated project have to be looked at again.
- Release signing and publishing are not decided here.
