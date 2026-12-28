// The last move of a tab's menu that was refused (failure-reporting rule a: the menu is gone by then, so it is told on a band). Drawn by
//   `TabMoveNotice.tsx`; the next move takes it away.

let failure: string | null = null
const listeners = new Set<() => void>()

function set(next: string | null): void {
  if (next === failure) return
  failure = next
  for (const listener of [...listeners]) listener()
}

/** `why` = the shell's own sentence. */
export function reportTabMoveFailure(why: string): void {
  set(why)
}

export function clearTabMoveFailure(): void {
  set(null)
}

/** `useSyncExternalStore` pair. */
export function tabMoveFailure(): string | null {
  return failure
}

export function subscribeTabMoveFailure(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}
