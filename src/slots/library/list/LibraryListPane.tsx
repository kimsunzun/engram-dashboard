// The library slot's centre pane: the current folder's items — or a search's hits over it and its subfolders — with the filter and
//   the search box above them (PRD R12 · R13). Sort, filter, selection and the folder are the number's view state in the shell: a
//   gesture is a `libraryView.*` write (`actions`) and the list redraws from the shell's notice. The search text is not view state.
// Each gesture's LLM path: navigate / select / setLayout / back / forward = the shell bus commands `libraryView.*`; New = the daemon's
//   `library.newFolder` / `library.newFile`, the name edit after it = `library.rename`, Refresh = `library.refresh`, search =
//   `library.list {folder, query}`, "Show in reference graph" = `referenceGraph.show {item}` (its own group before Refresh, on item
//   rows only — a plain folder is no graph node); a double-click's open is the screen-only `os_open_path` (ADR-0496).
// ADR-0428

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent } from 'react'
import { X } from 'lucide-react'

import { agentClient } from '../../../api/clientFactory'
import { openPath } from '../../../api/localOs'
import { LIBRARY_SLOT_ATTR } from '../../../commands/focusScope'
import { graphFailureText, isGraphItemKind, showInReferenceGraph } from '../../../commands/referenceGraphCommands'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../../../components/ui/ContextMenu'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { isMenuKey } from '../../../lib/contextMenuKey'
import type { LibrarySortColumn } from '../libraryActions'
import { invalidateLibrary, useLibraryFolders, useLibraryList } from '../libraryQueries'
import { mountStateCue } from '../mountState'
import type { LibraryPaneProps } from '../paneProps'
import { attachListKeys, registerListCommands } from './listCommands'
import {
  doubleClickAction,
  FILTER_KINDS,
  filterWireKinds,
  listItems,
  NEW_ITEM_KINDS,
  newItemRow,
  parentFolder,
  selectionKind,
  sortItems,
  toggledFilter,
  type FilterKind,
  type ListItem,
  type NewItemKind,
} from './listRows'
import ListTable from './ListTable'
import { createNewItem, renameItem } from './newItem'
import './libraryList.css'

// T-110: the ⟳ delay — a read answered sooner shows no cue.
export const INDEXING_CUE_DELAY_MS = 300
/** The pause in typing after which the search term is sent — one read per settled term, not per key. */
export const SEARCH_DELAY_MS = 200

const FILTER_LABEL: Record<FilterKind, () => string> = {
  instruction: () => t('libraryList.kindInstruction'),
  skill: () => t('libraryList.kindSkill'),
  hook: () => t('libraryList.kindHook'),
  settings: () => t('libraryList.kindSettings'),
  preset: () => t('libraryList.kindPreset'),
}

const NEW_LABEL: Record<NewItemKind['id'], () => string> = {
  folder: () => t('libraryList.newFolder'),
  markdown: () => t('libraryList.newMarkdown'),
  settings: () => t('libraryList.newSettings'),
  preset: () => t('libraryList.newPreset'),
  hooks: () => t('libraryList.newHooks'),
}

function sortColumnOf(raw: string | null): LibrarySortColumn | null {
  return raw === 'kind' || raw === 'name' || raw === 'location' ? raw : null
}

function sameSet(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && b.every(p => a.includes(p))
}

/** `active` once it has held for `ms` — false again the moment it ends. */
function useDelayedFlag(active: boolean, ms: number): boolean {
  const [shown, setShown] = useState(false)
  useEffect(() => {
    if (!active) {
      setShown(false)
      return
    }
    const timer = setTimeout(() => setShown(true), ms)
    return () => clearTimeout(timer)
  }, [active, ms])
  return shown
}

/** `value` once it has stayed for `ms`; `null` (a cleared search) at once. */
function useSettled(value: string | null, ms: number): string | null {
  const [settled, setSettled] = useState(value)
  useEffect(() => {
    if (value === null) {
      setSettled(null)
      return
    }
    const timer = setTimeout(() => setSettled(value), ms)
    return () => clearTimeout(timer)
  }, [value, ms])
  return value === null ? null : settled
}

/**
 * Scrolls `box` — and nothing around it — just enough to show `line` (its top when it is taller than the box); the focus is not
 * touched. Unlike `scrollIntoView`, it cannot scroll the pane or the slot. `box` must be `line`'s offsetParent.
 */
