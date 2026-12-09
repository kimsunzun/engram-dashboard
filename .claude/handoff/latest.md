# Handoff: S25 library screen — spec-brief review finished (figures 1–12); next = HTML cleanup pass + two main-owned checks, then PRD/TRD sync

## Know first
- **Branch `v0.5.0/feat/library-screen` is local only — never pushed.** Upstream is origin/master; measured 38 ahead / **376 behind** (origin/master moved a lot since the last handoff's 216). Merge or rebase origin/master before any code work.
- Still the **design stage** (CLAUDE.md: user decision → TRD → user decision → code). No code written for S25.
- **All screen decisions of this review are in `docs/process/S25-preset-library/screen-decisions-log.md`** (one line each, with the user's words). PRD/TRD are synced only up to the 12-05 OD1–OD11 fold; everything dated 12-06..12-10 in the log is NOT in prd.md / trd.md yet. Several entries explicitly reverse PRD lines (R15 order and card content, R31 inline remark, R37 dimmed notice, R15 agent link "open it", the 10-17 "both reference groups expanded").
- **User standard (firm):** user-visible behaviour must rest on a convention found in source code or official docs, researched before showing; memory is not evidence. Answer the question asked first; do not jump to the next item before the current one is closed (the user called this out twice this session). Draw (HTML/ASCII) when the user asks how something looks.
- **New premise (user):** an agent runs fine with no presets (built-in default only); people who don't use presets must feel no friction — no prompts, nags or warnings caused by having no presets.
- **Sharing rule (user, repeated):** anything used in more than one place is one shared component/manager with per-use options — never per-feature copies (floating placement, find-and-focus by last-focused slot, confirm dialog incl. "Do not ask me again", the editor component's read-only/no-card modes).
- wt3 (`v0.5.0/feat/agent-harness-plugins`, S52, not merged): backend → harness (ADR-0448), harness ids from `harness.list` (ADR-0441), shared bottom-right background popup (ADR-0452). Checked this session: **terminal mode is NOT ACP** (manifest `[agent_harnesses.terminal]` + plugin `materialize()`, static capabilities); only chat mode learns capabilities from the live ACP `initialize` (S52 `trd.md` §3.3, `trd-acp-bridge.md` §2 item 19, §5).

## One-line state · next first action
Screen review of spec-brief.html is complete (figures 1–12 all discussed). **Next:** (1) one HTML cleanup pass in spec-brief.html for decisions not drawn yet (list below) — delegate to a fresh worker-senior; (2) main-owned checks: launch-notice popup timing convention (~12 s, hover pause) and the restore-name suffix "(2)" vs ADR-0386 "(1)" — research then align; (3) PRD/TRD sync with the decisions log in one pass (delegate), then TRD review → user decision → code (after merging origin/master).

Not drawn yet in spec-brief.html (decided, from the log):
- row-hover 🔍 removed (figure 5 scene 14 label/row; figure 7 callout 4; figure 12 command table "🔍");
- block window rows: no detail card (single click selects, double-click goes to the library);
- editor-row card header = name + × only (no Graph); library right pane keeps Graph;
- markdown body shows front matter raw in a grey code box at the top, markdown rendered below (comparison `.claude/explain/2026-12-10-skill-frontmatter-display.html` option B);
- broken file in a card/pane = raw text with the failing line marked ⛔ in the gutter (card does not repeat the problem text);
- ⇐ tooltips "Add selected skill/instruction/…", disabled "Select a skill in a library slot first";
- figure 4 (built-in/default) right pane is an info summary although PRD says a preset opens the edit area — align to the edit area;
- figure 12 command table: add the shared parts (floating placement, find-and-focus, confirm, "Reset 'Do not ask me again' choices").

## Repo state (measured 2026-12-10 02:26)
- Worktree I:/Engram/apps/engram-dashboard-wt1, branch `v0.5.0/feat/library-screen`, HEAD `805e1d68` (+ this handoff commit), upstream origin/master, 38 ahead / 376 behind.
- Committed this session in 805e1d68: spec-brief.html, screen-decisions-log.md, 6 research reports (docs/research/*-2026-12-09/10), 3 comparison pages in .claude/explain/.
- Uncommitted: none of ours. Untracked not ours: `.claude/explain/2026-11-14-living-reference-structure.html`, `.claude/explain/structure-viewer-mockup.html`. `src-tauri/bindings/*.ts` line-ending noise is not ours.
- Backups (scratchpad, gone next session — not needed, the commit holds the result): spec-brief.before-content-pane.html, spec-brief.before-fig6.html.

## Verification state
- Docs only (spec-brief.html, decisions log, research). No build, no tests. Each HTML change was checked by isolated headless Edge screenshots (workers) plus main spot checks of figures 2, 5, 6.
- Not verified: block window as an OS window (placement/DPI/z-order — QA item, not a design issue); "7 rows" cap and "64 KB" cap are main's numbers, not peer numbers; light/e-ink values for the new row-state variables (worker used approximate light values; e-ink none); Radix exposing available height for the full-height card (to check in TRD); whether a "focus slot" shell command already exists.
- Re-check: open `docs/process/S25-preset-library/spec-brief.html`; screenshot: `"C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe" --headless=new --disable-gpu --hide-scrollbars --virtual-time-budget=5000 --window-size=1100,30000 --screenshot=<png> file:///<path>` (isolate a figure by a temp copy that hides the others).

## Failed approaches (do-not)
- Moving on to the next item / next figure before the user closed the current one; recording an ambiguous reply ("흐리게만 두고") as a decision on a different topic — the user objected; the wrong log line was removed.
- Applying a decided-but-unannounced change without telling the user first (row-state colours) — announce, then apply.
- Proposing from memory (Unreal behaviour etc.) — always mark unverified or research first.
- Long answers that bury the answer; misreading "툴팁" (the user meant the editor pane / detail, not a hover tooltip) — ask with a scene if unsure.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -5 && start docs/process/S25-preset-library/screen-decisions-log.md`

## Decisions
User (full lines with the user's words in `screen-decisions-log.md`):
- 물은 것 · 상황: ⇐ meaning unclear to users · 선택지 없음 · (묻지 않음) ⇐ tooltip · 고른 것 「<= 이거 사람들 이해 못갈 수 있으니 호버? … 간단한 툴팁같은거 보여주면 좋을것 같네」 · — · 근거: 사람들이 이해 못할 수 있음 · 조건: 문구는 「AI스럽지 않게 알아서」
- 물은 것 · 상황: section-header 🔍 filters another slot, no peer precedent found · 선택지 제거 ★ / 유지 · 고른 것 「돋보기는 삭제될거고」 · 같음
- 물은 것 · 상황: row-hover 🔍 duplicates double-click · 선택지 제거 / 유지 · 고른 것 「돋보기는 뺀다고치고」 · —
- 물은 것 · 상황: library pane showed info only, editor card proposal showed full body · 선택지 둘 다 본문 ★ / 둘 다 정보 · (묻지 않음) 정보 대신 내용 · 고른 것 「본문을 맨 아래로 하라고. 대신에 위에 내용을 간소화 하던지 아니면 줄을 좀 절약하던지.」 · 갈림 · 근거: 「내용이 위에있으면 나머지들은 무조건 보기 힘든데 나머지가 위에있으면 내용도 볼수 있는거잖아」
- 물은 것 · 상황: references summary link scrolling down in the card · 선택지 요약 링크 ★ / 안 함 · 고른 것 「저거 누르면 내려가는건 좀 오버임」 · 갈림 · 근거: 오버
- 물은 것 · 상황: card short when the pressed row is low · 선택지 누른 줄 맞춤 + 위로 밀기 ★ / 위아래 고정 · 고른 것 「누른쪽하고 위아래 상관없이 최산단에 보여주면 될듯?」 · 갈림
- 물은 것 · 상황: expanding Presets/Agents/Files pushes the body · 선택지 아래로 밀고 긴 목록 7줄 제한 ★ / 탭 · 고른 것 「ㅇㅇ 저렇게 하는게 좋아보이네.」 · 같음
- 물은 것 · 상황: row states drawn darker than before · 선택지 예전 배경색 ★ / VS Code 값 유지 · 고른 것 「ㅇㅇ 업계 평균으로 해.」 · 갈림 · 근거: 「이건 나중에 보고 수정하면 되니」
- 물은 것 · 상황: placement rule needed by card, popovers, tooltips, menus · 선택지 없음 · (묻지 않음) floating placement 공용화 · 고른 것 「그거 공용룰로 하는게 좋을듯? … 재각각 구현하지말아.」 · — · 조건: 「완전히 같은 룰로 한다기보다는 기능을 추가하던지 뭘하든지 공용화가 되야된다는거.」
- 물은 것 · 상황: card must close on Esc · 선택지 없음 · (묻지 않음) Esc · 고른 것 「esc 누르면 툴팁 닫혀야되는거 알지? 단축키 시스템하고 연관이 되야되지만」 · —
- 물은 것 · 상황: agent name link when the slot is not open · 선택지 열려 있으면 포커스, 없으면 트리 줄 선택 ★ / 새로 열기 · 고른 것 「그대로 가면 될듯.」 · 같음 · 근거: 「구현 복잡한데 그렇게까지 하지 않아도 되고」
- 물은 것 · 상황: "last touched" used by graph, ⇐, moves, agent link · 선택지 없음 · (묻지 않음) 마지막 슬롯 공용화 · 고른 것 「그 마지막으로 만진거? 그거 공용화 가능함? … ㅇㅇ 그렇게 하고」 · — · 조건: "last" = last focused slot of that kind
- 물은 것 · 상황: several confirms with "Do not ask me again" · 선택지 없음 · (묻지 않음) 확인 창 공용화 · 고른 것 「공용 팝업에 돈쇼 어게인도 공용화 잘 시켜서 코드 여러벌 만들지마.」 · —
- 물은 것 · 상황: per-confirm Settings toggles would bloat Settings · 선택지 리셋 버튼 하나 ★ / 확인 창마다 토글 · 고른 것 「ㅇㅇ 전체 초기화로 가면됨.」 · 같음 · 근거: 「설정에 옵션이 엄청 많을거 아냐」
- 물은 것 · 상황: detaching built-in/default loses Engram guide and control channel · 선택지 확인 창 ★ / 안 함 · 고른 것 「그냥 메세지 나온다고 구현이 빡센게아니니 넣는것도 맞아보이고.」 · 같음 · 근거: 구현이 쉬움
- 물은 것 · 상황: codex terminal cannot load instructions/skills, shown as grey ⓘ · 선택지 ⚠ / ⓘ · (묻지 않음) ⚠로 · 고른 것 「노란색 느낌표가 더 명확할것같은데」 → 「codex 터미널은 항상 보이게 하는게 맞는거잖아.」 · — · 근거: 더 명확함, 항상 보여야 함
- 물은 것 · 상황: claude-only settings on a codex agent · 선택지 ⚠로 맞춤 ★ / 흐리게만 · 고른 것 「이건 의도한건데 느낌표가 있어야되는거야?」 · 갈림 · 근거: 의도한 것
- 물은 것 · 상황: dimmed rows had an inline remark · 선택지 툴팁만 / 줄 옆 설명 · (묻지 않음) · 고른 것 「옆에 붙을 이유가 없어. 흐리니깐 비활성이고 이게뭐지 호버하면 내용을 추가적으로 설명해야지.」 · — · 근거: 흐림 = 비활성
- 물은 것 · 상황: expanded nested preset drawn as a simple list vs PRD same-layout · 선택지 간단한 목록 ★ / 칸 구분 · 고른 것 「간단한목록이 맞다고 생각되긴하는데」 · 같음 · 조건: 두 번 구현하지 않기 (same component, read-only mode)
- 물은 것 · 상황: presets changed on a running agent apply at next launch · 선택지 흐린 안내 한 줄 ★ / 안 함 · 고른 것 「왜띄워? 프리셋이 실행중에 바꾸는건 당연히 다음번에 실행되는건데」 · 갈림 · 근거: 당연함
- 물은 것 · 상황: agent slot applies changes at once · 선택지 되돌리기 / 안 함 ★ · 고른 것 「뭔지 몰라도 그냥 빼」 · 같음
- 물은 것 · 상황: block window purpose is fixing a blocked launch · 선택지 카드 뺌 ★ / 카드 유지 · (묻지 않음) · 고른 것 「일단 카드가 뜰 필요는 없고 그냥 더블클릭하면 이동하는것만 넣을까? … 일단 그렇게 하자.」 · 같음 · 근거: 「카드란게 세부 내역인거잖아」 · 조건: library editor and agent slot keep the card
- 물은 것 · 상황: the editor-row card had no Graph button · 선택지 넣기 / 우클릭만 · 고른 것 「13번에 레퍼런스를 어디다 넣는다는거? 그냥 우클릭메뉴에 있으면 되는거잖아.」 · — · 근거: 우클릭 메뉴에 있음
- 물은 것 · 상황: SKILL.md description lives in front matter, hidden by rendering · 선택지 표 ★ / 원문 그대로 / 숨김 · 고른 것 「그냥 다른 룰하고 동일하게 파일을 그대로 보여주면 될것같은데?」 · 갈림 · 근거: 다른 룰과 동일
- 물은 것 · 상황: trash Restore is reversible · 선택지 확인 / 안 함 ★ · 고른 것 「아 윈도우 휴지통도 그냥 복원되네. 관례로 가자.」 · 같음 · 근거: Windows 휴지통 관례
- 물은 것 · 상황: many users won't use presets · 선택지 없음 · (묻지 않음) 프리셋 없는 실행 전제 · 고른 것 「일반적으로는 프리셋없이도 실행된다느걸(디폴트 빼고) 전제해야됨.」 · — · 근거: 「유저들이 프리셋 시스템을 활용하지 않는 경우가 많을것같아서」
- Also (details in the log): figure 10 delete dialog without "Do not ask me again"; reference-graph link uses the shared last-focused rule; Files list click = body shows that file, double-click = external; working-folder lock kept; no Graph needed beyond the pane; launch-notice timing and "(2)" suffix delegated to main (「알아서」).

Main (Claude):
- Delegation: research to worker-scout-sonnet (6 reports), drawing to worker-senior; the long-running drawing worker was replaced by a fresh one past ~270k context.
- Read-cost guards for the content pane: read on selection only, ~200 ms debounce + keep old 100 ms (Dolphin source), drop stale results, 64 KB cap + "Open in editor" (cap number is main's).
- Shared parts placement: find-and-focus + last-focused record in the shell layout manager (`ViewManager`, `src-tauri/src/layout/`, generalising `reference_graph_last_touched`), exposed as a shell command; floating component in `src/components/ui/` wrapping the Radix positioning already in use.
- Esc closes the card only while focus is in the editor/card, never from a focused terminal (Esc = interrupt there); the keybinding registry (`src/commands/keybindings.ts`) needs a focus/when condition — TRD item.
- Theme coverage: every S25 state cue gets dark/light/e-ink values (e-ink needs non-colour cues) — TRD item.
- Broken parse in the card: raw text with ⛔ gutter mark on the failing line.

Open:
- main: launch-notice popup timing convention; "(2)" vs ADR-0386 "(1)" restore suffix.
- HTML cleanup pass (list above); PRD/TRD sync with the log (12-06..12-10); TRD steps 11/12a/13 still "Re-review needed"; built-in original vs editable copy folder layout/naming (still open from before).

## References
- `docs/process/S25-preset-library/screen-decisions-log.md` (all decisions), `spec-brief.html` (design page), `prd.md` (R15, R23, R24, R27–R31, R37, E1, E11, D7, D11), `trd.md`.
- Research this session: `docs/research/section-browse-button-and-use-selected-tooltip-2026-12-09.md`, `inspect-attached-item-content-2026-12-09.md`, `detail-card-references-placement-2026-12-09.md`, `library-pane-content-vs-info-2026-12-09.md`, `detail-pane-expand-without-shift-2026-12-09.md`, `dont-ask-again-reset-2026-12-10.md`.
- Comparison pages: `.claude/explain/2026-12-09-full-body-card-placement.html`, `2026-12-10-skill-frontmatter-display.html`, `2026-12-09-selection-focus-states.html`.
- Code anchors: `src-tauri/src/layout/` (manager.rs ViewManager, target.rs, reference_graph.rs), `src-tauri/src/state/` (saver.rs, restore.rs, schema.rs — library_views goes here), `src-tauri/src/settings/` (S21 settings core, ADR-0265), `src/components/ui/`, `src/commands/keybindings.ts`, `src/components/layout/RestoreModal.tsx` (existing confirm to fold into the shared one).
- wt3: `../engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/trd.md` §3.3, `trd-acp-bridge.md`.
