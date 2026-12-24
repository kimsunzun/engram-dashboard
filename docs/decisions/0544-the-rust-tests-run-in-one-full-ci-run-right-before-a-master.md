# ADR-0544: The Rust tests run in one full CI run right before a master merge, split over four jobs; an ordinary push runs only the gates and the frontend

- Status: Accepted (2026-12-24, basis: user decision in conversation + local measurement; CI times to be confirmed by the first runs)
- Related: Amends ADR-0131 (decision 2, every push runs the Rust tests) · Amends ADR-0340 (the full regression runs locally before a commit) · ADR-0232 (docs-only pushes start no CI) · ADR-0174 (the shell package's test targets) · ADR-0012 (a crate stands with its own features) · ADR-0439 (the plugin host) · `docs/process/S71-ci-speed/` · `docs/research/ci-speed-conventions-2026-12-24.md` · `.github/workflows/ci.yml` · `docs/handbook/branch-commit.md` (integration)

## Context
Every push to any branch ran all CI jobs. When the agent harness plugins landed (2026-12-22) the one Rust job grew from 20–35 to 58–86 minutes, for a one-line change too, and two runs were cut at the 60 minute limit with no test failed. The qa binding also ran the same regression locally before a commit. The user: 「내말은 뭐 할때마다 매번 저렇게 30분을 걸려야된다는거야? 작은 코드 하나하나 올릴때마다?」.

## Decision
1. **An ordinary branch push runs only `gates` and `frontend`** (about five minutes). [User]
2. **The full suite runs once right before a merge into master**, started by hand on the branch (`gh workflow run ci.yml --ref <branch>`), and only a pass is merged. The job `full suite` is its verdict: it fails unless every job of the full run succeeded. [User; the job is Claude's]
3. **What is merged is what was tested**: the branch contains master when the full run starts; if master moved since, merge it and run again, unless it moved only in paths CI ignores (ADR-0232). [Claude]
4. **A push to master, a `v*` tag and a pull request also run the full suite.** Nobody waits for the master run; it is the only one that saves the Rust caches, because a branch can restore only its own and master's. [Claude]
5. **Before a push, the Rust tests of the changed crates run locally, and the crates that depend on them are compiled with their tests (`cargo check --tests`)**; a script picks both from the changed files. The same rule replaces the local full regression in qa. [User: the changed part, chosen by rule; the script and the compile check are Claude's]
6. **The Rust tests are split over four jobs, and each crate is tested once, alone, with its own features.** The `cargo test --workspace` run goes: its tests are the same ones. A script compares the crates and test targets the jobs name with `cargo metadata` and fails on one that no job runs. [Claude, on measurement]
7. **Build settings.** The wasm compiler and hash / compression crates are optimized in the dev profile (`Cargo.toml`); the Rust jobs build with line tables only. [Claude, on measurement]

## Rejected alternatives
- **Full run nightly instead of before the merge** — a broken master would reach the other worktrees, which merge it several times a day, before anyone knows, and a failure would point at several merges. The user chose the run before the merge after hearing both. Grounds: repository history (three merges on 2026-12-22).
- **GitHub merge queue, or a label on a pull request** — both need pull requests; this repository merges locally without them. Grounds: GitHub docs (research report §1).
- **Keep the workspace run beside the per-crate runs** — what only it protects is tests with every crate's features merged; the release builds the daemon, the CLI and the tray launcher one package at a time, so that is not a shipped shape. Its other two duties move: the shell crate is tested with cargo's default target selection, and an unlisted crate fails the script of decision 6. Grounds: measurement (every test of the per-crate steps also ran in the workspace step).
- **`cargo check --tests` per crate instead of running its tests** — it misses a difference that shows only at run time: a feature of `serde_json` that only the merged build turns on made a float test pass there and fail alone. Grounds: measurement.
- **No debug info at all in CI** — 13–20 % faster still, but backtraces lose line numbers and name wrong functions. Grounds: measurement.
- **rust-lld** — works with the shell's manifest link arguments, but saves about 3 % of a cold build. Grounds: measurement.

## Rationale
- Measured on one machine pinned to four CPUs (`docs/process/S71-ci-speed/measurements.md`): a cold load of the built-in plugin module 21.9 s → 2.2–3.9 s with the wasm crates optimized; `plugin-host` `builtin.rs` 336 s → 33–40 s; a cold workspace test build 921 s → 663 s and the target folder 30.6 → 12.5 GB with line tables only.
- cargo, wasmtime and bevy run a subset on a pull request and everything in the merge queue; ruff and tauri save caches only from the default branch; zed optimizes wasmtime and cranelift in its dev profile (research report §1–3).

## Consequences / invariants
- **A green push run is not a merge ticket.** Skipped jobs leave a run's conclusion at `success`; read the `full suite` job of the exact SHA.
- A test that breaks in a crate that was only compiled locally shows in the full run, not before.
- A job added to the full run goes into `needs` of `full suite` and of `release-build`.
- A new crate or test target must be named by a job; the script fails until it is.
- The first clean local build takes longer (about 140 s in the measurement) for the optimized crates.
