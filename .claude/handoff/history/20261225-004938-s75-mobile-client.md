# S75 mobile client — research and structure talk done; the user is looking at the slot/tab pictures, next is the rest of the system design

## What to know first
- This handoff lives in the worktree `I:/Engram/apps/engram-dashboard-wt-mobile`. The talk ran in a session opened in wt4, but wt4 belongs to S68 keybindings — do not write its handoff file.
- No code exists. Everything about the phone is a proposal until a PRD; the development order in CLAUDE.md applies (user decision → TRD → user decision → implementation).
- The user reads pictures better than prose. Explain with screen pictures and short text; an earlier page of layer boxes was not understood.
- Never delete `engram-dashboard-wt2/target` as a whole: the running Engram app and its data (`target/release/data`) are in it.
- `docs/research/mobile-usage-patterns-2026-12-22.md` and the usage page describe Engram as of f9d4eb82, before S52 (ACP) merged. Re-checked on master 2026-12-23: the daemon still sends no "waiting for you" state, claude still runs with permissions bypassed, no client-over-iroh code. The rest of that section was not re-read.

## One-line status · next first action
- Status: three surveys, the system structure page and the slot/tab picture page are done. The question below is asked and unanswered.
- Next: get the answer to "do tabs made on the PC show on the phone, or does each device keep its own?" (proposed: its own; the layout is saved by the PC shell today, Herdr shows PC spaces on the phone). Then settle the last big system question — how a phone is registered with a PC and what it may do (T-183, T-11) — then UI, then PRD/TRD.

