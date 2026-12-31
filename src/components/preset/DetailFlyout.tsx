// The preset editor's row card and row gestures (PRD R27 · R29 · E1 · SD14–16 · SD32). A press on an item row — instruction ·
//   skill · hook · settings, also inside an expanded preset — toggles a card with that item's detail (the library pane's
//   `ItemDetail`, one component); ↑ / ↓ step the card through those rows in screen order. The card floats in the window's top
//   layer at its full height (`FloatingLayer` `fullHeight`): outside the editor's left edge in a library slot (the left edge of the
//   right-hand area, so it covers the list); outside the agent preset slot's right edge, from the slot's top (over the next slot,
//   flipped to the left at the window's edge — PRD L186). It closes on Esc (`presetEditor.closeCard`, focus in
//   the editor or the card), ×, a press outside the card and the rows, its own row pressed again, or a press on a row with no card.
// A folder row's card is the folder scan preview instead (`preset.previewFolder` through `usePresetPreviewFolder`); preset rows open no
//   card (a press expands them). `noCard` (the block window) draws no card; the row menu ("Show in reference graph" — a right-click,
//   or the Menu key / Shift+F10 on the row, under its rectangle) and the double-click (go to the item in the library) are the same
//   in every mode and on item rows — in an agent slot a folder row's
//   double-click, and a missing item's or nested preset's, go to the preset that holds it.
// Closing the card or the row menu while it holds the focus puts the focus back on the row (else the editor's root), never on
//   <body> — the editor's keys stay live. A press on empty space in the editor clears the selected row (PRD R46) — in an agent slot,
//   on empty space anywhere in the slot (PRD L186); a press outside keeps it (PRD L203 · E1).
// A refused graph or library action shows in one line at the bottom of the editor (failure rule a).

import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
  type RefObject,
} from 'react'
import { X } from 'lucide-react'

