// The list's table: a header with the sortable columns (kind · name, location while searching — references never sorts, PRD R12)
//   over the rows, drawn through a virtual window (@tanstack/react-virtual) so a long search answer stays light.
//   It only draws and reports gestures; the pane owns what they do.

import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent } from 'react'
import { defaultRangeExtractor, useVirtualizer } from '@tanstack/react-virtual'
import { ArrowDown, ArrowUp, TriangleAlert } from 'lucide-react'

import { TextLink } from '../../../components/ui/Button'
import type { ContextMenuItem } from '../../../components/ui/ContextMenu'
import type { Rect } from '../../../components/ui/floatingPlacement'
import { useRowHeight } from '../../../device/pointer'
import { longPressSelects } from '../../../device/presses'
import { tapOpens } from '../../../device/tapOpen'
import { TextField } from '../../../components/ui/Field'
import { RowMenu } from '../../../components/ui/RowMenu'
import { SoftDisabledButton } from '../../../components/ui/SoftDisabledButton'
import { t } from '../../../i18n'
import { problemReason } from '../../../lib/launchText'
import { EMPTY_TEXT } from '../emptyLook'
import { useFocusToList } from '../focusToList'
import { kindIcon } from '../kindIcon'
import type { LibrarySortColumn } from '../libraryActions'
import { mountStateCue } from '../mountState'
import { matchParts, nameOnDisk, parentFolder, type ListItem } from './listRows'

