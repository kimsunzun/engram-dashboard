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

### Which tests

| Script | What it does |
|---|---|
| `node scripts/affected-tests.mjs [--base <ref>]` | Prints the tests of the whole crates a change touches and of their dependents, for a wider local run the user asks for; the normal flow does not use it (ADR-0605). It runs nothing; the commands come from the qa binding |
| `node scripts/ci-test-targets.mjs` | Fails when the CI jobs do not name every crate and test target once, or in a call that might not count (a step of the `gates` job, ADR-0544) |

### Picture pages in `docs/human/`

`node scripts/human-docs-stale.mjs` — lists the pages whose sources changed after they were drawn. It changes nothing; a page is redrawn when the user asks (ADR-0545).

### Merging into master

`node scripts/integrate.mjs start` · `status` · `merge` — starts the full CI run of a branch and merges the commit it passed for, without a checkout. When to use which: [`docs/workflow/branch-commit.md`](../docs/workflow/branch-commit.md) "Integration".

## The Android app

`node scripts/build-android.mjs` builds it, `npm run android` also installs and starts it. What has to be installed, the emulator and the log: [`docs/workflow/android.md`](../docs/workflow/android.md).

## Cleaning of `target/debug`

Cargo never removes output that no build uses any more. So the scripts run `cargo build`, `test` and `check` through [`build-output/cargo.mjs`](build-output/cargo.mjs) — same lines, same exit code, only the order between stdout and stderr lines can differ — which notes the folders each build used. Once a day per worktree, after such a command, a hidden background process deletes the other build folders of that worktree's own `target/debug` (ADR-0543).

| Question | Answer |
|---|---|
| What stays? | Everything the recorded builds of the last 14 days used, and everything compiled since the last cleaning. When the rustc version changes, the records of the old one go |
| What is never touched? | The files at the top of `target/debug`, `release`, `wasm`, any other output folder. A `target` that is a link to another folder is not cleaned |
| When does it leave without cleaning? | When it sees a build or a test run of the same worktree: a held Cargo lock, or a running program in five looks over two seconds. The next recorded command tries again. Other worktrees do not matter |
| What can it miss? | A test run that is between two test executables at every look. Its next executable is then missing, and running the command again builds it |
| Where is what it did, or why it left? | `target/debug/.engram-build-output/log.txt` |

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
