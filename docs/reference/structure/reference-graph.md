# Reference graph slot structure

> **Live reference, edited in place.** Where the reference graph slot lives and what touches it. The code holds the details. Anchors are file and symbol names only.

**Whole picture** = `docs/reference/architecture.md` · **The library it shows** = `asset-library.md` (this folder)

---

## What it is

A slot kind that shows the asset library's reference graph: which presets, instructions, skills and settings files point at which. It is a hard-coded `SlotContent` variant with no config fields, like `Usage` and `AgentList` (ADR-0060). It stays a variant until all slot kinds move to a registry together (ADR-0428). It is a control slot: you can't focus it by clicking, "open agent" never targets it, and "Monitor agent" is not on its menu.

The viewer is read-only. Its data is the daemon query `library.referenceGraph` (asset library), which judges every fact — problems, unused items, mount state (ADR-0427). The viewer computes only what depends on the screen: coordinates, selection, focus chain, search, type filters, what changed since the last fetch, and where the viewport goes after an update. Besides that query, the only command it sends is `library.refresh` (the Refresh button).

## Modules

| Place | Responsibility |
|---|---|
| `src-tauri/src/layout/types.rs` `SlotContent::ReferenceGraph` | The layout model's value. On the wire and on disk it is `{"type":"reference_graph"}`, and the frontend type comes from `src-tauri/bindings/SlotContent.ts` |
| `src/slots/reference-graph/ReferenceGraphSlot.tsx` | The slot: toolbar, React Flow canvas, minimap, focus chip, error banner, node tooltip. `applyReply` applies each graph the source hands over |
| `src/slots/reference-graph/graphSource.ts` | The fetch runner: subscribes every trigger before the first fetch, one fetch in flight plus a dirty flag, every completed reply applied, one retry then the error |
| `src/slots/reference-graph/triggers.ts` | The re-fetch causes (ADR-0426): `library-changed`, agent list, profile list, link connected again, slot visible again, window focus |
| `src/slots/reference-graph/graphModel.ts` | The reply indexed for lookups (`GraphIndex`, edge ids), neighbours, the whole chain, name match, unused, "holds a problem" |
| `src/slots/reference-graph/layout.ts` | dagre `rankdir: LR`; unused items with no edge go in a block below the item column; fixed node size. Keeps dagre's route (`points`) of every edge by edge id, and `lerpRoutes` moves routes with the node animation |
| `src/slots/reference-graph/RoutedEdge.tsx` | The edge type every edge uses: a uniform cubic B-spline (`routedPath`, the curve of d3's `curveBasis` that mermaid draws dagre's edges with) from the source handle to the target handle with the route's interior points as control points, so an edge that skips a rank goes through the gaps of the ranks between, not behind their nodes. Stroke, arrow, label (at the curve's midpoint) and dim / quiet class come from the edge object |
| `src/slots/reference-graph/viewState.ts` | The view reducer (selection, focus, search, type filters, Unused toggle, fitted flag, pre-search viewport) and `deriveVisuals` (hidden / dimmed / lit per node and edge) |
| `src/slots/reference-graph/diff.ts` | Structural (node or edge id set differs) vs data-only change (`rev` / `problem` / `name` → flash) |
| `src/slots/reference-graph/anchor.ts` | Where the viewport goes after a structural update: focus chain, search matches, fitted, else the anchor node keeps its screen position; `survivor` for an anchor that is gone |
| `src/slots/reference-graph/GraphNode.tsx` · `Popup.tsx` · `referenceGraph.css` | The node (type tag, name, mount or mount state, problem badge, flash); the top-layer popup (ADR-0429); the styles |
| `src/commands/slotContentCommands.ts` `slot.fill.referenceGraph` | Puts the kind into the right-clicked slot. It is the human path and an `__engramCmd` command |

## Wiring

- **Human:** right-click an empty slot, then **New content ▶ Open reference graph**. This runs `slot.fill.referenceGraph` with the slot's coordinates, which calls `viewStore.setSlotContent` (Tauri `set_slot_content`). The shell writes the model and broadcasts `layout:updated`, and `LayoutLeaf` draws `ReferenceGraphSlot`.
- **LLM through the bus:** `layout.setSlotContent --content ReferenceGraph` (bus `SlotContentKind::ReferenceGraph` → `slot_content()` → `apply::set_slot_content_at`). `show_*` or an agent with this kind is refused as `INVALID_ARGUMENT`. The answer rows and `layout.get` name the kind `ReferenceGraph`.
- **LLM inside the window:** `__engramCmd.run('layout.setSlotContent', {viewId, slotId, content: {type: 'reference_graph'}})`. The tag passes the `SLOT_CONTENT_TYPES` whitelist in `tabCommands.ts` and is folded to the declared spelling.
- **Persistence:** saved like any known kind (`state/convert.rs`). A build that does not know the kind keeps the raw value as unknown content.
- **Tab name:** `slot_label` gives `TabWord::ReferenceGraph` ("Reference graph" / "참조 그래프" in `ui_text.rs`), and the word is in `TabWord::ALL` so it is never seeded as an agent name.
- **Control slot:** `isContentSlot` (`src/components/agent/selectOpenTarget.ts`) is an allowlist (`empty` · `agent`) shared by `LayoutLeaf`'s click-to-focus gate and `selectOpenTarget`, so it already excludes this kind without naming it. The one control-slot list that names it is the `hideOn` of `slot.assignRunningAgent` in `slotContentCommands.ts`.

