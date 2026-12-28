/** What can take the focus in a page; [`tabbables`] keeps what Tab reaches of it. */
const FOCUSABLE = 'button, input, textarea, select, a[href], [tabindex]'

/** Reached by Tab: not disabled, not taken out of the order (`tabIndex` -1), not hidden. */
function tabbable(el: HTMLElement): boolean {
  if (el.matches(':disabled') || el.tabIndex < 0 || el.closest('[hidden]') !== null) return false
  return typeof el.checkVisibility === 'function' ? el.checkVisibility({ visibilityProperty: true }) : true
}

/** The elements in `root` that Tab reaches, in document order. */
export function tabbables(root: Element): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(tabbable)
}
