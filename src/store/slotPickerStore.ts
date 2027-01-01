// The open/target state of a picker that fills a slot (frontend-only UI state): the agent monitoring picker (`monitoringPickerStore.ts`) and the picker of open
//   terminals (`terminalPickerStore.ts`) are each one store made here.
// ★Role★: holds only which slot the picker is open for. What the choice does is not held here (§5 single control surface); this store is the pure display state "picker open, target = (viewId, slotId)" (ADR-0067 invariant).
// ★Target = the right-clicked slot (explicit)★: open(viewId, slotId) carries the coordinates so placement does not depend on focus (cuts focus-steal at the source). Right-click does not touch focused_slot_id, so this store is unrelated to focus too.
// ★Per-window instance★: a zustand module store, so each webview window has its own — the picker appears only in the window that opened it (the command runs in the window owning the right-clicked slot).
// ADR-0067

import { create } from 'zustand'

/** Coordinates of the slot the picker targets (the right-clicked slot). null when closed. */
export interface SlotPickerTarget {
  /** View id the right-clicked slot belongs to (comes from the tab override WindowLayout passed). */
  viewId: string
  /** Node id of the right-clicked slot (SlotContent assignment target). */
  slotId: string
}

interface SlotPickerState {
  /** Target coordinates if open, null if closed. The picker decides whether to mount by this value. */
  target: SlotPickerTarget | null
  /**
   * ADR-0531: `document.activeElement` when the picker went from closed to open — on every path (slot menu, key, LLM), read before the
   * picker's modal layer makes the window inert. A replacement open keeps it (it would otherwise be the picker's own search field).
   * The picker returns focus to it after Esc or a press outside its box (backdrop, title row). Cleared on close.
   */
  opener: Element | null
  /** Monotonic counter, +1 on every open(). WindowLayout passes it as `key={openId}` so the picker remounts fresh on every open (no stale query/activeIndex flash, ADR-0067). The value is preserved while closed, so the key changes at the next open. */
  openId: number
  /** Open the picker — fix the target by carrying the right-clicked slot's coordinates (called from the §5 command). */
  open: (viewId: string, slotId: string) => void
  /** Close the picker (select · Esc · a press outside the box). Clear the target. */
  close: () => void
}

export const createSlotPickerStore = () =>
  create<SlotPickerState>(set => ({
    target: null,
    opener: null,
    openId: 0,
    open: (viewId, slotId) =>
      set(s => ({
        target: { viewId, slotId },
        opener: s.target === null ? document.activeElement : s.opener,
        openId: s.openId + 1,
      })),
    close: () => set({ target: null, opener: null }),
  }))
