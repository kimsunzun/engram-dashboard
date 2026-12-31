# Handoff: the PC connection page's second round is done and waits for the user's look; then the merge, then the chat with an agent of another PC (T-385)

## Know first
- The user went to sleep or may have; they look at the result page next (「어쨋든 그것까지 다 해서 QA하고 내가 확인할게.」). **Not merged into master: ask once they have looked.**
- The user wants short, plain answers to exactly what was asked, and no work started by itself. When they say "the list" or "the page", ask yourself which one they have on the screen before answering; naming files instead of page titles confused them for a whole morning.
- Company PC: never turn on "Connect with other PCs" or "Allow phones to connect". Say so in one line before windows come up for a GUI run.
- Tests, from now on (user 2027-01-01): coder and QA run only what the change touches, once, at the end; the whole suite is the full CI run. Say it in every worker brief; the skills do not say it yet (passed to skill-factory).

## One-line status · next first action
S100 second round: built, reviewed, QA PASS, pushed. Next: the user answers items 8 and 13 to 17 of 「PC 연결 화면」 in the QA list (I:/Engram/apps/engram-dashboard-qa/index.html). They paste the answers → `node ~/.claude/skills/engram-qa/scripts/result-list.mjs answer <file>`. All 「확인」 → ask for the merge, then: `node scripts/integrate.mjs merge v0.5.0/fix/pc-connection-feedback --run 53024012128 --message <file>` (only docs came after the tested commit 8163d28ab; if master moved with code, a new `integrate.mjs start` is needed).
After that T-385 (chat with an agent of another PC): nothing built. First step = one research worker on how other agent apps watch and chat with an agent on another machine, then the PRD with the user, one question at a time (what a listed PC may do here and how it is allowed; whose size a shared terminal takes, T-326; what the slot shows when the PC drops). New branch with its own S number.

## Repo state (measured 2027-01-01 04:46)
- I:/Engram/apps/engram-dashboard on v0.5.0/fix/pc-connection-feedback, HEAD b9f9a4bba, pushed but for this handoff's commit; origin/master aaffc1f6e is in it (0 behind). Untracked: .claude/explain/ (captures with a PC name; do not commit).
- The QA results live in their own repository I:/Engram/apps/engram-dashboard-qa (pushed). docs/qa/ and the old result pages are gone from the code repository.
- I:/Engram/core: one local commit 59dd08f (feedback row of engram-qa), pushed or not is not known.
- Removed with the user's leave: worktrees wt6 and wt-mobile-daemon. wt-factory belongs to skill-factory. Other sessions: wt2 = S102, wt3 = S90.
- Left on the disk, the deletion was refused by the check: target/qa and the scratch qa folder (command below).

## Verification state
- Full CI run 53024012128 at 8163d28ab: passed (18,358 tests). QA in the app and with made-up data: PASS; 2 of 2 mutations caught; heights 440 measured.
- Review: deep. First pass two families: FIX, one must (a failed write of the addresses file was forgotten), closed. Three musts raised by codex alone: the checker and the lead reviewer found them real but small, not fixed (T-403 (5)). Re-review of the fixes: PASS.
- Not run: anything with a real link or phone (rows `home …` of docs/unverified-tests.md, one added), [Reconnect] in main, a drop under a second in the app, light and e-ink.
- Re-run: `npx tsc --noEmit` · `npx vitest run src/store src/slots/settings` · `cargo test -p engram-dashboard-daemon --lib -- --test-threads=4 link::peer phone::`.

