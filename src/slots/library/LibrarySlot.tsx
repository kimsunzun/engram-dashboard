// The library screen for one number (1–4): a top line (← → and the pressable path) over three panes — tree · list · detail — with
//   draggable boundaries whose sizes are part of the number's view state (`widths`, below). The shell owns that state: every
//   gesture here is a `libraryView.*` write (`libraryActions`, the LLM's bus commands) and the drawing follows the shell's notice
//   (`libraryViewStore`). The panes are their own folders and meet this frame only through `LibraryPaneProps`.
// It reports focus for find-and-focus (`focusReport.ts`) and joins the library re-fetch triggers (`useLibraryTriggers`).
// The whole screen is keyed by its number: putting Library 2 where Library 1 was mounts it afresh, so it re-reads the view state.
// ADR-0428

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode, type RefObject } from 'react'
import { ArrowLeft, ArrowRight } from 'lucide-react'

import { LIBRARY_SLOT_ATTR } from '../../commands/focusScope'
import { runLibraryScreenCommand } from '../../api/libraryScreenCommand'
import PresetEditor, { type EditorLock } from '../../components/preset/PresetEditor'
import { IconButton, TextLink } from '../../components/ui/Button'
import { lockBody, unlockBody } from '../../components/ui/dragBodyLock'
import { t } from '../../i18n'
import { useViewStore } from '../../store/viewStore'
import { reportSlotFocus } from '../focusReport'
import LibraryDetailPane from './detail/LibraryDetailPane'
import { useFocusToList } from './focusToList'
import { libraryActions, type LibraryActions } from './libraryActions'
import { LibraryQueryProvider, useLibraryStatus } from './libraryQueries'
import {
  installLibraryViewStore,
  refreshLibraryViewStates,
  useLibraryView,
  useLibraryViewReadError,
  type LibraryView,
} from './libraryViewStore'
import LibraryListPane from './list/LibraryListPane'
import type { LibraryPaneProps } from './paneProps'
import LibraryTreePane from './tree/LibraryTreePane'
import { useLibraryTriggers } from './useLibraryTriggers'

/** What `LibraryViewState.widths` holds for this screen: `[tree pane, detail pane]` in CSS px; the list takes the rest. */
export const DEFAULT_PANE_WIDTHS: readonly [number, number] = [240, 320]
const MIN_PANE_WIDTH = 120
const MIN_LIST_WIDTH = 160
/** The width one boundary takes (`w-1`) — where it can be dragged; what it draws is a 1px line in it. */
const BOUNDARY_WIDTH = 4

/** The saved widths, each entry falling back to its default when absent or unusable. */
export function paneWidths(saved: readonly number[]): [number, number] {
  const pick = (i: 0 | 1) => {
    const w = saved[i]
    return typeof w === 'number' && Number.isFinite(w) && w >= MIN_PANE_WIDTH ? w : DEFAULT_PANE_WIDTHS[i]
  }
  return [pick(0), pick(1)]
}

/**
 * The widths to draw in a row `rowWidth` px wide: as given when the list keeps its minimum beside them, else both panes shrink in
 * proportion to their room above their own minimum. When even the two minimums leave the list short, the list keeps its minimum and
 * the two panes share what is left equally, below their minimums and down to 0. Only the drawing — the saved widths are not
 * changed. `rowWidth` 0 (not measured) draws them as given.
 */
export function fitPaneWidths([tree, detail]: readonly [number, number], rowWidth: number): [number, number] {
  if (!(rowWidth > 0)) return [tree, detail]
  const over = tree + detail - (rowWidth - 2 * BOUNDARY_WIDTH - MIN_LIST_WIDTH)
  if (over <= 0) return [tree, detail]
  const treeRoom = tree - MIN_PANE_WIDTH
  const detailRoom = detail - MIN_PANE_WIDTH
  if (treeRoom + detailRoom <= over) {
    const each = Math.floor(Math.max(0, rowWidth - 2 * BOUNDARY_WIDTH - MIN_LIST_WIDTH) / 2)
    return [each, each]
  }
  const cut = over / (treeRoom + detailRoom)
  // Down, so the two rounded widths never take more than the room.
  return [Math.floor(tree - treeRoom * cut), Math.floor(detail - detailRoom * cut)]
}

/** The path's pressable parts: `team/skills` → `team` (folder `team`), `skills` (folder `team/skills`). */
export function pathCrumbs(folder: string | null): { label: string; folder: string }[] {
  if (!folder) return []
  const parts = folder.split('/').filter(p => p.length > 0)
  return parts.map((label, i) => ({ label, folder: parts.slice(0, i + 1).join('/') }))
}

