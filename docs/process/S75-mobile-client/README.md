# S75 — mobile client (Android first, iOS later; phone and tablet)

The phone and tablet client of the user's own daemon. Status: design talk with the user, before the PRD. No code.

## Direction from the user (2026-12-24)

- Everything the PC app does, on the phone too: 「일단 기능은 그냥 pc에서 하듯이 다 되는걸 원하고」. Said while still thinking it over (「아직 구상중」).
- Chat (JSON) agents are the focus; the terminal only has to work: 「터미널은 되게만하고 json에 힘주면 되긴함」.
- Android first, iOS later. Tablets count: splits and slots must work there.
- Order: system structure, then UI, then the work.
- PC-only code (windows, tray, starting the daemon) is split off as modules.
- What outside extensions may do is limited; settle the inside first.

## Proposed, not decided

- One project built for PC, Android and iOS (Tauri's default layout), instead of a separate phone project.
- Shell code splits three ways: a shared crate (daemon link, tab and split rules), PC-only modules, mobile-only modules. Cut at the traits that exist today: `Dialer`, `EndpointSource`, `DaemonEnsure`, `WindowHost` / `WindowControl`.
- Slot content is shared; only the frame around the slots is made for the phone. Splits of one tab become pages on a phone; a tablet keeps the splits.
- First piece of work: the daemon publishes working / your turn / failed. It needs no phone and no iroh check.

## Open

- Do tabs made on the PC show on the phone, or does each device keep its own? (asked 2026-12-24, no answer yet; proposed: its own)
- How a phone is registered with a PC and what it may do (T-183, T-11).
- Does `src-tauri` build for Android at all? Not tried. Korean input in the terminal and chat speed in the phone WebView: not measured.
- The two-PC check of S37 (iroh) is still the user's to run.

## Documents

- `structure.html` — whole system, module split, build outputs, folders (Korean, proposal).
- `../../research/mobile-client-survey-2026-12-13.md` — framework, iroh, notifications, distribution.
- `../../research/mobile-usage-patterns-2026-12-22.md` — how other tools use the phone. Its section on Engram was read before S52 merged.
- `../../research/mobile-ui-sharing-2026-12-24.md` — which UI layers ten products share.
- Two more pages stay uncommitted in `.claude/explain/` of the worktree `engram-dashboard-wt-mobile` because they embed other products' store screenshots: `2026-12-22-mobile-usage.html`, `2026-12-24-mobile-slots.html` (slots and tabs on a phone).