// ADR-0546: the row of Chrome's history page and of its compact side panel lists.
const ROW_HEIGHT = 36
/** Fixed, so the rows can start right under the sticky header (the virtual list's `paddingStart`). */
const HEADER_HEIGHT = ROW_HEIGHT
const KIND_COLUMN_WIDTH = 84
const REFERENCES_COLUMN_WIDTH = 84
/** The ⋮ button at the row's end. */
const MENU_COLUMN_WIDTH = 32
/** The name column's room in the narrowest table — room for the icon and a short name; a search's location column shares it. */
const NAME_MIN_WIDTH = 120
/** The table's narrowest width: a narrower list keeps its columns whole and scrolls sideways, header and rows together (Explorer's details view). */
const TABLE_MIN_WIDTH = KIND_COLUMN_WIDTH + NAME_MIN_WIDTH + REFERENCES_COLUMN_WIDTH + MENU_COLUMN_WIDTH
const COLUMNS = `${KIND_COLUMN_WIDTH}px minmax(0, 1fr) ${REFERENCES_COLUMN_WIDTH}px ${MENU_COLUMN_WIDTH}px`
const SEARCH_COLUMNS = `${KIND_COLUMN_WIDTH}px minmax(0, 1fr) ${REFERENCES_COLUMN_WIDTH}px minmax(0, 1fr) ${MENU_COLUMN_WIDTH}px`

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
  /**
   * The item whose name is being edited — its row shows a name field, starting from `draft`, with `error` under it, is scrolled to and
   * stays mounted wherever the list is scrolled then. `takesFocus` = the field takes the focus as it is drawn.
   */
  editing: { path: string; draft: string; error: string | null; takesFocus: boolean } | null
  /** Enter, or Esc (`name` null). */
  onEditDone(path: string, name: string | null): void
  /** The focus went from the field to somewhere else in this window; whether that ends it is the pane's to say. */
  onEditLeft(path: string, name: string): void
  onEditFocused(path: string): void
  /** Each change typed in the name field — kept by the pane, so a field the virtual window draws again starts from it. */
  onEditDraft(path: string, draft: string): void
  onRowClick(item: ListItem, e: ReactMouseEvent): void
  onRowDoubleClick(item: ListItem): void
  onRowContextMenu(item: ListItem, e: ReactMouseEvent): void
  /** The items of a row's right-click menu — its ⋮ button opens the same ones. */
  rowMenuItems(item: ListItem): ContextMenuItem[]
  /** The row's ⋮ button was pressed; its menu opens next. */
  onRowMenuOpen(item: ListItem): void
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
  const rowHeight = useRowHeight(ROW_HEIGHT)
  const editingPath = props.editing?.path ?? null
  const editingIndex = editingPath === null ? -1 : items.findIndex(item => item.path === editingPath)
  const virtualizer = useVirtualizer({
    count: emptyLine === null ? items.length : 0,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 8,
    paddingStart: HEADER_HEIGHT,
    // A row scrolled to at the top lands under the sticky header, not behind it.
    scrollPaddingStart: HEADER_HEIGHT,
    // Scrolled out, a field that is taken away would lose the focus and the keys typed next.
    rangeExtractor: range => {
      const rows = defaultRangeExtractor(range)
      return editingIndex < 0 || rows.includes(editingIndex) ? rows : [...rows, editingIndex].sort((a, b) => a - b)
    },
  })
  useEffect(() => virtualizer.measure(), [rowHeight, virtualizer])
  const focusedIndex = props.focused === null ? -1 : items.findIndex(item => item.path === props.focused)
  useEffect(() => {
    if (focusedIndex >= 0) virtualizer.scrollToIndex(focusedIndex, { align: 'auto' })
  }, [focusedIndex, virtualizer])
  useEffect(() => {
    if (editingIndex >= 0) virtualizer.scrollToIndex(editingIndex, { align: 'auto' })
    // Once per edit: the person may scroll away from the field.
  }, [editingPath, virtualizer])
  const columns = query === null ? COLUMNS : SEARCH_COLUMNS
  const drawn = virtualizer.getVirtualItems().map(({ index, start }) => ({ index, start }))
  // In a hidden tab the box has no height and the window no range: without its row the field would go, and what is typed in it.
  if (editingIndex >= 0 && !drawn.some(row => row.index === editingIndex)) drawn.push({ index: editingIndex, start: HEADER_HEIGHT + editingIndex * rowHeight })
  return (
    <div role="grid" aria-label={t('libraryList.items')} aria-rowcount={items.length + 1} className="flex min-h-0 flex-1 flex-col">
      <div
        ref={scrollRef}
        role="rowgroup"
        tabIndex={0}
        data-library-list-body=""
        className="library-list-body engram-scrollbar-hides @container min-h-0 flex-1 overflow-auto outline-none"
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
          className="relative flex flex-col"
          style={{ minWidth: TABLE_MIN_WIDTH, height: emptyLine === null ? virtualizer.getTotalSize() : '100%' }}
        >
          <Header {...props} columns={columns} />
          {emptyLine !== null ? (
            // As wide as the box (@container), not as the table, so a narrow list shows the line without scrolling sideways.
            <div data-library-list-background="" className="sticky left-0 flex w-[100cqw] flex-1 items-center justify-center p-4">
              <p data-library-list-background="" className={EMPTY_TEXT}>
                {emptyLine}
              </p>
            </div>
          ) : (
            drawn.map(row => <Row key={items[row.index].path} {...props} item={items[row.index]} top={row.start} height={rowHeight} columns={columns} />)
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
  const Arrow = sortDescending ? ArrowDown : ArrowUp
  const sortable = (column: LibrarySortColumn, label: string) => {
    const on = sortColumn === column
    return (
      <div role="columnheader" aria-sort={on ? (sortDescending ? 'descending' : 'ascending') : 'none'} className="min-w-0">
        <SoftDisabledButton
          className={`flex h-7 w-full items-center gap-1 rounded-[var(--radius-control)] px-2 text-left hover:bg-[var(--row-hover-bg)] focus-visible:-outline-offset-2${on ? ' text-foreground' : ''}`}
          onClick={() => onSort(column)}
        >
          <span className="truncate">{label}</span>
          {on && <Arrow size={14} aria-hidden="true" className="shrink-0" />}
        </SoftDisabledButton>
      </div>
    )
  }
  return (
    <div
      role="row"
      data-library-list-header=""
      className="sticky top-0 z-[1] grid shrink-0 items-center border-b border-border bg-background text-muted"
      style={{ gridTemplateColumns: columns, height: HEADER_HEIGHT }}
    >
      {sortable('kind', t('libraryList.columnKind'))}
      {sortable('name', t('libraryList.columnName'))}
      <div role="columnheader" className="truncate px-2 text-right">
        {t('libraryList.columnReferences')}
      </div>
      {query !== null && sortable('location', t('libraryList.columnLocation'))}
      <div role="columnheader" aria-label={t('ui.moreActions')} />
    </div>
  )
}

function Row(props: ListTableProps & { item: ListItem; top: number; height: number; columns: string }) {
  const { item, top, height, columns, query, selection, focused, editing } = props
  const Icon = kindIcon(item.kind)
  const mount = mountStateCue(item.mountState, item.mountWhy)
  const problem = item.problem && t('libraryList.problem', { reason: problemReason(item.problem) })
  const location = parentFolder(item.path)
  const rowRef = useRef<HTMLDivElement>(null)
  // A search's location link can have the focus.
  useFocusToList(rowRef)
  return (
    <div
      ref={rowRef}
      role="row"
      aria-selected={selection.has(item.path)}
      data-library-list-row={item.path}
      {...(focused === item.path ? { 'data-focused': '' } : {})}
      className="library-list-row grid cursor-default items-center"
      style={{ position: 'absolute', top, left: 0, right: 0, height, gridTemplateColumns: columns }}
      {...tapOpens(e => props.onRowClick(item, e), () => props.onRowDoubleClick(item))}
      onContextMenu={e => {
        e.stopPropagation()
        if (longPressSelects(e)) return
        e.preventDefault()
        props.onRowContextMenu(item, e)
      }}
    >
      <div role="gridcell" className="truncate px-2 text-muted">
        {kindLabel(item)}
      </div>
      <div role="gridcell" className="flex min-w-0 items-center gap-2 px-2">
        <Icon size={16} aria-hidden="true" className="shrink-0" />
        {editing?.path === item.path ? (
          <NameField
            item={item}
            draft={editing.draft}
            error={editing.error}
            takesFocus={editing.takesFocus}
            onDraft={draft => props.onEditDraft(item.path, draft)}
            onDone={name => props.onEditDone(item.path, name)}
            onLeft={name => props.onEditLeft(item.path, name)}
            onFocused={() => props.onEditFocused(item.path)}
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
          <span className="flex min-w-3 flex-1 items-center gap-1 overflow-hidden" style={{ color: 'var(--cue-warning)' }} title={mount.tooltip ? `${mount.label} — ${mount.tooltip}` : mount.label}>
            <TriangleAlert size={12} aria-hidden="true" className="shrink-0" />
            <span className="min-w-0 truncate">{mount.label}</span>
          </span>
        )}
        {problem && (
          <span
            className="flex min-w-3 flex-1 items-center gap-1 overflow-hidden"
            style={{ color: 'var(--cue-blocking)' }}
            title={problem}
          >
            <TriangleAlert size={12} aria-hidden="true" className="shrink-0" />
            <span className="min-w-0 truncate">{problem}</span>
          </span>
        )}
        {item.kind !== 'Folder' && !problem && (
          // Zero basis: the description takes only the room the name leaves, so it gives way before the name is cut.
          <span className={`min-w-0 flex-1 truncate ${item.description ? 'text-muted' : 'library-list-dimmed text-muted'}`}>
            {item.description ? <Highlighted text={item.description} query={query} /> : t('libraryList.noDescription')}
          </span>
        )}
      </div>
      <div role="gridcell" className="px-2 text-right">
        {item.references ?? ''}
      </div>
      {query !== null && (
        <div role="gridcell" className="flex min-w-0 px-2">
          <TextLink
            onClick={e => {
              e.stopPropagation()
              props.onLocation(location)
            }}
          >
            <span className="truncate">{location ?? t('libraryList.top')}</span>
          </TextLink>
        </div>
      )}
      <div role="gridcell" className="flex justify-center">
        <RowMenu
          small
          items={props.rowMenuItems(item)}
          onOpen={() => props.onRowMenuOpen(item)}
          label={t('ui.moreActionsFor', { name: item.name })}
          markerPrefix="library-list-menu"
          // The list moves through its rows by itself and holds the focus for them.
          tabIndex={-1}
          returnFocusTo={() => rowRef.current?.closest<HTMLElement>('[data-library-list-body]') ?? null}
        />
      </div>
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

/** Where the rows around `el` show: the list's box without the header, which stands over them. */
function rowsArea(el: Element | null): Rect {
  const { left, top, right, bottom } = (el?.closest('[data-library-list-body]') ?? document.body).getBoundingClientRect()
  return { left, top: top + HEADER_HEIGHT, right, bottom }
}

/**
 * The name field of an item (PRD R17): the name without its extension starts selected, a name already typed has the caret at its end.
 * It reports Enter, Esc and the focus going elsewhere in this window; the pane decides what each of them does.
 */
function NameField({
  item,
  draft,
  error,
  takesFocus,
  onDraft,
  onDone,
  onLeft,
  onFocused,
}: {
  item: ListItem
  draft: string
  error: string | null
  takesFocus: boolean
  onDraft(draft: string): void
  onDone(name: string | null): void
  onLeft(name: string): void
  onFocused(): void
}) {
  // The text as the field opened — a re-fetch while typing brings a new item object and must not select again.
  const [initial] = useState(() => {
    const dot = draft.lastIndexOf('.')
    const stemEnd = item.folderish || dot <= 0 ? draft.length : dot
    return { name: draft, takesFocus, selection: draft === nameOnDisk(item) || error !== null ? [0, stemEnd] : [draft.length, draft.length] }
  })
  const ref = useRef<HTMLInputElement>(null)
  // Its row can leave the list with the focus in it, which sends no blur.
  useFocusToList(ref)
  useEffect(() => {
    const input = ref.current
    if (!input || !initial.takesFocus) return
    // It takes the focus only from nowhere (<body>) or from the list — never from a control the focus has moved to meanwhile.
    const active = document.activeElement
    const list = input.closest('[data-library-list-body]')
    if (active !== null && active !== document.body && !list?.contains(active)) return
    input.focus()
    input.setSelectionRange(initial.selection[0], initial.selection[1])
  }, [initial])
  return (
    <TextField
      ref={ref}
      data-library-name-field=""
      aria-label={t('libraryList.nameField')}
      error={error}
      errorOver={() => rowsArea(ref.current)}
      defaultValue={initial.name}
      onChange={e => onDraft(e.currentTarget.value)}
      onClick={e => e.stopPropagation()}
      onDoubleClick={e => e.stopPropagation()}
      onFocus={onFocused}
      onKeyDown={e => {
        // An Enter or Esc of the IME's own composition (isComposing, keyCode 229 in WebView2) is not the field's.
        if (e.nativeEvent.isComposing || e.keyCode === 229) return
        if (e.key !== 'Enter' && e.key !== 'Escape') return
        // The key ends here: its keypress would press what has the focus by then, the [Cancel] of a question that Enter opened.
        e.preventDefault()
        // Held on from what opened the field (a menu's row, a dialog's button).
        if (e.repeat) return
        onDone(e.key === 'Enter' ? e.currentTarget.value : null)
      }}
      onBlur={e => {
        // Still the page's focus: the window lost it (Alt+Tab), and gives it back to the field.
        if (document.activeElement !== e.currentTarget) onLeft(e.currentTarget.value)
      }}
    />
  )
}
