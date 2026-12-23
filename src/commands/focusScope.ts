// The markers of S25's screens and the focus predicates their commands test in `when`: whether the keyboard focus is inside a marked
//   component. The markers are also the keymap's `libraryScreen` and `presetEditor` areas (`src/keymap/areas.ts`). A component marks
//   its root with `data-focus-scope="<name>"`; a part it renders through a portal (the preset editor's detail card) carries the same
//   marker, because DOM ancestry does not cross the portal. Focus on <body> (a click on a non-focusable spot) is inside no scope.

export const FOCUS_SCOPE_ATTR = 'data-focus-scope'

/** The preset editor's edit area and its detail card (PRD SD15). */
export const PRESET_EDITOR_SCOPE = 'preset-editor'

/**
 * On an element inside a preset editor that closes itself on Esc (the typed-folder form, `FolderSection.tsx`): the keymap runs before the
 * element's own handler, so `presetEditor.closeCard` leaves Esc there to it.
 */
export const OWN_ESCAPE_ATTR = 'data-own-escape'

/** The attribute a library slot's root carries with its number (`LibrarySlot`). */
export const LIBRARY_SLOT_ATTR = 'data-library-slot'

/** The root of the library slot holding the keyboard focus; `null` when the focus is in none. */
export function focusedLibrarySlot(): Element | null {
  return document.activeElement?.closest(`[${LIBRARY_SLOT_ATTR}]`) ?? null
}

/** The number (1–4) of the library slot around `el`; `null` when it sits in none. */
export function libraryNumberAround(el: Element | null): number | null {
  const slot = el?.closest(`[${LIBRARY_SLOT_ATTR}]`)
  const number = Number(slot?.getAttribute(LIBRARY_SLOT_ATTR))
  return slot && Number.isInteger(number) ? number : null
}

/** The number (1–4) of the library slot holding the keyboard focus; `null` when the focus is in none. */
export function focusedLibraryNumber(): number | null {
  return libraryNumberAround(document.activeElement)
}

/** True while the focused element is the marked element of `scope` or inside it. */
export function focusWithin(scope: string): boolean {
  const el = document.activeElement
  return el !== null && el.closest(`[${FOCUS_SCOPE_ATTR}="${scope}"]`) !== null
}
