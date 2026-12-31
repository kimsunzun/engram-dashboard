# ADR-0604: The end of a terminal spares window programs and what they started

- Status: Accepted (2027-01-01, basis: design review of S103; measurements of ADR-0562; not yet shown to the user)
- Related: Amends ADR-0434 (decision 3) · Amends ADR-0562 (decision 7) · ADR-0603 · ADR-0597

## Context
An agent's end takes its whole process group along. With a plain terminal that would kill a Notepad started from it, unsaved text included, by a mere `exit`.

## Decision
1. **At the regular end of a terminal** (closed, its own exit, the daemon stops) **the members of its group are ended one by one, before the console is closed; window programs (PE subsystem GUI) and what they started are spared.** A program whose file cannot be read is spared only if it has a visible window.
2. Hidden servers and programs with a console of their own end, as with an agent.
3. Kill-on-close stays on the group until then, so a daemon that dies takes everything along, as today.
4. The close of the console runs beside, and nothing waits for it: a spared program can still be attached, and the close can hang then (ADR-0562 decision 7). The terminal ends on the shell's exit code. A window program that has attached itself to this console ends with the console (measured 2027-01-01).
5. Agents keep the end they have.

## Rejected alternatives
- **The group's end as for agents** — loses unsaved work in a window program. Grounds: code (`KILL_ON_JOB_CLOSE`, no breakaway).
- **No group, only the console's close** — it hung with a writer attached. Grounds: measured (ADR-0562).

## Rationale
- In Windows Terminal window programs live on (from knowledge, its source was not checked).

## Consequences / invariants
- Before the console closes no console program of the group may be left, except below a window program, or beside one when the end could not be completed.
- An end that cannot be completed (the list of members cannot be read, one does not go in time) ends the whole group if no window program is known in it; with one it lets go, and what is left is logged.
- Limit: a program whose parent was over before anyone looked at it counts as an orphan and ends.
