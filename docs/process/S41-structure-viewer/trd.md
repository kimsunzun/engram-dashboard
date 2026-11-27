# S41 TRD — Reference graph

State: draft 1 · 2026-11-27 · PRD = `prd.md` (approved 2026-11-27) · canonical ADRs: to be written after the PRD+TRD review (§9).

## 1. Scope and relation to the PRD

Implements PRD R1–R16 with one PRD change: R14 / AC6 are narrowed by D1 (§9) — the slot is a hard-coded slot kind, so "removing it" means removing its folder **and** the touch points listed in §4.3, not the folder alone.

Out of scope (PRD §2) plus: the default-preset on/off UX (the per-agent `default_preset` switch already exists — revisit with the plugin/settings topic, user 2026-11-27), converting existing slots to a registry (plugin topic, T-109).

## 2. Data flow

```
 LLM / CLI ── engram ──▶ daemon ── library.referenceGraph ──▶ (reply)                    ◀── frontend asks
                          │
                          └─ write or scan ends ─▶ AgentEvent::LibraryChanged ─▶ shell relay ─▶ Tauri "library-changed" ─▶ viewer re-asks
 user ── Refresh ─▶ library.refresh (existing) ─▶ scan ends ─▶ same signal
```

- The daemon assembles the graph (facts that hold without a screen); the frontend computes only what depends on the screen (coordinates, selection, focus chain, search, filters, diff-to-flash). Rule: "would the LLM asking through the CLI need the same answer?" → daemon.
- The signal is bare (no payload); the viewer always re-fetches the whole graph (LSP `workspace/*/refresh`, VS Code `onDidChangeTreeData`). No folder watching, no polling (user 2026-10-14, 2026-11-27).
- Agent create / remove / rename already broadcast `AgentListUpdated`; the viewer re-fetches on that too.

## 3. Daemon side

### 3.1 `library.referenceGraph` (query, effect Read)

