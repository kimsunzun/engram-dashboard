# S52.5 U5b-2: fixes done, reviewed (Claude), QA PARTIAL — codex/claude quota blocked the last stages; still uncommitted

## Read first
- User is away (asleep); rule set: save at 70%. User said 「코덱스 취소 됐으면 지금 되는지 확인해보고 되면 진행하면 되잖아」 — i.e. verify, and if it works, proceed through commit/push/CI.
- Codex quota resets 09:17 local; Claude 5-hour limit resets 09:30 (Asia/Seoul). Both blocked the remaining stages.
- PC: CARGO_BUILD_JOBS=8, never two cargo at once. A cross-process lock (%TEMP%/engram-acp-live/data/live-run.lock) now serializes live runs.

## One-line state · next first action
- State: U5b-2 (switch to ACP chat) + fix rounds are in the working tree, uncommitted. Code tree fingerprint 7810694b22aa88440020fe5f13b70ca7188f0866 (temp index incl. untracked).
- Next first action (after 09:30): (1) Codex closure review of map.rs round 4 (resume thread 01a266cf-d8d5-7a43-b821-450c496940f0 — tokens used 249,385 > 200k, so start a NEW codex call with .review/u5b2/diff-fix4.patch + the earlier findings codex-fix3-r2.md) and Codex cross-family review of the harness fix (brief ready: .review/u5b2/brief-codex-harness.md; delta = diff-harness.patch + diff-harness-r2.patch, tree t4 e97c61a5 → 7810694b). (2) Codex live: acp_chat_live codex_ (all 4, build-plugins first) — first live run of the replacement-path exemption. (3) Release GUI: claude echo turn (QA-42-7f3a in OUT) and codex shell turn (OUT not empty) in the kept release C:/Users/kimsunzun/AppData/Local/Temp/engram-u5b2-release-20261212 (data/ has runtimes; decline restore of agent f920500e). (4) ADR for U5b-2, tracking, commit, push, CI.

## Repo state (measured 20261212-074443)
- Branch v0.5.0/feat/agent-harness-plugins, HEAD c79f8438, 1 ahead of origin (the previous handoff commit, unpushed) + this handoff commit.
- 미커밋 · 게이트 미통과(codex review + codex live pending): U5b-2 + fixes. Files beyond the earlier 35+1: scripts/build-release.ps1, .github/workflows/ci.yml (comment), daemon src/data_dir.rs, agent acp/map.rs, acp/redact.rs, acp/turn.rs, acp/tests.rs, runtime/store.rs, runtime/demand.rs (doc), agent tests/support/live_data.rs, daemon tests acp_chat_live.rs, tests/support/acp_live.rs (untracked).

## Verification state
Run (this session):
- codex_chat_over_acp_end_to_end re-run 3/3 PASS (replacements 0) on the pre-fix tree.
- QA (qa-brief-3): mutation PASS; GUI release scenes a,c,d,e PASS; F5 codex thinking rows DO appear; FAIL on D1 (release lacked runtime locks) and D2 (codex shell OUT empty) → fixed.
- Reviews: fix2 lead PASS; Codex FIX → rounds 3,4 (memory cap, eviction, split-secret mask_cut, cancel cleanup, handover); Codex closed 1,4,5,6 at round 3; round 4 NOT yet reviewed by Codex (quota). Harness fix: lead FIX → round 2 → lead PASS; Codex not yet.
- Investigation (.review/u5b2/inv-cancel-report.md): AC4 failure = test-harness defects (b), not product; turn tools are in the adapter Job (no breakaway). Baseline not run.
- QA delta (qa-brief-4) on tree 7810694b: full regression PASS (workspace 7,946 passed / 0 failed / 70 ignored; frontend 3,108; 41 gates over temp index), claude lanes PASS, acp_chat_live claude_ 3/3, mutations on map.rs caught, release build OK and runtime installs without manual copy; claude chat spawns over ACP. Release tool turn NOT run (Claude limit).
- Re-run: `node scripts/build-plugins.mjs && cargo test -p engram-dashboard-daemon --test acp_chat_live -- --ignored --test-threads=1 --nocapture codex_`
NOT verified: codex live scenes on the final tree (incl. replacement path live); release OUT bodies (claude, codex); Codex review of map round 4 and harness fix.

## Failed approaches (do not repeat)
- Re-running the codex cancel test to get a pass: the 3/3 pass was luck; a later run failed at :757. Cause was the harness (now fixed).
- Spawning a chat agent within ~20 s of a release first start → "still being installed" refusal (QA finding, 권장 — ask user whether to wait instead).

## Resume command
`git status --short && git log --oneline -3 && ls .review/u5b2/ && tail -40 .review/u5b2/fix2-report.md`

## Decisions
User decided: 「코덱스 취소 됐으면 지금 되는지 확인해보고 되면 진행하면 되잖아」 (verify then proceed); 「60이 아니라 70으로해」 (save threshold).
Claude decided: run the e2e 3× not 1× before proceeding; fix D1/D2 inside U5b-2; codex output drawn once per call at its end (not live) — Zed v0.230.1 crates/agent_servers/src/acp.rs precedent but without declaring terminal_output to keep claude unchanged [결정 대기: live display is the user's call]; only calls announced in the current prompt stream; mask_cut for partial texts; AC4 harness rewritten (own-descendant root, replacement subtree exemption from the restart begin line, snapshot-time judging, 60-min live-run lock).
Open (ask user): live codex command output; spawn-during-install refusal vs wait; earlier open items from the previous handoff (qa.md lane table, T-172 13/14, harnessWordGate, master merge after U5b-2).

## Stop conditions
- Do not commit U5b-2 before the Codex reviews close and codex live scenes pass. Do not merge master. Do not edit qa bindings.

## References
.review/u5b2/{fix2-report.md, harness-fix-report.md, inv-cancel-report.md, codex-fix2-r1.md, codex-fix2-r1q.md, codex-fix3-r2.md, qa-brief-4.md, brief-codex-harness.md}
