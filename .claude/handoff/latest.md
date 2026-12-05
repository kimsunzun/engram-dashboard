# S55 tray follow-ups — U1+U2 coded and code-reviewed, QA blocked by an unrelated-looking flake (T-169); U3 waits for the user's H7 answer

## First, know this
- **U1 (per-install sign-in) and U2 (status-text padding) are NOT committed.** They passed code review (U1 deep: lens PASS, Claude lead PASS, Codex round-2 FIX moved to hold H8 by the same-class rule; U2 light PASS) but the QA gate did not pass. Backup of the uncommitted code: `.claude/handoff/attachments/s55-u1u2-uncommitted-2026-12-06/` (`tracked.patch` + `untracked/` copies of the 5 new files). Do not discard the working tree.
- **QA blocker (label-less):** `daemon_client::connection::tests::the_first_band_after_a_failed_launch_start_carries_its_cause` failed once inside `cargo test --workspace -- --test-threads=4` (`connection/tests.rs:116:9: not reached within 10 s: the next attempt's gap`; 1687 passed, 1 failed). Same run standalone lib_unit passed 1688; base 6215eb94 passed it with `--exact`; `src-tauri/src/daemon_client/**` untouched by S55. Recorded as T-169. Binding forbids re-running a flaky test to pass (ADR-0038). Unverified assumption: load-induced flake, not caused by U1 (미검 추정 — U1 adds registry/mutex tests to lib_unit, which could add load).
- **The user's open question (asked 2026-12-06, unanswered):** how "Close windows" works — A = in-process unload (TRD §5, review kept finding liveness cases) / B = end the app process without stopping the daemon and start a fresh `--hidden` instance (recommended, tray icon blinks). U3 must not start before the answer.
- The user's release build is running from `target/release` (pids 20552 app, 9608 daemon at last check) — never kill it; builds that hit os error 5 use `--target-dir` under $TEMP.
- Keep worker load low (one test-loop worker at a time).

## One-line state · next first action
- State: TRD 0.6 reviewed (PASS with holds H1–H8, deep, 5 rounds). ADR-0455 (sign-in per install), ADR-0456 (Quit confirm + first-hide notice), ADR-0457 (amends 0455: adoption, session-local mutex) committed. U1+U2 code in the working tree, reviewed, QA FAIL (blocker above) — everything else in QA round 2 passed: build, all backend module lines (agent 1995, platform 184, daemon 945, lib_unit 1688 standalone …), ts-rs sync, 34/34 gates, vitest 3044, tsc. Not yet run: lanes (would be "n/a — paths untouched, versions same"), mutation check (candidates `reconcile.rs:541` && → || and `:559` || → &&, pkg `engram-dashboard/lib_unit`), GUI (U2 AC6 screenshots + slot menu alignment; U1 real-registry scenarios with Run-key backup/compare — brief at `.claude/handoff/attachments/s55-coding/qa-brief.md`).
- Next first action (proposal): ask the user how to treat T-169 for this gate — (a) fix the flake first (user rule from S54: 「간헐 실패는 고쳐야지」) as its own small topic, then rerun QA; or (b) rerun QA once more and, if it passes, commit U1+U2 with T-169 noted. Also get the H7 answer. Then: U4 coding (ADR-0456; TRD §7–§8; files overlap U1 in tray/actions.rs, ui_text.rs, platform — start after U1+U2 are committed).

