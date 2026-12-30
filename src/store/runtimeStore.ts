// ADR-0475: the plugin runtime store's progress as this window last read it — what a preparing slot's panel draws (`RuntimePanels.tsx`).
// ★Receiving is only the one place `merge`★: the push (eventBus connects it) and the `runtime.status` answer guarantee no order between them, so the floor rule
//   in `merge` sorts out a late older copy — the same rule as `usageStore.merge` (the shell's socket marker, ADR-0195).
// Nothing asks the daemon until a panel watches: a window with no preparing slot only keeps the pushes.
// The store calls only `agentClient` (ADR-0011).

import { create } from 'zustand'

import type { RuntimeReading } from '../api/agentClient'
import { agentClient } from '../api/clientFactory'
import type { RuntimeSnapshot } from '../api/types'

interface RuntimeState {
  /** The last snapshot taken; `null` = none yet. Kept across a reconnect until a reading of the new socket replaces it. */
  snapshot: RuntimeSnapshot | null
  /** The largest socket marker taken (`RuntimeReading.socketEpoch`). 0 = none yet. */
  socketEpoch: number
  /** The floor — the largest revision taken on `socketEpoch`; `null` = forgotten (a larger marker arrived) or nothing taken. */
  revision: number | null
  /**
   * An answer asked since the last `watch` or `connected` has come back. Until then the held snapshot may be an older connection's (a missed push leaves a
   *   terminal state in place on a retry or reconnect), so a panel keeps asking even when the held entry looks settled; a failed ask leaves this false.
   */
  answered: boolean
  /**
   * Takes one reading by the floor rule: a larger marker forgets the floor and is taken (the daemon's revision restarts with each run); the same marker is taken when its
   *   revision is not below the floor (the largest wins, pushes and answers alike); a smaller marker is dropped. Marker 0 (unknown) keeps the held marker and meets the floor.
   */
  merge(reading: RuntimeReading): void
  /** Asks `runtime.status` and `merge`s the answer (and sets `answered` when no newer ask round began meanwhile). A refusal or a dropped connection keeps the held snapshot (logged; does not throw). */
  refresh(): Promise<void>
  /** A panel showing progress mounted: asks once now; returns the release. While one watches, each connection that comes up asks again (`connected`). */
  watch(): () => void
  /** The link came up: asks again when a panel watches — a push dropped while disconnected would otherwise leave the panel stale. */
  connected(): void
  /** The link stands for another daemon: its snapshot goes. The marker stays — the shell's never rewinds. */
  // ADR-0554
  daemonReplaced(): void
}

export const useRuntimeStore = create<RuntimeState>((set, get) => {
  let watchers = 0
  // Bumped by `watch` and `connected`: an answer to an ask made before the bump does not count as the fresh one.
  let askRound = 0
  const askAfresh = (): void => {
    askRound += 1
    set({ answered: false })
    void get().refresh()
  }
  return {
    snapshot: null,
    socketEpoch: 0,
    revision: null,
    answered: false,

    merge: ({ snapshot, socketEpoch }) =>
      set(state => {
        let held = state.socketEpoch
        let floor = state.revision
        // ADR-0195: the marker never rewinds within the shell process, so a smaller one belongs to a socket already replaced. The floor is forgotten here only — not on
        //   a connection state transition, which comes by another path and may land after the new socket's first reading.
        if (socketEpoch !== 0) {
          if (socketEpoch < held) return state
          if (socketEpoch > held) {
            held = socketEpoch
            floor = null
          }
        }
        if (floor !== null && snapshot.revision < floor) return state
        return { snapshot, socketEpoch: held, revision: snapshot.revision }
      }),

    refresh: async () => {
      const round = askRound
      try {
        get().merge(await agentClient.runtimeStatus())
        if (round === askRound) set({ answered: true })
      } catch (err) {
        console.warn('[runtimeStore] runtime.status failed — keeping the held snapshot:', err)
      }
    },

    watch: () => {
      watchers += 1
      askAfresh()
      let released = false
      return () => {
        if (released) return
        released = true
        watchers -= 1
      }
    },

    connected: () => {
      if (watchers > 0) askAfresh()
    },

    daemonReplaced: () => {
      askRound += 1
      set({ snapshot: null, revision: null, answered: false })
    },
  }
})
