// The library slot's left pane: the head (`▾ Library n` — collapses the tree, shared by Library 1–4 as `library` — with "N unsaved ▾"
//   (`UnsavedDrafts`), Add folder…, Refresh and 「…」 holding ☑ Show built-in, PRD R11 · SD40), then the mounts and the folders in them as one tree.
// Rows: the user mounts in the daemon's order, then the built-in mount with its own icon and no separator, shown unless this number
//   hides it (`show_builtin`, PRD R43); a mount that cannot be used stays, in the warning colour with ⚠, a short label and the
//   reason as its tooltip (R8 — no grey). Pressing a row shows that folder (`libraryView.navigate`); opening or closing one writes
//   the number's `expanded` (`libraryView.setLayout`). The shell's notice is the authority for both (`MountTree` keeps
//   react-arborist's own open set to it). Renaming or removing the mount being shown moves the view with it.
// Mount actions are the daemon's mount commands (`mountActions.ts`). Remove asks first through the shared confirmation (hide id
//   `mount-remove`) — a ⚠ mount goes at once (SD2); the built-in mount has none of them. A failure shows in the line under the head.
// A skill or hook folder's row menu adds "Show in reference graph" (`referenceGraph.show {item}`) in its own group before Refresh;
//   a plain folder and a mount are no graph node, so theirs has none (PRD OD6, main's default Q10).
// ADR-0428

import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from 'react'
import { ChevronDown, ChevronRight, Ellipsis, FolderPlus, FolderRoot, PackageOpen, RefreshCw, X } from 'lucide-react'
import { Tree, type NodeApi, type NodeRendererProps, type TreeApi } from 'react-arborist'

import { pickFolder } from '../../../api/localOs'
import { graphFailureText, showInReferenceGraph } from '../../../commands/referenceGraphCommands'
import { Button, IconButton } from '../../../components/ui/Button'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../../../components/ui/ContextMenu'
import { useConfirm } from '../../../components/ui/ConfirmDialog'
import { useOpenerPress } from '../../../components/ui/openerPress'
import { RowMenu } from '../../../components/ui/RowMenu'
import { focusOnBody } from '../../../components/ui/returnFocus'
import { SectionHead } from '../../../components/ui/SectionHead'
import { useDialogReturn } from '../../../components/ui/useDialogReturn'
import { useRowHeight } from '../../../device/pointer'
import { t } from '../../../i18n'
import { isMenuKey } from '../../../lib/contextMenuKey'
import { EMPTY_TEXT } from '../emptyLook'
import { kindIcon } from '../kindIcon'
import { readErrorText, useLibraryFolders } from '../libraryQueries'
import { useLibraryCollapse } from '../libraryViewStore'
import { mountStateCue } from '../mountState'
import type { LibraryPaneProps } from '../paneProps'
import {
  addMount,
  mountChangeFailureText,
  mountFailureText,
  refreshLibrary,
  relocateMount,
  removeMount,
  renameMount,
  restoreDeletedDefaults,
  restoreDeletedNotice,
  type RenameAsk,
} from './mountActions'
import { MountNamePrompt } from './MountNamePrompt'
import UnsavedDrafts from './UnsavedDrafts'
import { RenamePlanBody } from './RenamePlanBody'
import { buildTree, inMount, renamedPath, sameIds, withExpanded, type MountStatusRow, type TreeRow } from './treeModel'

/** The `libraryView.setCollapse` id of the tree head — one open state for Library 1–4. */
export const TREE_HEAD_COLLAPSE_ID = 'library'

// ADR-0546: the list's row height, so the two panes read as one page; a level's indent is that of Chrome's bookmarks manager.
const ROW_HEIGHT = 36
const INDENT = 15

/** `from` = the button it hangs on; absent = a right-click or the Menu key opened it. */
type Menu = { from?: 'more'; at: ContextMenuPlace; items: ContextMenuItem[] }
type Prompt = { kind: 'add'; path: string } | { kind: 'rename'; mount: string }
type Alert = { text: string; detail?: string }

interface RowHandlers {
  folder: string | null
  onMenu: (e: ReactMouseEvent, row: TreeRow) => void
  /** The items of a row's right-click menu — its ⋮ button opens the same ones (ui-rules R34). */
  menuItems: (row: TreeRow) => ContextMenuItem[]
}

const RowContext = createContext<RowHandlers | null>(null)

