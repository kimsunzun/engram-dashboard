# Reference graph slot structure

> **Live reference, edited in place.** Where the reference graph slot lives and what touches it. The code holds the details. Anchors are file and symbol names only.

**Whole picture** = `docs/reference/architecture.md` · **The library it shows** = `asset-library.md` (this folder)

---

## What it is

A slot kind that shows the asset library's reference graph: which presets, instructions, skills and settings files point at which. It is a hard-coded `SlotContent` variant with no config fields, like `Usage` and `AgentList` (ADR-0060). It stays a variant until all slot kinds move to a registry together (ADR-0428). It is a control slot: you can't focus it by clicking, "open agent" never targets it, and "Monitor agent" is not on its menu.

The viewer is read-only. Its data is the daemon query `library.referenceGraph` (asset library), which judges every fact — problems, unused items, mount state (ADR-0427). The viewer computes only what depends on the screen: coordinates, selection, focus chain, search, type filters, what changed since the last fetch, and where the viewport goes after an update. Besides that query, the only bus command it sends is `library.refresh` (the Refresh button); to the shell it reports only what `referenceGraph.show` needs (its registration, its touches, taking its request).

## Modules

| Place | Responsibility |
|---|---|
| `src-tauri/src/layout/types.rs` `SlotContent::ReferenceGraph` | The layout model's value. On the wire and on disk it is `{"type":"reference_graph"}`, and the frontend type comes from `src-tauri/bindings/SlotContent.ts` |
| `src/slots/reference-graph/ReferenceGraphSlot.tsx` | The slot: toolbar, React Flow canvas, minimap, focus chip, error banner, node tooltip. `applyReply` applies each graph the source hands over |
| `src/slots/reference-graph/graphSource.ts` | The fetch runner: subscribes every trigger before the first fetch, one fetch in flight plus a dirty flag, every completed reply applied, one retry then the error |
| `src/slots/reference-graph/triggers.ts` | The re-fetch causes (ADR-0426): `library-changed`, agent list, profile list, link connected again, slot visible again, window focus |
| `src/slots/reference-graph/graphModel.ts` | The reply indexed for lookups (`GraphIndex`, edge ids), neighbours, the whole chain, name match, unused, "holds a problem" |
| `src/slots/reference-graph/layout.ts` | dagre `rankdir: LR`; unused items with no edge go in a block below the item column; fixed node size. Keeps dagre's route (`points`) of every edge by edge id, and `lerpRoutes` moves routes with the node animation |
| `src/slots/reference-graph/RoutedEdge.tsx` | The edge type every edge uses: a uniform cubic B-spline (`routedPath`, the curve of d3's `curveBasis` that mermaid draws dagre's edges with) from the source handle to the target handle with the route's interior points as control points, so an edge that skips a rank goes through the gaps of the ranks between, not behind their nodes. A backward edge (a preset cycle — dagre routes it right to left) keeps dagre's border ends instead of the handles (`edgePoints`), so it does not cross its end nodes. Stroke, arrow, label (at the curve's midpoint) and dim / quiet class come from the edge object |
| `src/slots/reference-graph/viewState.ts` | The view reducer (selection, focus, search, type filters, Unused toggle, fitted flag, pre-search viewport) and `deriveVisuals` (hidden / dimmed / lit per node and edge); `planShow` turns a `referenceGraph.show` request into actions and one viewport move |
| `src/slots/reference-graph/diff.ts` | Structural (node or edge id set differs) vs data-only change (`rev` / `problem` / `name` → flash) |
| `src/slots/reference-graph/anchor.ts` | Where the viewport goes after a structural update: focus chain, search matches, fitted, else the anchor node keeps its screen position; `survivor` for an anchor that is gone |
| `src/slots/reference-graph/GraphNode.tsx` · `Popup.tsx` · `referenceGraph.css` | The node (type tag, name, mount or mount state, problem badge, flash); the top-layer popup (ADR-0429); the styles |
| `src/commands/slotContentCommands.ts` `slot.fill.referenceGraph` | Puts the kind into the right-clicked slot. It is the human path and an `__engramCmd` command |
| `src/commands/referenceGraphCommands.ts` `referenceGraph.show` | The LLM path that drives one viewer: `parseShowArgs`, resolving the target through `library.referenceGraph` (its `focus`), `graphSlotsInOrder` / `chooseViewer`, then the shell's open and send |
| `src/slots/reference-graph/showChannel.ts` | The viewer's side of `referenceGraph.show`: `graphShowChannel` (register, unregister, touch, take, the targeted `reference-graph:request` event), `createTouchReporter` (every pointer-down; a wheel burst's first and last event), `showSteps` (the step type `ShowStep` lives in `viewState.ts`) |
| `src-tauri/src/layout/reference_graph.rs` | The shell's memory for `referenceGraph.show`, kept in `ViewManager` (`graph_viewers`, never saved): per-slot viewer instance, the one last-touched value, one pending request per slot; pruned in `ViewManager::bump_version` |
| `src-tauri/src/commands/reference_graph.rs` | The Tauri commands `reference_graph_register` · `_unregister` · `_touch` · `_take` · `_last_touched` · `_open` · `_send`, the bridge deadline lookup, and the `reference-graph:request` emit after the lock |