function logFailure(what: string, done: Promise<unknown>): void {
  done.catch((e: unknown) => {
    console.error(`[LibrarySlot] ${what} failed: ${String(e)}`)
  })
}

export default function LibrarySlot({ slotId, number }: { slotId: string; number: number }) {
  return <LibraryScreen key={number} slotId={slotId} number={number} />
}

function LibraryScreen({ slotId, number }: { slotId: string; number: number }) {
  const rootRef = useRef<HTMLDivElement>(null)
  const generation = useViewStore(s => s.slotGenerations[slotId] ?? 0)
  const report = () => reportSlotFocus(slotId, generation)
  const title = t('slot.libraryTitle', { number: String(number) })

  // Every mount re-reads: notices reach only windows showing a number, so one shown here just now may be behind.
  useEffect(() => {
    void installLibraryViewStore().then(listening => (listening ? refreshLibraryViewStates() : undefined))
  }, [])

  return (
    <LibraryQueryProvider>
      <div
        ref={rootRef}
        // ADR-0526: the keymap's `libraryScreen` area marker (`src/keymap/areas.ts`), and the slot menu's key-label place (`SlotContextMenu.tsx`).
        {...{ [LIBRARY_SLOT_ATTR]: number }}
        data-focus-report={slotId}
        role="region"
        aria-label={title}
        // Focusable, so a press on empty space gives the slot the focus the report follows.
        tabIndex={-1}
        onPointerDownCapture={report}
        onFocusCapture={report}
        className="flex size-full flex-col"
        style={{ fontFamily: 'var(--font-ui)', fontSize: '13px', color: 'var(--text)' }}
      >
        <LibraryFrame number={number} title={title} rootRef={rootRef} />
      </div>
    </LibraryQueryProvider>
  )
}

function LibraryFrame({ number, title, rootRef }: { number: number; title: string; rootRef: RefObject<HTMLDivElement | null> }) {
  useLibraryTriggers(rootRef)
  const view = useLibraryView(number)
  const readError = useLibraryViewReadError()
  const status = useLibraryStatus()
  const actions = useMemo(() => libraryActions(number), [number])
  if (!view) {
    return readError ? <p className="m-0 p-3 text-muted wrap-anywhere">{t('library.viewReadFailed', { err: readError })}</p> : null
  }
  const paneProps: LibraryPaneProps = { number, view: view.state, status, actions }
  return (
    <>
      <TopBar title={title} view={view} actions={actions} />
      <Panes saved={view.state.widths} actions={actions} paneProps={paneProps} />
    </>
  )
}

/** A part of the path: a link in the text's colour. */
const CRUMB = 'text-foreground'

function TopBar({ title, view, actions }: { title: string; view: LibraryView; actions: LibraryActions }) {
  const crumbs = pathCrumbs(view.state.folder)
  return (
    <div className="flex shrink-0 items-center gap-1 border-b border-border px-2 py-1.5">
      <IconButton small label={t('library.back')} disabled={!view.canBack} onClick={() => logFailure('libraryView.back', actions.back())}>
        <ArrowLeft aria-hidden="true" />
      </IconButton>
      <IconButton small label={t('library.forward')} disabled={!view.canForward} onClick={() => logFailure('libraryView.forward', actions.forward())}>
        <ArrowRight aria-hidden="true" />
      </IconButton>
      {/* The padding keeps a crumb's focus ring inside the cut. */}
      <nav aria-label={t('library.location')} className="flex min-w-0 items-center gap-1.5 overflow-hidden p-1 whitespace-nowrap">
        <TextLink
          className={CRUMB}
          {...(crumbs.length === 0 ? { 'aria-current': 'location' as const } : {})}
          onClick={() => logFailure('libraryView.navigate', actions.navigate(null))}
        >
          {title}
        </TextLink>
        {crumbs.map((crumb, i) => (
          <span key={crumb.folder} className="flex items-center gap-1.5">
            <span aria-hidden="true" className="text-muted">
              ›
            </span>
            <TextLink
              className={CRUMB}
              {...(i === crumbs.length - 1 ? { 'aria-current': 'location' as const } : {})}
              onClick={() => logFailure('libraryView.navigate', actions.navigate(crumb.folder))}
            >
              {crumb.label}
            </TextLink>
          </span>
        ))}
      </nav>
    </div>
  )
}

