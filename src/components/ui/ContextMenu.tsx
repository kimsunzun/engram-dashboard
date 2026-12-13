// The app's one context menu — rows, separators, disabled and checked rows, one submenu level — placed through `FloatingLayer`
//   (PRD R59: no per-feature copy). Its role is drawing and closing: a row's action is the caller's `onSelect`, so the slot menu routes
//   it to the command registry (`SlotContextMenu`) and a screen to its own handler. It closes on a press outside it (capture phase —
//   pressing the window-drag area never reaches the bubble phase, `layout/titleRow/dragRegion.ts`) and after a row runs.
// Keyboard (WAI-ARIA menu pattern): the focus moves into the menu when it opens; ↑ / ↓ (wrapping), Home / End move between enabled
//   rows; → / Enter / Space open a submenu and ← / Esc close it; Enter / Space run a row; Esc and Tab close the menu. Handled keys go no
//   further (neither to the React tree around the opener nor to the window's key table). No type-ahead.
// When it closes with the focus inside it, the focus goes back to where it was when the menu opened — unless a row's action moved it;
//   an opener that cannot take it (gone, or hidden since — a browser does not focus what it does not render) hands it to `focusFallback`.
// A contextmenu inside it goes no further: React bubbles it through the portal to the opener's ancestors, where a slot opens its own menu
//   (`LayoutLeaf.tsx`) — and the Menu key's contextmenu should land here: read from Chromium's code (sent on keyup) and this menu
//   taking the focus in a requestAnimationFrame; unverified in WebView2 (QA, live).
// ADR-0493

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { CSSProperties, KeyboardEvent, SyntheticEvent } from 'react'

import { useLanguage } from '../../i18n/react'
import FloatingLayer from './FloatingLayer'
import { FLOATING_MARGIN, type FloatingAnchor, type Rect } from './floatingPlacement'

/** One row — an action (`onSelect`) or a submenu (`children`, one level only: a child's own `children` are ignored). A disabled submenu row does not open. */
export interface ContextMenuItem {
  /** Unique among its siblings; carried in the row's marker attribute for tests and automation. */
  id: string
  label: string
  /** Draws a separator above the row. */
  separatorBefore?: boolean
  /** Defined = a check row (`menuitemcheckbox`) drawn on or off. */
  checked?: boolean
  /** Drawn dimmed; pressing it neither runs nor closes, and a submenu row does not open. */
  disabled?: boolean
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
  onClose: () => void
  /**
   * The marker attribute prefix: rows carry `data-<prefix>-item`, submenu rows `data-<prefix>-container`, submenus
   * `data-<prefix>-flyout`, disabled rows `data-<prefix>-disabled`. Default `context-menu`.
   */
  markerPrefix?: string
  /** false only for `SlotContextMenu` — see `FloatingLayer`'s `portal`. */
  portal?: boolean
  /** Where the focus goes when the menu closes holding it and its opener cannot take it; absent = nowhere (`<body>`). */
  focusFallback?: () => HTMLElement | null
}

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
  const overflowRight = anchorRight + fw > vw
  const fitsLeft = anchorLeft - fw >= FLOATING_MARGIN
  const left = overflowRight && fitsLeft ? anchorLeft - fw : anchorRight
  // Extreme-case defense for when it still overflows after flipping.
  const clampedLeft = Math.max(FLOATING_MARGIN, Math.min(left, Math.max(FLOATING_MARGIN, vw - fw - FLOATING_MARGIN)))
  const top =
    anchorTop + fh > vh ? Math.max(FLOATING_MARGIN, Math.min(anchorTop, vh - fh - FLOATING_MARGIN)) : anchorTop
  return { top, left: clampedLeft }
}

const MENU_STYLE: CSSProperties = {
  background: 'var(--bg-secondary)',
  border: '1px solid var(--border)',
  borderRadius: '4px',
  minWidth: '150px',
  boxShadow: '0 2px 8px rgba(0,0,0,0.3)',
}
const ROW_STYLE: CSSProperties = { padding: '6px 12px', cursor: 'pointer', color: 'var(--text)' }
const DISABLED_ROW_STYLE: CSSProperties = { ...ROW_STYLE, cursor: 'default', opacity: 0.4 }