## Wiring

- **Human:** right-click an empty slot, then **New content ▶ Open reference graph**. This runs `slot.fill.referenceGraph` with the slot's coordinates, which calls `viewStore.setSlotContent` (Tauri `set_slot_content`). The shell writes the model and broadcasts `layout:updated`, and `LayoutLeaf` draws `ReferenceGraphSlot`.
- **LLM through the bus:** `layout.setSlotContent --content ReferenceGraph` (bus `SlotContentKind::ReferenceGraph` → `slot_content()` → `apply::set_slot_content_at`). `show_*` or an agent with this kind is refused as `INVALID_ARGUMENT`. The answer rows and `layout.get` name the kind `ReferenceGraph`.
- **LLM inside the window:** `__engramCmd.run('layout.setSlotContent', {viewId, slotId, content: {type: 'reference_graph'}})`. The tag passes the `SLOT_CONTENT_TYPES` whitelist in `tabCommands.ts` and is folded to the declared spelling.
- **Persistence:** saved like any known kind (`state/convert.rs`). A build that does not know the kind keeps the raw value as unknown content.
- **Tab name:** `slot_label` gives `TabWord::ReferenceGraph` ("Reference graph" / "참조 그래프" in `ui_text.rs`), and the word is in `TabWord::ALL` so it is never seeded as an agent name.
- **Control slot:** `isContentSlot` (`src/components/agent/selectOpenTarget.ts`) is an allowlist (`empty` · `agent`) shared by `LayoutLeaf`'s click-to-focus gate and `selectOpenTarget`, so it already excludes this kind without naming it. The one control-slot list that names it is the `hideOn` of `slot.assignRunningAgent` in `slotContentCommands.ts`.

