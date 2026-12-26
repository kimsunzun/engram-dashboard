// The list's table: a header with the sortable columns (kind · name, location while searching — references never sorts, PRD R12)
//   over the rows, drawn through a virtual window (@tanstack/react-virtual) so a long search answer stays light.
//   It only draws and reports gestures; the pane owns what they do.

import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent } from 'react'
import { useVirtualizer } from '@tanstack/react-virtual'
import { TriangleAlert } from 'lucide-react'

import { t } from '../../../i18n'
import { kindIcon } from '../kindIcon'
import type { LibrarySortColumn } from '../libraryActions'
import { mountStateCue } from '../mountState'
import { matchParts, parentFolder, type ListItem } from './listRows'

const ROW_HEIGHT = 22
/** Fixed, so the rows can start right under the sticky header (the virtual list's `paddingStart`). */
const HEADER_HEIGHT = ROW_HEIGHT
const KIND_COLUMN_WIDTH = 96
const REFERENCES_COLUMN_WIDTH = 84
/** The name column's room in the narrowest table — room for the icon and a short name; a search's location column shares it. */
const NAME_MIN_WIDTH = 120
/** The table's narrowest width: a narrower list keeps its columns whole and scrolls sideways, header and rows together (Explorer's details view). */
const TABLE_MIN_WIDTH = KIND_COLUMN_WIDTH + NAME_MIN_WIDTH + REFERENCES_COLUMN_WIDTH
const COLUMNS = `${KIND_COLUMN_WIDTH}px minmax(0, 1fr) ${REFERENCES_COLUMN_WIDTH}px`
const SEARCH_COLUMNS = `${KIND_COLUMN_WIDTH}px minmax(0, 1fr) ${REFERENCES_COLUMN_WIDTH}px minmax(0, 1fr)`

export interface ListTableProps {
  items: readonly ListItem[]
  /** A search answer: the location column shows and `query` is highlighted in the names. */
  query: string | null
  sortColumn: LibrarySortColumn | null
  sortDescending: boolean
  onSort(column: LibrarySortColumn): void
  selection: ReadonlySet<string>
  /** The one focused row — kept in view (a key moved it, or an item was just made off-screen). */
  focused: string | null
  /** The item whose name is being edited right after New — its row shows a name field, starting from `draft`, with `error` beside it. */
  editing: { path: string; draft: string; error: string | null } | null
  /** `name` null = Esc; `byEnter` false = Esc, or the focus left the field. */
  onEditDone(path: string, name: string | null, byEnter: boolean): void
  /** Each change typed in the name field — kept by the pane, so a field the virtual window draws again starts from it. */
  onEditDraft(path: string, draft: string): void
  onRowClick(item: ListItem, e: ReactMouseEvent): void
  onRowDoubleClick(item: ListItem): void
  onRowContextMenu(item: ListItem, e: ReactMouseEvent): void
  onBackgroundClick(): void
  onBackgroundContextMenu(e: ReactMouseEvent): void
  /** A key pressed while the list holds the focus — also the keys of a name field inside it. */
  onKeyDown(e: ReactKeyboardEvent): void
  onLocation(folder: string | null): void
  /** One line in place of the rows (empty folder, no results); `null` = draw the rows. */
  emptyLine: string | null
  /** Whether the item at a path holds an unsaved preset draft — ● after its name (SD9); absent = none does. */
  unsaved?: (path: string) => boolean
}

function kindLabel(item: ListItem): string {
  switch (item.kind) {
    case 'Folder':
      return t('libraryList.kindFolder')
    case 'Instruction':
      return t('libraryList.kindInstruction')
    case 'Skill':
      return t('libraryList.kindSkill')
    case 'SkillFile':
      return t('libraryList.kindSkillFile')
    case 'Hook':
      return t('libraryList.kindHook')
    case 'HookFile':
      return t('libraryList.kindHookFile')
    case 'Settings':
      return t('libraryList.kindSettings')
    case 'Preset':
      return t('libraryList.kindPreset')
    case null:
      return t('libraryList.kindUnknown')
  }
}

