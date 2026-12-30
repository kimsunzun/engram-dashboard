# Handoff: the network topic is closed; next topic = chat with an agent of another PC (T-385)

## Know first
- The user closed the network topic: the bundle from their feedback is in master, the two-PC test they run themselves at home. Do not start the bundle or the test here.
- T-385 is worked on together with the user. No design or code before their decisions (CLAUDE.md "Development order").
- The user wants short, plain answers to exactly what was asked. When "structure" or "the page" is said, take it for the topic being talked about.
- Company PC: never turn the PC link on. Say so in one line before windows come up for a GUI run.

## One-line status · next first action
T-385: monitor an agent of another PC from this PC, with chat and terminal input. Nothing is built. Next: read T-385 in `docs/tracking.md`, then one research worker on how other agent apps watch and chat with an agent on another machine (the user asked for that as the first step), then the PRD with the user, one question at a time.
Open questions for the PRD: what a listed PC may do here (watch, type, start, stop) and how it is allowed; whose size a shared terminal takes (T-326, open for the phone too); what the slot shows when the PC drops.
Facts read from the code or records: two linked PCs exchange mail and each agent's name, id and state only (ADR-0390, ADR-0550). The phone already shows and types into a PC's agents over iroh with the app's own messages (`Server` takes it over from `PeerLink`; ADR-0552), and that is in master since 2026-12-28 (6b576e2ba), so the mobile branch is not waited for: only two docs commits of it are not in master. That PCs can use the same way is 미검 추정.

## Repo state (measured 2026-12-31 03:01)
- I:/Engram/apps/engram-dashboard on v0.5.0/fix/pc-connection-feedback = origin/master 6d9d6be8c plus this handoff's commit (docs/tracking.md and the handoff). The topic branch is merged: start T-385 on a new branch with its own S number, cut from here so that this handoff comes along.
- Untracked: .claude/explain/ (captures of 12-29, a PC name on some; do not commit).
- Other sessions: wt2 = S102 light windows, wt3 = S90, wt-factory = decision pages, wt-mobile = S75. The user's own app runs from wt2: never stop it.

## Verification state
- Bundle as merged: full CI green (run 52801880342 at ced3d044c). QA at 3b3bcfe58 PASS: frontend 8291, shell 2813, tsc, height check 420 measured, 2 of 2 mutations caught, the app with the link off. Review: light, one lead reviewer, PASS.
- Never run: anything with the PC link on (rows `home …` of docs/unverified-tests.md; the user does it at home after pulling master and `scripts/rebuild-run-release.bat` on both PCs). Which rows they have seen before is not known.
- The user looked at items 2 and 8 of the result page and raised nothing.
- Re-run: `npx tsc --noEmit` · `npx vitest run src/slots/settings src/i18n src/components/ui src/lib`.

## Decisions
User decided:
- (묻지 않음) 네트워크 주제를 어디서 끝내고 다음에 무엇을 할지 · 상황: 피드백 묶음은 master에 있음, PC 연결을 켠 확인은 회사에서 못 함, 테스트 목록 정리는 시작 전 · 선택지 없음 · 고른 것 「어쨋든 네트워크는 여기서 끊고 테스트는 내가 나중에 집에서 할테니깐 핸드오프 하고 다음주제로 채팅으로 가면 될듯?」 · 추천과 — · 근거: 「저쪽하고 연결될때 채팅 봐야지」
- AI가 확인한 항목도 완료로 칠지 · 상황: 직접 하는 테스트 목록 184개에 누가 봐야 하는지 구분이 없음 · 선택지 완료로 침 ★ / 안 함 · 고른 것 「ai가 확인한것도 완료로 했으면 됐어.」 · 추천과 같음 · 근거: 「내가 다 테스트하기가 한계가 있어서.」 · 조건: 「대신에 이런이런 걸 봐야ㅏ되는게 있다는 있어야겠지.」
- 직접 볼 것을 잊지 않게 하는 방법 · 상황: 한 표에 주제 구분 없이 섞여 있음 · 선택지 맨 위에 직접 볼 것 목록 ★ / 주제별로 나눔 · 고른 것 「주제별로 그룹군 나눠야되는거 아님?」 · 추천과 갈림 · 근거: 「내가 염려되는건 실제로 봐야되는데 까먹을까봐.」
- (지적) 「야 html에서 실제 클래스 모듈 구조는 왜 하나도 없어?」 → 네트워크 코드의 모듈과 타입을 그린 code-structure.html을 새로 만듦
- (묻지 않음) 코드 구조도를 얼마나 자세히 그릴지 · 상황: 모든 층을 자세히 그리도록 맡긴 직후 · 선택지 없음 · 고른 것 「구조도는 그냥 훓어볼 수 있을정도로만.」 · 추천과 갈림 · 근거: 「이런 구조구나 생각하고 나중에 지시를 내릴 수 있도록」
Claude decided:
- ADR-0593 as a decision of its own instead of a changed ADR-0586: accepted ADRs are not overwritten.
- A PC that asks shows its first address only: a second one would add a line by itself (ADR-0592).
Open: T-390 (9), a time that grows into a second line in a narrow window (asked once, no answer; default: accepted) · T-396, the test list by topic (agreed, put off).

## Stop conditions
Turning the PC link on · stopping the user's own app · design or code of T-385 before the user's decisions.

## Reference paths
- docs/tracking.md T-385, T-183, T-326, T-396 · docs/process/S37-multi-daemon/code-structure.html (which type is in charge of what) · docs/process/S37-multi-daemon/prd-pc-link-ui.md (non-goals, R15)
- docs/decisions/0390, 0550, 0552 – 0555 · docs/process/S75-mobile-client/README.md
- src/components/slot/AgentMonitoringPicker.tsx

## Resume command
`git fetch && git status -sb | head -3 && git log --oneline -4 && git log --oneline HEAD..origin/master | head`
