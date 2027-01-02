// TabBar — one window's (label) tab list + active-tab marker + [+] new tab + per-tab close + inline name edit (ADR-0057, §7-2).
//
// ★§5 hands/brain split★: human actions (tab switch/add/close/rename) call only the viewStore actions (switchTab/createTab/closeTab/renameTab) — the same surface as the LLM (window.__engramCmd).
// The real state change is made by the backend ViewManager (authority) and reflected through the window:tabs-updated emit (no optimistic update).
//
// ★Tab drag (TRD S21-slot-docking §4-2 · §4-4) = the head is the OS (HTML5) drag source · `tabStrip/useTabDragSource`★ — one hook per tab bar. Drawing rules:
//   - The row (`tab-strip-row`) holds only the heads and `+` (`measure.ts` measures row width − `+` width). The vertical line for a drag from another window is drawn over that row and exists only then.
//   - Head width · hidden = `stripBounds` · position = absolute x (`translateX`). While dragging inside its own tab bar zone, the order move changes only the transform — the dragged head follows the cursor and neighbors step aside (`DragSourceSnapshot.motion`).
//     ★The dragged head is drawn even when hidden★ — if the source node is detached, that drag's dragend never arrives.
//   - The head DOM order (= tab key · screen reader order) matches the visible order at rest, and during press · drag · the position transition after drop · name edit it keeps the order already drawn — if React moves an element (detach and reattach),
//     the CSS transition in progress is cut so neighbors · the dragged tab jump instead of sliding (not measured on WebView2), the name input being edited loses focus, and for the dragged head the OS drag breaks.

import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type MouseEvent as ReactMouseEvent,
  type RefObject,
} from 'react'

import { Minimize2, Plus, X, type LucideIcon } from 'lucide-react'
import type { KeybindingsClient } from '../../api/keybindingsClient'
import type { ViewMeta } from '../../api/layoutTypes'
import { reportClickFailure } from '../../commands/dispatch'
import { fingerPress } from '../../device/presses'
import TabMenu from '../../device/TabMenu'
import { t } from '../../i18n'
import { useKeyLabels, usePlaceChain, withKey, type PlaceTarget } from '../../keymap/labels'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'
import { IconButton } from '../ui/Button'
import type { ContextMenuPlace } from '../ui/ContextMenu'
import {
  COMPACT_BAR_H,
  COMPACT_INSET,
  COMPACT_TITLE_BOX,
  COMPACT_TITLE_HOVER,
  COMPACT_TITLE_PAD,
  COMPACT_TITLE_TEXT,
  COMPACT_TOP_GAP,
} from '../window/compactTitle'
import { CompactTitleIcon } from '../window/CompactTitleRow'
import { shownTab, stripHeld } from './dock/dragOverride'
import { useLocalDrag } from './dock/localDrag'
import { windowFrame } from './dock/windowFrame'
import {
  TAB_ADD_GAP,
  TAB_ADD_SIZE,
  TAB_CLOSE_SIZE,
  TAB_EXPANDED_W,
  TAB_HEAD_GAP,
  TAB_HEAD_PAD_LEFT,
  TAB_HEAD_PAD_RIGHT,
  TAB_MIN_ACTIVE_W,
  TAB_STANDARD_W,
  TAB_STRIP_INSET,
} from './tabStrip/layout'
import { measureStrip, stripBounds, tabsEnd } from './tabStrip/measure'
import { EASE_OUT_CSS, slideMs, slideTargets } from './tabStrip/reorderGeometry'
import { useTabDragSource } from './tabStrip/useTabDragSource'
import { dragProps, useBlurOnDragRegionPress } from './titleRow/dragRegion'
import { TAB_BAR_H, TOP_GAP } from './titleRow/metrics'

interface TabBarProps {
  /** Label of the window this tab bar belongs to (main·slot-popup-N). */
  label: string
  tabs: ViewMeta[]
  /** The model's active tab — `null` = none (the empty frame in waiting mode). */
  active: string | null
  onSwitch: (viewId: string) => void
  onCreate: () => void
  onClose: (viewId: string) => void
  /** The rename's outcome when it returns one — a rejection is shown by what committed it (`commitEdit`). */
  onRename: (viewId: string, name: string) => Promise<void> | void
  /** Shows all slots of a tab again that one slot fills (ADR-0574). */
  onCollapse: (viewId: string) => void
  /** This window's tab canvas area — measures the chrome of the drag size (viewport − canvas). Without it, chrome is taken as 0. */
  canvas?: () => Element | null
  /** `UseTabDragSourceOptions.pullFrame`. */
  pullFrame?: boolean
  /** `UseTabDragSourceOptions.titleRow`. */
  titleRow?: RefObject<HTMLElement | null>
  /** The tabs showing a preset with an unsaved draft — a small dot after the name (SD9). */
  unsaved?: ReadonlySet<string>
  /** The keybindings whose keys the tooltips show — a test plugs in a fake here (ADR-0012); production uses the window's client. */
  keybindings?: KeybindingsClient
  /** The one tab is drawn as the window's title, this icon before it: as wide as its name, no tab shape, no buttons, no rename on a double click. It stays the drag source and the drop zone; right of it is the window's draggable area. `null` (default) = tabs. */
  // ADR-0594, ADR-0599
  compactIcon?: LucideIcon | null
}

/** One head to draw — `x` = CSS px from the left of the tab bar row. */
interface DrawnHead {
  id: string
  x: number
  w: number
  transition: string
}

// TODO(U7c): once close mode (R26 · `closingMode.layoutAvailable`) is wired in, this value becomes that fixed width — the hook and the drawing receive the same value.
const WIDTH_CAP: number | null = null

