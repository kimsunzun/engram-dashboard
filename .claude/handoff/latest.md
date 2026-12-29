# Handoff: S100, the PC connection page and the settings window: build everything, then brief once

## Know first
- ★The user is angry and tired: 「이게 몇일째야」, 「정리가 안되잖아. 안끝나 일이.」 Order for this session: 「다음세션도 다 작업하고 브리핑하라고해」. Work through the whole list below to the end. No interim reports, no questions on the way; decide by the rules here, note what was decided, and brief ONCE at the end, in a few lines, with one page to look at.★
- Do not add topics. A new finding goes to `docs/tracking.md`, not into this batch and not into chat.
- The user does not press through the app again and again (「계속 테스트하는데도 한계가 있다」). What was fixed is shown as pictures before and after in `docs/process/S100-pc-connection-page/test-result.html` (exists; edit it). What cannot be tested here is not listed on that page (「테스트 할 수 없는건 구지 리스트에 없어도되긴함.」), only in `docs/unverified-tests.md`.
- ★Company PC: never turn the PC link on★ (no "Connect with other PCs", no "Allow phones to connect"). States with the link on are made up: `capture-harness/` in the task folder renders the app's own components. The user: 「그냥 가정하고 해도됨」.
- QA windows come up on the user's own desktop and confused them (the Windows dialog with laptop-2 and attic). Say in one line before a GUI run that windows will appear.
- Look at every picture before showing it, and name what is broken in it yourself. The squeezed question card was published without a word and the user found it.
- The QA skill is up to date on this PC (064be35, 2026-12-30 01:52): the page must be saved, main checks it and opens it.

## One-line status · next first action
Piece 1 (a new ID key no longer locks the page, T-380 (1), (2)) is done, reviewed deep, QA passed, committed (2216e6413). Everything else is designed but not coded. Next: work `trd.md` "Changes after the review" into draft 4 (it wins over the rest), re-review the delta (full: the lead reviewer only, new session = new reviewer; the first whole design review with Codex is used up), then code unit 2a.

