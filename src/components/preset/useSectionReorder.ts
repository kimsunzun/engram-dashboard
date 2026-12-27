// ⋮⋮ order inside a preset editor section (PRD R22 · D2): which sections take it, where one Alt+↑ / Alt+↓ moves a row, and the
//   keyboard half of reordering. Every move is one `move` draft edit, saved by [Save] like any other edit
//   — an agent target's goes to its `MoveSink` instead (one bus command each).
// The LLM orders a preset file with the bus `preset.reorder` (or one `preset.save`); this module only edits a person's draft.

import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from 'react'

import type { DraftEdit, DraftLists, DraftSection } from './presetDraft'

/** The sections a person orders. Skills are listed by name and take no ⋮⋮ (D2); hooks follow file order, which is load order. */
export const REORDER_SECTIONS: ReadonlySet<DraftSection> = new Set(['presets', 'instructions', 'hooks', 'settings', 'folders'])

/** The react-dnd item type of a dragged editor row. */
export const ROW_DRAG_TYPE = 'preset-editor-row'

/** What a dragged row carries: its place in the draft and its row key, both as at the drag's start (a row menu's: at its opening). */
export interface RowDragItem {
  section: DraftSection
  index: number
  rowKey: string
}

/** The ⋮⋮ handle carries its row's place in these, so a key press on the row finds it. */
export const HANDLE_SECTION_ATTR = 'data-reorder-section'
export const HANDLE_INDEX_ATTR = 'data-reorder-index'

/**
 * Where `item`'s row is drawn now among the rows in `root`; `null` = it is not. The place nearest `item.index` when its key is drawn twice
 * (a preset attached twice).
 */
export function drawnAt(root: ParentNode | null | undefined, item: RowDragItem): number | null {
  let best: number | null = null
  for (const el of root?.querySelectorAll(`[${HANDLE_INDEX_ATTR}]`) ?? []) {
    if (el.getAttribute(HANDLE_SECTION_ATTR) !== item.section) continue
    if (el.closest('[data-row-key]')?.getAttribute('data-row-key') !== item.rowKey) continue
    const at = Number(el.getAttribute(HANDLE_INDEX_ATTR))
    if (best === null || Math.abs(at - item.index) < Math.abs(best - item.index)) best = at
  }
  return best
}

/** Where the row at `from` of a list of `length` goes one step up (`-1`) or down (`+1`); `null` = it is already at that end. */
export function stepTarget(from: number, step: -1 | 1, length: number): number | null {
  const to = from + step
  return to < 0 || to >= length ? null : to
}

/** A drop's destination as the drop line showed it: the row dropped on, and which side of it the moved row lands. */
export interface DropAt {
  rowKey: string
  side: 'before' | 'after'
}

/**
 * Where a move goes instead of a `move` draft edit — an agent target, whose moves are queued bus commands: `rowKey` names the moved
 * row as it was when the move began, so a list changed since by an earlier answer moves that row and no other; `drop` (a drag)
 * names where it lands by row, absent (Alt+↑ / Alt+↓) = by `to - from` places.
 */
export type MoveSink = (section: DraftSection, from: number, to: number, rowKey: string, drop?: DropAt) => void

export interface SectionReorder {
  /** One `move` edit (or `onMove`); nothing when `from` = `to`. */
  move(section: DraftSection, from: number, to: number, rowKey: string, drop?: DropAt): void
  /** Moves the row at `from` one place; nothing at the list's end. The focus follows the row. */
  step(section: DraftSection, from: number, by: -1 | 1, rowKey: string): void
  /** `step` for the row `item` names, wherever it is drawn by now — an open menu's items outlive a change of the list. Nothing when the row is gone. */
  stepRow(item: RowDragItem, by: -1 | 1): void
  /** Whether the drawn list has a place one step further. */
  canStep(section: DraftSection, from: number, by: -1 | 1): boolean
  /** Alt+↑ / Alt+↓ on a focused row (or anything inside it) of an orderable section moves that row one place (VS Code's Move Line). */
  onKeyDown(e: KeyboardEvent<HTMLElement>): void
}

/**
 * The moves of one editor. `scope` is the element around its sections: after a keyboard move the focus goes back to the moved row
 * there — the rows are keyed by place, so the focused element would otherwise stay at the old place, now another row.
 */
export function useSectionReorder(
  lists: DraftLists | null,
  dispatch: (edit: DraftEdit) => void,
  scope: HTMLElement | null,
  onMove?: MoveSink,
): SectionReorder {
  const move = useCallback(
    (section: DraftSection, from: number, to: number, rowKey: string, drop?: DropAt) => {
      if (from === to) return
      if (onMove) onMove(section, from, to, rowKey, drop)
      else dispatch({ type: 'move', section, from, to })
    },
    [dispatch, onMove],
  )

  const [refocus, setRefocus] = useState<{ section: DraftSection; rowKey: string } | null>(null)
  useEffect(() => {
    if (refocus === null || scope === null) return
    const section = scope.querySelector(`[data-editor-section="${refocus.section}"]`)
    const row = [...(section?.querySelectorAll<HTMLElement>('[data-row-key]') ?? [])].find(
      r => r.getAttribute('data-row-key') === refocus.rowKey,
    )
    row?.focus()
    setRefocus(null)
  }, [refocus, scope])

  const step = (section: DraftSection, from: number, by: -1 | 1, rowKey: string) => {
    if (lists === null) return
    // A move sink's list may be behind a move still in flight, so its end is judged when the move's turn comes (the sink clamps —
    //   `useAgentPresetEdits` `reorder`); a draft's list is the one drawn.
    const to = onMove ? from + by : stepTarget(from, by, lists[section].length)
    if (to === null) return
    move(section, from, to, rowKey)
    setRefocus({ section, rowKey })
  }
  // Through a ref: the menu that asks holds the function of the render it opened in, and that one's lists.
  const stepNow = useRef(step)
  stepNow.current = step
  const stepRow = (item: RowDragItem, by: -1 | 1) => {
    const from = drawnAt(scope, item)
    if (from !== null) stepNow.current(item.section, from, by, item.rowKey)
  }
  const canStep = (section: DraftSection, from: number, by: -1 | 1) => lists !== null && stepTarget(from, by, lists[section].length) !== null

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (!e.altKey || e.ctrlKey || e.shiftKey || e.metaKey) return
    const by = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : null
    if (by === null || lists === null) return
    const row = (e.target as Element).closest('[data-row-key]')
    const handle = row?.querySelector(`[${HANDLE_INDEX_ATTR}]`)
    if (!row || !handle) return
    const section = handle.getAttribute(HANDLE_SECTION_ATTR) as DraftSection
    const from = Number(handle.getAttribute(HANDLE_INDEX_ATTR))
    e.preventDefault()
    step(section, from, by, row.getAttribute('data-row-key') ?? '')
  }

  return { move, step, stepRow, canStep, onKeyDown }
}
