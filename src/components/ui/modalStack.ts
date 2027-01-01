// The modals open in this window, bottom to top — each one an overlay rendered as a child of the document body (a portal,
//   ADR-0429). ★Only the topmost modal applies `inert`★: every other child of the body is inert while it is open — the app, and the
//   overlays of the modals beneath it; when it closes, the next one down applies it again. A child added to the body while a modal is
//   open is made inert too (`MutationObserver`), never one that belongs to a registered modal. Only what the stack marked is
//   unmarked — a node made inert by someone else stays as it was.
// ★Except what carries `data-modal-live`★ (`MODAL_LIVE` — the title row's drag spot and window buttons, ADR-0540). An `inert` cannot be
//   undone below it, so a body child that holds a live element is not marked itself: the stack goes down the path to the live element
//   and marks the siblings, and watches every element on that path for added children as it does the body. An `inert` someone else puts
//   on that path blocks the live element too. Live controls leave the Tab order meanwhile.
// ★A press outside the top modal's box is handled here★, for the backdrop and the live title row alike — in the capture phase of the
//   document, because Tauri's drag script stops a press on a drag spot in the bubble phase (`titleRow/dragRegion.ts`); it does not look at
//   `defaultPrevented`, so the window still drags. The mousedown default is prevented, so the focus stays in the dialog (a click still
//   runs); no context menu opens; a primary press is told to the modal (`onOutsidePress`).
// A modal mounted while another is open may be marked by the observer before it registers; its registration re-applies the stack,
//   which undoes every mark taken before, so it ends on top and interactive.
// A modal that is on top again because the one above it closed is told so (`onTopAgain`) — it was inert meanwhile, so what it does
//   when it appears (a hold, where the focus goes) may need doing again.
// ★It also knows whether a modal is open or has just closed★ and tells a modal so as it registers (`onRegistered`) — the one place that does,
//   so a dialog that comes up right after another holds its input with no flag passed along by the callers (`inputGate.ts`).

import { createContext, useLayoutEffect, useRef, useSyncExternalStore, type RefObject } from 'react'

import { POPUP_SELECTOR } from '../../keymap/areas'
import { viewportRect, type Rect } from './floatingPlacement'

const MODAL_LIVE_ATTR = 'data-modal-live'

// ADR-0540: for the title row's own parts only — on the control itself, not on a container of controls (its Tab stop is taken by element).
/** Marks an element that stays usable under every modal (head). */
export const MODAL_LIVE = { [MODAL_LIVE_ATTR]: '' } as const

// ADR-0540: the title row publishes it on the document element (the overlay is a portal in the body, so it inherits nothing from the row).
/** CSS variable = the current height of the window's title row, which a modal's overlay starts below; unset in a window without one. */
export const TITLE_ROW_HEIGHT_VAR = '--title-row-height'

/** The window below its title row, which stays free to press and to move the window by (ADR-0540); a window without one = all of it. */
export function belowTitleRow(): Rect {
  const height = parseFloat(document.documentElement.style.getPropertyValue(TITLE_ROW_HEIGHT_VAR))
  return { ...viewportRect(), top: Number.isNaN(height) ? 0 : height }
}

/**
 * Where the menus, popovers and tooltips opened from inside a dialog render (`FloatingLayer`): an element of that dialog's overlay, so they are
 * usable while everything outside the overlay is inert, and above the dialog. `null` = not in a dialog: the document body.
 */
export const ModalBoxesContext = createContext<HTMLElement | null>(null)

export interface ModalLayerOptions {
  /** The dialog box inside the overlay — a press anywhere else is outside; absent = the whole overlay is the box. */
  box?: () => HTMLElement | null
  /** Holds what was opened from the box (`ModalBoxesContext`): a press there is not outside. */
  boxes?: HTMLElement
  /** This modal was put on the stack; `sinceOther` = how long ago (ms) another modal of this window was open, 0 = one is. */
  onRegistered?: (sinceOther: number) => void
  /** This modal is on top again (a modal above it closed). */
  onTopAgain?: () => void
  /** A primary press outside the box while this modal is on top. */
  onOutsidePress?: () => void
  /** While this modal is on top nobody hands the focus to anything in it but its box ([`mayTakeFocus`]). */
  focusOnBox?: boolean
}

interface Layer {
  overlay: HTMLElement
  options: () => ModalLayerOptions
}

const stack: Layer[] = []
let applied: { marked: Element[]; tabStops: Map<HTMLElement, string | null>; observer: MutationObserver } | null = null
const openListeners = new Set<() => void>()
/** When a modal of this window last closed (`performance.now()`). */
let closedAt = -Infinity

function publishOpen(): void {
  for (const listener of openListeners) listener()
}

/** `listener` is called when a modal opens or closes in this window. */
export function subscribeModals(listener: () => void): () => void {
  openListeners.add(listener)
  return () => openListeners.delete(listener)
}

/** Whether a modal is open in this window now. */
export function modalOpen(): boolean {
  return stack.length > 0
}

/** The topmost modal of this window, `null` = none is open. */
export function topModal(): HTMLElement | null {
  return stack[stack.length - 1]?.overlay ?? null
}

/** Whether a modal is open in this window — everything outside the modals is then under one: inert, but for the live title row. */
// ADR-0503 d3: a launch-notice popup under an open modal does not count as displayed (`LaunchNoticePopup.tsx`).
export function useModalOpen(): boolean {
  return useSyncExternalStore(subscribeModals, modalOpen)
}