- **Viewer data:** on mount the slot starts `graphSource`, which subscribes the triggers of `triggers.ts` and then sends `agentClient.busCommand('library.referenceGraph', {})`. Every reply goes to `applyReply`: the first is laid out and fitted; one with the same node and edge ids keeps every position and flashes the nodes whose data changed; one with different ids is laid out again, nodes and edge routes animate to their new places (300 ms) while the viewport moves by `planViewport` on the same easing. A forward edge's ends are its nodes' handles, so it stays on them while they move; a backward edge (a preset cycle) ends on the border points dagre computed for the final layout.
- **LLM drives a viewer (`referenceGraph.show`):** a webview command with `help`, so it is offered on the bus (`offeredCommands`). The handler (`showInReferenceGraph`) works in this order: (1) `library.referenceGraph --target <agent>` or `--item <path or name>`; the daemon's `CONFLICT` / `NOT_FOUND` are thrown as `CommandFailure` and reach the caller typed through the bridge (`report_command_outcome` `code` / `args` → `webview_failure`, which lets only `WEBVIEW_ERROR_CODES` through), before anything is read or opened; the reply's `focus` is the node id. (2) The viewer: `reference_graph_last_touched`, and every window's layouts through `list_windows` / `list_tabs` / `get_view` (windows sorted by `number` = the `window.list` order, then tab row, then tree preorder); the last-touched slot if it still holds a graph, else the first; none → `reference_graph_open` (`apply::open_reference_graph`: under the lock it first answers a Reference Graph that is open by now (`ViewManager::chosen_graph_slot`, `opened: false`), so two first calls open one viewer; else `resolve_spawn_slot(main's active tab, None)`, refused with the `layout.setSlotContent` hint when no slot is empty). A window whose layout cannot be read during discovery (it closed meanwhile) is skipped; the call fails only when no window could be read. (3) `reference_graph_send` holds the request for that slot (a newer one replaces it), emits `reference-graph:request` to that slot's window after the lock, and the handler answers `{window, slot, opened, node}` — where it was sent, not the viewer's state.
- **Viewer side of `show`:** each mounted `ReferenceGraphSlot` (it gets `slotId` from `LayoutLeaf`) registers a random instance id, takes its request once both the registration and the `reference-graph:request` listener are in place (a notice emitted before `listen` resolves would be lost) and on every notice for its slot, and unregisters on unmount (only its own instance — a newer mount is not undone). `applyShow` applies a request through `planShow`: the target is revealed first (out of a focus chain it is not in, for `select`; the Unused toggle on when it is a hidden unused item; type filters and search only dim and are left alone), then search, then select = click state or focus = focus chain, then fit, the viewport move computed on the resulting state and aimed at the layout being animated to. A request taken before the first graph, or naming a node the graph does not have yet (the daemon resolved a new file or agent before the viewer's re-fetch landed), is held and tried against the next committed graph; if that one still lacks the node it is dropped with a warning. Pointer-down and wheel inside the slot (capture phase) report touches stamped with `Date.now()`.
- **Shell memory of `show`:** all under the layout mutex, never on disk. The touch with the latest happened-at time wins (a delayed wheel report cannot overwrite a later click); a touch from an instance that is not the slot's registered one is ignored; register, take, touch and unregister act only for the window that holds the slot's tab now (the calling `Window` from Tauri), so a call still in flight from the window a tab just left cannot drain the new window's request or overwrite its registration; every model change drops the entries of slots that no longer hold a Reference Graph (a new graph in the same slot inherits nothing). A webview reload and a tab moved to another window keep the last-touched value (slot ids survive `dock_tab` — ADR-0035).
- **Deadline:** `viewCommandBridge.settle` passes `{ requestId }` to `registry.run` → `Command.run`; the handler hands it to `reference_graph_open` and `reference_graph_send`, which look up the bridge seat (`ViewCommandBridge::deadline_of` — the `VIEW_REPLY_DEADLINE` instant stored in `Waiting`) and refuse once it has passed or the round trip is no longer waiting. An in-window call (`__engramCmd`) has no request id and skips the check — no caller waits on a bridge deadline there. Accepted known limits (not guarded): a viewer that takes its request and reloads before applying it loses that request; an OS clock moved backwards during a burst of touches can make an earlier touch win once.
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
- `src-tauri/src/layout/reference_graph.rs` (whole file) and `pub mod reference_graph` in `layout/mod.rs`; in `layout/manager.rs` the `graph_viewers` field, its `blank()` and `adopt_restored` lines, and the `prune_graph_viewers()` call in `bump_version`.
- `src-tauri/src/layout/apply.rs`: `open_reference_graph` and its imports.
- `src-tauri/src/commands/reference_graph.rs` (whole file), its two lines in `commands/mod.rs`, and the seven `reference_graph_*` lines in the `generate_handler!` list of `lib.rs`. `src-tauri/bindings/GraphShowMode.ts` · `GraphShowRequest.ts` · `GraphShowTarget.ts` · `GraphViewerOpened.ts` are generated from it.
- `prompts/engram-help.md`: the `referenceGraph.show` entry in the window screen's block of window-run commands, and "three" in that block's lead line.

**Frontend**

- `src/components/layout/LayoutLeaf.tsx`: the renderer branch and `hasContent`. The focus gate needs no line (`isContentSlot` allowlist).
- `src/components/agent/selectOpenTarget.ts`: no line. The allowlist already excludes the kind, and a test pins that.
- `src/commands/slotContentCommands.ts`: `slot.fill.referenceGraph`, its child entry in the empty slot's **New content** menu, and `'reference_graph'` in the `hideOn` of `slot.assignRunningAgent`.
- `src/commands/tabCommands.ts`: `SLOT_CONTENT_TYPES` and the unit-variant case of `validateSlotContent`. The compiler does not check this whitelist.
- `src/i18n/en.ts` / `ko.ts`: `slot.fillReferenceGraph` and the `referenceGraph` namespace (`showCommand` included).
- `src/commands/referenceGraphCommands.ts` (whole file) and its line in `src/commands/contributions.ts`; `'referenceGraph.show'` in `ON_THE_BUS` of `src/commands/busCommands.test.ts`.
- `src/components/layout/LayoutLeaf.tsx`: the `slotId` prop passed to `ReferenceGraphSlot`.
- `src/api/layoutTypes.ts`: the `GraphShowMode` · `GraphShowRequest` · `GraphShowTarget` · `GraphViewerOpened` re-exports.
- `src/api/agentClient.ts` `BusCommands`: `library.refresh` (only the viewer sends it). `src/api/busTypes.ts`: the `LibraryRefreshArgs` / `LibraryRefreshOk` re-exports. `library.referenceGraph` there stays with the query, not with the slot.
- `src/styles/theme.css`: the `--graph-*` token block.
- `package.json`: `@xyflow/react` and `@dagrejs/dagre`. `scripts/licenses/glf.jsonc` and `scripts/licenses/npm/react-compiler-runtime.txt`: the license text of `react-compiler-runtime` (pulled in by `@xyflow/react`, it ships none).

**Tests**

- Shell (`--test lib_unit`): `layout/types.rs` (serde tag), `state/schema.rs` (`node_shapes` and its expected set), `state/codec.rs` (`full_state` popout), `state/convert.rs` (round trip and the table-word list), `layout/tab_name.rs` (words and labels), `layout/manager.rs` (occupied for spawn, clears unknown content).
- Shell (`--test layout_commands`): `slot_content_places_a_reference_graph` and the `show_*` refusal list.
- Shell (`--test lib_unit`): `layout/reference_graph.rs` tests. Shell (`--test layout_apply`): `open_reference_graph_*`.
- Frontend: `src/commands/referenceGraphCommands.test.ts`.
- Frontend: `slotContentCommands.test.ts`, `slotCommands.test.ts`, `tabCommands.test.ts`, `selectOpenTarget.test.ts`, `ViewLayoutRenderer.test.tsx` (stubs the slot module). The viewer's own tests live in its folder.

## Where to look

- The decision to keep it a variant, and the registry conversion: ADR-0428. The slot content model: ADR-0060.
- The data query: `library.referenceGraph` in the asset library (`asset-library.md`). What the daemon judges and what the viewer computes: ADR-0427. The signal and the re-fetch triggers: ADR-0426. Popups in the window top layer: ADR-0429.
- A node or edge looks wrong: `deriveVisuals` (`viewState.ts`) for hidden / dimmed / lit, then the `nodes` / `edges` memos in `ReferenceGraphSlot.tsx` for badge, mount state and edge style. An edge takes a wrong path: its route in `layoutGraph` (`layout.ts`), then `edgePoints` / `routedPath` (`RoutedEdge.tsx`).
- The view jumps after an update: `planViewport` and `survivor` (`anchor.ts`). The graph does not update: `triggers.ts`, then `graphSource.ts`.
- `referenceGraph.show` drove the wrong viewer: `reference_graph_last_touched` and `chooseViewer`, then the touch reports (`createTouchReporter`, `touch_graph_viewer`). It answered but the viewer did nothing: `reference_graph_take` (registered instance?), then the held request in `applyShow`.
- The viewer's tests: `src/slots/reference-graph/*.test.ts(x)`, fixtures in `testing/graphFixtures.ts`.
- How slot menus are built (`registerSlotMenu`, `hideOn`): `src/commands/slotMenu.ts`.
