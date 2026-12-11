# S60 merged to master — next session: tray leftovers

## What to know first
- S60 "tracking quick wins" is merged into master (merge 82d6e963, pushed). Branch v0.5.0/chore/tracking-quick-wins stays (do not delete merged branches).
- The user's plan for the next session: 「다음세션에는 트레이 관련 잔여사항들 처리할거니깐」 — tray leftovers.

## One-line status · next first action
- Status: nothing in flight. Master = 82d6e963 (CI green on the branch head 16efbba3 before the merge; master's own push CI run not watched).
- Next: run `/engram-handoff load`, then gather the tray leftovers and lay them out for the user one at a time (the user prefers items expanded one by one with a plain scene). Sources:
  - docs/tracking.md T-168 (S55 tray follow-ups — open holds: unload design, sign-in edge cases, roaming profiles, notice form), T-160 (S53 tray-only launch — open decisions), T-86 (tray 「데몬 켜기」 reconnects but slots keep the daemon-down icon), T-182 (tray launcher process — a separate topic, user 2026-11-23: after S37).
  - docs/unverified-tests.md — 9 rows mention the tray (user hand checks).
- Before raising options, follow CLAUDE.md "Conventions first" (now on master: one research worker per PRD/TRD, sources required).

## Repo state (measured 20261211-180810)
- wt2 is on branch v0.5.0/chore/tracking-quick-wins at 16efbba3 (+ this handoff commit). master = origin/master = 82d6e963. For new work, cut a new branch from master (handbook: get S<n> = max+1; S66 was the last number seen on master).

## Verification state
- S60: full regression, 34 gates, frontend, claude and codex lanes green (QA on 117291cc); ci.yml green on 99772cdd and on the merged head 16efbba3.
- Not run: GUI tree-rename caret check + Korean IME check → user rows in docs/unverified-tests.md.
- Known failures NOT from S60 (not yet recorded in tracking — record them):
  - cross-platform (Linux + macOS) src-tauri lib_unit daemon_client::connection::tests::the_production_transport_attaches_answers_and_follows_the_daemon_to_a_new_port — "account: Kind(Unsupported)" at src-tauri/src/daemon_client/connection/tests.rs:3287 (platform::account::current_account_id unsupported off Windows; from the S37 multi-daemon merge). Same on master run 48490204035.
  - agent backend::codex::cmdline::tests::the_terminal_total_with_the_shipped_priming_is_pinned — fails on Linux (master run 48490204035) and macOS (S60 run 48434963613).
  - macOS only, unverified on master (master's macOS job was cancelled): daemon control::mcp_server::tests::{dropping_handle_cancels_serve_task, server_starts_and_reports_local_url}, control::tests::provision_force_cli_only_empty_value_is_inert.

## Failed approaches
- none.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -3 master`

## Decisions
User:
- 「ㅇㅇ ci 기다렸다가 하면 될듯. 급한건 아니니」 → merged after CI green (done).
- Earlier this topic: T-33 「무시하고 해」; closures of T-100/T-144/T-169/T-56/T-101/T-95/T-102.
Open for the user (ask when relevant, not urgent):
- T-215: skipped unknown-kind agents reported only by a load WARN (no lasting signal) + ADR-0485 amendment for the kept-parent refusal.
- control_send c2_live timing failure during the 2026-12-10 usage-limit window — accept as environmental? (not in tracking)
- Not yet discussed tracking items from the 12-09 triage: T-78 (codex --no-alt-screen), T-39, T-19, T-188, T-119, T-69, T-70.

## Reference paths
- docs/tracking.md (T-160, T-168, T-86, T-182, T-215) · docs/unverified-tests.md · docs/process/S53-tray-only-launch/ · docs/process/S55-tray-followups/
