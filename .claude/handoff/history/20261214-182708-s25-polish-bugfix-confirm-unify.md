# Handoff: S25 edition-1 polish + bug-fix rounds committed; last commit 6fe885a3 (ADR-0513) needs QA; then user decisions (T-216 #1 pending)

## Know first
- User is present-mode (not away). User standards set this session: bugs are fixed without asking ("버그는 알아서 수정해"); if codex is unavailable, proceed with Claude reviewers only; report overall progress plainly (no internal step labels like "15a" without saying what they are).
- Nothing pushed. Branch is local-only for these commits. origin/master...HEAD = 43 behind / 121 ahead (measured 20261214-182708, before this handoff commit).
- QA known-failure list (.claude/skill-bindings/qa.md) now has T-202 and T-83 as LOCAL-ONLY known failures (user delegated the flaky handling). The asset-library agent_edit flake was made deterministic (57b68b76).
- QA workers stall when they hold one long foreground wait — brief them to use run-detached.ps1 with a quoted -Command and short polls.

## One-line state · next first action
**Next: re-run /engram-qa on HEAD 6fe885a3 (brief .review/s25-code/confirm-qa-brief.md — update HEAD/baseline to the commit; it also covers 57b68b76, review pending). The previous QA worker stalled before reporting.** Then continue the user-decision walk: T-216 #1 is asked and unanswered (library 1–4 in "New content" as four flat rows ★ vs a nested submenu that needs ADR-0065 changed).