/** The row's width now, kept current as the slot or the window resizes. */
function useRowWidth(rowRef: RefObject<HTMLDivElement | null>): number {
  const [width, setWidth] = useState(0)
  useLayoutEffect(() => {
    const row = rowRef.current
    if (!row) return
    const measure = () => setWidth(row.getBoundingClientRect().width)
    measure()
    // jsdom has no ResizeObserver — same handling as `FloatingLayer`; the window resize still re-measures.
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure)
    ro?.observe(row)
    window.addEventListener('resize', measure)
    return () => {
      ro?.disconnect()
      window.removeEventListener('resize', measure)
    }
  }, [rowRef])
  return width
}

interface Press {
  cancel: () => void
}

/**
 * The three panes and their two boundaries. A drag starts from the drawn widths, shows its widths at once and writes only on release
 * (`setLayout {widths}`): what is drawn — the dragged pane's new width beside the untouched pane's drawn one, which a narrow slot may
 * have shrunk below its saved one — so the next draw and a reload show what was let go; nothing when the dragged pane ends where it
 * started. The local widths give way to the saved ones when the shell's notice brings a change, when the write fails, or when the
 * drag is cancelled. The drag follows `Splitter.tsx`: primary button only, window-level listeners (a lost capture does not end it), the body
 * text-selection lock, and a cancel — nothing written — on pointercancel, window blur or a move with the button up.
 */
function Panes({
  saved,
  actions,
  paneProps,
}: {
  saved: readonly number[]
  actions: LibraryActions
  paneProps: LibraryPaneProps
}) {
  const rowRef = useRef<HTMLDivElement>(null)
  const rowWidth = useRowWidth(rowRef)
  const [dragged, setDragged] = useState<[number, number] | null>(null)
  const savedKey = saved.join(',')
  useEffect(() => setDragged(null), [savedKey])
  const latestSaved = useRef(saved)
  latestSaved.current = saved
  const press = useRef<Press | null>(null)
  useEffect(() => () => press.current?.cancel(), [])
  const [tree, detail] = dragged ?? fitPaneWidths(paneWidths(saved), rowWidth)

  const startDrag = (which: 0 | 1) => (down: ReactPointerEvent<HTMLDivElement>) => {
    if (down.button !== 0 || press.current !== null) return
    const handle = down.currentTarget
    const pointerId = down.pointerId
    const startX = down.clientX
    const start: [number, number] = [tree, detail]
    let latest = start
    let moved = false
    const owner = {}
    const widthAt = (x: number): [number, number] => {
      // Drawn below its minimum, the pane is in a slot too narrow for the three minimums: no room to give it, and a width under
      // the minimum is not one to save.
      if (start[which] < MIN_PANE_WIDTH) return start
      const delta = x - startX
      const other = start[which === 0 ? 1 : 0]
      const room = rowWidth - 2 * BOUNDARY_WIDTH - other - MIN_LIST_WIDTH
      // Down: in a slot of a fractional width (DPI scaling) a rounded-up limit would leave the list short of its minimum.
      const max = rowWidth > 0 ? Math.max(MIN_PANE_WIDTH, Math.floor(room)) : Number.POSITIVE_INFINITY
      const raw = which === 0 ? start[0] + delta : start[1] - delta
      const w = Math.round(Math.min(max, Math.max(MIN_PANE_WIDTH, raw)))
      return which === 0 ? [w, start[1]] : [start[0], w]
    }
    const end = () => {
      press.current = null
      window.removeEventListener('pointermove', onMove, true)
      window.removeEventListener('pointerup', onUp, true)
      window.removeEventListener('pointercancel', onPointerCancel, true)
      window.removeEventListener('blur', cancel)
      unlockBody(owner)
      try {
        if (handle.hasPointerCapture?.(pointerId)) handle.releasePointerCapture(pointerId)
      } catch {
        // Already released — nothing to do.
      }
    }
    function cancel() {
      end()
      setDragged(null)
    }
    function onPointerCancel(e: PointerEvent) {
      if (e.pointerId === pointerId) cancel()
    }
    function onMove(e: PointerEvent) {
      if (e.pointerId !== pointerId) return
      // A move without the primary button means the release was missed — no basis to save, so it is a cancel.
      if ((e.buttons & 1) === 0) {
        cancel()
        return
      }
      e.preventDefault()
      if (!moved) {
        if (e.clientX === startX) return
        moved = true
        lockBody(owner, 'col-resize')
      }
      latest = widthAt(e.clientX)
      setDragged(latest)
    }
    function onUp(e: PointerEvent) {
      if (e.pointerId !== pointerId) return
      end()
      if (!moved) return
      const [savedTree, savedDetail] = paneWidths(latestSaved.current)
      if (latest[which] === start[which] || (latest[0] === savedTree && latest[1] === savedDetail)) {
        setDragged(null)
        return
      }
      const write = actions.setLayout({ widths: latest })
      logFailure('libraryView.setLayout', write)
      write.catch(() => setDragged(null))
    }
    press.current = { cancel }
    try {
      handle.setPointerCapture?.(pointerId)
    } catch {
      // A capture failure is not fatal — the window-level listeners carry the drag.
    }
    window.addEventListener('pointermove', onMove, true)
    window.addEventListener('pointerup', onUp, true)
    window.addEventListener('pointercancel', onPointerCancel, true)
    // Not in the capture phase — that would also hear the blur of elements inside the window.
    window.addEventListener('blur', cancel)
  }

  return (
    <div ref={rowRef} data-library-panes="" className="flex min-h-0 flex-1">
      <section aria-label={t('library.treeRegion')} data-library-pane="tree" className="engram-scrollbar-hides min-w-0 shrink-0 overflow-auto p-2" style={{ width: tree }}>
        <LibraryTreePane {...paneProps} />
      </section>
      <Boundary label={t('library.resizeTree')} value={tree} onPointerDown={startDrag(0)} />
      {/* Not sideways: the table scrolls inside its own body (`ListTable`); a second sideways scroller here stacked two scrollbars.
          Hidden, not clip — clip beside overflow-y-auto computes to hidden (CSS Overflow 3), and nothing else here overflows sideways. */}
      <section aria-label={t('library.listRegion')} data-library-pane="list" className="engram-scrollbar-hides min-w-0 flex-1 overflow-y-auto overflow-x-hidden p-2">
        <LibraryListPane {...paneProps} />
      </section>
      <Boundary label={t('library.resizeDetail')} value={detail} onPointerDown={startDrag(1)} />
      <section aria-label={t('library.detailRegion')} data-library-pane="detail" className="engram-scrollbar-hides min-w-0 shrink-0 overflow-auto px-3 py-2" style={{ width: detail }}>
        <RightPane {...paneProps} />
      </section>
    </div>
  )
}