export default function ListTable(props: ListTableProps) {
  const { items, query, emptyLine } = props
  const scrollRef = useRef<HTMLDivElement>(null)
  const virtualizer = useVirtualizer({
    count: emptyLine === null ? items.length : 0,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 8,
    paddingStart: HEADER_HEIGHT,
    // A row scrolled to at the top lands under the sticky header, not behind it.
    scrollPaddingStart: HEADER_HEIGHT,
  })
  const focusedIndex = props.focused === null ? -1 : items.findIndex(item => item.path === props.focused)
  useEffect(() => {
    if (focusedIndex >= 0) virtualizer.scrollToIndex(focusedIndex, { align: 'auto' })
  }, [focusedIndex, virtualizer])
  const columns = query === null ? COLUMNS : SEARCH_COLUMNS
  return (
    <div role="grid" aria-label={t('libraryList.items')} aria-rowcount={items.length + 1} className="flex min-h-0 flex-1 flex-col">
      <div
        ref={scrollRef}
        role="rowgroup"
        tabIndex={0}
        data-library-list-body=""
        className="library-list-body min-h-0 flex-1 overflow-auto outline-none"
        onClick={e => {
          if (e.target === e.currentTarget || (e.target as HTMLElement).dataset.libraryListBackground !== undefined) props.onBackgroundClick()
        }}
        onContextMenu={e => {
          // The header keeps the slot's menu, as before it moved into the scroll box.
          if ((e.target as Element).closest('[data-library-list-header]')) return
          e.preventDefault()
          // The slot's own menu (`LayoutLeaf`) listens above — this menu replaces it here.
          e.stopPropagation()
          props.onBackgroundContextMenu(e)
        }}
        onKeyDown={props.onKeyDown}
      >
        {/* One scroll box for header and rows: they scroll sideways together and stay aligned. */}
        <div
          data-library-list-background=""
          style={{ position: 'relative', minWidth: TABLE_MIN_WIDTH, height: emptyLine === null ? virtualizer.getTotalSize() : undefined }}
        >
          <Header {...props} columns={columns} />
          {emptyLine !== null ? (
            <p data-library-list-background="" className="m-2 text-muted">
              {emptyLine}
            </p>
          ) : (
            virtualizer.getVirtualItems().map(v => <Row key={items[v.index].path} {...props} item={items[v.index]} top={v.start} columns={columns} />)
          )}
        </div>
      </div>
    </div>
  )
}

function Header({
  query,
  sortColumn,
  sortDescending,
  onSort,
  columns,
}: ListTableProps & { columns: string }) {
  const sortable = (column: LibrarySortColumn, label: string) => {
    const on = sortColumn === column
    return (
      <div role="columnheader" aria-sort={on ? (sortDescending ? 'descending' : 'ascending') : 'none'} className="min-w-0">
        <button type="button" className="w-full truncate rounded px-1 text-left hover:bg-[var(--row-hover-bg)]" onClick={() => onSort(column)}>
          {label}
          {on && <span aria-hidden="true">{sortDescending ? ' ▼' : ' ▲'}</span>}
        </button>
      </div>
    )
  }
  return (
    <div
      role="row"
      data-library-list-header=""
      className="sticky top-0 z-[1] grid items-center text-muted"
      style={{ gridTemplateColumns: columns, height: HEADER_HEIGHT, background: 'var(--bg)', borderBottom: '1px solid var(--border)' }}
    >
      {sortable('kind', t('libraryList.columnKind'))}
      {sortable('name', t('libraryList.columnName'))}
      <div role="columnheader" className="truncate px-1 text-right">
        {t('libraryList.columnReferences')}
      </div>
      {query !== null && sortable('location', t('libraryList.columnLocation'))}
    </div>
  )
}

function Row(props: ListTableProps & { item: ListItem; top: number; columns: string }) {
  const { item, top, columns, query, selection, focused, editing } = props
  const Icon = kindIcon(item.kind)
  const mount = mountStateCue(item.mountState, item.mountWhy)
  const location = parentFolder(item.path)
  return (
    <div
      role="row"
      aria-selected={selection.has(item.path)}
      data-library-list-row={item.path}
      {...(focused === item.path ? { 'data-focused': '' } : {})}
      className="library-list-row grid cursor-default items-center"
      style={{ position: 'absolute', top, left: 0, right: 0, height: ROW_HEIGHT, gridTemplateColumns: columns }}
      onClick={e => props.onRowClick(item, e)}
      onDoubleClick={() => props.onRowDoubleClick(item)}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation()
        props.onRowContextMenu(item, e)
      }}
    >
      <div role="gridcell" className="truncate px-1 text-muted">
        {kindLabel(item)}
      </div>
      <div role="gridcell" className="flex min-w-0 items-center gap-1 px-1">
        <Icon size={14} aria-hidden="true" className="shrink-0" />
        {editing?.path === item.path ? (
          <NameField item={item} draft={editing.draft} error={editing.error} onDraft={draft => props.onEditDraft(item.path, draft)}
            onDone={(name, byEnter) => props.onEditDone(item.path, name, byEnter)}
          />
        ) : (
          // whitespace-pre keeps a name's own spaces; cut with an ellipsis, the whole name stays in the tooltip.
          // ADR-0515: an edited built-in file shows its name in the edited cue, the tooltip saying so.
          <span
            className="min-w-0 overflow-hidden text-ellipsis whitespace-pre"
            title={item.defaultState === 'edited' ? `${item.name} — ${t('libraryList.editedDefault')}` : item.name}
            data-edited-default={item.defaultState === 'edited' ? '' : undefined}
            style={item.defaultState === 'edited' ? { color: 'var(--cue-edited)', textDecoration: 'var(--cue-edited-decoration)' } : undefined}
          >
            <Highlighted text={item.name} query={query} />
          </span>
        )}
        {props.unsaved?.(item.path) && (
          <span data-library-list-unsaved="" className="shrink-0" aria-label={t('presetEditor.unsaved')} title={t('presetEditor.unsaved')} style={{ color: 'var(--cue-unsaved)' }}>
            ●
          </span>
        )}
        {/* A cue takes the room the name leaves (zero basis), never less than its icon; its text is cut before the name. */}
        {mount && (
          <span className="flex min-w-3 flex-1 items-center gap-0.5 overflow-hidden" style={{ color: 'var(--cue-warning)' }} title={mount.tooltip ? `${mount.label} — ${mount.tooltip}` : mount.label}>
            <TriangleAlert size={12} aria-hidden="true" className="shrink-0" />
            <span className="min-w-0 truncate">{mount.label}</span>
          </span>
        )}
        {item.problem && (
          <span
            className="flex min-w-3 flex-1 items-center gap-0.5 overflow-hidden"
            style={{ color: 'var(--cue-blocking)' }}
            title={t('libraryList.problem', { code: item.problem.code })}
          >
            <TriangleAlert size={12} aria-hidden="true" className="shrink-0" />
            <span className="min-w-0 truncate">{t('libraryList.problem', { code: item.problem.code })}</span>
          </span>
        )}
        {item.kind !== 'Folder' && !item.problem && (
          // Zero basis: the description takes only the room the name leaves, so it gives way before the name is cut.
          <span className={`min-w-0 flex-1 truncate ${item.description ? 'text-muted' : 'library-list-dimmed text-muted'}`}>
            {item.description ? <Highlighted text={item.description} query={query} /> : t('libraryList.noDescription')}
          </span>
        )}
      </div>
      <div role="gridcell" className="px-1 text-right">
        {item.references ?? ''}
      </div>
      {query !== null && (
        <div role="gridcell" className="min-w-0 px-1">
          <button
            type="button"
            className="max-w-full truncate rounded px-1 text-left hover:underline"
            onClick={e => {
              e.stopPropagation()
              props.onLocation(location)
            }}
          >
            {location ?? t('libraryList.top')}
          </button>
        </div>
      )}
    </div>
  )
}