import type { PresetPreviewFolderOk } from '../../api/busTypes'
import { runLibraryScreenCommand } from '../../api/libraryScreenCommand'
import { showAgentLink } from '../../commands/agentLinks'
import { FOCUS_SCOPE_ATTR, libraryNumberAround, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { graphFailureText, showInReferenceGraph } from '../../commands/referenceGraphCommands'
import { t, type StringKey } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { lastPart } from '../../lib/libraryPath'
import { displayOsPath } from '../../lib/osPath'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../ui/ContextMenu'
import { IconButton } from '../ui/Button'
import type { Rect } from '../ui/floatingPlacement'
import { PopupSurface } from '../ui/PopupSurface'
import { useTabShown } from '../ui/tabShown'
import { failureWhy } from '../../slots/library/detail/detailWords'
import { ItemDetail, type ItemDetailLinks } from '../../slots/library/detail/LibraryDetailPane'
import { libraryActions } from '../../slots/library/libraryActions'
import { useLibraryStatus, usePresetPreviewFolder } from '../../slots/library/libraryQueries'
import type { EditorRowProps } from './EditorRow'
import { refusalText } from './FolderSection'
import type { DraftSection } from './presetDraft'
import { attachEditorKeys, type EditorKeyHandlers } from './presetEditorCommands'
import { failureText } from './presetWords'
import type { SelectedRow } from './PresetEditor'

/** The rows that are library items: they open the item card, carry the row menu and go to the library on a double-click. */
const ITEM_SECTIONS: ReadonlySet<DraftSection> = new Set<DraftSection>(['instructions', 'skills', 'hooks', 'settings'])
/** The rows a press opens a card for — the items, and the folders (their scan preview). */
const CARD_SECTIONS: ReadonlySet<DraftSection> = new Set<DraftSection>([...ITEM_SECTIONS, 'folders'])

type PreviewLoad = PresetPreviewFolderOk['loads'][number]

/** An agent's mode in the UI language — a folder card's load lines and the agent target's head. */
export const MODE_WORDS = { Terminal: 'presetEditorB.modeTerminal', StreamJson: 'presetEditorB.modeStreamJson' } as const satisfies Record<
  PreviewLoad['mode'],
  StringKey
>

const KIND_WORDS = {
  Instructions: 'presetEditorB.kindInstructions',
  Rule: 'presetEditorB.kindRule',
  Skill: 'presetEditorB.kindSkill',
  Agent: 'presetEditorB.kindAgent',
  Command: 'presetEditorB.kindCommand',
  SkillRoot: 'presetEditorB.kindSkillRoot',
} as const satisfies Record<PreviewLoad['set']['loads'][number]['kind'], StringKey>

const CARD_WIDTH_PX = 360

/** The attribute every editor row carries with its key (`EditorRow`). */
const ROW_KEY_ATTR = 'data-row-key'

/** Goes to `path`'s place in the library slot around `el` (`libraryView.reveal`); rejects when `el` is in no library slot. */
function revealInLibrary(el: Element | null, path: string): Promise<void> {
  const number = libraryNumberAround(el)
  if (number === null) return Promise.reject(new Error(t('presetEditorB.noLibrarySlot')))
  return libraryActions(number).reveal(path)
}

/** Goes to `path`'s place through the shell's find-and-focus (`libraryView.reveal` with no number: the library slot touched last,
 * else one opens) — an agent target, which sits in no library slot. */
function revealAnywhere(path: string): Promise<void> {
  return runLibraryScreenCommand('libraryView.reveal', { path }).then(() => undefined)
}

/** The card's links: a preset name goes to its place in the library (`reveal`), an agent name follows the agent-link rule (SD17). */
function cardLinks(reveal: (path: string) => Promise<void>): ItemDetailLinks {
  return {
    revealPreset: reveal,
    showAgent: async agentId => (await showAgentLink(agentId)) !== 'none',
    setCollapse: async (id, open) => {
      await runLibraryScreenCommand('libraryView.setCollapse', { id, open })
    },
  }
}

/** ↑ / ↓ alone, not already handled (a list in the card steps its own rows) and not typed into a field. */
function stepOf(e: KeyboardEvent): 1 | -1 | null {
  if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return null
  if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return null
  const target = e.target
  if (target instanceof HTMLElement && (target.isContentEditable || target.closest('input, textarea, select') !== null)) return null
  return e.key === 'ArrowDown' ? 1 : -1
}

/** What a press may land on without clearing the insertion point: the editor's controls. */
const CONTROLS = 'button, input, textarea, select, a, label, [role="button"], [contenteditable="true"]'

function stopContextMenu(e: ReactMouseEvent) {
  e.preventDefault()
  e.stopPropagation()
}

/** The rows on screen: a row inside a folded area (kept mounted under `hidden` — `AgentTargetEditor`) counts as gone. */
function rowElements(root: Element): HTMLElement[] {
  const shown = (el: HTMLElement) => {
    for (let at: HTMLElement | null = el; at !== null && at !== root; at = at.parentElement) if (at.hidden) return false
    return true
  }
  return Array.from(root.querySelectorAll<HTMLElement>(`[${ROW_KEY_ATTR}]`)).filter(shown)
}

/**
 * `el`'s rectangle, measured again when it or the window resizes and when its tab is shown again. While `el` is not rendered (a hidden
 * tab) it measures 0×0 at the window's corner: the last rectangle is kept, so the card is not drawn there when the tab comes back.
 */
function useRectOf(el: HTMLElement): Rect | null {
  const [rect, setRect] = useState<Rect | null>(null)
  const tabShown = useTabShown()
  useLayoutEffect(() => {
    const measure = () => {
      const { left, top, right, bottom } = el.getBoundingClientRect()
      const notRendered = right === left && bottom === top
      setRect(prev =>
        prev !== null && (notRendered || (prev.left === left && prev.top === top && prev.right === right && prev.bottom === bottom))
          ? prev
          : { left, top, right, bottom },
      )
    }
    measure()
    window.addEventListener('resize', measure)
    // jsdom has no ResizeObserver — same handling as `FloatingLayer`.
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure)
    ro?.observe(el)
    return () => {
      window.removeEventListener('resize', measure)
      ro?.disconnect()
    }
  }, [el, tabShown])
  return rect
}

export interface DetailFlyoutProps {
  row: SelectedRow
  /** The element the card attaches to: outside its `side` edge, from its top at its full height — the editor's root. */
  edge: HTMLElement
  /** The edge it attaches to — it flips to the other one when the window has no room on this side. */
  side: 'left' | 'right'
  links: ItemDetailLinks
  /** The editor's key handlers: the card is part of the editor's focus scope (Esc · Ctrl+Z · Ctrl+S act from inside it). */
  keys: EditorKeyHandlers
  onStep: (delta: 1 | -1) => void
  onClose: () => void
  /** Set to the card's element while it is mounted. */
  cardRef: RefObject<HTMLDivElement | null>
}

