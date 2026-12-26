# Handoff: every screen decision for the Chrome-style UI and the PC link is made — next is merging master, then building it

> **Added 2026-12-27 after this was written (home PC):** origin/master is already merged here (adcded4a), so the first action below starts at the master merge / UI topic. The two-PC load and security test of the home handoff (`history/20261227-043108-s37-two-pc-load-test-cli-mail-blocked.md`) was run on one PC with test daemons: results in `docs/unverified-tests.md`, problems T-312 – T-314, test code on branch `v0.5.0/test/pc-link-soak`. That handoff's option 1 does not work: codex mails over MCP too, so no harness gets CLI mail.

## Know first
- **The user is done choosing.** Do not reopen the look or ask for it again. The rules are `docs/reference/ui-rules.md` R18 – R35 (R24 – R35 and R20 – R23 from this session) and the picture of the target is `docs/process/S37-multi-daemon/ui-all-chrome-style.html`. Nothing of it is built: this session changed docs only.
- **Way of working the user wants** (same file, 「How a screen change is worked」): look at real apps first, show mocks with several alternatives in one HTML page, ask one thing at a time in plain Korean, apply the answer to the whole page, write the rule with its source. With an outside basis go ahead without asking; without one change nothing and list it.
- Short answers: the asked thing first, no list of open items above a question. The user interrupts long tool chains; say what you are doing in one line.
- This is the company PC: keep "Connect with other PCs" off. Two-PC checks only at home.
- Master merge needs the user's approval each time; push does not. Artificial load needs approval.

## One-line status · next first action
Docs of S69 are pushed. Next first action (proposal): merge origin/master into this branch (18 commits, conflicts below), tell the user in one line, ask for the master merge of these docs, then open the UI topic and write its TRD.

## Merge with master — what will collide
- master (a1cd0ab2, S74) moved `docs/reference/*` to `docs/conventions/*`, `docs/handbook` to `docs/workflow`, folded `docs/reference/architecture.md` and `structure/` into `docs/architecture.md` and code comments. Conflicts (simulated): `.claude/handoff/latest.md`, `CLAUDE.md`, `docs/README.md`, `docs/conventions/ui-rules.md`, `docs/tracking.md`.
- **Rule numbers clash:** master has its own R18 – R23 (popup layer, tab, shared Modal, `guard`, hidden confirmations, Esc). Master keeps its numbers; ours R18 – R35 move to R24 – R41 — change every reference (`ui-rules.md` itself, `ui-conventions.md`, `docs/tracking.md` T-298 / T-302, `docs/process/S37-multi-daemon/README.md`). Content: our R18 narrows master's R21 (the 1 s hold only once, when the popup appears; not on window focus), our R19 extends master's R20 (title, body and button row shared too).
- Paths in our new text (`docs/reference/…`) must follow the move. T-numbers: master has T-304 – T-306; ours stop at T-303.

## Work order for the UI topic (new `S<n>`, new branch from master once the docs are there)
1. Colours: dark background #1f1f1f everywhere, terminal included (`TerminalSlot.tsx` has #0a0a0a hard-coded), tab bar, borders, muted text. ADR (ADR-0298 rests on #0a0a0a).
2. Shared parts in `src/components/ui/`: button (two kinds), field, switch, checkbox, group / row, dialog (title, body, buttons, the 1 s hold), menu, row ⋮ menu. The lost first press (T-302) goes with it. Exact Chrome values = `docs/research/ui-behaviour-basis-2026-12-27.md` §8.
3. Every dialog onto the parts, the approval popup included (its texts live in the daemon, `approvals/text.rs`; T-291).
4. Settings pages: PC connection order, no Save, "Same network" on with the switch, relay off, the relay hint in a row that does not connect, address field, language, gear alignment. Needs daemon changes for the switch.
5. Agent tree by PC (T-232, PRD R15), create = start (T-299).
6. Library, chat, usage, reference graph: colours and parts come with 1 – 2; a new layout needs mocks first. Light and e-ink themes: not drawn, show them before finishing.
- ADRs to write or amend: 0298, 0484 d2, 0394, 0463 d1 and d4, 0512, 0518 (dimming 50%), 0018, 0067 d3, 0475 d6 (30 s), 0519 (error codes), 0389 d2 (one folder).
- The user must see: the built app against the page, and light / e-ink.

