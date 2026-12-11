// The library screen for one number (1–4): a top line (← → and the pressable path) over three panes — tree · list · detail — with
//   draggable boundaries whose sizes are part of the number's view state (`widths`, below). The shell owns that state: every
//   gesture here is a `libraryView.*` write (`libraryActions`, the LLM's bus commands) and the drawing follows the shell's notice
//   (`libraryViewStore`). The panes are their own folders and meet this frame only through `LibraryPaneProps`.
// It reports focus for find-and-focus (`focusReport.ts`) and wires the library re-fetch triggers once (`useLibraryTriggers`).
// ADR-0428

import { useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from 'react'
import { ArrowLeft, ArrowRight } from 'lucide-react'

import { t } from '../../i18n'
import { useViewStore } from '../../store/viewStore'
import { reportSlotFocus } from '../focusReport'
import LibraryDetailPane from './detail/LibraryDetailPane'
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

/** The saved widths, each entry falling back to its default when absent or unusable. */
export function paneWidths(saved: readonly number[]): [number, number] {
  const pick = (i: 0 | 1) => {
    const w = saved[i]
    return typeof w === 'number' && Number.isFinite(w) && w >= MIN_PANE_WIDTH ? w : DEFAULT_PANE_WIDTHS[i]
  }
  return [pick(0), pick(1)]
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
        data-library-slot={number}
        data-focus-report={slotId}
        role="region"
        aria-label={title}
        // Focusable, so a press on empty space gives the slot the focus the report follows.
        tabIndex={-1}
        onPointerDownCapture={report}
        onFocusCapture={report}
        className="flex size-full flex-col"
        style={{ fontFamily: 'var(--font-ui)', fontSize: '12px', color: 'var(--text)' }}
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
    return readError ? <p className="m-2 text-muted">{t('library.viewReadFailed', { err: readError })}</p> : null
  }
  const paneProps: LibraryPaneProps = { number, view: view.state, status, actions }
  return (
    <>
      <TopBar title={title} view={view} actions={actions} />
      <Panes saved={view.state.widths} actions={actions} paneProps={paneProps} />
    </>
  )
}

const BUTTON_CLASS = 'rounded px-1 disabled:opacity-40 enabled:hover:bg-[var(--row-hover-bg)]'

function TopBar({ title, view, actions }: { title: string; view: LibraryView; actions: LibraryActions }) {
  const crumbs = pathCrumbs(view.state.folder)
  return (
    <div className="flex shrink-0 items-center gap-1 px-1 py-0.5" style={{ borderBottom: '1px solid var(--border)' }}>
      <button
        type="button"
        className={BUTTON_CLASS}
        aria-label={t('library.back')}
        title={t('library.back')}
        disabled={!view.canBack}
        onClick={() => logFailure('libraryView.back', actions.back())}
      >
        <ArrowLeft size={14} aria-hidden="true" />
      </button>
      <button
        type="button"
        className={BUTTON_CLASS}
        aria-label={t('library.forward')}
        title={t('library.forward')}
        disabled={!view.canForward}
        onClick={() => logFailure('libraryView.forward', actions.forward())}
      >
        <ArrowRight size={14} aria-hidden="true" />
      </button>
      <nav aria-label={t('library.location')} className="flex min-w-0 items-center gap-0.5 overflow-hidden whitespace-nowrap">
        <button
          type="button"
          className={BUTTON_CLASS}
          {...(crumbs.length === 0 ? { 'aria-current': 'location' as const } : {})}
          onClick={() => logFailure('libraryView.navigate', actions.navigate(null))}
        >
          {title}
        </button>
        {crumbs.map((crumb, i) => (
          <span key={crumb.folder} className="flex items-center gap-0.5">
            <span aria-hidden="true" className="text-muted">
              ›
            </span>
            <button
              type="button"
              className={BUTTON_CLASS}
              {...(i === crumbs.length - 1 ? { 'aria-current': 'location' as const } : {})}
              onClick={() => logFailure('libraryView.navigate', actions.navigate(crumb.folder))}
            >
              {crumb.label}
            </button>
          </span>
        ))}
      </nav>
    </div>
  )
}

/**
 * The three panes and their two boundaries. A drag shows its widths at once and writes them on release (`setLayout {widths}`); the
 * local widths give way to the saved ones when the shell's notice brings a change (or the write fails).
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
  const [dragged, setDragged] = useState<[number, number] | null>(null)
  const savedKey = saved.join(',')
  useEffect(() => setDragged(null), [savedKey])
  const [tree, detail] = dragged ?? paneWidths(saved)

  const startDrag = (which: 0 | 1) => (down: ReactPointerEvent<HTMLDivElement>) => {
    const handle = down.currentTarget
    const startX = down.clientX
    const start: [number, number] = [tree, detail]
    const rowWidth = rowRef.current?.getBoundingClientRect().width ?? 0
    let latest = start
    handle.setPointerCapture?.(down.pointerId)
    const widthAt = (x: number): [number, number] => {
      const delta = x - startX
      const other = start[which === 0 ? 1 : 0]
      const max = rowWidth > 0 ? Math.max(MIN_PANE_WIDTH, rowWidth - other - MIN_LIST_WIDTH) : Number.POSITIVE_INFINITY
      const raw = which === 0 ? start[0] + delta : start[1] - delta
      const w = Math.round(Math.min(max, Math.max(MIN_PANE_WIDTH, raw)))
      return which === 0 ? [w, start[1]] : [start[0], w]
    }
    const onMove = (move: PointerEvent) => {
      latest = widthAt(move.clientX)
      setDragged(latest)
    }
    const onUp = () => {
      handle.removeEventListener('pointermove', onMove)
      handle.removeEventListener('pointerup', onUp)
      handle.removeEventListener('pointercancel', onUp)
      if (latest === start) return
      const write = actions.setLayout({ widths: [...latest] })
      logFailure('libraryView.setLayout', write)
      write.catch(() => setDragged(null))
    }
    handle.addEventListener('pointermove', onMove)
    handle.addEventListener('pointerup', onUp)
    handle.addEventListener('pointercancel', onUp)
  }

  return (
    <div ref={rowRef} className="flex min-h-0 flex-1">
      <section aria-label={t('library.treeRegion')} data-library-pane="tree" className="min-w-0 shrink-0 overflow-auto p-2" style={{ width: tree }}>
        <LibraryTreePane {...paneProps} />
      </section>
      <Boundary label={t('library.resizeTree')} value={tree} onPointerDown={startDrag(0)} />
      <section aria-label={t('library.listRegion')} data-library-pane="list" className="min-w-0 flex-1 overflow-auto p-2">
        <LibraryListPane {...paneProps} />
      </section>
      <Boundary label={t('library.resizeDetail')} value={detail} onPointerDown={startDrag(1)} />
      <section aria-label={t('library.detailRegion')} data-library-pane="detail" className="min-w-0 shrink-0 overflow-auto p-2" style={{ width: detail }}>
        <RightPane {...paneProps} />
      </section>
    </div>
  )
}

// PRD R11: an unmarked boundary — only the cursor tells it can be dragged.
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
      className="w-1 shrink-0 cursor-col-resize"
      style={{ background: 'var(--border)', touchAction: 'none' }}
      onPointerDown={onPointerDown}
    />
  )
}

/**
 * The right pane's one swap point: step 13 ③ renders its preset editor here when the selection is one preset
 * (`selection_kinds` = `['preset']`, one path); until then the detail pane shows every selection.
 */
function RightPane(props: LibraryPaneProps) {
  return <LibraryDetailPane {...props} />
}
