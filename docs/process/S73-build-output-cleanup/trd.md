# S73 TRD — Build output cleanup

Status: v1 · 2026-12-24 · Canonical ADR: written after the review.

Decided by the user, so there is no PRD: the cleaning is started by the repository's own build scripts, not by a Windows schedule (「윈도우 자동 스퀘줄러보다는 engram 빌드나 뭐나 어쨋든 그쪽에서 트리거 되서 동작되게」, 2026-12-21), and it keeps what the last build can reuse and deletes the rest, with no age or size limit (「새로 컴파일만 안되게 캐싱된거 보관하고 나머지는 필요없으니 삭제하면 됨」, 2026-12-24). Research with the experiments: `docs/research/cargo-unused-output-cleanup-2026-12-24.md` (R).

## 1. What happens

A build started through the repository's scripts runs through one wrapper. When it succeeds, the wrapper notes which output folders that build used — also the ones Cargo found fresh — and then deletes every other build output in the same profile folder. The next run of the same command compiles nothing new because of the cleaning. Cargo itself has no such cleaning (rust-lang/cargo#13136, #17889 open).

Out: `cargo` typed directly is not wrapped (Cargo lets no alias replace a built-in command, and has no build hook); CI; `node_modules`; other worktrees' `target/` (each cleans itself on its next build); shrinking a single build (debug info, incremental) — not asked for.

## 2. Parts

- **D1. `scripts/cargo.mjs`** — `node scripts/cargo.mjs <cargo arguments>` stands in for `cargo` for `build`, `test`, `check`, `clippy`. It adds `--message-format=json-render-diagnostics` (kept as the caller gave it when there is one), prints everything but Cargo's own JSON lines unchanged, returns Cargo's exit code, and runs the record and the cleaning only after `build-finished` with `success: true`. A failing test run still built successfully, so it records. A failure of the record or the cleaning is one line on stderr and never changes the exit code.
- **D2. `scripts/build-output/`** — the logic as plain modules with injected file access, tested by vitest like the other script tests: `records` (what a command used), `plan` (what goes), `clean` (locks, rename, delete).
- **D3. Who calls the wrapper:** `scripts/run-detached.ps1` (a command whose first word is `cargo` with one of the four subcommands is run through it — callers and `qa.md` keep writing `cargo …`), `scripts/build-client-shell.mjs`, `scripts/build-release.ps1` for the parts it builds with cargo itself, `scripts/rebuild-run-debug.bat` and the other launchers. The Tauri CLI's own cargo call and `build-plugins.mjs` join only if the JSON option passes through and the record resolves (R §9 leaves it open; the coder measures it). A profile folder without a record is never cleaned.

## 3. What stays

- **D4. A record** = the unit folders (`target/<profile>/build/<pkg>/<hash>/`) one command used, resolved right after the build — an output without a hash in its path (`debug/app.exe`) is resolved through its hard link, and the next build of another variant re-points that link (R §2). Records live in the target folder itself (`<target>/.engram-build-output/`), so they vanish with it.
- **D5. One record per distinct command**, because "the test build" is many commands (`qa.md` tests crate by crate) and keeping only the last would make each delete the others' output. Distinct = subcommand, package / feature / profile / target arguments, and the environment that changes output (`RUSTFLAGS`, `TAURI_CONFIG`); test-name filters, `--test` thread counts and everything after `--` do not count. The same command replaces its record. A record made by another rustc is dropped. The 20 most recently run commands are kept — the qa binding's module table has fewer — so one-off commands do not pile up.
- **D6. Output built directly by `cargo`** since the previous cleaning stays for one cleaning, with what it depends on (`invoked.timestamp`, R §7); after that it goes unless a recorded command uses it. Otherwise an agent's direct build would be thrown away by the next scripted one.
- **D7. Kept = the union of D5 and D6.** Everything else that is recognised as Cargo output of that profile goes: other unit folders, incremental folders none of whose candidate owners is kept (R §1), the old layout's `deps/` · `.fingerprint/` · hashed `build/` folders, top-level files that are hard links into a removed unit. **An unknown file or folder is never touched** (`target/release` holds `data` and `default_library`).

## 4. Not breaking a build or a running app

- **D8. Cargo's own locks.** The cleaner takes the profile folder's lock files without waiting; one held → it leaves, the next build cleans. A build that starts meanwhile waits on Cargo's usual "Blocking waiting for file lock". Both directions were run (R §5).
- **D9. Running executables.** Cargo does not hold the lock while a program runs, so a unit whose folder, or whose hard-linked top-level file, is the image of a running process stays.
- **D10. Rename, then delete.** Under the locks the output is moved to `<target>/.trash-<id>/` (same volume), the locks are released, then the trash is deleted by a detached process so that the first cleaning of tens of GB does not hold up the caller. A leftover trash folder is deleted at the next cleaning.
- **D11. Every path to be removed is checked to be inside the resolved target folder and to be no link or junction that leads out of it**; a link is removed as a link. Anything the cleaner does not recognise — a Cargo version other than the pinned one's layout (`build/<pkg>/<16 hex>/fingerprint`), an unreadable record — means no cleaning, one line said.

## 5. Test plan

- vitest: records (distinct commands, replacement, other rustc, the cap), plan over a fake tree (kept, one-cycle, incremental with two owners, old layout, unknown files, links), argument handling of the wrapper (arguments after `--`, an own `--message-format`, exit codes, output passed through).
- A real run in a scratch workspace: two feature sets, clean, the recorded command again → every unit fresh; a build running during the clean; a locked folder.
- On this repository, in the worktree of this branch only: the app build and `cargo test -p <crate> --no-run` twice each through `run-detached.ps1`; second runs fresh; size before and after; `launcherWiring.test.ts` and the qa binding's fences still hold.

## 6. Risks

- The layout, the fingerprint files and the lock names are Cargo internals. The toolchain is pinned (`rust-toolchain.toml`), D11 stops on anything else, and the comment at the pin says to re-run the scratch test when it moves.
- Two sessions building different commands in one worktree are both recorded; only a command that fell out of the last 20 compiles again.
- A wrong guess costs a recompilation, never source or a result: the cleaner touches only Cargo output under `target/`.

## 7. Implementation units

One unit: D1–D11 with tests, the callers, `scripts/README.md`, `.claude/skill-bindings/qa.md` ("Split runs") and `.gitignore` if needed.

## 8. Reference

None in `docs/reference/`; the head comments of `scripts/cargo.mjs` and `rust-toolchain.toml`.

## 9. Review record