export default function LibraryTreePane({ number, view, status, actions }: LibraryPaneProps) {
  const folders = useLibraryFolders()
  const headOpen = useLibraryCollapse()[TREE_HEAD_COLLAPSE_ID] ?? true
  const rootRef = useRef<HTMLDivElement>(null)
  const treeEl = () => rootRef.current?.querySelector<HTMLElement>('[role="tree"]') ?? null
  const { ask, dialog } = useConfirm({ fallback: treeEl })
  const [menu, setMenu] = useState<Menu | null>(null)
  const [prompt, setPrompt] = useState<Prompt | null>(null)
  useDialogReturn(prompt !== null, { fallback: treeEl })
  const [alert, setAlert] = useState<Alert | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  // A rename or remove settles after the shell's notices may have moved the view on.
  const viewRef = useRef(view)
  viewRef.current = view

  const mounts = status.data?.mounts ?? []
  const rows = buildTree(mounts, folders.data?.folders ?? [], view.show_builtin)
  const hasUserMount = mounts.some(m => !m.builtin)

  const shown = (done: Promise<unknown>) => {
    done.catch((e: unknown) => setAlert({ text: mountChangeFailureText(e) }))
  }

  const refresh = (folder: string | null) => {
    setRefreshing(true)
    setAlert(null)
    refreshLibrary(folder)
      .then(
        answer => {
          if (answer.errors.length > 0) {
            setAlert({
              text: t('libraryTree.refreshErrors', { count: String(answer.errors.length) }),
              detail: answer.errors.map(e => (e.path ? `${e.path}: ${e.why}` : e.why)).join('\n'),
            })
          }
        },
        (e: unknown) => setAlert({ text: mountFailureText(e) }),
      )
      .finally(() => setRefreshing(false))
  }

  // ADR-0515 decision 4: what it did not copy back is told here, also when it copied others (`restoreDeletedNotice`).
  const restoreDeleted = () => {
    setAlert(null)
    restoreDeletedDefaults().then(
      answer => {
        const notice = restoreDeletedNotice(answer)
        if (notice !== null) setAlert(notice)
      },
      (e: unknown) => setAlert({ text: mountChangeFailureText(e) }),
    )
  }

  const addFolder = () => {
    setAlert(null)
    shown(
      pickFolder(t('libraryMount.pickAddTitle')).then(path => {
        if (path !== null) setPrompt({ kind: 'add', path })
      }),
    )
  }

  const changeFolder = (mount: string) => {
    setAlert(null)
    shown(
      pickFolder(t('libraryMount.pickChangeTitle', { name: mount })).then(path => (path === null ? undefined : relocateMount(mount, path))),
    )
  }

  const remove = async (mount: MountStatusRow) => {
    setAlert(null)
    // PRD SD2: a mount that cannot be used goes without asking.
    if (mount.state === 'ok') {
      const answer = await ask({
        testId: 'library-mount-remove',
        title: t('libraryMount.removeTitle', { name: mount.name }),
        body: t('libraryMount.removeBody'),
        confirmLabel: t('libraryMount.removeConfirm'),
        danger: true,
        hideId: 'mount-remove',
      })
      if (answer !== 'confirm') return
    }
    await removeMount(mount.name)
    const folder = viewRef.current.folder
    if (folder !== null && inMount(folder, mount.name)) shown(actions.navigate(null))
  }

  // The view follows the renamed mount: the folder shown and the open folders under the old name move to the new one.
  const followRename = (from: string, to: string) => {
    const { folder, expanded } = viewRef.current
    const moved = folder === null ? null : renamedPath(folder, from, to)
    if (moved !== null) shown(actions.navigate(moved))
    const open = expanded.map(id => renamedPath(id, from, to) ?? id)
    if (open.some((id, i) => id !== expanded[i])) shown(actions.setLayout({ expanded: open }))
  }

  const confirmPlan = async (plan: RenameAsk) =>
    (await ask({
      testId: 'library-mount-rename',
      title: t('libraryMount.planTitle', { from: plan.from, to: plan.to }),
      body: <RenamePlanBody ask={plan} />,
      confirmLabel: t('libraryMount.renameConfirm'),
    })) === 'confirm'

  const submitPrompt = async (open: Prompt, name: string): Promise<boolean> => {
    try {
      if (open.kind === 'add') {
        await addMount(name, open.path)
        return true
      }
      if (name === open.mount) return true
      const outcome = await renameMount(open.mount, name, confirmPlan)
      if (outcome.kind === 'renamed') followRename(open.mount, name)
      if (outcome.kind === 'stopped') setAlert({ text: t('libraryMount.renameStopped', { why: outcome.why }) })
      return outcome.kind !== 'cancelled'
    } catch (e) {
      throw new Error(mountChangeFailureText(e))
    }
  }

  const rowMenu = (row: TreeRow): ContextMenuItem[] => {
    const mount = row.mount
    if (mount === null) {
      const refreshRow: ContextMenuItem = { id: 'refresh', label: t('libraryTree.refresh'), onSelect: () => refresh(row.id) }
      if (!row.skill && !row.hook) return [refreshRow]
      return [
        { id: 'show-in-graph', label: t('graphLinks.showInGraph'), onSelect: () => showInGraph(row) },
        { ...refreshRow, separatorBefore: true },
      ]
    }
    if (mount.builtin) {
      const hide: ContextMenuItem = { id: 'hide-builtin', label: t('libraryTree.hideBuiltin'), onSelect: () => shown(actions.setLayout({ show_builtin: false })) }
      // ADR-0515 decision 4: offered while `library.status` counts shipped files missing from the copy.
      if ((mount.deleted_defaults ?? 0) === 0) return [hide]
      return [
        { id: 'restore-deleted-defaults', label: t('libraryTree.restoreDeletedDefaults'), onSelect: restoreDeleted },
        { ...hide, separatorBefore: true },
      ]
    }
    const root: ContextMenuItem[] = [
      { id: 'change-folder', label: t('libraryMount.changeFolder'), onSelect: () => changeFolder(mount.name) },
      { id: 'remove', label: t('libraryMount.remove'), danger: true, onSelect: () => shown(remove(mount)) },
    ]
    // The research order (`docs/research/tree-context-menu-order-2026-12-06.md`): a ⚠ mount keeps the root group only.
    if (mount.state !== 'ok') return root
    return [
      ...root,
      { id: 'rename', label: t('libraryMount.rename'), separatorBefore: true, onSelect: () => setPrompt({ kind: 'rename', mount: mount.name }) },
      { id: 'refresh', label: t('libraryTree.refresh'), separatorBefore: true, onSelect: () => refresh(mount.name) },
    ]
  }

  const showInGraph = (row: TreeRow) => {
    setAlert(null)
    const target = { item: row.id }
    showInReferenceGraph(target).catch((e: unknown) =>
      setAlert({ text: graphFailureText(target, row.name, e, err => (err instanceof Error ? err.message : String(err))) }),
    )
  }

  const openRowMenu = (row: TreeRow, at: ContextMenuPlace) => setMenu({ at, items: rowMenu(row) })
  const onRowContextMenu = (e: ReactMouseEvent, row: TreeRow) => {
    e.preventDefault()
    // The row menu wins over the slot's own menu.
    e.stopPropagation()
    openRowMenu(row, { x: e.clientX, y: e.clientY })
  }

  const title = t('slot.libraryTitle', { number: String(number) })
  const moreOpen = menu?.from === 'more'
  const moreOpener = useOpenerPress(moreOpen)

  return (
    <div ref={rootRef} className="flex h-full min-h-0 flex-col" data-library-tree="">
      <div
        className="flex shrink-0 flex-wrap items-center gap-x-0.5 pb-1"
        onContextMenu={e => {
          e.preventDefault()
          e.stopPropagation()
          setMenu({ at: { x: e.clientX, y: e.clientY }, items: [{ id: 'refresh', label: t('libraryTree.refresh'), onSelect: () => refresh(null) }] })
        }}
      >
        <SectionHead
          open={headOpen}
          className="flex-1"
          aria-label={t('libraryTree.head', { name: title })}
          onClick={() => shown(actions.setCollapse(TREE_HEAD_COLLAPSE_ID, !headOpen))}
        >
          {title}
        </SectionHead>
        <IconButton small label={t('libraryTree.addFolder')} onClick={addFolder}>
          <FolderPlus aria-hidden="true" />
        </IconButton>
        <IconButton small label={t('libraryTree.refresh')} disabled={refreshing} onClick={() => refresh(null)}>
          <RefreshCw aria-hidden="true" />
        </IconButton>
        <IconButton
          small
          label={t('libraryTree.more')}
          aria-haspopup="menu"
          aria-expanded={moreOpen}
          onPointerDown={moreOpener.onPointerDown}
          onClick={e => {
            if (moreOpener.closes(e)) return
            const r = e.currentTarget.getBoundingClientRect()
            // The button's rectangle, not a point: a point with no room below flips to just above itself, over the button.
            setMenu({
              from: 'more',
              at: { rect: { left: r.left, top: r.top, right: r.right, bottom: r.bottom } },
              items: [
                {
                  id: 'show-builtin',
                  label: t('libraryTree.showBuiltin'),
                  checked: view.show_builtin,
                  onSelect: () => shown(actions.setLayout({ show_builtin: !view.show_builtin })),
                },
              ],
            })
          }}
        >
          <Ellipsis aria-hidden="true" />
        </IconButton>
        <UnsavedDrafts daemonId={status.data?.daemon_id ?? null} focusFallback={treeEl} />
      </div>
      {alert !== null && (
        // The detail (each path and why) is in the text itself, not a tooltip — a keyboard user reads it too, as in the list's notice.
        // Bounded, with its own scroll a keyboard can reach (as the list's notice box): unbounded, many rows squeezed the tree below
        //   it to no height in a short slot.
        <div data-library-tree-alert="" tabIndex={0} className="max-h-[40%] shrink-0 overflow-y-auto">
          <div role="alert" className="flex items-start gap-1 py-0.5" style={{ color: 'var(--cue-warning)' }}>
            <span className="min-w-0 flex-1 wrap-anywhere whitespace-pre-line">{alert.detail === undefined ? alert.text : `${alert.text}\n${alert.detail}`}</span>
            <IconButton small label={t('libraryTree.dismiss')} onClick={() => setAlert(null)}>
              <X aria-hidden="true" />
            </IconButton>
          </div>
        </div>
      )}
      {headOpen && (
        <>
          {status.error !== null && <p className="m-0 px-1 py-1 text-muted wrap-anywhere">{t('libraryTree.statusFailed', { err: readErrorText(status.error) })}</p>}
          {folders.error !== null && <p className="m-0 px-1 py-1 text-muted wrap-anywhere">{t('libraryTree.foldersFailed', { err: readErrorText(folders.error) })}</p>}
          {status.data !== undefined && !hasUserMount && (
            <div className="flex shrink-0 flex-col items-center gap-3 px-1 py-5">
              <p className={EMPTY_TEXT}>{t('libraryTree.noFolders')}</p>
              <Button onClick={addFolder}>{t('libraryTree.addFolder')}</Button>
            </div>
          )}
          <RowContext.Provider value={{ folder: view.folder, onMenu: onRowContextMenu, menuItems: rowMenu }}>
            <MountTree
              rows={rows}
              folder={view.folder}
              expanded={view.expanded}
              onNavigate={id => shown(actions.navigate(id))}
              onRowMenu={openRowMenu}
              onExpanded={next => {
                const write = actions.setLayout({ expanded: [...next] })
                shown(write)
                return write
              }}
            />
          </RowContext.Provider>
        </>
      )}
      {menu !== null && <ContextMenu {...menu.at} items={menu.items} markerPrefix="library-tree-menu" onClose={() => setMenu(null)} />}
      {prompt !== null && (
        <MountNamePrompt
          testId={prompt.kind === 'add' ? 'library-mount-add' : 'library-mount-rename-name'}
          title={prompt.kind === 'add' ? t('libraryMount.addTitle') : t('libraryMount.renameTitle', { name: prompt.mount })}
          folder={prompt.kind === 'add' ? prompt.path : undefined}
          initialName={prompt.kind === 'add' ? '' : prompt.mount}
          confirmLabel={prompt.kind === 'add' ? t('libraryMount.addConfirm') : t('libraryMount.renameConfirm')}
          away={dialog !== null}
          onSubmit={name => submitPrompt(prompt, name)}
          onClose={() => setPrompt(null)}
        />
      )}
      {dialog}
    </div>
  )
}

