# S52.5 stage TRD done (v6, review at cap); user approved starting implementation with all defaults — next session starts U1

## Read first
- User-facing replies: Korean, first line = the answer, explain with a concrete example; the user asked several times for simpler explanations this session. Never coin names — say the file name (I called `.claude/skill-bindings/qa.md` "QA 체크리스트" and the user did not know what it was).
- The user finds the pace slow (「생각보다 느리네」). Lessons from the S52.5 TRD review spiral (5 rounds): keep TRDs at decisions + boundaries (the TRD grew to ~600 lines of timers and lock orders); when a fix needs a new mechanism, main decides the structure before handing it to a worker; re-reviews check only "finding closed" and "did the fix break existing behaviour", not open-ended new hunting; hold a finding class after it repeats (the user: 「재리뷰가 계속 나온다는것 자체가 이거이거 수정하라고 하는 것에 대한 결정이 잘 이루어지지 않은거 아님?」).
- PC load: every cargo run CARGO_BUILD_JOBS=8, never two cargo commands at once.
- Peer comparisons must use apps at our scale, not Zed/JetBrains alone (user 2026-12-08).

## One-line state · next first action
- State: S52.4 is implemented (chunk 7 landed 9f40c515, pushed). Runtime packaging decided: built-in Node + adapters ship in the installer, copied into the versioned store (ADR-0472, S52.6 builds it). S52.5 stage TRD `docs/process/S52-agent-harness-plugins/trd-acp-bridge.md` v6 committed (f7b56728); user approved starting implementation with every fork default (F1–F8, F10, F11, F7 included) and without another review round.
- Next first action (proposal — confirm with the user first): /engram-implement S52.5 from the plan-notice stage. Per the implement binding, write the ADRs for the TRD decisions later work leans on before coding (TRD §14.2 list and §18 「메인이 정함」), then announce the plan and spawn the U1 coder (ACP types, JSON-RPC framing, event mapping, goldens from spike/hand-written logs).

## Repo state (measured 20261209-004234)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD f7b56728, 0 behind / 2 ahead of origin before this handoff commit (3 ahead after it), not pushed: f4b29786 (qa bindings, [review pending]) and f7b56728 (S52.5 TRD). Working tree clean.
- Session commits: a88a27e8 research ×2; a8d7a883 + 2cc0f5dc + dbe788d7 ADR-0472/0473; 9f40c515 chunk 7 (pushed); f4b29786; f7b56728.
- target/debug/engram-dashboard-daemon.exe is still a runtime-fixtures build (scripts/rebuild-run-debug.bat rebuilds it plain).
- Not ours: many other worktrees exist (git worktree list); leave them.

## Verification state
- Chunk 7: review light, 3 rounds PASS; QA re-run PASS (full regression three CI jobs locally, codex lane, real-host lane: Node Ready 12.5 s, adapters usable 57.9 s, longest store path 308, LongPathsEnabled on). First QA failed platform gate 4 (cfg!(windows) in the new test, fixed) and two ws_e2e timeouts (case07/case11, passed at baseline and on re-run; T-171).
- f4b29786 (qa.md / qa-verify.md edits): only src/util/launcherWiring.test.ts run (6 passed); the full regression the qa.md row requires is owed — run it with the next QA (「리뷰 대기」, small-fix path).
- S52.5 TRD v6: Claude lead and risk-axis PASS at round 5; Codex FIX at round 5 (4 must) applied in v6 without re-review (user accepted). One head-on split provisionally resolved to the stricter side: vanished turn-born member → fresh snapshot or Job replacement (risk reviewer R5-1 says it causes spurious replacements; recorded in TRD §15).
- NOT verified: Node/npm near 260 chars with LongPathsEnabled off; Linux/macOS anything; release build carrying the bundle (S52.6); every 「미검」 row in TRD §19 (CLI start timing per adapter, X-Engram-Attach forwarding, usage on every model prompt, cross-spawn escaping, codex hooks.state via CODEX_CONFIG, POSIX restart).
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md; real-host lane `cargo test -p engram-dashboard-agent --test runtime_real_hosts -- --ignored --nocapture`.

## Failed approaches (do not repeat)
- TRD review fixes handed to a worker finding-by-finding: each fix added a mechanism that became the next round's finding (turn-signal door → handshake ordering → failure display). Decide structure first.
- Re-review prompts asking for "new problems from the vN changes": invites endless new findings. Ask closure + regression only.
- Codex threads past 200k tokens: start a fresh call with the previous findings file (done in rounds 4–5).

## Resume command
`git log --oneline -6 && git status --short && git rev-list --left-right --count @{u}...HEAD && sed -n '/## 17/,/## 18/p' docs/process/S52-agent-harness-plugins/trd-acp-bridge.md`