function highlightOn(e: SyntheticEvent<HTMLElement>) {
  e.currentTarget.style.background = 'color-mix(in srgb, var(--accent) 20%, transparent)'
}
function highlightOff(e: SyntheticEvent<HTMLElement>) {
  e.currentTarget.style.background = 'transparent'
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
  const { items, onClose, markerPrefix = 'context-menu', portal = true } = props
  const focusFallback = useRef(props.focusFallback)
  focusFallback.current = props.focusFallback
  const anchor: FloatingAnchor = props.rect ? { kind: 'side', rect: props.rect, side: 'bottom' } : { kind: 'point', x: props.x, y: props.y }
  const ref = useRef<HTMLDivElement>(null)
  // ADR-0373: a language switch changes the labels and so the menu size — re-render so the layer measures again.
  useLanguage()
  const [opener] = useState(() => document.activeElement as HTMLElement | null)

  useEffect(() => {
    // The layer keeps the box hidden, and so unfocusable, until a render after this one has placed it.
    const id = requestAnimationFrame(() => ref.current?.focus())
    return () => cancelAnimationFrame(id)
  }, [])

  // A layout cleanup runs while the menu is still in the document, so the focus can still be seen inside it.
  useLayoutEffect(() => {
    const menu = ref.current
    return () => {
      if (!menu?.contains(document.activeElement)) return
      if (opener?.isConnected) opener.focus()
      if (document.activeElement !== opener) focusFallback.current?.()?.focus()
    }
  }, [opener])

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (moveFocus(e, ref.current!)) {
      e.preventDefault()
      e.stopPropagation()
      return
    }
    if (e.key === 'Enter' || e.key === ' ') {
      const active = document.activeElement as HTMLElement | null
      if (active && active !== ref.current && ref.current!.contains(active)) active.click()
    } else if (e.key === 'Escape' || e.key === 'Tab') {
      onClose()
    } else {
      return
    }
    e.preventDefault()
    e.stopPropagation()
  }

  useEffect(() => {
    const handler = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose()
    }
    document.addEventListener('mousedown', handler, true)
    return () => document.removeEventListener('mousedown', handler, true)
  }, [onClose])

  return (
    <FloatingLayer
      ref={ref}
      anchor={anchor}
      portal={portal}
      role="menu"
      tabIndex={-1}
      onKeyDown={onKeyDown}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation()
      }}
      // ADR-0237: while open, the chat area's Esc does not interrupt the turn (marker of `interruptKey.ts`).
      data-engram-overlay="1"
      style={{ ...MENU_STYLE, zIndex: 1000, fontFamily: 'var(--font-ui)', fontSize: '12px', outline: 'none' }}
    >
      {items.map(item => (
        <div key={item.id} role="none">
          {item.separatorBefore && (
            <div role="separator" style={{ height: '1px', background: 'var(--border)', margin: '2px 0' }} />
          )}
          <MenuRow item={item} prefix={markerPrefix} onClose={onClose} />
        </div>
      ))}
    </FloatingLayer>
  )
}

/** One action row — top level and submenu children draw the same thing. */
function LeafRow({ item, prefix, onClose }: { item: ContextMenuItem; prefix: string; onClose: () => void }) {
  const enabled = !item.disabled
  return (
    <div
      {...{ [`data-${prefix}-item`]: item.id }}
      {...(item.checked === undefined ? { role: 'menuitem' } : { role: 'menuitemcheckbox', 'aria-checked': item.checked })}
      {...(enabled ? {} : { 'aria-disabled': true, [`data-${prefix}-disabled`]: '' })}
      tabIndex={-1}
      style={{ ...(enabled ? ROW_STYLE : DISABLED_ROW_STYLE), outline: 'none' }}
      onMouseEnter={enabled ? highlightOn : undefined}
      onMouseLeave={enabled ? highlightOff : undefined}
      onFocus={enabled ? highlightOn : undefined}
      onBlur={enabled ? highlightOff : undefined}
      onClick={e => {
        e.stopPropagation()
        if (!enabled) return
        item.onSelect?.()
        onClose()
      }}
    >
      {item.checked !== undefined && (
        <span aria-hidden="true" style={{ display: 'inline-block', width: '1.2em' }}>
          {item.checked ? '✓' : ''}
        </span>
      )}
      {item.label}
    </div>
  )
}

