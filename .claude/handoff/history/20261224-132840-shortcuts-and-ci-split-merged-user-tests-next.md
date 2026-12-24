# Shortcuts and the CI split are both in master — the user now tests the app and brings improvements

## What to know first
- The user: 「코드는 다 들어갔고 이제 내가 테스트 해서 개선하면 되는거 아냐.」 The next work comes from what they find while using the app. Nothing of this session is waiting to be built.
- In chat, never name work by its number (S…, T-…, ADR-…, U…): say what it is. The user has corrected this three times (2026-11-20 twice, 2026-12-24). "`slot` 영역" and "빈 슬롯의 우클릭 메뉴" without a picture of the screen also drew 「뭔소리야?」 — start from what they do and see.
- Integration changed (ADR-0544). A green push run means only gates + frontend. Before a master merge: `node scripts/integrate.mjs start` → `status <run id>` → `merge <branch> --run <run id> --message <file>` (`--docs-only` for docs). Local tests of a change: `node scripts/affected-tests.mjs`. Procedure: `docs/handbook/branch-commit.md`, `.claude/skill-bindings/qa.md`.
- The user let me merge both branches into master myself this session (「마스터 머지는 알아서 하고」). The standing rule still asks for approval per merge: ask again for new work.

## One-line status · next first action
- Status: `v0.5.0/feat/keybindings` (user-rebindable shortcuts, joined with the library screens and the agent plugins) merged as 96ec1871; `v0.5.0/chore/ci-speed` merged as aeb7758a and 43bb92da (docs). Full CI on master green, 7 min 4 s with caches (before: 58–86 min).
- Next first action (proposal): take the user's test findings. Cut a fresh branch from master for them (small ones in one `v0.5.0/chore/misc` branch; the S number = max over all refs + 1, handbook). To run the app from this worktree: `scripts/rebuild-run-debug.bat`.

## Repo state (measured 2026-12-24 13:28, before this handoff commit)
- wt4 on `v0.5.0/chore/ci-speed`, HEAD e642c883, equal to its origin, tree clean, 2 merge commits behind origin/master and 0 ahead. master = origin/master = 43bb92da. This handoff is committed on that branch only.
- Other worktrees' branches still have the old ci.yml until they merge master: their pushes run the whole old CI (about an hour).
- Engram repo (I:/Engram): my commit 52babbd (feedback row) is in it; settings.json and two hooks files there are another session's uncommitted changes.
- Review scratch, git-excluded: `.review/S68-merge/`, `.review/S71/`.

## Verification state
- Shortcuts after the merge with master (cba9c24a): Rust workspace 8697, frontend 5318, gates 45/45, mutation 3/3, GUI scenes a–i through CDP on a locked desktop; branch CI green (51376367351). Re-run: `node scripts/affected-tests.mjs`, GUI = `.claude/skill-bindings/qa-verify.md`.
- CI split: full suite green on ee553ec4 (51497362714), on master (51499979836) and with caches (51501897732). Review: Claude lead PASS; Codex's last points answered as "for reference" except a wording fix, done.
- One failure recorded, not fixed: agent `fake_acp.rs` crash test timed out once (T-287, likely Windows Error Reporting — not proven).
- Not run: Korean IME, physical keys, native menus (`docs/unverified-tests.md`, the nine rows marked S68, incl. the new "Physical keys in the library and the preset editor"); a real deadline kill of `git push` in integrate.mjs.
- Labels: no 「미커밋」, no 「게이트 미통과」.

## Failed approaches (do-not)
- Do not judge CI by a run's own conclusion or by a push run: skipped jobs leave it green. Read the `full suite` job, or use integrate.mjs.
- Do not hand-type the merge commands (merge-tree, commit-tree, update-ref): refs move in between; the script pins them.
- Do not chase integrate.mjs's message wording or edge timing further: three review rounds, both reviewers agree nothing untested can reach master.
- In the REPL, `git show <ref>:<path>` needs `MSYS_NO_PATHCONV=1` when the path starts with a dot folder.

## Resume command
`cd I:/Engram/apps/engram-dashboard-wt4 && git fetch origin && git status -sb | head -3 && git log --oneline --first-parent -4 origin/master && gh run list -w ci.yml --limit 3`

