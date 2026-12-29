# ADR-0577: A pick in the monitoring picker moves the keyboard focus into the slot it fills

- Status: Accepted (2026-12-29, basis: the user's rule of 2026-12-28 「사례 없으면 나에게 물어보고 아니면 얘기하고 진행하면됨」, 「범용사례여야됨」; precedent VS Code)
- Related: Amends ADR-0531 (decision 5, focus after a selection) · ADR-0569 (who gets a lost focus in the shown tab) · `docs/conventions/ui-rules.md` R44 · `docs/research/open-ui-choices-other-products-2026-12-28.md` 9 · tracking T-273 · Amends ADR-0569 (consequence, the picker's case left open)

## Context
After an agent was chosen in the picker the focus stayed on the page body and typing went nowhere. ADR-0531 left the choice open.

## Decision
1. A person's pick leaves one request: this tab, this slot, this agent. When the slot shows that agent, the focus goes to its content by the rule of ADR-0569, and the layout's focused slot follows.
2. The request ends without effect when the person presses or focuses another slot, another tab is shown, another slot fills the tab once the agent is there (ADR-0574), F6 goes on (ADR-0571), the slot closes or gets something else, the agent ends, the assignment is refused, or a newer pick comes.
   A key still held from the pick does nothing where the focus went, except Esc.
3. An agent's command never moves the focus.
4. "Show agent" by a finger's tap stays as it is: a tap must not open the phone's keyboard.

## Rejected alternatives
- **Leave the focus on the body** (as before) — typing goes nowhere. Grounds: code.
- **A time limit on the request** — what ends it is what the person does, not a clock. Grounds: weak.
- **Give the focus back to what opened the picker** — that is the empty slot, which is gone. Grounds: code.

## Rationale
VS Code's quick open puts the focus into the file it opened ([anythingQuickAccess.ts](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/workbench/contrib/search/browser/anythingQuickAccess.ts#L1250-L1274)); the WAI-ARIA dialog pattern lets the focus go to the next logical step instead of the opener ([Dialog](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/)).

## Consequences / invariants
- `ShownTabFocus` stays the only place that gives the focus to a slot's content.