/** The row's detail card. */
export default function DetailFlyout({ row, edge, side, links, keys, onStep, onClose, cardRef }: DetailFlyoutProps) {
  const status = useLibraryStatus()
  const rect = useRectOf(edge)
  const [el, setEl] = useState<HTMLDivElement | null>(null)
  const setRef = useCallback(
    (node: HTMLDivElement | null) => {
      cardRef.current = node
      setEl(node)
    },
    [cardRef],
  )
  // A portal leaves the editor's DOM, so the card attaches itself to the editor's keys (`attachEditorKeys`).
  useEffect(() => (el ? attachEditorKeys(el, keys) : undefined), [el, keys])
  if (rect === null) return null
  const name = row.section === 'folders' ? displayOsPath(row.path) : lastPart(row.path)
  return (
    <PopupSurface
      ref={setRef}
      anchor={{ kind: 'fullHeight', side, rect, area: rect }}
      gap={0}
      // It accompanies the rows: ↑ / ↓ in them step it, so it stays open with the focus outside. `useDetailCard` closes it.
      closing="own"
      layer="card"
      role="dialog"
      aria-label={t('presetEditorB.cardLabel', { name })}
      tabIndex={-1}
      data-detail-card=""
      // ADR-0526: the keymap's `presetEditor` area marker (`src/keymap/areas.ts`).
      {...{ [FOCUS_SCOPE_ATTR]: PRESET_EDITOR_SCOPE }}
      className="focus:outline-none"
      style={{ width: CARD_WIDTH_PX, padding: '10px 12px' }}
      onKeyDown={(e: ReactKeyboardEvent<HTMLDivElement>) => {
        const delta = stepOf(e.nativeEvent)
        if (delta === null) return
        e.preventDefault()
        onStep(delta)
      }}
    >
      <IconButton small label={t('presetEditorB.closeCard')} className="absolute top-2 right-2" onClick={onClose}>
        <X aria-hidden="true" />
      </IconButton>
      {/* Room for × beside the header. */}
      <div className="h-full min-h-0 [&_[data-detail-header]]:pr-7">
        {row.section === 'folders' ? (
          <FolderPreview folder={row.path} />
        ) : (
          <ItemDetail path={row.path} status={status} links={links} />
        )}
      </div>
    </PopupSurface>
  )
}

