# S52.5: U5a and U5b-1 landed and pushed (CI green); U5b-2 (the switch to ACP chat) coded and reviewed but QA stopped on a codex cancel failure — uncommitted

## Read first
- User-facing replies: Korean, first line = the answer, concrete example first; never coin names — say file names (carried).
- The user wants work to keep going without waiting and to be asked midway when something may differ from their intent (「쭉 진행해」, repeated this session). Ask few questions; the user objected to questions with defaults already applied (「음? 쭉 진행하면 되는데 물어볼건 뭐 있었음?」).
- Codex review is strict (user feedback raised earlier, no rule): closure-only re-reviews from round 2; same class two rounds running → hold (security/data loss excepted). Applied all session.
- PC load: every cargo run CARGO_BUILD_JOBS=8, never two cargo commands at once. Disk: wt3's target reached 227 GB and filled I: once; the coder ran `cargo clean --profile dev` (debug build is cold); check free space before big builds.
- Coders run out around 500k context: spawn a fresh coder with the previous report for fix rounds (done every unit).
- master is 337 commits ahead and has the qa bindings in English (S66, T-217). Do NOT merge master before U5b-2 lands (≈35 conflicting files incl. manager.rs, protocol, daemon control, frontend). The user meant "fetch updates", not merge — fetch showed nothing new on this branch or in Engram.