## Work left, in order
1. TRD draft 4 and its delta review. ADR-0586 and ADR-0587 follow it (0586 decisions 1, 2, 6 and the bar change; ADR-0468 decision 3 and ADR-0549 decision 8 get amended: numbers by `/engram-adr`).
2. Unit 2a, daemon: a system question stays listed after "Not this run", typed refusal reasons, `endpoint_reason`, `retrying`, the next request right after an answer, the short Windows dialog, T-301.
3. Unit 2b, page: no question cards in the page, the switch card as the notice, grey while off, own words for errors, "Copied" 1.5 s, constant page height (T-384), texts, T-383, T-382.
4. Unit 3, shell: the settings window, 970 x 750, centred on the asking window (T-378).
5. Per unit: light review for all but the last, the last one with the whole task at full; then QA with GUI, result page.
6. The brief. Then ask for the master merge (always needs the user's yes) and give the short list for the two-PC test at home.

## Repo state (measured 2026-12-30 03:03)
- I:/Engram/apps/engram-dashboard on v0.5.0/fix/pc-connection-page, origin/master 086d44d56 merged in, pushed; this handoff's commit comes on top.
- Tracked files clean. Untracked: .claude/explain/ (QA captures of 12-29, the PC name shows on some, do not commit).
- v0.5.0/chore/network-check (the redrawn network pages) and v0.5.0/docs/settings-feedback are merged into this branch.
- Other worktrees belong to other sessions (wt2 S98, wt3 S90). The user's own app runs from engram-dashboard-wt2 (release): never stop it.

## Verification state
- Piece 1: `cargo test -p engram-dashboard-daemon -- --test-threads=4` 1668 passed; mutation caught; GUI 5 scenes passed with the link off. Not run: the link on, the old build for comparison, an app popup in the "changed outside" case (it never fired in QA, although the question was listed: look at it in 2a).
- After the merge of origin/master (docs and bindings only) nothing was run again. No CI run of this branch was read.
- Everything else: nothing built.

## Failed approaches
- PowerShell process queries from the REPL hung twice while the user was typing; the user stopped them. Use short Bash checks.
- Asking and reporting piece by piece: each message brought new topics and the list grew. See "Know first".

## Decisions
User decided:
- 새 ID 키를 만들 때 목록을 다시 서명 · 상황: 새 키를 만들면 PC 연결 설정이 모두 거절됨, ADR-0389가 재서명을 반대했음 · 선택지 옛 키로 확인한 목록만 다시 서명 ★ / 안 함 · 고른 것 「ㅇㅇ 쭉 진행해.」 · 추천과 같음 · 근거: 「내 리스트하고는 관련없잖아. 이건 저쪽일이니깐」
- (묻지 않음) 설정 창 크기를 정하기 전에 조사 · 상황: 720 × 500으로 메인 창과 떨어져 열림 · 선택지 없음 · 고른 것 「화면 크기는 한번 리서치 해보고.」 · 추천과 — · 근거: 「뭔가 메인창이 이리갔다 저리갔다 하고 화면도 작아질텐데 그 상태에서 옵션을 키면 어떻게 되는지.」
- (묻지 않음) QA 결과를 사용자에게 보이는 방법 · 상황: QA 스킬이 결과 페이지를 만들도록 바뀜 · 선택지 없음 · 고른 것 「QA할때 수정된거 html로 보여주고.」 · 추천과 — · 근거: 「계속 테스트하는데도 한계가 있다.」 · 조건: 「테스트 할 수 없는건 구지 리스트에 없어도되긴함.」
- (묻지 않음) 회사 PC에서 켜진 상태 확인 · 상황: 켜면 회사 망에 PC 이름과 ID가 알려짐 · 선택지 없음 · 고른 것 「어쨋든 그냥 가정하고 해도됨.」 · 추천과 —
- (지적) 「레이아웃이  왜저러냐고 저기 들어가는거 맞아?」 → 질문 카드를 설정 화면에서 모두 빼고 창에서 답하게 함
- (지적) 「확인이 필요한 요청? 구지 이렇게 해야됨?」 → 요청 카드를 빼고 승인 창에서만 답하게 함
- (지적) 「이건 뭐길레 번잡해」 → Windows 대화상자를 한 문장으로 줄이고 받아들이기는 앱 안에서만 함
- (묻지 않음) 다음 세션의 일하는 방식 · 상황: 피드백마다 일이 늘고 끝나지 않음 · 선택지 없음 · 고른 것 「다음세션도  다 작업하고 브리핑하라고해」 · 추천과 — · 근거: 「이게 몇일째야」
Decided by the user on the other PC (in `docs/tracking.md`): T-377, T-383, T-384 directions.
Open, with a default to build now: the settings window's size (970 x 750) and what it remembers (size only). The user said 「지금 결정할게」 and had not answered when this was saved. If they answer, follow it; else build the default and show it. The focus frame (T-382): build `#737373`, only with two or more content slots, and show it beside the blue one.
Claude decided: the switch card becomes the page-wide notice instead of a bar (no surveyed product keeps the page's length; the user's rule asks for it) · an agent's request cannot be allowed while the page is blocked · the adopt question in plain words with two answers.
Not fixed from the review of piece 1, for reference: a refused list write is offered for accepting again and again; the Windows dialog does not say that the list was not written (T-227).

## Stop conditions
A master merge · turning the PC link on · stopping the user's own app. Nothing else.

## Reference paths
- docs/process/S100-pc-connection-page/trd.md (start with "Changes after the review") · settings-mocks.html · test-result.html · capture-harness/shoot.mjs
- docs/research/still-pages-and-active-pane-2026-12-30.md (table of the moving parts) · docs/research/settings-window-and-blocked-page-2026-12-30.md
- docs/decisions/0585, 0586, 0587 · docs/tracking.md T-301, T-377 - T-385 · docs/conventions/ui-rules.md "How a screen change is worked"

## Resume command
`git fetch && git switch v0.5.0/fix/pc-connection-page && git status -sb | head -3 && git log --oneline -5`
