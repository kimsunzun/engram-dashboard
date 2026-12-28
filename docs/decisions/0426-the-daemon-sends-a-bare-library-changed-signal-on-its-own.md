# ADR-0426: The daemon sends a bare library-changed signal on its own library writes and scans, and viewers re-fetch

- Status: Accepted (2026-11-27, basis: S41 TRD §2 · §3.2, user 2026-11-27)
- Related: ADR-0003 · ADR-0164 · ADR-0427 · S25 TRD (`docs/process/S25-preset-library/trd.md` design line "no watching · no broadcast")

## Context
The S25 design had the library answer only on request: the screen asks with a bus command, the library answers from memory, no folder watching, no broadcast. The Reference Graph slot (S41) is watched while an LLM edits presets through `engram` commands, so it must update when the daemon itself changes what the graph shows. Today attach / detach / reorder and library writes send no notification at all, and protocol v8 removed the old preset-list events.

## Decision
- A new protocol event `AgentEvent::LibraryChanged` with no payload (`PROTOCOL_VERSION` bump). The daemon sends it to every connection through `broadcast_text`, modelled on `RosterFanout`, when: a library write commits (the four places `Numbers.change` rises inside the hold — `Gate::held_in`, `change_mount`, `rename_mount` — which cover `library.*`, `preset.*`, `agent.attachPreset` / `detachPreset` / `reorderPresets` and the rename/relink/delete attachment rewrites); a scan applies (`Gate::refresh`, the first scan); `late_merge` changes the catalog; `record_unusable` records a mount state different from the previous one.
- asset-library stays transport-free: it calls a small "changed" port the daemon wires to the fanout. The signal is sent after the write lock is released.
- A viewer re-fetches the whole graph on this signal, on `agent-list-updated`, on `profile-list-updated`, when the shell's link to the daemon becomes connected again, and when its slot becomes visible or its window gains focus.
- No folder watching and no periodic polling. Edits made outside Engram show after `library.refresh` (the Refresh button).

## Rejected alternatives
- Polling a revision or hash while the viewer is open (Nx `graph --watch` polls every 5 s) — the user decided no periodic requests while a screen is visible (2026-10-14) and asked for a signal sent when the LLM edits (2026-11-27) — 사용자 직접 기각.
- Watching the library folders — the user decided no watching (2026-10-14, `docs/research/library-folder-change-sync-survey-2026-10-14.md`) — 사용자 직접 기각.
- Events that carry the change (Kubernetes watch / Docker events style) — the viewer already needs the whole-graph read for its first load; deltas would add a second apply path and an ordering contract for a graph of tens to a few hundred nodes (size unmeasured) — 약함.

## Rationale
- LSP `workspace/*/refresh` and VS Code `onDidChangeTreeData` push a bare "changed" and let the client re-ask; polling appears only where a page has no push channel (convention notes, S41).
- PRD+TRD review (deep, 2026-11-27) enumerated the write and scan paths against `gate.rs` and found the profile create/delete path that sends only `ProfileListUpdated` — hence that trigger.

## Consequences / invariants
- Every daemon path that changes what `library.referenceGraph` answers must reach the changed port or one of the listed triggers; a path that does not leaves viewers stale until the next trigger or Refresh. U2 tests enumerate the write families.
- `emit_broadcast` in the shell names every variant (since 2026-12-28, S90): a new one does not compile until it has an arm or stands among those dropped on purpose. The route test still holds that the arm is the right one.
- A connection the daemon skips because its queue is full gets no signal; the focus/visibility pull and Refresh cover it.
