# Handoff: S25 overnight — menu nesting + library bugs + defaults rename committed (QA blocked: codex lane q5 + locked session); single-instance TRD held at rework cap; editable built-in model fork waits for the user

## Know first
- User went to sleep (away mode 🌙 70%). Standing user rules this session: bugs are fixed without asking; report progress in bundles, not between questions (「야 아직 대답 안끝난것같은데 뭘 계속작업해 뭐 하고있는거야」); lead with the issue itself when asking (「지금 쟁점이 폴더를 어디다 두냐인거잔항」).
- Nothing pushed. Branch local-only. origin/master...HEAD = 43 behind / 136 ahead (measured 20261217-051706, before this handoff commit).
- QA must run in an isolated worktree made with `git -c core.autocrlf=false worktree add` while coders edit the main tree; never run two `cargo test --workspace` at once (case09 30 s stall under load).
- The Windows session was locked overnight (LogonUI) — GUI live runs could not be driven.

## One-line state · next first action
**Next: ask the user the questions below (one at a time, scene first), then finish QA of d6d2e532 / fc183eba / 5ac7309a / 17143711 (mutation + GUI, codex lane q5 decision).** Last QA (17143711, brief .review/s25-code/qa-1217b-brief.md): everything PASS (cargo workspace 8455, gates incl. Hangul, vitest 4399, tsc, claude lane) except codex lane `backend_contract q5_multiline_body_enters_whole` — fails at HEAD (`:2161` "something else is between them", adjacent=false) and at baseline 1f1cb5ff with a different message (`:2179` "474 new characters … 6s", adjacent=true); both runs showed codex's "⚠ 5h limit: 17% left" banner in the TUI — 미검 추정: the usage-limit banner, not our code (backend_contract.rs and the q5 harness unchanged since 1f1cb5ff). Mutation and GUI were not run (§3 stop).

## Questions for the user (in this order)
1. **Editable built-in model (TRD 11a (6), ADR-0515)** — coder stopped (report in task output; summary): built-in today is a closed 3-id view, not in Catalog. A = real mount `<data>\built-in` scanned into Catalog (PRD R43/SD35 "edit · move · rename · delete · new like any folder"; costs: two spellings built-in/default vs presets/default.yaml, rename/move/delete of the default file, AssetRef::parse refuses new files, trash, mount rename, list/folders virtual rows, graph, ops — ~20 sites in 9 files) vs B = keep the closed-id view and read the editable copy (edits only, no structural ops; conflicts with PRD R43). Also: delete inside Engram allowed? where (no .trash under built-in per ADR-0400 d20)? field name for "differs from shipped". Costly to reverse — not implemented.
2. **Single-instance TRD** (docs/process/S25-preset-library/{prd,trd}-single-instance.md, commit 45363619): held at the rework cap (6 review rounds). Lead PASS; codex FIX with 3 narrow must: detail_only is not persisted, so a restart promotes a detail-only number to editor; an equal non-explicit re-select (End on the same row) clears detail_only; a repeated libraryView.reveal during a pending claim has two outcomes. Lead batched: the equality check must include detail_only. Ask: one more round then implement (recommended — findings are narrow), or simplify. Forks waiting in the TRD: F1 keyboard focus into the editor (결정 대기), F2 AgentPresets one per agent (ask — reverses 2026-10-15 「유저들이 알아서」), F3 draft key without the number (ask, hold 23), F13 explicit-only redirect, F15 no hand-over without a gesture.
3. codex lane q5: re-measure after the codex limit resets, or list as local-only known failure.
4. ~15 items built with defaults to confirm one by one: T-217 preset editor (1)-(6); T-211; T-212 (2) empty-value settings.set; TRD §2-4 holds 4, 8, 12, 15, 16 (likely settled by ADR-0513 — close), 18, 20; screen look (640 px split, tree vs search mount state).
5. Leftover QA artifacts to delete or keep: claude sessions under ~/.claude/projects and codex threads (QA 1216: 3c2df3b9…, 7e4115d3…, 9cbb99bc…, c0803f70…; codex 01a27e1b…, 01a27e1c-092a…, -2e63…, -53ed…; QA 1217b codex 01a2807a-36a6…, -899f…, -acd9…, -d8ff…).