- Declared with the other `library.*` commands in `crates/engram-dashboard-agent/src/library_commands.rs`, a new method on the `LibraryCommandHost` port, implemented in `asset-library/src/host.rs` by a new `LibraryService` method that builds the graph under the catalog read lock. `NoLibrary` answers `library-unavailable` like the other library commands.
- Sources (all already in `LibraryService`): `Catalog::items()` (every item, used or not), preset documents (`PresetDoc` — nested presets, items with `PresetItem.backend`, `folders`), `ProfileRegistry::list()` / `attachments()` (agents, their attached presets, `default_preset`), built-ins (`BuiltinId`, `builtin.rs`), per-item file state (`ListRow.state` source), mount states.
- Args: `item` (optional library path or agent name) — answer only the chain through that node (everything reaching it, everything it reaches); unspecified = whole graph (llm-command-conventions §2: one query per area + filter).
- Reply shape (ts-rs bound; names final at coding):
  - `nodes[]`: `id` (library virtual path; `agent:<agent id>` for agents; a folder entry keyed by its `normalized` path), `kind` (Agent · Preset · Instruction · Skill · Hook · Settings · Folder · Missing), `name` (file name; agent name), `mount` (mount name, absent for agents), `builtin` (bool), `problem` (optional `{code, args, line}` — the file's own error: parse/schema), `used` (bool — reached from any agent or preset).
  - `edges[]`: `from`, `to`, `via` (attach · default · nest · item · folder), `backend` (optional tag string), `problem` (optional — not-found · wrong-kind · preset-cycle, same codes as the launch check).
  - `unavailable[]`: mounts that cannot be read (same shape as `library.list`).
- Rules:
  - One node per path (a preset attached to two agents is one node).
  - The default preset edge exists only for agents whose `default_preset` is on; `via: default`. Built-in items it reaches (`engram/priming`) are nodes with `builtin: true`.
  - A missing target is a `Missing` node with the edge carrying the problem; a cycle stops at the repeated preset (edge marked `preset-cycle`), never loops.
  - Folder entries are one node each, not expanded.
  - Problem judgement reuses the existing check code (the same codes `agent.presets` / `preset.check` give) — no second judgement path.
  - Answers from memory; waits for the first scan like `agent.presets` does (first-scan entrance), never scans on its own.

### 3.2 `LibraryChanged` signal

- New `AgentEvent::LibraryChanged` (bare) in `engram-dashboard-protocol` → `PROTOCOL_VERSION` bump per the rule in `protocol/src/lib.rs`.
- Sent by the daemon to every connection (`FrameFanout::broadcast_text`, like `UsageLimitsUpdated`) when:
  - a library write commits — the place where `Numbers.change` rises under the write lock (`LibraryService::change_at` and the `gate.rs` writers) covers `library.*`, `preset.*`, `agent.attach/detach/reorderPresets` and the attachment rewrites of rename/relink;
  - a scan swaps in (`Gate::refresh`, the first scan, `late_merge`, `record_unusable`) — so a viewer that opened before the boot scan ends is refreshed;
  - an agent's `default_preset` changes (if that path does not pass the write hook above — check at coding).
- The asset-library crate stays free of transport: it gets a small "changed" port (callback) the daemon wires to the fanout (ADR-0003 core isolation). Bursts are allowed; the frontend coalesces.
- Shell: relay in `daemon_client/link/route.rs` → `DaemonEvents` → Tauri event `library-changed` (`daemon_client/events.rs`); update the exhaustive matches in `connection.rs` and `protocol_state.rs`.

### 3.3 Folded in — T-136

- The post-open codex hook run notices that are only logged (boot restore, withheld callers) are logged at `warn` instead of `info`. Site: where those notices are logged for callers without a reply (`backend/codex/hook_check.rs` raises them; the manager logs them). Text per `docs/reference/logging-conventions.md`.

## 4. Shell and frontend

### 4.1 Calling daemon bus commands from the frontend

- New `agentClient` method that sends a bus command over the existing wire pair `AgentCommand::Command{envelope}` / `AgentEvent::CommandReply` (via `forward_daemon_command`) and returns the typed reply. The agent-crate ts-rs bindings are re-exported for `src` the way `layoutTypes.ts` re-exports the shell's. First user = the viewer; the library screens will reuse it.
- New `agentClient` subscription for `library-changed` (`tauriTransport.ts` listeners → `ProtocolClient` → `agentClient`), modelled on `onUsageLimitsUpdated`.

### 4.2 The slot kind (D1 = hard-coded, like `Usage`)

- `SlotContent::ReferenceGraph` in `src-tauri/src/layout/types.rs` (no config fields), bindings regenerated.
- Menu entry "Reference Graph" / "참조 그래프" under the empty slot's new-content menu (`slot.fill.referenceGraph`).
- LLM placement: `layout.setSlotContent --content ReferenceGraph` (add the `SlotContentKind` variant).
- It is a control slot like `usage`: never a target of "open agent" (`selectOpenTarget`), not clickable-to-focus, `hideOn` for `slot.assignRunningAgent`.

### 4.3 Touch points (the list to undo when slots move to a registry — keep it current in the reference md)

Shell: `layout/types.rs` (enum + `agent_id()` match) · `state/convert.rs` (two matches) · `state/schema.rs` / `codec.rs` tests · `layout/rows.rs` `SlotKind` · `layout/commands.rs` (`SlotKind` mapping, `SlotContentKind`, `slot_content()`) · `layout/tab_name.rs` `slot_label` + `ui_text.rs` en/ko.
Frontend: `LayoutLeaf.tsx` (renderer branch, `hasContent`, focus allow-list) · `src/commands/slotContentCommands.ts` (`slot.fill.referenceGraph`, menu child, `hideOn`) · `src/components/agent/selectOpenTarget.ts` · `src/i18n/en.ts` / `ko.ts` · tests (`slotContentCommands.test.ts`, `SlotContextMenu.test.tsx`, `ViewLayoutRenderer.test.tsx`, `convert.rs`, `manager.rs`).
Everything else of the viewer lives in one folder (§4.4).

### 4.4 The viewer folder — `src/slots/reference-graph/`

- Contents: the slot component · the graph source (fetch via §4.1, re-fetch on `library-changed` / `agent-list-updated` with a short trailing coalesce, keeps the last good graph while re-fetching) · layout (dagre `rankdir: LR`; unused items placed in a block below the item column after dagre) · view state (selection, focus chain, search, type filters, unused toggle, fitted flag) · the anchor/animation logic · its commands (§5) · its i18n keys.
- Libraries: `@xyflow/react` (MIT) + `@dagrejs/dagre` (MIT); license notices through the existing third-party notice step.
- Behaviour (PRD R4–R11):
  - Toolbar: Search · type toggles (Agent, Preset, Instructions, Skill, Hook, Settings, Folder — they are also the colour legend) · Unused toggle · Refresh · Fit. React Flow minimap and pan/zoom.
  - Click = highlight node + direct neighbours, dim the rest (~20 % opacity). Empty click clears. Double-click = focus: show only the node's whole chain (both directions, no depth limit), focus chip exits.
  - Search = case-insensitive name match; highlight matches + direct neighbours, dim the rest; `fitView` to them with a zoom cap; clearing restores the pre-search viewport.
  - Type toggle off = dim that type (not hide). Unused toggle off = hide unused items.
  - Edges: `default` edges thin and dim; backend tag as a small edge label; problems red dashed with a warning mark; a node holding a problem gets a badge.
  - Update: compare the new graph's node and edge id sets with the old; equal → keep positions, update data, flash nodes whose data changed; different → re-run dagre, animate nodes to new positions (~300 ms), then apply the anchor rule.
  - Anchor rule (R11): fitted state → fit again; else anchor = clicked node, else the node nearest the viewport centre; keep it at the same screen position and zoom; focus mode → fit the new chain; searching → fit the new matches; anchor gone → nearest surviving neighbour (by graph distance, then by old position).
- Read-only: the folder never calls a write command.

## 5. LLM path

- Read: `library.referenceGraph` (§3.1) — CLI and bus.
- Drive the viewer: one webview command `referenceGraph.show` with `help` so it is offered on the bus (`viewCommandBridge.ts` `offeredCommands`). Args (all optional): `focus` (node name or path → double-click state), `select` (→ click state), `search` (text), `fit` (bool). When no viewer is open it opens one in an empty slot of the focused window; no empty slot → error with the `layout.setSlotContent` hint. Reply = the viewer's state after the call (slot, focus/selection/search, node count).
- Refresh = existing `library.refresh`.
- Names follow `docs/reference/llm-command-conventions.md`; final names chosen at coding.

## 6. Concurrency

- `library.referenceGraph` takes the catalog read lock once and reads the profile registry under it — the same order `agent.presets` uses; no new lock.
- The signal is sent after the write lock is released (never from inside it) so a slow connection cannot hold library writes.
- Frontend: a re-fetch that returns after a newer one was started is dropped (sequence number).

## 7. Test plan

- asset-library unit (MemStore / tempfile): nodes for every item kind, unused items flagged, one node per shared preset, default edge only when `default_preset` is on, built-in priming node, folder entry node, backend tag on edges, missing target → `Missing` node + problem, cycle stops, file error on node, `item` filter returns the chain, waits for first scan.
- Signal: each write family (library edit/move/delete, preset edit, attach/detach/reorder, rename/relink rewriting attachments) and each scan swap-in raises the changed port exactly when it commits; nothing on refused writes.
- Protocol codec round trip for `LibraryChanged`; shell relay emits `library-changed` (route test); exhaustive-match compile.
- Shell layout: `ReferenceGraph` persists and restores, `layout.setSlotContent --content ReferenceGraph` places it, tab label en/ko.
- Frontend vitest: layout function (ranks left→right, unused block below), view-state reducers (click, focus chain both directions, search highlight/restore, filters dim, unused toggle), anchor computation (each rule incl. anchor gone), structural-vs-data diff, stale re-fetch dropped, `referenceGraph.show` args.
- QA binding rows: workspace tests, frontend tests, lint/type check; local lane against a real daemon: CLI `library.referenceGraph` equals what the slot draws (AC5).
- GUI scenes: AC1–AC4 by hand-driven app; **10 agents with the default preset on — screenshot to judge the fan-in** (user 2026-11-27 asked whether it stays clean; fallback = a "default" badge on agent nodes instead of edges); an outside file edit shows only after Refresh; AC7 log line.

## 8. Implementation units (each ends green)

1. **U1 graph query** — asset-library `LibraryService` graph + `library.referenceGraph` declaration/port/host + tests + `docs/reference/structure/asset-library.md`.
2. **U2 signal + client path** — protocol event + version bump, daemon changed port wiring and emit points, shell relay, `agentClient` command method and `library-changed` subscription + tests + `architecture.md` event row.
3. **U3 slot kind** — §4.3 touch points with an empty placeholder component + tests.
4. **U4 viewer** — `src/slots/reference-graph/` (§4.4) + `referenceGraph.show` + i18n + new deps + license notices + new `docs/reference/structure/reference-graph.md` (incl. the §4.3 list).
5. **U5 T-136** — warn level (independent; can run beside U1).

Order: U1 → U2 → U3 → U4; U5 any time (no file overlap with U1–U4 expected — check at spawn).

## 9. Decisions

User (2026-11-26/27, conversation):
- Graph assembled in the daemon; frontend draws only (「결국 리스트를 서버에서 보내주고」).
- Update on write: bare signal + re-fetch; outside edits via Refresh; no watching or polling.
- **D1** slot kind hard-coded now; all slots move to a registry together in the plugin topic (「나머지 하드코딩으로 놔두드니 … 한꺼번에 바꾸는게 좋아보이는데」). Condition carried to T-109: converting before the v0.5.0 tag needs no saved-layout migration (ADR-0398); after it, it does.
- Plugin data half stays compiled in the daemon (no DLL now); DLL vs separate process decided in the plugin topic (T-109 / T-134).
- Default preset shown; unused items shown with a toggle; no Problems-only toggle; no depth sliders.
- Name: "Reference Graph" / "참조 그래프" (not "Structure" — reads as a struct); viewer commands namespaced by the slot name (`referenceGraph.*`), data command `library.referenceGraph` — one noun everywhere so weaker models match it (user 2026-11-27). No existing UI text uses "graph" or "참조" (checked).

Main:
- Bare signal (no payload) — graph is small; a delta protocol is not worth it now.
- Signal also on scan swap-in (boot scan) — otherwise a viewer opened early stays empty.
- `referenceGraph.show` as one command with optional args rather than one command per action (llm-command-conventions §1-1).
- Anchor fallback = nearest surviving neighbour (CSS scroll anchoring re-picks a candidate) instead of fit-all.
- Folder name `src/slots/reference-graph/`.

ADRs to write after the review (implement binding): (1) library change signal — departs from the S25 「no broadcast」 line for the library; (2) daemon assembles the graph, data-vs-view split rule; (3) D1 — new slot kinds stay variants until the registry conversion, with the release condition.

## 10. Risks

- dagre re-layout moves many nodes on a structural change; animation + anchoring unproven until used.
- Graph size / layout time at a few hundred nodes unmeasured.
- Fan-in of default edges with many agents (GUI scene decides).
- A future write path that forgets the changed port leaves the viewer stale until Refresh — the hook sits at the shared commit point to make that unlikely; the U2 tests enumerate the families.
- Protocol bump: an older shell against a newer daemon refuses per the existing version rule (expected).

## 11. Reference files

- `docs/reference/structure/asset-library.md` (graph query, changed port) · `docs/reference/architecture.md` (event row) · new `docs/reference/structure/reference-graph.md`.

## Review record

(none yet)
