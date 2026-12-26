# S74 docs layout: conventions/ and workflow/ are in; next is removing docs/reference/

## What to know first
- The user is on a short fuse with this topic: answer the question first, look at the whole and not one name at a time, and do not chain tool calls while they are asking something.
- **Say before you commit or push.** The first commit surprised them (「뭘 커밋가지 마쳐」).
- **The docs standard they settled:** facts come from the code; a document is the map that saves scanning folders, plus what the code cannot say (why, rules, research). Pictures for people are drawn from the code, structure and flow only.
- Nothing of S74 is on master. Merging to master needs their approval.

## One-line status · next first action
- Status: `docs/human/`, `conventions/`, `workflow/`, the research index and the regrouped `docs/README.md` are committed and pushed on the branch.
- Next (approved): step 1 of "Left, in order" in `docs/process/S74-human-docs/README.md` — `docs/reference/architecture.md` → `docs/architecture.md`, `docs/reference/backend-capabilities.md` back to `docs/research/` (as `backend-capabilities-2026-09-21.md`, the name older records cite), fix every path, update ADR-0545 (its decision 8 still keeps `reference/`). `structure/` stays until step 2 folds it.
- Then step 2 (shrink `architecture.md` to an outline) and step 3 (redraw `docs/human/architecture.html` from the code). Steps 4 and 5 there need a question first.

## Repo state (measured 20261225-005219)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/docs/human-pages at 060182b4 + this handoff commit; 0 behind and 4 ahead of origin/master (88faf74b) before it; level with origin before it.
- No tracked changes. Untracked: old handoff attachments and .claude/explain/2026-12-23-tray-test-structure.html · 2026-12-24-tray-and-commands.html (earlier sessions).
- v0.5.0/fix/tray-test-followups (S72) is merged (88faf74b).
- Other open branches edit docs: v0.5.0/feat/library-screen touched 22 files under docs/ and v0.5.0/fix/approval-failure-box 2 (measured 2026-12-24). Moved files will meet them at the merge.

## Verification state
- Run: `npx vitest run src/util` 216 passed (before the last wording edits) · `npx tsc --noEmit -p .` and `cargo fmt --check` printed no errors · `node scripts/check-hangul.mjs` exit 0 · no broken md links in live docs · the pages rendered in English and Korean; the language button checked in jsdom.
- CI at save time: CI 060182b4 in_progress  51618774515 · CI 0c11b55e completed success 51598779386 — re-read with the resume command.
- Unverified: the full test suite and a Rust build (the code changes are comment paths only) · the edits after 0c11b55e had no reviewer · `docs/human/architecture.html` was never compared with the code beyond the daemon-lifetime lines · 238 of the 250 lines of `docs/research/README.md` were not compared with their reports · that the 27 Proposed preset-library ADRs are really implemented is a guess (미검 추정).
- Review of 0c11b55e: light, one reviewer, FIX with 3 must-fix items; all three are applied, not re-reviewed.

