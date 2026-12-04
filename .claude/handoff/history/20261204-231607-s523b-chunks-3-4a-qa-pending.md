# S52.3b in flight: chunks 1-2 committed, 3+4a reviewed (QA interrupted by reboot), 5 reviewed FIX (fix round not started); open: plugin trust gate

## Read first
- User rebooted mid-run (23:16). Both workers were told to stop: the chunk-5 fix coder confirmed it changed nothing (wt3-c5 clean at 5f0b566a); the QA run of chunks 3+4a stopped PARTIAL (fingerprint HEAD=bf79dac4 TREE=9cdf508b; done: toolchain, lanes OFF (versions equal lanes.tsv), harnesses.wasm ignored, cargo build, build-plugins, `cargo test --workspace` passed=7315, transport --list, snap-overlay; NOT done: module lines, guest crate tests, bindings drift, gates, frontend, mutation) — rerun from a fresh fingerprint. It started no processes; its temp files were recycled by main.
- Working tree holds UNCOMMITTED, review-PASS, QA-not-passed work (chunk 3 final goldens + chunk 4a guest crate). Label: 게이트 미통과 (QA not done) — not trustworthy until QA passes.
- Briefs, memos and contract extracts used by the workers are copied into `.claude/handoff/attachments/20261204-s523b/` (scratchpad may be gone after the reboot).
- User style today: short answers, first line = the answer, one question at a time with a scene; UI talk via quick HTML mock-ups; plain ASCII drawings (box-drawing chars broke the terminal once).

## One-line state · next first action
- State: S52.3b chunks 1 (runtime) and 2 (ConPTY) are committed; chunk 3 (goldens, final structural rules S8 + probe specs) and chunk 4a (plugins/builtin-agent-harnesses, claude half; WIT env-keep) passed review and wait for QA; chunk 5 (PluginHarness: AgentHarness, worktree I:/Engram/apps/wt3-c5, commit 5f0b566a) got FIX from a deep review (11 musts) — the fix brief is ready, nothing applied yet.
- Next first action: (1) rerun QA of chunks 3+4a with `attachments/20261204-s523b/brief-qa2.md` (fresh worker-senior; refresh the HEAD/tree in it); on PASS commit chunk 3 FIRST, then chunk 4a (4a's golden test needs chunk 3's fixtures — reviewer must). (2) start the chunk-5 fix round with a fresh worker-senior from `brief-c5b.md` + `c5-handoff.md` in wt3-c5. (3) ask the user the open trust-gate question (Decisions → Open). Then chunk 4b (codex guest) and chunk 6 (switch-over).