// ADR-0295
export default function TabBar({
  label,
  tabs,
  active,
  onSwitch,
  onCreate,
  onClose,
  onRename,
  onCollapse,
  canvas,
  pullFrame,
  titleRow,
  keybindings,
  unsaved,
  compactIcon = null,
}: TabBarProps) {
  const compact = compactIcon !== null
  // R12: the close and new-tab tooltips show the key that runs their command in the tab bar (`tabbar → global`), live.
  const barRef = useRef<HTMLDivElement>(null)
  const labels = useKeyLabels(keybindings)
  const chain = usePlaceChain(barRef)
  // The chain fills `window`; `tab.close` without `view` closes the active tab.
  const windowTarget: PlaceTarget = { window: { value: label } }
  const closeTarget = (view: string): PlaceTarget => ({ ...windowTarget, view: { value: view, fallback: active } })
  const [editingId, setEditingId] = useState<string | null>(null)
  const [draft, setDraft] = useState('')
  // ★Stable ref★: a new callback ref on every render is re-attached each time → select() runs on every keystroke and the next character overwrites everything ("New"→"w"); a stable ref + effect runs select() exactly once, when edit is entered (editingId changes).
  const inputRef = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (editingId !== null) inputRef.current?.select()
  }, [editingId])

  // The name at the moment the edit was opened — commit compares against this, not the current name, so an untouched field does not write back an old name after an LLM rename or auto-name change. Compared with the committed text (`draft.trim()`), so it is trimmed — otherwise an untouched field with surrounding whitespace would send the trimmed text as a 「changed text」, locking in an auto name or overwriting an LLM-changed name.
  const seed = useRef('')
  const beginEdit = (tab: ViewMeta) => {
    seed.current = tab.name.trim()
    setEditingId(tab.id)
    setDraft(tab.name)
  }
  const cancelEdit = () => setEditingId(null)
  // The tab that the last head press turned active (a press that changed nothing = `null`) — a narrow inactive head has no close button, so that tab's close button may appear under the cursor on the head widened after the press.
  const activatedBy = useRef<string | null>(null)
  // ADR-0574: the run of clicks (`detail` counts them) that began on a tab's collapse button. That button goes with its own press, and the browser gives the rest of the run
  //   to whatever stands there by then, so nothing in the bar takes it. Kept until the bar gets the first press of another run.
  const collapseRun = useRef(false)
  const dropRestOfRun = (e: ReactMouseEvent) => {
    if (!collapseRun.current || e.detail < 2) return
    e.preventDefault()
    e.stopPropagation()
  }
  // A finger's menu for a tab. `before` = the tab shown before the press: the press itself shows the pressed one.
  const [menu, setMenu] = useState<{ view: string; before: string | null; at: ContextMenuPlace } | null>(null)
  const activeBeforePress = useRef<string | null>(null)
  // The blur that fires when the input is removed after Enter does not reach React — React 19 turns off event delivery during commit (`_enabled=false` in react-dom `prepareForCommit`), and a later blur fires on a detached node that does not reach the root listener.
  //   The `editingId` check on the first line is still a safeguard so onRename is not sent twice if commitEdit is called twice.
  // `deliberate` = Enter. Only Enter sends the same text — committing an auto-named tab (`named` false) unchanged via Enter means the user chose that name (TRD S26-window-chrome §3-1); focus loss · a press on a covered neighbor are not meant to commit and send only changed text,
  //   otherwise opening and closing an edit alone would lock in an auto name. For a tab with a chosen name, the same text has nothing to change.
  // Returns the rename it sent, if any: Enter hands it to its key run, which shows a refusal (`runFromKey`); every other commit goes through `commitByLeaving`.
  const commitEdit = (tab: ViewMeta, deliberate: boolean): Promise<void> | void => {
    if (editingId !== tab.id) return
    setEditingId(null)
    const trimmed = draft.trim()
    if (trimmed.length > 0 && (trimmed !== seed.current || (deliberate && !tab.named))) return onRename(tab.id, trimmed)
  }
  const commitByLeaving = (tab: ViewMeta) => {
    commitEdit(tab, false)?.catch(e => reportClickFailure('tab.rename', e))
  }
  // Window draggable area = empty part of the tab strip · title row · empty draggable area — a press there also ends the edit (the commit rule stays as in onBlur).
  useBlurOnDragRegionPress(editingId !== null, inputRef)

  const maximized = useSyncExternalStore(windowFrame.subscribe, () => windowFrame.current()?.maximized ?? false)
  const rowRef = useRef<HTMLDivElement>(null)
  const addRef = useRef<HTMLButtonElement>(null)
  const available = useStripAvailable(rowRef, addRef, compact)
  const [titleEl, setTitleEl] = useState<HTMLElement | null>(null)
  const titleWidth = useTitleWidth(titleEl, tabs[0]?.name, available)
  const ids = useMemo(() => tabs.map(tab => tab.id), [tabs])
  // If the tab being edited leaves the model (closed · moved to another window), the edit also ends — a leftover `editingId` blocks matching the head DOM order.
  useEffect(() => {
    if (editingId !== null && !ids.includes(editingId)) setEditingId(null)
  }, [editingId, ids])
  const metaById = new Map(tabs.map(tab => [tab.id, tab]))
  // ADR-0505: Enter/Esc in the name field are the keymap's `tabbar > textInput` rows (`rename.commit` / `rename.cancel`,
  //   `keymap/coreBindings.ts`); the open field provides their handlers. No deps: the handlers close over this render's draft.
  useLayoutEffect(() => {
    const input = inputRef.current
    const tab = editingId === null ? undefined : metaById.get(editingId)
    if (input === null || tab === undefined) return
    const releaseCommit = provideWidgetHandler(input, 'rename.commit', () => commitEdit(tab, true))
    const releaseCancel = provideWidgetHandler(input, 'rename.cancel', cancelEdit)
    return () => {
      releaseCommit()
      releaseCancel()
    }
  })
  const source = useTabDragSource({
    label,
    tabs: ids,
    active,
    editing: editingId,
    nameOf: id => metaById.get(id)?.name ?? '',
    row: rowRef,
    add: addRef,
    canvas,
    pullFrame,
    titleRow,
    compact,
  })
  const { snapshot } = source
  const model = { tabs: ids, active }
  const mine = snapshot.window === label
  // The painted active = the tab whose canvas this window shows (including the R15 remaining tab · the tab waiting to be reverted — same value as `WindowLayout`).
  const shown = mine ? shownTab(snapshot.override, model) : active
  const motion = mine && stripHeld(snapshot.override, model) ? snapshot.motion : null
  const dragged =
    mine && (snapshot.override.phase === 'live' || snapshot.override.phase === 'ended') ? snapshot.override.view : null

  const order = motion === null ? ids : placeAt(ids, motion.view, motion.index)
  const at = motion === null ? -1 : order.indexOf(motion.view)
  const draggedAt = dragged === null ? -1 : order.indexOf(dragged)
  const bounds = stripBounds({
    available,
    count: order.length,
    active: motion !== null ? at : shown === null ? -1 : order.indexOf(shown),
    dragged: draggedAt >= 0 ? draggedAt : undefined,
    widthCap: WIDTH_CAP,
    activeExpanded: metaById.get(motion?.view ?? shown ?? '')?.expanded,
    titleWidth: compact ? titleWidth : null,
  })
  useLayoutEffect(() => {
    source.drawn.current = { order, bounds, available }
  })
  // Outside a drag too, the position-transition property stays `transform` and only the duration is 0 — by CSS Transitions rules, a duration-only change lets a transition in progress run to the end, while removing the property cuts it on the spot (measured on WebView2).
  //   Keep the duration until the frame where the drag is released — heads returning to the model order after cancel · rejection slide there.
  const dragOwned = mine && snapshot.override.phase !== 'idle'
  const wasDragOwned = useRef(false)
  useLayoutEffect(() => {
    wasDragOwned.current = dragOwned
  })
  const slide = `transform ${dragOwned || wasDragOwned.current ? slideMs(reducedMotion(), false) : 0}ms ${EASE_OUT_CSS}`
  const targets = motion === null ? null : slideTargets(bounds, at)
  const heads: DrawnHead[] = []
  order.forEach((id, i) => {
    let x =
      motion === null || targets === null
        ? bounds.visible[i]
          ? bounds.tabs[i].x0
          : null
        : i === at
          ? motion.settled
            ? bounds.tabs[i].x0
            : motion.left
          : targets[i]
    if (x === null) return
    let w = bounds.tabs[i].x1 - bounds.tabs[i].x0
    // A head being name-edited is widened to the standard width and drawn over its neighbors — in a narrow head the name input did not fit inside the head content's `overflow: hidden` (measured at head widths 42 · 62 · 86 px; not re-measured with the 22 px circle).
    //   Pull it left so the right end does not exceed the usable width, but stop at the row's left end (0) — if the usable width is narrower than the standard width the head can run 0..160 past it and cover `+`, and if hidden tabs put `+` inside the usable width it can cover part of `+`. A press on a covered neighbor head = `coveredHead`.
    if (motion === null && id === editingId && w < TAB_STANDARD_W) {
      w = TAB_STANDARD_W
      if (available !== null) x = Math.max(0, Math.min(x, available - w))
    }
    const following = motion !== null && i === at && !motion.settled
    heads.push({ id, x, w, transition: following ? 'none' : slide })
  })
  // `+` position — the same value as the right end of the tab bar zone (`stripZoneArea`).
  const end = tabsEnd(bounds)
  const marker = useLocalDrag(s => s.targetMarker)

  const domOrder = useDomOrder(
    heads.map(h => h.id),
    source.engaged,
    editingId !== null,
    rowRef,
  )
  const headById = new Map(heads.map(h => [h.id, h]))

  const activate = (view: string, button: number) => {
    const switching = button === 0 && metaById.has(view) && (view !== active || source.forceSwitch(view))
    activatedBy.current = switching ? view : null
    if (switching) onSwitch(view)
  }
  // A press in the area covered by the head (`id`) widened during name edit is a press on the head under it — otherwise a covered neighbor cannot be pressed until the edit ends. `null` where no head is under its pre-widening area (`+` · empty row).
  const coveredHead = (id: string, clientX: number): string | null => {
    const row = rowRef.current
    if (motion !== null || row === null) return null
    const x = clientX - row.getBoundingClientRect().left
    const under = (i: number) => bounds.visible[i] && x >= bounds.tabs[i].x0 && x < bounds.tabs[i].x1
    if (under(order.indexOf(id))) return null
    const j = order.findIndex((_, i) => under(i))
    return j < 0 ? null : order[j]
  }

  // Even after the order move is withdrawn, it is drawn over neighbors while going to its position — kept until the next drag (no difference when they do not overlap).
  const lastDragged = useRef<string | null>(null)
  useLayoutEffect(() => {
    if (motion !== null) lastDragged.current = motion.view
  })
  const topId = motion?.view ?? lastDragged.current

  // While an order move is drawn, hover is not painted — the press-moment hover would stay on a head that steps aside (whether the head lifts during an OS drag is untested — TRD §2-4 · M11).
  const [hovered, setHovered] = useState<string | null>(null)
  const activeId = shown
  const lit = (id: string) => id === activeId || (motion === null && id === hovered)
  // A head within `SEPARATOR_FADE_MS` of its hover ending — only the separators on both its sides come back gradually (`SEPARATOR_FADE_MS` head comment).
  const [hoverEnding, setHoverEnding] = useState<ReadonlySet<string>>(() => new Set())
  const hoverEndTimers = useRef(new Map<string, ReturnType<typeof setTimeout>>())
  useEffect(() => {
    const timers = hoverEndTimers.current
    return () => timers.forEach(clearTimeout)
  }, [])
  const endHover = (id: string) => {
    setHovered(h => (h === id ? null : h))
    clearTimeout(hoverEndTimers.current.get(id))
    setHoverEnding(s => new Set(s).add(id))
    hoverEndTimers.current.set(
      id,
      setTimeout(() => {
        hoverEndTimers.current.delete(id)
        setHoverEnding(s => {
          const next = new Set(s)
          next.delete(id)
          return next
        })
      }, SEPARATOR_FADE_MS),
    )
  }
  // The head that puts a separator on its left edge — one between each pair of drawn neighbors; visible only when neither neighbor is active · hovered, otherwise it disappears (not removed — the fade-in must show when it reappears) (Chrome).
  const leftNeighbour = new Map(heads.slice(1).map((h, k) => [h.id, heads[k].id]))
  const separatorShown = (id: string) => !lit(leftNeighbour.get(id)!) && !lit(id)
  const separatorFadesIn = (id: string) => hoverEnding.has(id) || hoverEnding.has(leftNeighbour.get(id)!)
  // One on the right edge of the last drawn head too — without it the × of the last inactive head and + looked stuck together (ADR-0298 decision 4). It hangs inside the head, so row width · + position stay the same.
  const trailingId = heads.length > 0 ? heads[heads.length - 1].id : null

  return (
    <div
      ref={barRef}
      data-testid="tab-bar"
      onMouseDownCapture={dropRestOfRun}
      onClickCapture={dropRestOfRun}
      onDoubleClickCapture={dropRestOfRun}
      onMouseDown={e => {
        if (e.detail < 2) collapseRun.current = e.target instanceof Element && e.target.closest('[data-testid="tab-collapse"]') !== null
      }}
      // ADR-0526: the keymap's `tabbar` area marker — its `window` target argument is read from here (`src/keymap/areas.ts`).
      data-window-label={label}
      // The empty width before the first head = window draggable area, like the row's empty part.
      {...dragProps()}
      style={{
        display: 'flex',
        alignItems: 'stretch',
        height: compact ? COMPACT_BAR_H : TAB_BAR_H,
        boxSizing: 'border-box',
        // Padding, not a part of the row — the row's left stays the left of the first head (`measure.ts`), and the clip below leaves the left flare.
        paddingLeft: compact ? COMPACT_INSET : TAB_STRIP_INSET,
        // In the title row only the tab bar shrinks — when the row narrows, the measured width (`useStripAvailable`) shrinks and tabs shrink first (TRD S26-window-chrome §7-1).
        flex: '1 1 0px',
        minWidth: 0,
        // Safeguard — even when the row is narrower than the heads · `+`, nothing is drawn over what is to its right (empty draggable area · number badge · window buttons). Clip horizontally only — `hidden` also clips vertically and would erase the active surface · flare (`bottom: -1`) straddling the 1px line under the bar.
        overflowX: 'clip',
        // ★Surface rule = the active tab shares the surface of the content (`--tab-active-bg`) so it continues into the canvas below, while the bar (`--tab-bar-bg`) differs in brightness★ — Chrome style (values per theme in `styles/theme.css`).
        //   Light · e-ink = the bar is one step darker than the content · dark = the bar is lighter so the active tab is the darkest (Zed Ayu Dark style — ADR-0298 decision 1).
        //   ☞ A layout with the active tab darker than the bar was reverted for light · e-ink (the active tab read as a hole); for dark ADR-0298 reversed it (with a #000 bar the active tab was invisible). Mixing in `--text` to lift the bar became a gray band at odds with the tree panel and was reverted.
        background: 'var(--tab-bar-bg)',
        // 1px line under the bar — broken only where the active surface · flare covers it. Only in e-ink does the line separate bar and content; in dark · light the surface brightness does, so it is transparent (its space remains so the row height is unchanged — removing the border grows the row by 1px, and the active surface's `bottom: -1` must be fixed together). Under a title the title row draws it.
        borderBottom: compact ? undefined : '1px solid var(--tab-bar-edge)',
        fontFamily: 'var(--font-ui)',
        fontSize: '12px',
        userSelect: 'none',
      }}
    >
      <div
        ref={rowRef}
        data-testid="tab-strip-row"
        // Empty space between tabs · after the last tab = window draggable area (itself only — not the heads · `+` · TRD S26-window-chrome §7-2).
        {...dragProps()}
        style={{ position: 'relative', flex: '1 1 0', minWidth: 0 }}
      >
        {domOrder.map(id => {
          const head = headById.get(id)!
          // `placeAt` also puts a dragged tab that is not in the model into the row — that head draws only position · width, without a name. The order move is drawn only when the tab list at drag start equals the model (`stripHeld`), so this appears unreachable (untested).
          const tab = metaById.get(id) ?? { id, name: '', named: false, expanded: false }
          const isActive = id === activeId
          const editing = editingId === id
          // Name · × share one foreground color — when active · hovered, `--tab-text` (= `--text` · ADR-0298 decision 8). One foreground is Chrome style (`tab.cc`); hover → `--text` is our choice (Chrome keeps a separate hover foreground — `kColorTabForegroundInactiveHoverFrameActive` · `tab_style.cc`). The title row swaps the two tokens for the dimmed look when the window is not frontmost (`styles/theme.css` · TRD S26-window-chrome §7-5).
          const fg = lit(id) ? 'var(--tab-text)' : 'var(--tab-text-inactive)'
          // Active at the moment of press (TRD §2-3 ①). A press on a head being edited is not a drag candidate, and a press on a covered neighbor's area commits the edit and only switches to that neighbor.
          const press = (e: ReactMouseEvent) => {
            if (editing) {
              const inInput = e.target instanceof Element && e.target.closest('input') !== null
              const under = e.button === 0 && !inInput ? coveredHead(id, e.clientX) : null
              if (under === null) return
              commitByLeaving(tab)
              activate(under, e.button)
              return
            }
            activate(id, e.button)
          }
          return (
            <div
              key={id}
              data-testid="tab"
              data-view-id={id}
              data-active={isActive ? 'true' : 'false'}
              draggable={source.draggable(id)}
              // The press is recorded in the capture phase — a drag started on the close button (which stops bubbling) can still be told apart, and since it precedes the switch (bubble handler below), the active tab before the press becomes that drag's `initial`.
              onPointerDownCapture={e => {
                activeBeforePress.current = active
                source.onPointerDown(e, id)
              }}
              // After a click on a collapse button only the mousedown tells whether the press goes on with that run: a pointer event has no `detail`.
              onPointerDown={e => {
                if (!collapseRun.current) press(e)
              }}
              onMouseDown={e => {
                if (collapseRun.current && !(e.target instanceof Element && e.target.closest('button') !== null)) press(e)
              }}
              onContextMenu={e => {
                if (!fingerPress() || editing) return
                e.preventDefault()
                setMenu({ view: id, before: activeBeforePress.current, at: { x: e.clientX, y: e.clientY } })
              }}
              onDragStart={e => source.onDragStart(e, id)}
              onDragEnd={e => source.onDragEnd(e, id)}
              // Anywhere on the head (including a narrow active head whose name field width is 0) — over the close button only when it is a click that button does not close.
              onDoubleClick={e => {
                if (editing || compact) return
                if (e.target instanceof Element && e.target.closest('button') !== null && activatedBy.current !== id) return
                beginEdit(tab)
              }}
              onPointerEnter={() => setHovered(id)}
              onPointerLeave={() => endHover(id)}
              style={{
                position: 'absolute',
                top: 0,
                bottom: 0,
                left: 0,
                width: head.w,
                transform: `translateX(${head.x}px)`,
                transition: head.transition,
                zIndex: editing ? 2 : id === topId ? 1 : undefined,
                boxSizing: 'border-box',
                cursor: compact ? 'default' : 'pointer',
                color: fg,
              }}
            >
              {maximized && <span aria-hidden data-testid="tab-press-above" style={compact ? PRESS_ABOVE_TITLE : PRESS_ABOVE} />}
              {/* The surface · flare · separator only draw (`pointer-events: none`) — the head box (press · grab decision) is unchanged, and a press on a flare sticking out over a neighbor belongs to the neighbor.
                  ★Do not bring back the accent underline★ — the 2px blue line stood out most in the frame and was the main culprit of the "high contrast" (compared with Orca). */}
              {compact ? (
                // The sign that the title can be dragged.
                motion === null && id === hovered && <span aria-hidden data-testid="tab-hover" style={COMPACT_TITLE_HOVER} />
              ) : isActive ? (
                <>
                  <span aria-hidden data-testid="tab-surface" style={ACTIVE_SURFACE} />
                  <span aria-hidden data-testid="tab-flare-left" style={FLARE_LEFT} />
                  <span aria-hidden data-testid="tab-flare-right" style={FLARE_RIGHT} />
                </>
              ) : editing ? (
                // Hide it so the neighbor's text covered by the widened edit head does not show through.
                <span aria-hidden style={EDIT_COVER} />
              ) : (
                lit(id) && <span aria-hidden data-testid="tab-hover" style={HOVER_SURFACE} />
              )}
              {leftNeighbour.has(id) && (
                <span aria-hidden data-testid="tab-separator" style={separatorStyle(separatorShown(id), separatorFadesIn(id))}>
                  <span style={SEPARATOR_LINE} />
                </span>
              )}
              {id === trailingId && !compact && (
                <span
                  aria-hidden
                  data-testid="tab-separator-trailing"
                  style={{ ...separatorStyle(!lit(id), hoverEnding.has(id)), left: undefined, right: -SEPARATOR_SLOT / 2 }}
                >
                  <span style={SEPARATOR_LINE} />
                </span>
              )}
              <div style={compact ? TITLE_CONTENT : HEAD_CONTENT}>
                {compactIcon !== null && <CompactTitleIcon icon={compactIcon} />}
                {editing ? (
                  <input
                    data-testid="tab-rename-input"
                    data-view-id={id}
                    value={draft}
                    autoFocus
                    // Calling select() from an inline callback ref here would rerun on every render and break typing (FIX 1).
                    ref={inputRef}
                    onChange={e => setDraft(e.target.value)}
                    // T-281 (docs/tracking.md): shield against a React Flow with its default keys, which listens on the whole window and takes Shift+Space typed
                    //   in an input. The reference graph turns those keys off (`ReferenceGraphSlot.tsx`). The keymap's window capture listener runs before this, so rows on this input are unaffected.
                    onKeyDown={e => e.stopPropagation()}
                    onBlur={() => commitByLeaving(tab)}
                    style={{
                      // ★Fit to content width★: with field-sizing:content the input takes only the draft text's width (a default input is fixed at the ~160px size attribute width); the browser measures real glyph width, so CJK · proportional fonts are exact (WebView2 = Chromium 123+). minWidth guards empty / one character, maxWidth is the upper limit.
                      fieldSizing: 'content',
                      minWidth: '3ch',
                      maxWidth: '160px',
                      font: 'inherit',
                      color: 'var(--text)',
                      background: 'var(--bg)',
                      border: '1px solid var(--accent)',
                      borderRadius: '2px',
                      padding: '0 2px',
                      outline: 'none',
                    }}
                  />
                ) : (
                  <span
                    data-testid="tab-name"
                    ref={compact ? setTitleEl : undefined}
                    style={compact ? { ...TITLE_NAME, maxWidth: titleRoom(available) } : NAME}
                  >
                    {tab.name}
                  </span>
                )}
                {unsaved?.has(id) && (
                  <span
                    data-testid="tab-unsaved"
                    aria-label={t('presetEditor.unsaved')}
                    title={t('presetEditor.unsaved')}
                    style={{ flex: '0 0 auto', color: 'var(--cue-unsaved)', fontSize: '8px', lineHeight: 1 }}
                  >
                    ●
                  </span>
                )}
                {/* Orca's "Collapse pane": the mark of a tab that one slot fills, and the way back by mouse. */}
                {tab.expanded && !editing && head.w >= TAB_EXPANDED_W && (
                  <IconButton
                    small
                    label={t('slot.collapse')}
                    // From the tab bar the key acts on the focused slot of the active tab.
                    title={withKey(t('slot.collapse'), labels('slot.toggleExpand', chain, { viewId: { value: id, fallback: active } }))}
                    testId="tab-collapse"
                    // As the close button: not a head press.
                    onPointerDown={e => e.stopPropagation()}
                    // Not the later click of a run that began elsewhere: the press before it showed this tab, or closed the one that stood here.
                    onClick={e => {
                      if (e.detail < 2) onCollapse(id)
                    }}
                    className={BUTTON_HOVER}
                    style={{ width: TAB_CLOSE_SIZE, height: TAB_CLOSE_SIZE, borderRadius: '50%', color: fg }}
                  >
                    <Minimize2 aria-hidden strokeWidth={CLOSE_ICON_STROKE} style={{ width: CLOSE_ICON, height: CLOSE_ICON }} />
                  </IconButton>
                )}
                {/* Like Chrome, an inactive head narrower than the active minimum width hides the close button (`layout.ts` `TAB_MIN_ACTIVE_W`). */}
                {!compact && (isActive || head.w >= TAB_MIN_ACTIVE_W) && (
                  <button
                    type="button"
                    aria-label={t('tab.close', { name: tab.name })}
                    title={withKey(t('tab.close', { name: tab.name }), labels('tab.close', chain, closeTarget(id)))}
                    data-testid="tab-close"
                    // A close button press is not a head press (switch · drag).
                    onPointerDown={e => e.stopPropagation()}
                    // The close button of the tab being name-edited does not take input focus on press — otherwise the blur commit would redraw the head (the widened head shrinks and the button moves to the head's right end), the button would slip from under the cursor and that click could not close. A press on another tab's close button commits the edit as usual.
                    onMouseDown={editing ? e => e.preventDefault() : undefined}
                    onClick={e => {
                      // In the same run of clicks (detail ≥ 2), the earlier press made this tab active and this button just appeared under the cursor — do not close (double-clicking an inactive head in a narrow tab bar closed the tab). The close button of the next tab pushed in while closing by repeated clicks does close.
                      if (e.detail >= 2 && activatedBy.current === id) return
                      activatedBy.current = null
                      onClose(id)
                    }}
                    className={BUTTON_HOVER}
                    style={{ ...CLOSE_STYLE, color: fg }}
                  >
                    <X aria-hidden size={CLOSE_ICON} strokeWidth={CLOSE_ICON_STROKE} />
                  </button>
                )}
              </div>
            </div>
          )
        })}
        {!compact && (
          <button
            ref={addRef}
            type="button"
            aria-label={t('tab.create')}
            title={withKey(t('tab.create'), labels('tab.create', chain, windowTarget))}
            data-testid="tab-add"
            onClick={onCreate}
            className="group/add"
            style={{ ...ADD_STYLE, transform: `translateX(${end}px)`, transition: slide }}
          >
            <span aria-hidden data-testid="tab-add-circle" className={ADD_HOVER} style={ADD_CIRCLE}>
              <Plus size={ADD_ICON} strokeWidth={2} />
            </span>
          </button>
        )}
        {marker !== null && (
          <span
            aria-hidden
            data-testid="tab-drop-marker"
            style={{ ...MARKER_STYLE, transform: `translateX(${marker - MARKER_W / 2}px)` }}
          />
        )}
      </div>
      {menu !== null && metaById.has(menu.view) && (
        <TabMenu
          {...menu}
          label={label}
          tabs={tabs}
          onRename={() => beginEdit(metaById.get(menu.view)!)}
          onCloseTab={() => onClose(menu.view)}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  )
}

// Head · `+` buttons = an icon in a circle painted on hover (Chrome's ink drop highlight, opacity 0.16 — `--tab-button-hover-bg`). `+` = Chrome's `kIconSize` 16 in `kButtonSize` 28 (`tab_strip_control_button.cc`).
//   × = a 22 circle, larger than the hover shape of Chrome's close button (`kTabCloseButtonSize` 16) by the user's choice, so do not shrink it. The button that shows all slots of the tab again (ADR-0574) has the same circle, icon size and stroke, so the two weigh the same. Stroke in lucide units (24 per glyph width).
// ADR-0572
const CLOSE_ICON = 13
const CLOSE_ICON_STROKE = 3
const ADD_ICON = 16
// ★Keep class names as whole strings★ — Tailwind scans source text, so joined fragments produce no classes. Do not put the hover color in inline `background` — inline beats the class and the hover circle disappears.
//   On its fill a glyph has the colour of a window in front, for the dimmed one is under 3:1 there. `!` = over the inline color the button shares with its head.
const BUTTON_HOVER = 'bg-transparent hover:bg-[var(--tab-button-hover-bg)] hover:text-[color:var(--text)]!'
const ADD_HOVER = 'group-hover/add:bg-[var(--tab-button-hover-bg)] group-hover/add:text-[color:var(--grey-bar-text)]'

const CLOSE_STYLE: CSSProperties = {
  flexShrink: 0,
  width: TAB_CLOSE_SIZE,
  height: TAB_CLOSE_SIZE,
  borderRadius: '50%',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  padding: 0,
  border: 'none',
  cursor: 'pointer',
}

// Do not add horizontal margin — the usable width is row width − the `+` border box width (`measure.ts`), so the gap before the circle is left padding (box = `TAB_ADD_GAP` + `TAB_ADD_SIZE`). The hover circle is painted only on the inner circle (Tailwind `group-hover/add`).
const ADD_STYLE: CSSProperties = {
  position: 'absolute',
  top: 0,
  bottom: 0,
  left: 0,
  display: 'flex',
  alignItems: 'center',
  background: 'transparent',
  border: 'none',
  // Same token as the resting gray of ×.
  color: 'var(--tab-text-inactive)',
  cursor: 'pointer',
  padding: `0 0 0 ${TAB_ADD_GAP}px`,
}

const ADD_CIRCLE: CSSProperties = {
  width: TAB_ADD_SIZE,
  height: TAB_ADD_SIZE,
  borderRadius: '50%',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
}

const REDUCED_MOTION = '(prefers-reduced-motion: reduce)'

/** Chrome's rich animations off — step-aside time 0 (`reorderGeometry.slideMs`). */
function reducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia(REDUCED_MOTION).matches
}

