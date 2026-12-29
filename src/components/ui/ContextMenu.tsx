// The app's one context menu — rows, separators, red, disabled and checked rows, up to two submenu levels — placed through `FloatingLayer`
//   (PRD R59: no per-feature copy). Its role is drawing: a row's action is the caller's `onSelect`, so the slot menu routes it to the command
//   registry (`SlotContextMenu`) and a screen to its own handler. How it closes and where the focus goes then is `usePopup`'s; it also closes
//   after a row runs, whose action has the focus back at the opener.
// Keyboard (WAI-ARIA menu pattern): the focus moves into the menu when it opens — to the menu itself, not its first row; ↑ / ↓ (wrapping),
//   Home / End move between enabled rows; → / Enter / Space open a submenu and ← / Esc close it; Enter / Space run a row; Esc and Tab close
//   the menu. Handled keys go no further (to the React tree around the opener). No type-ahead.
// ADR-0530, ADR-0533: Esc is the keymap's `popup` row (`popup.close`), whose handler each open submenu provides beside the menu's own; the
//   Esc branches here and in `usePopup` act only where no keymap runs (`escIsOwn`): with one, an unbound Esc leaves the menu open.
// A click, a double click and a contextmenu inside it go no further, on its padding too: React bubbles them through the portal to the opener's
//   ancestors, where a row selects or opens itself and a slot opens its own menu (`LayoutLeaf.tsx`) — and the Menu key's contextmenu should land here: read from Chromium's code (sent on keyup) and this menu
//   taking the focus as soon as it is shown; unverified in WebView2 (QA, live).
// ADR-0493

import { useContext, useEffect, useLayoutEffect, useReducer, useRef, useState } from 'react'
import type { CSSProperties, KeyboardEvent, ReactNode, RefObject } from 'react'

import { useBackLayer } from '../../device/backLayers'
import { tick } from '../../device/haptics'
import { useLanguage } from '../../i18n/react'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'
import FloatingLayer from './FloatingLayer'
import { FLOATING_MARGIN, placeFloating, viewportRect, type FloatingAnchor, type Rect } from './floatingPlacement'
import { GroupOffContext } from './groupOff'
import { escIsOwn, usePopup, type Popup } from './usePopup'
import './uiParts.css'

/** One row — an action (`onSelect`) or a submenu (`children`, two levels at most: a third level's `children` are ignored, ADR-0514). A disabled submenu row does not open. */
export interface ContextMenuItem {
  /** Unique among its siblings; carried in the row's marker attribute for tests and automation. */
  id: string
  label: string
  /** Drawn before the label. */
  icon?: ReactNode
  /** Draws a separator above the row. */
  separatorBefore?: boolean
  /** Defined = a check row (`menuitemcheckbox`) drawn on or off. */
  checked?: boolean
  /** It removes something for good: red text (ui-rules R34). Not drawn on a submenu row. */
  danger?: boolean
  /** Drawn dimmed; pressing it neither runs nor closes, and a submenu row does not open. */
  disabled?: boolean
  /** Why it is disabled — the row's tooltip while it is. Not drawn on a submenu row. */
  disabledReason?: string
  /** The key that runs the row's action here, drawn right-aligned (ADR-0535 — the caller works it out); absent = none. */
  keyLabel?: string
  onSelect?: () => void
  children?: ContextMenuItem[]
}

/**
 * Where the menu opens: the pointer position (viewport px) of a right-click, or a rectangle — the row the menu was opened for from
 * the keyboard, or the button that opened it — under that rectangle at its left edge, above it (clear of it) when there is no room
 * below. A point would flip to just above itself, over the row or button.
 */
export type ContextMenuPlace = { x: number; y: number; rect?: never } | { rect: Rect; x?: never; y?: never }