## One-line state · next first action
- State: U5a (9649ef63, ADR-0483) and U5b-1 (2d3626d9, ADR-0488) are committed and pushed; CI on 2d3626d9 is fully green for the first time since 2026-12-07. U5b-2 — built-in claude/codex CHAT runs over ACP in production (chat.legacy removed, registry serves both modes from the plugin harness, CHAT_OVER_ACP = true) — is in the working tree, reviewed (Claude lead + risk PASS; Codex left one held test-helper finding), QA FAILED and stopped.
- QA failure (observed): `acp_chat_live codex_chat_over_acp_end_to_end` — after the cancel the sweep could not prove the turn clean (`passes=1 killed=0 gap="a turn-born member is still alive"`), replaced the adapter tree (`confirm_ms=2912`), and the turn's tool `pwsh … Start-Sleep -Seconds 60` (child of the old app-server) survived, orphaned; panic at acp_chat_live.rs:757 "AC4: processes born in the turn outlived the cancel by 10s". The same test passed at the baseline 2d3626d9 (one run). Two of the listed survivors (conhost, node_repl) belong to the replacement tree — 「미검 추정」 the test counts the replacement generation as turn-born (a harness accounting bug) in addition to the real pwsh survivor. 「미검 추정」 cause of the pwsh survival: the tree replacement's group terminate did not reach a child of the old app-server (Job membership / breakaway), or the 7 s unproven path differs on this tree — acp/sweep.rs is not changed by U5b-2, acp/session.rs and acp/link.rs are.
- Next first action (proposal): have a coder investigate this failure with evidence (reproduce a few times; compare with the baseline; check the replacement's group confirm and whether pwsh was in the old Job) — investigate first, do not fix blindly; then fix, review (delta), and re-run the QA stages not yet run on this tree: acp_chat_live codex_, the mutation check, the GUI live run scenes a–e (claude chat tool turn with ToolOutput OUT body and acp: log lines; codex chat turn incl. whether thinking rows show (F5); cancel; app+daemon restart then resume; mail) — brief at .review/u5b2/qa-brief-2.md. Then ADR for U5b-2, tracking entries, commit, push, CI.

## Repo state (measured 20261211-192234)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD 2d3626d9, 0 ahead / 0 behind origin before this handoff commit (1 ahead after it, unpushed).
- **미커밋 · 게이트 미통과**: U5b-2 — 35 modified files + untracked crates/engram-dashboard-daemon/tests/support/acp_live.rs (see git status). Do not trust it as a whole until the codex cancel failure is understood.
- This session's commits: 80a49d4d/90d16441 ADR-0483 + 9649ef63 U5a; 037c5959/2a2b27be ADR-0488 + 2d3626d9 U5b-1 (incl. .github/workflows/ci.yml backend job on Node 24). Engram repo: 26e6a6d engram-qa feedback row (git-listed gates miss untracked files).
- Review/QA material (not tracked, excluded via .git/info/exclude): .review/u5a, .review/u5b, .review/u5b2 (briefs, reports, diffs, codex verdicts).

## Verification state
Run:
- U5a: deep review 3 rounds PASS; QA PASS (but its gate run missed check-hangul on untracked files → CI red on 9649ef63; fixed in U5b-1). U5b-1: deep review (Claude PASS r2, Codex closed security at r4, rest held); QA PASS (7926 workspace, 3108 frontend, 41 gates over a temp index, claude lane, acp_chat_live claude_/codex_ incl. the codex hook-trust gate, mutations, release GUI on the native path). CI 2d3626d9 green.
- U5b-2 on tree 2ef0b23022ca290ae1cefdbb5d1310ecf63eeb8f (HEAD 2d3626d9): full regression PASS except src/util/harnessWordGate.test.ts timeout (6.6 s > 5 s, passes at baseline; same as T-163 ×3; 「넘어감(잠정)」 by main); claude lane PASS; codex lane PASS (its codex_launch_live drives the unreached native path — no evidence for ACP chat); acp_chat_live claude_ 3/3 PASS incl. the claude native→ACP wake; acp_chat_live codex_ 3/4 (near-limit, helper, native→ACP wake pass; e2e FAILED as above).
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md (run gates over a temp index incl. new files); live: `node scripts/build-plugins.mjs && cargo test -p engram-dashboard-daemon --test acp_chat_live -- --ignored --test-threads=1 --nocapture --exact codex_chat_over_acp_end_to_end`.
NOT verified:
- U5b-2: mutation check and the GUI live run (no GUI evidence yet that production chat runs over ACP); F5 codex thinking rows; a long pre-switch conversation reopening within the 12 s handshake; the claude cli.js identity branch (this PC's claude is a native exe); POSIX rows.

## Failed approaches (do not repeat)
- Briefing a coder with a TRD claim not checked against the pinned bundles (cross-spawn 7.0.6 double escaping was wrong; 7.1.2 is bundled) — check TRD facts against the lock/bundle first.
- Briefing a coder to "count the .cmd form at attach for an unfollowable install" — the check cannot see the install form; the coder made every install count .cmd and refused large hook sets on .exe. Attach counts .exe (ADR-0488 decision 2); the exact per-form count is at launch.
- Sanitizing recorder output as serialized text — escape spellings kept leaking; sanitize decoded JSON values and keys.
- Re-running a timing failure to get a pass (forbidden, ADR-0038).
- QA gates run on the working tree without a temp index: git-listed gates (check-hangul) miss untracked files.

## Resume command
`git log --oneline -6 && git status --short && git rev-list --left-right --count @{u}...HEAD && gh run list --branch v0.5.0/feat/agent-harness-plugins --limit 2 && sed -n '/## 17/,/## 18/p' docs/process/S52-agent-harness-plugins/trd-acp-bridge.md`

## Decisions
User decided (this session):
- (묻지 않음) 진행 방식 · 상황: U5 착수, 기본값 적용된 미결이 여럿 · 선택지 없음 · 고른 것 「음? 쭉 진행하면 되는데 물어볼건 뭐 있었음?」 · — · 조건: 「ㅇㅇ 이해했음. 쭉 진행해.」
- master 머지 시점 · 상황: master가 337커밋 앞섬, 영어 qa 바인딩은 master에만, 머지 시 약 35파일 충돌, U5b-2 미커밋 · 선택지 U5b-2 먼저 끝내고 머지는 별도 단계 ★ / 지금 머지 · 고른 것 「마스터 머지가 아니라 업데이트를 받으라는거였는데? 어쨋든 진행하면 되는 단계임?」 · 같음
- (묻지 않음) 세션 끊기 · 상황: U5b-2 QA 진행 중 · 선택지 없음 · 고른 것 「알아서 해봐. 적당한 타이밍에 핸드오프 하고 다음세션에서 하면 될듯?」 · —
Claude decided:
- U5 split into U5a (no switch) / U5b-1 (real-adapter proof, production unchanged) / U5b-2 (the switch); grounds: file overlap, coder context, ADR-0475 decision 20's hook-trust gate before switching codex.
- U5a's npm codex.cmd sweep identity deferred to U5b-1 (production did not reach the ACP sweep yet; Codex re-review agreed); fixed there by following the npm shim to codex.exe.
- ci.yml backend job pinned to Node 24 (runtime_npm failed on CI's npm 10 since 2026-12-07); cause by elimination, unconfirmed, CI green after.
- The U5b-2 coder's "always count the .cmd form at attach" reverted to ADR-0488 decision 2.
- harnessWordGate.test.ts timeout passed over provisionally (T-163 class).
- The 12 s handshake budget kept (measured 2–3 s on a healthy PC; the only overruns were a closed-port provider in a test and an unreproduced heavy-load case); diagnosis added instead (attach-failure wording + step timings on the "acp: handshake failed" warn).
- Held after repeating classes (decision pending, user): T-172 item 15 (U5b-1 test-harness findings); not yet recorded: U5b-2's NotFoundServer write_all without a write timeout on shutdown (Codex).
Open (defaults applied, ask the user):
- qa.md lane table edit (stop condition): add acp/**, plugins/builtin-agent-harnesses/src/**, plugin.toml, plugin-host agent_impl.rs, acp_chat_live.rs, tests/support/acp_live.rs to both lanes; acp_chat_live claude_/codex_ commands (after build-plugins); acp_record on a pin bump. Best applied in English during the master merge (T-217). Proposed diff in the U5b-2 coder report (.review/u5b2/coder-report.md is condensed; the full text was in the session).
- T-172 item 13: codex chat with skill roots refused (live in production after U5b-2); alternative via additional directories (.agents/skills) widens the sandbox.
- T-172 item 14: the claude guest reads daemon credential env values for the usage account gate.
- F1 partly contradicted (user-level commands/skills listed under settingSources project/local); F5 unverified.
- Whether to put harnessWordGate.test.ts on the qa known-failure list or fix it at the root (it stopped QA 4 times under load).
- Unfixed 권장 from U5a/U5b-1 (listed to the user): ToolOutput whole-text ring growth; message/thinking/raw-input not masked; CLAUDE_MODEL_CONFIG + --settings silently replaced; .cjs in host launch_roles; src/wsFrame.ts:33 stale comment; concurrent claude live scenes across worktrees (fixed with owner.pid).
- Carried from earlier: T-172 items 1–12, T-171, T-83/T-163/T-169, T-166–T-170, chunk 8 create-menu UI [parked], usage slot second refresh, explain template vs rule line.

## Stop conditions
- Do not edit .claude/skill-bindings/qa.md or qa-verify.md without the user's approval.
- Do not commit U5b-2 until the codex cancel failure is understood and the remaining QA stages pass.
- Do not merge master before U5b-2 lands.
- Before deleting any shared git item (refs, branches, stashes, worktrees), list exact names and confirm.

## References
- docs/process/S52-agent-harness-plugins/trd-acp-bridge.md (§17 U5a/U5b split and what U5b-2 receives, §19 with the ADR-0488 pointer).
- docs/decisions/0483-*.md, 0488-*.md (U5a, U5b-1; consequences = U5b-2's items).
- crates/engram-dashboard-agent/src/acp/sweep.rs (cancel sweep, unproven → tree replacement), acp/link.rs restart, crates/engram-dashboard-daemon/tests/acp_chat_live.rs cancel_scene.
- .review/u5b2/ (coder brief, fix briefs, QA brief qa-brief-2.md).
- docs/tracking.md T-172, T-163, T-217 (on master).