## Failed approaches
- `docs/guide/`, `docs/reference/` for rules, `docs/handbook/`, an `architecture/` folder: each was questioned by the user. Reasons are in ADR-0545 and the decisions below.
- Moving `backend-capabilities` into `reference/`: done in 060182b4, agreed to be wrong, to be undone in step 1.
- Drawing a picture page from `architecture.md` alone: that is how the wrong "quitting leaves the daemon running" line got in.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -6; gh run list -b v0.5.0/docs/human-pages -L 3; node scripts/human-docs-stale.mjs`

## Decisions
User:
- (묻지 않음) 사람용과 AI용 문서 구분 · 상황: docs 1,050여 개가 거의 AI용 영어 md, 관리하는 사람용 페이지는 지도 한 장 · 선택지 없음 · 고른 것 「ai시대에 인간이 볼 수 있는것하고 ai가 보는것하고 뭔가 구분해야될것같은데?」 · 추천과 — · 근거: 「인간이 보는건 그림이 대부분이어서 이미지로 샥 훓어볼수 있는 느낌?」
- (묻지 않음) 사람용 페이지의 언어 · 상황: 지도 페이지만 두 언어 토글이 있었음 · 선택지 없음 · 고른 것 「일단 사람용은 영어 한글 둘다 되게 하고(토글)」 · 추천과 —
- 사람용 폴더 이름 · 상황: 새 폴더, 나중에 바꾸면 링크를 고쳐야 함 · 선택지 guide ★ / 사람용임이 드러나는 이름 · 고른 것 「guide는 사람이 본다는 말이 약하니 확인해보고」 · 추천과 갈림 · 근거: 「guide 라고 하면 햇깔리잖아.」
- (묻지 않음) 사람용 페이지의 상세도 · 상황: 첫 시범 페이지를 그리기 전 · 선택지 없음 · 고른 것 「자세하게는 필요없고 그냥 구조 흐름? 정도만 알 수 있도록 하면 될듯?」 · 추천과 —
- (지적) 「공용 컨벤셔 ㄴ같은 느낌인데 레퍼런스 폴더가 맞냐고」 → 공용 규칙 7개를 reference/ 에서 conventions/ 로 분리
- (지적) 「일하는 절차가 핸드북이 맞다고 생각해?」 → handbook/ 을 workflow/ 로 변경
- (지적) 「내가 정리라고 했잖아. 그럼 전체에서 뭔가 이상한걸 봐야지」 → 이름만 보던 것을 docs 전체 점검으로 넓힘
- (지적) 「현재 짬뽕해서 넣었는데 뭔가 의미가 있음?」 → reference/ 유지안을 거두고 폴더를 없애기로 함
- (지적) 「근데 폴더까지 필요한거임?」 → architecture/ 폴더 대신 docs/architecture.md 파일 하나
- (지적) 「사람 보는거 만들때는 코드 보고 만드는거 아님?」 → 그림은 코드를 보고 그리고 개략도는 길잡이로만 씀
- (묻지 않음) 아키텍처 문서의 깊이 · 상황: architecture.md 가 함수 이름과 잠금 순서까지 담아 3주 남짓에 커밋 47개가 고침 · 선택지 없음 · 고른 것 「결국 아키텍처는 너가 볼거니깐 그냥 흐름만 알수 있도록.」 · 추천과 — · 근거: 「어쨋든 아무것도 모르면 폴더부터 훓으면서 비용 낭비니깐」
- 남은 정리를 정한 구조대로 진행할지 · 상황: reference/ 를 없애는 일부터 남음 · 선택지 진행 ★ / 안 함 · 고른 것 「ㅇㅇ 이대로 쭉진행하면 될것같은데」 · 추천과 같음 · 근거(Claude): 폴더 이름만 보고 내용을 알 수 있음
- 브랜치에 커밋하고 push한 뒤 핸드오프할지 · 상황: 40여 개 파일이 커밋 전, master 머지는 아님 · 선택지 한다 ★ / 안 함 · 고른 것 「어쨋든 알아서 하고 핸드오프해.」 · 추천과 같음 · 근거(Claude): 커밋 없이 넘기면 잃을 수 있음

Claude:
- `docs/human/` as the name — short, and EmpiricaAI/empirica uses it; dropped `for-humans/` (tiny repositories only) and a root `human-docs/` (a second docs place).
- `conventions/` and `workflow/` as the names — the files are already `*-conventions.md`; dotnet/runtime has `docs/workflow/`. Dropped `contributing/` and `guidelines/`.
- Rule files keep their names and rule numbers, because code comments cite them; `conventions/README.md` points dialogs, notices and waits to the right rules instead of merging files.
- Paths in ADRs, frozen TRDs and research reports were left as they were; `docs/README.md` "Moved folders" lists old → new.

Open (ask the user): a page of their 41 open decisions and 142 hand checks · `process/` → `specs/` · the 28 Proposed ADRs · `refactoring/` into `research/` (they split it off on 2026-08-23) · 42 tracked files in `_wip/` · whether task pages (PRD/TRD) should also be bilingual (proposed: Korean only, not answered) · whether the tray page's way of drawing is good enough to draw the other six.

## Stop conditions
- A detail in `architecture.md` has no matching comment at the code and you cannot tell whether it is still true: keep it and ask.
- Any merge to master.

## Reference paths
- `docs/process/S74-human-docs/README.md` (work order) · `docs/decisions/0545-people-read-docs-human-and-everything-else-under-docs-stays.md` · `docs/README.md` · `.claude/explain/2026-12-25-claude-reading-flow.html` (what Claude reads, in order — the user liked it)
