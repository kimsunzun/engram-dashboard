# Handoff: Stop asks everywhere and is merged; next, at home: the user looks at the network screens, then the two-PC test

## Know first
- ★Network first, nothing new beside it.★ The user is tired of new topics coming up (「뭐가 계속 나오네」). Popups outside the window (T-365) and everything else wait until the network is done.
- The next session is ★at home★, probably on another PC: this branch is pushed. The rule "never turn the PC link on" is for the company PC only.
- The user answers one question at a time, in words about what is on the screen.
- The repository is public: no real names, accounts or company marks on pages. The page below has the PC name replaced.
- `latest.md` on master belongs to the S90 session (library keys, own branch); this file replaces it on this branch only. At a merge take the newer one of master and keep both history files.

## One-line status · next first action
S92 is finished and in master (e0754b73e). Next: open `docs/process/S37-multi-daemon/network-ui.html` in the browser for the user, walk through it section by section, collect what they want changed, change it in ★one★ batch, then the two-PC test.

## Work left, in order
1. **The user's look at the network screens** - `network-ui.html` (12 captures of the real app; the link-on states at the end are the drawing `docs/process/S92-stop-asks/pc-connection-wording.html`, "바꾼 뒤"). At home real captures with the link on can replace the drawing. Found by Claude and told to the user, not decided:
   - a refused value shows the daemon's raw English under the field, in Korean too (T-370);
   - in a very narrow window the settings menu keeps its width and the text runs in a column of one or two words.
   - Phone screens are not on the page (`docs/process/S75-mobile-client/` has mocks; the user said network only).
2. **The checks at home** - 31 rows with "home" in `docs/unverified-tests.md`, sorted by Claude:
   - two PCs, one router (6): find each other and mail · nearby list · sleep and wake · the Add dialog · the other PC's agents in the tree · the switch turns Local network on;
   - two PCs, two networks (3): relay and lookup off / on · a network change · direct or relay in the edit dialog;
   - one PC (3): shown addresses · no traffic of methods that are off · the firewall prompt;
   - phone (4): can come last;
   - the other 15 (held mail, rename, removal under traffic, a PC not on the list, the 600/min limit, retry times, ignore, restart ...) Claude may be able to run alone with two daemons. `ENGRAM_DEV_PEER_LOOPBACK=1` did this for the phone link (docs/workflow/android.md); for two PC daemons it is 「미검 추정」. At home it needs no loopback.
   Offer them as one short list in the order of doing, not as 31 rows. Partly run on 2026-12-27: the rows say what.
3. Later: T-365 popups outside the window · a guide for the PC connection · T-371, T-372 (words of failure lines) · T-337 light and e-ink, with the light separator and graph node colours chosen by Claude.

## Repo state (measured 2026-12-30 01:00)
- I:/Engram/apps/engram-dashboard on v0.5.0/chore/network-check, made from origin/master e0754b73e; one commit (the page) and this handoff's commit on top.
- Tracked files clean. Untracked: .claude/explain/ only, on the company PC (QA captures 2026-12-29-s92-qa, -stop, -terminals: the PC name shows on some, do not commit).
- Merged and done with: v0.5.0/feat/stop-asks, v0.5.0/feat/stop-asks-terminals. Other worktrees belong to other sessions.

## Verification state
- S92 stage A and B: deep review (Claude + Codex), QA with real claude and codex, full CI passed at 6b409080b (run 52554817116) before the merge.
- Not run: real mouse and keys (session locked), phone, light and e-ink for the question, a long output in a claude or codex terminal (rows in docs/unverified-tests.md).
- The page: rendered in headless Edge and looked at. No code changed since master.
- Re-run: `node scripts/affected-tests.mjs --base e0754b73e` and its lines; `node scripts/integrate.mjs start` for the full CI.

## Failed approaches
- `GIT_INDEX_FILE=<new>` set before `git rev-parse --git-path index` returns the new path: the snapshot was an empty tree. Copy the index first.
- Master moves several times a day (other sessions): merge it in, start the full run, and merge at once when it passes.

