// What is painted over what in a window — the one place for the numbers of everything that floats, bottom to top. `FloatingLayer` and `Modal` set
//   them; a caller gives none.
// - ★A dialog is above everything that was open before it★: its question must not be covered by a box that is inert under it.
// - A tooltip is under menus and popups: a right click on the element it explains opens a menu right where it is.
// - The percentage after a zoom key is above the notice band (40, `NoticeOverlay`) and under all the rest, which a person opened or has to answer.
// - The others stand above the app's own layers: the notice band and the bottom-right column (45, `BottomRightColumn`).
// - A box opened from inside a dialog renders in its overlay (`FloatingLayer`), a stacking context of its own, so these same numbers put it
//   above that dialog.

export const LAYER = { zoomPercent: 41, card: 46, tooltip: 47, popup: 48, menu: 49, modal: 50 } as const