/** Whether `overlay` is the topmost modal of this window. */
export function isTopModal(overlay: HTMLElement | null): boolean {
  return overlay !== null && stack[stack.length - 1]?.overlay === overlay
}

/** Whether a modal covers `el`: one is open and `el` is not in the topmost one. */
export function isUnderModal(el: Element): boolean {
  const top = stack[stack.length - 1]
  return top !== undefined && !top.overlay.contains(el)
}

// ADR-0540: a live title-row button has no inert ancestor under a modal — without the stack check a popup closing beneath another modal
//   would hand it the focus.
// ADR-0547 decision 6: a dialog that closes over a question that came up by itself must not hand the focus to one of its buttons.
/** Whether `el` may be given the focus now: in the page, not the body, not inert, and inside the top modal while one is open — its box only, if it says so (`focusOnBox`). */
export function mayTakeFocus(el: Element | null | undefined): el is HTMLElement {
  if (!(el instanceof HTMLElement) || el === document.body || !el.isConnected || el.closest('[inert]') !== null) return false
  const top = stack[stack.length - 1]
  if (top === undefined) return true
  const { focusOnBox, box } = top.options()
  return focusOnBox === true ? el === box?.() : top.overlay.contains(el)
}

/** Tests only: forget when a modal last closed — one test's cleanup is not a dialog the next test's follows. */
export function resetModalCloseForTest(): void {
  closedAt = -Infinity
}

function isModal(node: Node): boolean {
  return stack.some(({ overlay }) => overlay.contains(node))
}

/** The top modal when `target` is outside its box and what was opened from it. */
function topOutside(target: EventTarget | null): ModalLayerOptions | null {
  const top = stack[stack.length - 1]
  if (!top) return null
  const options = top.options()
  const box = options.box?.() ?? top.overlay
  return target instanceof Node && (box.contains(target) || options.boxes?.contains(target)) ? null : options
}

function onPress(e: MouseEvent): void {
  const top = topOutside(e.target)
  if (top === null) return
  e.preventDefault()
  // One press closes one thing: a popup open in the modal closes on it by itself.
  if (top.boxes?.querySelector(POPUP_SELECTOR)) return
  // Primary only: a right press would leave its contextmenu to land beneath the closed overlay.
  if (e.button === 0) top.onOutsidePress?.()
}

function onContextMenu(e: MouseEvent): void {
  if (topOutside(e.target) !== null) e.preventDefault()
}

function apply(): void {
  if (applied) {
    applied.observer.disconnect()
    for (const node of applied.marked) node.removeAttribute('inert')
    for (const [node, tabindex] of applied.tabStops) {
      if (tabindex === null) node.removeAttribute('tabindex')
      else node.setAttribute('tabindex', tabindex)
    }
    applied = null
  }
  const top = stack[stack.length - 1]
  if (!top) {
    document.removeEventListener('mousedown', onPress, true)
    document.removeEventListener('contextmenu', onContextMenu, true)
    return
  }
  document.addEventListener('mousedown', onPress, true)
  document.addEventListener('contextmenu', onContextMenu, true)

  const beneath = stack.slice(0, -1).map(({ overlay }) => overlay)
  const marked: Element[] = []
  const tabStops = new Map<HTMLElement, string | null>()
  const block = (node: Node) => {
    if (!(node instanceof Element) || node === top.overlay || node.hasAttribute('inert')) return
    const modal = isModal(node)
    // A lower modal's overlay is made inert; a node of a modal not yet on top (being mounted) is left to its own registration.
    if (modal && !beneath.includes(node as HTMLElement)) return
    if (!modal && node.hasAttribute(MODAL_LIVE_ATTR)) {
      // A dialog whose focused button was just disabled has the focus on the body, and Tab would reach the control from there.
      if (node instanceof HTMLElement && node.tabIndex >= 0) {
        tabStops.set(node, node.getAttribute('tabindex'))
        node.tabIndex = -1
      }
      return
    }
    if (!modal && node.querySelector(`[${MODAL_LIVE_ATTR}]`) !== null) {
      blockChildren(node)
      return
    }
    node.setAttribute('inert', '')
    marked.push(node)
  }
  const observer = new MutationObserver(records => {
    for (const record of records) record.addedNodes.forEach(block)
  })
  const blockChildren = (parent: Element) => {
    observer.observe(parent, { childList: true })
    for (const child of Array.from(parent.children)) block(child)
  }
  blockChildren(document.body)
  applied = { marked, tabStops, observer }
}

/** Puts the overlay `ref` on top of this window's modal stack while the component is mounted (see the head). The overlay must be a direct
 *  child of `<body>` (a portal into `document.body`): the stack marks body children, so an overlay inside a wrapper would be marked
 *  inert with its wrapper. */
export function useModalLayer(ref: RefObject<HTMLElement | null>, options: ModalLayerOptions = {}): void {
  const latest = useRef(options)
  latest.current = options
  useLayoutEffect(() => {
    const overlay = ref.current
    if (!overlay) return
    const layer: Layer = { overlay, options: () => latest.current }
    const sinceOther = stack.length > 0 ? 0 : performance.now() - closedAt
    stack.push(layer)
    apply()
    publishOpen()
    latest.current.onRegistered?.(sinceOther)
    return () => {
      const wasTop = stack[stack.length - 1] === layer
      stack.splice(stack.indexOf(layer), 1)
      closedAt = performance.now()
      apply()
      publishOpen()
      if (wasTop) stack[stack.length - 1]?.options().onTopAgain?.()
    }
  }, [ref])
}
