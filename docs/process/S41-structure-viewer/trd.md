# S41 TRD — Reference graph

State: Implemented · 2026-11-30 · draft 9 · 2026-11-27 (`show` requests held by the shell per slot) · review passed · PRD = `prd.md` (approved 2026-11-27) · canonical ADRs: ADR-0426 · ADR-0427 · ADR-0428 · ADR-0429.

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
- Re-fetch triggers (the viewer's whole list): `library-changed`; `agent-list-updated` (spawn/exit/rename); `profile-list-updated` (create/delete of a reserved agent from the tree — those send no `AgentListUpdated`); the shell's link to the daemon becoming connected again (explicit trigger, ADR-0164 both doors — today the daemon's greeting also pushes `AgentListUpdated`, but the viewer does not rely on that); the slot becoming visible, or its window gaining focus (an action-triggered pull like Unity/Godot focus refresh in `docs/research/library-folder-change-sync-survey-2026-10-14.md`, not polling — it covers a signal the daemon dropped for a saturated connection, `ConnRegistry::broadcast_text`).

## 3. Daemon side

### 3.1 `library.referenceGraph` (query, effect Read)

- Declared with the other `library.*` commands in `crates/engram-dashboard-agent/src/library_commands.rs`, a new method on the `LibraryCommandHost` port, implemented in `asset-library/src/host.rs` by a new `LibraryService` method that builds the graph under the catalog read lock. `NoLibrary` answers `library-unavailable` like the other library commands.
- Sources (all already in `LibraryService`): `Catalog::items()`, preset documents (`PresetDoc` — nested presets, items with `PresetItem.backend`, `folders`), `ProfileRegistry::attachments()` (agent ids, attached presets, `default_preset`), built-ins (`BuiltinId`, `builtin.rs`), per-item file state (`ListRow.state` source), mount states read with `State::seen` only.
- Agent names: the port answers agent **ids** only; the agent-side handler fills each agent node's name from `AgentCommandHost::roster` (the roster's `canonical_name`, the same name `agent.list` shows) — ADR-0386 decisions 1 and 3, precedent `agent_refs` in `library_commands.rs`.
- Args (mutually exclusive; none = whole graph — llm-command-conventions §2): `target` (an agent word, resolved in the handler by `commands::resolve` like every other library command — ADR-0386 decisions 1 and 4; `#[agent_ref]` does not apply because the daemon owns `library.*` and answers it before any relay) and `item` (a library path; a bare file name is accepted only when it is unique, otherwise `CONFLICT` with up to a few candidate paths — conventions §1-2/§1-3). Either answers only the chain through that node (everything reaching it, everything it reaches).
- Output: one reply for every caller (the CLI prints the body unchanged — ADR-0285 decision 1). It is kept small: fields at their default (`false`, empty, absent) are omitted, and the help line points weaker models to `--target` / `--item` for a chain. Where a large-reply safeguard lives stays the open ADR-0307 decision 6 item.
- An agent present in `attachments()` but missing from the roster read (removed between the two reads) is dropped together with its edges — no edge without a node. When that agent is the `target` of a filtered query, the answer is `NOT_FOUND` (the chain's root is gone), not a headless chain.
- Reply shape (ts-rs bound; names final at coding):
  - `nodes[]`: `id` (library virtual path — for a skill or hook, its folder path; `agent:<agent id>` for agents; a folder entry: see rules), `kind` (Agent · Preset · Instruction · Skill · Hook · Settings · Folder · Missing · Unknown), `name` (file or folder name; agent name), `mount` (mount name, absent for agents), `builtin` (bool), `rev` (content revision of the item's file(s) — the catalog's change tag — so a content-only edit is visible to the viewer), `problem` (optional `{code, args, line}` — the file's own error, or its mount's state when the mount is not usable), `used` (bool — reached from any agent or preset).
  - `edges[]`: `from`, `to`, `via` (attach · default · nest · item · folder), `backend` (optional tag string), `problem` (optional — not-found · wrong-kind · preset-cycle, same codes as the launch check).
  - `unavailable[]`: mounts that cannot be read (same shape as `library.list`).
- Rules:
  - One node per path (a preset attached to two agents is one node).
  - The default preset edge exists only for agents whose `default_preset` is on; `via: default`. Built-in items it reaches (`engram/priming`) are nodes with `builtin: true`.
  - A missing target is a `Missing` node with the edge carrying the problem; a cycle stops at the repeated preset (edge marked `preset-cycle`), never loops.
  - **Catalog rows → nodes:** a skill or hook is one node keyed by its folder (`Skill` / `Hook` item). Its marker file (`SkillFile` / `HookFile`) and the other files inside that folder (the catalog lists them as `Instruction`) are folded into the folder node **unless something references them directly** — then they are nodes of their own: an inner file is an ordinary `Instruction` target; a marker file referenced directly is a node of kind `Unknown` and its edge carries `wrong-kind` (the code the editor already gives). Folded files never count as unused. A folder node's `rev` covers the files folded into it. A broken file is a node of its claimed kind, or `Unknown` when it claims none, with its error as `problem`.
  - **Folder entries:** one node each, not expanded, keyed by the `normalized` path when it is valid; a malformed entry (e.g. a relative `rules/company`, `normalized = Err(..)`) gets the key `<preset path>#folder:<entry index>:<raw text>` (the index the reader records keeps two entries on one line distinct; the raw text keeps a shifted index from taking over another entry's key after an edit) and the normalisation error as the edge `problem`. The graph does no I/O for folders, so their existence is not judged here (the launch check still does).
  - **Mounts that are not usable** (`State::seen(..).usable()` false — ADR-0400 decision 19): their items carry the mount's state as `problem`; references into such a mount are never judged not-found — the target node carries the mount state instead (also when the boot scan never walked that mount and the item is absent from the catalog). `unavailable[]` lists them; the viewer marks those nodes.
  - **What is judged per edge (no agent context):** not-found, wrong-kind, preset-cycle, the target file's own error, the mount state — the same codes `agent.presets` / `preset.check` give. Edges with a backend tag are labelled, never skipped (the per-agent backend filtering stays in `agent.presets`).
  - **No I/O beyond the first-scan entrance:** answers from memory, waits for the first scan (`first_scan_join` may run the boot scan itself when none is pending), reads mount state with `State::seen` only — never through the `agent.presets` path that can re-walk unusable mounts (`stat_named` → `rewalk_unusable`).

### 3.2 `LibraryChanged` signal

- New `AgentEvent::LibraryChanged` (bare) in `engram-dashboard-protocol` → `PROTOCOL_VERSION` bump per the rule in `protocol/src/lib.rs`.
- Sent by the daemon to every connection through `broadcast_text`, modelled on `RosterFanout` (`AgentListUpdated` / `ProfileListUpdated`) — not on `UsageLimitsUpdated`, which goes only to subscribed connections. When:
  - a library write commits — the four places `Numbers.change` rises inside the hold (`Gate::held_in`, `change_mount`, two in `rename_mount`) cover `library.*`, `preset.*`, `agent.attachPreset` / `detachPreset` / `reorderPresets` (so also `default_preset`, which changes only by attaching/detaching `engram/default` through `change_at`) and the attachment rewrites of rename/relink/delete;
  - a scan applies (`Gate::refresh`, the first scan) — so a viewer that opened before the boot scan ends is refreshed;
  - `late_merge` changes the catalog, and `record_unusable` records a mount state **different** from the one recorded before (hooked by function — neither raises a counter; a repeated identical state sends nothing).
- A connection the daemon skips because its queue is full gets no signal and is not closed; the viewer's focus/visibility pull and Refresh cover it (§2).
- The asset-library crate stays free of transport: it gets a small "changed" port (callback) the daemon wires to the fanout (ADR-0003 core isolation). Bursts are allowed; the frontend coalesces.
- Shell: relay in `daemon_client/link/route.rs` → `DaemonEvents` → Tauri event `library-changed` (`daemon_client/events.rs`); update the matches in `connection.rs` (its `event_kind` ends in a wildcard) and `protocol_state.rs` (exhaustive). `emit_broadcast` (`route.rs`) ends in a wildcard arm, so the compiler will not catch a missing relay — the route test does.

### 3.3 Folded in — T-136

- The post-open codex hook run notices that are only logged (boot restore, withheld callers) are logged at `warn` instead of `info`. Site: the info line in `backend/codex/transport.rs` (raised by `backend/codex/hook_check.rs`). Text per `docs/reference/logging-conventions.md`.

## 4. Shell and frontend

### 4.1 Calling daemon bus commands from the frontend

- New `agentClient` method that sends a bus command over the existing wire pair `AgentCommand::Command{envelope}` / `AgentEvent::CommandReply` (via `forward_daemon_command`) and returns the typed reply. The agent-crate ts-rs bindings are re-exported for `src` the way `layoutTypes.ts` re-exports the shell's. `protocolClient.handleEvent` gets its `CommandReply` branch in the same change (the protocol requires it with the first webview producer — `AgentEvent::CommandReply` doc in `messages.rs`), with a vitest. First user = the viewer; the library screens will reuse it.
- New `agentClient` subscription for `library-changed` (`tauriTransport.ts` listeners → `ProtocolClient` → `agentClient`); `profile-list-updated` is already relayed by `emit_broadcast` and gets a subscription the viewer can use.

### 4.2 The slot kind (D1 = hard-coded, like `Usage`)

- `SlotContent::ReferenceGraph` in `src-tauri/src/layout/types.rs` (no config fields), bindings regenerated.
- Menu entry "Reference Graph" / "참조 그래프" under the empty slot's new-content menu (`slot.fill.referenceGraph`).
- LLM placement: `layout.setSlotContent --content ReferenceGraph` (add the `SlotContentKind` variant).
- It is a control slot like `usage`: never a target of "open agent" (`selectOpenTarget`), not clickable-to-focus, `hideOn` for `slot.assignRunningAgent`. One frontend helper `isControlSlot(content)` answers that for `LayoutLeaf`, `selectOpenTarget` and the `hideOn` list instead of three separate lists (`tabCommands`' `SLOT_CONTENT_TYPES` lists every kind, so it stays a touch point).

### 4.3 Touch points (the list to undo when slots move to a registry — keep it current in the reference md)

Shell: `layout/types.rs` (enum + `agent_id()` match) · `state/convert.rs` (two matches) · `state/schema.rs` / `codec.rs` tests · `layout/rows.rs` `SlotKind` · `layout/commands.rs` (`SlotKind` mapping, `SlotContentKind`, `slot_content()`) · `layout/tab_name.rs` `slot_label` + `ui_text.rs` en/ko.
Frontend: `LayoutLeaf.tsx` (renderer branch, `hasContent`, focus allow-list) · `src/commands/slotContentCommands.ts` (`slot.fill.referenceGraph`, menu child, `hideOn`) · `src/components/agent/selectOpenTarget.ts` · `src/commands/tabCommands.ts` (`SLOT_CONTENT_TYPES` hand-written whitelist used by `validateSlotContent` — not compiler-checked) · `src/i18n/en.ts` / `ko.ts` · tests (`slotContentCommands.test.ts`, `SlotContextMenu.test.tsx`, `ViewLayoutRenderer.test.tsx`, `convert.rs`, `manager.rs`).
Everything else of the viewer lives in one folder (§4.4).

### 4.4 The viewer folder — `src/slots/reference-graph/`

- Contents: the slot component · the graph source (subscribes to every §2 trigger **before** its first fetch; runs at most one fetch at a time with a dirty flag — a trigger during a fetch marks dirty, every completed reply is applied, then one more fetch runs if dirty; a failed fetch retries once, then the slot keeps the last graph under an error banner — `library-unavailable` included) · layout (dagre `rankdir: LR`; unused items placed in a block below the item column after dagre) · view state (selection, focus chain, search, type filters, unused toggle, fitted flag) · the anchor/animation logic · its commands (§5) · its i18n keys.
- Libraries: `@xyflow/react` (MIT) + `@dagrejs/dagre` (MIT); license notices through the existing third-party notice step.
- Behaviour (PRD R4–R11):
  - Toolbar: Search · type toggles (Agent, Preset, Instructions, Skill, Hook, Settings, Folder — they are also the colour legend) · Unused toggle · Refresh · Fit. React Flow minimap and pan/zoom.
  - Click = highlight node + direct neighbours, dim the rest (~20 % opacity). Empty click clears. Double-click = focus: show only the node's whole chain (both directions, no depth limit), focus chip exits.
  - Search = case-insensitive name match; highlight matches + direct neighbours, dim the rest; `fitView` to them with a zoom cap; clearing restores the pre-search viewport.
  - Type toggle off = dim that type (not hide). Unused toggle off = hide unused items.
  - Edges: `default` edges thin and dim; backend tag as a small edge label; problems red dashed with a warning mark; a node holding a problem gets a badge.
  - Update: compare the new graph's node and edge id sets with the old; equal → keep positions, update data, flash nodes whose data changed (`rev`, `problem`, `name`); different → re-run dagre, animate nodes to new positions (~300 ms), then apply the anchor rule.
  - Anchor rule (R11): fitted state → fit again; else anchor = clicked node, else the node nearest the viewport centre; keep it at the same screen position and zoom; focus mode → fit the new chain; searching → fit the new matches; anchor gone → nearest surviving neighbour (by graph distance, then by old position).
- Read-only: the folder never calls a write command.
- Popups (tooltips, menus — and any later detail popup) are rendered in the window's top layer, not inside the slot, at their natural size and kept on screen (portal — Radix UI / Floating UI practice); a popup larger than the window is capped at the window size and scrolls inside. React Flow moves the graph with CSS transforms, which break a `position: fixed` popup inside it (the existing note in `LayoutLeaf.tsx`). General rule from the user (2026-11-27: inside a slot = slot size, a popup = full size, not only this slot) — added to the frontend rules in `docs/reference/architecture.md` by U4.

## 5. LLM path

- Read: `library.referenceGraph` (§3.1) — CLI and bus.
- Drive the viewer: one webview command `referenceGraph.show` with `help` so it is offered on the bus (`viewCommandBridge.ts` `offeredCommands`).
  - Target node, one kind of word per argument: `agent` (agent word — passed to `library.referenceGraph --target` so the daemon resolver decides; webview commands get no `agent_ref` conversion) or `item` (library path; a bare name only when unique, else `CONFLICT` with candidates). Mode: `focus` (double-click state) or `select` (click state) applied to that target; `search <text>`; `fit`.
  - **Which viewer — exactly one** (user 2026-11-27: two open viewers must not both change; Unreal Content Browser "Browse to Asset" syncs one browser, VS Code / JetBrains reveal inside one window): the viewer the user touched last. On a pointer-down or wheel inside it, a viewer tells the shell its **slot id** (slot ids are unique across windows and survive moving a tab to another window — ADR-0035, `dock_tab`), on every pointer-down, and on wheel throttled to the first and the last event of each one-second burst (a viewer cannot see the shell's value, so it never skips a pointer-down). Each mounted viewer registers a random instance id for its slot with the shell; a touch carries slot id + instance id + the time it happened (epoch ms — one OS clock for all windows of the app) and is ignored unless that instance is the one registered for the slot now. The shell keeps one value in memory (the touch with the latest happened-at time wins, so a delayed wheel event cannot overwrite a later click; never stored on disk, empty after an app restart, unaffected by a webview reload) and clears it, with the registration, when that slot's content stops being a Reference Graph or the slot closes — a new viewer in the same slot inherits no old touch, even a late one. No focus history is added — the Reference Graph is a control slot and never becomes the layout's focused slot.
  - Order of work: (1) resolve the target first with one `library.referenceGraph --target/--item` call — `CONFLICT` / `NOT_FOUND` are answered here, before anything opens; (2) choose the viewer: the last-touched slot if it still holds a Reference Graph; else the first open viewer in a fixed order (the `window.list` order, then the slot order in each tab tree); none → open one in an empty slot of the main window's active tab (no empty slot → error with the `layout.setSlotContent` hint); (3) deliver the resolved node id. The other viewers keep their view state (they still update their data on every §2 trigger).
  - Reading open viewers across windows: the layouts of all windows through `list_windows` / `list_tabs` / `get_view` (the main window's `viewStore` holds only its own tabs).
  - **Send and return, held by the shell** (main 2026-11-27, review rounds 7–8 — removes the cross-window timing class): after steps 1–2 the handler hands the resolved node id to the shell for the chosen slot (one invoke) and returns at once: `{window, slot, opened, node}` — where it was sent, not the viewer's state after applying. The shell keeps **one pending request per slot** in memory (a newer one replaces it) and tells that window's viewer by a targeted event; the viewer **takes** it with an invoke when it gets the event and also right after it registers its instance on mount — so a viewer that is still mounting, or a window that reloads during the call, does not lose it (`emit_to` succeeds even with no listener). A pending request is dropped when the slot stops holding a Reference Graph. Nothing waits on the viewer, so no deadline is carried across windows.
  - Deadline: the shell keeps the bridge's `VIEW_REPLY_DEADLINE` as its own monotonic instant per request id. Both shell-side state changes of a call — opening a viewer (step 2) and accepting the pending request (step 3) — pass the request id, and the shell refuses either once that instant has passed. A request accepted before then may still be applied by the viewer afterwards (it is held until taken). An open accepted just before the deadline can coincide with a `TIMEOUT` answer; harmless — a retry targets that viewer.
  - Typed errors: the webview command bridge maps webview failures to `INTERNAL` today (`view_commands.rs`); it gains a typed outcome so `CONFLICT` (ambiguous bare item name) and `NOT_FOUND` reach the caller, and its advertised error set includes them (`ViewCommandHelp` errors, the TS `answer` carrying a code, `report_command_outcome`) — in U4, with a Rust test that a plain failure still maps to `INTERNAL`.
- Help: lines for `library.referenceGraph` and `referenceGraph.show`, plus one line "after editing library files with your own tools, call `library.refresh`" (an edit made outside Engram commands does not reach the viewer otherwise). The `control/help.rs` test that counts library commands is updated in U1.
- Names follow `docs/reference/llm-command-conventions.md`; final names chosen at coding.

## 6. Concurrency

- `library.referenceGraph` takes the catalog read lock once and reads the profile registry under it (library lock, then registry — the order the writers use); no new lock.
- The signal is sent after the write lock is released (never from inside it) so a slow connection cannot hold library writes.
- Frontend: one fetch in flight + dirty flag (§4.4) — no reply is dropped, so a long run of edits still shows each completed state.

## 7. Test plan

- asset-library unit (MemStore / tempfile): nodes for every item kind, unused items flagged, one node per shared preset, a skill/hook is one folder node (marker file and inner files folded, never "unused"), broken file → claimed kind or `Unknown`, default edge only when `default_preset` is on, built-in priming node, folder entry node, malformed folder entry → fallback key + problem, backend tag on edges, missing target → `Missing` node + problem, cycle stops, file error on node, unusable mount → mount state on its nodes and no not-found into it (both walked-then-lost and never-walked), `rev` changes on a content-only edit, `item` / `target` filter returns the chain, a directly referenced inner file is an `Instruction` node and a directly referenced marker file a node with `wrong-kind`, two malformed folder entries on one line get distinct keys, an agent missing from the roster leaves no dangling edge, ambiguous bare name → `CONFLICT` with candidates, waits for first scan, does no I/O after the first scan (stat / re-walk calls counted only once the first scan is done), a filtered query whose agent is removed between the reads answers `NOT_FOUND`.
- Signal: each write family (library edit/move/delete, preset edit, attach/detach/reorder incl. `engram/default`, rename/relink/delete rewriting attachments, mount add/remove/relocate/rename) and each scan apply raises the changed port once per commit; `late_merge` raises it; `record_unusable` raises it only when the state changes; nothing on refused writes. Agent names in the reply come from the roster (cleared display name → same name as `agent.list`).
- Protocol codec round trip for `LibraryChanged`; shell relay emits `library-changed` (route test); exhaustive-match compile.
- Shell layout: `ReferenceGraph` persists and restores, `layout.setSlotContent --content ReferenceGraph` places it (bus and in-window `__engramCmd` path — `tabCommands` whitelist), tab label en/ko.
- Frontend vitest: layout function (ranks left→right, unused block below), view-state reducers (click, focus chain both directions, search highlight/restore, filters dim, unused toggle), anchor computation (each rule incl. anchor gone), structural-vs-data diff (incl. a `rev`-only change flashes without moving), fetch runner (subscribe before first fetch, dirty flag, retry then error banner), every §2 trigger re-fetches (incl. `profile-list-updated` and reconnect), `protocolClient` `CommandReply` branch, `referenceGraph.show` (args; target resolved before opening — `CONFLICT` / `NOT_FOUND` with no viewer open; only the last-touched viewer changes, others keep their view; last-touched value survives a webview reload and a tab moved to another window, is cleared when the graph leaves its slot (a new graph in the same slot inherits nothing), and a touch A → B → A ends on A (also by wheel alone within one second); a late touch from a closed viewer is ignored; a delayed wheel touch does not overwrite a later click; a call past its deadline neither opens a viewer nor queues a request; a request for a viewer still mounting (or a reloading window) is taken after it registers; the reply names where it was sent; last-touched closed → first in the fixed order; none → opens in main; typed `CONFLICT` / `NOT_FOUND` through the bridge).
- QA binding rows: workspace tests, frontend tests, lint/type check; local lane against a real daemon: CLI `library.referenceGraph` equals what the slot draws (AC5).
- GUI scenes: AC1–AC4 by hand-driven app; **10 agents with the default preset on — screenshot to judge the fan-in** (user 2026-11-27 asked whether it stays clean; fallback = a "default" badge on agent nodes instead of edges); an outside file edit shows only after Refresh; AC7 log line.

## 8. Implementation units (each ends green)

1. **U1 graph query** — asset-library `LibraryService` graph + `library.referenceGraph` declaration/port/host (agent names filled agent-side) + help line + `control/help.rs` count + tests + `docs/reference/structure/asset-library.md`.
2. **U2 signal + client path** — protocol event + version bump, daemon changed port wiring and emit points, shell relay, `agentClient` command method (+ `CommandReply` branch) and `library-changed` / `profile-list-updated` subscriptions + tests + `architecture.md` event row.
3. **U3 slot kind** — §4.3 touch points with an empty placeholder component + tests.
4. **U4 viewer** — `src/slots/reference-graph/` (§4.4) + `referenceGraph.show` (+ the shell's last-touched value and the typed-error bridge: `view_commands.rs`, `viewCommandBridge.ts`) + i18n + new deps + license notices + new `docs/reference/structure/reference-graph.md` (incl. the §4.3 list).
5. **U5 T-136** — warn level (independent; can run beside U1).

Order: U1 → U2 → U3 → U4; U5 any time (no file overlap with U1–U4 expected — check at spawn).

## 9. Decisions

User (2026-11-26/27, conversation):
- Graph assembled in the daemon; frontend draws only (「결국 리스트를 서버에서 보내주고」).
- Update on write: bare signal + re-fetch; outside edits via Refresh; no watching or polling.
- **D1** slot kind hard-coded now; all slots move to a registry together in the plugin topic (「나머지 하드코딩으로 놔두드니 … 한꺼번에 바꾸는게 좋아보이는데」). Note carried to T-109 (corrected in review round 1): the existing kinds `agent_list` and `usage` already shipped in v0.4.0's `state.json`, so a registry conversion must read those saved shapes whenever it lands (ADR-0398 decision 2); only `ReferenceGraph` is unshipped, and it joins them if the conversion lands after the v0.5.0 tag.
- Plugin data half stays compiled in the daemon (no DLL now); DLL vs separate process decided in the plugin topic (T-109 / T-134).
- Default preset shown; unused items shown with a toggle; no Problems-only toggle; no depth sliders.
- `referenceGraph.show` reach: any window, exactly one viewer — the one touched last (one "last touched" value kept in shell memory, no stored history); none open → open one in the main window (2026-11-27 「ㅇㅇ 반영해」 after 「둘다 바뀌면 안되는거잖아」).
- Popups from a slot render full size in the window's top layer — a rule for every slot (2026-11-27).
- Later, with the plugin/slot topic (T-109): a slot kind may declare "only one instance" (user 2026-11-27); a lock that excludes a viewer from `show` (Unreal's Content Browser lock); audit existing popups against the top-layer rule.
- Name: "Reference Graph" / "참조 그래프" (not "Structure" — reads as a struct); viewer commands namespaced by the slot name (`referenceGraph.*`), data command `library.referenceGraph` — one noun everywhere so weaker models match it (user 2026-11-27). No existing UI text uses "graph" or "참조" (checked).

Main:
- Bare signal (no payload) — graph is small; a delta protocol is not worth it now.
- Signal also on scan swap-in (boot scan) — otherwise a viewer opened early stays empty.
- `referenceGraph.show` as one command with optional args rather than one command per action (llm-command-conventions §1-1).
- Anchor fallback = nearest surviving neighbour (CSS scroll anchoring re-picks a candidate) instead of fit-all.
- Folder name `src/slots/reference-graph/`.
- Review round 1 (2026-11-27): re-fetch also on `profile-list-updated`, reconnect, and slot visible / window focus; `rev` per node; skill/hook folder folding; malformed folder fallback key; unusable-mount rule; per-edge judgement scope without agent context; graph does no I/O; agent names filled agent-side; `agent` / `item` arguments with `CONFLICT`; `referenceGraph.show` viewer choice and cross-window delivery; one fetch in flight + dirty flag; `isControlSlot` helper; compact CLI text.
- Review round 7 (2026-11-27): `referenceGraph.show` sends and returns instead of waiting for the viewer — rounds 5–7 kept finding new cross-window timing cases (deadline across windows, wall-clock vs monotonic, late apply); waiting was the root of all of them. The reply loses the viewer's post-apply state (LLM-facing only; the user sees the same thing). Viewer instance ids guard late touches.
- Review round 2 (2026-11-27): `target` resolved in the handler (not `#[agent_ref]`); fold inner/marker files only when unreferenced; malformed folder key uses the entry index; one compact reply (no separate CLI form); agents missing from the roster dropped with their edges.
- Kept for the GUI scene: if badges replace default edges in the drawing, the reply keeps the default edges (focus chain and CLI parity — R6, AC5).

ADRs to write after the review (implement binding): (1) library change signal — departs from the S25 「no broadcast」 line for the library; (2) daemon assembles the graph, data-vs-view split rule; (3) D1 — new slot kinds stay variants until the registry conversion; the existing kinds are a shipped format that conversion must read.

## 10. Risks

- dagre re-layout moves many nodes on a structural change; animation + anchoring unproven until used.
- Graph size / layout time at a few hundred nodes unmeasured.
- Fan-in of default edges with many agents (GUI scene decides).
- A future write path that forgets the changed port leaves the viewer stale until Refresh — the hook sits at the shared commit point to make that unlikely; the U2 tests enumerate the families.
- Protocol bump: an older shell against a newer daemon refuses per the existing version rule (expected).
- **Accepted known limits** (review round 9; user 2026-11-27 「받아들이고 넘어가는건 맞고」): two rare `referenceGraph.show` cases: (1) a viewer that takes its pending request and reloads before applying it loses that one request (the LLM's next `show` works); (2) an OS clock adjusted backwards during a burst of touches can make an earlier touch win once. Fixing (1) needs a take-then-acknowledge pair; (2) a shared monotonic clock across windows.
- A signal dropped for a saturated connection leaves the viewer stale until the next trigger (focus/visibility pull, Refresh, next write).

## 11. Reference files

- `docs/reference/structure/asset-library.md` (graph query, changed port) · `docs/reference/architecture.md` (event row) · new `docs/reference/structure/reference-graph.md`.

## Review record

- PRD+TRD review passed 2026-11-27 · deep (lead + risk axis "stale or wrong graph" + codex, xhigh) · PASS at draft 4 (`989cd143`) · the hold on `referenceGraph.show` reach decided by the user afterwards (draft 5) — delta re-reviewed in rounds 5–9 (lead PASS at draft 8; codex: the last two cases moved to hold as a repeated class, then accepted by the user as known limits — §10).
