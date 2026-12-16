# ADR-0514: Slot menu allows a second submenu level and folds Library 1-4 under New content > Library

- Status: Accepted (2026-12-17, basis: user decision)
- Related: Amends ADR-0065 (Nesting is limited to 1 level) · ADR-0428 (library slot numbers 1-4) · ADR-0498 (shared floating layer placement)

## Context
The library screen (ADR-0428) added four rows to the slot menu's "New content" submenu: Library 1, Library 2, Library 3 and Library 4, beside Agent list, Usage and Reference graph — seven flat rows. ADR-0065 allowed only one submenu level, so the four library rows could not be grouped.

The user, shown the seven flat rows: 「일단 컨텐츠 메뉴가 많아지면 안좋잖아. 뎁스가 하나 있어야 되는거 아님?」, then 「Library 는 안으로 한단계 들어가야지.」 and 「일단 Library는 한댑스 만들라니깐.」

## Decision
1. A slot menu container may hold containers, at most two submenu levels deep: top menu → container → container → execution items. A container inside a second-level container is still rejected as a developer error and skipped.
2. "New content" holds a "Library" container whose children are the four existing commands `slot.fill.library1` … `slot.fill.library4`. The rows keep their command titles ("Library 1" … "Library 4").
3. A second-level flyout opens from its parent row the same way the first level does — pointer hover and the keyboard — and is placed by the shared floating-layer rule (ADR-0498).
4. The LLM path does not change: the commands and their ids stay as they are; only the menu grouping moves.

## Rejected alternatives
- Keep the seven flat rows — rejected directly by the user (「컨텐츠 메뉴가 많아지면 안좋잖아」); also above the 3-6 rows GNOME HIG advises for a submenu (ADR-0065 survey).
- One "Library" row that opens the lowest library number not open yet (VS Code terminal numbering) — main's recommendation, no nesting needed; weak (no measurement), rejected directly by the user (「Library는 한댑스 만들라니깐」).
- Short child labels "1" … "4" under "Library" — main decision: a bare number reads poorly in the accessibility tree the LLM and tests read, and needs a per-row label override; weak (no measurement).

## Rationale
The user's decision. This goes against the ADR-0065 survey's advice to avoid nesting (GNOME HIG discourages nested submenus); the user chose the depth to keep "New content" short as more content kinds arrive.

## Consequences / invariants
- `src/commands/slotMenu.ts` shape check: depth cap moves from one to two levels; deeper nesting stays a developer error.
- `src/components/slot/SlotContextMenu.tsx` renders a flyout from a flyout row with the same pointer and keyboard handling as the first level.
- `src/commands/slotContentCommands.ts` `slot.newContent`: the library rows move into the "Library" container; the container label is new UI text in `src/i18n/en.ts` and `ko.ts`.