## Decisions
User decided:
- (묻지 않음) QA 목록을 어디에 둘지 · 상황: 목록이 Temp와 브랜치별 docs/qa 두 군데, 체크는 Chrome에만 남음 · 선택지 QA 전용 브랜치 ★ / master의 docs/qa · 고른 것 「공통되면서 다른곳에서도 할 수 있게. docs에 있는게 정상이긴한데. QA 를 한곳에 못보나?」, skill-factory에서 별도 저장소로 정함 · 추천과 갈림 · 근거: 「아니 동기화가 되야되잖아. 답답하네.. temp에 있는것 가지고 완료됐다고 체크하면 나중에 temp 날라가면 못쓰는거잖아.」
- 서버 운영자가 ID와 IP를 볼 수 있다는 문구를 설정 화면에서 뺄지 · 상황: 릴레이 서버 줄에 늘 보임, 설정 화면에 그렇게 적는 앱을 찾지 못함 · 선택지 뺌 ★ / 안 함 · 고른 것 「ㅇㅇ 그렇게 적용해.」 · 추천과 같음 · 근거: 「서버 운영자가 id와 ip를 볼 수 있다는게 되게 이상하게 들리는데」
- (지적) 「그리고 지금이 이상하게 연결하려는 pc와 휴대폰 사이가 간격이 비정상적으로 떨어졌는데?」 → 안내 문구가 없을 때 비워 두던 자리를 「연결하려는 PC」와 「다른 PC」 아래에서 없앰
- (지적) 「뭔가 연결이 2번 나오는거 아님?」 → 릴레이 서버 안내를 한 줄로 합침
- PC 두 대 테스트에서 나온 나머지를 이번에 다 고칠지 · 상황: 버그 1건과 작은 것들, 원인 모르는 「근처 PC」 문제는 제외 · 선택지 다 고치고 리뷰와 QA ★ / 안 함 · 고른 것 「어쨋든 그것까지 다 해서 QA하고 내가 확인할게.」 · 추천과 같음 · 근거(Claude): 같은 화면이라 리뷰와 QA를 한 번에 할 수 있음
- (묻지 않음) 빌드와 테스트를 어떻게 줄일지 · 상황: 코더의 53분 중 약 39분이 검사, 같은 테스트를 코더와 QA와 CI가 되풀이 · 선택지 코더와 QA는 관련된 것만, 전체는 CI 한 번 ★ / 안 함 · 고른 것 「너 작업은 이어서 하고 스킬 팩토리 쪽으로 내용 전달해.」 · 추천과 같음 · 근거: 「빌드 테스트는 좀 모와서 돌리는게 좋지 않음? 그것때문에 시간 다 까먹는거 아님?」
- wt6, wt-mobile-daemon, wt-factory 작업 폴더를 지울지 · 상황: 셋 다 master에 들어감, wt-factory는 skill-factory가 씀 · 선택지 wt6와 wt-mobile-daemon만 ★ / 셋 다 · 고른 것 「아 스킬팩토리가 고칠때 쓰는 폴더야. ㅇㅋㅇㅋ」 · 추천과 같음 · 근거: 「정리좀 하자.」
Claude decided:
- ADR-0600: no [Reconnect] in the settings window (ADR-0350: buttons in main only, the user's); no line of the page beside the band; no write of the time while linked; an agent under a PC's old and new ID stays listed twice (mail could go to the wrong PC, ADR-0391). Told to the user, no objection.
- The rest of what review and QA saw is T-403, not fixed.
Open: faster Rust builds (T-404, not measured, with the user) · T-399, a PC missing under PCs nearby, cause not known · T-390 (9) · T-396, the test list by topic (put off).

## Do not
- Run a whole crate or the whole frontend suite on this PC while fixing: 39 of 53 minutes went there.
- Press [다시 연결] in a debug app under test: its daemon takes the real data folder.

## Stop conditions
Merging into master without the user's word · turning the PC link on · design or code of T-385 before the user's decisions.

## Reference paths
- docs/decisions/0600-*.md · docs/process/S100-pc-connection-page/README.md · docs/tracking.md T-385, T-403, T-404
- For T-385: docs/tracking.md T-183, T-326 · docs/process/S37-multi-daemon/code-structure.html, prd-pc-link-ui.md (R15) · docs/decisions/0390, 0550, 0552 – 0555 · src/components/slot/AgentMonitoringPicker.tsx

## Clean-up command for the user (Git Bash)
`rm -rf -- 'I:/Engram/apps/engram-dashboard/target/qa' 'C:/Users/kimsunzun/AppData/Local/Temp/claude/c423e64031e84fa9/cfc8517f-053a-4987-bcd7-ce47809a51a8/scratchpad/qa'`

## Resume command
`git fetch && git status -sb | head -3 && git log --oneline -4 && git log --oneline HEAD..origin/master | head && node scripts/integrate.mjs status 53024012128`
