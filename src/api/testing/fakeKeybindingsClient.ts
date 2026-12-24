// Test only — a fake `KeybindingsClient` whose applied snapshot the test sets; `write` and `pull` reject.

import type { KeybindingsClient, KeybindingsSnapshot } from '../keybindingsClient'

export function fakeKeybindingsClient(initial: KeybindingsSnapshot | null = null): {
  client: KeybindingsClient
  /** Applies `s` and tells every subscriber, as a newer snapshot does. */
  set(s: KeybindingsSnapshot): void
} {
  let current = initial
  const listeners = new Set<(s: KeybindingsSnapshot) => void>()
  const client: KeybindingsClient = {
    snapshot: () => current,
    subscribe(l) {
      listeners.add(l)
      if (current) l(current)
      return () => {
        listeners.delete(l)
      }
    },
    write: () => Promise.reject(new Error('not in this test')),
    pull: () => Promise.reject(new Error('not in this test')),
    install: () => () => {},
  }
  return {
    client,
    set(s) {
      current = s
      for (const l of [...listeners]) l(s)
    },
  }
}

/** A snapshot of a readable file holding `bindings`. */
export function keybindingsSnapshot(rev: number, bindings: unknown[]): KeybindingsSnapshot {
  return { rev, file: 'ok', bindings }
}
