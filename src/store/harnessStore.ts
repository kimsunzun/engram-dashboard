// The agent harness rows (`harness.list`, ADR-0441) — the refresh hook a harness-aware view (the create menu, later) reads.
// Nothing asks the daemon until a view pulls once: a `HarnessesChanged` notice re-asks only when rows are held, so a window that shows no
//   harnesses sends no bus command for them.

import { create } from 'zustand'

import { agentClient } from '../api/clientFactory'
import type { HarnessRow } from '../api/busTypes'

interface HarnessState {
  /** The last `harness.list` answer; `null` = never pulled. */
  rows: HarnessRow[] | null
  /** Asks `harness.list` again and keeps the answer. A refusal or a dropped connection keeps the rows held and rejects. */
  refresh(): Promise<void>
  /** A harness changed state (`HarnessesChanged`) or the link came back: re-asks when rows are held. */
  changed(): void
}

export const useHarnessStore = create<HarnessState>((set, get) => ({
  rows: null,
  async refresh() {
    const { harnesses } = await agentClient.busCommand('harness.list', {})
    set({ rows: harnesses })
  },
  changed() {
    if (get().rows === null) return
    get()
      .refresh()
      .catch(err => console.warn('[harnessStore] harness.list refresh failed:', err))
  },
}))