## Repo state (measured 20261225-004938)
- Branch v0.5.0/docs/mobile-client-survey at 6f31b5df (S75), pushed, 1 ahead of origin/master 88faf74b before this handoff commit. Docs only; not merged to master (needs the user's go; `integrate.mjs merge --docs-only`).
- Uncommitted on purpose: `.claude/explain/2026-12-22-mobile-usage.html`, `.claude/explain/2026-12-24-mobile-slots.html` — they embed other products' store screenshots and the repository is public.
- Session scratch (images, page builder) is in the temp folder and may vanish; nothing there is needed.

## Verification state
- Run: main re-opened the key citations of all three surveys; each page was rendered with headless Edge and looked at. No re-run command — documents only.
- Not verified: no cross-family review on any survey; no product was tried on a real phone; complaint counts were not recounted; module line counts (shared 28k, to split 12k, PC-only 10k) are a rough script count including comments; whether `src-tauri` builds for Android; Korean typing in xterm.js on Android; speed of long chats in the phone WebView; whether NDK is installed; how claude's question tool behaves in chat mode.

## Failed approaches
- Describing the structure as "PC app / shared / phone app" layer boxes: the user could not follow it. Screens per device and a folder tree worked better.
- `cmd //c start "" <path>` opens a page in the browser quickly; PowerShell calls took about 30–50 s in this session.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt-mobile status --short --branch && git -C I:/Engram/apps/engram-dashboard-wt-mobile log --oneline -3`

## Decisions
### 사용자가 정한 것
- (묻지 않음) 폰에서 할 수 있는 범위 · 상황: 구상 단계, 코드 없음, 화면 수가 크게 달라짐 · 선택지 확인하고 답하는 리모컨 ★ / 폰에서도 거의 다 하기 / 터미널을 그대로 · 고른 것 「일단 기능은 그냥 pc에서 하듯이 다 되는걸 원하고」 · 추천과 갈림 · 조건: 「일단 아직 구상중이긴하는데 다 하는걸원하는데」
- (묻지 않음) 대화와 터미널 중 어디에 힘을 줄지 · 상황: 폰 폭에서 터미널 글자가 작아짐, 에이전트는 띄울 때 한 방식으로 정해짐 · 선택지 대화 기본에 터미널은 되게만 ★ / 둘 다 같은 비중 · 고른 것 「둘다 되게하면 되는데 터미널은 되게만하고 json에 힘주면 되긴함」 · 추천과 같음 · 근거: 「터미널은 우리가 메인이 아니라 json 이긴함」
- (묻지 않음) 먼저 만들 플랫폼 · 상황: Mac 없음, Android SDK는 있음 · 선택지 Android 먼저 ★ / iOS 먼저 · 고른 것 「일단은 안드로이드. 나중에는 ios를 만들거긴 한데」 · 추천과 같음 · 근거(Claude): Windows에서 바로 빌드하고 APK로 설치할 수 있음
- (묻지 않음) 분할과 슬롯을 모바일에서도 쓸지 · 상황: 분할 코드는 PC 셸 안에 있음, 태블릿도 대상 · 선택지 분할은 PC 전용 ★ / 분할과 슬롯도 공용 · 고른 것 「화면 분할되고 슬롯 껴넣을 수 있고, 뭐 그런시긍로 되면 되는데 보통은 테블릿에서도 할거고 pc에서도 할거임」 · 추천과 갈림
- (묻지 않음) 진행 순서 · 상황: 구조와 UI가 정해지지 않음 · 선택지 데몬 상태 신호 PRD 먼저 ★ / 시스템, UI, 작업 순 · 고른 것 「시스템 그림을 풀고, UI를 풀고 작업을 쭉 하면 될것같은데?」 · 추천과 갈림
- (묻지 않음) PC 전용 셸 코드(창, 트레이, 데몬 켜기)를 나누는 방법 · 상황: 셸 모듈 여러 곳에 흩어져 있음 · 선택지 셸 안에서 PC 전용으로 묶어 모듈 분리 ★ / 추상화로 감추기 · 고른 것 「일단 모듈로 빼서 구분하는게 맞지않음?」 「ㅇㅇ 어떻게 분리해야될지 잘 고민해서 해봐」 · 추천과 같음 · 근거(Claude): 공용 코드가 부를 일이 없으면 추상화할 이유가 없음
- (묻지 않음) 외부 확장을 다룰 때 · 상황: 외부 화면을 불러오는 기능이 아직 없음 · 선택지 없음 · 고른 것 「내부 먼저 얘기하고 외부 얘기하자. 외부는 음.. 기능이 좀 제한되야겠지?」 · 추천과 —
- (지적) 「html 봐서는 잘 모르겠네」 → 층 구조 그림 대신 기기별 화면 그림과 폴더 구조로 다시 그림

### Claude decided (all proposals, open to change)
- One project built for PC, Android and iOS (Tauri's default; Paseo and Readest keep one app) instead of a separate phone project. Reason: tablets need the same splits and slots. Discarded: a separate phone app (T3 Code, Orca) — two UI codebases. If `src-tauri` does not build for Android, only the start part is split.
- Shared code never knows PC or mobile. Called by shared code and different per device → trait; never called by shared code → module left out of the other build. Traits to cut at: `Dialer`, `EndpointSource`, `DaemonEnsure`, `WindowHost` / `WindowControl`; a notification trait would be new.
- Slot content is shared, the frame around it is not (10 of 10 products change the frame on a phone; all 5 WebView phone apps share content).
- On a phone the areas of one tab become pages: swipe the header, layout map, tab count, and back for tree → chat. Tablet landscape keeps the split, portrait shows two.
- Layout is chosen by size, not device name: under 600 in width or height = phone, 600–840, 840 and up.
- Cross-family review left out of the surveys: the user asked 「설마 이거 코덱스 리뷰하는건 아니지?」, read as a refusal.

### Open
- The tab question above · phone registration and permission · name of the shared crate · whether Kotlin notification code can sit in the platform crate · exact protocol version match between phone and daemon (a phone app would break on every PC update) · what outside extensions may do.
- S37 two-PC iroh check is the user's to run; needed before a phone can attach.
- Leftover cache `I:/Engram/apps/flake-probe-target` (14 GB) is still there; the user was given the command to delete it. The deletion rule has since changed to plain `rm`.

## Reference paths
- `docs/process/S75-mobile-client/README.md` (direction, proposals, open list) and `structure.html`
- `.claude/explain/2026-12-24-mobile-slots.html` (what the user is looking at)
- `docs/research/mobile-ui-sharing-2026-12-24.md` · `mobile-usage-patterns-2026-12-22.md` · `mobile-client-survey-2026-12-13.md`
- `docs/tracking.md` T-183, T-11, T-149, T-151, T-172, T-109
