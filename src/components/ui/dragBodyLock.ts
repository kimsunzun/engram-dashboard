// The body cursor and text-selection lock held while a pointer drags a boundary (the layout splitters, the library pane boundaries).
// Drags can overlap (two dividers, two pointers). The first drag saves the original body style once and the last restores it — per-drag save/restore would let the first to end release the lock of the remaining drag, or let the last revive another drag's lock value as the "original".

const bodyLocks = new Map<object, string>()
let bodyOriginal: { cursor: string; userSelect: string } | null = null

export function lockBody(owner: object, cursor: string): void {
  if (bodyLocks.size === 0) {
    bodyOriginal = { cursor: document.body.style.cursor, userSelect: document.body.style.userSelect }
  }
  bodyLocks.set(owner, cursor)
  document.body.style.cursor = cursor
  document.body.style.userSelect = 'none'
}

export function unlockBody(owner: object): void {
  if (!bodyLocks.delete(owner)) return
  if (bodyLocks.size > 0) {
    const cursors = [...bodyLocks.values()]
    document.body.style.cursor = cursors[cursors.length - 1]
    return
  }
  if (bodyOriginal !== null) {
    document.body.style.cursor = bodyOriginal.cursor
    document.body.style.userSelect = bodyOriginal.userSelect
    bodyOriginal = null
  }
}
