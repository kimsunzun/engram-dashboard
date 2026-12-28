# ADR-0462: Settings slot is one SlotContent variant with the tab as data; tabs come from a frontend registry; settings.open reuses one slot

- Status: Accepted (2026-12-07, basis: S37 PC-link UI TRD draft 3.5 §7 D1 and D11 + PRD O5 and O11 (main defaults) + PRD+TRD review passed (deep) 2026-12-07) · partly replaced by ADR-0508 (decision 3 settings.open tab and answer) · partly replaced by ADR-0558 (decision 3 where no second window can open)
- Related: ADR-0060 (typed SlotContent union, customization as data inside a variant) · ADR-0428 (new slot kinds stay hard-coded variants until the registry conversion) · ADR-0398 · ADR-0447 (no-UI refusals) · ADR-0055 · ADR-0307 (LLM command surface) · ADR-0372 (shell settings stay LLM-only) · ADR-0064 · ADR-0065 (co-located registration) · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§2 · §3-3 · §7 D1 · D8 · D11 · M11 · M12 · U3) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (R2 · R3 · R4 · O5 · O10 · O11) · Amended by ADR-0508 (decision 3 settings.open tab and answer) · Amended by ADR-0558 (decision 3 where no second window can open)

## Context
The S37 PC-link redesign moves everything about other PCs out of the hand-placed PC list slot into a generic settings screen: a ⚙ button in the tab row opens a settings slot as a popout that docks like any slot, and its left tab list is filled per feature (PRD R2, R3). This step fills only PC connection; Shortcuts and Right-click menu show as dimmed coming-soon entries. Agents need the same entry point (PRD R4). ADR-0060 keeps slot content a typed union and puts per-feature variety in data inside a variant; ADR-0428 keeps new slot kinds as hard-coded variants until every kind moves to a registry together, and counted about fifteen touch points per slot kind.

## Decision
1. **One variant, the tab as data**: `SlotContent::Settings { tab }`, persisted in `state.json`. The shell owns the list of openable tab ids (ts-rs exported; this step: `pc_connection`) and accepts only those on every write, from the bus and from Tauri. A saved id this version does not know loads as written; the frontend shows the first openable tab without writing back.
2. **Tabs come from a frontend registry**: a DOM-free registration per feature (`registerSettingsTab`, the co-located pattern of `registerSlotMenu` in `src/commands/slotMenu.ts`), shown by `order`. A coming-soon entry is a registration without a panel: not selectable, and not an id the shell accepts.
3. **One settings slot (reuse rule)**: ⚙ and `settings.open --tab <id>` run one apply function. It first checks that the UI is built; with no UI it is refused with nothing changed and names `window.showAll` (ADR-0447). Then it reuses the first settings slot found (main window first): sets its tab, activates its layout tab, raises and focuses its window. Only when none exists does it open a new popout with one tab holding one settings slot. An unknown id is `INVALID_ARGUMENT` listing the ids.
4. **One name for the open action**: `settings.open` on the shell bus and in the frontend registry, joining the `settings` help section beside `settings.get` / `set` / `reset` / `schema`. `layout.setSlotContent` accepts `Settings` with an optional `settings_tab` (default `pc_connection`).
5. The shell's own `settings.*` keys (theme, UI language, daemon start) get no tab in this step (ADR-0372; T-170).

## Rejected alternatives
- **One `SlotContent` variant per settings tab** (a PC-connection slot kind, later a shortcuts slot kind, …) — each slot kind costs about fifteen touch points in the shell and the frontend (ADR-0428 survey count), and ADR-0060 puts per-feature variety in data inside one variant. Grounds: quantitative.
- **A generic registry-driven slot kind for settings now** — ADR-0428 moves all slot kinds to a registry together, not one at a time; the user rejected the piecemeal path directly there. Grounds: rejected directly by the user (ADR-0428).
- **A new settings slot on every ⚙ press or `settings.open`** (PRD O5 alternative) — the reuse follows VS Code's single-instance settings editor, named from memory and not re-checked. weak (main default; to be raised to the user).
- **A bus name such as `layout.openSettings` beside the frontend `settings.open`** (the draft-2 name) — command names reuse the ids the frontend registry registers; a second spelling gives one action two names (`src-tauri/src/layout/commands.rs` naming rule). Grounds: code.

## Rationale
- Within ADR-0060 and ADR-0428 (TRD §7 D1, D8): the new kind is one more hard-coded variant; per-feature tabs add data, not variants.
- The shell validates ids on write so a persisted layout never holds a tab the frontend cannot open; the frontend keeps the panels and their co-located registration.
- S37 PC-link UI PRD+TRD review passed (deep) on draft 3.5 (2026-12-07).

## Consequences / invariants
- Adding a settings tab = one frontend registration + its id in the shell's openable list; no new `SlotContent` variant.
- The `Settings` kind follows ADR-0428's touch-point path, including the lists the compiler does not check (the content-type whitelist of the tab commands, the control-slot `hideOn` words, the content lists in `engram-help.md`), and joins the registry conversion's work list.
- `SlotContent::Peers` is removed in the same step; old `peers` slots in dev state files fold into unknown content (ADR-0060 path), not into the retired-kind list (ADR-0398 — `peers` never shipped).
- No second LLM surface: agents use the bus `settings.open`; the frontend command has no `help` (ADR-0055, ADR-0307).
