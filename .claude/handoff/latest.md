# S52.5 code complete (U5b-2, U6, U7 landed, CI green); S52.6 stage TRD written and reviewed to the cap — waiting for user decisions before coding

## Read first
- User-facing replies: Korean, first line = the answer; never coin names. The user wants work to continue without stopping (「내가 원하는건 멈추지 말라는거지」); ask only at real decision points, batched.
- Codex usage rule this session (user): if codex is quota-blocked, continue with Claude-only review and the single-family label (「쭉 진행하고 만약에 codex 막히면 클로드 리뷰만 진행해」). Codex live test runs are costly (shared ChatGPT account with another worktree, wt1): run codex live lanes only in QA, once; coders and investigators do not launch real codex.
- PC: CARGO_BUILD_JOBS=8, one cargo at a time. Disk: I: was at 100% (11 GB); `cargo clean -p` of our four crates freed 112 GB (≈117 GB free after). target/debug grows fast — check before release builds.
- Project rule: new feature = TRD → user decision → implementation (CLAUDE.md). S52.6 is at that gate.

## One-line state · next first action
- State: S52.5 implementation units U1–U7 are all committed and pushed; CI green on d11ea028. S52.5 TRD is NOT marked Implemented because U7's ADR supersessions/amendments (TRD §14.2) are held for the user. S52.6 stage TRD docs/process/S52-agent-harness-plugins/trd-packaging.md v5 committed; review hit the 5-round cap (Claude lead PASS at v4; Codex FIX held — release/checkout identification class).
- Next first action (proposal): ask the user the S52.6 forks A1–A5 (below) and the held items (T-172 items 16–20), then run S52.6 U0 (ADRs first) → U1–U4 per the TRD.

## Repo state (measured 20261213-124355)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD d11ea028, ahead/behind origin 0/0 before this handoff commit (1 ahead after it, unpushed). Working tree: 0 changed entries before this commit (expected 0).
- This session's commits (all pushed): 03b6c8e2 U5b-2 (+ ADR-0501); 67dc4aed U6 (+ ADR-0504); d4a7b228 U7 (+ ADR-0510); c7cd1418 test fix [review pending]; d11ea028 S52.6 TRD. Engram repo: feedback rows in engram-qa and engram-review.
- Review/QA material (untracked, .git/info/exclude): .review/u5b2, .review/u6, .review/u7, .review/s526.

## Verification state
Run:
- U5b-2: deep review + fix rounds (Codex 4 rounds), QA incl. release GUI (claude/codex OUT, cancel, restart-resume, mail), CI green.
- U6: deep review (Claude lead + risk-axis PASS, Codex PASS after 4/3 rounds), QA: full regression, lanes, acp_chat_live, GUI on fresh data folders (preparing→open, stop while preparing, failure panel + retry, agent.list/runtime.status), CI green.
- U7: deep review (all PASS; Codex 4 rounds), QA: regression at both thread settings, lanes, migration scenes (load + token), GUI chat AND terminal for claude and codex + restart-resume; CI first red (builtin.rs needed a CLI on the runner) → fixed in c7cd1418 → CI green on d11ea028.
- Known failure every QA: ws_e2e real_process::ignored_daemon_kill_cleans_pty_child (binding known-failure list).
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md; live: `node scripts/build-plugins.mjs && cargo test -p engram-dashboard-daemon --test acp_chat_live -- --ignored --test-threads=1 --nocapture claude_` (or codex_).
NOT verified / pending:
- c7cd1418 is a test-only fix marked [review pending] — batch-review it with the next unit.
- Rehosted daemon bins saturation-pilot and roundtrip-smoke were not run live.
- The cancel sweep's tree-replacement path has never run live (only deterministic harness tests).
- LongPathsEnabled-off behaviour (S52.6 item) unverified.

