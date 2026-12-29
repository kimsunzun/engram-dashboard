# S98 (a start without its working folder is refused) is built, reviewed and tested; next: the reason leaves the tree's row (decided), then master in and the merge

## What to know first
- **S98 is not in master.** Two things come before its merge: the change of the row decided last (below), and master, which moved by two merges (S90 library and tree keys, S92 Stop asks for terminal agents). The full CI run 52505673788 passed at 04ac09b70, before both; it does not count any more.
- **Do not delete anything under I:/engram-qa, I:/demo or Claude's session records until the user says so.** A question about a test tool that a QA worker compiled there on 2026-12-29 is open on the user's side.
- **QA workers must not compile and run helper programs of their own** (a window watcher, a starter on a hidden desktop) until the user has decided: one set off that question. .claude/skill-bindings/qa-verify.md (about line 169) still tells them to compile one with csc.exe, and a hook blocks Win32 calls from PowerShell; so write into every QA brief: CDP only, leave out what needs more and report it as not run.
- The repository is public: no real names, accounts or home paths in pictures and pages.
- A behaviour the user has to choose is explained with the situation first (who does what, what is seen), then the question; one question at a time.
- PC limits as before: one heavy run at a time, BelowNormal, --test-threads=4, VITEST_MAX_WORKERS=4. The daemon tests need CI's six --skip names, else a real claude starts.

## One-line status · next first action
- Status: nothing is half done, no worker runs, no app of ours runs.
- **Next: build rule R50** (docs/conventions/ui-rules.md; picture = docs/process/S98-missing-working-folder/reason-place-mocks.html, A) on this branch:
  - src/components/agent/AgentList.tsx: the spans with `data-agent-row-error` (own rows and the rows of other PCs, `ROW_ERROR_STYLE`) no longer show text. A refused start keeps ⊘ alone. Any other failed action (rename, duplicate, copy mail address, "may still finish") gets a small ⚠ at the right end.
  - The tooltip of the row: a short line, the path on its own line ("폴더를 찾을 수 없음" / "I:\demo\projA"); today it reads "작업 폴더 I:\demo\projA: 폴더를 찾을 수 없음". Texts = src/lib/launchText.ts, src/i18n. The hidden description for the keyboard stays.
  - docs/conventions/failure-reporting-conventions.md rule a says the reason stands at the spot: bring it in line. Fingers have no hover (ui-rules R43): look at what the phone shows for such a row.
  - Then small review, the page tests, pictures again: before-after.html shows the text at the right end and must be redone.
- Then merge origin/master in (conflicts: transport/pty.rs, tests/launch_kits_live.rs, ui-conventions.md, tracking.md), run the affected tests and both lanes, `node scripts/integrate.mjs start`, merge after the user's yes (asked, not answered).
- Then T-28 (proposal): the title reader it waited for is in master since e0754b73e. The letter waits as for a sleeping agent until the first title starting with `✳ `; measured, decided, not built (docs/research/claude-ready-for-a-letter-2026-12-29.md).

## Repo state (measured 20261230-010546; two handoff commits follow)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/fix/missing-working-folder at f696e1526, level with its origin, 6 ahead of and 30 behind origin/master (73ff139bf). No tracked changes; 167 untracked entries, old, of several sessions.
- S96 (mark of a blocked start) is in master (7e99cbc76). S93 and S94 too.
- Numbers used here: S98, ADR-0582, ADR-0583, T-374, R50, C59. T-375 was the largest T seen. Take new ones from all refs.

