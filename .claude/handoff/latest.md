# S52.5 implementation: U1–U4b landed (7 pieces, pushed); next = U5 (built-in chat switches to ACP) after a short pre-U5 checklist

## Read first
- User-facing replies: Korean, first line = the answer, concrete example first; never coin names — say file names (carried).
- The user wants work to proceed without waiting for them and to be asked midway when something may differ from their intent: 「쭉진행해 … 진행하다가 중간중간 물어봐서 내 생각하고 다르면 수정 하면 될듯?」.
- The user finds the cross-family (Codex) review too strict (「codex가 뭔가 너무 불필요하게 깐깐한것 같지 않음?」) and had it raised as feedback, NOT set as a rule. Until they decide, keep using closure-only re-reviews from round 2 (finding closed + regression on touched lines, no new hunting) — that was already the handoff lesson from the previous session — and the "same class two rounds running → hold" rule. Do not change the review skill's must bar without the user.
- PC load: every cargo run CARGO_BUILD_JOBS=8, never two cargo commands at once (carried).
- Coder context runs out around one unit + 1–2 fix rounds (~500k): ask the coder for a handover memo and spawn a fresh coder (done 4 times this session; works).

## One-line state · next first action
- State: S52.5 units U1, U2a, U2b, U2c, U3, U4a, U4b are committed and pushed (each: review → QA → ADR → commit). Production behaviour is unchanged so far: built-in claude/codex chat still runs the native paths (RoutedHarness `legacy`). A manifest-only ACP harness runs end to end in the daemon (test acp_plugin_chat).
- Next first action (proposal — confirm with the user first):
  1. Small fix owed from U4b QA: add tests for the chat env filter's exemption in plugin-host agent_impl.rs ~1036 (`env_key_eq(key, TOKEN_ENV) && value == host_token`) — a mutation `&&`→`||` survived: cases = a non-ENGRAM_TOKEN key holding the host's token, and an ENGRAM_TOKEN key holding a foreign live bearer (ADR-0482 consequences). Small-fix path or bundle into U5.
  2. Before U5 coding, tell the user about F7 (every saved codex **chat** profile with non-empty extra args stops launching after U5 until args are removed or the agent switches to terminal) — promised to them this session.
  3. /engram-implement continues at U5 (TRD §17): built-in guest overrides (claude, codex chat-launch incl. the codex hooks route; claude usage-from-meta), manifest cli_env = "CODEX_PATH" / extra_args = false / input_tokens = "with-cache", OutputEvent::ToolOutput + wire (protocol 11 → 12) + frontend OUT rendering, `legacy` dropped → chat switches to ACP; live lanes rewritten (acp_chat_live.rs, control_send, launch_kits_live) incl. §19 measurements; qa lane table + CI --skip list (qa.md edits need user approval); GUI check. Fold in U2d (the sanitizing recorder + re-recorded fixtures, needs real adapters) and these carried items: built-in claude guest terminal argv puts the session id unchecked (plugins/builtin-agent-harnesses/src/claude/launch.rs ~260-267); give the built-in codex CLI its `app-server` command-line identity for the sweep (ADR-0482 decision 5); the shim CLI's node child mid-turn (claude npm-shim route, TRD §9.3/F8); tool_call_update title/rawInput (T-172 item 2) settles with the recording; ChatLaunch.roles for the built-ins.
  Then U6 (Preparing), U7 (removal, ADR supersessions/amendments incl. ADR-0113, ADR-0430 POSIX confirmation, ADR-0241; move leftover.rs record/listener tests into births.rs).

