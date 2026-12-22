# Handoff: S25 — the three held items (editable built-in, shared draft, editor lock and ⇐) built, reviewed and QA'd; CI is red (T-226)

## Know first
- **CI on this branch has been red on every run since the first push (2026-12-19).** The local QA passes did not show it and main did not look until 2026-12-22. Do not call the branch green. Details = T-226.
- **Some codex must findings were closed by main as "known limits" without the follow-up question the review flow asks for** (T-227). Three of them do not fit the user's standard. The TRD lines say "PASS", but codex's last TRD verdict was FIX (relocate onto a preset with equal lists), closed the same way.
- User standards of this session: rare cases that do not become real bugs are passed over; a loss the person causes by their own two-view overlap, and can see, is a known limit (`.claude/skill-bindings/review.md` 「바꾸는 규칙」). Ask in on-screen terms, question first, no internal terms (「음? 뭔소리야」 several times).
- User's order of work: 「물어볼꺼 대답해서 하고, 다음에 체크리스트들 쭉 하면 될것같긴함.」, then 「음? 쭉 진행해」.

## One-line state · next first action
All three items are implemented and pushed. **Next: fix T-226** — `tests::the_destroyed_arm_hands_every_label_to_the_block_window_cleanup` in `src-tauri/src/lib.rs` searches `include_str!("lib.rs")` for `"\n                    }\n"`; normalise CRLF first, check other `include_str!` source tests for the same, push, read CI. Then T-227, then the four screen issues, then the checklist.
- CI error, verbatim: `panicked at src-tauri\src\lib.rs:788:18: the gate's end`. The CRLF cause is read from the code (「미검 추정」, not reproduced). `cargo test --workspace` stops at `lib_unit`, so later targets have never run in CI on these commits.

## Left to do
1. T-226 (CI), T-227 (second look at (a) refused write at editor teardown, (b) read from the daemon just switched to, (c) failed first draft_open).
2. Four screen issues from the 2026-12-19 QA, not started: second-level flyout covers the first menu when flipped; narrow slot clips the Name column; narrow detail pane shows editor rows icon-only; two rows with the same path highlight together. (Small-space rules = T-221; the 640 px split waits for it.)
3. Said and not done: ADR-0523 d1 "stays exactly as on disk" wording (the whole file is rewritten, so indent and comments change — ADR-0358); the ADR-0420 ↔ ADR-0523 link; TRD §2-4 holds 4 (same-name claude-tag and codex-tag skills in one preset = not a conflict; code not checked), 12, 15, 20 and T-212 (2) were told to the user as "defaults kept", the user did not object, not recorded as closed.
4. `docs/unverified-tests.md`: the checklist walk the user wants next; four new rows from this session (three need the tray, one the OS folder picker).
5. Integration: origin/master is 106 commits ahead (202 on this side); T-number collisions with master = T-219 (12).

## Questions waiting for the user (told once on 2026-12-20, no answer)
1. Large-catalog cost test of `preset.check` candidates (about 2,000 skills, artificial load) — needs approval (T-225).
2. "N unsaved" with every open library editor locked: now unlocks the chosen one; or open a new slot and keep the lock (T-225).
3. Refusing the shipped `defaults` folder and its editable copy as user library folders: keep or not (T-223, ADR-0532 d2 — the user had rejected reserved-folder refusals in ADR-0402).
Also main decisions marked 결정 대기: rough live mirror between two views (ADR-0525 d5); moving or renaming a well-known built-in file asks once.

## Repo state (measured 20261222-105641)
- Branch v0.5.0/feat/library-screen, HEAD 22613271, one commit ahead of origin before this handoff commit; origin/master...HEAD = 106 behind / 202 ahead. Uncommitted: none. Untracked: six `.claude/explain/*.html` (not committed by convention).
- Main commits: TRD 4d479576…8c430f59 · ADR-0524, 0525, 0532 · built-in e5110520, cc1a7de4, cf059c2d, 9df2bb9b, 3a0796ea, 13e0de4f, 6c3de6db · draft store cb730d00, c0b4cb6e, c44445fd, 03085fcf · draft front b5c57d72, 539da8ab · hint fix d26678f1 · lock and ⇐ 4d0de1b7, 8b2bd706, d5cb9649.
- `.review/` is git-ignored: verdicts, QA briefs and screenshots live only in this worktree.