// PRD R11: an unmarked boundary — a thin line, and only the cursor tells it can be dragged.
function Boundary({
  label,
  value,
  onPointerDown,
}: {
  label: string
  value: number
  onPointerDown: (e: ReactPointerEvent<HTMLDivElement>) => void
}) {
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={value}
      data-library-boundary=""
      className="flex w-1 shrink-0 cursor-col-resize justify-center"
      style={{ touchAction: 'none', userSelect: 'none' }}
      onPointerDown={onPointerDown}
    >
      <div className="w-px bg-border" />
    </div>
  )
}

/**
 * The right pane's one swap point: the preset editor when the editor's lock holds a preset (ADR-0524 — it stays while the selection
 * changes) or, unlocked, when the selection is one preset (`selection_kinds` = `['preset']`, one path — the shell's rule for what
 * `libraryView.setLock` locks); else the detail pane. A reveal leaves the kinds empty, so a revealed preset shows its detail until it
 * is selected. The editor is keyed by its path: another preset mounts a fresh editor (the draft itself is the shell's — ADR-0525).
 */
function RightPane(props: LibraryPaneProps) {
  const { selection, selection_kinds: kinds, locked } = props.view
  const number = props.number
  const shown = locked ?? (selection.length === 1 && kinds.length === 1 && kinds[0] === 'preset' ? selection[0] : null)
  if (shown !== null) {
    // ADR-0520 decision 1: the editor is read-only only in a mount `library.status` says Engram does not write into.
    const mount = shown.split('/')[0]
    const writable = props.status.data?.mounts.find(m => m.name === mount)?.writable ?? true
    const lock: EditorLock = {
      locked: locked !== null,
      // Locking takes what the shell holds as shown — this pane draws the same rule.
      toggle: async () => {
        await runLibraryScreenCommand('libraryView.setLock', { number, locked: locked === null })
      },
      release: async path => {
        await runLibraryScreenCommand('libraryView.setLock', { number, locked: false, path })
      },
    }
    return (
      <EditorPlace key={shown}>
        <PresetEditor target={{ kind: 'preset', path: shown }} readOnly={!writable} lock={lock} />
      </EditorPlace>
    )
  }
  return <LibraryDetailPane {...props} />
}

/** Around the editor of one preset: it goes when another one is shown, also the same one under a new name. */
function EditorPlace({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null)
  useFocusToList(ref)
  return (
    <div ref={ref} className="contents">
      {children}
    </div>
  )
}
