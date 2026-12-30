# ADR-0549: The approval question says who wants to do what, in structured fields, with two answers for an agent request and a put-off mark

- Status: Accepted (2026-12-27, basis: user decisions 2026-12-27 (`docs/conventions/ui-rules.md` R29, option 가 of `docs/process/S37-multi-daemon/approval-look.html`; the third button: 「나중에 문제 되면 그때 넣던가 하지」) + S79 TRD §5 review passed (full, Claude + Codex, third reviewer) 2026-12-27; the wire fields, the put-off mark, where "Not this run" sits and decisions 8 – 10 are Claude's; decisions 8 – 10 added while building, 2026-12-27) · partly replaced by ADR-0586 (decision 5 on what Not this run does and where it sits and decision 8 on the OS dialog)
- Related: Amends ADR-0467 (decision 3 choices and heading and decision 4 the answer in the question) · Amends ADR-0468 (decision 2 answers and default of the popup) · Amends ADR-0394 (decision 6 question content) · ADR-0389 (trusted list, adopting an identity) · ADR-0406 (dialog text in the daemon) · ADR-0484 (shared Modal) · ADR-0519 (refusal lines) · ADR-0546 (shared parts) · ADR-0547 (the one-second hold) · `docs/conventions/ui-rules.md` R29 · `docs/process/S79-chrome-ui/trd.md` (§5, D3) · `docs/research/dialog-look-and-approval-2026-12-27.md` (§3) · `crates/engram-dashboard-daemon/src/link/peer/approvals.rs` · `crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs` · `crates/engram-dashboard-daemon/src/link/peer/trusted.rs` · `crates/engram-dashboard-platform/src/approval.rs` · tracking T-291 · Amended by ADR-0586 (decision 5 on what Not this run does and where it sits and decision 8 on the OS dialog)

## Context
The approval question reached the page as finished lines of text. In the two-PC test it said three times who was asking, put the 64-digit PC ID, the agent ID and the request number among the lines to read, and named the change fourth (T-291; user 「이 팝업 내용 맘에 안드는데」, 「문구들도 좀 이상한데?」). Its third button, "Deny & don't ask again", refused every request of that agent until the daemon restarted.

## Decision
1. **The title says who wants to do what** ("Agent builder wants to rename a PC"). The change comes right under it in its own block, then one line on what follows. IDs and the request number are behind Details, except the full PC ID of a request to add a PC, which always shows because the person has to compare it (user, R29).
2. **Structured fields on the wire**, all optional: title, changes (label, from, to), consequence, notes that are always visible (such as "asks after mail from PC …"), details, and the ID to compare. One question model in `approvals/text.rs` makes both these fields and the finished text of the OS dialog, in the same words. A page that gets no title shows the old lines.
3. **An agent request has two answers, Deny and Allow**, both ordinary buttons, neither in the accent colour (user, 「그냥 거부 버튼 없애고」). The popup, the card in Settings and the OS dialog drop the third. Esc still denies.
4. **`peer.deny`'s `stop_asking` stays** as a human-only command and still refuses that agent until the daemon restarts; it only loses its button.
5. **The trusted list changed outside the app** is answered with Later or Accept. "Not this run" sits only on its card in Settings, so the repeat can still be silenced.
6. **Put-off mark.** After Later the question stays in the state with `put_off`. The popup, its "N more waiting" count and the OS dialog skip it until its hold ends; then the mark goes and it is asked again.
7. **Adopting an identity keeps its three answers**, because "Start fresh" has no other way in.
8. **A long trusted list in the OS dialog.** It shows five PCs with their full ID and up to ten more by name and the end of the ID, with a line that sends the person to the full IDs in Engram. Past 15 PCs it says how many are missing and offers only Later; the list is then accepted in the app, which always gets every PC with its full ID.
9. **Every asking has a number** (`presentation`). Later, and the asking again after it, draw a new one. An answer that names an older number is refused and the question stays as it is, so a popup or dialog left on screen never answers the asking after the one it shows. The popup and the OS dialog always answer by number; `peer.approve` and `peer.deny` without one answer whatever is listed under that request.
10. **A network request whose effect moved is asked again.** If approving would now put something into use that the question did not show as in use (the switch, a method, its server, port or LAN name), nothing is applied and the same change is asked again from the settings now, saying why. If only settings changed that put nothing new into use, it is applied and the answer names the fields that had moved.

**What stays of ADR-0467 decision 5:** the 10-minute hold of a system question put off (`NOT_NOW_HOLD`) is unchanged. New is only that the question stays listed, marked, while it runs.

## Rejected alternatives
- **The question as title with a filled Allow, as VS Code's tool approval (option 나)** — a filled Allow invites an unread press. weak, rejected directly by the user.
- **A table with Deny filled, as Windows UAC (option 다)** — weak, rejected directly by the user.
- **Keep "Deny & don't ask again" on the question** — one press refused every request of that agent, and no agent app surveyed has such a button. Grounds: survey. Rejected directly by the user (it had been kept on 2026-12-09).
- **Remove `stop_asking` from the command too** — the trusted-list question still uses it (`docs/process/S79-chrome-ui/ui-inventory.md` §5). Grounds: code.
- **Build the title and the change in the page from the finished lines** — the page would have to parse text, and the OS dialog and the popup could say different things. Grounds: code.
- **Every PC with its full ID in the OS dialog** — the Task Dialog does not scroll; five full PCs and ten short ones already make it 651 px high, 966 px with the longest names. Grounds: measured (Windows 11, 2026-12-27).
- **Accept in the OS dialog with a count of the PCs not shown** — the person would say yes to PCs nobody showed. The end of an ID is no check either: an end can be made to match. Grounds: code.
- **Apply an approved network request to whatever the settings are now** — it could turn the switch on, or contact a server, that the question never showed. Grounds: code (`trusted.rs` `check_as_asked`).
- **"Not this run" in the popup** — a third button on the question that decision 3 just shortened. weak (Claude; cheap to change, TRD D3).

## Rationale
- Chrome's permission prompt: "{site} wants to", one line per permission, Block and Allow in the same weight (`dialog-look-and-approval-2026-12-27.md` §3, source read).
- An agent that repeats itself is still bounded: identical requests are merged, at most 8 wait, and one new question per kind a minute is shown (ADR-0467 decision 2).

## Consequences / invariants
- The word "agent" and the length cap on names an agent gives stay in the title, so a name cannot pass for the system (ADR-0394 decision 6).
- Every sentence of the OS dialog's text lands in a field; a test goes through every question kind. The one exception is the shortened list of decision 8: those lines stand only in the OS dialog, and the app gets the PCs in full.
- The OS dialog never offers Accept for a trusted list it does not show whole, name by name. A new question that can outgrow the dialog follows the same rule.
- Unchanged: who may ask and who may answer (ADR-0394 decisions 1 – 3 and 7), the route and one question at a time (ADR-0468 decisions 1 and 3), closing the question = Deny. The popup has no default button any more: its focus is on the box (ADR-0547).
- The third button of the native dialog becomes optional; agent requests pass none.
