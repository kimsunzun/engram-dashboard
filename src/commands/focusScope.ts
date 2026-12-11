// The focus predicate key-table rows test in their `when`: whether the keyboard focus is inside a marked component. A component marks
//   its root with `data-focus-scope="<name>"`; a part it renders through a portal (the preset editor's detail card) carries the same
//   marker, because DOM ancestry does not cross the portal. Focus on <body> (a click on a non-focusable spot) is inside no scope.

export const FOCUS_SCOPE_ATTR = 'data-focus-scope'

/** The preset editor's edit area and its detail card (PRD SD15). */
export const PRESET_EDITOR_SCOPE = 'preset-editor'

/** True while the focused element is the marked element of `scope` or inside it. */
export function focusWithin(scope: string): boolean {
  const el = document.activeElement
  return el !== null && el.closest(`[${FOCUS_SCOPE_ATTR}="${scope}"]`) !== null
}
