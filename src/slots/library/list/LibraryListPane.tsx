// The library slot's centre pane: the current folder's items — or a search's hits over it and its subfolders — with the filter and
//   the search box above them (PRD R12 · R13). Sort, filter, selection and the folder are the number's view state in the shell: a
//   gesture is a `libraryView.*` write (`actions`) and the list redraws from the shell's notice. The search text is not view state.
// Each gesture's LLM path: navigate / select / setLayout / back / forward = the shell bus commands `libraryView.*`; New = the daemon's
//   `library.newFolder` / `library.newFile`, the name edit after it, F2's and the menu's = `library.rename`, Del and the menu's Delete =
//   `library.delete` (seen first with `library.deletePlan`, as the question here shows it), Refresh = `library.refresh`, search =
//   `library.list {folder, query}`, "Show in reference graph" = `referenceGraph.show {item}` (its own group before Refresh, on item
//   rows only — a plain folder is no graph node); a double-click's open is the screen-only `os_open_path` (ADR-0496).
// ADR-0428

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent } from 'react'
import { flushSync } from 'react-dom'
import { ChevronDown, X } from 'lucide-react'

import { agentClient } from '../../../api/clientFactory'
import { openPath } from '../../../api/localOs'
import { LIBRARY_SLOT_ATTR } from '../../../commands/focusScope'
import { graphFailureText, isGraphItemKind, showInReferenceGraph } from '../../../commands/referenceGraphCommands'
import { IconButton } from '../../../components/ui/Button'
import { Chip } from '../../../components/ui/Chip'
import { useConfirm, type ConfirmAnswer, type ConfirmOptions } from '../../../components/ui/ConfirmDialog'
import { modalOpen } from '../../../components/ui/modalStack'
import { focusOnBody, returnFocus } from '../../../components/ui/returnFocus'
import { onScrollbar } from '../../../components/ui/scrollbarPress'
import { useTabShown } from '../../../components/ui/tabShown'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../../../components/ui/ContextMenu'
import { SearchField } from '../../../components/ui/Field'
import { FIELD_ERROR_BOX_ATTR } from '../../../components/ui/FieldErrorBox'
import { useOpenerPress } from '../../../components/ui/openerPress'
import { subscribeBackLayers } from '../../../device/backLayers'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { fireAndForget, reportClickFailure, reportClickLeft } from '../../../commands/dispatch'
import { CommandFailure } from '../../../commands/registry'
import { useKeyLabels, usePlaceChain } from '../../../keymap/labels'
import { topmostOpenPopup } from '../../../keymap/openPopups'
import { isMenuKey } from '../../../lib/contextMenuKey'
import { problemReason } from '../../../lib/launchText'
import { atOrUnder, lastPart, pathKey } from '../../../lib/libraryPath'
import { isNoAnswer } from '../../../lib/refusalCode'
import { useUnsavedKeys, watchDrafts } from '../../../components/preset/draftSummary'
import type { LibrarySortColumn } from '../libraryActions'
import { invalidateLibrary, readErrorText, useLibraryFolders, useLibraryList } from '../libraryQueries'
import { mountStateCue } from '../mountState'
import type { LibraryPaneProps } from '../paneProps'
import { deleteFailureWhy, deleteItems, type DeleteAsk, type DeleteAnswer, type Stayed } from './deleteItems'
import { deleteQuestion, namesLine, type ListedFolder } from './deleteQuestion'
import { attachListKeys, LIBRARY_COMMANDS, registerListCommands, type ListKeyHandlers } from './listCommands'
import {
  BUILTIN_MOUNT,
  changeBlock,
  changesExtension,
  doubleClickAction,
  FILTER_KINDS,
  filterWireKinds,
  listItems,
  nameOnDisk,
  NEW_ITEM_KINDS,
  newItemRow,
  parentFolder,
  rowAfter,
  selectionKind,
  sortItems,
  toggledFilter,
  type FilterKind,
  type ListItem,
  type NewItemKind,
} from './listRows'
import ListTable from './ListTable'
import { createNewItem, isStaleGeneration, renameFailureWhy, renameItem } from './newItem'
import { watchPresses, type PressWatch } from './pressWatch'
import { extensionQuestion, referencesQuestion } from './renameQuestions'
import { restoreDeletedDefaults, restoreDeletedNotice } from '../tree/mountActions'
import './libraryList.css'

// T-110: the ⟳ delay — a read answered sooner shows no cue.
export const INDEXING_CUE_DELAY_MS = 300
/** A question that comes later than this after the person's press is one nobody waits for (ADR-0547 decision 2). */
const LATE_ANSWER_MS = 1000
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

/**
 * An open name field: its row, the mounts' generation as it opened (after New, the one the item was made under), and a refused rename to
 * show. `made` = New's: its row is drawn also while the list does not show it. `was` = the path its row had until a rename that went
 * through while the field was open: the row stands there until the list answers with the new one. `byPerson` = a person opened it or has
 * the focus in it; an agent's own takes no focus. `left` = a press elsewhere left the field, which is gone; its row stands and what was typed
 * waits until that press, and what it opened, is over — the value is the selection as the press began.
 */