function revealInBox(box: HTMLElement, line: HTMLElement): void {
  const top = line.offsetTop
  const bottom = top + line.offsetHeight
  if (top < box.scrollTop) box.scrollTop = top
  else if (bottom > box.scrollTop + box.clientHeight) box.scrollTop = Math.min(top, bottom - box.clientHeight)
}

/** The name field of an item made just now: its row, the mounts' generation it was made under, and a refused rename to show. */
interface NameEdit {
  item: ListItem
  generation: bigint | undefined
  draft: string
  error: string | null
}

interface Menu {
  at: ContextMenuPlace
  items: ContextMenuItem[]
}

export default function LibraryListPane({ number, view, status, actions }: LibraryPaneProps) {
  useLanguage()
  useEffect(() => registerListCommands(), [])

  const folder = view.folder
  const rootRef = useRef<HTMLDivElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const [query, setQuery] = useState('')
  const [menu, setMenu] = useState<Menu | null>(null)
  /** The item made just now whose name field is open — drawn even before (or without) the list answering with it. */
  const [editing, setEditing] = useState<NameEdit | null>(null)
  const [notice, setNoticeText] = useState<string | null>(null)
  /** What last entered the notice box — the rule stated above the box; `count` makes the same arrival again a new one. */
  const [arrival, setArrival] = useState<{ what: 'notice' | 'readFailure'; count: number } | null>(null)
  const arrive = (what: 'notice' | 'readFailure') => setArrival(a => ({ what, count: (a?.count ?? 0) + 1 }))
  const setNotice = (text: string | null) => {
    setNoticeText(text)
    if (text !== null) arrive('notice')
  }
  const noticesRef = useRef<HTMLDivElement>(null)
  const [focused, setFocused] = useState<string | null>(null)
  const anchor = useRef<string | null>(null)
  // The selection last asked for, built on by the next Ctrl gesture until the shell's notice confirms it (or every write settled and
  //   another notice came) — two quick Ctrl-clicks must not both start from the same drawn selection.
  const pending = useRef<string[] | null>(null)
  const writesInFlight = useRef(0)
  // The kind of every row this pane has drawn, search hits included — the selection's kinds cover rows no longer drawn.
  const knownKinds = useRef(new Map<string, string>())
  const folderNow = useRef(folder)
  folderNow.current = folder

  // A search belongs to the folder it was typed in (PRD R12 — it never grows the history either). An item made in the folder just
  //   entered keeps its name field and focus.
  const editingNow = useRef(editing)
  editingNow.current = editing
  const focusedNow = useRef(focused)
  focusedNow.current = focused
  useEffect(() => {
    setQuery('')
    if (editingNow.current && parentFolder(editingNow.current.item.path) !== folder) setEditing(null)
    if (focusedNow.current !== null && parentFolder(focusedNow.current) !== folder) {
      setFocused(null)
      anchor.current = null
    }
  }, [folder])

  useEffect(() => {
    const base = pending.current
    if (base !== null && (sameSet(base, view.selection) || writesInFlight.current === 0)) pending.current = null
  }, [view.selection])

  const typed = query.trim() === '' ? null : query.trim()
  const term = useSettled(typed, SEARCH_DELAY_MS)
  const list = useLibraryList(folder, term, filterWireKinds(view.filter))
  // Each failed read brings a new error object, so the same text failing again counts too.
  useLayoutEffect(() => {
    if (list.error) arrive('readFailure')
  }, [list.error])
  useLayoutEffect(() => {
    const box = noticesRef.current
    const line = box?.querySelector<HTMLElement>(arrival?.what === 'notice' ? '[data-library-list-notice]' : '[data-library-list-read-failure]')
    if (arrival && box && line) revealInBox(box, line)
  }, [arrival])
  // Its own read is the tree's (the same cache); here only the cue watches it.
  const folders = useLibraryFolders()
  const sortColumn = sortColumnOf(view.sort_column)
  const items = useMemo(() => {
    // A refused read draws no rows but the pinned new one; a search never draws folder lines (the folder's answer may stand in for it).
    const answered = list.data && !list.error ? listItems(list.data, view.show_builtin) : []
    const listed = term === null ? answered : answered.filter(i => i.kind !== 'Folder')
    const made = editing?.item ?? null
    const pinned = made !== null && term === null && parentFolder(made.path) === folder && !listed.some(i => i.path === made.path)
    return sortItems(pinned ? [...listed, made] : listed, sortColumn, view.sort_descending, folder === null && term === null)
  }, [list.data, list.error, view.show_builtin, sortColumn, view.sort_descending, folder, term, editing])
  useEffect(() => {
    for (const item of items) knownKinds.current.set(item.path, selectionKind(item))
  }, [items])
  const selection = useMemo(() => new Set(view.selection), [view.selection])
  const indexing = useDelayedFlag(list.isFetching || folders.isFetching, INDEXING_CUE_DELAY_MS)
  const title = t('slot.libraryTitle', { number: String(number) })

  /** Logs a failed gesture and shows `line` with the failure's text. */
  const fail = (what: string, line: (err: string) => string) => (e: unknown) => {
    console.error(`[LibraryListPane] ${what} failed: ${String(e)}`)
    setNotice(line(e instanceof Error ? e.message : String(e)))
  }
  const viewWrite = (what: string, done: Promise<unknown>) => {
    done.catch(fail(what, err => t('libraryList.viewFailed', { err })))
  }

  /** Every kind present in `paths`; a path never drawn here brings the kinds the shell holds for the selection. */
  const kindsOf = (paths: readonly string[]): string[] => {
    const kinds = new Set<string>()
    let unknown = false
    for (const path of paths) {
      const kind = knownKinds.current.get(path)
      if (kind === undefined) unknown = true
      else kinds.add(kind)
    }
    if (unknown) for (const kind of view.selection_kinds) kinds.add(kind)
    return [...kinds]
  }

  const select = (paths: string[]) => {
    pending.current = paths
    writesInFlight.current += 1
    const write = actions.select(paths, kindsOf(paths))
    write.then(
      () => {
        writesInFlight.current -= 1
      },
      () => {
        writesInFlight.current -= 1
        pending.current = null
      },
    )
    viewWrite('libraryView.select', write)
  }

  const currentSelection = () => pending.current ?? view.selection

  /** Selects `item` alone, or the range from the anchor to it (`extend`), and focuses it. */
  const selectTo = (item: ListItem, extend: boolean) => {
    setFocused(item.path)
    const from = anchor.current === null ? -1 : items.findIndex(i => i.path === anchor.current)
    if (extend && from >= 0) {
      const to = items.indexOf(item)
      const [lo, hi] = from <= to ? [from, to] : [to, from]
      select(items.slice(lo, hi + 1).map(i => i.path))
      return
    }
    anchor.current = item.path
    select([item.path])
  }

  const onRowClick = (item: ListItem, e: ReactMouseEvent) => {
    if (e.ctrlKey || e.metaKey) {
      setFocused(item.path)
      anchor.current = item.path
      const base = currentSelection()
      select(base.includes(item.path) ? base.filter(p => p !== item.path) : [...base, item.path])
      return
    }
    selectTo(item, e.shiftKey)
  }

  const open = (item: ListItem) => {
    const action = doubleClickAction(item)
    if (action === 'enter') viewWrite('libraryView.navigate', actions.navigate(item.path))
    else if (action === 'open') {
      openPath({ path: item.path, skill_folder: null }).catch(fail('os_open_path', err => t('libraryList.openFailed', { name: item.name, err })))
    }
  }

  const goUp = () => {
    if (folder !== null) viewWrite('libraryView.navigate', actions.navigate(parentFolder(folder)))
  }

  const refresh = () => {
    agentClient
      .busCommand('library.refresh', { folder })
      .then(done => {
        if (done.errors.length > 0) {
          console.warn(`[LibraryListPane] library.refresh: ${done.errors.length} errors`, done.errors)
          setNotice(t('libraryList.refreshErrors', { count: String(done.errors.length) }))
        }
        return invalidateLibrary()
      })
      .catch(fail('library.refresh', err => t('libraryList.refreshFailed', { err })))
  }

  // F5 and Ctrl+F reach the list through the slot's key commands, wherever the focus is in the slot.
  const keys = useRef({ refresh, find: () => {} })
  keys.current = {
    refresh,
    find: () => {
      searchRef.current?.focus()
      searchRef.current?.select()
    },
  }
  useEffect(() => {
    const slot = rootRef.current?.closest(`[${LIBRARY_SLOT_ATTR}]`)
    if (!slot) return
    return attachListKeys(slot, { refresh: () => keys.current.refresh(), find: () => keys.current.find() })
  }, [])

  /**
   * Makes `kind` in `target`; an item made in another folder (a folder row's menu) takes the list there for its name field. When the
   * list has moved elsewhere while it was being made, the item is only left there — no move back, no name field.
   */
  const create = (kind: NewItemKind, target: string) => {
    const startedIn = folder
    const generation = status.data?.root_generation
    const taken = target === folder && list.data ? [...list.data.rows.map(r => r.name), ...list.data.folders.map(f => f.name)] : []
    createNewItem(target, kind, taken, generation)
      .then(async path => {
        setNotice(null)
        knownKinds.current.set(path, kind.selectionKind)
        if (folderNow.current !== startedIn) return invalidateLibrary()
        // hooks.json is the marker name itself — renaming it would undo the hook.
        if (kind.file !== 'Hook') setEditing({ item: newItemRow(path, kind), generation, draft: path.slice(path.lastIndexOf('/') + 1), error: null })
        setFocused(path)
        anchor.current = path
        if (target !== startedIn) await actions.navigate(target)
        select([path])
        return invalidateLibrary()
      })
      .catch(fail('library.new', err => t('libraryList.createFailed', { name: kind.defaultName, err })))
  }

  /** Ends the name field; a refused rename opens it again with what was typed and the refusal beside it (Esc keeps the name). */
  const finishEdit = (path: string, typedName: string | null) => {
    const edit = editing
    setEditing(null)
    const name = typedName?.trim() ?? ''
    if (edit === null || name === '' || name === edit.item.name) return
    renameItem(path, name, edit.generation)
      .then(renamed => {
        knownKinds.current.set(renamed, selectionKind(edit.item))
        setFocused(renamed)
        anchor.current = renamed
        select([renamed])
        return invalidateLibrary()
      })
      .catch((e: unknown) => {
        console.error(`[LibraryListPane] library.rename failed: ${String(e)}`)
        const err = e instanceof Error ? e.message : String(e)
        if (folderNow.current === parentFolder(path)) {
          setEditing({ ...edit, draft: name, error: t('libraryList.renameFailed', { name: edit.item.name, err }) })
        } else setNotice(t('libraryList.renameFailed', { name: edit.item.name, err }))
      })
  }

  /**
   * "New ▸" making its item in `target`. Nothing is made at the library's top (`virtual-root-read-only`) or in a read-only mount
   * (`mount-read-only`); hooks.json is left out at a mount's top (PRD R17) and disabled where one is refused or already there.
   */
  const newMenu = (target: string | null, hookTaken: boolean): ContextMenuItem => {
    const mount = target?.split('/')[0]
    const writable = status.data?.mounts.find(m => m.name === mount)?.writable ?? true
    const atMountTop = target !== null && !target.includes('/')
    return {
      id: 'new',
      label: t('libraryList.new'),
      disabled: target === null || !writable,
      children: NEW_ITEM_KINDS.filter(kind => !(kind.file === 'Hook' && atMountTop)).map(kind => ({
        id: kind.id,
        label: NEW_LABEL[kind.id](),
        disabled: kind.file === 'Hook' && hookTaken,
        onSelect: () => {
          if (target !== null) create(kind, target)
        },
      })),
    }
  }

  // Beside a SKILL.md a hooks.json is refused (`item-path-invalid`); beside another it would replace it.
  const hookTakenHere = list.data?.rows.some(r => r.kind === 'SkillFile' || r.kind === 'HookFile') ?? false

  const refreshItem: ContextMenuItem = { id: 'refresh', label: t('libraryList.refresh'), separatorBefore: true, onSelect: refresh }

  const openBackgroundMenu = (at: ContextMenuPlace) => {
    setMenu({
      at,
      items: term === null ? [newMenu(folder, hookTakenHere), refreshItem] : [{ ...refreshItem, separatorBefore: false }],
    })
  }

  const openRowMenu = (item: ListItem, at: ContextMenuPlace) => {
    setFocused(item.path)
    if (!selection.has(item.path)) {
      anchor.current = item.path
      select([item.path])
    }
    const rows: ContextMenuItem[] = []
    if (doubleClickAction(item) !== null) rows.push({ id: 'open', label: t('libraryList.open'), onSelect: () => open(item) })
    const mountRow = parentFolder(item.path) === null
    if (term === null && !mountRow) {
      rows.push(
        item.folderish
          ? // A folder row makes its item inside that folder; a skill or hook folder already holds its marker file.
            newMenu(item.path, item.kind === 'Skill' || item.kind === 'Hook')
          : newMenu(folder, hookTakenHere),
      )
    }
    // The research order (`docs/research/tree-context-menu-order-2026-12-06.md`): the references group sits after create and
    //   transfer, before modify and Refresh.
    if (isGraphItemKind(item.kind)) {
      rows.push({
        id: 'show-in-graph',
        label: t('graphLinks.showInGraph'),
        separatorBefore: rows.length > 0,
        onSelect: () => {
          setNotice(null)
          const target = { item: item.path }
          showInReferenceGraph(target).catch((e: unknown) => {
            console.error(`[LibraryListPane] referenceGraph.show failed: ${String(e)}`)
            setNotice(graphFailureText(target, item.name, e, err => (err instanceof Error ? err.message : String(err))))
          })
        },
      })
    }
    rows.push({ ...refreshItem, separatorBefore: rows.length > 0 })
    setMenu({ at, items: rows })
  }

  const openFilterMenu = (e: ReactMouseEvent<HTMLButtonElement>) => {
    const rect = e.currentTarget.getBoundingClientRect()
    const checks: ContextMenuItem[] = FILTER_KINDS.map(kind => ({
      id: kind,
      label: FILTER_LABEL[kind](),
      checked: view.filter.includes(kind),
      onSelect: () => viewWrite('libraryView.setLayout', actions.setLayout({ filter: toggledFilter(view.filter, kind) })),
    }))
    checks.push({
      id: 'remove-all',
      label: t('libraryList.filterRemoveAll'),
      separatorBefore: true,
      disabled: view.filter.length === 0,
      onSelect: () => viewWrite('libraryView.setLayout', actions.setLayout({ filter: [] })),
    })
    // The button's rectangle, not a point: a point with no room below flips to just above itself, over the button.
    setMenu({ at: { rect: { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom } }, items: checks })
  }

  const onSort = (column: LibrarySortColumn) => {
    const again = sortColumn === column
    viewWrite('libraryView.setLayout', actions.setLayout({ sort_column: column, sort_descending: again ? !view.sort_descending : false }))
  }

  // Explorer's list keys, for the list itself only — a name field or a Location button inside it keeps its own keys.
  const onListKey = (e: ReactKeyboardEvent) => {
    if (e.target !== e.currentTarget) return
    const at = focused === null ? -1 : items.findIndex(i => i.path === focused)
    if (isMenuKey(e.key, e.shiftKey)) {
      // The right-click's menu, attached to the focused row's rectangle (under it, or above it clear of it; the list's top when that
      //   row is scrolled out of the drawn window); with no focused row, the empty space's menu. The Menu key's contextmenu should land
      //   in the menu, which swallows it (`ContextMenu.tsx`) — read from Chromium's code (sent on keyup) and the menu taking the focus
      //   in a requestAnimationFrame; unverified in WebView2 (QA, live).
      const list = e.currentTarget
      const rows = [...list.querySelectorAll<HTMLElement>('[data-library-list-row]')]
      const rowEl = at < 0 ? undefined : rows.find(r => r.dataset.libraryListRow === focused)
      const box = (rowEl ?? list).getBoundingClientRect()
      const place: ContextMenuPlace = rowEl
        ? { rect: { left: box.left, top: box.top, right: box.right, bottom: box.bottom } }
        : { x: box.left, y: box.top }
      if (at >= 0) openRowMenu(items[at], place)
      else openBackgroundMenu(place)
      e.preventDefault()
      e.stopPropagation()
      return
    }
    const moveTo = (index: number) => {
      if (items.length > 0) selectTo(items[Math.max(0, Math.min(items.length - 1, index))], e.shiftKey)
    }
    const ctrl = e.ctrlKey || e.metaKey
    if (e.key === 'ArrowDown' && !e.altKey) moveTo(at < 0 ? 0 : at + 1)
    else if (e.key === 'ArrowUp' && e.altKey) goUp()
    else if (e.key === 'ArrowUp') moveTo(at < 0 ? 0 : at - 1)
    else if (e.key === 'Home') moveTo(0)
    else if (e.key === 'End') moveTo(items.length - 1)
    else if (e.key === 'Enter' && at >= 0) open(items[at])
    else if (e.key === 'Backspace') goUp()
    else if (ctrl && e.key.toLowerCase() === 'a') select(items.map(i => i.path))
    else return
    e.preventDefault()
  }

  const unsearched = term !== null ? (list.data?.unavailable ?? []) : []

  // No empty line while another search's answer stands in — it would name the new term before its answer.
  let emptyLine: string | null = null
  if (!list.error && list.data && !list.isPlaceholderData && items.length === 0) {
    if (term !== null) emptyLine = t('libraryList.noResults', { term, folder: folder ?? title })
    else emptyLine = view.filter.length > 0 ? t('libraryList.emptyFiltered') : t('libraryList.empty')
  }

  return (
    <div ref={rootRef} className="flex h-full min-h-0 flex-col gap-1">
      <div className="flex shrink-0 items-center gap-1">
        <button
          type="button"
          aria-haspopup="menu"
          className="shrink-0 rounded px-1 hover:bg-[var(--row-hover-bg)]"
          style={view.filter.length > 0 ? { color: 'var(--accent)' } : undefined}
          onClick={openFilterMenu}
        >
          {t('libraryList.filter')} ▾
        </button>
        <div className="flex min-w-0 flex-1 items-center rounded" style={{ border: '1px solid var(--border)' }}>
          <input
            ref={searchRef}
            type="text"
            aria-label={t('libraryList.search')}
            placeholder={t('libraryList.search')}
            value={query}
            className="min-w-0 flex-1 bg-transparent px-1 outline-none"
            onChange={e => setQuery(e.target.value)}
            onKeyDown={e => {
              if (e.key === 'Escape') setQuery('')
            }}
          />
          {query !== '' && (
            <button type="button" aria-label={t('libraryList.clearSearch')} className="shrink-0 px-1" onClick={() => setQuery('')}>
              <X size={12} aria-hidden="true" />
            </button>
          )}
        </div>
        {indexing && (
          <span role="status" className="shrink-0 text-muted">
            {t('libraryList.indexing')}
          </span>
        )}
      </div>
      {(unsearched.length > 0 || list.error || notice !== null) && (
        // Bounded, with its own scroll: unbounded, many wrapped lines squeezed the grid beside it to no height in a short slot.
        // The rule: what can newly enter — an action notice, then a read failure — sits at the top, and each new one (the same text
        //   again too) is an `arrival` that scrolls the box, and only the box, until that line shows; the focus does not move.
        //   Relative, so the box is its lines' offsetParent (`revealInBox`).
        <div ref={noticesRef} data-library-list-notices="" className="relative flex max-h-[40%] shrink-0 flex-col gap-1 overflow-y-auto">
          {notice !== null && (
            <p role="alert" data-library-list-notice="" className="m-0 flex shrink-0 items-center gap-1" style={{ color: 'var(--cue-warning)' }}>
              <span className="min-w-0 flex-1 wrap-anywhere">{notice}</span>
              <button type="button" aria-label={t('libraryList.dismiss')} className="shrink-0 px-1" onClick={() => setNotice(null)}>
                <X size={12} aria-hidden="true" />
              </button>
            </p>
          )}
          {list.error && (
            <p data-library-list-read-failure="" className="m-0 shrink-0 text-muted wrap-anywhere">
              {t('libraryList.readFailed', { err: list.error.message })}
            </p>
          )}
          {unsearched.map(row => {
            const cue = mountStateCue(row.state, row.why)
            return (
              <p key={row.mount} className="m-0 shrink-0 wrap-anywhere" style={{ color: 'var(--cue-warning)' }} title={cue?.tooltip ?? undefined}>
                {t('libraryList.notSearched', { mount: row.mount, state: cue?.label ?? row.state })}
              </p>
            )
          })}
        </div>
      )}
      <ListTable
        items={items}
        query={term}
        sortColumn={sortColumn}
        sortDescending={view.sort_descending}
        onSort={onSort}
        selection={selection}
        focused={focused}
        editing={editing && { path: editing.item.path, draft: editing.draft, error: editing.error }}
        onEditDone={finishEdit}
        onRowClick={onRowClick}
        onRowDoubleClick={open}
        onRowContextMenu={(item, e) => openRowMenu(item, { x: e.clientX, y: e.clientY })}
        onBackgroundClick={() => {
          if (view.selection.length > 0) select([])
        }}
        onBackgroundContextMenu={e => openBackgroundMenu({ x: e.clientX, y: e.clientY })}
        onKeyDown={onListKey}
        onLocation={target => viewWrite('libraryView.navigate', actions.navigate(target))}
        emptyLine={emptyLine}
      />
      {menu && <ContextMenu {...menu.at} items={menu.items} onClose={() => setMenu(null)} markerPrefix="library-list-menu" />}
    </div>
  )
}
