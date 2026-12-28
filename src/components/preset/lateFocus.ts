// The one guard of a focus move that comes later than the press it belongs to — an answer of the daemon, a row that was not drawn yet: by then the
//   person may be somewhere else, and taking the focus from an open popup closes it with what was typed into it (`usePopup`).

import { FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'

/** Whether the focus is still where the press left it: in `scope` (there on or in `part`), or nowhere (<body>). Popups and dialogs are drawn outside any scope. */
export function focusStillIn(scope: Element | null, part = '*'): boolean {
  const active = document.activeElement
  return active === null || active === document.body || (scope?.contains(active) === true && active.closest(part) !== null)
}

/** Whether `el` may take the focus for a problem line pressed earlier in its editor: while the focus is on the lines, or on the editor itself, where a webview that does not focus a pressed button (WebKit) puts it. */
export function mayTakeRequestedFocus(el: Element): boolean {
  const editor = el.closest(`[${FOCUS_SCOPE_ATTR}="${PRESET_EDITOR_SCOPE}"]`)
  return focusStillIn(editor, '[data-problem-list]') || (editor !== null && document.activeElement === editor)
}
