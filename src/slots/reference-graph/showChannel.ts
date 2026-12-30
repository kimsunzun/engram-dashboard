// The viewer's side of `referenceGraph.show` (ADR-0427): register this mounted viewer with the shell, report touches, and take
//   the request the shell holds for it. A viewer id is a slot's id, or the graph window's own (`reference_graph_window_viewer`).
//   The shell keeps the state (`src-tauri/src/layout/reference_graph.rs`); this
//   file only talks to it, plus two pure pieces the slot uses — the touch throttle and the order a request is applied in.
// ★Calls invoke/listen directly★: shell-owned state, like `commands/viewCommandBridge.ts`.
// ★The request event is targeted★: listen with this window's label, or every window's viewer would wake for every request
//   (`EVT_GRAPH_REQUEST` in `src-tauri/src/commands/reference_graph.rs` — the two lines are a pair).

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import type { GraphShowRequest } from '../../api/layoutTypes'
import type { ShowStep } from './viewState'

const EVT_GRAPH_REQUEST = 'reference-graph:request'

/** A wheel burst reports its first event at once and its last when this long has passed since the first. */
export const WHEEL_BURST_MS = 1000

export interface GraphShowChannel {
  register(viewer: string, instance: string): Promise<void>
  unregister(viewer: string, instance: string): Promise<void>
  /** `atMs` = when the touch happened (epoch ms) — the shell keeps the latest by this time, not by arrival. */
  touch(viewer: string, instance: string, atMs: number): Promise<void>
  take(viewer: string, instance: string): Promise<GraphShowRequest | null>
  /**
   * Calls `cb` when the shell says this viewer has a request. `ready` settles once the listener is attached (`listen` is async —
   * a notice emitted before that is lost, so the first take waits for it); `off` detaches.
   */
  onRequest(viewer: string, cb: () => void): { ready: Promise<void>; off: () => void }
}

export const graphShowChannel: GraphShowChannel = {
  register: (viewer, instance) => invoke('reference_graph_register', { viewer, instance }),
  unregister: (viewer, instance) => invoke('reference_graph_unregister', { viewer, instance }),
  touch: (viewer, instance, atMs) => invoke('reference_graph_touch', { viewer, instance, atMs }),
  take: (viewer, instance) => invoke<GraphShowRequest | null>('reference_graph_take', { viewer, instance }),
  onRequest: (viewer, cb) => {
    let disposed = false
    let unlisten: (() => void) | undefined
    const ready = listen<{ viewer: string }>(
      EVT_GRAPH_REQUEST,
      e => {
        if (!disposed && e.payload.viewer === viewer) cb()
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

/** The order a request is applied in: search first (a search clears the selection), then the node, then the fit. */
export function showSteps(request: GraphShowRequest): ShowStep[] {
  const steps: ShowStep[] = []
  if (request.search !== null) steps.push({ kind: 'search', query: request.search })
  if (request.target !== null) steps.push({ kind: request.target.mode, node: request.target.node })
  if (request.fit) steps.push({ kind: 'fit' })
  return steps
}
