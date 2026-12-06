// Fetches the reference graph and keeps it current. ADR-0426: no polling and no folder watching — it re-fetches the whole graph
//   on its triggers only.
// Guarantees: every trigger is subscribed before the first fetch (a change between them is not missed); at most one fetch is in
//   flight — a trigger during a fetch marks the source dirty and one more fetch runs after it; every completed reply is handed
//   on (none is dropped as stale, so a run of edits shows each completed state); a failed fetch is retried once, then the
//   error is handed on and the caller keeps the last graph.

import type { LibraryReferenceGraphOk } from '../../api/busTypes'

/** Subscribes `fire` to one re-fetch cause; returns the release function. */
export type Trigger = (fire: () => void) => () => void

export interface GraphSourceDeps {
  fetch: () => Promise<LibraryReferenceGraphOk>
  triggers: readonly Trigger[]
  onReply: (reply: LibraryReferenceGraphOk) => void
  onError: (error: unknown) => void
}

/** Starts the source; returns the stop function (releases every trigger; a reply that lands later is ignored). */
export function startGraphSource(deps: GraphSourceDeps): () => void {
  let inFlight = false
  let dirty = false
  let stopped = false

  const request = () => {
    if (stopped) return
    if (inFlight) {
      dirty = true
      return
    }
    void run()
  }

  const attempt = async (): Promise<LibraryReferenceGraphOk> => {
    try {
      return await deps.fetch()
    } catch (first) {
      if (stopped) throw first
      console.warn('[referenceGraph] fetch failed, retrying once:', first)
      return await deps.fetch()
    }
  }

  const run = async () => {
    inFlight = true
    dirty = false
    try {
      const reply = await attempt()
      if (!stopped) deps.onReply(reply)
    } catch (err) {
      if (!stopped) deps.onError(err)
    } finally {
      inFlight = false
      if (dirty) request()
    }
  }

  const releases = deps.triggers.map(trigger => trigger(request))
  request()
  return () => {
    stopped = true
    for (const release of releases) release()
  }
}