/**
 * The mounts and their folders. react-arborist keeps its own open set; it is brought to the target set after every render — the
 * shell's `expanded`, or while this tree's own writes are on their way, the set they carry (`pending`: each toggle adds to it, so
 * toggles before the notice — react-arborist opening a selected folder's parents included — all go out). Opening runs parent first
 * across renders (react-arborist indexes a branch's children only once it drew it open), so a notice opening nested folders at once
 * opens them all. A toggle that leaves the target as it is (this put-back itself) writes nothing.
 */
function MountTree({
  rows,
  folder,
  expanded,
  onNavigate,
  onRowMenu,
  onExpanded,
}: {
  rows: TreeRow[]
  folder: string | null
  expanded: readonly string[]
  onNavigate: (id: string) => void
  /** The Menu key or Shift+F10 on the focused row: its right-click menu, at `at`. */
  onRowMenu: (row: TreeRow, at: ContextMenuPlace) => void
  /** Writes the whole open set; rejects when the shell refused it. */
  onExpanded: (next: readonly string[]) => Promise<void>
}) {
  const rowHeight = useRowHeight(ROW_HEIGHT)
  const treeRef = useRef<TreeApi<TreeRow> | null>(null)
  const boxRef = useRef<HTMLDivElement>(null)
  // react-window needs a pixel size; jsdom has no ResizeObserver, so the start size draws rows from the first render.
  const [size, setSize] = useState({ width: 220, height: 400 })
  // Bumped after a put-back that changed react-arborist's set, so the next level gets its turn.
  const [, setPass] = useState(0)
  const latest = useRef(expanded)
  latest.current = expanded
  const pending = useRef<readonly string[] | null>(null)
  const writing = useRef(0)
  const target = () => pending.current ?? latest.current

  useEffect(() => {
    const el = boxRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(entries => {
      const { width, height } = entries[0].contentRect
      if (width > 0 && height > 0) setSize({ width: Math.floor(width), height: Math.floor(height) })
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  // A notice ends the pending set once it carries it, or once none of this tree's writes is still on its way (another writer won).
  const expandedKey = expanded.join('\n')
  useEffect(() => {
    const own = pending.current
    if (own !== null && (sameIds(own, expanded) || writing.current === 0)) pending.current = null
  }, [expandedKey]) // eslint-disable-line react-hooks/exhaustive-deps

  const resync = () => {
    const tree = treeRef.current
    if (!tree) return
    const want = new Set(target())
    let changed = false
    for (const [id, open] of Object.entries(tree.openState)) {
      if (open && !want.has(id)) {
        tree.close(id)
        changed = true
      }
    }
    for (const id of want) {
      const node = tree.get(id)
      if (node !== null && node.isInternal && !node.isOpen) {
        node.open()
        changed = true
      }
    }
    if (changed) setPass(n => n + 1)
  }
  useEffect(resync)

  // A row that goes with the focus in it (its mount removed or renamed — the answer of a dialog that gave the focus back to it) leaves it to the
  //   tree, which hands it to a row. Read in render, while the row is still there.
  const hadFocus = boxRef.current?.contains(document.activeElement) === true
  useLayoutEffect(() => {
    if (hadFocus && focusOnBody()) boxRef.current?.querySelector<HTMLElement>('[role="tree"]')?.focus()
  })

  const toggled = (id: string) => {
    const tree = treeRef.current
    if (!tree) return
    const base = target()
    const next = withExpanded(base, id, tree.isOpen(id))
    if (next === base) return
    pending.current = next
    writing.current += 1
    onExpanded(next).then(
      () => {
        writing.current -= 1
        const own = pending.current
        if (own !== null && writing.current === 0 && sameIds(own, latest.current)) pending.current = null
      },
      () => {
        writing.current -= 1
        pending.current = null
        resync()
      },
    )
  }

  return (
    <div
      ref={boxRef}
      className="@container min-h-0 flex-1"
      // react-arborist stops a row's focus event before its own listener, so a focus that comes back straight to the focused row (a menu
      //   opened from it closes, the window is activated again) leaves the tree drawn as unfocused.
      onFocusCapture={e => {
        const tree = treeRef.current
        const back = e.target.querySelector<HTMLElement>(':scope > [data-library-tree-row]')?.dataset.libraryTreeRow
        if (tree && !tree.hasFocus && back !== undefined && back === tree.focusedNode?.id) tree.onFocus()
      }}
      onKeyDown={e => {
        const focused = treeRef.current?.focusedNode
        if (!focused) return
        if (isMenuKey(e.key, e.shiftKey)) {
          // Attached to the focused row's rectangle (under it, or above it clear of it); at the tree's top when that row is scrolled out
          //   of the drawn window. The Menu key's contextmenu should land in the menu, which swallows it (`ContextMenu.tsx`) — read from
          //   Chromium's code (sent on keyup) and the menu taking the focus as soon as it is shown; unverified in WebView2 (QA, live).
          const rowEl = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-library-tree-row]')].find(
            r => r.dataset.libraryTreeRow === focused.id,
          )
          const box = (rowEl ?? e.currentTarget).getBoundingClientRect()
          onRowMenu(focused.data, rowEl ? { rect: { left: box.left, top: box.top, right: box.right, bottom: box.bottom } } : { x: box.left, y: box.top })
          e.preventDefault()
          e.stopPropagation()
          return
        }
        // react-arborist's Enter renames and is off (no onRename); here it shows the focused folder.
        if (e.key === 'Enter') onNavigate(focused.id)
      }}
    >
      <Tree<TreeRow>
        ref={treeRef}
        // ADR-0602: goes to the box that scrolls, whose bar shows only while it does.
        className="engram-scrollbar-hides"
        data={rows}
        idAccessor="id"
        childrenAccessor="children"
        width={size.width}
        height={size.height}
        rowHeight={rowHeight}
        indent={INDENT}
        openByDefault={false}
        initialOpenState={Object.fromEntries(expanded.map(id => [id, true]))}
        selection={folder ?? undefined}
        disableMultiSelection
        disableEdit
        disableDrag
        disableDrop
        onActivate={(node: NodeApi<TreeRow>) => onNavigate(node.id)}
        onToggle={toggled}
      >
        {TreeRowView}
      </Tree>
    </div>
  )
}

function rowIcon(row: TreeRow) {
  if (row.mount) return row.mount.builtin ? PackageOpen : FolderRoot
  return kindIcon(row.skill ? 'Skill' : row.hook ? 'Hook' : 'Folder')
}

function TreeRowView({ node, style, tree }: NodeRendererProps<TreeRow>) {
  const handlers = useContext(RowContext)
  const row = node.data
  const selected = handlers?.folder === row.id
  const cue = row.mount ? mountStateCue(row.mount.state, row.mount.state_why) : null
  const Icon = rowIcon(row)
  const Toggle = node.isOpen ? ChevronDown : ChevronRight
  const rowRef = useRef<HTMLDivElement>(null)
  return (
    <div
      ref={rowRef}
      data-library-tree-row={row.id}
      data-selected={selected ? 'true' : 'false'}
      // C11 · R10: the selection stays when the focus leaves the tree, drawn with the inactive fill.
      className={`flex h-full items-center gap-1.5 rounded-[var(--radius-control)] pr-1 whitespace-nowrap hover:bg-[var(--row-hover-bg)]${
        selected ? (tree.hasFocus ? ' row-selected' : ' row-selected-inactive') : ''
      }`}
      title={cue ? (cue.tooltip ?? undefined) : (row.mount?.path ?? undefined)}
      style={{
        ...style,
        paddingLeft: 4 + node.level * INDENT,
        ...(node.isFocused && tree.hasFocus ? { outline: 'var(--row-focus-outline)', outlineOffset: -2 } : {}),
        ...(cue ? { color: 'var(--cue-warning)' } : {}),
        cursor: 'pointer',
        userSelect: 'none',
      }}
      onContextMenu={e => handlers?.onMenu(e, row)}
    >
      <span
        aria-hidden="true"
        {...(node.isInternal ? { 'data-library-tree-toggle': '' } : {})}
        className="flex h-full w-4 shrink-0 items-center justify-center"
        onClick={e => {
          if (!node.isInternal) return
          e.stopPropagation()
          node.toggle()
        }}
      >
        {node.isInternal && <Toggle size={16} />}
      </span>
      <Icon size={16} aria-hidden="true" className="shrink-0" />
      <span className="truncate">{row.name}</span>
      {cue && (
        <span className="shrink-0" data-library-mount-cue="">
          ⚠ {cue.label}
        </span>
      )}
      {handlers && (
        <span
          // In a narrow pane only on the row under the pointer, or with its menu open (Chrome's side panel lists), so the names keep their room.
          className="ml-auto flex [@media(hover:hover)]:@max-[200px]:[[data-library-tree-row]:not(:hover)_&:not(:has([aria-expanded=true]))]:hidden"
        >
          <RowMenu
            small
            items={handlers.menuItems(row)}
            // The tree takes the focus next, on this row.
            onOpen={() => node.focus()}
            label={t('ui.moreActionsFor', { name: row.name })}
            markerPrefix="library-tree-menu"
            // The tree moves through its rows by itself and holds the focus for them.
            tabIndex={-1}
            returnFocusTo={() => rowRef.current?.closest<HTMLElement>('[role="tree"]') ?? null}
          />
        </span>
      )}
    </div>
  )
}
