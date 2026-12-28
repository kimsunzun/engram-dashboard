// The failures of "Create agent" that no agent row can carry (failure-reporting rule a, ADR-0550 decision 1): the start was refused before the
//   agent was saved — a preset that blocks the launch, a chat harness whose program is not installed — or no tree on screen shows the row
//   of the one that was saved. A lost answer is kept here too, until the agent it may have made appears. Read by `components/layout/CreateFailureNotices.tsx` as bands of this window.

import { useAgentStore } from '../store/agentStore'

export interface CreateFailure {
  id: number
  /** Set for a lost answer: whether the agent has appeared after all. */
  made?: () => boolean
  /** The rejection as it came — worded where shown, so it follows a language switch (ADR-0373). */
  error: unknown
}

let failures: readonly CreateFailure[] = []
let lastId = 0
const listeners = new Set<() => void>()

/** The watch on the agent list — only while a lost answer is shown. */
let unwatch: (() => void) | null = null

function set(next: readonly CreateFailure[]): void {
  failures = next
  const waiting = next.some(failure => failure.made !== undefined)
  if (waiting && unwatch === null) unwatch = useAgentStore.subscribe(dropMade)
  if (!waiting) {
    unwatch?.()
    unwatch = null
  }
  for (const listener of [...listeners]) listener()
}

function dropMade(): void {
  const left = failures.filter(failure => failure.made?.() !== true)
  if (left.length < failures.length) set(left)
}

/** `made` = for a lost answer, how to tell that the agent is there: then nothing is shown (any more). */
export function reportCreateFailure(error: unknown, made?: () => boolean): void {
  if (made?.() !== true) set([...failures, { id: ++lastId, error, ...(made && { made }) }])
}

export function dismissCreateFailure(id: number): void {
  set(failures.filter(failure => failure.id !== id))
}

/** A new try is on its way — what the last one came to is no news any more. */
export function clearCreateFailures(): void {
  if (failures.length > 0) set([])
}

/** `useSyncExternalStore` pair — the array identity changes only on a change. */
export function createFailures(): readonly CreateFailure[] {
  return failures
}

export function subscribeCreateFailures(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}
