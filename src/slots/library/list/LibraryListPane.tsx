// The library slot's centre pane: the current folder's items — or a search's hits over it and its subfolders — with the filter and
//   the search box above them (PRD R12 · R13). Sort, filter, selection and the folder are the number's view state in the shell: a
//   gesture is a `libraryView.*` write (`actions`) and the list redraws from the shell's notice. The search text is not view state.
// Each gesture's LLM path: navigate / select / setLayout / back / forward = the shell bus commands `libraryView.*`; New = the daemon's
//   `library.newFolder` / `library.newFile`, the name edit after it = `library.rename`, Refresh = `library.refresh`, search =
//   `library.list {folder, query}`, "Show in reference graph" = `referenceGraph.show {item}` (its own group before Refresh, on item
//   rows only — a plain folder is no graph node); a double-click's open is the screen-only `os_open_path` (ADR-0496).
// ADR-0428

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent } from 'react'
import { ChevronDown, X } from 'lucide-react'

import { agentClient } from '../../../api/clientFactory'
import { openPath } from '../../../api/localOs'
import { LIBRARY_SLOT_ATTR } from '../../../commands/focusScope'
import { graphFailureText, isGraphItemKind, showInReferenceGraph } from '../../../commands/referenceGraphCommands'
import { IconButton } from '../../../components/ui/Button'
import { Chip } from '../../../components/ui/Chip'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../../../components/ui/ContextMenu'
import { SearchField } from '../../../components/ui/Field'
import { useOpenerPress } from '../../../components/ui/openerPress'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { isMenuKey } from '../../../lib/contextMenuKey'
import { pathKey } from '../../../lib/libraryPath'
import { isNoAnswer } from '../../../lib/refusalCode'
import { useUnsavedKeys, watchDrafts } from '../../../components/preset/draftSummary'
import type { LibrarySortColumn } from '../libraryActions'
import { invalidateLibrary, readErrorText, useLibraryFolders, useLibraryList } from '../libraryQueries'
import { mountStateCue } from '../mountState'
import type { LibraryPaneProps } from '../paneProps'
import { attachListKeys, registerListCommands } from './listCommands'
import {
  BUILTIN_MOUNT,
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
import { createNewItem, RenameRefused, renameItem } from './newItem'
import { restoreDeletedDefaults, restoreDeletedNotice } from '../tree/mountActions'
import './libraryList.css'

// T-110: the ⟳ delay — a read answered sooner shows no cue.
export const INDEXING_CUE_DELAY_MS = 300
/** The pause in typing after which the search term is sent — one read per settled term, not per key. */
export const SEARCH_DELAY_MS = 200
/**
 * Keys that are not an action: modifiers and mode switches (the Korean/English toggle HangulMode included). Not `Process` — an IME reports every composed key
 * with it, so typing Korean elsewhere is an action.
 */
const NON_ACTION_KEYS = new Set(['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock', 'NumLock', 'HangulMode', 'HanjaMode'])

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
  generation: bigint
  draft: string
  error: string | null
}

/**
 * The one New in progress (`nameFlow` below). `folder` = where the list must stay for it: the folder New started in, then the one
 * it goes to. `phase`: the item is being made · its name field is open · the name typed there with Enter awaits its rename's answer.
 */
interface NameFlow {
  folder: string | null
  phase: 'creating' | 'editing' | 'renaming'
}

interface Menu {
  /** The button it hangs on; absent = a right-click or the Menu key opened it. */
  from?: 'filter'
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
  const viewSelectionNow = useRef(view.selection)
  viewSelectionNow.current = view.selection

  /**
   * The one owner of the New in progress, from its create request until its name is settled — `editing` is set only while it is.
   * Ended by: a newer New, the list showing another folder than the flow's, leaving the name field (Esc, or the focus going
   * elsewhere — what is typed is still sent), and any press or key in the window while the item is being made, while its field is
   * not drawn or does not hold the focus (as leaving it), or while its Enter's rename awaits the answer. Once ended, its item stays
   * made but no name field opens or reopens for it, nothing of it takes the focus or the selection from something newer, and a
   * refused rename goes to the notice line instead.
   */
  const nameFlow = useRef<NameFlow | null>(null)
  const editingNow = useRef(editing)
  editingNow.current = editing
  const mounted = useRef(false)
  const endNameFlow = () => {
    nameFlow.current = null
    setEditing(null)
  }
  const finishEditNow = useRef<(path: string, typedName: string | null, byEnter: boolean) => void>(() => {})
  useEffect(() => {
    mounted.current = true
    const onAction = (e: Event) => {
      if (e instanceof KeyboardEvent && (e.repeat || NON_ACTION_KEYS.has(e.key))) return
      const flow = nameFlow.current
      if (flow === null) return
      if (flow.phase !== 'editing') {
        endNameFlow()
        return
      }
      // A field holding the focus ends by its own Enter, Esc or blur. One not drawn yet, or scrolled out of the virtual window
      //   (its removal sends no blur), has no blur to come: the action leaves it as a blur would.
      const field = rootRef.current?.querySelector('[data-library-name-field]') ?? null
      if (field !== null && (field === document.activeElement || field.contains(e.target as Node))) return
      const edit = editingNow.current
      if (edit === null) endNameFlow()
      else finishEditNow.current(edit.item.path, edit.draft, false)
    }
    window.addEventListener('pointerdown', onAction, true)
    window.addEventListener('keydown', onAction, true)
    return () => {
      mounted.current = false
      nameFlow.current = null
      window.removeEventListener('pointerdown', onAction, true)
      window.removeEventListener('keydown', onAction, true)
    }
  }, [])

