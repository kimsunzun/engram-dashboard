# S75 — mobile client (Android first, iOS later; phone and tablet)

The phone and tablet client of the user's own daemon. Canonical decisions: ADR-0551 (one shell crate, pc/ and mobile/) · 0552 - 0555 (the phone's link, rights, refusals, terminal size) · 0556 - 0558 (Android project, restoring, settings with one window).

## Direction from the user (2026-12-24)

- Everything the PC app does, on the phone too: 「일단 기능은 그냥 pc에서 하듯이 다 되는걸 원하고」. Said while still thinking it over (「아직 구상중」).
- Chat (JSON) agents are the focus; the terminal only has to work: 「터미널은 되게만하고 json에 힘주면 되긴함」.
- Android first, iOS later. Tablets count: splits and slots must work there.
- Order: system structure, then UI, then the work.
- PC-only code (windows, tray, starting the daemon) is split off as modules.
- What outside extensions may do is limited; settle the inside first.
- Tabs belong to each device; tabs made on the PC do not show on the phone (2026-12-27): 「pc에서 만든 탭은 폰에 안보여도됨. 어차피 저장도 공유못하잖아」.
- The PC app's UI is being reworked in another session; this topic takes that as given and works on the mobile UI and its functions (2026-12-27): 「넌 UI는 수정한다는거 가만하고, 모바일 UI 및 기능 자체에 집중하면 될듯」. The phone's first screen is designed later (stage 4).
- Order (2026-12-27, replaces "system structure, then UI, then the work"): (1) folders and structure - PC-only shell code into `pc/`, PC behaviour unchanged; (2) the PC screens run on Android as they are; (3) the phone's link to the daemon; (4) mobile-only screens and functions. 「일단 폴더 및 구조 정리는 확실하게 해야지」. Stages 1 to 3 run without further questions: 「이건 취향이 아니라 동일하게 구현하는거니 거기 까지는 나하고 얘기할 필요없이 전부 하면 됨」.
- The structure in `structure.html` is approved: 「ㅇㅇ 아키텍처 확인만 하면 될듯」. The phone attaches to each PC directly and does what the PC app does, library included.
- Registering a phone and approving another PC happen on the PC only: 「ㅇㅇ 맞긴한데」.
- For now the phone opens with the PC's screens and connects from the settings the way PCs do (paste the ID, press Add on the PC); no QR yet: 「첫 페이지는 그냥 pc 같이 뜨고, iorh 옵션? 에서 그냥 똑같이 연결하면되나? 일단은?」.
- Phone or tablet by size: 「니말대로 해상도 기준? 으로 나누는건 맞는데」.
- Everything that can be built now is built, provisionally where a choice is open; the rework comes afterwards in one go and is mostly UI (2026-12-28): 「일단 할수있는건 임시로하고, 나중에 한꺼번에 리팩토링 하는 방향으로 하자. 어차피 리펙토링은 UI 위주일테니 기본기능은 다 얹으면 될것같음.」 Where a screen has several forms (`.claude/explain/2026-12-27-phone-link-and-touch-mocks.html`), the one closest to the PC app is built.
- Notifications (agreed 2026-12-28, built after the basic functions, talked over then): what to tell and when is shared code, because Windows needs it too; showing it is a part per device, on a phone under `src-tauri/src/mobile/<feature>/` with `android.rs` and `ios.rs`. 「알림이란게 난 푸쉬 알림말한거긴한데 윈도우에서도 그런 행위 자체는 있어야되니 어쨋든 공용으로 한다는거지.」 Push to a closed iOS app needs a server and meets ADR-0392: open.
- Checking (2026-12-28): inner functions properly, screens roughly, because they are tested again after the rework; the user tries a real phone; main decides open points by itself and lists them: 「결정하지 않고 이렇게 하는 이유는 바빠서 컨트롤할 시간없어서 대충 너가 먼저 만들라고 하는거.」
- Data use on a mobile network is dealt with later: 「이건 리펙토링 가능한 부분이면 이후에 수정하면 될듯」.

## Proposed, not decided

