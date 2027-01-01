# ADR-0600: The PC connection page claims nothing it cannot know: no link while the daemon is gone, the end of a link as its last time

- Status: Accepted (2027-01-01, basis: the two-PC run of 2026-12-31, T-397 and T-398; the user ordered all of it fixed 2027-01-01, 「어쨋든 그것까지 다 해서 QA하고 내가 확인할게.」; the forms are Claude's) · partly replaced by ADR-0607 (decision 1 the page grey while the daemon is not reached, and decision 6 as far as it rests on the grey)
- Related: Amends ADR-0464 (decision 4 on which time is kept) · Amends ADR-0586 (decision 1 for a daemon that is not reached and decision 4 on a request asked again) · ADR-0350 (decision 1: buttons in the main window only) · ADR-0391, ADR-0550 (decision 3: the last list of a PC that is not connected) · `docs/conventions/ui-rules.md` R37, R40, R54, R55 · Amended by ADR-0607 (decision 1 the page grey while the daemon is not reached, and decision 6 as far as it rests on the grey)

## Context
In the two-PC run the settings window went on saying "Connected", in green and with every control usable, for four minutes after the daemon was gone, and the agent tree kept the green dot of the other PC's agents. "Last connected 5 minutes ago" stood on a PC whose link had ended seconds before, since the time was written when a link came up and never when it ended. An answer named a field by its raw key, a Korean dialog carried the daemon's English sentence, "now" stood for 40 s, "Done" kept an empty section on the page, and a typed address could not be cleared while its method was off.

## Decision
1. **While a window has had no connection to its daemon for 1 s, the PC connection page is blocked** as in ADR-0586 decision 1: what the daemon would have to answer is off and grey, with its values readable. The page adds no line and no button of its own: the connection band at the top of the window says the cause, and its button stays in the main window (ADR-0350 decision 1). It ends as soon as the connection is back.
2. **In that time no PC and no phone counts as connected, anywhere in the app**: the page says "Disconnected" without a time, and the agent tree shows the other PCs' groups as those of a PC that is not connected.
3. **"Last connected" is the time the last link to that PC or phone ended**, the daemon's own stop included. The time a link came up is still written and is what stands after a daemon that died; there is no write in between.
4. **A request that was asked again (`reasked`) is worded by the page alone**, like the reasons of ADR-0586 decision 4; so is any refusal whose page sentence already says all the daemon's does.
5. **A success on this page says nothing**: the row that goes is the answer. A section of those who ask goes with its last row; the focus goes to the nearest control that stays.
6. **A typed address stays usable while "External direct connection" is off**, so that it can be changed or cleared (stored data, ADR-0593); an empty field stays grey.

## Rejected alternatives
- **[Reconnect] on the page or in the settings window's band** — ADR-0350 decision 1 keeps the buttons in the main window, by the user. Grounds: code; the band there already says the cause.
- **A line of the page's own beside the band** — the cause would be said twice (R54). Grounds: code.
- **The time written every minute while linked**, so that it is good after a crash too — a write to disk a minute per PC for a rare case; ADR-0464 decision 4 keeps the writes rare. weak.
- **Agents of a PC listed under its old and its new ID shown once, and mail sent to the linked one** (T-398 (7)) — ADR-0391 rejected leaving disconnected copies out of the count, because the address would change its PC silently; a listed PC could take mail meant for another by claiming its agent's ID. Grounds: code. The new-key text says to remove the old ID.

## Rationale
- What a page says about a link comes from the daemon; without one the last word is not news, it is a claim.
- 1 s is the delay ADR-0586's page already uses for a block without a button, so a short drop does not flash.

## Consequences / invariants
- The rule of decision 2 lives in one place, the peer store; no screen asks the connection for it.
- This PC's own agents keep their look while the daemon is gone (not part of this decision).
- After a daemon that died, "Last connected" can be as old as the link was long.
