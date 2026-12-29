# ADR-0582: A start refused by what the roster summary finds itself is not recorded as a failure

- Status: Accepted (2026-12-29, basis: user in conversation 2026-12-29 「이건 그냥 버그 아니야?」 when shown that the mark stays after the preset is repaired; the rule itself is Claude's)
- Related: ADR-0173 (the failure mark in the tree) · ADR-0387 (what blocks a launch) · ADR-0426 (when the page reads the summary again) · tracking T-340 (8) · Amends ADR-0172 (decision 1 for a launch block the summary finds) · Amends ADR-0348 (decision 6 for a launch block the summary finds)

## Context
An agent whose preset has a problem is refused at its start and gets ⊘ in the agent tree. After the preset was repaired the reason went away, but ⊘ stayed until the next successful start. Two sources draw that mark: `agent.rosterSummary`, which resolves the agent's presets on every read and so follows a repair, and the agent's last failure (ADR-0172), which only a successful start clears. The refusal was written into both.

## Decision
1. **A launch block whose rows the roster summary finds by itself writes no last failure.** An older last failure stays as it is: nothing was tried, so there is no ground to write or to clear.
2. **A block with at least one row that only the launch check finds is recorded as before** (`LaunchBlocked::launch_only`: the working folder, the command line). The summary does not see those, and a launch from the bus keeps no `last_refusal`, so without the record nothing would show them.
3. **It holds for every start** — new and resumed, from the screen, the bus and the daemon's own.
4. Every other failure is recorded and cleared as ADR-0172 says, a launch refused after "Preparing" (ADR-0504) included.

## Rejected alternatives
- **Clear the record when the library changes** — a second place that clears it, and it would have to know which failures a preset can cause; ADR-0172 keeps one clearing point for that reason. Grounds: code.
- **Hide the mark on the page when the summary says the agent is fine** — the page would also hide failures the summary knows nothing of, such as a program that could not be started. Grounds: code.
- **Leave it** — the mark says "cannot be used" about an agent that can be started. Rejected directly by the user (called a bug).

## Rationale
JetBrains IDEs mark a run configuration that has a problem and check it again by themselves (`docs/research/open-ui-choices-other-products-2026-12-28.md`).

## Consequences / invariants
- ★The rows of a block split by who can find them.★ A new check that only the launch runs must put its rows into `launch_only`; otherwise its refusal leaves no mark once the page has read the summary.
- The mark of such an agent now depends on the summary alone, so the page must read the summary again after a refused start.