## Repo state (measured 20261214-182708)
- Branch v0.5.0/feat/library-screen, HEAD 6fe885a3 (+ this handoff commit). Uncommitted: none of ours (untracked .claude/explain/*.html are not ours).
- Commits this session (oldest → newest): 48bd1f8b ADR-0503 · 39e476fc edition-1 polish (protocol 13) · 66a13147 tracking · 776a1803 T-202 diagnostics · 830f6d65 unverified rows · 2858e151 bug-fix rounds (ADR-0511) · dea35e56 library list pane · 68416ee3 tracking (tree vs search by design) · b3c7cf16 T-221 · 57b68b76 flaky tests + qa.md (review pending) · 449d5206 T-213 closed · 6fe885a3 ADR-0513 confirm.hidden unify (QA not run).

## Verification state
- 39e476fc..dea35e56: reviewed (deep/full, codex + Claude) and QA'd — PASS (last full QA on dea35e56's tree: FAIL only by an override for the unrelated asset-library flake; frontend 4360, mutation 2/2, GUI via CDP).
- 57b68b76: review pending (small-fix path); asset-library crate 1069 passed; launcherWiring 6/6.
- 6fe885a3: review PASS (Claude lead + codex, 2 rounds); QA NOT RUN (gate not passed). Coder ran lib_unit 1966, layout_commands 208, fmt, vitest 130, tsc.
- Unverified rows added: docs/unverified-tests.md (Menu key, OS tooltip, real wheel, tray Quit "Don't ask again" restart cycle, OS folder picker, block window foreground).
- Re-run QA: /engram-qa with .review/s25-code/confirm-qa-brief.md.

## Failed approaches (do-not)
- Do not let a QA worker wait in one long foreground call — it stalls (watchdog 600 s); also pass run-detached -Command quoted (an unquoted one never starts).
- A codex thread whose last "tokens used" > ~200k: start a fresh call with findings + delta instead of resume.
- adr.mjs new --no-git numbers from the local folder only — check the number across all refs first (0512 is taken on feat/pc-link-followups; ADR-0513 used).
- Library notice box: fixing visibility instance by instance looped 4 rounds — fix the rule (reveal the arrived item) at once.
- Raising MIN_LIST_WIDTH to fit the table squeezed side panes — rejected; table scrolls sideways instead.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -13`

## Decisions
User:
- (묻지 않음) 버그 처리 기준 · 상황: QA가 본 화면 문제를 사용자에게 고를지 물었음 · 선택지 없음 · 고른 것 「ㅇㅇ 버그는 알아서 수정하고 쭉쭉 진행해.」 · 추천과 — · 조건: 「버그는 알아서 수정해」
- (묻지 않음) codex 한도 시 리뷰 · 상황: codex 한도로 재리뷰 3건이 멈춤, Claude 대체 ★ / 회복 대기 · 고른 것 「codex 풀림 진행해. 근데 다음에 막히면 claude 만으로 그냥 진행해.」 · 추천과 갈림(이번은 대기) · 조건: 「다음에 막히면 claude 만으로 그냥 진행해」
- 작은 창에서 키보드 메뉴가 행을 가림 · 상황: 공용 배치 ADR-0498, 아주 작은 창만 · 선택지 그대로 둠 ★ / ADR-0498 수정 · 고른 것 「그대로 둬도 되는데 … 창이 작아졌을때 … 그런 것들이 일관화 되는게 좋을것 같아서」 + 「ㅇㅇ 트레킹으로 두고」 · 추천과 같음 · 근거: 작은 공간 처리가 화면마다 달라 일관화 필요 → T-221
- 불안정 시험 처리 · 상황: T-202·T-83·asset-library 시험이 로컬 부하로만 실패, CI 100회 중 실패 기록 없음 · 선택지 미상 · 고른 것 「다른사례 참조해서 이건 너가 알아서 처리하면 되고」, 「불완전 시험은 너가 알아서하고」 · 추천과 — 
- T-213 허용 목록 밖 파일 더블클릭 · 상황: 스킬 폴더 안 스크립트·exe, 내용은 상세 칸에서 봄 · 선택지 탐색기에서 위치만 ★ / Windows처럼 실행 · 고른 것 「일단 실행은 시키지 말고 폴더 경로 열기는 있으니깐 그걸로 윈도우로 이동시켜서 실행하면 되겠네」 · 추천과 같음
- T-212 다시 묻지 않기 · 상황: 기록이 confirm.hidden과 app.confirmQuit 두 곳으로 나뉨 · 선택지 한곳으로 공용화 ★ / 버튼이 둘 다 지우기 · 고른 것 「ㅇㅇ 공용화를 하면 되잖아. 한곳에 모은다는거잖아. 그리고 초기화는 옵션? 에 있는거고. 기존 저장되있는건 그냥 날리면 되고」 · 추천과 같음 · 조건: 「기존 저장되있는건 그냥 날리면 되고」
- (지적) 「그런 세세한걸 지시로 넣을 필요는 없음」 → handoff 보고 방식 피드백 행 기각
- (지적) 「15a 라는 스탭은 누가 만들라고 햇어? 차라리 그럴바에는 전체를 얼마 남긴지 펼치던가」 → 진행 보고는 전체 덩어리와 남은 양으로
- (지적) 「버그라는거지? 내가 선택해야되는게 아니고. 버그는 알아서 수정해」 → QA 화면 문제 4건을 묻지 않고 수정
Main (Claude): ADR-0503 (polish decisions d1–d10 applying PRD lines), ADR-0511 (bug-fix follow-ups), list pane keeps 160 px min and scrolls sideways (rejected 316 px min — squeezed side panes), tree-vs-search mount state kept by design (ADR-0400 d4/d7; coder's change reverted), T-216 (2)(3)(5)(7) keep / (4)(6) are bugs to fix.
Open — ask the user (one at a time, scene first): T-216 #1 (asked); T-217 preset editor 6 items; T-211; TRD §2-4 holds 4, 8, 11, 12, 15, 16 (likely settled by ADR-0513 — check), 18, 20, 23; T-212 (2) empty-value id-set; screen look (default pane split at 640 px, tree vs search mount state). T-219 (12) renumber T-215/216/217 at master merge.

## Not done / next work
- Fix T-216 (4) narrow-slot pane drag (save what is drawn) and (6) New → inline rename races — bugs, no need to ask.
- Edition 2 (file operations screen) waits for v0.5.0/feat/agent-harness-plugins (ADR-0452 / T-164) to merge.
- T-221 app-wide small-space rules: research first (sourced conventions), then a docs/reference conventions doc, then shared components.

## References
- docs/tracking.md T-212, T-213, T-216, T-217, T-219, T-220, T-221, T-202, T-83; ADR-0503, ADR-0511, ADR-0513; .review/s25-code/ (briefs, verdicts, polish-inventory.md, t220-inventory.md, flaky-research.md).
