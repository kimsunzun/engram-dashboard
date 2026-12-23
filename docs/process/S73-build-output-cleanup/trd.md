# S73 TRD — Build output cleanup

Status: Implemented 2026-12-24 · v3 · 2026-12-24 · Canonical ADR: written after the review. v1 (every profile, a cap on records) and v2 (recording by running each command a second time) were dropped after review rounds 1 and 2.

Decided by the user, so there is no PRD: the cleaning is started by the repository's own build scripts, not by a Windows schedule (「윈도우 자동 스퀘줄러보다는 engram 빌드나 뭐나 어쨋든 그쪽에서 트리거 되서 동작되게」, 2026-12-21), and it keeps what the last builds can reuse and deletes the rest (「새로 컴파일만 안되게 캐싱된거 보관하고 나머지는 필요없으니 삭제하면 됨」, 2026-12-24). Research with the experiments: `docs/research/cargo-unused-output-cleanup-2026-12-24.md` (R).

## 1. What happens

A cargo command started through `scripts/run-detached.ps1` or the debug launch scripts notes which output folders it used, the ones it found fresh included. Once a day per worktree it then moves every other build folder of `target/debug` out and deletes it.

**Only `target/debug` of a worktree's own default target folder.** That is what grows: 97 GB in one worktree against 0.6 GB in its `release` and 0.8 GB in `wasm`; the largest `release` found is 4.1 GB (measured 2026-12-24). So the Tauri CLI, the release scripts, the plugin build and their hand-overs between steps are not touched at all.

Out: `release`, `release-dist`, `wasm`, any redirected or `--target-dir` folder; CI; shrinking a single build.

## 2. Recording

- **D1. The command runs once, through `scripts/build-output/cargo.mjs`.** `run-detached.ps1` puts it (absolute path, from `$PSScriptRoot`) in place of the word `cargo` when the command's first word is `cargo`, the subcommand is `build`, `test` or `check`, and nothing outside quotes chains or redirects (`&`, `|`, `<`, `>`); the batch file still parses the line once. `build-client-shell.mjs` and the `.bat` launchers call it the same way. It starts cargo with the same arguments and environment plus `--message-format=json-render-diagnostics`, and:
  - passes stderr through untouched; on stdout it takes out only the JSON lines it asked for. **A caller that gave its own JSON format gets every line** (the GUI QA build reads them), and one that gave another format is run as it is, unrecorded.
  - prints the `Executable …` lines that cargo leaves out of `test --no-run` when JSON is on, on stderr as cargo does.
  - ends with cargo's exit code once cargo has ended and what it left in the pipe is read to the end; when a grandchild that inherited the pipe keeps it open, after a short silence, and in any case after a fixed limit. The last lines (`failures:`, `test result:`) are what the qa verdict reads.
  - notes each unit as its message arrives and writes the record at `build-finished` with `success: true` — before any test runs, so a failing test run is recorded too. After that message it takes nothing out any more.
  - `--release` / `-r`, `--profile`, `--target`, `--target-dir`: cargo is started directly, nothing recorded.
- An artifact named without its unit folder (`debug/app.exe`, `debug/examples/x.exe`) is resolved through its hard link when its message arrives — Cargo sends it right after making the link, and the next build of another variant re-points it. One that cannot be resolved → the earlier record stays.
- Not recorded: cargo typed directly, the environment form `cmd /d /c "set …"`, `tauri dev` — D4. `qa-mutate-test.mjs` calls the runner. Where they run the same selection as a recorded command they use the same units.
- **D2. A record** = the unit folders (`target/debug/build/<pkg>/<hash>/`), the time, the rustc version. One per distinct build: working directory, the arguments before `--` without those that do not change what is built (`--message-format`, `--no-run`, `-v`, `-q`, `-j`, `--color`, `--timings`, `--locked`, `--offline`), and the environment that does (`RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS`, `CARGO_BUILD_*`, `CARGO_PROFILE_*`, `TAURI_CONFIG`). A test-name filter counts as "filtered", not by its text: without a target selector it makes cargo build fewer targets, so it must not replace the unfiltered record. The same build replaces its record. Records are files in `target/debug/.engram-build-output/`, written to a temporary name and renamed.
- **D3. A record goes** when it was made by another rustc or its build has not run for 14 days (decision pending: the user named no such limit; it is about builds nobody runs any more, not about files). There is no cap: one full regression runs 28 distinct debug commands.

## 3. Cleaning