/** The order made by removing `view` from `ids` and inserting it at position `index` of that list (out of range = the nearest end). */
function placeAt(ids: readonly string[], view: string, index: number): string[] {
  const others = ids.filter(id => id !== view)
  const k = Math.min(Math.max(index, 0), others.length)
  return [...others.slice(0, k), view, ...others.slice(k)]
}

// While the window is maximized the bar above a head belongs to that head, so a press at the top edge of the screen reaches the tab — Chrome does not extend the drag handle above tabs there (Chromium `TabStrip::CanExtendDragHandle`). In normal state it is a window draggable area (`metrics.ts` `TOP_GAP`).
// ADR-0303
const pressAbove = (gap: number): CSSProperties => ({ position: 'absolute', top: -gap, height: gap, left: 0, right: 0 })
const PRESS_ABOVE = pressAbove(TOP_GAP)
const PRESS_ABOVE_TITLE = pressAbove(COMPACT_TOP_GAP)

// Active tab shape = exactly Chrome (PRD R27 · ADR-0295 decision 1 · Chromium `tab_style.cc` `GetTopCornerRadius` · `GetBottomCornerRadius`) — top corner radius and bottom outer flare radius differ.
const CORNER_RADIUS = 10
const FLARE_RADIUS = 12

// The flare (`FLARE_*`) sticks out of the head, so the head itself has no `overflow: hidden` — clipping is done by this content area.
const HEAD_CONTENT: CSSProperties = {
  position: 'absolute',
  top: 0,
  bottom: 0,
  left: 0,
  right: 0,
  boxSizing: 'border-box',
  overflow: 'hidden',
  display: 'flex',
  alignItems: 'center',
  gap: TAB_HEAD_GAP,
  padding: `0 ${TAB_HEAD_PAD_RIGHT}px 0 ${TAB_HEAD_PAD_LEFT}px`,
  whiteSpace: 'nowrap',
}

