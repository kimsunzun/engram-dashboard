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
const COLUMNS = '96px minmax(0, 1fr) 84px'
const SEARCH_COLUMNS = '96px minmax(0, 1fr) 84px minmax(0, 1fr)'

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
  onEditDone(path: string, name: string | null): void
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
  })
  const focusedIndex = props.focused === null ? -1 : items.findIndex(item => item.path === props.focused)
  useEffect(() => {
    if (focusedIndex >= 0) virtualizer.scrollToIndex(focusedIndex, { align: 'auto' })
  }, [focusedIndex, virtualizer])
  const columns = query === null ? COLUMNS : SEARCH_COLUMNS
  return (
    <div role="grid" aria-label={t('libraryList.items')} aria-rowcount={items.length + 1} className="flex min-h-0 flex-1 flex-col">
      <Header {...props} columns={columns} />
      <div
        ref={scrollRef}
        role="rowgroup"
        tabIndex={0}
        data-library-list-body=""
        className="library-list-body min-h-0 flex-1 overflow-auto outline-none"
        onClick={e => {
          if (e.target === e.currentTarget || e.target === e.currentTarget.firstElementChild) props.onBackgroundClick()
        }}
        onContextMenu={e => {
          e.preventDefault()
          // The slot's own menu (`LayoutLeaf`) listens above — this menu replaces it here.
          e.stopPropagation()
          props.onBackgroundContextMenu(e)
        }}
        onKeyDown={props.onKeyDown}
      >
        {emptyLine !== null ? (
          <p className="m-2 text-muted">{emptyLine}</p>
        ) : (
          <div style={{ height: virtualizer.getTotalSize(), position: 'relative' }}>
            {virtualizer.getVirtualItems().map(v => (
              <Row key={items[v.index].path} {...props} item={items[v.index]} top={v.start} columns={columns} />
            ))}
          </div>
        )}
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
    <div role="row" className="grid shrink-0 text-muted" style={{ gridTemplateColumns: columns, borderBottom: '1px solid var(--border)' }}>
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
          <NameField item={item} draft={editing.draft} error={editing.error} onDone={name => props.onEditDone(item.path, name)} />
        ) : (
          <span className="shrink-0 whitespace-pre">
            <Highlighted text={item.name} query={query} />
          </span>
        )}
        {mount && (
          <span className="flex shrink-0 items-center gap-0.5" style={{ color: 'var(--cue-warning)' }} title={mount.tooltip ?? undefined}>
            <TriangleAlert size={12} aria-hidden="true" />
            {mount.label}
          </span>
        )}
        {item.problem && (
          <span className="flex shrink-0 items-center gap-0.5" style={{ color: 'var(--cue-blocking)' }} title={item.problem.code}>
            <TriangleAlert size={12} aria-hidden="true" />
            {t('libraryList.problem', { code: item.problem.code })}
          </span>
        )}
        {item.kind !== 'Folder' && !item.problem && (
          <span className={`min-w-0 truncate ${item.description ? 'text-muted' : 'library-list-dimmed text-muted'}`}>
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
  onDone,
}: {
  item: ListItem
  draft: string
  error: string | null
  onDone(name: string | null): void
}) {
  // The text as the field opened — a re-fetch while typing brings a new item object and must not select again.
  const [initial] = useState(() => ({
    name: draft,
    stemEnd: item.kind === 'Folder' || item.folderish || draft.lastIndexOf('.') <= 0 ? draft.length : draft.lastIndexOf('.'),
  }))
  const ref = useRef<HTMLInputElement>(null)
  const reported = useRef(false)
  const report = (name: string | null) => {
    if (reported.current) return
    reported.current = true
    onDone(name)
  }
  useEffect(() => {
    const input = ref.current
    if (!input) return
    input.focus()
    input.setSelectionRange(0, initial.stemEnd)
  }, [initial])
  return (
    <>
      <input
        ref={ref}
        aria-label={t('libraryList.nameField')}
        aria-invalid={error !== null}
        title={error ?? undefined}
        defaultValue={initial.name}
        className="min-w-0 flex-1 rounded px-1"
        style={{ background: 'var(--bg)', color: 'var(--text)', border: `1px solid ${error === null ? 'var(--border)' : 'var(--cue-blocking)'}` }}
        onClick={e => e.stopPropagation()}
        onDoubleClick={e => e.stopPropagation()}
        onKeyDown={e => {
          if (e.key === 'Enter') report(e.currentTarget.value)
          else if (e.key === 'Escape') report(null)
        }}
        onBlur={e => report(e.currentTarget.value)}
      />
      {error !== null && (
        <span role="alert" className="min-w-0 shrink truncate" style={{ color: 'var(--cue-blocking)' }} title={error}>
          {error}
        </span>
      )}
    </>
  )
}