/** `text` with a search's matches marked — names and descriptions both, as `library.list {query}` searches both. */
function Highlighted({ text, query }: { text: string; query: string | null }) {
  if (query === null) return <>{text}</>
  return (
    <>
      {matchParts(text, query).map((part, i) =>
        part.hit ? (
          <mark key={i} className="library-list-hit">
            {part.text}
          </mark>
        ) : (
          <span key={i}>{part.text}</span>
        ),
      )}
    </>
  )
}

/**
 * The name field of an item made just now (PRD R17): the name without its extension starts selected; Enter or leaving the field
 * keeps what is typed, Esc keeps the default name. It reports once.
 */
function NameField({
  item,
  draft,
  error,
  onDraft,
  onDone,
}: {
  item: ListItem
  draft: string
  error: string | null
  onDraft(draft: string): void
  onDone(name: string | null, byEnter: boolean): void
}) {
  // The text as the field opened — a re-fetch while typing brings a new item object and must not select again.
  const [initial] = useState(() => ({
    name: draft,
    stemEnd: item.kind === 'Folder' || item.folderish || draft.lastIndexOf('.') <= 0 ? draft.length : draft.lastIndexOf('.'),
  }))
  const ref = useRef<HTMLInputElement>(null)
  const reported = useRef(false)
  const report = (name: string | null, byEnter: boolean) => {
    if (reported.current) return
    reported.current = true
    onDone(name, byEnter)
  }
  useEffect(() => {
    const input = ref.current
    if (!input) return
    // Drawn again by the virtual window after a scroll, it takes the focus back only from nowhere (<body>) or from the list —
    //   never from a control the focus has moved to meanwhile.
    const active = document.activeElement
    const list = input.closest('[data-library-list-body]')
    if (active !== null && active !== document.body && !list?.contains(active)) return
    input.focus()
    input.setSelectionRange(0, initial.stemEnd)
  }, [initial])
  return (
    <>
      <input
        ref={ref}
        data-library-name-field=""
        aria-label={t('libraryList.nameField')}
        aria-invalid={error !== null}
        title={error ?? undefined}
        defaultValue={initial.name}
        className="row-own-fill min-w-0 flex-1 rounded px-1"
        style={{ background: 'var(--bg)', color: 'var(--text)', border: `1px solid ${error === null ? 'var(--border)' : 'var(--cue-blocking)'}` }}
        onChange={e => onDraft(e.currentTarget.value)}
        onClick={e => e.stopPropagation()}
        onDoubleClick={e => e.stopPropagation()}
        onKeyDown={e => {
          if (e.key === 'Enter') report(e.currentTarget.value, true)
          else if (e.key === 'Escape') report(null, false)
        }}
        onBlur={e => report(e.currentTarget.value, false)}
      />
      {error !== null && (
        <span role="alert" className="min-w-0 shrink truncate" style={{ color: 'var(--cue-blocking)' }} title={error}>
          {error}
        </span>
      )}
    </>
  )
}
