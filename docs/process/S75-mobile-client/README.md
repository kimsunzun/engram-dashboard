# S75 — mobile client (Android first, iOS later; phone and tablet)

The phone and tablet client of the user's own daemon. Status: design talk with the user, before the PRD. No code.

## Direction from the user (2026-12-24)

- Everything the PC app does, on the phone too: 「일단 기능은 그냥 pc에서 하듯이 다 되는걸 원하고」. Said while still thinking it over (「아직 구상중」).
- Chat (JSON) agents are the focus; the terminal only has to work: 「터미널은 되게만하고 json에 힘주면 되긴함」.
- Android first, iOS later. Tablets count: splits and slots must work there.
- Order: system structure, then UI, then the work.
- PC-only code (windows, tray, starting the daemon) is split off as modules.
- What outside extensions may do is limited; settle the inside first.
- Tabs belong to each device; tabs made on the PC do not show on the phone (2026-12-27): 「pc에서 만든 탭은 폰에 안보여도됨. 어차피 저장도 공유못하잖아」.
- The PC app's UI is being reworked in another session; this topic takes that as given and works on the mobile UI and its functions (2026-12-27): 「넌 UI는 수정한다는거 가만하고, 모바일 UI 및 기능 자체에 집중하면 될듯」. First to settle: the phone's first screen.

## Proposed, not decided

- One project built for PC, Android and iOS (Tauri's default layout), instead of a separate phone project.
- Shell code splits three ways inside `src-tauri/src/`: shared code (daemon link, tab and split rules), `pc/`, `mobile/`. No new crate at first (2026-12-27; the earlier proposal was a shared crate). Cut at the traits that exist today: `Dialer`, `EndpointSource`, `DaemonEnsure`, `WindowHost` / `WindowControl`.
- Slot content is shared; only the frame around the slots is made for the phone. On a phone each slot added to a tab is one page; a tablet keeps the splits. No layout map on the phone: it only made sense for tabs split on the PC.
- The mobile build only: phone or tablet is decided by the app window's size in dp, not by the device: width under 600 or height under 480 = one slot at a time; width 600 to 840 = two; 840 and up = free splits. It follows rotation, folding and split screen while the app runs. Source: Android window size classes, https://developer.android.com/develop/ui/compose/layouts/adaptive/use-window-size-classes (the numbers and "not intended for isTablet-type logic"; how many slots each size shows is ours). The PC build never switches: a narrow PC window keeps its splits, because the person made them and pop-outs are small on purpose. Most desktop apps read do the same (9 of 12), and VS Code's Agents window applies its phone layout on mobile devices only; Paseo and Readest go by width everywhere.
- Order (user's idea 2026-12-27): (1) the PC screens run on Android as they are, (2) the phone's link to the daemon, (3) mobile-only screens and functions. The user wants 1 and 2 done without further questions: 「이건 취향이 아니라 동일하게 구현하는거니 거기 까지는 나하고 얘기할 필요없이 전부 하면 됨」. The daemon's working / your turn / failed signal moves to (3).

## Open

- The first screen of the phone (`ui-proposals.md` 2 and 3) and how it treats several PCs (3a).
- How a phone is registered with a PC and what it may do (T-183, T-11).
- Does `src-tauri` build for Android at all? Not tried. Korean input in the terminal and chat speed in the phone WebView: not measured.
- The two-PC check of S37 (iroh) was run at home 2026-12-26/27: PC to PC works, also over a phone hotspot; the checks left are in `docs/unverified-tests.md` on the S69 branch. It covers daemon to daemon only; a phone client's own connection (T-183) does not exist yet.

## Documents

- `ui-proposals.md` — UI proposals for phone and tablet, each with its basis (2026-12-27, not decided).
- `../../research/narrow-desktop-window-and-breakpoints-2026-12-27.md` — narrow PC windows and the phone / tablet limits.
- `../../research/mobile-ui-elements-2026-12-27.md` — navigation, tabs, touch, chat input, terminal, connecting: what other apps do.
- `structure.html` — the mobile structure: who connects to whom, the path of a message, `pc/` · `mobile/` · shared code, phone registration, build order (Korean; redrawn 2026-12-27, waiting for the user's OK).
- `../../research/mobile-client-survey-2026-12-13.md` — framework, iroh, notifications, distribution.
- `../../research/mobile-usage-patterns-2026-12-22.md` — how other tools use the phone. Its section on Engram was read before S52 merged.
- `../../research/mobile-ui-sharing-2026-12-24.md` — which UI layers ten products share.
- Three more pages stay uncommitted in `.claude/explain/` of the worktree `engram-dashboard-wt-mobile` because they embed other products' store screenshots: `2026-12-22-mobile-usage.html`, `2026-12-24-mobile-slots.html` (slots and tabs on a phone; older than the proposals), `2026-12-27-mobile-ui-proposals.html` (other apps beside our proposal, 13 items).