/** A folder row's card: what each backend and mode would load from the folder, and why `preset.add` would refuse it. */
function FolderPreview({ folder }: { folder: string }) {
  const preview = usePresetPreviewFolder(folder)
  const answer = preview.data
  const shown = displayOsPath(folder)
  return (
    <div className="flex h-full min-h-0 flex-col gap-1">
      <h2 className="flex min-w-0 shrink-0 items-center gap-1 font-semibold" data-detail-header="">
        <span className="truncate" title={shown}>
          {shown}
        </span>
      </h2>
      {preview.error ? (
        <p role="alert" style={{ color: 'var(--cue-warning)' }}>
          {t('presetEditorB.folderFailed', { why: failureText(preview.error) })}
        </p>
      ) : null}
      {!answer && !preview.error ? <p className="text-muted">{t('presetEditor.loading')}</p> : null}
      {answer ? (
        <div className="engram-scrollbar-hides min-h-0 flex-1 overflow-auto" data-detail-body="" style={{ borderTop: '1px solid var(--border)' }}>
          {answer.refused ? <p style={{ color: 'var(--cue-blocking)' }}>{refusalText(answer.refused)}</p> : null}
          {answer.unlisted ? (
            <p style={{ color: 'var(--cue-warning)' }}>{t('presetEditorB.folderUnlisted', { why: escapeControls(answer.unlisted) })}</p>
          ) : null}
          {answer.truncated ? <p className="text-muted">{t('presetEditorB.folderTruncated')}</p> : null}
          {answer.skipped.length > 0 ? (
            <p className="text-muted">{t('presetEditorB.folderSkipped', { paths: escapeControls(answer.skipped.join(', ')) })}</p>
          ) : null}
          {answer.loads.map(load => (
            <section key={`${load.harness}:${load.mode}`} aria-label={`${load.harness} · ${t(MODE_WORDS[load.mode])}`}>
              <h3 className="font-semibold">
                {load.harness} · {t(MODE_WORDS[load.mode])}
                {load.predicted ? <span className="text-muted"> · {t('presetEditorB.folderPredicted')}</span> : null}
              </h3>
              {load.unread ? (
                <p style={{ color: 'var(--cue-warning)' }}>{t('presetEditorB.folderUnread', { why: escapeControls(load.unread) })}</p>
              ) : null}
              {load.set.loads.length === 0 ? <p className="text-muted">{t('presetEditorB.folderLoadsNothing')}</p> : null}
              <ul>
                {load.set.loads.map(item => (
                  <li key={item.path} className="truncate" title={item.path}>
                    {t(KIND_WORDS[item.kind])} · {item.path}
                  </li>
                ))}
                {load.set.unsure.map(item => (
                  <li key={`unsure:${item.path}`} className="truncate" style={{ color: 'var(--cue-warning)' }} title={item.message ?? undefined}>
                    {t('presetEditorB.folderUnsure', { path: item.path, why: item.why })}
                  </li>
                ))}
                {load.set.malformed.map(item => (
                  <li key={`malformed:${item.path}`} className="truncate" style={{ color: 'var(--cue-warning)' }}>
                    {t('presetEditorB.folderMalformed', { path: item.path, code: item.code })}
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      ) : null}
    </div>
  )
}

export interface DetailCardOptions {
  /** The editor's root — its rows, its focus scope and the edge the card attaches to. */
  rootRef: RefObject<HTMLElement | null>
  noCard: boolean
  /** The editor's key handlers, read when a key acts (the card's own scope hands its keys to them). */
  keysRef: RefObject<EditorKeyHandlers>
  /** Sets the editor's selected row; `null` clears it. */
  select: (row: SelectedRow | null) => void
  /** Draws the card instead of `DetailFlyout` (`PresetEditorProps.cardSlot`). */
  cardSlot?: (row: SelectedRow) => ReactNode
  /**
   * `library` (default): the card attaches outside the editor's left edge, a press on the editor's empty space clears the selection,
   * and a double-click goes to the item in the library slot around the editor. `agent` (an agent target — PRD L186): the card
   * attaches outside `hostRef`'s right edge at its full height, a press on `hostRef`'s empty space clears the selection, and a
   * double-click goes through the shell's find-and-focus — a folder entry, a missing item or a missing nested preset to the preset that holds it.
   */
  mode?: 'library' | 'agent'
  /** `PresetEditorProps.hostRef`; absent = the editor's root. */
  hostRef?: RefObject<HTMLElement | null>
  /** `PresetEditorProps.onShownElsewhere`. */
  onShownElsewhere?: () => void
}

export interface DetailCard {
  /** A row press, after the row was selected: opens its card, swaps the open one for it, or closes it. */
  pressed: (row: SelectedRow) => void
  /** Esc: closes the open card; with none open, clears the selection (PRD E1). */
  closeCard: () => void
  /**
   * An item row's menu and double-click (in `agent` mode a folder row's and a missing nested preset row's double-click too); `missing` = the row's item
   * was not found. A row with a card is also recorded for ↑ / ↓. `moves` = the menu items that move the row (`useRowMoves`); with some, a row that
   * has no menu otherwise gets one.
   */
  gestures: (row: SelectedRow, missing: boolean, moves?: ContextMenuItem[]) => Pick<EditorRowProps, 'onMenu' | 'onDoubleClick'>
  /** The card, the row menu and the failure line — the editor renders this once. */
  layer: ReactNode
  /** Whether the focus is in the open card — read before a fold hides its row, to put the focus somewhere better than the editor's root. */
  holdsFocus: () => boolean
}

/** The card's state and the row gestures of one editor. */
export function useDetailCard({
  rootRef,
  noCard,
  keysRef,
  select,
  cardSlot,
  mode = 'library',
  hostRef,
  onShownElsewhere,
}: DetailCardOptions): DetailCard {
  const agentMode = mode === 'agent'
  const [open, setOpen] = useState<SelectedRow | null>(null)
  const [menu, setMenu] = useState<{ at: ContextMenuPlace; items: ContextMenuItem[] } | null>(null)
  const [note, setNote] = useState<string | null>(null)
  const menuFrom = useRef<HTMLElement | null>(null)
  const cardRef = useRef<HTMLDivElement | null>(null)
  // Item rows by key, recorded as they render — ↑ / ↓ find the next one in screen order among the rows on screen.
  const rows = useRef(new Map<string, SelectedRow>())
  const shown = noCard ? null : open

  // Closing the card while the focus is in it would drop the focus to <body>, and the editor's keys with it: the focus goes back to
  //   the card's row, else to the editor's root.
  const returnFocus = (key: string | null) => {
    const root = rootRef.current
    if (!root || !cardRef.current?.contains(document.activeElement)) return
    const row = key === null ? undefined : rowElements(root).find(el => el.getAttribute(ROW_KEY_ATTR) === key)
    ;(row ?? root).focus()
  }
  const close = () => {
    returnFocus(shown?.key ?? null)
    setOpen(null)
  }
  const step = (delta: 1 | -1) => {
    const root = rootRef.current
    if (!root || shown === null) return
    const order = rowElements(root).filter(el => rows.current.has(el.getAttribute(ROW_KEY_ATTR) ?? ''))
    const at = order.findIndex(el => el.getAttribute(ROW_KEY_ATTR) === shown.key)
    const target = at < 0 ? undefined : order[at + delta]
    if (!target) return
    const row = rows.current.get(target.getAttribute(ROW_KEY_ATTR) ?? '')
    if (!row) return
    select(row)
    setOpen(row)
    target.scrollIntoView({ block: 'nearest' })
    // The focus follows from row to row; from inside the card it stays in the card.
    if (root.contains(document.activeElement)) target.focus()
  }
  const stepRef = useRef(step)
  stepRef.current = step

  const cardOpen = shown !== null
  // ADR-0539 decision 2: the card stays open while its tab is hidden — a press in the tab shown then is no press outside it.
  const tabShown = useTabShown()
  useEffect(() => {
    const root = rootRef.current
    if (!cardOpen || !tabShown || !root) return
    const onKey = (e: KeyboardEvent) => {
      const delta = stepOf(e)
      if (delta === null) return
      e.preventDefault()
      stepRef.current(delta)
    }
    const onPress = (e: MouseEvent) => {
      const target = e.target
      if (!(target instanceof Element)) return
      if (cardRef.current?.contains(target)) return
      // A row press opens, swaps or closes the card itself; the row menu acts on the row.
      if (root.contains(target) && target.closest(`[${ROW_KEY_ATTR}]`) !== null) return
      if (target.closest('[data-engram-overlay]') !== null) return
      setOpen(null)
    }
    root.addEventListener('keydown', onKey)
    // Capture phase, as `ContextMenu` — a press on the window-drag area never reaches the bubble phase.
    document.addEventListener('mousedown', onPress, true)
    return () => {
      root.removeEventListener('keydown', onKey)
      document.removeEventListener('mousedown', onPress, true)
    }
  }, [cardOpen, tabShown, rootRef])

  // The open row went (removed, its preset row folded, or its area folded): its card goes too.
  useEffect(() => {
    const root = rootRef.current
    if (shown === null || !root) return
    if (!rowElements(root).some(el => el.getAttribute(ROW_KEY_ATTR) === shown.key)) {
      returnFocus(null)
      setOpen(null)
    }
  })

  // PRD R46: a press on empty space in the editor clears the insertion point; a press on a row or on a control (the "+", a chip, a
  //   field) keeps it, and so does a press outside the editor (E1). In an agent slot the empty space is the slot's (PRD L186) — a press
  //   outside the slot keeps it, so a selection made in a library slot for ⇐ does not take the insertion point away.
  const selectRef = useRef(select)
  selectRef.current = select
  useEffect(() => {
    const root = hostRef?.current ?? rootRef.current
    if (!root) return
    const onPress = (e: MouseEvent) => {
      const target = e.target
      if (!(target instanceof Element)) return
      const kept = target.closest(`[${ROW_KEY_ATTR}], ${CONTROLS}`)
      if (kept !== null && root.contains(kept)) return
      // A press on a scroll bar is no press on the content.
      if (target instanceof HTMLElement && target.clientWidth > 0 && (e.offsetX > target.clientWidth || e.offsetY > target.clientHeight)) return
      selectRef.current(null)
    }
    root.addEventListener('mousedown', onPress)
    return () => root.removeEventListener('mousedown', onPress)
  }, [rootRef, hostRef])

  const keys = useMemo<EditorKeyHandlers>(
    () => ({
      undo: () => keysRef.current.undo(),
      redo: () => keysRef.current.redo(),
      save: () => keysRef.current.save(),
      closeCard: () => keysRef.current.closeCard(),
    }),
    [keysRef],
  )

  const pressed = (row: SelectedRow) => {
    if (noCard) return
    setOpen(prev => (!CARD_SECTIONS.has(row.section) || prev?.key === row.key ? null : row))
  }
  const closeCard = () => {
    if (shown !== null) close()
    else select(null)
  }
  const showInGraph = (path: string) => {
    setNote(null)
    // The command the LLM calls (`referenceGraph.show {item}`), on the human path.
    Promise.resolve()
      .then(() => showInReferenceGraph({ item: path }))
      .then(onShownElsewhere, (e: unknown) =>
        setNote(graphFailureText({ item: path }, lastPart(path), e, error => escapeControls(failureWhy(error)))),
      )
  }
  const revealPath = (path: string) => (agentMode ? revealAnywhere(path) : revealInLibrary(rootRef.current, path))
  const reveal = (path: string) => {
    setNote(null)
    revealPath(path).then(onShownElsewhere, (e: unknown) =>
      setNote(t('presetEditorB.revealFailed', { name: lastPart(path), why: escapeControls(failureWhy(e)) })),
    )
  }
  const menuOf = (items: ContextMenuItem[]): Pick<EditorRowProps, 'onMenu'> =>
    items.length === 0
      ? {}
      : {
          onMenu: (at, from) => {
            menuFrom.current = from
            setMenu({ at, items })
          },
        }
  const gestures = (row: SelectedRow, missing: boolean, moves: ContextMenuItem[] = []): Pick<EditorRowProps, 'onMenu' | 'onDoubleClick'> => {
    if (CARD_SECTIONS.has(row.section)) rows.current.set(row.key, row)
    // PRD R31 addendum: in an agent slot a folder entry (no library item), a missing item and a missing nested preset go to the
    //   preset that holds them.
    const holder = row.chain.length > 0 ? row.chain[row.chain.length - 1] : null
    if (agentMode && (row.section === 'folders' || (row.section === 'presets' && missing))) {
      return { ...menuOf(moves), ...(holder === null ? {} : { onDoubleClick: () => reveal(holder) }) }
    }
    if (!ITEM_SECTIONS.has(row.section)) return menuOf(moves)
    const target = agentMode && missing ? holder : row.path
    return {
      ...menuOf([
        { id: 'show-in-graph', label: t('presetEditorB.showInGraph'), onSelect: () => showInGraph(row.path) },
        ...moves.map((item, i) => (i === 0 ? { ...item, separatorBefore: true } : item)),
      ]),
      onDoubleClick: target === null ? undefined : () => reveal(target),
    }
  }
  const closeMenu = useCallback(() => {
    setMenu(null)
    // A press on a menu row (not focusable) left the focus on <body>: it goes back to the row the menu came from. A press outside
    //   the menu moves the focus where it lands, so it is left alone.
    const active = document.activeElement
    if (active === null || active === document.body) (menuFrom.current?.isConnected ? menuFrom.current : rootRef.current)?.focus()
    menuFrom.current = null
  }, [rootRef])

  const root = rootRef.current
  const layer = (
    <>
      {/* The card and the menu render through portals, but their events still bubble up the React tree: a right-click in them must
          not reach the slot's own menu (`LayoutLeaf`). */}
      <div style={{ display: 'contents' }} onContextMenu={stopContextMenu}>
        {shown !== null && cardSlot ? cardSlot(shown) : null}
        {shown !== null && !cardSlot && root ? (
          <DetailFlyout
            row={shown}
            edge={(agentMode ? hostRef?.current : null) ?? root}
            side={agentMode ? 'right' : 'left'}
            links={cardLinks(revealPath)}
            keys={keys}
            onStep={delta => stepRef.current(delta)}
            onClose={close}
            cardRef={cardRef}
          />
        ) : null}
        {menu ? (
          <ContextMenu
            {...menu.at}
            markerPrefix="preset-row-menu"
            // A row hidden since the menu opened (a fold from elsewhere) cannot take the focus back.
            focusFallback={() => rootRef.current}
            onClose={closeMenu}
            items={menu.items}
          />
        ) : null}
      </div>
      {note ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {note}
        </p>
      ) : null}
    </>
  )
  const holdsFocus = () => cardRef.current?.contains(document.activeElement) === true
  return { pressed, closeCard, gestures, layer, holdsFocus }
}