## Verification state
- Built-in, QA of 6c3de6db: PASS — workspace 8508, front 4412, gates 34/34, both lanes, mutation 3/3, GUI six scenes (delete and agent creation went through the bus / escape hatch).
- Drafts, QA of 4e0ffcde: PARTIAL — workspace 8609, front 4449, mutation 2/2, GUI scenes 2–5; tray Quit (no question, final write, held quit) not run.
- Lock and ⇐, QA of 419295bd: PASS — workspace 8628, front 4470, both lanes, mutation 3/3, GUI eight scenes. Not run: the large-catalog measurement; restart was by forced kill.
- CI: FAIL (above); front and gates jobs green.
- Seen flaky, not solved: `c2_live_mid_turn_send_parks_and_delivers_after_turn_end` (90 s, twice in coding), `ws_e2e case09_slow_consumer…` (once), `LibraryListPane.test.tsx` "an action notice, a read failure and the not-searched lines share one box…" (under full load). All passed in the last QA.
- Re-run: `/engram-qa` with `.review/s25-code-c/qa-brief.md` (update HEAD, and drop its `core.autocrlf=false`).

## Failed approaches (do-not)
- Closing draft review findings one instance at a time: every round found new ones, on the old design and the new. Apply the user's standard first.
- Making the QA worktree with `core.autocrlf=false`: hides failures CI sees.
- GUI scenes that need the tray while the session is locked: cannot be driven — check the lock first, make them checklist rows.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -8 && gh run list --branch v0.5.0/feat/library-screen --limit 3`

## Decisions
User:
- 남은 설계 세 항목의 단순화 · 상황: TRD 세 항목이 리뷰 2라운드째 같은 종류의 새 must, 아직 구현 전 · 선택지 단순안(셸이 직접 저장, 드문 경우는 알려진 한계) ★ / 지금 설계 계속 · 고른 것 「일단 되게 드문데 그게 실제로 크게 버그로 오지 않으면 그냥 넘기면 되는데?」 · 추천과 같음 · 근거: 「되게 드문데 그게 실제로 크게 버그로 오지 않으면」
- 두 창 겹침으로 생기는 손실 · 상황: 단순안도 리뷰 2라운드째 드문 겹침 사례가 새로 나옴 · 선택지 넘어감 ★ / 계속 막음 · 고른 것 「그냥 넘어가. 이것도 기억하면 좋을텐데 유저가 인지하는 버그는 왠만하면 그냥 넘어가면될것같아.」 · 추천과 같음 · 근거: 「지가 2개 들고 왔다갔다 저장하는데 날라갈 수 있다는건 당연 인지하겠지」
- (묻지 않음) 편집기를 띄워 둔 채 다른 곳 조작 · 상황: 편집기가 목록 선택을 따라가 같은 목록의 항목을 ⇐로 못 넣음 · 선택지 편집기 잠금 ★ / 따로 떠 있는 창 · 고른 것 「일단 자물쇠 자체는 괜찮은데」 · 추천과 같음 · 조건: 「다른곳하고 비슷하게 맞춰야될듯.」
- (지적) 「뒤로가기 앞으로가기 저장 자물쇠 순으로 뭔가 구성하는게 맞는지 확인해봐.」 → 자물쇠를 저장 뒤에서 이름 앞으로 옮김(「이름 앞에 두는 배치가 맞아보이는데」)
- ⇐가 가져오는 곳 · 상황: PRD R24 · ADR-0493은 자기 칸을 뺀 마지막 포커스 칸이었음 · 선택지 마지막으로 선택이 바뀐 칸, 자기 칸 예외 없음 ★ / 지금 규칙 · 고른 것 「어쨋든 룰을 그렇게 잡는게 좋을듯.」 · 추천과 같음 · 근거: 「어차피 자기는 안되는거잖아.」
- QA 세션 · 스레드 기록 삭제 · 상황: 임시 폴더의 시험 기록, 휴지통이라 복구 가능 · 선택지 지움 / 안 함 · 고른 것 「기록은 알아서 지우고」 · 추천과 —
Main (Claude), beyond the ADRs: shell saves check the daemon id but not the mount generation (T-217 (3)); agent.duplicate keeps the Default slot (ADR-0532 d5); slot.focusLast prefer_unlocked stays as an LLM option though no screen uses it; the review findings in T-227.
Open: the three questions above.

## In progress · workers
Nothing is running. No codex thread has a question pending.

## References
- docs/tracking.md T-222 to T-227; ADR-0524, 0525, 0532; docs/process/S25-preset-library/trd.md (11a (6), draft pieces, 13 ③a); .review/s25-code-b1/handover-B1.md (draft store contract; its quit part is older than 03085fcf); docs/reference/ui-rules.md R8, R11–R13; docs/research/ue-use-selected-asset-button-2026-12-20.md.