## Verification state
- S98 at 5fa22887e: QA PASS. agent 1779, asset-library 1169, daemon 1651 (six skipped), shell 2770, page 7343; two mutations caught; claude 2.1.354 and codex 0.180.0 lanes passed; the app in 12 scenes with an old and a new daemon. Re-run = .claude/skill-bindings/qa.md.
- After that only wording and docs changed (04ac09b70, f696e1526).
- Review: full, single family (the user's setting), PASS after three rounds.
- **Not verified:** a network share that does not answer; a chat agent refused while its runtime is still being installed (tests only); S98 together with the two new merges; rule R50 (not built).

## Failed approaches (do not)
- Snapshot with a temporary index: `GIT_INDEX_FILE` set before `git rev-parse --git-path index` gives the empty tree. Copy the index first, then set it.
- `mutate.mjs` in wt2: "marker scan before mutation: found" (old records under .claude/handoff). Use a detached copy of the commit.
- `powershell -Command "cargo build ... 2>&1 | ..."` ends with exit code 1 although the build is good; read the output.
- Clearing kept refusal rows at each caller: the rule stands at the registry writers (ADR-0583 decision 5).
- An own e-ink look for faded graph nodes: the user wants one implementation for all themes, and the fading stays.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -7; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline --first-parent HEAD..origin/master`

## Decisions
User:
- (묻지 않음) 작업 폴더가 없는 에이전트를 시작할지 · 상황: 지금은 홈 폴더에서 조용히 켜짐, claude와 codex 터미널도 같음 · 선택지 시작 안 함 ★ / 지금처럼 · 고른 것 「작업폴더가 없으면 시작하지 않는게 맞지 않음?」, 「ㅇㅇ 그렇게 하고」 · 추천과 같음 · 근거(Claude): 엉뚱한 폴더에서 명령이 실행됨
- (묻지 않음) 테스트 결과를 보여주는 방법 · 상황: 작업 폴더 수정의 결과 확인 · 선택지 없음 · 고른 것 「테스트한거 캡쳐하던지 html로 보여주던지 영상으로 보여주던지 어쨋든 결과 확인할 수 있게」 · 추천과 —
- 막힌 이유를 트리의 어디에 보일지 · 상황: 트리 폭 230px에서 이름과 이유가 모두 잘림, 되돌리기 쉬움 · 선택지 ⊘와 툴팁 ★ / 이름 아래 한 줄 / 툴팁과 알림 · 고른 것 「차라리 금지? 호버링 하면 간단하게 텍스트 하나 툴팁?」, 「어 추천으로 바꿔.」 · 추천과 같음 · 근거: 「에이전트 트리는 저렇게 넓게 안할텐데.」
- e-ink에서 관련 없는 그래프 노드를 흐리게 둘지 · 상황: 흐림을 쓰지 않는 e-ink 기준(ADR-0546)과 어긋남 · 선택지 굵은 테두리와 기울임 ★ / 흐린 채로 · 고른 것 「일단 그냥 흐린걸로 해도 될것같은데?」 · 추천과 갈림 · 근거: 「흐리다고 뭔가 이상한건 아닌데. 얼마나 흐리냐는 다른문제지」
- (지적) 「야 구현이 달라지면 안되잖아.」, 「어쨋든 공용으로 해결해야지.」 → 테마마다 따로 구현하지 않고 규칙은 하나, 테마에는 값만 둠
- (지적) 「음? 이건 그냥 버그 아니야?」 → 고친 프리셋의 ⊘가 남는 것을 결정 대기에서 버그로 옮겨 고침 (S96)
- (묻지 않음) 폰에서 출력이 밀릴 때의 동작 · 상황: 폰 앱이 아직 완성 전 · 선택지 지금처럼 ★ / 시간 제한 · 고른 것 「일단 폰 관련해서 화면 어떻게 해야될지는 다시 정해야될듯」 · 추천과 같음 · 근거: 「아직 폰쪽은 끝나지 않아서.」
- S96을 master에 머지할지 · 상황: 앱 확인과 CI가 끝나기 전에 답함 · 선택지 머지 ★ / 안 함 · 고른 것 「머지는 알아서해.」 · 추천과 같음

Claude:
- ADR-0582 (what the roster summary finds itself is not recorded as a failure) and ADR-0583 (the working folder; the rows of a refusal and the last failure are one record). Grounds and rejected alternatives stand there.
- LaunchOrigin removed: nothing read it any more.
- T-28: until the ready sign the letter is parked by the existing way, no time limit: an Enter sent then can answer an open trust question with "No, exit".

Open (ask one at a time):
1. The merge of S98, after R50 is built.
2. A chat agent that was refused for its folder and then started well: its ⊘ does not come back when it ends. Built so (recommended), marked decision pending; it is an exception to the user's decision of 2026-09-15 that a success does not erase a failure record (ADR-0202). If yes, the reviewer's follow-up applies too: a refusal without rows after "Preparing" (RuntimeFailed) could go the same way.
3. The helper programs of the QA (above): drop window measuring that CDP cannot do ★, or keep one tool in the repository with its source and hash. Then correct qa-verify.md. A row about it is in the engram-qa skill's feedback.md.
4. T-289 (agents after a daemon restart): waits by the user's word. T-349: with the phone's work. T-367 with T-374 (3) and (4): the launch-blocked window is to be looked at with the user.

## Left on this PC
- I:/engram-qa/s98-before (the old daemon for the "before" pictures), I:/demo/home (empty), sessions of claude and codex from the lanes. All stay for now, see the top.
- The recordings of the T-28 measurement: .claude/handoff/attachments/t28-claude-ready (untracked).

## Reference paths
- docs/process/S98-missing-working-folder/ (README.md, before-after.html, reason-place-mocks.html) · docs/decisions/0583-*.md · docs/research/failed-item-reason-in-a-tree-2026-12-30.md · docs/tracking.md rows T-28, T-374
