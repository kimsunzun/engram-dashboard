// The command-failure bands of this window (failure-reporting rule a) — of key runs and of clicks (`commands/dispatch.ts`): one band per
//   key and command, or per command without a key — a later failure of the same pair, a repeat included, replaces its text instead of
//   adding a band. Read by `components/layout/KeybindingNotices.tsx`.

export interface KeyFailure {
  /** Stable per key and command. */
  id: string
  /** Key label (`Ctrl+Tab`) — not translated; `null` = no key ran it (a click). */
  key: string | null
  /** The band resolves the command's title when it draws, in the current UI language. */
  commandId: string
  /** The error's text; `null` = no answer came, so the command may have been applied (`isNoAnswer`); with `done` what it left undone. */
  message: string | null
  /** The command went through for this (an item's name, or several); absent = it failed or its answer was lost. */
  done?: string
}

let failures: readonly KeyFailure[] = []
const listeners = new Set<() => void>()

function emit(): void {
  for (const listener of [...listeners]) listener()
}

/** Shows (or updates) the band for this key and command. Its callers are `commands/dispatch.ts`'s — they log the failure too. */
export function reportKeyFailure(f: Omit<KeyFailure, 'id'>): void {
  const id = `${f.key ?? ''}\n${f.commandId}`
  const entry: KeyFailure = { id, ...f }
  const i = failures.findIndex(x => x.id === id)
  failures = i < 0 ? [...failures, entry] : failures.map((x, j) => (j === i ? entry : x))
  emit()
}

export function dismissKeyFailure(id: string): void {
  failures = failures.filter(x => x.id !== id)
  emit()
}

/** The link stands for another daemon: what these runs came to is about the one that was left. */
// ADR-0554
export function clearKeyFailures(): void {
  failures = []
  emit()
}

/** `useSyncExternalStore` pair — the array identity changes only on a change. */
export function keyFailures(): readonly KeyFailure[] {
  return failures
}

export function subscribeKeyFailures(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** Test only. */
export const __resetKeyFailuresForTest = clearKeyFailures
