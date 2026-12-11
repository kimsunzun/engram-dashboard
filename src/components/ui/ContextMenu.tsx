// The app's one context menu — rows, separators, disabled and checked rows, one submenu level — placed through `FloatingLayer`
//   (PRD R59: no per-feature copy). Its role is drawing and closing: a row's action is the caller's `onSelect`, so the slot menu routes
//   it to the command registry (`SlotContextMenu`) and a screen to its own handler. It closes on a press outside it (capture phase —
//   pressing the window-drag area never reaches the bubble phase, `layout/titleRow/dragRegion.ts`) and after a row runs.
// ★There is no keyboard navigation (arrows, Home/End, type-ahead) and no Esc close★ (known gap of this menu).
// ADR-0493

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { CSSProperties, SyntheticEvent } from 'react'

import { useLanguage } from '../../i18n/react'
import FloatingLayer from './FloatingLayer'
import { FLOATING_MARGIN } from './floatingPlacement'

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

export interface ContextMenuProps {
  /** The pointer position the menu opens at (viewport px). */
  x: number
  y: number
  items: ContextMenuItem[]
  onClose: () => void
  /**
   * The marker attribute prefix: rows carry `data-<prefix>-item`, submenu rows `data-<prefix>-container`, submenus
   * `data-<prefix>-flyout`, disabled rows `data-<prefix>-disabled`. Default `context-menu`.
   */
  markerPrefix?: string
  /** false only for `SlotContextMenu` — see `FloatingLayer`'s `portal`. */
  portal?: boolean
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

export default function ContextMenu({ x, y, items, onClose, markerPrefix = 'context-menu', portal = true }: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null)
  // ADR-0373: a language switch changes the labels and so the menu size — re-render so the layer measures again.
  useLanguage()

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
      anchor={{ kind: 'point', x, y }}
      portal={portal}
      role="menu"
      // ADR-0237: while open, the chat area's Esc does not interrupt the turn (marker of `interruptKey.ts`).
      data-engram-overlay="1"
      style={{ ...MENU_STYLE, zIndex: 1000, fontFamily: 'var(--font-ui)', fontSize: '12px' }}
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
      style={enabled ? ROW_STYLE : DISABLED_ROW_STYLE}
      onMouseEnter={enabled ? highlightOn : undefined}
      onMouseLeave={enabled ? highlightOff : undefined}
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
  // ADR-0373: the flyout's size follows its labels' language — measure again on a switch.
  const lang = useLanguage()
  const enabled = !item.disabled
  // Disabled while open: close, so the row is not left expanded and does not reopen from the old state when enabled again.
  if (open && !enabled) {
    setOpen(false)
    setFlyoutPos(null)
  }

  useLayoutEffect(() => {
    if (!isContainer || !open || !rowRef.current || !flyoutRef.current) return
    const anchor = rowRef.current.getBoundingClientRect()
    const fly = flyoutRef.current.getBoundingClientRect()
    setFlyoutPos(
      flyoutPosition(anchor.left, anchor.right, anchor.top, fly.width, fly.height, window.innerWidth, window.innerHeight),
    )
  }, [isContainer, open, lang])

  // A window resize moves the parent menu (FloatingLayer) but not this fixed flyout — close it; hovering the row opens and measures it again.
  useEffect(() => {
    if (!open) return
    const close = () => {
      setOpen(false)
      setFlyoutPos(null)
    }
    window.addEventListener('resize', close)
    return () => window.removeEventListener('resize', close)
  }, [open])

  if (!isContainer) return <LeafRow item={item} prefix={prefix} onClose={onClose} />

  return (
    <div
      ref={rowRef}
      {...{ [`data-${prefix}-container`]: item.id }}
      role="none"
      style={{ position: 'relative' }}
      onMouseEnter={enabled ? () => setOpen(true) : undefined}
      onMouseLeave={() => {
        setOpen(false)
        setFlyoutPos(null)
      }}
    >
      <div
        role="menuitem"
        aria-haspopup="menu"
        aria-expanded={open}
        {...(enabled ? {} : { 'aria-disabled': true, [`data-${prefix}-disabled`]: '' })}
        style={{
          ...(enabled ? ROW_STYLE : DISABLED_ROW_STYLE),
          display: 'flex',
          justifyContent: 'space-between',
          gap: '12px',
          alignItems: 'center',
        }}
        tabIndex={enabled ? 0 : -1}
        onFocus={enabled ? () => setOpen(true) : undefined}
        onMouseEnter={enabled ? highlightOn : undefined}
        onMouseLeave={enabled ? highlightOff : undefined}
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
