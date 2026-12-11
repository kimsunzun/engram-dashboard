# S60 tracking quick wins — landed on the branch, CI green; waiting for the user (merge + open questions)

## What to know first
- Do NOT merge to master without the user. Branch v0.5.0/chore/tracking-quick-wins is pushed at 99772cdd.
- The Linux cross-platform backend failure is NOT from S60 (see Verification).

## One-line status · next first action
- Status: S60 implemented (TRD Implemented), reviewed (TRD full ×5 rounds; code: U4 full, U1 deep, U2 deep, U3 full — all PASS incl. Codex), QA'd, pushed; ci.yml run 48429840701 = success.
- Next: report to the user and ask (1) merge? (2) the open questions below. Merge procedure = docs/handbook/branch-commit.md (merge-tree/commit-tree/update-ref, no checkout of master).

## Repo state (measured 20261210-091543)
- Branch v0.5.0/chore/tracking-quick-wins, HEAD 99772cdd, pushed (0 ahead of origin before this handoff commit). origin/master has moved on (d0a9e1aa) — merge-tree check needed before merging.
- Uncommitted: none (tracked).

## Verification state
- QA (HEAD 117291cc, code identical to 99772cdd except docs): build, 34 gates, full backend regression, frontend 3352, claude lane, codex lane all green; mutations 9/10 caught (the 10th was a wrong line choice); AC6 no L5 leftovers.
- Failed once: daemon control_send::c2_live_mid_turn_send_parks_and_delivers_after_turn_end — twice at ~05:05/05:25 KST during an account usage-limit window; passes alone, as a whole target and in the claude lane afterwards. Marked 「넘어감(잠정)」 — ask the user.
- Not run: GUI tree-rename caret check (session locked) → user rows in docs/unverified-tests.md (caret + Korean IME).
- CI: ci.yml 48429840701 success. cross-platform 48434963613 (dispatched by me): frontend ubuntu/macOS success; backend ubuntu FAILURE in src-tauri lib_unit daemon_client::connection::tests::the_production_transport_attaches_answers_and_follows_the_daemon_to_a_new_port — panicked at src-tauri/src/daemon_client/connection/tests.rs:3287:76 "account: Kind(Unsupported)" (platform::account::current_account_id unsupported off Windows; test from the S37 multi-daemon merge, file untouched by S60; last cross-platform run on master was 2026-12-02, before that merge) → pre-existing on master, not recorded in tracking yet. backend macOS: still running at save time.

## Failed approaches
- none new.

## Resume command
- `gh run view 48434963613 --json status,conclusion,jobs` and `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -3`

## Decisions
User (this session): T-100/T-144/T-169/T-56/T-101/T-95/T-102 closed; T-33 「무시하고 해」; feedback → global feedback; 「일단 여기까지만 작업 다하고 핸드오프 하거나 그냥 종료하면 될듯」.
Claude: T-30 and T-55 dropped from S60 (findings added to their tracking items); T-97 latch-before-force; T-123 same bytes under a moved tag still write, failed/unadmitted re-read refuses rev-mismatch; lanes run once at the end (F8 changed from per-unit since QA ran once on the final tree).
Open for the user:
- Merge to master?
- T-215: F2 (T-33 load WARN only, no lasting signal) + ADR-0485 amendment for the kept-parent refusal.
- c2_live timing failure during the usage-limit window — accept as environmental?
- Linux cross-platform failure (pre-existing from multi-daemon) — record/fix separately?
- Not-fixed 권장 (listed in tracking T-212..T-214 or here): rowContext not memoized; IME Enter during composition; U3 real 50 ms budget test; Reap guard double panic on a poisoned lock; T-168 WARN-count test wording; T-97 unforced-vs-forced interleaving (refuted by risk reviewer).
- Remaining tracking items not yet discussed: T-78 (codex --no-alt-screen), T-39, T-19, T-188, T-119, T-69, T-70.
- QA skill: mutation marker scan false positive on untracked .claude/handoff/attachments evidence JSON (improvement candidate for engram-qa).

## Reference paths
- docs/process/S60-tracking-quick-wins/{README,prd,trd}.md · docs/decisions/0485/0486/0487 · docs/tracking.md (T-212..T-215)
