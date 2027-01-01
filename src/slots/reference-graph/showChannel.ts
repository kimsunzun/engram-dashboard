// The viewer's side of what the shell keeps per graph slot (ADR-0427 · ADR-0594): register this mounted viewer, report its touches and
//   what it shows, and take the request the shell holds for this slot. The shell keeps the state (`src-tauri/src/layout/reference_graph.rs`); this
//   file only talks to it, plus the pure pieces the slot uses — when a touch and a view are reported, and the order a request is applied in.
// ★Calls invoke/listen directly★: shell-owned state, like `commands/viewCommandBridge.ts`.
// ★The request event is targeted★: listen with this window's label, or every window's viewer would wake for every request
//   (`EVT_GRAPH_REQUEST` in `src-tauri/src/commands/reference_graph.rs` — the two lines are a pair).

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import type { GraphShowRequest, HeldGraphRequest } from '../../api/layoutTypes'
import type { ShowStep } from './viewState'

const EVT_GRAPH_REQUEST = 'reference-graph:request'

/** A wheel burst reports its first event at once and its last when this long has passed since the first. */
export const WHEEL_BURST_MS = 1000

/** A changed view is reported this long after the first change since the last report. */
export const VIEW_REPORT_MS = 300

export interface GraphShowChannel {
  /** Answers the view reported last for this slot (`null` = none), by this viewer or the one before it. */
  register(slot: string, instance: string): Promise<string | null>
  unregister(slot: string, instance: string): Promise<void>
  /** `atMs` = when the touch happened (epoch ms) — the shell keeps the latest by this time, not by arrival. */
  touch(slot: string, instance: string, atMs: number): Promise<void>
  /** The shell keeps the request until a report names it as applied, and gives it to the next viewer if this one goes before that. */
  take(slot: string, instance: string): Promise<HeldGraphRequest | null>
  /** `view` = what the viewer shows (`keptText`); `applied` = the number of the newest request it is done with. */
  report(slot: string, instance: string, view: string, applied: number | null): Promise<void>
  /**
   * Calls `cb` when the shell says this slot has a request. `ready` settles once the listener is attached (`listen` is async —
   * a notice emitted before that is lost, so the first take waits for it); `off` detaches.
   */
  onRequest(slot: string, cb: () => void): { ready: Promise<void>; off: () => void }
}

export const graphShowChannel: GraphShowChannel = {
  register: (slot, instance) => invoke<string | null>('reference_graph_register', { slotId: slot, instance }),
  unregister: (slot, instance) => invoke('reference_graph_unregister', { slotId: slot, instance }),
  touch: (slot, instance, atMs) => invoke('reference_graph_touch', { slotId: slot, instance, atMs }),
  take: (slot, instance) => invoke<HeldGraphRequest | null>('reference_graph_take', { slotId: slot, instance }),
  report: (slot, instance, view, applied) => invoke('reference_graph_report', { slotId: slot, instance, view, applied }),
  onRequest: (slot, cb) => {
    let disposed = false
    let unlisten: (() => void) | undefined
    const ready = listen<{ slot: string }>(
      EVT_GRAPH_REQUEST,
      e => {
        if (!disposed && e.payload.slot === slot) cb()
      },
      { target: getCurrentWindow().label },
    ).then(off => {
      if (disposed) off()
      else unlisten = off
    })
    return {
      ready,
      off: () => {
        disposed = true
        unlisten?.()
      },
    }
  },
}

export interface TouchReporter {
  pointerDown(): void
  wheel(): void
  dispose(): void
}

/**
 * Turns pointer-downs and wheel events into touch reports: every pointer-down; a wheel burst's first event at once and its
 * last (if it had more than one) when `WHEEL_BURST_MS` has passed since the first. Each report carries the time its event
 * happened, so a trailing wheel report that arrives late cannot win over a later click (the shell compares the times).
 * A viewer never sees the shell's value, so it never skips a pointer-down.
 */
export function createTouchReporter(report: (atMs: number) => void, now: () => number = Date.now): TouchReporter {
  let timer: ReturnType<typeof setTimeout> | null = null
  let trailing: number | null = null
  return {
    pointerDown: () => report(now()),
    wheel: () => {
      const at = now()
      if (timer !== null) {
        trailing = at
        return
      }
      report(at)
      timer = setTimeout(() => {
        timer = null
        if (trailing !== null) report(trailing)
        trailing = null
      }, WHEEL_BURST_MS)
    },
    dispose: () => {
      if (timer !== null) clearTimeout(timer)
      timer = null
      trailing = null
    },
  }
}

export interface ViewReporter {
  /** The view changed. */
  changed(): void
  /** The viewer is done with request `id`: applied, or given up because its node never came. */
  applied(id: number): void
  /** Sends what is still waiting, now. */
  flush(): void
}

/**
 * Says when the view is reported: at most once in `VIEW_REPORT_MS`, and always once more after the last change. Every report names the newest request
 * the viewer is done with, so a report that failed loses nothing but time.
 */
export function createViewReporter(report: (applied: number | null) => void): ViewReporter {
  let timer: ReturnType<typeof setTimeout> | null = null
  let applied: number | null = null
  const send = () => {
    timer = null
    report(applied)
  }
  const changed = () => {
    timer ??= setTimeout(send, VIEW_REPORT_MS)
  }
  return {
    changed,
    applied: id => {
      applied = id
      changed()
    },
    flush: () => {
      if (timer === null) return
      clearTimeout(timer)
      send()
    },
  }
}

/** The order a request is applied in: search first (a search clears the selection), then the node, then the fit. */
export function showSteps(request: GraphShowRequest): ShowStep[] {
  const steps: ShowStep[] = []
  if (request.search !== null) steps.push({ kind: 'search', query: request.search })
  if (request.target !== null) steps.push({ kind: request.target.mode, node: request.target.node })
  if (request.fit) steps.push({ kind: 'fit' })
  return steps
}