## Failed approaches (do not repeat)
- Re-running a timing failure to get a pass (the codex cancel AC4 "3/3 pass" was luck; cause was the test harness).
- Lowering thread counts for flaky tests (roundtrip-smoke: real cause was a shared plugin registry hitting the plugin's 4-call busy limit).
- Spawning QA before telling coders not to run live codex — burns the shared codex quota.
- Asserting a fixed value in a test that needs a real CLI (CI has no claude/codex) — use the test file's fake_programs folder.

## Resume command
`git log --oneline -6 && git status --short && gh run list --branch v0.5.0/feat/agent-harness-plugins --limit 2 && sed -n '/## 13. Decisions and forks/,/## 14/p' docs/process/S52-agent-harness-plugins/trd-packaging.md`

## Decisions
User decided (this session):
- (지적) 「음? 뭔소리야 코덱스 취소 됐으면 지금 되는지 확인해보고 되면 진행하면 되잖아.」 → re-ran the failing codex test instead of investigating first, then proceeded.
- (묻지 않음) 자리 비움 저장 기준 · 상황: 자리 비움 진입, 기본 60% · 선택지 없음 · 고른 것 「60이 아니라 70으로해」 · — 
- (묻지 않음) 진행 방식 · 상황: 전체 진행률 브리핑 후 · 선택지 없음 · 고른 것 「쭉 진행하면 되는거야? 모두 다 끝나고 테스트 및 교육모드로 하면 될것같음.」 · —
- codex 리뷰 한도 막힘 대응 · 상황: codex 한도로 U6 리뷰 2건 보류, 대체는 승인 필요 · 선택지 새벽 2:05까지 대기 ★ / Claude 리뷰어로 대체 · 고른 것 「쭉 진행하고 만약에 codex 막히면 클로드 리뷰만 진행해. 테스트는 나중에 하고」 · 갈림 · 조건: 「아니 codex 채웠으니깐 QA는 진행하고. 내가 원하는건 멈추지 말라는거지.」
- effort 낮추기 · 상황: codex 한도가 잦음, 원인은 호출량(테스트 실행 + wt1 병행) · 선택지 high 유지·테스트 실행 줄이기 ★ / medium · 고른 것 미상 (질문 「결국 미디움으로 한단계 내려야되나?」에 권고만 함, 사용자 확정 없음) · 미상
Claude decided:
- U6 split U6a backend / U6b frontend; opener tickets, stop-before-delete-mark, RuntimeFailed clear rule, socket_epoch marker (ADR-0504).
- U7: rehost 165 vehicle tests on a test-only stand-in harness instead of rewriting them; remove producer-less code but keep wire variants; rehost the two daemon bins (ADR-0510).
- Codex findings repeating one class two rounds → held (T-172 items 16, 19; S52.6 checkout identification).
- S52.6 checkout rule (main): release identified by engram-release.toml marker; checkout = cargo output without marker; unmarked outside cargo output = damaged release.
Open (ask the user):
- S52.6 forks: A1 licensing — may the release carry @anthropic-ai/claude-agent-sdk (Anthropic Commercial Terms)? (user to decide/check; no legal conclusion from us); A2 release zip 8.5 → ~59 MB (★ accept); A3 usage slot saves hidden ids (★) vs shown ids; A4 usage offered for harnesses whose manifest declares usage (★); A5 path-length guard (★). B1–B4 at close-out. Held Codex TRD finding: incomplete extraction inside cargo output / redirected cargo target dir.
- T-172 item 20: TRD §14.2 ADR supersessions/amendments (needs approval); qa binding lane rows (deleted targets; no ACP lane row); plugin 4-call busy limit can fail launch checks under load; claude chat OUT shows ```console fences; daemon bins not run live.
- T-172 items 16 (cancel harness holds), 19 (U6 holds), earlier items 1–15; master merge timing (master far ahead; needs approval).

## Stop conditions
- Do not start S52.6 coding before the user answers A1–A5 (CLAUDE.md order).
- Do not supersede/amend ADRs (TRD §14.2) or edit .claude/skill-bindings/qa*.md without approval.
- Do not merge master or push tags without approval.

## References
- docs/process/S52-agent-harness-plugins/trd-packaging.md (S52.6 stage TRD v5, §13 forks, §15 review record).
- docs/decisions/0501, 0504, 0510; docs/tracking.md T-172 (items 16–20).
- docs/process/S52-agent-harness-plugins/trd-acp-bridge.md §14.2 (ADR list held).
