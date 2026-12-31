//! nativeScrollActivity — the "scrolling now" marker of the panes whose native bar hides (ADR-0602), with the delay of the shared ScrollArea.
//!
//! ★What it does★: puts `data-scroll-active` on such a pane only while it scrolls; the CSS (`src/index.css`) paints its bar by it. CSS has no "currently scrolling" selector, and a native bar is no element to attach and detach as Radix does. A pane whose window does not install this never shows its bar.
//! ★Scroll event source is not told apart — intentional★: a programmatic `scrollTop` assignment counts as "scrolling" like a user wheel — Radix `type="scroll"` behaves that way, and telling them apart only here would make the two differ.
//! ★Does not touch scroll *behavior*★ — only reads events; no preventDefault, no scrollTop writes.

import { SCROLL_HIDE_DELAY_MS } from './scroll-area'

// ADR-0602: the class with which a pane says that its bar hides. Without it the bar stays in view, as the default is.
const HIDING_PANE_SELECTOR = '.engram-scrollbar-hides'

/** The marker with which CSS (`index.css`) gates thumb visibility. If you rename it, change that rule too. */
export const SCROLL_ACTIVE_ATTR = 'data-scroll-active'

/**
 * Hook scroll watching on the whole document; returns the uninstaller (prevents accumulation on effect cleanup / HMR).
 * `capture: true` is required — `scroll` **does not bubble**; only a capture-phase listener sees every pane from one place, also those a library creates (the virtual trees).
 */
export function installNativeScrollActivity(doc: Document = document): () => void {
  // Per-node hide timer, pushed back while scrolling continues and firing once after the last scroll.
  const timers = new Map<Element, ReturnType<typeof setTimeout>>()

  const onScroll = (e: Event): void => {
    const el = e.target
    // Document scroll (target = document) · boxes whose bar stays in view.
    if (!(el instanceof Element) || !el.matches(HIDING_PANE_SELECTOR)) return

    el.setAttribute(SCROLL_ACTIVE_ATTR, '1')

    const pending = timers.get(el)
    if (pending !== undefined) clearTimeout(pending)
    timers.set(
      el,
      setTimeout(() => {
        timers.delete(el)
        el.removeAttribute(SCROLL_ACTIVE_ATTR)
      }, SCROLL_HIDE_DELAY_MS),
    )
  }

  doc.addEventListener('scroll', onScroll, true)

  return () => {
    doc.removeEventListener('scroll', onScroll, true)
    // Leave no marker — if it stays attached after teardown the bar stays in view.
    for (const [el, id] of timers) {
      clearTimeout(id)
      el.removeAttribute(SCROLL_ACTIVE_ATTR)
    }
    timers.clear()
  }
}
