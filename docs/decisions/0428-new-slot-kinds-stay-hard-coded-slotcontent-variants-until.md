# ADR-0428: New slot kinds stay hard-coded SlotContent variants until all slots move to a registry together

- Status: Accepted (2026-11-27, basis: S41 TRD §4.2 · §4.3 · §9 D1, user 2026-11-27)
- Related: ADR-0060 · ADR-0398 · ADR-0035

## Context
The Reference Graph is the first slot of a planned default plugin pack (T-109). Adding a slot kind touches about fifteen places in the shell and the frontend (enum, persistence, tab label, LLM placement, slot menu, open-target guard, the `tabCommands` whitelist, tests). A generic "plugin slot (name)" kind would let later slots skip the shell.

## Decision
- `SlotContent::ReferenceGraph` is added as a variant like `Usage` (ADR-0060 unchanged). All slot kinds move to a registry together in the plugin topic — not one at a time.
- The touch points are the compiler's and `src-tauri/tests/layout_commands.rs`'s findings plus the comment on `SlotContent` (`src-tauri/src/layout/types.rs`), which lists what neither finds and is kept current; that is the work list of the conversion. (Until S48 the list stood in `docs/reference/structure/reference-graph.md`.)
- The existing kinds `agent_list` and `usage` already shipped in v0.4.0's `state.json`, so the conversion must read those saved shapes whenever it lands (ADR-0398 decision 2); only `ReferenceGraph` is unshipped and joins them if the conversion lands after the v0.5.0 tag.
- The plugin data half stays compiled into the daemon now; DLL vs separate process is decided in the plugin topic (T-109, T-134).

## Rejected alternatives
- A generic `Plugin { name }` kind now, with a frontend registry for new slots only — two ways of making a slot would coexist; the user chose to convert all at once (「나머지 하드코딩으로 놔두드니 … 한꺼번에 바꾸는게 좋아보이는데」) — 사용자 직접 기각.
- Loading the slot's data half as a DLL into the daemon now — a crash in it ends the daemon and every agent it owns, and Rust has no stable ABI across compiler versions; the user agreed to defer — 사용자 직접 기각.

## Rationale
- Codebase survey and PRD+TRD review (2026-11-27) counted the touch points; the review found the `tabCommands` whitelist and checked v0.4.0's `state.json` shapes with `git show v0.4.0:`.

## Consequences / invariants
- A new slot kind before the registry conversion follows the same path and updates that comment.
- PRD R14 / AC6 of S41: "removing the slot" means removing its folder and the listed touch points.
