// The modals open in this window, bottom to top — each one an overlay rendered as a child of the document body (a portal,
//   ADR-0429). ★Only the topmost modal applies `inert`★: every other child of the body is inert while it is open — the app, and the
//   overlays of the modals beneath it; when it closes, the next one down applies it again. A child added to the body while a modal is
//   open is made inert too (`MutationObserver`), never one that belongs to a registered modal. Only what the stack marked is
//   unmarked — a node made inert by someone else stays as it was.
// A modal mounted while another is open may be marked by the observer before it registers; its registration re-applies the stack,
//   which undoes every mark taken before, so it ends on top and interactive.
// A modal that is on top again because the one above it closed is told so (`onTopAgain`) — it was inert meanwhile, so what it does
//   when it appears (a hold, where the focus goes) may need doing again.
// ★It also knows whether a modal is open or has just closed★ (`followsModal`) — the one place that does, so a dialog that comes up
//   right after another holds its acting buttons with no flag passed along by the callers (`moveHold.ts` `useFollowsModal`).

import { useLayoutEffect, useRef, useSyncExternalStore, type RefObject } from 'react'

const stack: HTMLElement[] = []
const topAgain = new Map<HTMLElement, () => void>()
let applied: { marked: Element[]; observer: MutationObserver } | null = null
const openListeners = new Set<() => void>()
/** When a modal of this window last closed (`performance.now()`). */
let closedAt = -Infinity

function publishOpen(): void {
  for (const listener of openListeners) listener()
}

function subscribeOpen(listener: () => void): () => void {
  openListeners.add(listener)
  return () => openListeners.delete(listener)
}

function modalOpen(): boolean {
  return stack.length > 0
}

/** Whether a modal is open in this window — everything outside the modals is then under one (inert). */
// ADR-0503 d3: a launch-notice popup under an open modal does not count as displayed (`LaunchNoticePopup.tsx`).
export function useModalOpen(): boolean {
  return useSyncExternalStore(subscribeOpen, modalOpen)
}

/** Whether a modal is open in this window now, or one closed less than `withinMs` ago. */
export function followsModal(withinMs: number): boolean {
  return stack.length > 0 || performance.now() - closedAt < withinMs
}

/** Tests only: forget when a modal last closed — one test's cleanup is not a dialog the next test's follows. */
export function resetModalCloseForTest(): void {
  closedAt = -Infinity
}

function isModal(node: Node): boolean {
  return stack.some(overlay => overlay === node || overlay.contains(node))
}

function apply(): void {
  if (applied) {
    applied.observer.disconnect()
    for (const node of applied.marked) node.removeAttribute('inert')
    applied = null
  }
  const top = stack[stack.length - 1]
  if (!top) return
  const marked: Element[] = []
  const mark = (node: Node) => {
    if (!(node instanceof Element) || node === top || node.hasAttribute('inert')) return
    // A lower modal's overlay is made inert; a node of a modal not yet on top (being mounted) is left to its own registration.
    if (isModal(node) && !stack.slice(0, -1).includes(node as HTMLElement)) return
    node.setAttribute('inert', '')
    marked.push(node)
  }
  for (const child of Array.from(document.body.children)) mark(child)
  const observer = new MutationObserver(records => {
    for (const record of records) record.addedNodes.forEach(mark)
  })
  observer.observe(document.body, { childList: true })
  applied = { marked, observer }
}

/** Puts the overlay `ref` on top of this window's modal stack while the component is mounted (see the head). The overlay must be a direct
 *  child of `<body>` (a portal into `document.body`): the stack marks body children, so an overlay inside a wrapper would be marked
 *  inert with its wrapper. */
export function useModalLayer(ref: RefObject<HTMLElement | null>, onTopAgain?: () => void): void {
  const latest = useRef(onTopAgain)
  latest.current = onTopAgain
  useLayoutEffect(() => {
    const overlay = ref.current
    if (!overlay) return
    stack.push(overlay)
    topAgain.set(overlay, () => latest.current?.())
    apply()
    publishOpen()
    return () => {
      const wasTop = stack[stack.length - 1] === overlay
      stack.splice(stack.indexOf(overlay), 1)
      topAgain.delete(overlay)
      closedAt = performance.now()
      apply()
      publishOpen()
      const top = stack[stack.length - 1]
      if (wasTop && top) topAgain.get(top)?.()
    }
  }, [ref])
}