## Decisions
### User decided (this session)
- 머지 순서(단축키 브랜치와 wt3) · 상황: 단축키 브랜치는 검증까지 끝났고 wt3는 master를 합치는 중, 어느 쪽이 먼저든 뒤쪽이 큰 충돌을 품 · 선택지 단축키 먼저 ★ / wt3 먼저 · 고른 것 「음? 일단 wt3 하고있는데 이거 끝나고 얘기하면 되는거지?」 · 추천과 갈림
- (묻지 않음) 단축키 브랜치에 master 합치기와 그다음 순서 · 상황: wt3가 master에 들어갔고 충돌 29개 파일 · 선택지 없음 · 고른 것 「음? 합쳐 그 다음에 내가 리뷰 및 테스트해서 리팩토링 하거나 수정하면 될듯.」 · 추천과 —
- CI Rust 작업 제한 60분 → 90분과 master CI를 기다리지 않는 push · 상황: master CI가 60분 제한에 두 번 취소됨, 실패한 테스트 없음 · 선택지 올리고 push ★ / 안 함 · 고른 것 「이렇다는데 푸쉬 다 하면 되는건가?」(붙인 지시문 = 90으로 올려 별도 커밋, push, CI 확인) · 추천과 같음 · 근거(Claude): 이 브랜치도 같은 단계를 돌려 똑같이 끊김
- (묻지 않음) master 머지 승인 · 상황: 머지마다 승인받는 규칙이 있음, 단축키 브랜치와 CI 브랜치 둘 다 해당 · 선택지 없음 · 고른 것 「음? 마스터 머지는 알아서 하고」, 「ㅇㅇ 그렇게 해봐. 마스터 머지도 알아서 하고.」 · 추천과 —
- 전체 테스트를 언제 돌릴까 · 상황: 모든 브랜치 push가 전체 CI를 돌려 58~86분, 2026-11-02에는 전체 회귀를 커밋 전 로컬로 정했음 · 선택지 master 머지 직전 한 번 ★ / 새벽 자동 · 고른 것 「그럼 머지 끝나고 CI 설정 그렇게 바꿔줘.」, 「ㅇㅇ 그렇게 해봐.」 · 추천과 같음 · 근거: 「내말은 뭐 할때마다 매번 저렇게 30분을 걸려야된다는거야? 작은 코드 하나하나 올릴때마다?」
- (묻지 않음) CI를 여러 대로 나누는 최적화 · 상황: Rust 테스트가 서버 한 대에서 차례로 돌았음 · 선택지 최적화 / 안 함 · 고른 것 「일단 git 에서 나누는 기능은 있는거잖아. 최적화 해보고」 · 추천과 같음 · 근거(Claude): 컴파일과 중복 실행이 시간의 대부분
- (지적) 「S52 라고 하지말고 뭔소린지 항상 되묻게되잖아.」 → 채팅에서 작업 번호 대신 무슨 작업인지로 씀, global-feedback에 재발로 적음
- (묻지 않음) 다음 일과 핸드오프 · 상황: 단축키와 CI 개선이 master에 들어감 · 선택지 없음 · 고른 것 「코드는 다 들어갔고 이제 내가 테스트 해서 개선하면 되는거 아냐.」 · 추천과 —
### Claude decided (this session)
- The library screen's and preset editor's nine keys became default keymap rows in two new areas, `libraryScreen` and `presetEditor` (ADR-0538). Dropped: a second key table beside the keymap; rows in `slot` / `global`.
- Menus and search popovers close when their tab is hidden; a preset detail card stays and returns (ADR-0539). A press on another tab's head still closes the card — the user's earlier rule "a press outside closes it" (S25 PRD E1).
- CI: four Rust jobs, each crate tested once and alone; the workspace run with all features merged is gone (not a shipped shape); line tables only; wasm compiler and hash crates optimized in the dev profile; caches saved on master only (ADR-0544). Dropped: rust-lld (about 3 %), no debug info (wrong backtraces).
- A local run never authorizes a master merge; if CI cannot be used, ask the user.
### Open (user) — none blocks anything; ask one at a time, in on-screen terms, when the user brings up shortcuts
- An empty pane's right-click menu can show a shortcut that does nothing there (only for a key the user bound to the `slot` area): make the key work there, or hide it (T-288). Asked twice, not answered.
- Names of the two new key areas (T-285), tab-bar area name (T-274), focus after choosing in the monitoring picker (T-273), key labels for differently spelled targets (T-279), idle Korean IME keys (T-275), ISO `<` key (T-276), file key order (T-272), copied test helper (T-271), T-number allocation (T-159), the quiet refusal nothing sends any more (T-286 (4)).
### Tracked, not fixed
- T-286 (library popovers and own key handlers outside the keymap, fixed key names in the editor's buttons), T-280 – T-284, T-287, T-295 (slow tests; the gates job is what every push waits for, 6 min 47 s).

## Worker conversations to resume
- None. Every review is closed; a new change is a new target.

## Stop conditions
- A master merge of new work: the user's go.
- Moving the library's own key handlers into the keymap, or renaming a key area: ask first.

## Reference paths
- `docs/process/S68-keybindings/README.md` · `docs/process/S71-ci-speed/{README,measurements}.md`
- `docs/decisions/0538, 0539, 0544` · `docs/unverified-tests.md` · `docs/tracking.md`
- `scripts/integrate.mjs` · `scripts/affected-tests.mjs` · `docs/handbook/branch-commit.md`
