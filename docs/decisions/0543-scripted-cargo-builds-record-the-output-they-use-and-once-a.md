# ADR-0543: Scripted cargo builds record the output they use, and once a day the rest of target/debug goes

- Status: Accepted (2026-12-24, basis: user 2026-12-21 (「윈도우 자동 스퀘줄러보다는 engram 빌드나 뭐나 어쨋든 그쪽에서 트리거 되서 동작되게 하는게 좋아보이는데?」) and 2026-12-24 (「새로 컴파일만 안되게 캐싱된거(폴더단위인가?) 보관하고 나머지는 필요없으니 삭제하면 됨.」) + S73 TRD review 2026-12-24)
- Related: ADR-0137 (the client shell is built through one script) · `docs/process/S73-build-output-cleanup/trd.md` · `scripts/build-output/`

## Context
Cargo never removes output a later build no longer uses, and has neither a build hook nor a size limit for `target/` (rust-lang/cargo#13136 and #17889 are open). One worktree's `target/debug` reached 97–120 GB in about ten days, five worktrees about 475 GB; the other profiles stay under 5 GB.

## Decision
1. Cargo commands started through the repository's scripts run through one runner that notes the unit folders each used, fresh ones included, from Cargo's own JSON messages.
2. Once a day per worktree, after such a command, a detached cleaner removes from `target/debug` every unit folder that no recorded build uses and that was not compiled since the last cleaning, and the incremental folders belonging to them.
3. It leaves when this worktree's output is in use — a Cargo lock held, a program running out of a unit folder, a cargo, rustc or rustdoc naming the worktree, looked for several times — holds Cargo's locks while it moves folders out, and touches neither the files at the top of `target/debug` nor any other profile.
4. A record goes when the toolchain changes or its build has not run for 14 days — decision pending: the user named no such limit.

## Rejected alternatives
- A Windows scheduled task. Rejected directly by the user.
- A size or age limit on the output (Zed wipes above a size) — it also deletes what the next build would reuse. Rejected directly by the user.
- cargo-sweep — unmaintained, finds nothing in Cargo 1.100's layout and relies on access times this PC does not keep. Grounds: measured.
- One target folder for all worktrees — parallel builds wait for each other's lock. Grounds: code.
- Running each command a second time to list its output — waits for other builds, re-links files another build just made, compiles edits made meanwhile. Grounds: code (review).
- Cleaning every profile — the Tauri CLI, release and plugin scripts hand files over between steps, for less than 5 GB. Grounds: measured.

## Rationale
- Experiments in `docs/research/cargo-unused-output-cleanup-2026-12-24.md`: after removing 78 leftovers the recorded app, test and release builds compiled nothing.

## Consequences / invariants
- The unit layout, fingerprint files and lock names are Cargo internals: when `rust-toolchain.toml` moves, run the scratch script again. An unknown layout means nothing is removed.
- Cargo typed directly is not recorded; its output lives at least a day.
- A new script that builds into `target/debug` calls the runner.