function MenuRow({ item, prefix, onClose }: { item: ContextMenuItem; prefix: string; onClose: () => void }) {
  const isContainer = !!item.children && item.children.length > 0
  const rowRef = useRef<HTMLDivElement>(null)
  const flyoutRef = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)
  const [flyoutPos, setFlyoutPos] = useState<{ top: number; left: number } | null>(null)
  const itemRef = useRef<HTMLDivElement>(null)
  // Opened from the keyboard: its first row takes the focus once the flyout is placed (it is hidden, so unfocusable, before).
  const [focusChild, setFocusChild] = useState(false)
  // ADR-0373: the flyout's size follows its labels' language — measure again on a switch.
  const lang = useLanguage()
  const enabled = !item.disabled
  // Every close of the submenu goes through here: a focused row inside it would go with it and leave the focus on <body>, where
  //   the menu's keys no longer reach — so the focus moves to the submenu's own row first.
  const closeSubmenu = () => {
    if (flyoutRef.current?.contains(document.activeElement)) itemRef.current?.focus()
    setOpen(false)
    setFlyoutPos(null)
  }
  // Disabled while open: close, so the row is not left expanded and does not reopen from the old state when enabled again.
  useLayoutEffect(() => {
    if (open && !enabled) closeSubmenu()
  })

  useLayoutEffect(() => {
    if (!isContainer || !open || !rowRef.current || !flyoutRef.current) return
    const anchor = rowRef.current.getBoundingClientRect()
    const fly = flyoutRef.current.getBoundingClientRect()
    setFlyoutPos(
      flyoutPosition(anchor.left, anchor.right, anchor.top, fly.width, fly.height, window.innerWidth, window.innerHeight),
    )
  }, [isContainer, open, lang])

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

  if (!isContainer) return <LeafRow item={item} prefix={prefix} onClose={onClose} />

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!enabled) return
    const inFlyout = flyoutRef.current?.contains(e.target as Node) ?? false
    if (!inFlyout && e.target === itemRef.current && (e.key === 'ArrowRight' || e.key === 'Enter' || e.key === ' ')) {
      setOpen(true)
      setFocusChild(true)
    } else if (inFlyout && (e.key === 'ArrowLeft' || e.key === 'Escape')) {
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
      onMouseEnter={enabled ? () => setOpen(true) : undefined}
      onMouseLeave={closeSubmenu}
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
        style={{
          ...(enabled ? ROW_STYLE : DISABLED_ROW_STYLE),
          outline: 'none',
          display: 'flex',
          justifyContent: 'space-between',
          gap: '12px',
          alignItems: 'center',
        }}
        ref={itemRef}
        tabIndex={-1}
        onMouseEnter={enabled ? highlightOn : undefined}
        onMouseLeave={enabled ? highlightOff : undefined}
        onFocus={enabled ? highlightOn : undefined}
        onBlur={enabled ? highlightOff : undefined}
      >
        <span>{item.label}</span>
        <span style={{ opacity: 0.6 }}>▶</span>
      </div>
      {open && (
        <div
          ref={flyoutRef}
          {...{ [`data-${prefix}-flyout`]: item.id }}
          role="menu"
          style={{
            ...MENU_STYLE,
            position: 'fixed',
            top: flyoutPos?.top ?? 0,
            left: flyoutPos?.left ?? 0,
            // Hidden before measuring (flyoutPos=null) to hide the jump (shown after clamping).
            visibility: flyoutPos ? 'visible' : 'hidden',
            zIndex: 1001,
          }}
        >
          {item.children!.map(child => (
            <LeafRow key={child.id} item={child} prefix={prefix} onClose={onClose} />
          ))}
        </div>
      )}
    </div>
  )
}