## Repo state (measured 20261206-023656, before this handoff commit)
- Worktree I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/feat/tray-followups`, HEAD `e1783059`, vs upstream 0 behind / 13 ahead (not pushed; all 13 are docs/ADR commits).
- Uncommitted (미커밋 + 게이트 미통과 — QA not passed): 18 modified files (`crates/engram-dashboard-platform/{Cargo.toml,src/fs.rs,src/lib.rs}`, `src-tauri/src/{commands/autostart.rs,lib.rs,tray/actions.rs,tray/mod.rs,ui_text.rs}`, 10 files under `src/` for U2) + 5 untracked new files (`crates/engram-dashboard-platform/src/{startup,user_mutex}.rs`, `src-tauri/src/sign_in/{fake,mod,reconcile}.rs`).
- `src-tauri/bindings/*.ts` may show LF-only rewrites after test runs — restore with `git checkout -- src-tauri/bindings` (content identical).
- Review/coding material (untracked on purpose): `.claude/handoff/attachments/s55-trd-review/`, `.claude/handoff/attachments/s55-coding/`.

## Verification state
- Ran: PRD+TRD review deep (Claude lead + Claude lifecycle lens + Codex gpt-6.2-sol high), 5 rounds → PASS with holds. U2 code review light → PASS (round 2). U1 code review deep → lead PASS, registry lens PASS (round 2), Codex FIX round 2 (6 musts, same class → hold H8). QA round 1 FAIL (Hangul gate, fixed), QA round 2 FAIL (T-169 only).
- Re-run commands: QA = `/engram-qa` with `.claude/handoff/attachments/s55-coding/qa-brief.md` (base point 6215eb94); the flake alone: `cargo test -p engram-dashboard --test lib_unit -- --exact daemon_client::connection::tests::the_first_band_after_a_failed_launch_start_carries_its_cause`.
- Not verified: mutation check, GUI (U2 AC6, U1 AC2–AC5 real registry), tray toggle click (user's manual test), the user's S53 manual tray test (still theirs).

## Failed approaches (do-not)
- Do not patch the "Close windows" in-process unload case by case — three TRD rounds each found new liveness cases (async `destroy()`, never-created windows, stale creations, restore race, late joiners) → held as H7.
- Do not keep patching sign-in edge cases — TRD rounds 2–5 and U1 code rounds 1–2 kept finding new environment cases → held as H8 (Codex round-2 musts listed in T-168).
- Running the sign-in reconcile on a worker behind a lock was tried in TRD 0.3–0.4 and caused main-thread waits/races; now inline before tray + local-disk-only probes.
- Do not re-run a flaky test to pass the QA gate (binding, ADR-0038).

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 status --short --untracked-files=all -- crates src src-tauri` and read `docs/process/S55-tray-followups/trd.md` §12 + `docs/tracking.md` T-168/T-169.

## Decisions
User decided (this session):
- (묻지 않음) start implementing S55 · 상황: all S55 user decisions recorded in the README, no TRD yet · 선택지 없음 · 고른 것 「진행해. 결정 다 된거 아님?」 · 추천과 — 
- (묻지 않음) autonomous continuation while away · 상황: work mid-pipeline (U1/U2 review, H7 question open) · 선택지 없음 · 고른 것 「잘테니깐 진행계속하고 막히면 멈추거나 또는 핸드오프가 이득이면 핸드오프」 · 추천과 — · 조건: 「막히면 멈추거나 또는 핸드오프가 이득이면 핸드오프」
Claude decided:
- Review strength deep for PRD+TRD and U1 code (lifetime, registry migration, dependency, cross-process lock); U2 light.
- Same-class rule applied twice (unload → H7; sign-in edge cases → H8); §3-3 redesigned to inline reconcile + local-disk-only probes + one bounded per-user mutex (instead of more patches).
- Unknown/network stored exe = copy; absent local root = move (H3 default); plugin kept only as the other-OS path; mutex session-local (`Local\`) after Codex DoS finding (ADR-0457).
- U4 moved ahead of U3 because U3 waits for H7.
- Codex's two U1 round-1 musts (shared data folder, UNC data dir) were asked back and downgraded to notes by Codex.
Undecided (ask the user, one at a time; listed in T-168): H7 (blocks U3) · T-169 handling for the gate · H8 sign-in edge class (alternative: drop cleanup/adoption) · H9 roaming profiles · H10 moved-not-yet-started install loses its entry · H3 · H1 notice form · H2 · H4/H5 · H6 · sign-in start failures log-only vs failure-reporting rule c · U2 "replace local centering copies" not done.

## In progress
- None running. All workers finished.

## Worker threads
- None to continue (U1 coder context ~414k tokens; start a fresh coder for further U1 changes with the patch + review files).

## Stop conditions
- Do not start U3 before the H7 answer.
- Do not commit U1+U2 without a passing QA gate or the user's call on T-169.
- Any change touching agent-harness-plugins (wt3) interfaces.

## Reference paths
- docs/process/S55-tray-followups/{README.md,prd.md,trd.md} · docs/decisions/0455-*, 0456-*, 0457-* · docs/tracking.md T-168, T-169 · .claude/handoff/attachments/s55-coding/{qa-brief.md,u1-brief.md,u2-brief.md,u1-review.diff,u1-delta-r2.diff,u1-codex-r2.md} · src-tauri/src/sign_in/reconcile.rs (plan_start, run_start, cleanup) · crates/engram-dashboard-platform/src/{startup,user_mutex}.rs
