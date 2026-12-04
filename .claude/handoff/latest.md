# S52.3a done (except the create-menu UI); next: HTML briefing on how users meet plugins + start S52.3b coding from s523b-plan.md

## Read first
- The user is back (away mode ended ~10:39). Short answers, first line = the answer, unfold ONE item at a time with a scene (the user pushed back on long/abstract replies several times).
- Before raising UI options, check conventions (CLAUDE.md) and name the apps; say when a convention is from memory.
- When a review class keeps producing new cases (this session: the grep gate took ~8 rounds), close it structurally or park it per implement flow §3's 5-round cap — do not keep iterating. A feedback row was filed (engram-review feedback.md, 2026-12-04).

## One-line state · next first action
- State: S52.3a implemented, reviewed (deep, all PASS), QA PASS (full regression, claude+codex lanes, every creation door, GUI dark), pushed, GitHub CI green (run 47239289786; the gates job was cancelled once without a runner, rerun passed). Only the create menu built from `harness.list` (Loading/Error/later-version rows) is left — waits for the user's mock-up decision.
- Next first action (user agreed: 「다음 세션에서 하자」): (1) an HTML briefing (/engram-explain, Korean, dark) on how users meet plugins — put a folder in → list → enable/allow → pick in the create menu — with a create-menu mock-up and a light convention check (VS Code, Zed, Obsidian, JetBrains; Windows Terminal / VS Code default profile for one-click create), plus the S52.3b user-visible points below; (2) in parallel start S52.3b coding from `docs/process/S52-agent-harness-plugins/s523b-plan.md` — chunks 1 (runtime: ticker only during calls, queued calls answer Stopped, parallel load with a pool-size parameter, file-import delay hook), 2 (raw command line into ConPTY + GetCommandLineW probe) and 3 (record goldens from native code) can go to three coders at once (/engram-implement; TRD already reviewed).

## Repo state (measured at save, 20261204-113241)
- Branch `v0.5.0/feat/agent-harness-plugins`, HEAD 471116a1, 0 ahead / 0 behind origin before this handoff commit (this commit will be 1 ahead until pushed), working tree clean.
- Local-only branch `wip/s523a-rust-partial` (bbd24674) is fully absorbed — safe to delete (not deleted).
- I:/Engram master: 991e609 (feedback row) and c81b262 (from the previous session) — not pushed.

## Verification state
- QA PASS on aa89a1b1 (TREE f29acb19…): cargo test --workspace 7274 passed; vitest 3101; tsc; 38 gate steps incl. the new harness-word gate; claude lane (CLI 2.1.330) and codex lane (0.172.0) green; mutations caught at harness_lookup.rs:158 and library_commands.rs:1859; read.rs:510 survived → test strengthened afterwards (de9cec40 area, mutation now caught). CI green on de9cec40. Later commits are docs only (tracking T-161/T-162, s523b-plan.md). Re-run: `gh run list -b v0.5.0/feat/agent-harness-plugins -L 3`.
- Not verified: HarnessesChanged in the GUI; the native folder picker (QA stubbed it); the create menu (not built).

## Failed approaches (do not repeat)
- Letting reviewers iterate on a lint script's heuristics (8 rounds). Structural closes that worked: "when unsure, count", and naming test-module files in the exception list instead of inferring them from mod declarations.
- REPL strings containing a backslash-u escape are refused by auto mode; two backticks in a template literal break it — build messages from plain string arrays.

## Resume command
`git log --oneline -5 && git status --short && sed -n 1,40p docs/process/S52-agent-harness-plugins/s523b-plan.md`

## Decisions
User decided (this session, after the 06:33 handoff's list — see .claude/handoff/history/20261204-063345-s523a-parts-1-2-reviewed.md for the earlier ones):
- (묻지 않음) 프리셋을 대시보드 밖에서 쓰기 · 선택지 없음 · 고른 것 「등록만 해두고」 → T-162 (idea only)
- 「여기에 에이전트 만들기」 하네스 · 상황: slot.createAgentHere fixed to claude, LLM can call it too · 선택지 A 버튼 claude + LLM 필수 ★ / B 기본 하네스 설정 / C 매번 고르기 · 고른 것 「이건 UI 단에서 풀어야될것같은데」「이거 프리셋 시스템쪽에서 처리해야되는거라서」 · 갈림 → default-agent creation (default agent in settings + dropdown + duplicate) moved to the preset system (T-161); S52 keeps only: LLM call of slot.createAgentHere must name the harness (do with the create menu)
- 핸드오프 · 고른 것 「저장해. 다음 세션에서 하자」 (HTML briefing next session)
Claude decided: T-161 lists open follow-ups; TRD §3.6 gained the asset-format reason, the native-harness S52.5 stage and named test-module entries; codex's last gate holds (lib+main shared loader, #[path] parents, long pub(in …)) recorded as reference only.
Open (ask the user):
- Create-menu look (T-161 (1)) — with the HTML briefing mock-up.
- S52.3b user-visible points from the plan: release must ship the plugin folder once terminal mode needs harnesses.wasm; codex .cmd shim wrapping changes (record as intended + live check); disabled built-in plugin — error notification + restart action (S52.2 hand-over) vs TRD "no new UI"; 8 MiB partial-listing notice wording; plugin enable/allow step (Obsidian-style opt-in vs VS Code-style on by default) — later stage per ADR-0436 but belongs in the briefing.
- Parent TRD user decision: Claude chat settings sources (S52.5) — I wrongly told the user I'd check it myself; it is theirs.

## References
- `docs/process/S52-agent-harness-plugins/s523b-plan.md` (S52.3b chunks), `trd-harness-id.md` (§3.7 S52.3b + hand-overs, §3.6 gate), `trd.md` (parent), ADR-0441/0448/0449, `docs/tracking.md` T-161, T-162.