## Decisions
User decided:
- 화면 피드백 묶음의 시작 · 상황: 결정은 앞 세션에서 끝남, 앱 코드는 그대로였음 · 선택지 바로 시작 ★ / 안 함 · 고른 것 「쭉 진행해. 결정은 다 된거 아냐」 · 추천과 같음 · 근거(Claude): 핸드오프에 진행 승인이 있었음
- 채팅 종료 질문과 화면 묶음을 master에 병합 · 상황: 전체 CI 통과, 실제 마우스와 휴대폰은 확인 못 함 · 선택지 써 본 뒤 병합 ★ / 바로 병합 · 고른 것 「ㅇㅇ 알아서 진행해.」 · 추천과 갈림
- (묻지 않음) 터미널 에이전트를 끄는 방법 · 상황: 설계 리뷰까지 끝났고 코딩 전, 다른 앱 15개 가운데 Warp만 자동 실행에서 /exit를 침 · 선택지 묻고 나서 강제 종료 ★ / 터미널에 exit 보내기 · 고른 것 미상 · 추천과 미상 · 근거: 「그냥 터미널 내에 exit 쏘면 되는거아닌가? 다른곳은 어떻게 했나 살펴봐.」
- 터미널 종료 질문을 master에 병합 · 상황: 전체 CI 통과, master가 앞서 가 있어 다시 합쳐야 했음 · 선택지 병합 ★ / 안 함 · 고른 것 「마스터에 병합하면 되긴하는데」 · 추천과 같음 · 근거(Claude): 리뷰, QA, CI를 모두 통과함
- (묻지 않음) 다음에 할 일의 순서 · 상황: 창 밖 팝업(T-365)이 다음 차례로 적혀 있었고, 네트워크 직접 확인은 31개가 남음 · 선택지 네트워크 먼저 ★ / 팝업 먼저 · 고른 것 「일단 네트워크 쪽 부터 먼저 끝내고 싶은데」 · 추천과 같음 · 근거: 「뭐가 계속 나오네」
- (묻지 않음) 네트워크 화면을 테스트 전에 모두 보기 · 상황: 연결을 켠 화면은 캡처가 없고 그림만 있음 · 선택지 없음 · 고른 것 「일단 html로 나오는 UI들 다 보여줘봐 네트워크만」 · 추천과 — · 근거: 「또 수정하면 곤란하니깐」
- 회사 PC에서 데몬 두 개를 127.0.0.1로만 연결해 15개를 먼저 돌리기 · 상황: 이 PC에서는 PC 연결을 켜지 않기로 되어 있음, 될지는 확인 전 · 선택지 회사 PC에서 먼저 ★ / 집에서 · 고른 것 「집에서 할거야」 · 추천과 갈림
Claude decided: Stop reads claude's title sign and codex's OSC 7501 instead of hooks, because the hooks miss turns that start without a prompt (ADR-0579) · the daemon checks and stops in one request (ADR-0576) · light separator and graph node colours match the dark contrast; not seen by the user · red also off "Start fresh" and "Detach Default" (R34) · the "확인 창" group stays under Agents: no outside basis was looked up.
Told to the user, no objection so far: a claude terminal that waits for an answer to its question, and a codex one whose command goes on in the background after Esc, stop without a question.

## Stop conditions
A master merge · turning the PC link on on the company PC · a screen change without an outside basis or the user's word.

## Reference paths
- docs/process/S37-multi-daemon/network-ui.html · README.md there · structure.html (how the link works, for the user)
- docs/unverified-tests.md (rows with "home") · docs/tracking.md T-298, T-303, T-370
- docs/process/S92-stop-asks/README.md · docs/conventions/ui-rules.md R26 - R33, R47, R48

## Resume command
`git fetch && git switch v0.5.0/chore/network-check && git status -sb | head -3 && git log --oneline -4 && start docs/process/S37-multi-daemon/network-ui.html`
