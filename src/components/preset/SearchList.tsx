// One search list over the library (PRD R59 — one shared part, per-use options): a search field over what `library.list` answers
//   for the kinds asked — every mount and subfolder searched — each row = kind icon · name · its one-line description, dimmed
//   "No description" when it has none (R25 · R52). The add popover uses it with check marks (several picks), its relink mode and
//   the Settings picker "Preset attached to new agents" with one pick. It draws and reports picks; what a pick does is the caller's, and Esc
//   is the popup's around it (`usePopup`).
// It reads through `useLibraryList`, so it renders under `LibraryQueryProvider`. The daemon refuses a blank search term, so an
//   empty field searches nothing and shows a hint (no full list). While a typed term waits out the pause before its search, the
//   rows of the last term stay drawn but dimmed, and neither a click nor Enter picks them.

import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { useVirtualizer } from '@tanstack/react-virtual'
import { Check } from 'lucide-react'

import type { LibraryKind, LibraryListOk } from '../../api/busTypes'
import { useRowHeight } from '../../device/pointer'
import { t } from '../../i18n'
import { reasonCode } from '../../lib/refusalCode'
import { kindIcon } from '../../slots/library/kindIcon'
import { useLibraryList } from '../../slots/library/libraryQueries'
import type { Trigger } from '../../slots/libraryTriggers'
import { DIMMED } from '../ui/dimmed'
import { SearchField } from '../ui/Field'
import { failureText } from './presetWords'

export type SearchRow = LibraryListOk['rows'][number]

/** The pause in typing after which the term is searched — one read per settled term, not per key. */
export const SEARCH_DELAY_MS = 200
export const SEARCH_ROW_HEIGHT = 28
/** Rows shown before the list scrolls (about 8 — PRD R44). */
export const SEARCH_VISIBLE_ROWS = 8

export interface SearchListProps {
  kinds: readonly LibraryKind[]
  /** The field's label and placeholder ("Search skills" …). */
  label: string
  /** The term the field starts with (relink: the old name). */
  initialQuery?: string
  /** Why a row cannot be picked — drawn dimmed with the reason; `null` = it can. */
  blockedBy?: (row: SearchRow) => string | null
  /** Check mode (several picks): the rows drawn checked. Absent = one pick, no check marks. */
  checked?: ReadonlySet<string>
  /** Rows left out of the results. */
  hide?: (row: SearchRow) => boolean
  /** At most this many result rows are drawn. */
  cap?: number
  /** Searches the term again; absent = the screen around it does (`useLibraryTriggers`). One that stays the same between renders. */
  rereadOn?: Trigger
  onPick: (row: SearchRow) => void
}

