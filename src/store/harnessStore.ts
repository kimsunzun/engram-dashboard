// The agent harness rows (`harness.list`, ADR-0441) — the refresh hook a harness-aware view (the create menu, later) reads.
// Nothing asks the daemon until a view pulls once: a `HarnessesChanged` notice re-asks only when rows are held or a pull is on its way, so a
//   window that shows no harnesses sends no bus command for them.

import { create } from 'zustand'

import { agentClient } from '../api/clientFactory'
import type { HarnessRow } from '../api/busTypes'

interface HarnessState {
  /** The last `harness.list` answer; `null` = never pulled. */
  rows: HarnessRow[] | null
  /**
   * Asks `harness.list` again and keeps the answer. A change notice that arrives while a pull is out may postdate the answer it brings, so
   * once the last pull out lands, one more pull follows. A refusal or a dropped connection keeps the rows held and rejects.
   */
  refresh(): Promise<void>
  /** A harness changed state (`HarnessesChanged`) or the link came back: re-asks when rows are held, or after the pull that is out. */
  changed(): void
}

export const useHarnessStore = create<HarnessState>((set, get) => {
  let pullsOut = 0
  let changedDuringPull = false
  const refreshQuietly = () => {
    get()
      .refresh()
      .catch(err => console.warn('[harnessStore] harness.list refresh failed:', err))
  }
  return {
    rows: null,
    async refresh() {
      pullsOut += 1
      try {
        const { harnesses } = await agentClient.busCommand('harness.list', {})
        set({ rows: harnesses })
      } finally {
        pullsOut -= 1
      }
      if (pullsOut === 0 && changedDuringPull) {
        changedDuringPull = false
        refreshQuietly()
      }
    },
    changed() {
      if (pullsOut > 0) {
        changedDuringPull = true
        return
      }
      if (get().rows === null) return
      refreshQuietly()
    },
  }
})