## Repo state (measured 20261204-231607)
- wt3: branch `v0.5.0/feat/agent-harness-plugins`, HEAD bf79dac4, 0 behind / 8 ahead of origin before this handoff commit (9 after it; nothing pushed this session). Uncommitted (chunk 3): crates/engram-dashboard-agent/tests/{harness_golden/mod.rs, materialize_golden.rs, usage_parse_golden.rs, fixtures/harness-golden/*.json}. Uncommitted (chunk 4a): .github/workflows/{ci.yml,cross-platform.yml}, .gitignore, crates/engram-dashboard-agent-harness-api/{src/lib.rs,wit/agent-harness.wit}, crates/engram-dashboard-plugin-host/src/convert.rs, scripts/build-plugins.mjs, untracked crates/engram-dashboard-plugin-host/tests/builtin_manifest.rs and plugins/builtin-agent-harnesses/** (harnesses.wasm is gitignored).
- wt3-c5 (worktree, branch s523b-c5): 5f0b566a = chunk 5 [review pending], clean. Merge into the main branch after its fix round passes review+QA (expect conflicts with 4a's WIT doc edits and ci.yml; convert.rs env_keep must be wired at merge).
- Removable worktree: I:/Engram/apps/engram-dashboard/.claude/worktrees/agent-a6ab43d0b1940d988 (branch c2-conpty-s523b, chunk 2 already cherry-picked as f5a8d6a3). Not deleted.
- Local commits this session (unpushed): f5a8d6a3 (chunk 2), 7a1de15c (chunk 1 [decision pending]), b5d64e56 (chunk 3 round 1 [decision pending]), b7fab70f (briefing html), bc810e58 + fc8d8243 (ADR-0452), bf79dac4 (T-164/T-165, mock-up). I:/Engram master: aa253c0 (feedback rows), unpushed.

## Verification state
- Chunks 1-2 + chunk-3 round 1: QA PASS on tree a91be091 (workspace 7309, gates 39/39, vitest 3100/3101 with harnessWordGate CLI test timed out under load → passed over provisionally, lanes claude 2.1.330 / codex 0.172.0, mutation 5/5, GUI dark).
- Chunk 3 final (tree 23f95bc1): review PASS (Claude); Codex last must (codex wait-for text exact binding) moved to hold for chunk 4b. Coder: 5 golden targets green, regeneration byte-identical, linux check ok. NOT QA'd.
- Chunk 4a (tree 89167f64 + 2 batched doc edits by main): review PASS all three (Claude lead, risk lens, Codex). Coder: guest 28+6 tests, plugin-host 56, api 5, clippy host+wasm clean, build-plugins PASS, module 1.73 MB within store limits. NOT QA'd.
- Chunk 5 (5f0b566a): review FIX. Coder ran plugin-host 78, agent 2041, asset-library 1004 green; daemon 953 green before the last edits (after them only built).
- Re-run: `gh run list -b v0.5.0/feat/agent-harness-plugins -L 3` (CI has not seen any of today's commits — nothing pushed).

## Failed approaches (do not repeat)
- Patching golden-comparison leniency case by case (3 rounds); closed only by the structural rule "rules touch the expected side only, guest output compared exactly" (S8).
- Pinning codex wait-for as `"id":1,`: real codex error replies end with `"id":N}` (logs in .claude/handoff/attachments/20260925-midturn-phase0/logs/codex-*.jsonl) — breaks auth-error detection. Needs a WIT decision (multi-text/pattern wait-for or guest string ids).
- Workers past ~500k context: get a handoff memo and spawn a fresh worker (done for chunk 3, 4a, 5).
- Agent tool isolation:"worktree" starts from the main checkout's branch, not HEAD — create worktrees with `git worktree add`.

## Resume command
`git log --oneline -10 && git status --short && git -C I:/Engram/apps/wt3-c5 log --oneline -2 && ls .claude/handoff/attachments/20261204-s523b`

## Decisions
User decided (this session):
- 착수 · 선택지 없음 · 고른 것 「착수 진행하고, 브리핑? 질문? 꺼내면 되는거지?」 · — 
- 생성 메뉴 Loading/Error 모양 · 상황: 생성 메뉴는 아직 harness.list를 안 읽음 · 선택지 A 한 줄 목록 ★ / B 묶음 · 고른 것 「에이전트 스폰은 바뀔수가 있으니 신경끄고」 · 갈림 → T-161 (1) set aside
- 로딩 표시 · 상황: 첫 실행 wasm 컴파일 동안 하네스가 Loading · 선택지 메뉴 행만 ★(처음) / 공용 팝업 · 고른 것 「이거 뭔가 하드코딩의 냄세가 나는데」「저것도 공용팝업 시스템? 으로 하는게 좋아보임」 · 갈림 → ADR-0452
- 팝업 위치/모양 · 선택지 A 떠 있는 상자 / B 막대 끝 아이콘 ★ · 고른 것 「떠 있는 작은 상자로 하면 되긴하는데」 · 갈림
- 닫기 · 선택지 접기 ★ / 닫기 · 고른 것 「접는게 아니라 닫으면 되지 않음? 백그라운드로 계속 될거아냐」 · 갈림 · 조건: 「x눌러서 닫을 경우에 다음 뜨는거 있을때 뜨는거겠지?」 (새 묶음·실패 때 다시 뜸)
- 제목 줄 위치 · (묻지 않음) · 고른 것 「플러그인 준비중이 밑에 잇는게 좋지 않음? … 맞다고 생각되면 갱신 ㄱㄱ」 · — (Claude 동의)
- 다시 여는 진입점 · 선택지 없이 두기 ★ / 진입점 · 고른 것 「ㅇㅇ」 · 같음
- 플러그인 관리 화면 · (묻지 않음) · 고른 것 「실제 에셋 리스트하고 등록하기? 그런게 있어야되나? 유저가 폴더를 모를수도 있으니」 → 만들기, 순서는 Claude (「순서 끝내는건 너가 알아서 하고 난 그냥 결정 얘기를 하는거지. 어쨋든 쭉 진행해. 결정은 너 진행하면서 내도 되니깐」) → T-165
- 남의 플러그인 신뢰 · 선택지 A 완전 신뢰+추가 시 경고 ★ / B 허용 목록 · 고른 것 「관례대로 처리해야되지 않음? … 어쨋든 믿는 방향이 맞긴함」 · 같음(방향) — gate still open (below)
Claude decided: chunk-3 structural rules S8 + full probe-spec pinning; WIT probe-spec `env-keep` (exact names never removed, ASCII case-insensitive) instead of reading daemon env in the guest; WIT docs: host sets ENGRAM_TOKEN/CONTROL_URL/CLI_EXE + PATH, session args written by an overriding guest, resume words; guest honours user_cli_path; keep serde_json float_roundtrip (Codex withdrew); D9 — do not widen the AgentHarness trait now, amend WIT docs to what the host passes at materialize (no write-file substitution); harnessWordGate timeout passed over provisionally (T-163); chunk-1 shutdown answer races left as is (T-163); chunk-2 suspended start / %ComSpec% not now (T-163).
Open (ask the user):
- Trust gate (just asked, no answer): A ★ Obsidian-style — every new plugin (UI add or folder drop) shows up OFF and needs one enable with a third-party-code warning; built-in always on; adds an on/off store + toggle in the manager screen (T-165) and settles briefing item b / B VS Code-style — folder presence = trust, warn only on UI add.
- Two more security policy questions from the chunk-5 review: allow the token placeholder in command-line args (visible to other same-user processes) or only in env/files; profile-env credentials reaching the guest (ADR-0438 decision 4 allows it).
- Remaining T-163 items and briefing c-e (disabled built-in notification, 8 MiB notice wording, release ships plugins/).

## References
- `.claude/handoff/attachments/20261204-s523b/` (briefs: brief-qa2.md, brief-c5b.md + c5-handoff.md, brief-c4a*.md + c4a-handoff.md, brief-c3b.md + c3-handoff.md, s523b-contract.md, parent-trd-3.md)
- `docs/process/S52-agent-harness-plugins/s523b-plan.md` (chunks 4b, 6-8), `trd-harness-id.md` §3.7, ADR-0452, `docs/tracking.md` T-161, T-163, T-164, T-165
- Hand-overs for chunk 6: set_live_bearers before load_modules and boot restore; usage errors → "no data"; per-id chat composition; profile ENGRAM_* re-adding; env-keep merge into convert.rs; built-in wasm fuel test of the large-listing / masking paths; dev builds show an Error row for the built-in plugin until the switch-over.
- Hand-overs for chunk 4b: codex wait-for matcher decision; is_yaml_value parity; codex session-flags normalization in the guest replay.