export type ContextMenuProps = ContextMenuPlace & {
  items: ContextMenuItem[]
  /** A line above the rows that says what they choose; it names the menu too. */
  heading?: string
  /** Called at most once per opening. */
  onClose: () => void
  /**
   * The marker attribute prefix: rows carry `data-<prefix>-item`, submenu rows `data-<prefix>-container`, submenus
   * `data-<prefix>-flyout`, disabled rows `data-<prefix>-disabled`, key labels `data-<prefix>-key`. Default `context-menu`.
   */
  markerPrefix?: string
  /** false only for `SlotContextMenu` — see `FloatingLayer`'s `portal`. */
  portal?: boolean
  /** Where the focus goes when the menu closes holding it and its opener cannot take it; absent = the slot's root, if any (`returnFocus`). */
  focusFallback?: () => HTMLElement | null
  /** Set to the menu's element while it is mounted. */
  menuRef?: RefObject<HTMLDivElement | null>
}

// Windows' default menu show delay (`MenuShowDelay`) is 400 ms; the submenu waits a little less before closing on pointer leave, so a
//   diagonal move from its row toward its flyout that cuts across the space outside both does not close it.
export const SUBMENU_CLOSE_DELAY_MS = 300

// Not `placeFloating`: its flip to the left needs FLOATING_MARGIN of room and it pushes from the row's right edge — folding it in would move the flyout in those edge cases.
export function flyoutPosition(
  anchorLeft: number,
  anchorRight: number,
  anchorTop: number,
  fw: number,
  fh: number,
  vw: number,
  vh: number,
): { top: number; left: number } {
  const fitsRight = anchorRight + fw <= vw
  const fitsLeft = anchorLeft - fw >= FLOATING_MARGIN
  // Neither side fits: the wider one, so that pulled into the window below it covers as little of its row as it can.
  const left = fitsRight
    ? anchorRight
    : fitsLeft || anchorLeft > vw - anchorRight
      ? anchorLeft - fw
      : anchorRight
  // Pulled into the window when it still overflows.
  const clampedLeft = Math.max(FLOATING_MARGIN, Math.min(left, Math.max(FLOATING_MARGIN, vw - fw - FLOATING_MARGIN)))
  const top =
    anchorTop + fh > vh ? Math.max(FLOATING_MARGIN, Math.min(anchorTop, vh - fh - FLOATING_MARGIN)) : anchorTop
  return { top, left: clampedLeft }
}

/** The menu and its submenus: the shared popup frame with the menu's own spacing (`uiParts.css`). */
const MENU_CLASS = 'ui-popup-frame ui-menu'
// Its natural width wherever it sits: a fixed box with no width shrinks to the room left of the window edge, so one measured near the
//   right edge would never flip.
const MENU_STYLE: CSSProperties = { width: 'max-content' }
const ROW_STYLE: CSSProperties = { display: 'flex' }
/**
 * A submenu is never wider (its labels wrap) or taller (it scrolls inside) than the window, so placement can keep it inside; the menu
 * itself is capped by `FloatingLayer`.
 */
const FLYOUT_CAP: CSSProperties = {
  maxWidth: `calc(100vw - ${2 * FLOATING_MARGIN}px)`,
  maxHeight: `calc(100vh - ${2 * FLOATING_MARGIN}px)`,
  overflow: 'auto',
}

/** The rows of `menu` itself (not of a submenu inside it) that can be focused. */
function enabledRows(menu: Element): HTMLElement[] {
  return [...menu.querySelectorAll<HTMLElement>('[role^="menuitem"]')].filter(
    r => r.closest('[role="menu"]') === menu && r.getAttribute('aria-disabled') !== 'true',
  )
}

