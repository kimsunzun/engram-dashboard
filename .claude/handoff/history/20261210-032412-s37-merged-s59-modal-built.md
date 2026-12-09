# Handoff: S37 merged to master; batched questions all decided; S59 shared modal built on its branch (QA partial, GUI not run); S37 follow-up implementation not started

## Know first
- User is Korean, wants short replies, conclusion first, no coined words; asks for HTML when talk gets abstract (but prefers pointing at the existing mock `.claude/explain/2026-11-27-pc-link-ui.html` sections over new pages).
- The user went to sleep at ~01:40 (「자러가게」); away mode — 🌙 announced at 60 %. This save is at the end of a unit (S59 committed), remaining work is large.
- **origin/master moved** to d0a9e1aa (another session merged S61 "conventions first in CLAUDE.md"). Branch `v0.5.0/feat/pc-link-followups` also edits CLAUDE.md (Language: English UI copy rule) — expect a CLAUDE.md conflict when it takes master.
- This is the company PC (company-pc rules loaded). Home two-PC tests stay deferred (recorded as unverified in docs/unverified-tests.md).
- Codex is usable; spread calls. Worktree QA builds go on I:, one cold build at a time.

## One-line state · next first action
S37 merged into master (f3d21e67). S59 shared modal is committed and pushed on `v0.5.0/feat/shared-modal` (91bb5c9e) with QA PARTIAL (GUI not run) — **not merged to master**, waiting for the user's GUI check or "skip". Next first action (proposal): ask the user to run the three S59 GUI rows in docs/unverified-tests.md (or say skip) → then merge S59 to master (take master first: it moved) → then start the S37 follow-ups on `v0.5.0/feat/pc-link-followups` with /engram-implement.

## Repo state (measured 20261210-032412)
- Main worktree I:/Engram/apps/engram-dashboard: branch `v0.5.0/feat/pc-link-followups` == origin (29694bcc, branched from master f3d21e67). Untracked: .claude/explain/ (mocks; keep). src-tauri/bindings EOL-only noise restored.
- I:/Engram/apps/engram-dashboard-wt-modal: `v0.5.0/feat/shared-modal` == origin at 91bb5c9e (S59 work folder docs/process/S59-shared-modal). Branch took master f3d21e67, not d0a9e1aa yet.
- Probe worktree I:/Engram/apps/flake-probe (detached bd043b0d, uncommitted instrumentation) + target I:/Engram/apps/flake-probe-target — made by the flake debugger; remove with recycle.sh + git worktree prune when no longer needed (ask the user? it is scratch made this session — safe to recycle).
- Removed this session: worktree engram-dashboard-wt-checklist (recycled, branch kept, user OK).
- "0 unpushed" is not claimed for this handoff commit itself.

## Verification state
- S37 merge: merge commit 7b893574 + test fix bd043b0d + flake fix ea26d379 → CI green on ea26d379 (run 48347215487); merged with commit-tree (handbook), pushed master f3d21e67.
- Flake fix ea26d379 (two peer-runtime tests): **review pending (small-fix path)** — bundle into the next code review. Root cause reproduced with delays (6/6, 7/8 → 0/6).
- S59: PRD+TRD review full PASS round 4; code review full — Claude FIX→wording fixed, Codex PASS round 3 (session 01a25bce-8de5-7392-8e09-32f627d4fe41, last tokens used 157,850); QA PARTIAL: full regression PASS (Rust 8139, frontend 3379, gates 34/34, bindings same), mutation 2/2 killed; **GUI not run**. Rows added: docs/unverified-tests.md (S59 ×3, on the S59 branch). TRD S59 Implemented. Completion criterion open: if showing main from minimized/tray delivers no focus/visibility to the page, the shell must send an activation event (TRD S59).
- Re-run: frontend `npx vitest run src` + `npx tsc --noEmit` in the S59 worktree; full regression per .claude/skill-bindings/qa.md.

## Failed approaches (do-not)
- Do not commit a merge from the index alone after a worker resolved conflicts — the worker's last fix (layout_apply.rs) was unstaged and the merge commit missed it (fixed by bd043b0d). Check `git status` for unstaged files before committing a merge.
- Do not trust `gh run rerun --failed` as a fix for a flake — the second attempt failed the same test.
- Do not build a modal guard into each button (review: one missed button is a hole) — enforce at the modal boundary (ADR-0484).

## Resume command
`git -C I:/Engram/apps/engram-dashboard log --oneline -5 && git -C I:/Engram/apps/engram-dashboard-wt-modal log --oneline -3 && git -C I:/Engram/apps/engram-dashboard log --oneline -3 origin/master`

