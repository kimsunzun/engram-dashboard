# S73 TRD — Build output cleanup

Status: v2 · 2026-12-24 · Canonical ADR: written after the review. v1 (every profile, a wrapper around cargo, a cap on records) was dropped after review round 1.

Decided by the user, so there is no PRD: the cleaning is started by the repository's own build scripts, not by a Windows schedule (「윈도우 자동 스퀘줄러보다는 engram 빌드나 뭐나 어쨋든 그쪽에서 트리거 되서 동작되게」, 2026-12-21), and it keeps what the last builds can reuse and deletes the rest (「새로 컴파일만 안되게 캐싱된거 보관하고 나머지는 필요없으니 삭제하면 됨」, 2026-12-24). Research with the experiments: `docs/research/cargo-unused-output-cleanup-2026-12-24.md` (R).

## 1. What happens

After a successful cargo command started through `scripts/run-detached.ps1` or the debug launch scripts, a small tool notes which output folders that command uses. Once a day per worktree it then moves every other build folder of `target/debug` out and deletes it.

**Only `target/debug` of a worktree's own default target folder.** That is what grows: 97 GB in one worktree against 0.6 GB in its `release` and 0.8 GB in `wasm`; the largest `release` found is 4.1 GB (measured 2026-12-24). So the Tauri CLI, the release scripts, the plugin build and their hand-overs between steps are not touched at all.

Out: `release`, `release-dist`, `wasm`, any redirected or `--target-dir` folder; CI; shrinking a single build.

## 2. Recording

- **D1. The original command stays as it is.** Its text, output, quoting and exit code do not change. After it ended with 0, the tool runs the same command again with `--message-format=json` (and `--no-run` for `test`): everything is fresh, so it compiles nothing and lists every unit in a second or two (R §2: fresh units are listed). `run-detached.ps1` does this when the command's first word is `cargo` and the subcommand is `build`, `test`, `check` or `clippy`, between the command and the `__EXIT` line; the tool's output goes to its own log in the record folder, and `__EXIT` keeps the command's own exit code. `build-client-shell.mjs` and the `.bat` launchers call it after their cargo step; the client script's stdout stays one line.
- A failed command is not recorded; an earlier record of it stays. Commands started another way (`cmd /d /c "set …"`, `qa-mutate-test.mjs`, `tauri dev`, cargo typed directly) are not recorded — D4.
- **D2. A record** = the unit folders (`target/debug/build/<pkg>/<hash>/`), the time, the rustc version. One per distinct command: working directory, every argument before `--` (target selectors such as `--test <name>` included), `RUSTFLAGS`, `TAURI_CONFIG`. The same command replaces its record. Records are files in `target/debug/.engram-build-output/`, written to a temporary name and renamed.
- **D3. A record goes** when it was made by another rustc or its command has not run for 14 days. There is no cap on the number: one full regression runs 28 distinct debug commands, and dropping any of them would make the next regression compile again. The 14 days are about commands nobody runs any more, not about files.

## 3. Cleaning

- **D4. Kept:** every unit of a record; every unit compiled since the previous cleaning (`invoked.timestamp`), with what it depends on (R §7) — so output of a command that was not recorded lives at least a day; on the first cleaning, everything compiled in the last day.
- **D5. Removed:** the other unit folders, incremental folders none of whose candidate owners is kept (R §1), and the old layout's `deps/` and `.fingerprint/`. A folder counts as a unit only if it has the known shape: 16 hex digits with `fingerprint/`, or with nothing but an empty `out/` (what a doctest leaves).
- **D6. Files at the top of `target/debug` are never removed.** `engram-dashboard-daemon.exe`, `engram.exe` and the test helpers are used there by scripts, tests and running apps that did not build them. They are hard links, so they stay valid when the unit folder goes; there is one per name, so they do not pile up. Anything else unknown is not touched either.
- **D7. When:** after a record, if the last cleaning of this worktree is over a day old, a detached process with no inherited handles does it, so the caller and its `__EXIT` do not wait. Nothing in CI (`CI` set) and nothing off Windows.
- **D8. Not under a build or a test:** the cleaner takes Cargo's lock files of `target/debug` without waiting and holds them while it plans and renames (R §5); one held → it leaves and the next record tries again. It also leaves when a running process has its image under `target/debug/build/` (test executables run from there, and Cargo does not hold the lock meanwhile). Left over: the milliseconds between two test executables of an unrecorded, older-than-a-day command; the test run then fails on a missing file and passes when repeated.
- **D9. Rename, then delete.** Under the locks the folders are renamed into `target/debug/.engram-build-output/trash/<time>/`, the locks are released, and the trash is deleted. A folder that cannot be renamed stays. What is left in `trash/` is deleted at the next cleaning.
- **D10. Every path is built from the listing of `target/debug` and must be a real folder there**; a link or junction met on the way, at any depth, is not followed. `target/debug` itself must be the default one: `<worktree>/target`, no redirect by environment or config.

## 4. Parts

`scripts/build-output/`: `record` and `plan` as plain Node modules with injected file access, a thin command line over them, and `clean.ps1`, which holds the locks (Node has no file lock), asks for the plan under them, renames and deletes. Callers: `run-detached.ps1`, `build-client-shell.mjs`, `rebuild-run-debug.bat`.

A failure of recording or cleaning is a line in the tool's own log; it never changes a build's result.

## 5. Test plan

- vitest: the record key (test selectors, working directory, environment, arguments after `--`), replacement, rustc change, 14 days; the plan over a fake tree (kept, compiled since, incremental with two owners, doctest folder, old layout, top-level files, unknown entries, links).
- A real run in a scratch workspace with a script kept in `scripts/build-output/`: two feature sets, clean, the recorded command again → every unit fresh; a build running during the clean; a test executable running during the clean; `__EXIT` with a failing command, `^` and quotes in the arguments.
- In this branch's worktree: `cargo build` and three of the qa table's test lines through `run-detached.ps1`, a forced cleaning, the same lines again: nothing compiled; the top-level executables still there and runnable.

## 6. Risks

- The layout, the fingerprint files and the lock names are Cargo internals. The toolchain is pinned; when the layout is not recognised nothing is removed, and the comment at the pin in `rust-toolchain.toml` says to run the scratch script again when it moves.
- A wrong guess costs a recompilation: only build folders of `target/debug` are ever removed.
- rust-analyzer, if someone uses it with its default folder, loses its check output a day after it was last compiled.

## 7. Implementation units

One unit, with `scripts/README.md` and the qa binding's "Split runs" section.

## 8. Review record

