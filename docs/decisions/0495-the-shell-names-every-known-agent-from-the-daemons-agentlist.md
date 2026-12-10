# ADR-0495: The shell names every known agent from the daemon's agent.list, and the Agent Presets panel title follows the agent tree's name rule

- Status: Accepted (2026-12-11, basis: main session decision under the user's delegation 「쭉쭉 진행해」 while away; QA live run and a deep code review)
- Related: ADR-0101 (the display name this decision distributes) · ADR-0195 (an ask on a down connection fails, never moves to the next one) · ADR-0035 (the shell is the layout and tab-name authority)

## Context
S25 step 12a added the Agent Presets slot, whose tab reads "Presets - <agent>" (PRD R30 · SD42). The QA live run found the tab and the placeholder panel disagreeing. The shell's agent-name table was fed only by the daemon's live agent list (running sessions) and by names seeded from the saved screen state, so a never-launched agent, or an agent asleep after a client restart, had no name and its tab read "Presets - Agent". Agent terminal slot tabs had the same gap. The webview panel used the profile's creation name instead of the display name the shell and the agent tree use (rename, else folder name — ADR-0101). The wire data the shell receives carries no computed name for agents that are not running, and the daemon computes that name from its own filesystem (it resolves the profile's folder path on disk).

## Decision
1. The shell sends the existing bus command `agent.list` (owner daemon) on every link-up and after every relayed `ProfileListUpdated`, and fills its agent-name table from the answer's `id` and `name`. No protocol change.
2. On a link-up the shell first forgets the previous link's live-id set, then numbers and sends the ask. The live list stays authoritative for the ids it holds; an answer older than one already applied changes nothing; ids in neither the latest answer nor the live list leave the table, and only when an answer arrives. An unreadable answer is logged and dropped.
3. The Agent Presets panel title follows the agent tree's name rule (live session folder, else the profile's rename, else the profile's folder name), through the tree's own helper, not a copy.

## Rejected alternatives
- Add a computed `name` field to the wire `AgentProfile` and send the profile list to the shell on connect — a protocol and daemon change for the same result in the shell (weak — narrative cost only; not shown to the user yet).
- The shell re-derives the name from the profile (rename, else the folder's last segment) — a fourth copy of the rule that cannot match the daemon's on-disk path resolution for a relative or linked folder (code: the agent crate's `canonical_name_when_live` canonicalizes the path).
- A per-slot label computed by the shell in the layout snapshot, rendered by the webview — a ts-rs change, and today a name change re-sends only the tab lists of windows whose automatic tab names changed, so a presets slot that is not focused would go stale (code: the shell's rename-announce path).

## Rationale
`agent.list` already answers every agent the daemon knows, including sleeping ones, with the daemon's canonical name (existing tests pin live and sleeping rows). The QA re-run measured tab, panel, tree and agent terminal tab equal in five states: never launched, running, stopped, asleep after a restart, renamed while asleep. A deep code review (two Claude reviewers and a cross-family reviewer) passed after the link-up reset was added for a reply that overtakes the greeting live list.

## Consequences / invariants
- The shell now reads the `agent.list` answer format (`agents[].id`, `agents[].name`). The daemon's producer and the shell's reader carry comments naming each other; changing either field breaks shell tab names.
- The webview panel and the shell tab are still two computations: for a sleeping agent whose stored folder path is relative or a link, the tree rule (and so the panel) can differ from the daemon's name (the tab). This predates this decision.
- One ask per profile-list broadcast, not coalesced; each runs on the daemon's blocking pool.