/** ↑ / ↓ / Home / End inside the menu holding the focus; `false` = not such a key. */
function moveFocus(e: KeyboardEvent<HTMLElement>, top: HTMLElement): boolean {
  const active = document.activeElement as HTMLElement | null
  const menu = active?.closest<HTMLElement>('[role="menu"]') ?? top
  const rows = enabledRows(menu)
  if (rows.length === 0) return ['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)
  const at = active ? rows.indexOf(active) : -1
  const last = rows.length - 1
  const next =
    e.key === 'ArrowDown' ? (at < 0 || at === last ? 0 : at + 1)
    : e.key === 'ArrowUp' ? (at <= 0 ? last : at - 1)
    : e.key === 'Home' ? 0
    : e.key === 'End' ? last
    : null
  if (next === null) return false
  rows[next].focus()
  return true
}

export default function ContextMenu(props: ContextMenuProps) {
  const { items, heading, onClose, markerPrefix = 'context-menu', portal = true } = props
  const anchor: FloatingAnchor = props.rect ? { kind: 'side', rect: props.rect, side: 'bottom' } : { kind: 'point', x: props.x, y: props.y }
  const own = useRef<HTMLDivElement>(null)
  const ref = props.menuRef ?? own
  // ADR-0373: a language switch changes the labels and so the menu size — re-render so the layer measures again.
  useLanguage()
  const popup = usePopup(ref, { onClose, focusFallback: props.focusFallback, closesUnderDialog: true, onShown: tick })
  // The layer moves its box without rendering its rows — an open submenu follows its row only when it is rendered (and measured) again.
  const [, onMoved] = useReducer((n: number) => n + 1, 0)
  const onPlaced = () => {
    popup.layer.onPlaced?.()
    onMoved()
  }

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (moveFocus(e, ref.current!)) {
      e.preventDefault()
      e.stopPropagation()
      return
    }
    if (e.key === 'Enter' || e.key === ' ') {
      const active = document.activeElement as HTMLElement | null
      if (active && active !== ref.current && ref.current!.contains(active)) active.click()
    } else if (e.key === 'Tab') {
      popup.dismiss()
    } else {
      popup.onKeyDown(e)
      return
    }
    e.preventDefault()
    e.stopPropagation()
  }

  return (
    <FloatingLayer
      {...popup.layer}
      ref={ref}
      layer="menu"
      anchor={anchor}
      portal={portal}
      onPlaced={onPlaced}
      role="menu"
      aria-label={heading}
      onKeyDown={onKeyDown}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation()
      }}
      onClick={e => e.stopPropagation()}
      onDoubleClick={e => e.stopPropagation()}
      className={MENU_CLASS}
      style={{ ...MENU_STYLE, fontSize: '13px' }}
    >
      {heading !== undefined && (
        <div aria-hidden="true" className="ui-menu-heading">
          {heading}
        </div>
      )}
      {items.map(item => (
        <div key={item.id} role="none">
          {item.separatorBefore && <div role="separator" className="ui-menu-separator" />}
          <MenuRow item={item} prefix={markerPrefix} act={popup.act} level={1} />
        </div>
      ))}
    </FloatingLayer>
  )
}

/** Whether a row can be run or opened: its own `disabled`, and the settings group its menu was opened from, which can turn off under an open menu. */
function useRowEnabled(item: ContextMenuItem): boolean {
  const groupOff = useContext(GroupOffContext)
  return !item.disabled && !groupOff
}

/** One action row — top level and submenu children draw the same thing. */
function LeafRow({ item, prefix, act }: { item: ContextMenuItem; prefix: string; act: Popup['act'] }) {
  const enabled = useRowEnabled(item)
  return (
    <div
      {...{ [`data-${prefix}-item`]: item.id }}
      {...(item.checked === undefined ? { role: 'menuitem' } : { role: 'menuitemcheckbox', 'aria-checked': item.checked })}
      {...(enabled ? {} : { 'aria-disabled': true, [`data-${prefix}-disabled`]: '' })}
      tabIndex={-1}
      title={item.disabled ? item.disabledReason : undefined}
      data-danger={item.danger ? '' : undefined}
      className="ui-menu-row"
      style={ROW_STYLE}
      onClick={e => {
        e.stopPropagation()
        if (enabled) act(item.onSelect)
      }}
    >
      {item.checked !== undefined && (
        <span aria-hidden="true" style={{ width: '1.2em', flexShrink: 0, marginRight: '-12px' }}>
          {item.checked ? '✓' : ''}
        </span>
      )}
      {item.icon}
      {item.label}
      {item.keyLabel !== undefined && (
        <span {...{ [`data-${prefix}-key`]: '' }} data-menu-hint="" style={{ marginLeft: 'auto' }}>
          {item.keyLabel}
        </span>
      )}
    </div>
  )
}