// ADR-0599: over the hover fill, which stands before it.
const TITLE_CONTENT: CSSProperties = { ...COMPACT_TITLE_BOX, position: 'absolute', top: 0, left: 0, right: 0, overflow: 'hidden' }

const NAME: CSSProperties = { flex: '1 1 auto', minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis' }
// ADR-0594: a title is as wide as its text, whatever its head's width: the head takes its width from it (`useTitleWidth`), so it must not follow the head.
const TITLE_NAME: CSSProperties = { ...COMPACT_TITLE_TEXT, flex: '0 0 auto' }
/** The widest a title may be before it is cut with an ellipsis: a tab's limit, and the row's. */
const titleRoom = (available: number | null): number => Math.max(0, Math.min(TAB_STANDARD_W, available ?? Infinity) - COMPACT_TITLE_PAD)

// `bottom: -1` = also covers the border (1px) under the bar so it joins the content without a break.
const ACTIVE_SURFACE: CSSProperties = {
  position: 'absolute',
  top: 0,
  bottom: -1,
  left: 0,
  right: 0,
  borderRadius: `${CORNER_RADIUS}px ${CORNER_RADIUS}px 0 0`,
  background: 'var(--tab-active-bg)',
  pointerEvents: 'none',
}

// Concave flares at the two bottom corners of the active surface — in a square of the outside-radius width outside the head, paint only outside the circle centered on the outer top corner.
const flare = (side: 'left' | 'right'): CSSProperties => ({
  position: 'absolute',
  bottom: -1,
  left: side === 'left' ? -FLARE_RADIUS : undefined,
  right: side === 'right' ? -FLARE_RADIUS : undefined,
  width: FLARE_RADIUS,
  height: FLARE_RADIUS,
  background: `radial-gradient(circle at ${side === 'left' ? '0 0' : '100% 0'}, transparent ${FLARE_RADIUS - 0.5}px, var(--tab-active-bg) ${FLARE_RADIUS}px)`,
  pointerEvents: 'none',
})
const FLARE_LEFT = flare('left')
const FLARE_RIGHT = flare('right')

// Leave the bottom 2px empty — so the hover surface does not cover the flare of the neighboring active tab.
const HOVER_SURFACE: CSSProperties = {
  position: 'absolute',
  top: 0,
  bottom: 2,
  left: 2,
  right: 2,
  borderRadius: '6px',
  background: 'var(--tab-hover-bg)',
  pointerEvents: 'none',
}

const EDIT_COVER: CSSProperties = {
  position: 'absolute',
  inset: 0,
  background: 'var(--tab-bar-bg)',
  pointerEvents: 'none',
}

// Insertion position for a drag from another window — VS Code's 2 px vertical line (TRD §4-3 · W13 · U2 ②, straddling both heads' ends by 1 px each). x = tab bar coordinates (`localDrag` `targetMarker`, written by that window's root dragover).
const MARKER_W = 2
const MARKER_STYLE: CSSProperties = {
  position: 'absolute',
  top: 0,
  bottom: 0,
  left: 0,
  width: MARKER_W,
  background: 'var(--accent)',
  pointerEvents: 'none',
  zIndex: 3,
}

// Separator = Chrome's (Chromium `tab_style.cc` `kSeparator*` · `horizontal_tab_style_views.cc` `GetSeparatorBounds`): height 16 · side margin 2 · rounding = half the thickness · centred in the head's height. ★Thickness 1, not Chrome's 2, is the user's★.
//   The margin · thickness · margin area hangs at the middle of the boundary with the neighbor head — Chrome puts it in the region where tabs overlap (18), but our heads do not overlap (`tabStrip/layout.ts` head).
// ADR-0572
const SEPARATOR_W = 1
const SEPARATOR_H = 16
const SEPARATOR_MARGIN = 2
const SEPARATOR_SLOT = SEPARATOR_MARGIN + SEPARATOR_W + SEPARATOR_MARGIN
// Disappearing · appearing = exactly Chrome source (PRD R27 · Q23) — the separator next to a tab whose background is visible (active · hovered) disappears immediately (0 before interpolating the hover value — `horizontal_tab_style_views.cc` `GetSeparatorOpacity`).
//   Fading is only for coming back, on both sides of a head whose hover has ended — opacity = 1 − that head's hover value (`GetHoverInterpolatedSeparatorOpacity`), appearing while the hover value falls (`glow_hover_controller.h` default 200 ms · `Tween::EASE_IN` when turning off). A separator that comes back because the active tab moved appears immediately.
const SEPARATOR_FADE_MS = 200
// `Tween::EASE_IN` `t²` (tween.cc#37-38) in CSS — the same form as `EASE_OUT_CSS`.
const EASE_IN_CSS = 'cubic-bezier(0.3333, 0, 0.6667, 0.3333)'
const SEPARATOR_SLOT_STYLE: CSSProperties = {
  position: 'absolute',
  top: 0,
  bottom: 0,
  left: -SEPARATOR_SLOT / 2,
  width: SEPARATOR_SLOT,
  boxSizing: 'border-box',
  padding: `0 ${SEPARATOR_MARGIN}px`,
  display: 'flex',
  alignItems: 'center',
  pointerEvents: 'none',
}
const SEPARATOR_LINE: CSSProperties = {
  width: SEPARATOR_W,
  height: SEPARATOR_H,
  flexShrink: 0,
  borderRadius: SEPARATOR_W / 2,
  background: 'var(--tab-separator)',
}
const separatorStyle = (shown: boolean, fadesIn: boolean): CSSProperties => ({
  ...SEPARATOR_SLOT_STYLE,
  opacity: shown ? 1 : 0,
  transition: shown && fadesIn ? `opacity ${SEPARATOR_FADE_MS}ms ${EASE_IN_CSS}` : undefined,
})

/**
 * Width the heads can use (row width − `+` width — the formula the hook measures at drag time), re-measured whenever the row size changes. Row height 0 = no layout (before measuring · jsdom · `display: none`) → `null` = no limit.
 * ★Width 0 is a measured value★ — a window narrower than the title row's minimum width gives row width 0, and treating that as `null` would stand every head at the standard width and cover the empty draggable area · number badge · window buttons.
 */
function useStripAvailable(
  row: RefObject<HTMLElement | null>,
  add: RefObject<HTMLElement | null>,
  compact: boolean,
): number | null {
  const [available, setAvailable] = useState<number | null>(null)
  useLayoutEffect(() => {
    const el = row.current
    if (el === null) return
    const measure = () => {
      const m = measureStrip({ row: el, add: add.current })
      setAvailable(m.row.y1 > m.row.y0 ? m.available : null)
    }
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
    // `compact`: `+` comes or goes with it, and no size of the row tells that.
  }, [row, add, compact])
  return available
}

/** Width the head needs for the title `el`, its icon and padding included, re-measured whenever that size changes; `null` = none is drawn or it has no layout (jsdom). */
function useTitleWidth(el: HTMLElement | null, name: string | undefined, available: number | null): number | null {
  const [width, setWidth] = useState<number | null>(null)
  useLayoutEffect(() => {
    if (el === null) return
    const measure = () => {
      const w = el.getBoundingClientRect().width
      setWidth(w > 0 ? w + COMPACT_TITLE_PAD : null)
    }
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [el, name, available])
  return width
}

/**
 * Head DOM order (head comment 「DOM order」) — at rest it is the visible order (`visual`); otherwise the heads already drawn stay in place and a new head is appended at the end. At rest = no name edit, the drag hook has released the press (`engaged`), and all the tab bar's transitions have ended.
 */
function useDomOrder(
  visual: string[],
  engaged: boolean,
  editing: boolean,
  row: RefObject<HTMLElement | null>,
): string[] {
  // `false` while the drag hook holds the press · `true` once it is released and transitions have finished and it is time to match.
  const [synced, setSynced] = useState(true)
  const committed = useRef<string[]>([])

  useEffect(() => {
    if (engaged) {
      setSynced(false)
      return
    }
    if (synced || editing) return
    let live = true
    const step = (): void => {
      if (!live) return
      // `getAnimations` updates styles first, so it also counts the position transition just drawn (Web Animations spec · not measured on WebView2). One that ended and remains as fill has `finished` already resolved, so counting it makes the wait spin in place. jsdom has none.
      const running = (row.current?.getAnimations?.({ subtree: true }) ?? []).filter(
        a => a.playState === 'running' || a.pending,
      )
      if (running.length === 0) setSynced(true)
      else void Promise.allSettled(running.map(a => a.finished)).then(step)
    }
    // Match after the click following the release has gone — moving heads in between (detach and reattach) may keep the click from reaching the head and break double-click rename (not measured on WebView2).
    const timer = setTimeout(step, 0)
    return () => {
      live = false
      clearTimeout(timer)
    }
  }, [engaged, editing, synced, row])

  let order: string[]
  if (synced && !engaged && !editing) {
    order = visual
  } else {
    const drawn = new Set(visual)
    order = committed.current.filter(id => drawn.has(id))
    const kept = new Set(order)
    for (const id of visual) if (!kept.has(id)) order.push(id)
  }
  useLayoutEffect(() => {
    committed.current = order
  })
  return order
}