## Decisions
User decided:
- S37 merge timing · 상황: real two-PC tests not run, needs home network, switch off by default · 선택지 test first then merge / remaining work then merge, tests as unverified ★ · 고른 것 「일단 음.. 남은일을 먼저 처리하고 푸쉬하면 되지 않음? 문제가 될만한건 아니잖아.」 · 추천과 같음
- Q1 method rows · 상황: switch instant + field Apply, page-wide lock had no precedent · 선택지 A page lock / B row lock / C batch / D switch commits value ★ · 고른 것 「그냥 C로 하면서 적용 누르면 되는거아냐? 닫으면 버리겠습니까 띄우고 적용 안되는거고」 · 추천과 갈림
- (묻지 않음) research before deciding Q1 · 선택지 없음 · 고른 것 「B같이 하는걸 본적이 없는것같은데? 리서치 해봐.」 · 추천과 —
- (묻지 않음) explain with HTML / point at existing mock · 선택지 없음 · 고른 것 「이거 html 보면서 얘기해야겠는데?」 then 「기존에 한번 전체적으로 나왔었잖아 거기서 어디 부분이라고 얘기하면 되는거 아님?」 · 추천과 —
- Q2 approval popup input · 상황: engage rule had holes, browsers use a delay only · 선택지 1 s ignore ★ / keep engage rule · 고른 것 「ㅇㅇ 입력 1초동안 무시하면 될것같긴한데 이것도 공용팝업 옵션? 같은 느낌으로 하면 될것같은데? 다른곳도 쓰이게」 · 추천과 같음 · 조건: 「다른곳도 쓰이게」
- (묻지 않음) build the shared popup system now · 선택지 없음 · 고른 것 「ㅇㅇ 공용팝업 시스템 만들어. 저쪽에서 좀있음 이것저것 구현 들어가는데」 · 추천과 —
- Merge order · 상황: modal base lived only on S37 · 선택지 S37 to master first ★ / S59 on old master · 고른 것 「ㅇㅇ 알아서 하고 다음얘기 꺼내」 · 추천과 같음
- Q6 add dialog on link drop · 선택지 [Close] only ★ / add [Cancel] · 고른 것 「ㅇㅇ 알아서 하고 다음얘기 꺼내」 · 추천과 같음
- Q7 UI copy · 상황: ~15 drafted strings, particle bug · 선택지 confirm as is ★ / change some · 고른 것 「일단 한글은 놔두고 영어로 쭉 쓰다가 한글로 나중에 한꺼번에 작업하던지. 영어문구는 무조건 관례 참조해서 AI 스럽지 않게 문구로 하고」 · 추천과 갈림
- Q8 incoming attempts · 상황: card+popup machinery kept drawing review findings, Syncthing uses a non-modal notice · 선택지 A card+popup / B rows only ★ · 고른 것 「B이면 되긴하는데」 · 추천과 같음
- Q9 add dialog re-hold · 선택지 drop re-hold on ID change/box move ★ / keep · 고른 것 「ㅇㅇ 알았어. 그렇게해.」 · 추천과 같음 · 근거: 「추가팝업이 나왔다는건 사용자가 보고있다는 얘기니」 · 조건: 「심플하게」
- Q11 checklist Quit row · 선택지 end only the app process ★ / keep · 고른 것 「ㅇㅇ」 · 추천과 같음
- O22 tray-only launch · 상황: no UI built, Bitwarden/KDE Connect show a standalone prompt · 선택지 OS dialog ★ / open window + in-app popup · 고른 것 「os 팝업으로 가면 될듯.」 · 추천과 같음
- O20 "Deny & don't ask again" · 선택지 tracking item only ★ / keep as is, nothing tracked · 고른 것 「음? 지금 기능으로 괜찮지 않음? 막되 재시작하면 푸는거?」 · 추천과 갈림 · 근거: restart clears it
- Q17 remove wt-checklist · 상황: branch merged, clean · 선택지 remove ★ / keep · 고른 것 「지울건 지우면 되는데」 · 추천과 같음
- (묻지 않음) find the flaky tests' cause · 선택지 없음 · 고른 것 「테스트 간헐적으로 실패하는건 원인 확인해봐.」 · 추천과 —
Claude decided:
- Q10 ADR-0474 → Accepted; settings.open --tab optional (ADR-0462 d3 amend) — internal. Not yet written as ADR edits (to do on the follow-up branch).
- Q16 rest: O1 25 s kept (≥ CONNECT_TIMEOUT 20 s); O21 not-paired retries use the 2 s→60 s redial; O23/O24 copy made truthful; computer name announced by default kept; peer.redial no extra limit.
- Races T-204–T-207, flakes T-200/T-202/T-203, the seven unfixed U4 권장: fix (project rule: root-cause fixes, no workaround options). Tracking T-208–T-211 added.
- Tracking renumber on merge: S37's T-190..T-198 → T-199..T-207 (as the earlier merge did). Catalog generation: master's window.unloadAll → 31.
- S59 scope narrowed after review: guard only on approval popup + restore question; PC dialogs keep their own holds; guard holds every button, Esc, backdrop; no layout-move hold; focus return stays with hosts (ADR-0484).
- S59 not merged to master while QA is PARTIAL (GUI) — gate-passed code committed on its branch.
Open (blockers / to ask):
- S59 GUI rows (3) or "skip" → then merge S59.

## S37 follow-ups to build (branch v0.5.0/feat/pc-link-followups; decisions in docs/process/S37-multi-daemon/trd-pc-link-ui.md §7 "Batched questions decided 2026-12-09")
1. Method rows: batch Apply (checkboxes for method toggles, one Apply/Undo for the section, discard prompt on close; master switch stays instant).
2. Incoming attempts: rows only (remove card + popup + approval-seam route for incoming).
3. English copy rewrite by convention (worker cites apps/style guides); particle helper for 을/를 · 으로/로; O23/O24 wording.
4. ApprovalPopup already moved to the shared modal in S59 — the follow-up branch must take master after S59 merges.
5. Root-cause fixes T-204–T-207; flakes T-200, T-202, T-203; seven U4 권장 (list in the previous handoff history 20261209-002231, batched question 13).
6. ADR edits: ADR-0474 Accepted, ADR-0462 d3 amendment, ADR-0468 tray-only (O22) note.
7. Review the small fix ea26d379 together with the next code review.

## Stop conditions
- Before merging S59 to master: the user's GUI check or "skip".
- Before any home / real-network test: wait for 「테스트하자」 at home.

## Reference paths
- docs/process/S59-shared-modal/{prd,trd}.md · docs/decisions/0484-* (S59 branch)
- docs/process/S37-multi-daemon/trd-pc-link-ui.md §7 (decisions) · docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md
- docs/unverified-tests.md (S59 GUI rows on the S59 branch; home rows)
- docs/tracking.md T-199–T-211
