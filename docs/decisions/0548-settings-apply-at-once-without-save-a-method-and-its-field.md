# ADR-0548: Settings apply at once without Save; a method and its field are one control; the switch turns Same network on when no method is on

- Status: Accepted (2026-12-27, basis: user decisions 2026-12-27 on the settings look, the relay and the page order (`docs/conventions/ui-rules.md` R26, R31 – R33, R38) + S79 TRD §4 review passed (full, Claude + Codex, third reviewer) 2026-12-27; no Save, Same network with the switch and the language row are Claude's, on the user's rule that an outside basis is enough; decision 5's condition is decision pending; decisions 3 – 5 made more exact while building, 2026-12-27)
- Related: Amends ADR-0463 (decision 1 same network off by default) · Amends ADR-0512 (decisions 1 and 2 the card with Save and decision 3 for switches and decision 5 the leave prompt) · Amends ADR-0372 (no UI control for now) · ADR-0392 (no external access until asked) · ADR-0394 (an agent's network change is a request) · ADR-0465 (LAN name) · ADR-0546 (shared parts) · ADR-0549 (the approval question) · `docs/conventions/ui-rules.md` R31 – R33, R38 · `docs/conventions/settings-ui-conventions.md` · `docs/process/S79-chrome-ui/trd.md` (§4, D1, D2) · `docs/research/ui-behaviour-basis-2026-12-27.md` (§1, §5) · `crates/engram-dashboard-daemon/src/link/peer/trusted.rs` · `src/slots/settings/settingSender.ts` · `src/slots/settings/leaveCheck.ts` · `src/slots/settings/pcLink/PcConnectionTab.tsx`

## Context
ADR-0512 gave the connection methods one card with [Discard] and [Save] while the rest of the page acted at once, and the leave prompt grew around the unsent drafts. The user then chose Chrome's look for settings (R26), and Chrome's settings pages have no Save. ADR-0463 left every method off when the master switch goes on, so turning "Connect with other PCs" on ran nothing until a second control was found. ADR-0372 kept the UI language reachable only by command.

## Decision
1. **No [Save] and no [Discard] on a settings page.** A switch applies when pressed, a field on Enter or when left. (Claude, on Chrome's settings pages. This changes the user's 2026-12-11 and 2026-12-12 choices recorded in ADR-0512; the user was told twice and did not object — S69 handoff.)
2. **What a control shows** is its own unsent or unanswered value, else the daemon's state. A pushed state never replaces a value being typed or sent. After a refusal or a timeout a typed value stays with the error under it; a switch goes back to the daemon's state with the error under its row.
3. **A connection method and its field are one control** (relay and address, lookup and address, direct and port): turning the method on sends the field's text in the same change, and a refusal leaves the method off. Turning the master switch on waits for them (Claude):
   - The press first sends the open values of the methods that are on, a refused or unanswered one again, and waits for every open send of the methods. While a value is refused or unanswered the switch stays off and its row names the field.
   - This PC's Name counts as such a value when turning on will announce it: Same network is shown on, or no method is on and the daemon will turn it on. No second press accepts it. Turning Same network on while the link is already on waits for an open Name in the same way: it announces the name at once, so it stays off, with the line under its own row, while the Name is refused or unanswered.
   - An on or off of a method that did not land holds the switch back too, because the screen then shows something else than the person asked for. This one has a way out: a press at least one second after the line could be read accepts the methods as the screen shows them. A later failure is a new one and holds again. Only a refusal of the value itself (`INVALID_ARGUMENT`) asks for a correction and is never accepted by a second press. Any other refusal of turning a method on, such as a failed save, counts like an on or off that got no answer.
   - Switching off again while it waits cancels it, and so does leaving the page. A method or the Name changed while the change that turns the link on is out goes after it.
4. **Leaving** sends the focused field first and waits for open sends. A question comes only when a value was refused or not answered: "Changes you made may not be saved", [Leave] or [Cancel]. [Leave] drops the typed value. Which leaves are checked stays as in ADR-0512 decision 5: a person's leave from inside the page, a pop-out's own ✕ included. The OS close of a window, tray, Quit, a tab drag, a reload and commands still skip the check, and a value not sent goes with the page.
5. **Turning "Connect with other PCs" on turns "Same network" on when no connection method is on** and the change does not name `lan` itself (Claude). It fires only on off → on and is decided in the daemon, so the page, the CLI and an agent's request behave alike, and the approval question describes the settings after the change. Relay, direct and lookup are never turned on by it.
   - **What the page sends** with the switch: every method's on or off as the screen shows it, and the value of each method that is on, and the Name as shown whenever turning on will announce it (decision 3). Only when none is on it names relay, direct and lookup as off and leaves `lan` out, so that the daemon's rule turns Same network on.
   - **Decision pending — "only when no method is on".** R31 says the switch turns "Same network" on always; the user has not seen the narrower rule. Reason for the default: not adding a method to one the person chose. Changing it to "always" is cheap. The user was told that Same network follows the switch and gave no answer.
6. **The relay stays off with the switch** (user, 「기본 끄자 회사에도 써야되니.」): its server learns the ID and the IP address. The switch's description says that turning it on makes this PC's name and ID visible on the same network.
7. **The UI language is a row on the settings page and applies at once** (Claude), on a new first tab, General. It writes the existing `ui.language` setting; the commands stay.

## Rejected alternatives
- **The card with [Save] and [Discard] (ADR-0512 decision 1)** — two ways of applying on one page, and Chrome's settings have none. Grounds: survey. Chosen by the user on 2026-12-11; see decision 1.
- **[Save] [Discard] [Cancel] on leaving** — nothing is unsent any more except a value the daemon refused, which [Save] cannot fix. Follows from decision 1.
- **The switch turns no method on (ADR-0463 decision 1)** — the switch then does nothing visible; Syncthing starts with discovery on (`lib/config/optionsconfiguration.go`). Grounds: code read in source.
- **Turn the relay on with the switch** — Claude's recommendation, since PCs on different networks need it. Rejected directly by the user (decision 6).
- **Apply the Same network rule in the page** — the CLI and an agent's request would get another result than the page. Grounds: code.
- **Send only the switch, without the methods** — a method another window or an agent turned on meanwhile would start without the screen having shown it. Grounds: code (`turningOn`).
- **Name `lan` as off when no method is on** — the daemon obeys a named `lan`, so the switch would go on with nothing running. Grounds: code (`trusted.rs` `applied_to`).
- **Keep the switch back until a failed on or off of a method lands** — there is no value to correct, so while the daemon keeps refusing it the switch could not go on at all. weak (Claude).
- **Send a method's switch and its field apart** — the method would start with a stored value the screen does not show. Grounds: code.
- **Language by command only (ADR-0372)** — it was put off, not refused; Chrome, PowerToys and Windows keep it on a settings page. Grounds: survey.

## Rationale
- At once: Chrome (settings), Syncthing and LocalSend (language). A General page with the language: PowerToys (`ui-behaviour-basis-2026-12-27.md` §5).
- "Same network" shows the name and ID only on the LAN and contacts no server.

## Consequences / invariants
- Still in force: ADR-0463's master switch, the four methods, their stored values and "nothing runs until the user turns it on"; ADR-0512 decision 3 for typed text, decision 4 (the Name), which leaves are checked in decision 5, and decision 6; ADR-0372's live change in every window.
- One hook holds the send rules for every settings control (one send in flight per control, newest value wins, an older read is dropped). A control that sends on its own breaks decision 2.
- An explicit `--lan false` in the same change is obeyed.
- The one second of decision 3 is not a hold of the button (ADR-0547): the press works, but one sooner does not count as having read the line.
- `docs/conventions/settings-ui-conventions.md` rules 2 – 5 and 7 state this ADR for settings pages; their earlier text (the card with [Save] and [Discard], ADR-0512) is replaced.
