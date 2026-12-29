// The one placement layer for floating things (ADR-0493) — menus, popups, tooltips, the detail card. It places its box with `placeFloating`
// and re-places it on every render, when its own size changes and when the window resizes. It sets a default text look (`DEFAULT_LOOK`); the
// caller gives the rest of the look (class, style). What is painted over what is `layers.ts`.
// ADR-0429: it renders in the window's top layer (a portal to the document body) at its natural size, kept inside the boundary, and capped at the
//   boundary size — a box the user can point at scrolls inside; a tooltip takes no pointer, so it is clipped instead (ADR-0431) and its content
//   must say what it left out. Opened from inside a dialog it renders in that dialog's overlay instead (`ModalBoxesContext`): a child of the
//   body is inert and painted beneath while a dialog is open. The cap and the full height count the border only when the caller's look sets `box-sizing: border-box`.
// ADR-0498: every popup is placed through this layer.
// A descendant marked `data-autofocus` takes the focus once, when the box is first shown — React's `autoFocus` runs while the box is still
//   hidden for measuring, and a hidden element takes no focus.
// A box goes with its tab: while the tab it was opened in is not shown (`tabShown.ts`) it is not drawn, and a popup that is to close
//   then gives `onTabHidden` — whatever switched the tab.

import { useCallback, useContext, useLayoutEffect, useReducer, useRef, useState } from 'react'
import type { CSSProperties, HTMLAttributes, Ref } from 'react'
import { createPortal } from 'react-dom'

import { useBackLayer } from '../../device/backLayers'
import { FLOATING_MARGIN, placeFloating, viewportRect } from './floatingPlacement'
import type { FloatingAnchor, FloatingPlace, Rect } from './floatingPlacement'
import { LAYER } from './layers'
import { belowTitleRow, ModalBoxesContext } from './modalStack'
import { OWNER_SLOT_ATTR, OwnerSlotContext } from './ownerSlot'
import { useTabShown } from './tabShown'

/**
 * The box renders under the document body, which sets no font or color — without this it shows the browser's 16px black text.
 * The caller's `style` overrides it; a caller class cannot, since an inline style wins over a class.
 */
const DEFAULT_LOOK: CSSProperties = { fontFamily: 'var(--font-ui)', fontSize: '12px', color: 'var(--text)' }

export interface FloatingLayerProps extends HTMLAttributes<HTMLDivElement> {
  /** A function is asked each time the box is placed: an element that can move or grow in the same update, measured after it. */
  anchor: FloatingAnchor | (() => FloatingAnchor)
  /** The area to stay inside and the cap; a function is asked again when the window resizes. Default = the window, in a dialog what is below its title row. */
  boundary?: Rect | (() => Rect)
  /** Default `ANCHOR_GAP` (`floatingPlacement.ts`). */
  gap?: number
  /** Takes no pointer and is clipped at the cap instead of scrolling. */
  tooltip?: boolean
  /** Its place in `layers.ts`, unless it is a tooltip. Default `popup`. */
  layer?: 'card' | 'popup' | 'menu'
  /**
   * false = rendered where the caller is, not in the top layer — only for `SlotContextMenu`, which predates ADR-0429 and stays inside the
   * slot until its audit (T-280). No new use: a popup opened from a slot never renders inside the slot's DOM.
   */
  portal?: boolean
  /** Called after the box was first placed (shown, so it can take the focus from here on) and each time its place changes. */
  onPlaced?: () => void
  /**
   * Called when the tab the box was opened in stops being shown — closes a popup (a menu, a search popover). It moves no focus: the
   * opener is in the hidden tab. Absent = the box is only not drawn until the tab is shown again (the detail card, a tooltip).
   */
  onTabHidden?: () => void
  /** A phone's Back closes the box; `not-a-layer` = Back passes it by (a tooltip, the detail card). */
  onBack: (() => void) | 'not-a-layer'
  ref?: Ref<HTMLDivElement>
}

