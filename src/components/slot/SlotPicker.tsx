// The picker that fills a slot (command-palette style): a search box and a list, one choice — the shared part of the agent monitoring picker
//   (`AgentMonitoringPicker.tsx`) and the picker of open terminals (`OpenTerminalsPicker.tsx`), which give the rows and carry the choice out.
// ★Target = the right-clicked slot (explicit)★: the (viewId, slotId) in the store (`slotPickerStore.ts`), independent of focus (focus-steal blocked at the source); opening does not touch focused_slot_id (ADR-0067 focus invariant).
// ★Single mount per window★: WindowLayout mounts one of each and it renders nothing when target is null. ★Style = variables only★ (same discipline as AgentList — e-ink contrast, zero color literals).
// ADR-0531: ★a modal through the shared `Modal`★ — Tab trap, the rest of the window blocked, the keymap paused — so its keys (arrows,
//   Enter, Esc) stay its own and are no keymap rows; it carries no overlay marker. ★Focus return★: after Esc or a press outside the box
//   (the title row too — ADR-0540), or a choice that was given up (`onChoose`), focus goes back to the element the store recorded when the picker opened (else into the target slot's
//   frame); after a choice it goes into the filled slot, which the host asks for through `slotFocusRequestStore.ts` (ADR-0577).

import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'

import { SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { cn } from '../../lib/utils'
import type { createSlotPickerStore, SlotPickerTarget } from '../../store/slotPickerStore'
import { SearchField } from '../ui/Field'
import { Modal } from '../ui/Modal'
import { returnFocus } from '../ui/returnFocus'
import { ScrollArea } from '../ui/scroll-area'

export interface SlotPickerRow {
  id: string
  name: string
  /** Muted, behind the name; cut where the room ends. */
  detail: string
  /** Muted, at the right end, whole. */
  aside?: string
  /** The row's tooltip. */
  tip: string
}

interface SlotPickerProps {
  store: ReturnType<typeof createSlotPickerStore>
  testId: string
  /** Names the DOM markers: `data-<marker>-picker`, `-picker-search`, `-picker-empty` and `data-<marker>-candidate` with the row's id. */
  marker: string
  /** The dialog's name, read and not drawn: a picker opens with its field and list alone (ui-rules R28, ADR-0546). */
  label: string
  searchLabel: string
  /** The rows the search leaves. */
  rowsFor: (query: string) => SlotPickerRow[]
  /** What stands in the list when it is empty. */
  empty: ReactNode
  /** Carries the choice out. The picker closes at once; `false` = it was given up after all, and the focus goes back as after Esc. It reports its own failure. */
  onChoose: (id: string, target: SlotPickerTarget) => Promise<boolean>
}

/** The frame of slot `slotId` in tab `viewId` (`LayoutLeaf.tsx`, under the tab canvas's `[data-view-id]` in `WindowLayout.tsx`). */
export function targetFrame({ viewId, slotId }: SlotPickerTarget): Element | null {
  for (const frame of document.querySelectorAll<HTMLElement>(SLOT_FRAME_SELECTOR)) {
    if (frame.dataset.slotId === slotId && frame.closest('[data-view-id]')?.getAttribute('data-view-id') === viewId) return frame
  }
  return null
}

export default function SlotPicker({ store, testId, marker, label, searchLabel, rowsFor, empty, onChoose }: SlotPickerProps) {
  const target = store(s => s.target)
  const opener = store(s => s.opener)
  const close = store(s => s.close)

  const [query, setQuery] = useState('')
  // Keyboard-selection highlight (Enter to choose) — a list index. Reset to 0 when the query changes.
  const [activeIndex, setActiveIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const labelId = useId()
  // ADR-0531: set by a dismissal (Esc, a press outside the box) or a choice given up only.
  const returnTo = useRef<{ opener: Element | null; target: SlotPickerTarget } | null>(null)

  // Counts the choices given up — the picker is closed by then, so `target` alone would not run the focus return.
  const [givenUp, setGivenUp] = useState(0)

  const rows = rowsFor(query)

  /** Brings a row into view: the keys can select one the list does not show, the pointer cannot. */
  const reveal = (index: number) => {
    listRef.current?.querySelectorAll(`[data-${marker}-candidate]`)[index]?.scrollIntoView?.({ block: 'nearest' })
  }

  useEffect(() => {
    setActiveIndex(0)
    reveal(0)
  }, [query])

  // ADR-0531: a passive effect after the close — the `Modal` has unmounted by now and `modalStack.ts`'s layout cleanup has lifted the
  //   window's inert, which would otherwise refuse the focus.
  useEffect(() => {
    if (target || returnTo.current === null) return
    const shown = returnTo.current
    returnTo.current = null
    returnFocus(shown.opener, targetFrame(shown.target))
  }, [target, givenUp])

  if (!target) return null

  const dismiss = () => {
    returnTo.current = { opener, target }
    close()
  }

  const choose = (id: string) => {
    void onChoose(id, target).then(carriedOut => {
      if (carriedOut) return
      returnTo.current = { opener, target }
      setGivenUp(n => n + 1)
    })
    close()
  }

  const moveTo = (index: number) => {
    setActiveIndex(index)
    reveal(index)
  }

  const onInputKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      moveTo(Math.min(activeIndex + 1, Math.max(0, rows.length - 1)))
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      moveTo(Math.max(activeIndex - 1, 0))
    } else if (e.key === 'Enter') {
      e.preventDefault()
      const chosen = rows[activeIndex]
      if (chosen) choose(chosen.id)
    }
    // Esc is the Modal's (`onEscape`).
  }

  return (
    <Modal
      testId={testId}
      labelledBy={labelId}
      maxWidth={480}
      fill
      padding={12}
      onEscape={dismiss}
      onBack={dismiss}
      lightDismiss={dismiss}
      initialFocus={inputRef}
      // When a modal stacked over the picker closes, put the focus back on the search input — a stacked modal whose host returns no
      //   focus would otherwise leave it on the body.
      onTopAgain={() => inputRef.current?.focus()}
    >
      <div
        {...{ [`data-${marker}-picker`]: '1' }}
        style={{ maxHeight: '60vh', display: 'flex', flexDirection: 'column', fontSize: '13px' }}
      >
        <div id={labelId} className="sr-only">
          {label}
        </div>

        {/* Search box — takes the focus when the picker opens (`initialFocus`) */}
        <SearchField
          ref={inputRef}
          {...{ [`data-${marker}-picker-search`]: '1' }}
          label={searchLabel}
          value={query}
          onChange={setQuery}
          onKeyDown={onInputKeyDown}
        />

        {/* Flat list scrolled through the shared ScrollArea seam (ADR-0053).
            ★`flex flex-col` is what makes it scroll★: the box has a max-height only, so the viewport's own `h-full` is no height here and it
            grows to its content; as a flex item it shrinks to the list's place. */}
        <ScrollArea ref={listRef} barInView className="flex flex-col" style={{ flex: 1, minHeight: 0, marginTop: '4px' }}>
          {/* ADR-0602: as wide as the list, or Radix's `display: table` wrapper grows to the longest path and its end lies under the bar. */}
          <div className="contain-inline-size">
            {rows.length === 0 ? (
              <div
                {...{ [`data-${marker}-picker-empty`]: '1' }}
                style={{ padding: '12px', color: 'var(--text-muted)', fontSize: '12px' }}
              >
                {empty}
              </div>
            ) : (
              rows.map((row, i) => (
                <div
                  key={row.id}
                  {...{ [`data-${marker}-candidate`]: row.id }}
                  data-slot-picker-row=""
                  className={cn('mt-1 flex cursor-pointer items-baseline justify-between gap-4 rounded-[var(--radius-control)] px-2.5 py-2', i === activeIndex && 'row-selected')}
                  onClick={() => choose(row.id)}
                  // Not mouseenter: a browser sends that also when the keys scroll the list under a still pointer.
                  onMouseMove={() => setActiveIndex(i)}
                  title={row.tip}
                >
                  <div className="max-w-[60%] flex-none truncate font-semibold">{row.name}</div>
                  <div className="min-w-0 truncate text-muted">{row.detail}</div>
                  {row.aside !== undefined && <div className="ml-auto flex-none text-muted">{row.aside}</div>}
                </div>
              ))
            )}
          </div>
        </ScrollArea>
      </div>
    </Modal>
  )
}
