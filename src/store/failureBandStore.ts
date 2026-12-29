// The failures this window tells on bands (failure-reporting rule a), of every source. A source hands over its whole list on each change: which entry a
//   new one replaces and when one goes is its own rule. A band that mirrors a state (connection, state file, keybindings file) is no event and is not here.

import { create } from 'zustand'

export interface FailureBand {
  /** Unique within its source — a band that keeps it is updated in place. */
  id: string
  severity: 'danger' | 'warning'
  role: 'alert' | 'status'
  /** Asked at each draw, so both follow a language switch (ADR-0373). */
  words(): string
  dismissLabel(): string
  /** `words` breaks its own lines. */
  lines?: true
  dismiss(): void
  /** What tells the bands of the source apart in the page. */
  mark: Record<`data-${string}`, string>
}

/** In their order on the notice layer. */
const SOURCES = ['create', 'tabMove', 'command'] as const
type Source = (typeof SOURCES)[number]

const useStore = create<Record<Source, readonly FailureBand[]>>(() => ({ create: [], tabMove: [], command: [] }))

export function showFailures(source: Source, bands: readonly FailureBand[]): void {
  useStore.setState({ [source]: bands })
}

export function useFailureBands(): FailureBand[] {
  const shown = useStore()
  return SOURCES.flatMap(source => shown[source].map(band => ({ ...band, id: `${source} ${band.id}` })))
}
