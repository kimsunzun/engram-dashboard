// The ⋮⋮ drag of the preset editor — react-dnd 14 with the HTML5 backend, the engine react-arborist already brings (B6 provisional
//   pick; no new package). `ReorderScope` gives one editor its own drag manager whose backend listens on the scope element, not the
//   window; `ReorderHandle` makes a row draggable by its handle and a drop target for the rows of its own section.
// A drop puts the dragged row in the target row's place (one `move` draft edit); a line on the target's top or bottom edge shows where.
// Why a manager of its own: a `DndProvider` without `manager` uses one manager per window (react-dnd 14 `createSingletonDndContext`),
//   shared with react-arborist's trees — the first provider mounted would fix the listening root for both.
// Why the scope stops drag events: the library tree's backend listens on the window and sees every drag event that bubbles there; with
//   no drag of its own it cancels `dragstart` and sets `dropEffect = 'none'` on `dragover` (react-dnd-html5-backend 14.1
//   `handleTopDragStart` / `handleTopDragOver`). So no drag event of an editor drag leaves the scope — React drag handlers inside the
//   scope do not see them either.

import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { createDragDropManager, type DragDropManager } from 'dnd-core'
import { DndProvider, useDrag, useDrop } from 'react-dnd'
import { HTML5Backend } from 'react-dnd-html5-backend'
import { GripVertical } from 'lucide-react'

import { useCoarsePointer } from '../../device/pointer'
import { t } from '../../i18n'
import type { ContextMenuItem } from '../ui/ContextMenu'
import type { DraftEdit, DraftLists, DraftSection } from './presetDraft'
import {
  HANDLE_INDEX_ATTR,
  HANDLE_SECTION_ATTR,
  REORDER_SECTIONS,
  ROW_DRAG_TYPE,
  useSectionReorder,
  type MoveSink,
  type RowDragItem,
  type SectionReorder,
} from './useSectionReorder'

const ReorderContext = createContext<Omit<SectionReorder, 'onKeyDown'> | null>(null)

/** Bubbling drag events the window-level backend acts on; `dragstart` is stopped always, these only while this scope's drag runs. */
const DRAG_EVENTS = ['dragenter', 'dragover', 'drop'] as const

function useScopedManager(root: HTMLElement | null): DragDropManager | null {
  const manager = useMemo(() => (root ? createDragDropManager(HTML5Backend, undefined, { rootElement: root }) : null), [root])
  useEffect(() => {
    if (!root || !manager) return
    const stopStart = (e: Event) => e.stopPropagation()
    // Read on the way down: by the time a `drop` bubbles back to the root, the backend has already ended the drag.
    let ownDrag = false
    const note = () => {
      ownDrag = manager.getMonitor().isDragging()
    }
    const stopOwn = (e: Event) => {
      if (ownDrag) e.stopPropagation()
    }
    root.addEventListener('dragstart', stopStart)
    for (const type of DRAG_EVENTS) {
      root.addEventListener(type, note, true)
      root.addEventListener(type, stopOwn)
    }
    return () => {
      root.removeEventListener('dragstart', stopStart)
      for (const type of DRAG_EVENTS) {
        root.removeEventListener(type, note, true)
        root.removeEventListener(type, stopOwn)
      }
    }
  }, [root, manager])
  return manager
}

/**
 * Wraps an editor's sections: its drag manager, and Alt+↑ / Alt+↓ on a focused row. It draws no box of its own (`display: contents`),
 * so its child keeps its place in the editor's layout. The children render once the scope element exists — the backend reads its
 * root when the first handle registers.
 */
export function ReorderScope({
  lists,
  dispatch,
  onMove,
  children,
}: {
  lists: DraftLists | null
  dispatch: (edit: DraftEdit) => void
  /** Takes the moves instead of `dispatch` (`MoveSink`). */
  onMove?: MoveSink
  children: ReactNode
}) {
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  const manager = useScopedManager(root)
  const reorder = useSectionReorder(lists, dispatch, root, onMove)
  return (
    <div ref={setRoot} style={{ display: 'contents' }} onKeyDown={reorder.onKeyDown}>
      {manager ? (
        <DndProvider manager={manager}>
          <ReorderContext.Provider value={reorder}>{children}</ReorderContext.Provider>
        </DndProvider>
      ) : null}
    </div>
  )
}

