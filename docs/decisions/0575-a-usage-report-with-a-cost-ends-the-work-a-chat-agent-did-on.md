# ADR-0575: A usage report with a cost ends the work a chat agent did on its own

- Status: Accepted (2026-12-29, basis: S94, read from the source of the pinned adapter claude-agent-acp 0.115.0; the decision is Claude's, the user left bugs with a clear fix to it 2026-12-28)
- Related: Amends ADR-0565 (consequence, output an agent makes on its own leaves the row on) · ADR-0226 (decision 8, the waiting tail) · ADR-0475 (facts of a harness stand in its plugin's manifest) · ADR-0476 (decision 10, the end of a replay) · `docs/process/S94-small-tracking-bugs/README.md` · tracking T-355

## Context
claude also works without a prompt: a scheduled prompt, a finished background task. Its output switched the "Wait … Ns" row on, and nothing ended it before the next prompt's end, since the bridge ends a turn only at a prompt's answer, a cancel and the end of a loaded history. ACP has no message for such an end. The adapter reports a `usage_update` with a `cost` at a result of the SDK whose usage is known, also for work of its own, and at no other place.

## Decision
1. A harness declares in its manifest what a cost means: `chat.usage_cost` = `"figure"` (default) or `"ends-work"`. Only claude declares the second.
2. With `"ends-work"`, a usage report with a cost ends the work when no prompt runs and no cancel is held: what is open is flushed and one `TurnEnd` with `Completed` follows, only if something was drawn since the last end.
3. That end goes the unobserved way. It counts no turn and touches no mail (the rule of ADR-0565).

## Rejected alternatives
- **The adapter's own start and end messages** (its `asyncTasks` capability) — an extension of one vendor that also brings task updates the bridge does not know. Grounds: code.
- **The row only for a prompt of the user** — hides real work and takes Esc away from it. Grounds: code.
- **A time limit on the row** — a workaround. Grounds: weak.
- **Key on the origin mark of the usage** — a scheduled prompt has none. Grounds: code.

## Rationale
The draft of ACP version 2 has the same model: an agent may start work by itself and says when it is idle again ([prompt lifecycle](https://agentclientprotocol.com/rfds/v2/prompt)). When the pinned adapter speaks it, that message replaces this rule.

## Consequences / invariants
- The rule leans on one adapter version: check at every change of the pin that a cost still comes only at a result.
- The row stays on after a result without a known usage, and a background agent that writes after the end switches it on again until the next result.
- Not measured with a real claude; no recording of such work exists.
