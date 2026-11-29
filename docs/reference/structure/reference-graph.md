# Reference graph slot structure

> **Live reference, edited in place.** Where the reference graph slot lives and what touches it. The code holds the details. Anchors are file and symbol names only.

**Whole picture** = `docs/reference/architecture.md` · **The library it shows** = `asset-library.md` (this folder)

---

## What it is

A slot kind that shows the asset library's reference graph: which presets, instructions, skills and settings files point at which. It is a hard-coded `SlotContent` variant with no config fields, like `Usage` and `AgentList` (ADR-0060). It stays a variant until all slot kinds move to a registry together (ADR-0428). The body shows only its title for now and fetches no data. The read-only query for its data is `library.referenceGraph` (asset library); the slot does not call it yet. It is a control slot: you can't focus it by clicking, "open agent" never targets it, and "Monitor agent" is not on its menu.

## Modules

| Place | Responsibility |
|---|---|
| `src-tauri/src/layout/types.rs` `SlotContent::ReferenceGraph` | The layout model's value. On the wire and on disk it is `{"type":"reference_graph"}`, and the frontend type comes from `src-tauri/bindings/SlotContent.ts` |
| `src/slots/reference-graph/` | Everything of the viewer on the frontend. Today that is `ReferenceGraphSlot.tsx`, which draws the title only |
| `src/commands/slotContentCommands.ts` `slot.fill.referenceGraph` | Puts the kind into the right-clicked slot. It is the human path and an `__engramCmd` command |

## Wiring

- **Human:** right-click an empty slot, then **New content ▶ Open reference graph**. This runs `slot.fill.referenceGraph` with the slot's coordinates, which calls `viewStore.setSlotContent` (Tauri `set_slot_content`). The shell writes the model and broadcasts `layout:updated`, and `LayoutLeaf` draws `ReferenceGraphSlot`.
- **LLM through the bus:** `layout.setSlotContent --content ReferenceGraph` (bus `SlotContentKind::ReferenceGraph` → `slot_content()` → `apply::set_slot_content_at`). `show_*` or an agent with this kind is refused as `INVALID_ARGUMENT`. The answer rows and `layout.get` name the kind `ReferenceGraph`.
- **LLM inside the window:** `__engramCmd.run('layout.setSlotContent', {viewId, slotId, content: {type: 'reference_graph'}})`. The tag passes the `SLOT_CONTENT_TYPES` whitelist in `tabCommands.ts` and is folded to the declared spelling.
- **Persistence:** saved like any known kind (`state/convert.rs`). A build that does not know the kind keeps the raw value as unknown content.
- **Tab name:** `slot_label` gives `TabWord::ReferenceGraph` ("Reference graph" / "참조 그래프" in `ui_text.rs`), and the word is in `TabWord::ALL` so it is never seeded as an agent name.
- **Control slot:** `isContentSlot` (`src/components/agent/selectOpenTarget.ts`) is an allowlist (`empty` · `agent`) shared by `LayoutLeaf`'s click-to-focus gate and `selectOpenTarget`, so it already excludes this kind without naming it. The one control-slot list that names it is the `hideOn` of `slot.assignRunningAgent` in `slotContentCommands.ts`.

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
- `src/i18n/en.ts` / `ko.ts`: `slot.fillReferenceGraph` and `referenceGraph.title`.

**Tests**

- Shell (`--test lib_unit`): `layout/types.rs` (serde tag), `state/schema.rs` (`node_shapes` and its expected set), `state/codec.rs` (`full_state` popout), `state/convert.rs` (round trip and the table-word list), `layout/tab_name.rs` (words and labels), `layout/manager.rs` (occupied for spawn, clears unknown content).
- Shell (`--test layout_commands`): `slot_content_places_a_reference_graph` and the `show_*` refusal list.
- Frontend: `slotContentCommands.test.ts`, `slotCommands.test.ts`, `tabCommands.test.ts`, `selectOpenTarget.test.ts`, `ViewLayoutRenderer.test.tsx`.

## Where to look

- The decision to keep it a variant, and the registry conversion: ADR-0428. The slot content model: ADR-0060.
- The data query: `library.referenceGraph` in the asset library (`asset-library.md`).
- How slot menus are built (`registerSlotMenu`, `hideOn`): `src/commands/slotMenu.ts`.