## Other decided work, not built (docs/tracking.md)
T-300 agent start limit 12 → 30 s · T-301 a removed PC is not shown nearby · T-303 relay throttling (measure) · T-297 release bat skips the plugin build · T-227 native error box after a failed approval · T-228 errors as codes, translated at display · T-298 (5) the layout shakes on a switch, cause unknown · T-298 (12) one folder for the PC-link files, **cheapest before v0.5.0 ships** · T-204 left as is.

## Repo state (measured 20261227-033038, before this handoff's commit)
- Branch v0.5.0/fix/approval-failure-box, HEAD 515e5473, 1 ahead of its origin (pushed with this commit); 20 ahead / 18 behind origin/master. No code differs from 88faf74b.
- No tracked changes. Untracked: `.claude/explain/` (earlier pages and two of 2026-12-27 with screenshots of other companies' apps — do not commit).
- The app started for the screenshots was stopped. `target/release/data` holds test data only (a made-up PC "laptop", language ko).

## Verification state
- Two-PC test at home on c7977225 (the user, 2026-12-26/27): 6 of 29 home rows passed, 6 partly, the rest open — `docs/unverified-tests.md`.
- Not run: any test suite in this session. The lost first press and the 12 s failure are explained from code, not traced.
- CI: run 51614315105 (c7977225) failed on one frontend test, `src/util/buildOutputCargo.test.ts` "Test timed out in 5000ms" (5475 passed); that commit changed docs only. Later pushes changed docs only and started no run.
- Re-run: /engram-qa; quick — `npm test`, `npx tsc --noEmit`, `cargo test --workspace -- --test-threads=4`.

## Failed approaches (do-not)
- Asking about a screen in words or tables — the user answered 「뭔소리야?」; pictures settled it at once.
- One proposal without alternatives; 「제안」 marks on the picture (confusing).
- Moving the connection methods up, one merged list for asking and nearby PCs, hiding the address field — dropped, no product does it or the closest ones do the opposite.
- `Add-Type` in PowerShell is refused by a hook. Do not work around it; render each part of a page separately with headless Edge.

## Resume command
`git fetch -q; git status -sb | head -4; git rev-list --left-right --count origin/master...HEAD; git merge-tree --write-tree --name-only HEAD origin/master | tail -12; git log --oneline -3 origin/master`

## Decisions
User decided:
- (지적) 「버튼누르면 바로 동작되야되는데」 · 「팝업 뜰때 1초 잠깐 막는거 외에 포커스 잃어도 버튼 비활성 안되고」 → 포커스·스크롤로 버튼을 막던 것을 없애고 저절로 뜬 팝업만 한 번 막음
- 에이전트 시작 제한 시간 · 상황: 느린 PC에서 12초 제한에 걸려 첫 실행 실패 · 선택지 30초 ★ / 그대로 · 고른 것 「그게 맞으면 늘리고.」 · 추천과 같음 · 근거: 「zed 말고 다른곳도 한 30초 되나?」
- 설정 화면 모양 · 상황: 칸 구분이 안 보임, 집 테스트에서 가독성 지적 · 선택지 Chrome식 상자 ★ / Visual Studio식 큰 제목 · 고른 것 「내가 봐도 크롬 방식이 좋아보이네.」 · 추천과 같음 · 근거(Claude): 항목이 적고 묶음이 뚜렷함
- 어두운 바탕색 · 상황: #0a0a0a가 6월 값 그대로, 앱 전체가 바뀜 · 선택지 그대로 / #181818 / #1f1f1f ★ · 고른 것 「크롬이 국룰이라는거잖아. 그럼 그렇게 하던지.」 · 추천과 같음 · 근거: 「크롬이 국룰이라는거잖아」
- (지적) 「야 여러 대안을 줘ㅂ야되는거 아님?」 → 팝업 시안 하나를 네 가지 비교로 바꿈
- 팝업 모양 · 상황: 모든 팝업이 한 부품을 쓰게 됨 · 선택지 Chrome ★ / Windows 11 / GNOME / GitHub · 고른 것 「야 아무리 봐도 구글이 잘한다.」 · 추천과 같음 · 근거(Claude): 설정 화면과 한 벌
- (묻지 않음) 앱 전체를 한 모양으로 · 상황: 승인 팝업을 고르던 중 · 선택지 없음 · 고른 것 「야 다 크롬으로 하고 나오는 팝업이나 UI들 다 html로 보여줘봐.」 · 추천과 — · 근거: 「그거 하나 보고 결정하면 되는거잖아」
- 승인 팝업의 「거부하고 다시 묻지 않기」 · 상황: 에이전트의 모든 요청을 막는 버튼, 2026-12-09에는 유지로 정함 · 선택지 뺌 ★ / 둠 · 고른 것 「그냥 거부 버튼 없애고」 · 추천과 같음 · 근거: 「나중에 문제 되면 그때 넣던가 하지」
- (묻지 않음) 화면을 바꾸는 기준 · 상황: 나머지 화면을 맡길지 얘기하던 중 · 선택지 없음 · 고른 것 「모든 행동에는 외부 요인이라는 근거가 있어야되. 그거 없으면 리펙토링하면 안되는거고.」 · 추천과 — · 근거: 「그래야 내가 믿고 맡기지」
- PC 연결 화면 순서 · 상황: 연결 방법을 위로 올리자던 Claude 안은 근거가 없어 철회 · 선택지 PowerToys·Syncthing 순서 ★ / 그대로 · 고른 것 「사례 들어서 가장 우리톤에 맞는걸로 하면 되는거고.」 · 추천과 같음
- 보통 버튼과 목록 줄 버튼 · 상황: 테두리가 진하고 줄마다 버튼 두 개 · 선택지 Windows / VS Code / ⋮ 메뉴와 흐린 버튼 ★ · 고른 것 「크롬 스타일로 하면 되긴할듯.」 · 추천과 같음 · 근거: 「버튼이 너무 확하고 눈에 띄는데」
- 스위치를 켤 때 릴레이 · 상황: 켜면 n0 서버에 ID와 IP가 가고 계속 연결됨 · 선택지 같이 켬 ★ / 끈 채로 둠 · 고른 것 「기본 끄자 회사에도 써야되니.」 · 추천과 갈림 · 근거: 「회사에도 써야되니」
- (묻지 않음) 작업 방식을 공용 규칙으로 · 상황: 화면 결정이 끝나고 핸드오프하던 때 · 선택지 없음 · 고른 것 「이걸 공용룰에 축척해서 앞으로는 이런식으로 작업할수 있도록 하면 될것같은데.」 · 추천과 —
Claude decided (on the user's rule "outside basis = go ahead", reported without objection, sources in ui-rules): asking and nearby PCs stay two lists · direct / relay in the edit dialog · address field greyed, not hidden · language on the settings page, at once · create = start · tree grouped by PC · gear at the right end · no Save in settings (changes the user's 2026-12-12 choice, told twice) · "Same network" on with the switch (changes 2026-12-07, told) · dimming 50%. "기본 끄자" was read as: the switch and the relay start off, "Same network" follows the switch — told, no answer.
Open: 22 Korean PC-link lines not approved (R26 shortens many of them anyway) · T-226 load re-run · T-205 as its own topic · whether an app-wide failure notifier becomes a topic · another session or this topic applies the waiting row in `~/.claude/references/global-feedback.md` (2026-12-27).

## Stop conditions
- A master merge · turning a connection method on at work · load runs · a screen change with no outside basis.

## Reference paths
- docs/reference/ui-rules.md · docs/reference/ui-conventions.md (C19 – C22) · docs/process/S37-multi-daemon/ui-all-chrome-style.html
- docs/research/settings-page-visual-structure-2026-12-27.md · dialog-look-and-approval-2026-12-27.md · ui-behaviour-basis-2026-12-27.md
- docs/tracking.md (T-291, T-297 – T-303) · docs/unverified-tests.md