interface NameEdit {
  item: ListItem
  made: boolean
  was?: string
  byPerson: boolean
  generation: bigint
  draft: string
  error: string | null
  left?: string[]
}

/**
 * The one New or rename in progress (`nameFlow` below). `folder` = where the list must stay for it: the folder it started in, for New
 * then the one it goes to. `phase`: the item is being made · its name field is open · the name typed there with Enter awaits its rename's
 * answer, a question about it included.
 */
interface NameFlow {
  folder: string | null
  phase: 'creating' | 'editing' | 'renaming'
  /** Still the event that opened its field: the keymap's listener may run before this pane's, which then sees the same F2. */
  opening?: boolean
}

/** A delete the person started: all of it is as it was at that press, and nothing changes it afterwards. */
interface DeleteAct {
  /** What is to go: the chosen rows the list showed. */
  items: ListItem[]
  /** Every row the list showed, for the focus after it. */
  rows: string[]
  /** The whole selection and the focused row, to tell whether somebody has gone on meanwhile. */
  selection: string[]
  focused: string | null
  folder: string | null
  generation: bigint
  daemonId: string | null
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
  /** The item whose name field is open. */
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
   * The one owner of the New or rename in progress, until its name is settled — `editing` is set only while it is.
   * ★What is typed is sent only by the person's own act★: Enter in the field, a key pressed in it that takes the focus elsewhere (Tab,
   * Ctrl+F), a press elsewhere. A focus taken by anything else (a dialog, a command of an agent, another window) leaves the field open as
   * it is, and a field whose row is gone sends nothing. A press on a scroll bar is not elsewhere: it leaves the focus in the field.
   * ★What a press starts waits for its end★ (`pressWatch.ts`): a question or a row that moves before its click would take the click away. When the
   * click opened a menu or a dialog, until that is closed too (VS Code's `inlineEditInputBox.ts` waits for the field's menu): a question
   * would close the menu, and the rename takes a row's own menu away with the row.
   * ★That press or key can take the pane from the screen★ — another tab, a closed slot — also before the press ends: the name is sent all the same.
   * With the tab hidden its question comes over the tab shown then; with the pane gone nobody can ask, and it is told that nothing was
   * renamed (`tell`). A tab an agent hid keeps the field, for the return: what the person does in another tab is not about it.
   * Ended by: a newer one, the list showing another folder than the flow's, leaving the name field (Esc, or those acts), a no to its
   * question, and any press or key in the window while the item is being made, while its field is not drawn, or while its Enter's rename
   * awaits the answer — none of them under a dialog. Once ended, an item made stays made but no name field opens or reopens for it,
   * nothing of it takes the focus or the selection from something newer, and a refused rename goes to the notice line instead.
   */
  const nameFlow = useRef<NameFlow | null>(null)
  const editingNow = useRef(editing)
  editingNow.current = editing
  const mounted = useRef(false)
  const tabShown = useRef(true)
  tabShown.current = useTabShown()
  const presses = useRef<PressWatch | null>(null)
  /** The press under way that may leave the field, as it began: `hadFocus` = the field had the focus. */
  const leavingPress = useRef<{ hadFocus: boolean; touch: boolean; clicked: boolean; chosen: string[] } | null>(null)
  /**
   * The key pressed last in the field may move the focus out of it: during its own event, and for a key the keymap took until the person's next
   * act, since its command can act later (another tab, a closed slot, F6 out of a slot that fills the tab).
   */
  const leavingKey = useRef(false)
  /** The key under way ran a command of this pane that is over with it (F5). */
  const ownKey = useRef(false)
  /** How many times a person came to name an item here (`personNames`): a delete that waits tells by it whether they did since. */
  const namings = useRef(0)
  const setField = (edit: NameEdit | null) => {
    if (edit?.byPerson && editingNow.current?.byPerson !== true) namings.current += 1
    // For the rest of this event too: a key that ended one field may open the next before a render.
    editingNow.current = edit
    setEditing(edit)
  }
  const endNameFlow = () => {
    nameFlow.current = null
    setField(null)
  }
  const nameField = () => rootRef.current?.querySelector<HTMLInputElement>('[data-library-name-field]') ?? null
  const finishEditNow = useRef<(path: string, typedName: string | null, byEnter: boolean) => void>(() => {})
  /** Sends the name a press left waiting, if there is one. */
  const finishLeft = () => {
    const edit = editingNow.current
    if (edit?.left !== undefined) finishEditNow.current(edit.item.path, edit.draft, false)
  }
  useEffect(() => {
    mounted.current = true
    /** The flow a press or key may end or leave now; `null` = none, or it is not touched by one. */
    const flowInReach = () => {
      const flow = nameFlow.current
      if (flow === null || flow.opening || modalOpen() || editingNow.current?.left !== undefined) return null
      return flow.phase === 'editing' && !tabShown.current ? null : flow
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || NON_ACTION_KEYS.has(e.key)) return
      const flow = flowInReach()
      if (flow === null) return
      const field = nameField()
      if (flow.phase !== 'editing' || field === null) {
        endNameFlow()
        return
      }
      const taken = e.defaultPrevented && !ownKey.current
      leavingKey.current = field.contains(e.target as Node)
      if (!leavingKey.current) return
      setTimeout(() => {
        if (!taken) leavingKey.current = false
        // ADR-0569: a Tab with nothing after the field to go to.
        if (mounted.current && tabShown.current && focusOnBody()) returnFocus(null, null, listBody)
      }, 0)
    }
    /** Takes the field away if the focus has gone from it; its row stands. */
    const closeLeft = (chosen: string[]) => {
      const edit = editingNow.current
      if (edit === null || edit.left !== undefined) return
      const field = nameField()
      if (field === null) endNameFlow()
      // Hidden, it has yet to lose the focus: the browser takes it with the next frame.
      else if (field !== document.activeElement || !tabShown.current) flushSync(() => setField({ ...edit, left: chosen }))
    }
    /** Sends the name a press left once no menu, popup or dialog is open. */
    const finishSoon = () => {
      // One that goes is told while it is still listed, so it is asked for in the task after: gone from the page then.
      if (!modalOpen() && topmostOpenPopup()?.element.isConnected !== true) {
        finishLeft()
        return
      }
      const off = subscribeBackLayers(() => {
        off()
        // After the event that closed it: a menu's row acts first, and a press beside the menu is a press of its own.
        setTimeout(() => void watch.idle().then(finishSoon), 0)
      })
    }
    const watch = watchPresses({
      onStart: e => {
        leavingPress.current = null
        const flow = flowInReach()
        if (flow === null) return
        leavingKey.current = false
        const field = nameField()
        if (flow.phase !== 'editing' || field === null) {
          endNameFlow()
          return
        }
        const target = e.target as Element
        if (field.contains(target) || target.closest?.(`[${FIELD_ERROR_BOX_ATTR}]`) || onScrollbar(e)) return
        const touch = (e as Partial<PointerEvent>).pointerType === 'touch'
        leavingPress.current = { hadFocus: field === document.activeElement, touch, clicked: false, chosen: selectionNow() }
      },
      onClick: () => {
        const press = leavingPress.current
        if (press === null) return
        press.clicked = true
        // Before the click's own handlers: a finger's tap that ended a name edit opens nothing (`pressDismissed`, ui-rules R43).
        closeLeft(press.chosen)
      },
      onEnd: () => {
        const press = leavingPress.current
        leavingPress.current = null
        if (press === null) return
        // A finger lifted from a field without the focus: whether that was a tap is told by the click still to come.
        if (press.hadFocus || press.clicked || !press.touch) closeLeft(press.chosen)
        if (editingNow.current?.left !== undefined) finishSoon()
      },
    })
    presses.current = watch
    // The list's own box would take the focus: its scroll bar is used with the focus where it is, as an input keeps it in a browser.
    const keepFocus = (e: MouseEvent) => {
      const field = nameField()
      if (field !== null && field === document.activeElement && !modalOpen() && onScrollbar(e)) e.preventDefault()
    }
    window.addEventListener('mousedown', keepFocus, true)
    window.addEventListener('keydown', onKey, true)
    return () => {
      mounted.current = false
      const edit = editingNow.current
      if (edit !== null && edit.left === undefined && (leavingPress.current !== null || leavingKey.current)) {
        setField({ ...edit, left: leavingPress.current?.chosen ?? selectionNow() })
      }
      finishLeft()
      nameFlow.current = null
      watch.stop()
      window.removeEventListener('mousedown', keepFocus, true)
      window.removeEventListener('keydown', onKey, true)
    }
  }, [])

  // A search belongs to the folder it was typed in (PRD R12 — it never grows the history either).
  const focusedNow = useRef(focused)
  focusedNow.current = focused
  useEffect(() => {
    setQuery('')
    if (nameFlow.current !== null && nameFlow.current.folder !== folder) {
      finishLeft()
      endNameFlow()
    }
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
    const made = editing?.made ? editing.item : null
    // The renamed row of an open field, under its new path at once: the field would go with the old row and come back with the new one.
    const moved = editing?.was !== undefined && !listed.some(i => i.path === editing.item.path) ? editing : null
    const rows = moved === null ? listed : listed.map(i => (i.path === moved.was ? moved.item : i))
    const pinned = made !== null && term === null && parentFolder(made.path) === folder && !listed.some(i => i.path === made.path)
    return sortItems(pinned ? [...rows, made] : rows, sortColumn, view.sort_descending, folder === null && term === null)
  }, [listed, sortColumn, view.sort_descending, folder, term, editing])
  const itemsNow = useRef(items)
  itemsNow.current = items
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
  /** What a delete would do is being read. */
  const [planning, setPlanning] = useState(false)
  const indexing = useDelayedFlag(list.isFetching || folders.isFetching || planning, INDEXING_CUE_DELAY_MS)
  const title = t('slot.libraryTitle', { number: String(number) })

  /** Logs a failed gesture and shows `line` with the failure's text. */
  const fail = (what: string, line: (err: string) => string) => (e: unknown) => {
    console.error(`[LibraryListPane] ${what} failed: ${String(e)}`)
    setNotice(line(e instanceof Error ? e.message : String(e)))
  }
  const viewWrite = (what: string, done: Promise<unknown>) => {
    done.catch(fail(what, err => t('libraryList.viewFailed', { err })))
  }
  /** How many times the person had the list go to another folder; it is there once the shell has answered. */
  const goings = useRef(0)
  const goTo = (target: string | null) => {
    goings.current += 1
    viewWrite('libraryView.navigate', actions.navigate(target))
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
    if (action === 'enter') goTo(item.path)
    else if (action === 'open') {
      openPath({ path: item.path, skill_folder: null }).catch(fail('os_open_path', err => t('libraryList.openFailed', { name: item.name, err })))
    }
  }

  const goUp = () => {
    if (folder !== null) goTo(parentFolder(folder))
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

  // F5, Ctrl+F, F2 and Del reach the list through the slot's key commands.
  const keys = useRef<ListKeyHandlers>({ refresh, find: () => {}, rename: () => false, delete: () => false })
  keys.current = {
    refresh,
    rename: (path, byPerson) => startRename(path, byPerson),
    delete: paths => startDelete(paths),
    find: () => {
      searchRef.current?.focus()
      searchRef.current?.select()
    },
  }
  useEffect(() => {
    const slot = rootRef.current?.closest(`[${LIBRARY_SLOT_ATTR}]`)
    if (!slot) return
    return attachListKeys(slot, {
      refresh: () => {
        // For the rest of the key's event: this pane hears it after the keymap.
        ownKey.current = true
        setTimeout(() => {
          ownKey.current = false
        }, 0)
        keys.current.refresh()
      },
      find: () => keys.current.find(),
      rename: (path, byPerson) => keys.current.rename(path, byPerson),
      delete: paths => keys.current.delete(paths),
    })
  }, [])

  /**
   * Makes `kind` in `target` as the new `nameFlow`; an item made in another folder (a folder row's menu) takes the list there for
   * its name field. The create and the later rename carry one mounts' generation — the status read's, or a fresh status read when
   * none has answered yet.
   */
  const create = (kind: NewItemKind, target: string) => {
    const startedIn = folder
    const known = status.data?.root_generation
    const taken = target === folder && list.data ? [...list.data.rows, ...list.data.folders].map(row => lastPart(row.path)) : []
    finishLeft()
    endNameFlow()
    const flow: NameFlow = { folder: startedIn, phase: 'creating' }
    nameFlow.current = flow
    namings.current += 1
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
          setField({ item: newItemRow(path, kind), made: true, byPerson: true, generation, draft: path.slice(path.lastIndexOf('/') + 1), error: null })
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

  const listBody = () => rootRef.current?.querySelector<HTMLElement>('[data-library-list-body]') ?? null
  const { ask, dialog } = useConfirm({ fallback: listBody })

  /** Nothing comes up and no row moves under a press (`nameFlow`), also one that began while an answer was on its way. */
  const unpressed = () => presses.current?.idle()

  /** Asks over whatever this window shows once no press is under way, with `options` as of then; `null` = the pane is gone, so nobody can be asked. */
  const question = async (options: () => ConfirmOptions): Promise<ConfirmAnswer | null> => {
    await unpressed()
    if (!mounted.current) return null
    const had = document.activeElement
    const answer = await ask(options())
    // Its own return gives no focus while this tab is hidden (`useDialogReturn.ts`): the tab shown over it had it (ui-rules R45).
    if (!tabShown.current && !rootRef.current?.contains(had)) {
      setTimeout(() => {
        if (focusOnBody()) returnFocus(had, null)
      }, 0)
    }
    return answer
  }

  /** A person names an item in this list: it is being made, its field is open with their focus or text in it, or its rename is not answered. */
  const personNames = () => nameFlow.current !== null && (nameFlow.current.phase !== 'editing' || editingNow.current?.byPerson === true)

  /**
   * Opens the name field on the row at `path`, absent = the focused one, and leaves the selection as it is; `false` = the list shows no
   * such row, or it keeps its name. A person's field that is still open gets the focus back instead: nothing typed is lost or sent. The same
   * for the row whose name a press left waiting (its own menu, opened by that press).
   * `byPerson` false = an agent: neither the focus nor the focused row moves, and what the person has in progress is not touched — it is
   * refused with the reason.
   */
  const startRename = (path: string | undefined, byPerson: boolean): boolean => {
    const refuse = (message: string) => new CommandFailure('CONFLICT', `[${LIBRARY_COMMANDS.rename}] ${message}`)
    const open = editingNow.current
    if (!byPerson && personNames()) throw refuse('a person is naming an item in this list; call again once that is done')
    const item = items.find(i => i.path === (path ?? focused))
    const field = nameField()
    if (byPerson && field !== null && (open?.byPerson || open?.item.path === item?.path)) {
      field.focus()
      return true
    }
    if (open?.left !== undefined) {
      if (byPerson && open.item.path === item?.path) {
        listBody()?.focus()
        setField({ ...open, left: undefined })
        return true
      }
      finishLeft()
    }
    if (item === undefined || changeBlock(item) !== null) return false
    // ADR-0581: the rename goes under the generation the person sees now, or not at all.
    const generation = status.data?.root_generation
    if (generation === undefined) {
      if (!byPerson) throw refuse('the library status is not read yet; call again in a moment')
      setNotice(t('libraryList.renameFailed', { name: nameOnDisk(item), err: t('libraryMount.unavailable') }))
      return false
    }
    const flow: NameFlow = { folder, phase: 'editing', opening: true }
    nameFlow.current = flow
    setTimeout(() => {
      flow.opening = false
    }, 0)
    if (byPerson) {
      setNotice(null)
      setFocused(item.path)
      // The field takes the focus from the list alone.
      listBody()?.focus()
    }
    setField({ item, made: false, byPerson, generation, draft: nameOnDisk(item), error: null })
    return true
  }

  /** The focus left the field at `path`, which stays open unless the person left it (`nameFlow`). */
  const leaveEdit = (path: string, typedName: string) => {
    // A press deals with it once it is over.
    if (leavingPress.current !== null) return
    // A dialog the key opened gives the focus back.
    if (modalOpen()) return
    if (leavingKey.current) {
      finishEdit(path, typedName, false)
      return
    }
    // A key's command may have moved the focus before this pane saw the key: the keymap listens first.
    setTimeout(() => {
      if (leavingKey.current && nameField() !== document.activeElement) finishEditNow.current(path, typedName, false)
    }, 0)
  }

  /** The renames under way by the path they started from; each answers the item as it is after it. */
  const moving = useRef(new Map<string, Promise<ListItem>>())

  /**
   * Ends the name field (`byEnter` false = Esc, or it was left). Only an Enter keeps the `nameFlow` while its rename is
   * answered, so a refusal can open the field again with what was typed and the refusal under it — while its row is still shown;
   * otherwise the refusal goes to the notice line. Enter and Esc hand the focus to the list, whose focused row is the item — the
   * field going leaves it on <body> otherwise.
   */
  // ADR-0581
  const finishEdit = (path: string, typedName: string | null, byEnter: boolean) => {
    const edit = editingNow.current
    // The late blur of a field that ended already.
    if (edit === null || edit.item.path !== path) return
    const flow = nameFlow.current
    setField(null)
    if (byEnter || typedName === null) listBody()?.focus()
    const name = typedName?.trim() ?? ''
    // The name as it was, with spaces of its own at the ends too, is no new one.
    const old = nameOnDisk(edit.item)
    const renaming = name !== '' && typedName !== old && name !== old
    if (flow !== null) {
      if (renaming && byEnter) flow.phase = 'renaming'
      else nameFlow.current = null
    }
    if (!renaming) return
    const chosen = edit.left ?? selectionNow()
    const send = (item: ListItem) =>
      rename({ ...edit, item }, name, byEnter ? flow : null, chosen.map(at => (at === path ? item.path : at)))
    // The item's last rename is not answered yet: this one goes to where that one leaves it.
    const before = moving.current.get(path)
    const moved = before === undefined ? send(edit.item) : before.then(send)
    moving.current.set(path, moved)
    void moved.then(() => {
      if (moving.current.get(path) === moved) moving.current.delete(path)
    })
  }

  const selectionNow = () => pending.current ?? viewSelectionNow.current

  const renameFailedText = (from: string, name: string, e: unknown) =>
    isNoAnswer(e) ? t('pcLink.noAnswerName') : t('libraryList.renameFailed', { name: from, err: renameFailureWhy(e, name) })

  /**
   * That `from` was not renamed, on a band of the window: the pane is not on the screen (failure reporting rule a). `why` null = no
   * answer came. `e` is for the log.
   */
  const tell = (from: string, why: string | null, e: unknown) =>
    reportClickFailure(LIBRARY_COMMANDS.rename, e, '', why === null ? null : `${from}: ${why}`)

  /**
   * Renames the item of `edit` to `name`, asking first where it must, and answers the item as it is then; never rejects. `flow` = the
   * Enter's, `null` = the field was left. `chosen` = the selection as the name was sent.
   */
  const rename = async (edit: NameEdit, name: string, flow: NameFlow | null, chosen: string[]): Promise<ListItem> => {
    const path = edit.item.path
    const from = nameOnDisk(edit.item)
    const rows = itemsNow.current.map(i => i.path)
    // A row only its field kept drawn (left out by the filter, or not listed yet) went with the field: opening it brings the row back.
    const pinned = edit.made && !listedNow.current.some(i => i.path === path)
    const settle = () => {
      if (flow !== null && nameFlow.current === flow) nameFlow.current = null
    }
    const asked = async (options: ConfirmOptions): Promise<ConfirmAnswer> => {
      const answer = await question(() => options)
      if (answer === null) tell(from, t('libraryList.notAsked'), new Error(`no answer to its question: ${path}`))
      return answer ?? 'cancel'
    }
    try {
      if (name === from) {
        settle()
        return edit.item
      }
      if (changesExtension(edit.item, name)) {
        // The key that took the focus out of the field has yet to put it somewhere: a dialog opened now would find it nowhere.
        if (flow === null) await new Promise(resolve => setTimeout(resolve, 0))
        if ((await asked(extensionQuestion(from, name))) !== 'confirm') {
          settle()
          return edit.item
        }
      }
      const renamed = await renameItem(edit.item, name, edit.generation, daemonId, async references => {
        const answer = await asked(referencesQuestion(path, name, references))
        return answer === 'cancel' ? null : answer === 'alternative' ? 'detach' : 'keep'
      })
      await unpressed()
      settle()
      if (renamed === null) return edit.item
      // A name of its own (a skill's) stays as it is until the list answers.
      const item = { ...edit.item, path: renamed.path, name: edit.item.name === from ? name : edit.item.name }
      knownKinds.current.set(renamed.path, selectionKind(edit.item))
      // The rename stands; the person who made it hears what did not follow it (ADR-0525 decision 3 for the drafts).
      if (renamed.left !== null) {
        if (mounted.current && tabShown.current) setNotice(renamed.left)
        else reportClickLeft(LIBRARY_COMMANDS.rename, name, renamed.left)
      }
      if (mounted.current) {
        // The field opened again on the item meanwhile goes on with what is typed in it.
        const open = editingNow.current
        if (open?.item.path === path) setField({ ...open, item, was: path, draft: open.draft === nameOnDisk(open.item) ? name : open.draft })
        // Only where nothing newer took the focus or the selection — and not from a pane gone since (its refs are stale).
        if (focusedNow.current === path) {
          const next = renamed.outside ? rowAfter(rows, path, itemsNow.current.map(i => i.path)) : renamed.path
          setFocused(next)
          anchor.current = next
        }
        const selected = selectionNow()
        // Nothing can show what the library does not have.
        if (renamed.outside) {
          if (selected.includes(path)) select(selected.filter(at => at !== path))
        } else if (sameSet(selected, chosen)) select([renamed.path])
        // The press that left the field chose the renamed row itself.
        else if (selected.includes(path)) select(selected.map(at => (at === path ? renamed.path : at)))
      }
      void invalidateLibrary()
      return item
    } catch (e) {
      console.error(`[LibraryListPane] library.rename failed: ${String(e)}`)
      await unpressed()
      const waiting = flow !== null && nameFlow.current === flow
      const shown = pinned
        ? termNow.current === null && folderNow.current === parentFolder(path)
        : listedNow.current.some(i => i.path === path)
      // ADR-0581: a stale generation ends the edit; the mounts are read anew, for the person's next try.
      const stale = isStaleGeneration(e)
      if (waiting && shown && !stale) {
        flow.phase = 'editing'
        setField({ ...edit, byPerson: true, draft: name, error: renameFailedText(from, name, e) })
      } else {
        settle()
        if (mounted.current && tabShown.current) setNotice(renameFailedText(from, name, e))
        else tell(from, isNoAnswer(e) ? null : renameFailureWhy(e, name), e)
      }
      if (stale) void invalidateLibrary()
      return edit.item
    }
  }
  finishEditNow.current = finishEdit

  /** One delete at a time: from its press until all of it is told. */
  const deleting = useRef(false)
  /** Its question is still to come: what the person presses for it before it shows is not meant for the list. */
  const questionToCome = useRef(false)

  /**
   * Starts the delete of the rows at `paths`, absent = the selected ones, for the person who pressed; `false` = none of them is shown and can be
   * deleted here, or a delete is not over. ★What goes is fixed here★, before anything is awaited (`DeleteAct`).
   * A name half typed in a field still open gets the focus back instead, as with F2: nothing typed is lost or sent, and nothing is deleted. One
   * that a press left waiting is sent first.
   * The list takes the focus, as for a rename: a menu opened by a long press had it in another slot, and the person is here now.
   */
  // ADR-0581
  const startDelete = (paths: string[] | undefined): boolean => {
    if (deleting.current) return false
    const selected = selectionNow()
    const chosen = new Set(paths ?? selected)
    const shown = itemsNow.current
    const chosenItems = shown.filter(item => chosen.has(item.path))
    // With others chosen too, the daemon answers why such a one stays.
    if (chosenItems.every(item => changeBlock(item) !== null)) return false
    const field = nameField()
    if (field !== null && editingNow.current?.byPerson) {
      field.focus()
      return true
    }
    finishLeft()
    if (nameFlow.current !== null) endNameFlow()
    setNotice(null)
    // ADR-0581: under the generation the person sees now, or not at all.
    const generation = status.data?.root_generation
    if (generation === undefined) {
      setNotice(deleteFailedText(chosenItems, folder, t('libraryMount.unavailable')))
      return false
    }
    listBody()?.focus()
    deleting.current = true
    questionToCome.current = true
    void remove({ items: chosenItems, rows: shown.map(item => item.path), selection: selected, focused: focusedNow.current, folder, generation, daemonId }).finally(() => {
      deleting.current = false
      questionToCome.current = false
    })
    return true
  }

  /** `asked` = all the question was about, which decides how each is named (`namesLine`). */
  const deleteFailedText = (items: readonly ListItem[], from: ListedFolder, err: string, asked = items) =>
    items.length === 1
      ? t('libraryList.deleteFailed', { name: namesLine(items, from, asked), err })
      : t('libraryList.deleteFailedMany', { n: String(items.length), err })

  /** Asks about the delete `act`, does it and tells what came of it; never rejects. */
  const remove = async (act: DeleteAct): Promise<void> => {
    /** For `namesLine`: the folder of the press while the list shows it. */
    const listedFolder = (): ListedFolder => (mounted.current && tabShown.current && folderNow.current === act.folder ? act.folder : undefined)
    // The person's last act for it: the press, then each answer.
    let actedAt = performance.now()
    let answered = false
    const named = namings.current
    /** The list as it was at the press is on the screen, and the focus in its slot or nowhere. */
    const isHere = () => {
      if (listedFolder() === undefined) return false
      return focusOnBody() || rootRef.current?.closest(`[${LIBRARY_SLOT_ATTR}]`)?.contains(document.activeElement) === true
    }
    /** The person's own acts since that press — each press of a mouse button, a finger or a key — took them away. */
    let gone = false
    /**
     * Their last act can still do so: a tab, a folder or a slot changes only once the shell has answered. It was a press outside this list or a key
     * that ran a command; one that has the list go elsewhere raises `goings`.
     */
    let leaves = false
    let from = goings.current
    /** Where their last act left them is known. */
    let noted: Promise<void> | null = null
    const tookAway = () => !isHere() && (gone || leaves || goings.current !== from)
    const onAct = (e: Event) => {
      const key = e instanceof KeyboardEvent
      if (key && (e.repeat || NON_ACTION_KEYS.has(e.key))) return
      const target = e.target as Element
      const inside = rootRef.current?.contains(target) === true || target.closest?.('[data-library-list-menu-item]') != null
      const was = isHere()
      gone = tookAway()
      leaves = !inside || (key && e.defaultPrevented && !ownKey.current)
      from = goings.current
      // After the event: it moves the focus, and a tab can go with it. Away already before it, an agent had moved them.
      noted = new Promise(resolve => {
        setTimeout(() => {
          if (isHere()) gone = false
          else if (was) gone = true
          resolve()
        }, 0)
      })
    }
    const acts = ['pointerdown', 'keydown'] as const
    for (const type of acts) window.addEventListener(type, onAct, true)
    /**
     * The person has gone on to something else by an act of their own: another folder, tab or slot, or naming an item, also one they are done
     * with. ★What an agent or the program moved does not count★, whatever else the person did here before it: they asked for this delete and wait
     * for its question, which then comes over whatever is shown.
     */
    const wentOn = () => namings.current !== named || tookAway()
    /** One dialog at a time (settings-ui rule 11), and none over a menu or popup, which it would close: it waits until none is open. */
    const alone = async () => {
      for (await unpressed(); modalOpen() || topmostOpenPopup()?.element.isConnected === true; await unpressed()) {
        await new Promise<void>(resolve => {
          const off = subscribeBackLayers(() => {
            off()
            // One that goes is told while it is still listed, and gives the focus back after that.
            setTimeout(resolve, 0)
          })
        })
      }
    }
    const confirm = async (about: DeleteAsk): Promise<DeleteAnswer> => {
      await alone()
      await noted
      // Later on the person has said yes once and waits for what comes of it, wherever they are.
      if (!answered && wentOn()) return null
      const late = performance.now() - actedAt > LATE_ANSWER_MS
      const answer = await question(() => ({ ...deleteQuestion(about, listedFolder()), appearedByItself: late }))
      questionToCome.current = false
      if (answer === null) throw new Error(t('libraryList.notAsked'))
      actedAt = performance.now()
      answered = true
      return answer === 'cancel' ? null : answer === 'alternative' ? 'detach' : 'delete'
    }
    const onScreen = () => mounted.current && tabShown.current
    const reading = (on: boolean) => {
      setPlanning(on)
      if (on) questionToCome.current = true
    }
    try {
      // A name sent before this comes first. What it moved is not at the path that was chosen any more, and another item can be there by now.
      const moved = new Set<string>()
      while (moving.current.size > 0) {
        for (const [path, renamed] of [...moving.current]) if ((await renamed).path !== path) moved.add(path)
      }
      const items = act.items.filter(item => !moved.has(item.path))
      const away: Stayed[] = act.items.filter(item => moved.has(item.path)).map(item => ({ item, why: t('libraryDetail.whyNotFound') }))
      const done = items.length === 0 ? { gone: [], stayed: [], left: null } : await deleteItems(items, act.generation, act.daemonId, reading, confirm)
      await unpressed()
      if (done === null) return
      const stayed = [...away, ...done.stayed]
      for (const { item, why } of stayed) console.error(`[LibraryListPane] library.delete: ${JSON.stringify(item.path)} stayed: ${why}`)
      if (onScreen()) {
        const lines = [...stayed.map(({ item, why }) => deleteFailedText([item], listedFolder(), why, act.items)), ...(done.left === null ? [] : [done.left])]
        if (lines.length > 0) setNotice(lines.join('\n'))
      } else if (stayed.length > 0) {
        const lines = [...stayed.map(({ item, why }) => `${namesLine([item], undefined, act.items)}: ${why}`), ...(done.left === null ? [] : [done.left])]
        reportClickFailure(LIBRARY_COMMANDS.delete, new Error(`${stayed.length} stayed`), '', lines.join('\n'))
      } else if (done.left !== null) reportClickLeft(LIBRARY_COMMANDS.delete, namesLine(items, undefined), done.left)
      if (mounted.current && done.gone.length > 0) leaveDeleted(act, done.gone, stayed.map(({ item }) => item.path))
      void invalidateLibrary()
    } catch (e) {
      console.error(`[LibraryListPane] library.delete failed: ${String(e)}`)
      await unpressed()
      if (isNoAnswer(e)) {
        if (onScreen()) setNotice(t('libraryList.deleteMayFinish'))
        else reportClickFailure(LIBRARY_COMMANDS.delete, e)
      } else if (onScreen()) setNotice(deleteFailedText(act.items, listedFolder(), deleteFailureWhy(e)))
      else reportClickFailure(LIBRARY_COMMANDS.delete, e, '', `${namesLine(act.items, undefined)}: ${deleteFailureWhy(e)}`)
      // The mounts and the list are read anew, for the person's next try.
      void invalidateLibrary()
    } finally {
      for (const type of acts) window.removeEventListener(type, onAct, true)
    }
  }

  /**
   * After a delete: what stayed is selected, with nothing left behind the next row (VS Code, `AgentList.tsx`) — unless somebody chose something else
   * meanwhile, which keeps all but what went.
   */
  const leaveDeleted = (act: DeleteAct, gone: string[], stayed: string[]) => {
    const isGone = (path: string) => gone.some(at => atOrUnder(path, at))
    const shown = itemsNow.current.map(item => item.path).filter(path => !isGone(path))
    const from = act.focused !== null && isGone(act.focused) ? act.focused : act.rows.filter(isGone).pop()
    const next = stayed.find(path => shown.includes(path)) ?? (from === undefined ? null : rowAfter(act.rows, from, shown))
    const at = focusedNow.current
    if (at === act.focused || (at !== null && isGone(at))) {
      setFocused(next)
      anchor.current = next
    }
    const selected = selectionNow()
    if (sameSet(selected, act.selection)) select(stayed.length > 0 ? stayed : next === null ? [] : [next])
    else if (selected.some(isGone)) select(selected.filter(path => !isGone(path)))
  }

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

  /** What the open row menu's Delete is about, fixed as the menu opened: its row, or the selection it stood in. */
  const menuTakes = useRef<{ row: string; paths: string[] } | null>(null)

  /** A row whose menu opens is the focused one, and selected unless it is in the selection already. */
  const takeForMenu = (item: ListItem) => {
    setFocused(item.path)
    const selected = new Set(selectionNow())
    const inIt = selected.has(item.path)
    menuTakes.current = { row: item.path, paths: inIt ? items.map(i => i.path).filter(path => selected.has(path)) : [item.path] }
    if (inIt) return
    anchor.current = item.path
    select([item.path])
  }

  const labels = useKeyLabels()
  const rowsPlace = usePlaceChain(rootRef, listBody)
  const renameKey = labels(LIBRARY_COMMANDS.rename, rowsPlace) ?? undefined
  const deleteKey = labels(LIBRARY_COMMANDS.delete, rowsPlace) ?? undefined

  /** "Rename" and "Delete" of a row, both dimmed with the reason where the list can do neither. */
  const changeRows = (item: ListItem, separatorBefore: boolean): ContextMenuItem[] => {
    const block = changeBlock(item)
    const dimmed = (builtin: string, inTree: string) => {
      if (block === null) return {}
      const reason = block === 'link' && item.problem !== null ? problemReason(item.problem) : block === 'builtin' ? builtin : inTree
      return { disabled: true, disabledReason: reason }
    }
    return [
      {
        id: 'rename',
        label: t('libraryList.rename'),
        separatorBefore,
        ...dimmed(t('libraryList.renameBuiltin'), t('libraryList.renameInTree')),
        keyLabel: renameKey,
        onSelect: () => fireAndForget(LIBRARY_COMMANDS.rename, { number, path: item.path }),
      },
      {
        id: 'delete',
        label: t('libraryList.delete'),
        danger: true,
        ...dimmed(t('libraryList.deleteBuiltin'), t('libraryList.deleteInTree')),
        keyLabel: deleteKey,
        onSelect: () => {
          const takes = menuTakes.current
          fireAndForget(LIBRARY_COMMANDS.delete, { number, paths: takes?.row === item.path ? takes.paths : [item.path] })
        },
      },
    ]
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
    rows.push(...changeRows(item, rows.length > 0))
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
    // While a delete's question is to come, Enter is pressed for that.
    else if (e.key === 'Enter' && at >= 0) {
      if (!e.repeat && !questionToCome.current) open(items[at])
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
            {t(planning ? 'libraryList.deletePreparing' : 'libraryList.indexing')}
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
        editing={editing && editing.left === undefined ? { path: editing.item.path, draft: editing.draft, error: editing.error, takesFocus: editing.byPerson } : null}
        onEditDone={(path, name) => finishEdit(path, name, name !== null)}
        onEditLeft={leaveEdit}
        onEditFocused={path => {
          const edit = editingNow.current
          if (edit !== null && edit.item.path === path && !edit.byPerson) setField({ ...edit, byPerson: true })
        }}
        onEditDraft={(path, draft) => setEditing(e => (e !== null && e.item.path === path ? { ...e, draft, error: null } : e))}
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
        onLocation={goTo}
        emptyLine={emptyLine}
        unsaved={path => unsavedKeys.has(pathKey(path))}
      />
      {menu && <ContextMenu {...menu.at} items={menu.items} onClose={() => setMenu(null)} markerPrefix="library-list-menu" />}
      {dialog}
    </div>
  )
}