- **Viewer data:** on mount the slot starts `graphSource`, which subscribes the triggers of `triggers.ts` and then sends `agentClient.busCommand('library.referenceGraph', {})`. Every reply goes to `applyReply`: the first is laid out and fitted; one with the same node and edge ids keeps every position and flashes the nodes whose data changed; one with different ids is laid out again, nodes and edge routes animate to their new places (300 ms) while the viewport moves by `planViewport` on the same easing. An edge's ends are always its nodes' handles, so it stays on them while they move.
- **Refresh:** the toolbar button sends `library.refresh`. The scan ends in the daemon's `LibraryChanged`, and that signal re-fetches the graph — the button does not fetch by itself.
- **Theme:** colours come from the `--graph-*` tokens in `src/styles/theme.css` (dark, light, e-ink); React Flow's look is set through its `--xy-*` variables in `referenceGraph.css`, and only its `base.css` is imported.

## Touch points — the list to undo when slots move to a registry

Keep this list current (ADR-0428). Removing the slot means removing `src/slots/reference-graph/` and every line below.

**Shell**

- `src-tauri/src/layout/types.rs`: the `SlotContent::ReferenceGraph` variant and the `agent_id()` match. `src-tauri/bindings/SlotContent.ts` is regenerated from it.
- `src-tauri/src/state/convert.rs`: `persisted_content()` and `known_content()`.
- `src-tauri/src/layout/rows.rs`: `SlotKind::ReferenceGraph` and `kind()`.
- `src-tauri/src/layout/commands.rs`: bus `SlotContentKind::ReferenceGraph`, bus `SlotKind::ReferenceGraph`, the `rows::SlotKind` → bus `SlotKind` mapping, the `slot_content()` arm, the kind lists in the doc strings of `SlotContentKind`, `layout.setSlotContent` and `layout.get` (bus help text), and the `catalog_version` bump with its generation comment (pinned in `src-tauri/tests/layout_commands.rs`).
- `prompts/engram-help.md`: the `content(…)` list of `layout.get` and the `--content <…>` list of `layout.setSlotContent`. No test pins these lines.
- `src-tauri/src/layout/tab_name.rs`: the `slot_label` arm. CI `shell gate 2` requires every variant there by name.
- `src-tauri/src/ui_text.rs`: `TabWord::ReferenceGraph`, `TabWord::ALL`, and the en/ko arms of `tab_word`.

**Frontend**

- `src/components/layout/LayoutLeaf.tsx`: the renderer branch and `hasContent`. The focus gate needs no line (`isContentSlot` allowlist).
- `src/components/agent/selectOpenTarget.ts`: no line. The allowlist already excludes the kind, and a test pins that.
- `src/commands/slotContentCommands.ts`: `slot.fill.referenceGraph`, its child entry in the empty slot's **New content** menu, and `'reference_graph'` in the `hideOn` of `slot.assignRunningAgent`.
- `src/commands/tabCommands.ts`: `SLOT_CONTENT_TYPES` and the unit-variant case of `validateSlotContent`. The compiler does not check this whitelist.
- `src/i18n/en.ts` / `ko.ts`: `slot.fillReferenceGraph` and the `referenceGraph` namespace.
- `src/api/agentClient.ts` `BusCommands`: `library.refresh` (only the viewer sends it). `src/api/busTypes.ts`: the `LibraryRefreshArgs` / `LibraryRefreshOk` re-exports. `library.referenceGraph` there stays with the query, not with the slot.
- `src/styles/theme.css`: the `--graph-*` token block.
- `package.json`: `@xyflow/react` and `@dagrejs/dagre`. `scripts/licenses/glf.jsonc` and `scripts/licenses/npm/react-compiler-runtime.txt`: the license text of `react-compiler-runtime` (pulled in by `@xyflow/react`, it ships none).

**Tests**

- Shell (`--test lib_unit`): `layout/types.rs` (serde tag), `state/schema.rs` (`node_shapes` and its expected set), `state/codec.rs` (`full_state` popout), `state/convert.rs` (round trip and the table-word list), `layout/tab_name.rs` (words and labels), `layout/manager.rs` (occupied for spawn, clears unknown content).
- Shell (`--test layout_commands`): `slot_content_places_a_reference_graph` and the `show_*` refusal list.
- Frontend: `slotContentCommands.test.ts`, `slotCommands.test.ts`, `tabCommands.test.ts`, `selectOpenTarget.test.ts`, `ViewLayoutRenderer.test.tsx` (stubs the slot module). The viewer's own tests live in its folder.

## Where to look

- The decision to keep it a variant, and the registry conversion: ADR-0428. The slot content model: ADR-0060.
- The data query: `library.referenceGraph` in the asset library (`asset-library.md`). What the daemon judges and what the viewer computes: ADR-0427. The signal and the re-fetch triggers: ADR-0426. Popups in the window top layer: ADR-0429.
- A node or edge looks wrong: `deriveVisuals` (`viewState.ts`) for hidden / dimmed / lit, then the `nodes` / `edges` memos in `ReferenceGraphSlot.tsx` for badge, mount state and edge style. An edge takes a wrong path: its route in `layoutGraph` (`layout.ts`), then `routedPath` (`RoutedEdge.tsx`).
- The view jumps after an update: `planViewport` and `survivor` (`anchor.ts`). The graph does not update: `triggers.ts`, then `graphSource.ts`.
- The viewer's tests: `src/slots/reference-graph/*.test.ts(x)`, fixtures in `testing/graphFixtures.ts`.
- How slot menus are built (`registerSlotMenu`, `hideOn`): `src/commands/slotMenu.ts`.