## Decisions
User decided (this session):
- 런타임 배포 방식 · 상황: S52.4 저장소는 첫 실행에 Node·어댑터를 받음, 피어 조사(Buzz·Berd 받음 / AionUi·Qwen 설치 파일에 넣음), 미구현 예외 처리(대기 화면·실패 안내·PAC 프록시·오프라인) · 선택지 설치 파일에 넣고 버전별 폴더로 복사 ★ / 첫 실행 다운로드 유지 / 사용자 Node 재사용 · 고른 것 「ㅇㅇ 알았어. 그럼 한번 진행해봐.」 · 같음 · 근거: 「딜레이 하고 구현 복잡도? 만 해결되면 자동 다운로드해도 손해볼게 없긴한데 예외사항이나 뭐 이것저것 고려해보면 꺼려지는게 있긴 해서.」 — the research report (acp-adapter-node-runtime) had recommended keeping the download; decided differently (Claude switched its recommendation after the user's concern).
- 사용자 Node가 더 높으면 사용자 것 · 상황: 내장 Node가 이미 있으면 아끼는 것 없음, 메이저 호환 불명 · 선택지 사용자 버전이 높으면 사용자 것 / 내장만 사용 ★ · 고른 것 「ㅇㅇ 알았어」 · 같음
- (묻지 않음) 피어 비교 기준 · 선택지 없음 · 고른 것 「좀 유명한거 기준으로 제대로 조사좀 해봐.」 · — · 근거: 「zed jetbrain 이라 대규모니깐 그렇고 우리수준에서 봐야지.」
- 업데이트 때 에이전트 유지 · 상황: 막는 건 설치 폴더의 데몬 exe와 버전 게이트, Node는 버전별 폴더면 무관 · 선택지 T-84에서 다룸 ★ / 지금 설계 · 고른 것 「ㅇㅇ 알았어. 그럼 한번 진행해봐.」 · 같음
- qa 바인딩 세 줄 · 상황: stop_smoke가 일반 빌드를 거부해 행이 빨강, 실 호스트 레인 행 없음, qa-verify에 CI 내장 플러그인 스텝 없음 · 선택지 고친다 ★ / 지시서로만 · 고른 것 「고쳐도 되긴하는데」 · 같음
- (묻지 않음) 진행 속도 · 선택지 없음 · 고른 것 「ㅇㅇ 알았어 쭉 진행해. 생각보다 느리네.」 · —
- S52.5 구현 시작 · 상황: TRD 리뷰 5라운드 상한, Claude PASS·Codex FIX 반영 후 재리뷰 없음, F7은 추가 인자 있는 codex 채팅 프로필을 깨뜨림 · 선택지 기본값으로 바로 시작 ★ / 리뷰 한 번 더 · 고른 것 「핸드오프 하고 구현 시작하자.」 · 같음
Claude decided:
- ADR-0472 decision 4: no network fallback for broken built-in bundles (reinstall instead). ADR-0473 records chunk 1–6 settlements (adapters/ layout, allow-listed lock keys, GC gate, label-only diagnostics, cancel guarantee, FetchLimits size cap).
- S52.5 TRD 「메인이 정함」 list (TRD §18): own serde ACP types (official crate pulls futures — gate 7), handshake in AgentTransport::start(core), pending rows in list_agents/roster, one-section publication, per-prompt birth records, strict sweep with 5/7/10 s escalation, permission reserve 32, opaque SessionId, chat.first_turn_evidence, no GC in-use set (ADR-0472 precondition), etc.
Open (defaults applied, ask later):
- T-171: (2) LongPathsEnabled off unverified; (3) two unfixed cleanup-report suggestions; (4) one-off ws_e2e case07/case11 timeout.
- Provisional pass-overs T-83, T-163 (failed again once today), T-169 — never confirmed by the user.
- Held: T-166–T-170 (S52.4 review classes); S52.6 TRD item marked Re-review needed (ADR-0472).
- QA left codex conversations in ~/.codex: 01a254af-e138…, 01a254b0-3a70…, 01a254b0-6569…, 01a254b0-8b64… (plus earlier ones listed in the previous handoff); deleting is the user's call.
- Carried, still open: chunk 8 create-menu UI [parked]; usage slot second refresh [not traced]; explain template vs rule line [unanswered].

## Stop conditions
- Do not edit .claude/skill-bindings/qa.md or qa-verify.md without the user's approval.
- Before deleting any shared git item (refs/review/*, branches, stashes, worktrees), list exact names and confirm.
- A TRD review finding class that repeats twice: hold it and tell the user instead of another round.

## References
- docs/process/S52-agent-harness-plugins/trd-acp-bridge.md (§17 units U1–U7, §18 forks, §19 미검, §14.2 ADR list).
- docs/decisions/0472-*.md, 0473-*.md, 0469-*.md.
- docs/research/acp-adapter-node-runtime-2026-12-08.md, app-update-keep-agents-2026-12-08.md.
- docs/tracking.md T-171, T-164, T-84.
