# S75 - what the rework finds

The phone app was built in one go so that every basic function works (user 2026-12-28: 「일단 할수있는건 임시로하고, 나중에 한꺼번에 리팩토링 하는 방향으로 하자」). This page lists what is provisional, what is open and what is known, so that the rework need not search for it. Defects have rows in `docs/tracking.md`; checks nobody ran are in `docs/unverified-tests.md`.

## Open - the user talks it over

| What | Built now | Where |
|---|---|---|
| How a phone is registered and proves itself | paste the PC's ID on the phone, press Add on the PC; the steps stand in files of their own | ADR-0552 decision 4 · `pcLink/AddPhoneDialog.tsx`, `pcLink/knocks.tsx`, `phoneLink/PhonePcDialog.tsx`, the waiting band |
| Notifications | nothing | what to tell and when is shared code, showing it a part per device (`src-tauri/src/mobile/<feature>/`); push to a closed iOS app needs a server and meets ADR-0392 |
| The terminal's size on a phone | the PC's size, scrolled sideways | ADR-0555 (Proposed) |
| The first screen of a phone, one slot per page, several PCs, data use on a mobile line | the PC's screens | README "Open", `ui-proposals.md` |

## Decided by the main session, to be looked at

- One tap on an agent opens it (the slot that shows it, else a free slot, else a new tab); on a stopped one it starts it first. The PC's double click on a running agent does nothing (ui-rules R43).
- A phone never holds an agent back while the PC app views it (ADR-0563).
- "Allow phones to connect" and adding a PC on the phone turn "Same network" on, as the PCs' switch does (ADR-0552 decision 5).
- "No internet connection" over a link that is up shows after 3 s without an answer (unverified value).
- A phone asks about its screen only from three unsettled starts in a row on (ADR-0561).

## Provisional screens

- **Settings on a phone** keep the PC's two columns: the list takes 180 of 412 dp, an ID wraps to four lines. The mock with a list first and a page after it is drawn.
- **Every filled slot has a 48 px strip** for its "more" button, in landscape too; a band covers the top slot's strip until it is closed.
- The smallest pane under a finger is 78 px, in both directions, because page and shell share one number.
- The Add PC dialog with the keyboard up: its buttons are cut off at the bottom edge (seen on a capture of 2026-12-28, 1080 x 2400).
- **Seen at one size only:** Pixel 6 (1080 x 2400, 412 dp), upright; three captures in landscape. No small phone, foldable or tablet.
- The title row keeps the PC's height. The band's warning triangle stands on "Connecting…" too. With several empty slots each says "No PC added yet".
- The folder picker starts at home and the drives, not at the present folder. A finger scrolls a terminal without momentum, and a program with a screen of its own gets no wheel.
- [Graph] and going to an item close the dialog of a refused start.
- A tap on the large + of an empty slot does nothing, only a long press opens the menu; the empty agent tree says "right-click to create one" (T-354).
- A slow drive answers the folder picker's first tap with "The folder did not answer"; the next tap works.
- The two switches of the PC connection page name only that the PC becomes visible; that the links of the other kind restart is said by the commands' answers alone.
- Texts that say "right-click" or "double-click" are unchanged on a phone. Many texts are the coder's own wording; the reports name them.
- Back on a phone passes the preset detail card by and then leaves the app; Back with text selected leaves it too.

## Structure

- `src-tauri/src/pc/` and `mobile/` are named by `lib.rs` only (ADR-0551); `src/device/` holds touch and phone parts of the page.
- Who is a finger is decided in `src/device/presses.ts` alone, who is a phone in `src/device/phone.ts` alone.
- What a phone may do is one table, `crates/engram-dashboard-daemon/src/phone/rights.rs`; the page's copy is `src/api/pcOnly.ts`, compared by a test.
- What the page drops for another PC is one place, `src/store/daemonReplaced.ts`; a new store that keeps something of a daemon goes in there.
- CLAUDE.md "Modules" and "Platform neutrality" do not name `pc/`, `mobile/` or phones yet: the two lines wait for the user (README of this folder).
- `applicationIdSuffix ".dev"` of ADR-0556 decision 4 is missing in `src-tauri/gen/android/app/build.gradle.kts`: a debug build replaces a release build of the app.

## Mocks

Alternatives for every screen above, beside other apps: `.claude/explain/2026-12-27-phone-link-and-touch-mocks.html` in the worktree `engram-dashboard-wt-mobile` (not committed: it embeds other products' screenshots).