## Repo state (measured 20261209-195655)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD 3b41489e, 0 ahead / 0 behind origin before this handoff commit (1 ahead after it, unpushed). Working tree clean.
- Session commits (code + ADR pairs): a8576407/db7baca7 ADR-0475; 76caf42d/0127783e U1; 251e1ce7/25228128 U2a; cfb0e39b/1979a51c U2b; d8ae5124/2b2389c4 U2c; 4e4bf3c3/e510711c U3 (incl. .github/workflows/ci.yml gate-4 list + acp/tests.rs); 9ebfe7b6/ba6e1342 U4a; ba80423b/3b41489e U4b. Commits marked [decision pending]: U2a, U2b, U2c, U3 (holds in docs/tracking.md T-172).
- Engram repo (I:/Engram, outside this worktree): d245f23 engram-qa feedback row (release -OutDir quoting), 3d652fa engram-review feedback row (Codex must bar, user-raised).
- target/release in wt3 holds the U4a/U4b QA release builds; target/debug daemon may still be a runtime-fixtures build (scripts/rebuild-run-debug.bat rebuilds it plain) — not re-checked.
- Not ours: other worktrees (wt2's vite on 1420, its debug app 42844 / daemon 10656 were running all session) — leave them.

## Verification state
Run (each unit, QA via /engram-qa, all on the working tree before commit):
- U1: full regression PASS, mutations caught. U2a: full + GUI PASS. U2b: full + claude/codex lanes + GUI PASS. U2c: full + Job lane PASS (known failure ws_e2e real_process::ignored_daemon_kill_cleans_pty_child only). U3: full (after adding acp/tests.rs to platform gate 4's list) + claude lane + Job lane (known failure only) + GUI cancel scene PASS. U4a: full + claude/codex/real-host runtime lanes + 4 GUI scenes (incl. claude chat resuming its stored session after a daemon restart) PASS. U4b: full (7903 workspace tests) + claude/codex/runtime lanes + GUI PASS; one surviving mutation (the owed test above).
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md; agent crate alone `CARGO_BUILD_JOBS=8 cargo test -p engram-dashboard-agent -- --test-threads=4`; plugin-host needs `node scripts/build-plugins.mjs` first.
NOT verified:
- Real adapters (claude-agent-acp, codex-acp) have not carried a chat yet — U5. TRD §19 「미검」 rows all open.
- Unix branches: the real PTY env_remove child test, GroupOwner::confirm_gone on POSIX, the identity-less CLI rule outside Windows.
- LongPathsEnabled off (lanes ran with it on; longest store path 308).
- env-remove actually taking effect in a codex terminal launch (only the launch was observed).

## Failed approaches (do not repeat)
- Fixing review findings instance by instance when the same class keeps coming (U2a record redaction ping-pong, U2b/U2c transition windows, U3 timing edges): after two rounds of the same class, prescribe the structure once or move the class to hold.
- Briefing reviewers with "hit the new surface the fix created harder" in later rounds: invites endless new findings; closure-only from round 2.
- A brief line that contradicted an ADR (U4b "keep one screen" vs ADR-0475 decision 3) cost a round — check briefs against the ADR before sending.
- Narrowing a lane in a QA brief without checking the binding's lane paths (U4b codex lane: daemon/src/lib.rs is a codex path) — QA raised it itself.
- Codex threads past 200k: start a fresh call with the previous findings.

## Resume command
`git log --oneline -16 && git status --short && git rev-list --left-right --count @{u}...HEAD && grep -n "T-172" docs/tracking.md | head -2 && sed -n '/## 17/,/## 18/p' docs/process/S52-agent-harness-plugins/trd-acp-bridge.md`

## Decisions
User decided (this session):
- (묻지 않음) 진행 방식 · 선택지 없음 · 고른 것 「음? 쭉진행해. 내가 지금 하나하나 봐줄수가 없어서 진행하다가 중간중간 물어봐서 내 생각하고 다르면 수정 하면 될듯?」 · — · 조건: 「진행하다가 중간중간 물어봐서 내 생각하고 다르면 수정 하면 될듯」
- 리뷰 기준(must·재리뷰 범위)을 지시 기준으로 정할지 · 상황: Codex가 오작동 상대·수 ms 경합·테스트 보조 코드까지 must로 올려 U2a·U2b가 5라운드, 보류 12건 누적, 실제 보안 결함도 Codex가 잡음, 같은 피드백이 2026-12-01 사용자 결정으로 세 번 기각됨 · 선택지 기준으로 정함 ★ / 피드백으로만 올림 · 고른 것 「must가 뭐였더라? 어쨋든 피드백으로 올려」 · 갈림 · 근거: 「codex가 뭔가 너무 불필요하게 깐깐한것 같지 않음?」
- 세션 끊기 · 상황: U4b 마무리 단계, 맥락 70% 초과, 다음 U5부터 사용자 체감 변화(F7) · 선택지 U4b 커밋 후 핸드오프 ★ / 계속 진행 · 고른 것 「끊기 가능할때 핸드오프 하자.」 · 같음
Claude decided:
- Unit splits: U2 → U2a (fake agent, turn door, SessionId, Secrets) / U2b (link core) / U2c (permissions, restart, panics) / U2d (recorder, deferred to U5 because it needs real adapters and tokens); U4 → U4a (agent crate) / U4b (plugin-host + daemon). Grounds: file overlap and coder context size.
- Every coding decision is recorded in ADR-0476 (U1), 0477 (U2a), 0478 (U2b), 0479 (U2c), 0480 (U3), 0481 (U4a), 0482 (U4b); TRD lines corrected where facts changed (§7.0 DoorSignal, §13 masking order, §16 fake-agent note).
- Prescribed structures (not left to coders): hand-over via a write phase and ReadyPending (U2b); the pump never finishes while a restart runs (U2c); the post-cancel timeline with a decision at cancel + 10 s per TRD §7.2's 10 s row (U3); two nil readings (U4a); the daemon-wide live-bearer screen per ADR-0475 decision 3 (U4b, withdrawing main's own brief line).
- docs/reference/architecture.md I3 rewritten in English with the ACP lane and leaf locks.
- .github/workflows/ci.yml: crates/engram-dashboard-agent/src/acp/tests.rs added to platform gate 4's test-branch list (small fix; per-test #[cfg(windows)]).
Open (defaults applied, ask the user):
- docs/tracking.md T-172 items 1–12: U1 late chunks after the synthetic end (drawn), tool_call_update title/rawInput, 3 copied codex helpers; U2a fake record redaction, release-build invariant, real-time fake tests / file-level feature gates; U2b transition windows and resource policy (1 KiB request-id cap, backlog burst); POSIX GroupOwner::terminate pre-existing; U2c restart-transition windows and permission resource policy; U3 sweep timing edges.
- qa binding edits awaiting approval: add crates/engram-dashboard-agent/src/transport/spawn.rs to the claude/codex lane paths (the capped line reader moved there from usage/process.rs); the release -OutDir quoting inside the env wrapper (feedback row d245f23); QA also suggested a mail park/deliver log line and noting the release build's Cargo.toml line-ending change.
- ADR-0475 rejected alternatives tagged [weak] (open_spawn building the link, StdioBidiJson reuse, host filling launch-spec.program, births drain, CLI by image alone, writer queue cap, harness-caps file) — shown to nobody yet.
- U4b: chat_precheck runs before materialize (a plugin whose only CLI source is a materials PATH and sets chat.cli_env is refused); manager continues_conversation cannot know a held-file harness drops a non-UUID id.
- Carried from earlier: T-171, T-83/T-163/T-169 provisional pass-overs, T-166–T-170, chunk 8 create-menu UI [parked], usage slot second refresh, explain template vs rule line.
- QA leftovers in ~/.codex and ~/.claude/projects (lane threads, launch_kits_live sessions, GUI agent sessions under engram-qa-* slugs) — deleting is the user's call.

## Stop conditions
- Do not edit .claude/skill-bindings/qa.md or qa-verify.md without the user's approval.
- Before U5 coding, tell the user about F7.
- Do not change the review skill's must bar or re-review rule without the user.
- Before deleting any shared git item (refs, branches, stashes, worktrees), list exact names and confirm.

## References
- docs/process/S52-agent-harness-plugins/trd-acp-bridge.md (§17 units, §18 forks, §19 미검, §16 test plan).
- docs/decisions/0475-*.md through 0482-*.md.
- docs/tracking.md T-172.
- C:/Users/kimsunzun/.claude/skills/engram-review/feedback.md (last row), C:/Users/kimsunzun/.claude/skills/engram-qa/feedback.md (last row).