export default function SearchList({ kinds, label, initialQuery = '', blockedBy, checked, hide, cap, rereadOn, onPick }: SearchListProps) {
  const [text, setText] = useState(initialQuery)
  const [term, setTerm] = useState(initialQuery.trim())
  useEffect(() => {
    const id = setTimeout(() => setTerm(text.trim()), SEARCH_DELAY_MS)
    return () => clearTimeout(id)
  }, [text])
  // The daemon refuses a blank term: no read until there is one.
  const list = useLibraryList(null, term === '' ? null : term, kinds, term !== '')
  const reread = useRef(list.reread)
  reread.current = list.reread
  useEffect(() => rereadOn?.(() => reread.current()), [rereadOn])
  const pending = text.trim() !== term
  const searched = term !== '' && list.data !== undefined && !list.isPlaceholderData
  let rows: SearchRow[] = searched ? list.data!.rows.filter(row => !hide?.(row)) : []
  if (cap !== undefined) rows = rows.slice(0, cap)

  const [active, setActive] = useState(0)
  useEffect(() => setActive(0), [term])
  const scrollRef = useRef<HTMLDivElement>(null)
  const rowHeight = useRowHeight(SEARCH_ROW_HEIGHT)
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 4,
  })
  useEffect(() => virtualizer.measure(), [rowHeight, virtualizer])
  useEffect(() => {
    if (rows.length > 0) virtualizer.scrollToIndex(Math.min(active, rows.length - 1), { align: 'auto' })
  }, [active, rows.length, virtualizer])

  const pick = (row: SearchRow) => {
    if (!pending && blockedBy?.(row) == null) onPick(row)
  }
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      if (rows.length > 0) setActive(a => Math.max(0, Math.min(rows.length - 1, a + (e.key === 'ArrowDown' ? 1 : -1))))
    } else if (e.key === 'Enter') {
      e.preventDefault()
      if (rows[active]) pick(rows[active])
    }
  }

  let line: string | null = null
  if (term === '') line = t('presetEditorC.typeToSearch')
  // Without a code it is the shell's English: the connection band says what is wrong.
  else if (list.error) line = reasonCode(list.error) === null ? t('presetEditorC.searchNotDone') : t('presetEditorC.searchFailed', { why: failureText(list.error) })
  else if (!searched) line = t('presetEditorC.searching')
  else if (rows.length === 0) line = t('presetEditorC.noResults', { query: term })

  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <SearchField
        small
        // The person opened the list to search: the cursor starts in the field (R25). In a FloatingLayer the box is still hidden when
        // autoFocus runs, so the layer focuses the marked field once it is shown; autoFocus covers a field mounted into a shown box.
        autoFocus
        data-autofocus=""
        label={label}
        value={text}
        onChange={setText}
        onKeyDown={onKeyDown}
      />
      {line !== null ? (
        <p role="status" className="px-2 py-1 text-muted">
          {line}
        </p>
      ) : (
        <div
          ref={scrollRef}
          role="listbox"
          aria-label={label}
          aria-multiselectable={checked ? true : undefined}
          aria-busy={pending ? true : undefined}
          className="overflow-auto"
          style={{ maxHeight: SEARCH_VISIBLE_ROWS * rowHeight, ...(pending ? DIMMED : {}) }}
        >
          <div style={{ height: virtualizer.getTotalSize(), position: 'relative' }}>
            {virtualizer.getVirtualItems().map(v => {
              const row = rows[v.index]
              const blocked = blockedBy?.(row) ?? null
              const Icon = kindIcon(row.kind ?? undefined)
              const isChecked = checked?.has(row.path)
              return (
                <div
                  key={row.path}
                  role="option"
                  aria-selected={checked ? isChecked : v.index === active}
                  aria-disabled={blocked !== null || pending ? true : undefined}
                  data-search-path={row.path}
                  title={blocked ?? row.path}
                  className={`flex min-w-0 cursor-default items-center gap-1.5 rounded-[var(--radius-control)] px-2 hover:bg-[var(--row-hover-bg)]${v.index === active ? ' row-selected' : ''}`}
                  style={{
                    position: 'absolute',
                    top: v.start,
                    left: 0,
                    right: 0,
                    height: rowHeight,
                    ...(blocked !== null ? DIMMED : {}),
                  }}
                  onMouseEnter={() => setActive(v.index)}
                  // A press keeps the focus in the field, so typing and ↑ / ↓ go on after a pick.
                  onMouseDown={e => e.preventDefault()}
                  onClick={() => pick(row)}
                >
                  {checked ? (
                    <span className="inline-flex w-3 shrink-0" aria-hidden="true">
                      {isChecked ? <Check size={12} /> : null}
                    </span>
                  ) : null}
                  <Icon size={16} aria-hidden="true" className="shrink-0" />
                  <span className="shrink-0 truncate" style={{ maxWidth: '50%' }}>
                    {row.name}
                  </span>
                  <span className="min-w-0 flex-1 truncate text-muted" style={row.description || blocked !== null ? undefined : DIMMED}>
                    {row.description || t('presetEditorC.noDescription')}
                  </span>
                  {blocked !== null ? <span className="shrink-0 text-muted">{blocked}</span> : null}
                </div>
              )
            })}
          </div>
        </div>
      )}
    </div>
  )
}
