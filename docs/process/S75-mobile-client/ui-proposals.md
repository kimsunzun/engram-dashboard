# S75 — UI proposals for phone and tablet

Status: proposed 2026-12-27, not decided. No code. The page the user reads, with other apps beside our proposal, is `.claude/explain/2026-12-27-mobile-ui-proposals.html` in the worktree `engram-dashboard-wt-mobile`; it stays uncommitted because it embeds store screenshots of other products.

Premises from the user: everything the PC app does also works on the phone; chat agents first, the terminal only has to work; Android first; tabs belong to each device; a tablet splits slots like the PC.

Reports: [N] = `../../research/narrow-desktop-window-and-breakpoints-2026-12-27.md` · [E1]–[E11] = sections of `../../research/mobile-ui-elements-2026-12-27.md` · [U] = `../../research/mobile-usage-patterns-2026-12-22.md` · [S] = `../../research/mobile-ui-sharing-2026-12-24.md`. The links to source code and official pages are in the reports.

## Frame

| # | Proposal | Basis |
|---|---|---|
| 1 | Mobile build only: width under 600 dp or height under 480 = one slot at a time; 600 to 840 = two; 840 and up = free splits. A PC window never switches | Android window size classes; VS Code's Agents window applies its phone layout on mobile devices only; 9 of 12 desktop apps do not switch [N]. How many slots each size shows is ours |
| 2 | Phone home = the agent list. Bottom bar with two places: Agents, Tabs. Settings = a gear at the top right | Herdr is the closest: Inbox and Spaces at the bottom, gear at the top (App Store screenshots, 2026-12-27); Orca and Moshi put the gear at the top too; Telegram has settings in its bar; none in Paseo, T3 Code. Two places is under the three to five Material names [E1] |
| 3 | The first screen is the agent tree (who is under whom), with agents waiting for the person in a group above it; the group goes away when empty. Before any PC is registered the first screen offers the QR scan | Herdr, Moshi and Orca lift them; T3 Code and the Claude app mark them in place [U]. Needs a state signal the daemon does not send today |
| 3a | Several PCs: one screen, one tree per PC under its name; the waiting group on top collects all PCs and names the PC. With one PC its name line is hidden. The phone connects to each registered PC directly, not through another PC. A PC that is off keeps its last known list, dimmed. A PC only linked to a registered one shows as "not registered on this phone" and starts the registration | Herdr groups by machine and has one inbox for all; T3 Code mixes all PCs and writes the PC on each row; Orca opens a PC first; Codex pairs each phone with each host; Moshi hides the host rail with one host [E9][U]. Direct: T-183 (research 2026-11-26 chose it over routing through a local daemon). Today the PC link carries mail and agent name, id and live / asleep only (S37 R16), so an unregistered PC's agents cannot be opened |
| 4 | The Tabs button shows the number of open tabs and opens them as cards with the names of their slots: open, close with ✕, new tab | Obsidian phone (button in the bottom bar), Chrome; a list instead of cards in current Orca and Paseo [E2] |
| 5 | Next slot of a tab: swipe the header; dots under the title show the place. Tapping the title shows the slots of the tab as tiles, with "add a slot" there | Herdr: header swipe, dots under the title, tiles of all panes with an add button (App Store screenshots); Obsidian swipes the bottom bar, Chrome the toolbar; Moshi and Blink swipe the content [E3]. A gesture needs a visible way too (Slack, Apple) |
| 6 | Adding a slot on a phone asks only for its content, not for a direction | No peer lets a person split on a phone [E5]; the content list is the PC's "New content" menu |
| 7 | Tablet: tabs on top and splits as on the PC; dividers get a 48 dp touch area | Obsidian on iPad shows two groups side by side, each with its tabs on top; Herdr on iPad shows the panes of a tab beside its list (App Store screenshots); divider areas of 24 to 44 in Orca, Paseo, T3 Code [E5] |

## Touch

| # | Proposal | Basis |
|---|---|---|
| 8 | Right click = long press, and the same menu from a visible "⋮"; it opens as a bottom sheet on a phone. Double click = one tap | Orca, Paseo; Apple asks for the visible way [E4]; bottom sheet: Readest, Home Assistant, Paseo [S] |
| 9 | Moving an agent under another one = a "Move to…" menu item | Moshi; no app was found that does it by touch drag [E4] |
| 10 | Delete = menu, then a confirmation; never a swipe. Interrupting a response = one tap | T3 Code, Orca, Moshi, Paseo; accidental swipe reports on the Claude app [E10] |
| 11 | Touch targets of at least 48 dp | Android; covers Apple's 44 pt [E11] |

## Chat and terminal

| # | Proposal | Basis |
|---|---|---|
| 12 | The software keyboard's Enter makes a new line; a button sends. The PC keeps Enter = send | Paseo in source; T3 Code and Orca likely [E6] |
| 13 | Send and stop share one spot: with text it sends, empty during a response it stops | Paseo, T3 Code; separate in Orca, Moshi (2 : 2) [E6] |
| 14 | Tool output stays one line and opens in place, as on the PC | T3 Code, Orca, Moshi; Paseo uses a sheet [E6] |
| 15 | Terminal: a row with Esc, Tab, Ctrl, arrows, Paste; pinch changes the text size; looking from the phone does not resize the PC's terminal | Key row in all five; pinch in Orca, Moshi, Blink [E8]; no resize: Herdr — the rules differ widely [U] |

## Other screens

| # | Proposal | Basis |
|---|---|---|
| 16 | Settings and the library go one level per screen with a back button | Paseo, T3 Code, Android list-detail [E7]. Three levels (folder, list, detail) have no example |
| 17 | Adding a PC: for now paste its ID in the settings and press Add on the PC, as between PCs (user 2026-12-27). A QR scan comes with stage 4 | QR first in Orca, T3 Code, Paseo, Codex [E9]; pasting an ID = the PC link screens of this app |
| 18 | A lost link shows as a small status near the title; what is on screen stays readable | T3 Code, Orca; Paseo uses a toast [E9] |
| 19 | Notifications for "your turn" and "failed"; a tap opens that agent | [U]; needs the same signal as 3 |

## For the user to decide

- 2 and 3 (first screen), 3a (several PCs: direct or through one PC), 17 with what a registered phone may do (T-183, T-11). The rest follows the common pattern or the PC app and changes only on objection.
