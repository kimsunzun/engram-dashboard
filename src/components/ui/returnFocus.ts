// The one focus return of menus and the agent monitoring picker when they close.

/** Focuses `el` when it can take it — connected, not the body, no `[inert]` ancestor; `true` = it did take it (a disabled or hidden element refuses). */
function takesFocus(el: Element | null | undefined): boolean {
  if (!(el instanceof HTMLElement) || el === document.body || !el.isConnected || el.closest('[inert]') !== null) return false
  el.focus()
  return document.activeElement === el
}

/**
 * ADR-0531: focus back to `opener` when it can take it; otherwise to what `fallback` names, if given; otherwise to a
 * `[tabindex="-1"]` descendant of `frame` (a rich slot's root), if any; otherwise focus is left where it is.
 */
export function returnFocus(opener: Element | null, frame: Element | null, fallback?: () => HTMLElement | null): void {
  if (takesFocus(opener) || takesFocus(fallback?.())) return
  frame?.querySelector<HTMLElement>('[tabindex="-1"]')?.focus()
}