export default function FloatingLayer({
  anchor,
  boundary,
  gap,
  tooltip = false,
  layer = 'popup',
  portal = true,
  onPlaced,
  onTabHidden,
  onBack,
  ref,
  style,
  children,
  ...rest
}: FloatingLayerProps) {
  const own = useRef<HTMLDivElement | null>(null)
  const [place, setPlace] = useState<FloatingPlace | null>(null)
  // A window resize changes the default boundary and the cap without any render of the caller.
  const [, onWindowResize] = useReducer((n: number) => n + 1, 0)
  const dialog = useContext(ModalBoxesContext)
  const ownerSlot = useContext(OwnerSlotContext)
  const area = (typeof boundary === 'function' ? boundary() : boundary) ?? (dialog === null ? viewportRect() : belowTitleRow())
  // The size observer fires outside render, so the latest request is read from here.
  const latest = useRef({ anchor, area, gap })

  const placeIt = useCallback(() => {
    const el = own.current
    if (!el) return
    const box = el.getBoundingClientRect()
    const req = latest.current
    const at = typeof req.anchor === 'function' ? req.anchor() : req.anchor
    const next = placeFloating({ anchor: at, size: { width: box.width, height: box.height }, boundary: req.area, gap: req.gap })
    setPlace(prev => (prev !== null && prev.left === next.left && prev.top === next.top && prev.height === next.height ? prev : next))
  }, [])

  // Every render: the anchor objects are new each time, and a caller re-renders when its content (and so the size) changes — e.g. a language switch (ADR-0373).
  useLayoutEffect(() => {
    latest.current = { anchor, area, gap }
    placeIt()
  })

  const shown = place !== null
  useLayoutEffect(() => {
    if (shown) own.current!.querySelector<HTMLElement>('[data-autofocus]')?.focus()
  }, [shown])

  const placed = useRef(onPlaced)
  placed.current = onPlaced
  useLayoutEffect(() => {
    if (place !== null) placed.current?.()
  }, [place])

  // A layout effect, so a closing popup is gone before the other tab is painted.
  const tabShown = useTabShown()
  useBackLayer(tooltip || !tabShown ? null : onBack)
  const tabHidden = useRef(onTabHidden)
  tabHidden.current = onTabHidden
  useLayoutEffect(() => {
    if (!tabShown) tabHidden.current?.()
  }, [tabShown])

  useLayoutEffect(() => {
    window.addEventListener('resize', onWindowResize)
    // jsdom has no ResizeObserver — same handling as `useScrollFollow.ts`.
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(placeIt)
    ro?.observe(own.current!)
    return () => {
      window.removeEventListener('resize', onWindowResize)
      ro?.disconnect()
    }
  }, [placeIt])

  const setRefs = useCallback(
    (el: HTMLDivElement | null) => {
      own.current = el
      if (typeof ref === 'function') ref(el)
      else if (ref) ref.current = el
    },
    [ref],
  )

  const placement: CSSProperties = {
    position: 'fixed',
    zIndex: LAYER[tooltip ? 'tooltip' : layer],
    left: place?.left ?? 0,
    top: place?.top ?? 0,
    ...(place?.height === undefined ? {} : { height: place.height }),
    maxWidth: area.right - area.left - 2 * FLOATING_MARGIN,
    // A full-height box already fits the boundary; a cap beside it would win over its height and leave it short.
    ...(place?.height === undefined ? { maxHeight: area.bottom - area.top - 2 * FLOATING_MARGIN } : {}),
    overflow: tooltip ? 'hidden' : 'auto',
    ...(tooltip ? { pointerEvents: 'none' } : {}),
    // Hidden until measured, so the first frame at (0, 0) never shows.
    visibility: place ? 'visible' : 'hidden',
    ...(tabShown ? {} : { display: 'none' }),
  }
  const box = (
    <div ref={setRefs} {...rest} {...{ [OWNER_SLOT_ATTR]: ownerSlot ?? undefined }} style={{ ...DEFAULT_LOOK, ...style, ...placement }}>
      {children}
    </div>
  )
  return portal ? createPortal(box, dialog ?? document.body) : box
}