  // A search belongs to the folder it was typed in (PRD R12 — it never grows the history either).
  const focusedNow = useRef(focused)
  focusedNow.current = focused
  useEffect(() => {
    setQuery('')
    if (nameFlow.current !== null && nameFlow.current.folder !== folder) endNameFlow()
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
  const listed = useMemo(() => {
    // A refused read draws no rows but the pinned new one; a search never draws folder lines (the folder's answer may stand in for it).
    const answered = list.data && !list.error ? listItems(list.data, view.show_builtin) : []
    return term === null ? answered : answered.filter(i => i.kind !== 'Folder')
  }, [list.data, list.error, view.show_builtin, term])
  const listedNow = useRef(listed)
  listedNow.current = listed
  const termNow = useRef(term)
  termNow.current = term
  const items = useMemo(() => {
    const made = editing?.item ?? null
    const pinned = made !== null && term === null && parentFolder(made.path) === folder && !listed.some(i => i.path === made.path)
    return sortItems(pinned ? [...listed, made] : listed, sortColumn, view.sort_descending, folder === null && term === null)
  }, [listed, sortColumn, view.sort_descending, folder, term, editing])
  useEffect(() => {
    for (const item of items) knownKinds.current.set(item.path, selectionKind(item))
  }, [items])
  const selection = useMemo(() => new Set(view.selection), [view.selection])
  // SD9: the rows of presets with an unsaved draft (the shell's `dirty`, by `drafts:changed`).
  const daemonId = status.data?.daemon_id ?? null
  useEffect(() => {
    if (daemonId !== null) watchDrafts(daemonId)
  }, [daemonId])
  const unsavedKeys = useUnsavedKeys(daemonId)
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
   * Makes `kind` in `target` as the new `nameFlow`; an item made in another folder (a folder row's menu) takes the list there for
   * its name field. The create and the later rename carry one mounts' generation — the status read's, or a fresh status read when
   * none has answered yet.
   */
  const create = (kind: NewItemKind, target: string) => {
    const startedIn = folder
    const known = status.data?.root_generation
    const taken = target === folder && list.data ? [...list.data.rows.map(r => r.name), ...list.data.folders.map(f => f.name)] : []
    endNameFlow()
    const flow: NameFlow = { folder: startedIn, phase: 'creating' }
    nameFlow.current = flow
    const pinned = known !== undefined ? Promise.resolve(known) : agentClient.busCommand('library.status', {}).then(s => s.root_generation)
    let sending = false
    pinned
      .then(async generation => {
        // Ended while the status was read: nothing is made.
        if (nameFlow.current !== flow) return
        sending = true
        const path = await createNewItem(target, kind, taken, generation)
        sending = false
        knownKinds.current.set(path, kind.selectionKind)
        // The folder too: the list's move may be drawn before the effect that ends the flow has run.
        if (nameFlow.current !== flow || folderNow.current !== startedIn) return invalidateLibrary()
        setNotice(null)
        if (target !== startedIn) {
          flow.folder = target
          await actions.navigate(target)
          if (nameFlow.current !== flow) return invalidateLibrary()
        }
        // hooks.json is the marker name itself — renaming it would undo the hook.
        if (kind.file === 'Hook') nameFlow.current = null
        else {
          flow.phase = 'editing'
          setEditing({ item: newItemRow(path, kind), generation, draft: path.slice(path.lastIndexOf('/') + 1), error: null })
        }
        setFocused(path)
        anchor.current = path
        select([path])
        return invalidateLibrary()
      })
      .catch((e: unknown) => {
        if (nameFlow.current === flow) nameFlow.current = null
        fail('library.new', err => (sending && isNoAnswer(e) ? t('pcLink.noAnswerChange') : t('libraryList.createFailed', { name: kind.defaultName, err })))(e)
      })
  }

  /**
   * Ends the name field (`byEnter` false = Esc, or the focus left it). Only an Enter keeps the `nameFlow` while its rename is
   * answered, so a refusal can open the field again with what was typed and the refusal beside it — while its row is still shown;
   * otherwise the refusal goes to the notice line. Enter and Esc hand the focus to the list, whose focused row is the item — the
   * field going leaves it on <body> otherwise.
   */
  // ADR-0581
  const finishEdit = (path: string, typedName: string | null, byEnter: boolean) => {
    const edit = editingNow.current
    const flow = nameFlow.current
    if (byEnter || typedName === null) rootRef.current?.querySelector<HTMLElement>('[data-library-list-body]')?.focus()
    setEditing(null)
    const name = typedName?.trim() ?? ''
    const renaming = edit !== null && name !== '' && name !== edit.item.name
    if (flow !== null) {
      if (renaming && byEnter) flow.phase = 'renaming'
      else nameFlow.current = null
    }
    if (!renaming) return
    // A row only its field kept drawn (left out by the filter, or not listed yet) went with the field: opening it brings the row back.
    const pinned = !listed.some(i => i.path === path)
    renameItem(path, name, edit.generation, daemonId)
      .then(({ path: renamed, drafts }) => {
        // ADR-0525 decision 3: the rename stands; the person who made it hears that the unsaved drafts kept the old path.
        if (drafts !== null && mounted.current) setNotice(t('presetDrafts.notFollowed', { why: drafts }))
        knownKinds.current.set(renamed, selectionKind(edit.item))
        if (flow !== null && nameFlow.current === flow) nameFlow.current = null
        // Only where nothing newer took the focus or the selection — and not from a pane gone since (its refs are stale).
        if (mounted.current) {
          if (focusedNow.current === path) {
            setFocused(renamed)
            anchor.current = renamed
          }
          if (sameSet(pending.current ?? viewSelectionNow.current, [path])) select([renamed])
        }
        return invalidateLibrary()
      })
      .catch((e: unknown) => {
        console.error(`[LibraryListPane] library.rename failed: ${String(e)}`)
        const err = e instanceof RenameRefused ? e.why : e instanceof Error ? e.message : String(e)
        const text = isNoAnswer(e) ? t('pcLink.noAnswerName') : t('libraryList.renameFailed', { name: edit.item.name, err })
        const waiting = flow !== null && nameFlow.current === flow
        const shown = pinned
          ? termNow.current === null && folderNow.current === parentFolder(path)
          : listedNow.current.some(i => i.path === path)
        if (waiting && shown) {
          flow.phase = 'editing'
          setEditing({ ...edit, draft: name, error: text })
        } else {
          if (waiting) nameFlow.current = null
          setNotice(text)
        }
      })
  }
  finishEditNow.current = finishEdit

  /**
   * "New ▸" making its item in `target`. Nothing is made at the library's top (`virtual-root-read-only`) or in a mount whose
   * `library.status` row is not `writable`; hooks.json is left out at a mount's top (PRD R17) and disabled where one is refused or
   * already there.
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

  // ADR-0515 decision 4: the two ways back to the files Engram ships — the same bus commands the LLM calls.
  const restoreDefault = (item: ListItem) => {
    setNotice(null)
    agentClient
      .busCommand('library.restoreDefault', { path: item.path })
      .then(() => invalidateLibrary())
      .catch((e: unknown) => {
        console.error(`[LibraryListPane] library.restoreDefault failed: ${String(e)}`)
        setNotice(isNoAnswer(e) ? t('pcLink.noAnswerChange') : t('libraryList.restoreDefaultFailed', { name: item.name, err: e instanceof Error ? e.message : String(e) }))
      })
  }
  const restoreDeleted = () => {
    setNotice(null)
    restoreDeletedDefaults().then(
      answer => {
        // What it did not copy back, also when it copied others — the tree's menu tells the same (`restoreDeletedNotice`).
        const skipped = restoreDeletedNotice(answer)
        if (skipped !== null) setNotice(`${skipped.text}\n${skipped.detail}`)
      },
      (e: unknown) => {
        console.error(`[LibraryListPane] library.restoreDeletedDefaults failed: ${String(e)}`)
        setNotice(isNoAnswer(e) ? t('pcLink.noAnswerChange') : t('libraryList.restoreDeletedFailed', { err: e instanceof Error ? e.message : String(e) }))
      },
    )
  }
  const deletedDefaults = status.data?.mounts.find(m => m.builtin)?.deleted_defaults ?? 0

  const openBackgroundMenu = (at: ContextMenuPlace) => {
    setMenu({
      at,
      items: term === null ? [newMenu(folder, hookTakenHere), refreshItem] : [{ ...refreshItem, separatorBefore: false }],
    })
  }

  /** A row whose menu opens is the focused one, and selected unless it is in the selection already. */
  const takeForMenu = (item: ListItem) => {
    setFocused(item.path)
    if (selection.has(item.path)) return
    anchor.current = item.path
    select([item.path])
  }

  /** ui-rules R34: the one list of a row's actions, for its right-click, the Menu key and its ⋮ button. */
  const rowMenuItems = (item: ListItem): ContextMenuItem[] => {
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
    if (mountRow && item.path === BUILTIN_MOUNT && deletedDefaults > 0) {
      rows.push({ id: 'restore-deleted-defaults', label: t('libraryList.restoreDeletedDefaults'), onSelect: restoreDeleted })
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
    // A modify action: after the references group, before Refresh.
    if (item.defaultState === 'edited') {
      rows.push({
        id: 'restore-default',
        label: t('libraryList.restoreDefault'),
        separatorBefore: rows.length > 0,
        onSelect: () => restoreDefault(item),
      })
    }
    rows.push({ ...refreshItem, separatorBefore: rows.length > 0 })
    return rows
  }

  const openRowMenu = (item: ListItem, at: ContextMenuPlace) => {
    takeForMenu(item)
    setMenu({ at, items: rowMenuItems(item) })
  }

  const filterOpen = menu?.from === 'filter'
  const filterOpener = useOpenerPress(filterOpen)
  const openFilterMenu = (e: ReactMouseEvent<HTMLButtonElement>) => {
    if (filterOpener.closes(e)) return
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
    setMenu({ from: 'filter', at: { rect: { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom } }, items: checks })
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
      //   as soon as it is shown; unverified in WebView2 (QA, live).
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
    // A held Enter auto-repeats: only a fresh press opens — the Enter that ends a name field hands the focus here, and its repeat
    //   would open the item under its old name while the rename is answered. Same rule as the skill Files list.
    else if (e.key === 'Enter' && at >= 0) {
      if (!e.repeat) open(items[at])
    }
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
    <div ref={rootRef} className="flex h-full min-h-0 flex-col gap-2">
      {/* In a narrow pane the search goes under the filter: beside it, the pill would have no room for its text. */}
      <div className="flex shrink-0 flex-wrap items-center gap-2">
        {/* Filled while a filter is on, as Chrome's filter chips. */}
        <Chip
          aria-haspopup="menu"
          aria-expanded={filterOpen}
          selected={view.filter.length > 0 || undefined}
          onPointerDown={filterOpener.onPointerDown}
          onClick={openFilterMenu}
        >
          {t('libraryList.filter')}
          <ChevronDown aria-hidden="true" />
        </Chip>
        <div className="max-w-[680px] min-w-0 flex-[1_1_140px]">
          <SearchField
            ref={searchRef}
            label={t('libraryList.search')}
            value={query}
            onChange={setQuery}
            onKeyDown={e => {
              if (e.key === 'Escape') setQuery('')
            }}
          />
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
              <span className="min-w-0 flex-1 wrap-anywhere whitespace-pre-line">{notice}</span>
              <IconButton small label={t('libraryList.dismiss')} onClick={() => setNotice(null)}>
                <X aria-hidden="true" />
              </IconButton>
            </p>
          )}
          {list.error && (
            <p data-library-list-read-failure="" className="m-0 shrink-0 text-muted wrap-anywhere">
              {t('libraryList.readFailed', { err: readErrorText(list.error) })}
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
        onEditDraft={(path, draft) => setEditing(e => (e !== null && e.item.path === path ? { ...e, draft } : e))}
        onRowClick={onRowClick}
        onRowDoubleClick={open}
        onRowContextMenu={(item, e) => openRowMenu(item, { x: e.clientX, y: e.clientY })}
        rowMenuItems={rowMenuItems}
        onRowMenuOpen={takeForMenu}
        onBackgroundClick={() => {
          if (view.selection.length > 0) select([])
        }}
        onBackgroundContextMenu={e => openBackgroundMenu({ x: e.clientX, y: e.clientY })}
        onKeyDown={onListKey}
        onLocation={target => viewWrite('libraryView.navigate', actions.navigate(target))}
        emptyLine={emptyLine}
        unsaved={path => unsavedKeys.has(pathKey(path))}
      />
      {menu && <ContextMenu {...menu.at} items={menu.items} onClose={() => setMenu(null)} markerPrefix="library-list-menu" />}
    </div>
  )
}
