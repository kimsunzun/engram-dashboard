# ADR-0427: The daemon assembles the reference graph; facts that hold without a screen live in the daemon, screen state in the frontend

- Status: Accepted (2026-11-27, basis: S41 TRD §2 · §3.1, user 2026-11-27)
- Related: ADR-0307 · ADR-0386 · ADR-0285 · ADR-0400 · ADR-0426 · Amends ADR-0386 (refusal code item-ambiguous added)

## Context
The Reference Graph shows agents → presets → nested presets → items plus unused items and broken references. The data spans two owners (agent profiles, library catalog). The same graph must be readable by an LLM through the CLI.

## Decision
- One read command `library.referenceGraph`, declared with the other `library.*` commands and answered by `LibraryService` under the catalog read lock; agent names are filled agent-side from the roster (ADR-0386 decisions 1 and 3). Arguments `target` (agent word, resolved in the handler against one roster read — the `commands::resolve` rule) or `item` (library path; a bare name only when unique) narrow the answer to one chain. An ambiguous bare name is a new refusal code `item-ambiguous` (`CONFLICT`, args `{name, candidates}` with at most 5 candidates, non-retaining — the ADR-0386 refusal mapping).
- Split rule: a fact that holds without a screen is computed in the daemon — nodes, edges, broken references, unused items, the default-preset edge only when `default_preset` is on, one node per shared preset, mount state, content revision. Anything that depends on the screen is computed in the frontend — coordinates (dagre), click / focus chain / search / filters, which nodes changed since the last fetch, the anchor rule. Test: "would the LLM asking through the CLI need the same answer?" → daemon.
- Problem judgement reuses the codes the launch check gives (`agent.presets` / `preset.check`) — no second judgement path; no I/O beyond the first-scan entrance; mount state read with `State::seen` only.
- One reply for every caller, kept small by omitting default-valued fields.

## Rejected alternatives
- Assembling the graph in the frontend from `library.list`, `agent.presets` and the agent list — several calls per refresh, the LLM would get raw pieces and repeat the judgement, and the judgement would exist twice; the user chose the daemon (「결국 리스트를 서버에서 보내주고」) — 사용자 직접 기각.
- A separate compact text form for the CLI — the CLI prints the response body unchanged and only authenticates and delivers (ADR-0285 decision 1).

## Rationale
- PRD+TRD review (deep, 2026-11-27): catalog rows → nodes mapping (skill/hook folders fold their marker and inner files unless referenced directly), unusable-mount rule, agent names via roster, `#[agent_ref]` not applying to daemon-owned commands — all checked against code.

## Consequences / invariants
- The frontend never re-judges broken / unused / mount state; if it needs a new fact that holds without a screen, it is added to the reply.
- Weaker models are pointed to `--target` / `--item` by the help line; where a large-reply safeguard lives stays ADR-0307 decision 6 (open).