- **D4. Kept:** every unit of a record, and every unit compiled since the previous cleaning (`invoked.timestamp`) with what it depends on (R §7), so unrecorded output lives at least a day.
- **D5. Removed:** the other unit folders and the incremental folders none of whose candidate owners is kept (R §1). A folder counts as a unit only if it has the known shape: 16 hex digits with `fingerprint/`, or with nothing but an empty `out/` (what a doctest leaves).
- **D6. Files at the top of `target/debug` are never removed**, nor is anything else unknown. `engram-dashboard-daemon.exe`, `engram.exe` and the test helpers are used there by scripts, tests and running apps that did not build them. They are hard links, so they stay valid when the unit folder goes, and there is one per name.
- **D7. When:** after a recorded command has ended (its own cargo is gone), if the last cleaning is over a day old, a separate process with no inherited handles does it; the caller waits about a second for its start, not for the cleaning. With no cleaning on file the first record only notes the time, so a day of commands is recorded before anything goes. Nothing in CI (`CI` set), nothing off Windows.
- **D8. Never beside a build or a test.** The cleaner leaves, and the next record tries again, when one of Cargo's lock files of `target/debug` is held, or when this worktree's output is in use by a running program: an image under `target/debug/build/`, or a `cargo`, `rustc` or `rustdoc` whose command line names this worktree. It takes the locks first, without waiting, then looks several times over about two seconds — a `cargo test` between two test executables shows neither at one instant — and reads the last cleaning's time under them, and holds them while it plans and renames (R §5). A cargo of another worktree does not count: with several sessions building, "any cargo on the PC" (v3 as reviewed) left the cleaner no quiet moment in the implementation run. Left over: a test run of this worktree whose gaps fall on every look; its next executable would be missing and a repeated run builds it. Its log says why it left and when it last cleaned.
- **D9. Rename, then delete.** Under the locks the folders are renamed into `target/debug/.engram-build-output/trash/<time>/`, the locks are released, and the trash is deleted. A folder that cannot be renamed stays. What is left in `trash/` is deleted at the next cleaning.
- **D10. Every path is built from the listing of `target/debug` and must be a real folder there**; a link or junction met on the way, at any depth, is not followed. `target/debug` itself must be the default one: `<worktree>/target`, no redirect by environment or config.

## 4. Parts

`scripts/build-output/`: `cargo.mjs` (the runner), `record` and `plan` as plain Node modules with injected file access, a thin command line over them, and `clean.ps1`, which holds the locks (Node has no file lock), asks for the plan under them, renames and deletes. Callers: `run-detached.ps1`, `build-client-shell.mjs`, `rebuild-run-debug.bat`, `qa-mutate-test.mjs`.

A failure of recording or cleaning is a line in the tool's own log; it never changes a build's result.

## 5. Test plan

- vitest: the runner over a fake cargo (own JSON kept or taken out, exit codes, much output right before the end, a failing test run, a grandchild holding the pipe, chained commands left alone); the record key (test selectors, working directory, environment, what is dropped), replacement, rustc change, 14 days; the plan over a fake tree (kept, compiled since, incremental with two owners, doctest folder, top-level files, unknown entries, links).
- A real run in a scratch workspace with a script kept in `scripts/build-output/`: two feature sets, clean, the recorded command again → every unit fresh; a build running during the clean; a test executable running during the clean; `__EXIT` with a failing command, `^` and quotes in the arguments.
- In this branch's worktree: `cargo build` and three of the qa table's test lines through `run-detached.ps1`, a forced cleaning, the same lines again: nothing compiled; the top-level executables still there and runnable.

## 6. Risks

- The layout, the fingerprint files and the lock names are Cargo internals. The toolchain is pinned; when the layout is not recognised nothing is removed, and the comment at the pin in `rust-toolchain.toml` says to run the scratch script again when it moves.
- A wrong guess costs a recompilation: only build folders of `target/debug` are ever removed.
- rust-analyzer, if someone uses it with its default folder, loses its check output a day after it was last compiled.

## 7. Implementation units

One unit, with `scripts/README.md`, the qa binding's "Split runs" section and `src/util/launcherWiring.test.ts` (its ADR-0137 pattern must also catch a client-shell build through the runner).

## 8. Review record

PRD+TRD review 2026-12-24 · full · Claude lead PASS on 80686732 (rounds 1–3 FIX) · Codex BLOCK on v1 and v2 (rounds 1 and 2), not called on v3: its remaining items were re-checked by the lead, who counts two fixed and the third — an unrecorded, fully fresh run leaves no trace, so its output can be compiled once more — as a cost, not a must.