/** What a finger moves a row with, since it does not drag: Move up and Move down for the row's menu. None with a mouse or on a row with no place of its own (`index` null). */
export function useRowMoves(section: DraftSection, index: number | null, rowKey: string): ContextMenuItem[] {
  const reorder = useContext(ReorderContext)
  const coarse = useCoarsePointer()
  if (reorder === null || index === null || !coarse || !REORDER_SECTIONS.has(section)) return []
  const item = (id: string, label: string, by: -1 | 1): ContextMenuItem => ({
    id,
    label,
    disabled: !reorder.canStep(section, index, by),
    onSelect: () => reorder.step(section, index, by, rowKey),
  })
  return [item('move-up', t('touch.rowUp'), -1), item('move-down', t('touch.rowDown'), 1)]
}

type DropEdge = 'top' | 'bottom' | null

/**
 * Where the dragged row is drawn now, among the rows beside `handle`'s row: a queued move's answer may re-draw the list mid-drag, so
 * its place at the start can now be another row's (ADR-0503 d9 — an agent target's moves). The place nearest the start when its key
 * is drawn twice (a preset attached twice); the start place when it is not drawn.
 */
function drawnIndex(handle: Element | null, item: RowDragItem): number {
  let best: number | null = null
  for (const el of handle?.closest('[data-row-key]')?.parentElement?.querySelectorAll(`[${HANDLE_INDEX_ATTR}]`) ?? []) {
    if (el.getAttribute(HANDLE_SECTION_ATTR) !== item.section) continue
    if (el.closest('[data-row-key]')?.getAttribute('data-row-key') !== item.rowKey) continue
    const at = Number(el.getAttribute(HANDLE_INDEX_ATTR))
    if (best === null || Math.abs(at - item.index) < Math.abs(best - item.index)) best = at
  }
  return best ?? item.index
}

/** The ⋮⋮ of an orderable row of the editor's own lists — the row it sits in is the drag preview and the drop target. */
export function ReorderHandle({ section, index }: { section: DraftSection; index: number }) {
  const move = useContext(ReorderContext)?.move
  if (move === undefined) throw new Error('[ReorderHandle] rendered outside a ReorderScope')
  const ref = useRef<HTMLSpanElement>(null)
  const [, drag, preview] = useDrag<RowDragItem, unknown, unknown>(
    () => ({
      type: ROW_DRAG_TYPE,
      // Read when the drag starts: the row it starts on, even if an answer re-draws the list before the drop.
      item: () => ({ section, index, rowKey: ref.current?.closest('[data-row-key]')?.getAttribute('data-row-key') ?? '' }),
    }),
    [section, index],
  )
  const [edge, drop] = useDrop<RowDragItem, unknown, DropEdge>(
    () => ({
      accept: ROW_DRAG_TYPE,
      // Judged against where the dragged row is drawn now, not where the drag began.
      canDrop: item => item.section === section && drawnIndex(ref.current, item) !== index,
      // The destination goes as the drop line showed it — this row and its side — for a move sink that resolves it later.
      drop: item => {
        const from = drawnIndex(ref.current, item)
        move(section, from, index, item.rowKey, {
          rowKey: ref.current?.closest('[data-row-key]')?.getAttribute('data-row-key') ?? '',
          side: from > index ? 'before' : 'after',
        })
      },
      // Moving up lands before this row, moving down after it.
      collect: monitor => {
        const item = monitor.getItem() as RowDragItem | null
        return item && monitor.isOver() && monitor.canDrop() ? (drawnIndex(ref.current, item) > index ? 'top' : 'bottom') : null
      },
    }),
    [section, index, move],
  )
  useLayoutEffect(() => {
    const row = ref.current?.closest<HTMLElement>('[data-row-key]') ?? null
    drag(ref.current)
    preview(row)
    drop(row)
  }, [drag, preview, drop])
  // The row is EditorRow's element; its React style never sets box-shadow, so the drop line is drawn there directly.
  useEffect(() => {
    const row = ref.current?.closest<HTMLElement>('[data-row-key]')
    if (!row || edge === null) return
    row.style.boxShadow = `inset 0 ${edge === 'top' ? 2 : -2}px 0 var(--accent)`
    return () => {
      row.style.boxShadow = ''
    }
  }, [edge])
  return (
    <span
      ref={ref}
      {...{ [HANDLE_SECTION_ATTR]: section, [HANDLE_INDEX_ATTR]: String(index) }}
      data-drop-edge={edge ?? undefined}
      title={t('presetEditorD.reorderHandle')}
      // ADR-0546: nothing is faded in e-ink.
      className="shrink-0 cursor-grab text-muted opacity-60 group-hover:opacity-100 [@media(hover:none)]:opacity-100 [[data-theme=e-ink]_&]:opacity-100"
    >
      <GripVertical size={12} aria-hidden="true" />
    </span>
  )
}
