# Handoff: hand-test the PC link (S37, iroh) at home on two PCs — guide the user step by step, in Korean

## Know first
- **The user will only type `/engram-handoff load` at home and wants to be guided.** Do the building and starting yourself; give the user one small step at a time (what to press → what should show), Korean, short, no labels such as T-numbers without saying what they are. The user lost much of 2026-12-24 to a wrong scope (main offered the whole 142-row checklist and an app-wide structure page while the user meant the PC link only). **Scope = the PC link only.**
- First thing after the load report: show how the PC link is built as a small Korean HTML figure (app ↔ daemon ↔ iroh ↔ the other PC's daemon; relay, address lookup, same network, direct). The user asked for the structure first (「일단 음.. 우리 구조부터 html로 보자」, meant for iroh). It is made: `docs/process/S37-multi-daemon/structure.html` (2026-12-25) — open it for the user, do not make another.
- At home the network is the user's own: "Connect with other PCs" may be turned on there (never at work). Ask once whether this really is the home network and whether the second PC is ready.
- Load runs (CPU load on purpose) need the user's approval. A master merge needs the user's approval each time; push does not.

## One-line status · next first action
S37 is on master and no two-PC check has ever been run on the merged code. Next first action (proposal): build the release folder on this PC, then guide the user through copying it to the second PC.

## How to set up the two PCs
1. PC A (has the repo): be on this branch at its pushed head, `npm ci`, then `pwsh scripts/build-release.ps1` (PowerShell 7) → a self-contained folder `release/` (exes, plugins, runtime). It was not run on this branch yet; needs the `wasm32-wasip2` Rust target.
2. **Copy `release/` to PC B before starting the app on A.** The app writes `data/` inside that folder, and it holds this PC's ID key; copying a used folder gives both PCs one identity.
3. PC B needs no dev tools: start `engram-dashboard.exe` from the copied folder. A Windows Firewall prompt on either PC is itself a checklist row — note whether it appears.
4. Both PCs: Settings (gear) › PC connection › turn on "Connect with other PCs", tick "Same network", [Save]. Copy B's ID (This PC) into A's [Add PC], and A's ID into B's.
- Do not use `scripts/rebuild-run-release.bat` on a clean checkout without `node scripts/build-plugins.mjs --locked` first: it skips the plugin build, so claude / codex are missing (T-297).

## Test order (docs/unverified-tests.md, To test)
1. Link off, about 7 rows: Add / Edit / Remove a PC, Connection methods card, leave prompt, This PC's name, a refused action, Korean text, 30% dimming (the user decides keep or change).
2. `home — network on`: 7 rows, one PC.
3. `home — 2 PCs, same router`: 16 rows, 2 more need a third daemon, 1 more is the "n more waiting" count. Begin with: find each other, connect, mail both ways.
4. `home — 2 PCs, different networks`: 3 rows, one PC on phone tethering.
- Mail rows need an agent on each PC (claude or codex signed in there; costs tokens).
- Passed → one line in Done; failed → a T- item, its number in the row. Fix only when the user says so.

## Known — tell the user, do not report as new bugs
- An error reason after a Korean line is still English (T-228: decided, not built).
- Allow in the Windows approval dialog and then a failure: nothing shows, log only (T-227: decided, not built).
- After a daemon restart with the app open, a waiting question can open as a Windows dialog instead of in the app (T-204: left as is).
- Mail to a PC that is off ends as "not delivered"; it is not kept and resent (T-176, the unit after this).
- To look at during the tests: whether the Windows approval dialog opens behind other windows (T-296; it was in front on 2026-12-08), and whether "That PC is no longer in the list." stays after the PC is added again.

## Repo state (measured 20261225-002417, before this handoff's commit)
- Branch v0.5.0/fix/approval-failure-box, HEAD 8b647d9e, 581 ahead / 0 behind its origin (pushed right after this commit), origin/master 88faf74b merged in (02a8d799).
- Uncommitted on the company PC, from another session, left there: docs/refactoring/README.md, one line of docs/tracking.md, docs/refactoring/performance-audit-2026-12-22*, whole-codebase-refactor-survey-2026-12-22.md, .claude/explain/. src-tauri/Cargo.toml shows as modified by line endings only.
- wt1 – wt4 topics from the last handoff's merge queue (library screen, keybindings, agent harness) are all on master.

## Verification state
- Run 2026-12-24 at 02a8d799 on the company PC: `rebuild-run-release.bat` built and started the app; after `build-plugins.mjs --locked` the daemon log had no plugin error. Master CI was green at ec43b049; 88faf74b's CI was not looked at.
- Not run: any hand check, any two-PC check, `build-release.ps1` on this branch, the test suites on 02a8d799.
- Re-run: /engram-qa; quick — `npm test`, `npx tsc --noEmit`, `cargo test --workspace -- --test-threads=4`.

## Failed approaches (do-not)
- Offering the whole checklist or an app-wide architecture page for "test" — see Know first.
- Recommending to hide the English error cause from the screen — ADR-0519 keeps it because it is the person's only diagnosis; the decided way is codes translated at display.
- Several things in one message — the user answered 「뭔소리야?」; one item, one example, one question.

## Resume command
`git fetch -q; git status -sb | head -5; git log --oneline -3; git rev-list --left-right --count origin/master...HEAD; ls release`

## Decisions
User decided:
- (지적) 「현재 폴더에서 테스트 하면되는데 왜 테스트 브렌치를 만듬? 그러라고 있는 폴더잖아.」 → 별도 worktree 안을 버리고 현재 브랜치에 master를 머지함
- PC 연결 테스트 장소 · 상황: iroh로 실제 연결하는 29개는 집에서만 가능, 회사에서 되는 것은 연결 끈 화면 7개 · 선택지 회사 7개 먼저 후 집 ★ / 전부 집 · 고른 것 「집에서 할게 다잖아.」 · 추천과 갈림
- (지적) 「저건 에러이기도하지만 노출해야되는 로컬이기도 하잖아.」 → 에러 이유를 영어로 남기던 안을 로컬라이징 대상으로 바꿈
- (묻지 않음) 에러를 주고받는 방식 · 상황: 데몬이 이유를 영어 문장으로 보내고 화면은 앞부분만 번역, ADR-0519가 그렇게 정함(2026-12-17) · 선택지 없음 · 고른 것 「ㅇㅇ 에러는 그냥 코드로 하는게 좋음.」 · 추천과 — · 근거: 「실제 메세지에 출력할때 최종막단?에 변환하던가해야지. 그리고 로컬키? 같은걸로 왓다갓다 하면 되는거 아님?」
- 에러 문구 규칙과 ADR을 쓸 곳 · 상황: failure-reporting-conventions.md에 문구 규칙이 없음, 이 세션이 쓰기 시작하려던 참 · 선택지 이 세션이 작성 ★ / 다른 세션이 정리 · 고른 것 「레퍼런스 문서 저쪽에 정리하라고 할건데 너는 그냥 하던거 진행하면 될듯.」 · 추천과 갈림
- 데몬 재시작 직후 질문이 Windows 창으로 뜨는 것 · 상황: 앱이 켜져 있어도 데몬에 연결되기 전이면 Windows 창으로 감, 드묾 · 선택지 이번에는 두고 T-204 때 고침 ★ / 지금 고침 · 고른 것 「그럼 그냥 넘어가자. 복잡하면 구현 안해도되고 정해진건 정해진거고.」 · 추천과 같음 · 근거: 「처리하기 번잡하면 그냥 두면 되는데」
Claude decided: T-227 and T-228 wait until after the two-PC test (read from the same user sentence — 「복잡하면 구현 안해도되고」; confirm if it matters); PC B gets the packaged `release/` folder instead of its own build (no dev tools needed, same build on both).
Open: 22 Korean lines not approved (`src/i18n/ko.ts` pcLink refusal lines, the "다시 묻습니다" lead); T-226 load re-run; T-204 / T-205 as their own topic; whether an app-wide failure notifier becomes a topic; three rare review recommendations not fixed (a wrong "turn on" hint when shutdown, a settings change and a redial overlap; a re-ask line cleared by another new request; `LINK_BUSY` without a reason).

## Stop conditions
- Not the home network, or the second PC is not ready: do not turn the link on.
- A master merge, load runs: ask first.

## Reference paths
- docs/unverified-tests.md · docs/tracking.md (T-176, T-204, T-226 – T-228, T-296, T-297)
- docs/reference/structure/peer-link.md · docs/reference/architecture.md · scripts/build-release.ps1 (header)
- docs/handbook/branch-commit.md
