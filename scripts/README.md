# scripts

Scripts that launch the app, builds, and tests (Windows).

Do not launch the app directly from the command shell — if it is launched from the shell, that call is tied to the app's lifetime and the app's output keeps flowing back up into the shell. The launcher starts the app outside the process tree through WMI (`Win32_Process.Create`) and sends the output to files only, so you only need to read the lines you need from the log.

## Launchers

| Launcher | What it does |
|---|---|
| `scripts\run-debug.bat` | Builds the client only + checks the dev server + runs |
| `scripts\rebuild-run-debug.bat` | Rebuilds the daemon and CLI too (after a backend change) + runs |
| `scripts\rebuild-run-debug-log.bat` | Same as above, but runs the app and daemon with `debug` logging |
| `scripts\run-release.bat` | Runs the already-built release |
| `scripts\rebuild-run-release.bat` | Builds the release fresh + runs |

## Builds and tests

Builds and tests are run the same way, outside the process tree through [`run-detached.ps1`](run-detached.ps1), and their output is received only as files — so that you read only the lines you need instead of the whole build log. Usage is in that script's header, and which command runs at which intensity is set by the qa binding ([`.claude/skill-bindings/qa.md`](../.claude/skill-bindings/qa.md)).

## Cleaning of `target/debug`

Cargo never removes output that no build uses any more. So the scripts run `cargo build`, `test` and `check` through [`build-output/cargo.mjs`](build-output/cargo.mjs) — same output, same exit code — which notes the folders each build used. Once a day per worktree, after such a command, a hidden background process deletes the other build folders of that worktree's own `target/debug` (ADR-0543).

| What | Where |
|---|---|
| Kept | Everything the recorded builds of the last 14 days used, and everything compiled since the last cleaning |
| Never touched | The files at the top of `target/debug`, `release`, `wasm`, any other output folder |
| When it does not run | Beside any `cargo.exe` or `rustdoc.exe` on the PC, or beside a program started from a build folder — the next recorded command tries again |
| What it did, and why it left | `target/debug/.engram-build-output/log.txt` |

- A cargo command typed by hand is not recorded: its output stays at least a day and is then compiled again when needed.
- A new script that builds into `target/debug` calls `build-output/cargo.mjs` instead of `cargo`.
- When `rust-toolchain.toml` moves, run `node scripts/build-output/scratch-check.mjs <new or empty folder>` — the cleaning reads Cargo's internal folder layout. The check works in that folder only.

## Third-party license notices

| Script | What it does |
|---|---|
| `node scripts/gen-third-party-licenses.mjs <output file> <runtime bundle folder>` | Generates the `THIRD_PARTY_LICENSES.txt` that goes into the release zip. The second argument is the runtime-bundle builder's output (what the release ships as `runtime/`), whose Node.js and adapter npm packages the notice covers. Settings are in [`licenses/`](licenses/) |

You will rarely need to run it by hand — `build-release.ps1` runs it before the long build on every release build and writes it into the cargo output directory, and CI runs the same generator on every push and only looks at failures. So **a local release build also needs cargo-about** — the required tool, version, and install command are in the script header. When the notice fails, it is usually the settings in [`licenses/`](licenses/) that need fixing, and the failure message says what to fix.

## Other files

The remaining `*.mjs` and `*.ps1` files are helper scripts that the launchers and builds call, plus development tools. Their purposes are in each file's header.