## Repo state (measured 20261217-051706)
- Branch v0.5.0/feat/library-screen, HEAD 17143711 (+ this handoff commit). Uncommitted: none of ours (untracked .claude/explain/*.html are not ours).
- Commits this session: fbe95596 T-83/T-202 entries · 40c30ad4/a688558e ADR-0514 · 7ebb7a8f/d63f9957/edc8ed19/19a69a58 ADR-0515 + links · d6d2e532 nested slot menu · 4f789121 ADR-0517 · fc183eba library bugs · 5b8aa3e0 research · 5ac7309a builtin→defaults · 45363619 single-instance PRD/TRD draft · 17143711 Hangul fix.

## Verification state
- 6fe885a3 (ADR-0513) + 57b68b76: QA PASS (1216 run). 57b68b76 review PASS (light) + fixes fbe95596 review PASS.
- d6d2e532 nested menu: review full PASS (3 rounds, codex + Claude); fc183eba library bugs: review deep PASS (3 rounds); 5ac7309a rename: review deep PASS; 17143711: check-hangul + LibraryListPane 86/86. 「미커밋」 none. 「게이트 미통과」: d6d2e532, fc183eba, 5ac7309a, 17143711 — QA not passed (q5 + mutation + GUI pending).
- Unverified, never run: GUI scenes (nested menu hover/diagonal/keyboard; narrow-slot drag; New→Enter focus, Ctrl+F, held Enter) — list in .review/s25-code/qa-1217b-brief.md.
- Re-run QA: /engram-qa with .review/s25-code/qa-1217b-brief.md (update HEAD).

## Failed approaches (do-not)
- Running QA in the main tree while a coder builds there — concurrent cargo runs made case09 stall at block 98.
- A worktree with system core.autocrlf=true — lib_unit `the_destroyed_arm_hands_every_label…` fails on CRLF; use core.autocrlf=false.
- Single-instance design with a stored `editing` role and auto hand-over kept producing ordering cases; derived editor + detail_only mark + claims converged — continue from that model.
- A coder brief listing only 3 call sites for the editable built-in — real scope ~20 sites in 9 files; do not brief it as a small change.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -16`

## Decisions
User:
- New content의 라이브러리 1-4 배치 · 상황: 메뉴 7줄 평면, ADR-0065가 하위 메뉴 한 단계로 제한 · 선택지 Library 한 줄(빈 번호로 열기) ★ / 두 단계 중첩 · 고른 것 「Library 는 안으로 한단계 들어가야지.」, 「일단 Library는 한댑스 만들라니깐.」 · 추천과 갈림 · 근거: 「일단 컨텐츠 메뉴가 많아지면 안좋잖아. 뎁스가 하나 있어야 되는거 아님?」
- 기본 제공 원본·수정본 폴더 · 상황: TRD 보류 11, 서버 작업 막힘 · 선택지 원본 `defaults\` + 수정본 `data\built-in\` + 해시 기록 ★ / `data\defaults` · 고른 것 「그렇게해」 · 추천과 같음 · 근거(Claude): 업데이트가 data 밖만 덮어씀, Blender·PortableApps 관례
- 여러 창 저장 안 한 수정본(보류 23) · 상황: 리뷰 4회 경계 사례 계속 · 선택지 (a) 공유 / (b) 처음 연 창 ★ · 고른 것 「일단 음.. 프리셋은 창 1개로 제한하는게 좋을것 같은데. 이걸 좀 공용화로 해서 어떤건 1개이고 어떤건 푸는걸 해야될듯? 내말은 같은 프리셋 말하는거 1,2,3,4는 각각 되야지」 · 추천과 갈림
- 이미 열린 대상을 다시 열 때 · 상황: 라이브러리 번호는 이미 그 자리를 보여 줌 · 선택지 이미 열린 곳으로 이동 ★ / 알림 · 고른 것 「포커스가 가는게 맞아 보이는데? 근데 그 포커스? 처리를 어떻게 할거? 관행 뒤져봐. 알림은 아닌것같고.」 · 추천과 같음
- (묻지 않음) 한 곳에서만 열기 공용화 · 선택지 없음 · 고른 것 「어쨋든 공용기능이니깐 다른데도 쓸 수 있도록 공용화하고」 · 추천과 —
- TRD 통과 후 구현까지 · 상황: CLAUDE.md는 TRD 뒤 사용자 결정 요구, 자리 비움 · 선택지 확인 없이 구현 ★ / TRD까지만 · 고른 것 「알아서 구현까지 진행해.」 · 추천과 같음
- (지적) 「야 아직 대답 안끝난것같은데 뭘 계속작업해 뭐 하고있는거야」 → 백그라운드 결과는 질문 사이에 끼우지 않고 모아서 보고
- (지적) 「음? 그래서 어떻게 하겠다고 기본안이 뭐야? 지금 쟁점이 폴더를 어디다 두냐인거잔항.」 → 쟁점(폴더 위치)을 표로 먼저 제시
Main (Claude): ADR-0514 child rows keep "Library 1-4" titles (bare numbers read poorly in the accessibility tree); 300 ms submenu close delay + key capture cancels ancestor timers; ADR-0517 save-what-is-drawn (reverses the step-13 brief's keep-saved-preference); T-83 30 s timeout NOT listed as known failure (a fan-out stall regression prints the same); T-202 exit = bring 5b8b658f from feat/pc-link-followups; window-wide capture listeners end a pending New on input in another slot; folder rename keeps Rust identifiers (find_builtin_dir, BUILTIN_DIR); single-instance: oldest-selection editor rule (writer's deviation from window order, accepted), detail_only mark, claims, F2 not implemented (memo row 163 「유저들이 알아서」).
Open: questions 1-5 above; T-219 (12) renumber T-215/216/217 at master merge; edition 2 waits for feat/agent-harness-plugins; T-221 small-space rules not started.

## Unfixed recommendations (list, not stockpiled)
- Name field: each keystroke re-sorts the list (unmeasured). A field that declined focus closes on Tab (rare). Sibling submenu containers would overlap 300 ms (none exist). setLayout failure after a drag only logs.

## References
- ADR-0514, 0515, 0517; docs/process/S25-preset-library/trd.md §5-4 11a (6) and §2-4; prd-single-instance.md / trd-single-instance.md; docs/research/reopen-focus-existing-item-2026-12-17.md; .review/s25-code/{qa-1217b-brief.md, single-instance/, builtin-edit/, menu2-review/, libbug-review/}.