/**
 * `level` = the submenu level this row's flyout opens at (1 = from the menu itself, 2 = from a flyout row; ADR-0514 stops at 2).
 * `keepParentOpen` = cancels a pending pointer-leave close of the row whose flyout holds this one (level 2 only).
 */
function MenuRow({
  item,
  prefix,
  act,
  level,
  keepParentOpen,
}: {
  item: ContextMenuItem
  prefix: string
  act: Popup['act']
  level: 1 | 2
  keepParentOpen?: () => void
}) {
  const isContainer = !!item.children && item.children.length > 0
  const rowRef = useRef<HTMLDivElement>(null)
  const flyoutRef = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)
  const [flyoutPos, setFlyoutPos] = useState<{ top: number; left: number } | null>(null)
  const itemRef = useRef<HTMLDivElement>(null)
  // Opened from the keyboard: its first row takes the focus once the flyout is placed (it is hidden, so unfocusable, before).
  const [focusChild, setFocusChild] = useState(false)
  // ADR-0373: the flyout's size follows its labels' language — measure again on a switch.
  useLanguage()
  const enabled = useRowEnabled(item)
  const closeTimer = useRef<number | null>(null)
  const cancelClose = () => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current)
    closeTimer.current = null
  }
  // Every close of the submenu goes through here: a focused row inside it would go with it and leave the focus on <body>, where
  //   the menu's keys no longer reach — so the focus moves to the submenu's own row first.
  const closeSubmenu = () => {
    cancelClose()
    if (flyoutRef.current?.contains(document.activeElement)) itemRef.current?.focus()
    setOpen(false)
    setFlyoutPos(null)
  }
  // Every open cancels a pending pointer-leave close, so it cannot shut a submenu that the pointer came back to or the keyboard opened.
  const openSubmenu = () => {
    cancelClose()
    setOpen(true)
  }
  const closeSubmenuSoon = () => {
    cancelClose()
    closeTimer.current = window.setTimeout(closeSubmenu, SUBMENU_CLOSE_DELAY_MS)
  }
  useEffect(() => cancelClose, [])
  // Disabled while open: close, so the row is not left expanded and does not reopen from the old state when enabled again.
  useLayoutEffect(() => {
    if (open && !enabled) closeSubmenu()
  })

  // Measured after every render, not on chosen deps: the row moves and widens with the menu or the flyout holding it (their placing,
  //   their labels and keys) and the flyout with its own rows. Equal coordinates keep the state, so this settles.
  useLayoutEffect(() => {
    if (!isContainer || !open || !rowRef.current || !flyoutRef.current) return
    const anchor = rowRef.current.getBoundingClientRect()
    const fly = flyoutRef.current.getBoundingClientRect()
    const next =
      level === 1
        ? flyoutPosition(anchor.left, anchor.right, anchor.top, fly.width, fly.height, window.innerWidth, window.innerHeight)
        // ADR-0498 · ADR-0514: the second level is a new floating part, so it takes the shared rule; the first level is not yet moved.
        : placeFloating({
            anchor: { kind: 'side', rect: anchor, side: 'right' },
            size: { width: fly.width, height: fly.height },
            boundary: viewportRect(),
            gap: 0,
          })
    setFlyoutPos(prev => (prev !== null && prev.top === next.top && prev.left === next.left ? prev : { top: next.top, left: next.left }))
  })

  // ADR-0530: the keymap's Esc row in the flyout closes the flyout alone. It takes the key before the rows' `onKeyDownCapture`, so it
  //   keeps the outer flyout open itself.
  const closeByKey = useRef(() => {})
  closeByKey.current = () => {
    keepParentOpen?.()
    closeSubmenu()
  }
  useLayoutEffect(() => {
    const flyout = flyoutRef.current
    if (!open || flyout === null) return
    return provideWidgetHandler(flyout, 'popup.close', () => closeByKey.current())
  }, [open])
  useBackLayer(open ? closeSubmenu : null)

  useEffect(() => {
    if (!open || !focusChild || !flyoutPos || !flyoutRef.current) return
    enabledRows(flyoutRef.current)[0]?.focus()
    setFocusChild(false)
  }, [open, focusChild, flyoutPos])

  // A window resize moves the parent menu (FloatingLayer) but not this fixed flyout — close it; hovering the row opens and measures it again.
  useEffect(() => {
    if (!open) return
    window.addEventListener('resize', closeSubmenu)
    return () => window.removeEventListener('resize', closeSubmenu)
  }, [open])

  if (!isContainer) return <LeafRow item={item} prefix={prefix} act={act} />

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!enabled) return
    const inFlyout = flyoutRef.current?.contains(e.target as Node) ?? false
    if (!inFlyout && e.target === itemRef.current && (e.key === 'ArrowRight' || e.key === 'Enter' || e.key === ' ')) {
      openSubmenu()
      setFocusChild(true)
    } else if (inFlyout && (e.key === 'ArrowLeft' || (e.key === 'Escape' && escIsOwn()))) {
      closeSubmenu()
    } else {
      return
    }
    e.preventDefault()
    e.stopPropagation()
  }

  return (
    <div
      ref={rowRef}
      {...{ [`data-${prefix}-container`]: item.id }}
      role="none"
      style={{ position: 'relative' }}
      // The flyout is inside this element, so the pointer reaching it (or coming back to the row) counts as entering.
      onMouseEnter={enabled ? openSubmenu : undefined}
      onMouseLeave={closeSubmenuSoon}
      // Any key inside this row or its flyouts keeps it open: the capture phase reaches every ancestor row before a nested row
      //   stops the key, so a pointer-leave close pending on an outer row cannot shut the flyout the keyboard is working in.
      onKeyDownCapture={cancelClose}
      onKeyDown={onKeyDown}
      // The focus left the row and its submenu (↑ / ↓ to another row): the submenu closes.
      onBlur={e => {
        if (open && !e.currentTarget.contains(e.relatedTarget as Node | null)) closeSubmenu()
      }}
    >
      <div
        role="menuitem"
        aria-haspopup="menu"
        aria-expanded={open}
        {...(enabled ? {} : { 'aria-disabled': true, [`data-${prefix}-disabled`]: '' })}
        className="ui-menu-row"
        style={ROW_STYLE}
        ref={itemRef}
        tabIndex={-1}
      >
        <span>{item.label}</span>
        <span data-menu-hint="" style={{ marginLeft: 'auto' }}>▸</span>
      </div>
      {open && (
        <div
          ref={flyoutRef}
          {...{ [`data-${prefix}-flyout`]: item.id }}
          role="menu"
          className={MENU_CLASS}
          style={{
            ...MENU_STYLE,
            ...FLYOUT_CAP,
            position: 'fixed',
            top: flyoutPos?.top ?? 0,
            left: flyoutPos?.left ?? 0,
            // Hidden before measuring (flyoutPos=null) to hide the jump (shown after clamping).
            visibility: flyoutPos ? 'visible' : 'hidden',
            // Over the rows after its own; what is over the menu itself is `layers.ts`'s — the menu is a stacking context.
            zIndex: 1,
          }}
        >
          {item.children!.map(child =>
            level === 1 ? (
              <MenuRow key={child.id} item={child} prefix={prefix} act={act} level={2} keepParentOpen={cancelClose} />
            ) : (
              <LeafRow key={child.id} item={child} prefix={prefix} act={act} />
            ),
          )}
        </div>
      )}
    </div>
  )
}