- One project built for PC, Android and iOS (Tauri's default layout), instead of a separate phone project.
- Shell code splits three ways inside `src-tauri/src/`: shared code (daemon link, tab and split rules), `pc/`, `mobile/`. No new crate at first (2026-12-27; the earlier proposal was a shared crate). Cut at the traits that exist today: `Dialer`, `EndpointSource`, `DaemonEnsure`, `WindowHost` / `WindowControl`.
- Slot content is shared; only the frame around the slots is made for the phone. On a phone each slot added to a tab is one page; a tablet keeps the splits. No layout map on the phone: it only made sense for tabs split on the PC.
- The mobile build only: phone or tablet is decided by the app window's size in dp, not by the device: width under 600 or height under 480 = one slot at a time; width 600 to 840 = two; 840 and up = free splits. It follows rotation, folding and split screen while the app runs. Source: Android window size classes, https://developer.android.com/develop/ui/compose/layouts/adaptive/use-window-size-classes (the numbers and "not intended for isTablet-type logic"; how many slots each size shows is ours). The PC build never switches: a narrow PC window keeps its splits, because the person made them and pop-outs are small on purpose. Most desktop apps read do the same (9 of 12), and VS Code's Agents window applies its phone layout on mobile devices only; Paseo and Readest go by width everywhere.

## Open

- **How a phone is registered and proves who it is: not decided** (user 2026-12-28: 「인증이 어떻게 해야될지 결정이 안됐는데?」). What is built follows the way PCs link (ADR-0552 decision 4: paste the ID, press Add on the PC) and is provisional; its basis was the user's 「그냥 똑같이 연결하면되나? 일단은?」, a question, not a decision. It is built all the same, screens included, and changed later (user 2026-12-28, see Direction).
- The first screen of the phone (`ui-proposals.md` 2 and 3) and how it treats several PCs (3a).
- Data use on a mobile network (stage 4). Today (master 642cc870, read in code): hidden tabs keep receiving (ADR-0056), a view that attaches again asks for the whole replay (ring of 2 MB / 4096 events), although `Subscribe` already takes `after_seq`; nothing on the shell link is compressed as far as a search of the crates shows. The user decided on 2026-09-25 that dropping the subscription of a hidden view is designed with the mobile client (T-151).
- Korean input in the terminal and chat speed in the phone WebView: not measured.
- The two-PC check of S37 (iroh) was run at home 2026-12-26/27: PC to PC works, also over a phone hotspot; the checks left are in `docs/unverified-tests.md` on the S69 branch. It covers daemon to daemon only; a phone client's own connection (T-183) was built after that check (stage 3).

## Documents

| Design | Status |
|---|---|
| `trd-structure.md` - stage 1: PC-only shell code moves to `pc/` | Implemented |
| `trd-port.md` - stage 2: the PC screens on Android | built (Q1, Q2, Q3), reviewed; QA of the whole runs last |
| `trd-phone-link.md` - stage 3: the phone's link to the PC | built (L1, L2a, L3, L4, L5a, L5b), reviewed; QA of the whole runs last |

- `rework-notes.md` — what is provisional, open or known, for the rework that follows (2026-12-28).
- `android-spike.md` — what stopped the shell on Android and what works (2026-12-27).
- `../../research/mobile-port-and-link-conventions-2026-12-27.md` — how other products do what stages 2 and 3 need.

- `ui-proposals.md` — UI proposals for phone and tablet, each with its basis (2026-12-27, not decided).
- `../../research/narrow-desktop-window-and-breakpoints-2026-12-27.md` — narrow PC windows and the phone / tablet limits.
- `../../research/mobile-ui-elements-2026-12-27.md` — navigation, tabs, touch, chat input, terminal, connecting: what other apps do.
- `structure.html` — the mobile structure: who connects to whom, the path of a message, `pc/` · `mobile/` · shared code, phone registration, build order (Korean; approved 2026-12-27).
- `../../research/mobile-client-survey-2026-12-13.md` — framework, iroh, notifications, distribution.
- `../../research/mobile-usage-patterns-2026-12-22.md` — how other tools use the phone. Its section on Engram was read before S52 merged.
- `../../research/mobile-ui-sharing-2026-12-24.md` — which UI layers ten products share.
- Three more pages stay uncommitted in `.claude/explain/` of the worktree `engram-dashboard-wt-mobile` because they embed other products' store screenshots: `2026-12-22-mobile-usage.html`, `2026-12-24-mobile-slots.html` (slots and tabs on a phone; older than the proposals), `2026-12-27-mobile-ui-proposals.html` (other apps beside our proposal, 13 items).
