// Test only — a fake of the shell's preset draft store behind `DraftIpc` (`api/presetDrafts.ts`), one window ('main'): the entry
//   rules the front relies on (open · refresh · write · close · save · revert · Save All · Discard All · apply_map · list · the quit
//   hold) and the events (`preset-draft:updated` to the window only when it holds a second view of the key, or with a map, or for
//   Save All / Discard All, which no window sent; `drafts:changed` on a dirty / saving change). A test can hold the events
//   (`holdEvents`) or a command's answer (`holdAnswer`) to order a notice against the answer. The save is the test's `save(path, fields)` — the fields that differ from the
//   baseline, as the shell sends them; it resolves the file's new `rev`, and a thrown `BusCommandError`-like error is a refusal,
//   anything else no answer. The canonical rules are `src-tauri/src/preset_drafts/mod.rs`.

import { resetDraftSummaryForTest } from '../../components/preset/draftSummary'
import { resetDraftViewsForTest } from '../../components/preset/draftViews'
import { listsFromWire, entryArgs, mapLists, sameJson } from '../../components/preset/presetDraft'
import { atOrUnder, pathKey } from '../../lib/libraryPath'
import {
  setDraftIpcForTest,
  type DraftIpc,
  type DraftNotice,
  type DraftSnapshot,
  type MapNotice,
  type MapRow,
  type QuitHeld,
  type SaveAnswer,
  type SaveOutcome,
  type WireLists,
} from '../presetDrafts'

export interface FakeEntry {
  daemonId: string
  path: string
  rev: number
  current: WireLists | null
  baseline: WireLists | null
  baseRev: string | null
  baselineAt: number
  /** The `rev` of the last structural rewrite of the baseline whose refresh pass is still open (the shell's `rewrite_at`). */
  rewriteAt: number | null
  saving: boolean
  baselineUnknown: boolean
  views: number
}

export interface FakeDraftShell extends DraftIpc {
  entries: Map<string, FakeEntry>
  /** Every invoke, in order. */
  calls: { cmd: string; args: Record<string, unknown> }[]
  /** Every event sent, in order. */
  sent: { event: string; payload: unknown }[]
  /** The daemon's `preset.save`: resolves the file's new `rev`. */
  save: (path: string, fields: WireLists) => Promise<string>
  /** Refuses the next `times` invokes of `cmd` with `{code, message}`. */
  refuseNext(cmd: string, code: string, message?: string, times?: number): void
  /** Holds the answer of the next invoke of `cmd` (its work and events done) until the returned release is called. */
  holdAnswer(cmd: string): () => void
  /** Holds every event sent until `releaseEvents`. */
  holdEvents: boolean
  releaseEvents(): void
  /** Holds every `draft_write` until `releaseWrites`. */
  holdWrites: boolean
  releaseWrites(): void
  quitHeld: QuitHeld | null
  /** Sends an event as the shell would. */
  emit(event: string, payload: unknown): void
  entry(daemonId: string, path: string): FakeEntry | undefined
  /** Puts a loaded entry, as another window's view would have left it. */
  put(daemonId: string, path: string, lists: WireLists, over?: Partial<FakeEntry>): FakeEntry
  callsOf(cmd: string): Record<string, unknown>[]
}

const keyOf = (daemonId: string, path: string) => `${daemonId}\n${pathKey(path)}`

function snapshot(e: FakeEntry): DraftSnapshot {
  return {
    daemon_id: e.daemonId,
    path: e.path,
    rev: e.rev,
    current: e.current,
    baseline: e.baseline,
    base_rev: e.baseRev,
    dirty: dirty(e),
    saving: e.saving,
    baseline_unknown: e.baselineUnknown,
  }
}

function dirty(e: FakeEntry): boolean {
  return e.current !== null && !sameJson(e.current, e.baseline)
}

function refusal(code: string, message = code): { code: string; message: string } {
  return { code, message }
}

export function createFakeDraftShell(): FakeDraftShell {
  const listeners = new Map<string, Set<(payload: unknown) => void>>()
  const refusals = new Map<string, { code: string; message: string; times: number }>()
  const heldWrites: Array<() => void> = []
  const heldAnswers = new Map<string, Promise<void>>()
  const heldEvents: Array<{ event: string; payload: unknown }> = []
  const deliver = (event: string, payload: unknown) => {
    for (const handler of [...(listeners.get(event) ?? [])]) handler(payload)
  }
  let lastRev = 0
  let lastOp = 0

  const shell: FakeDraftShell = {
    entries: new Map(),
    calls: [],
    sent: [],
    save: async () => 'saved',
    holdWrites: false,
    holdEvents: false,
    quitHeld: null,
    refuseNext(cmd, code, message, times = 1) {
      refusals.set(cmd, { ...refusal(code, message), times })
    },
    holdAnswer(cmd) {
      let release: () => void = () => {}
      heldAnswers.set(cmd, new Promise<void>(go => (release = go)))
      return () => release()
    },
    releaseEvents() {
      shell.holdEvents = false
      for (const { event, payload } of heldEvents.splice(0)) deliver(event, payload)
    },
    releaseWrites() {
      shell.holdWrites = false
      for (const go of heldWrites.splice(0)) go()
    },
    emit(event, payload) {
      shell.sent.push({ event, payload })
      if (shell.holdEvents) heldEvents.push({ event, payload })
      else deliver(event, payload)
    },
    entry: (daemonId, path) => shell.entries.get(keyOf(daemonId, path)),
    put(daemonId, path, lists, over = {}) {
      const e: FakeEntry = {
        daemonId,
        path,
        rev: ++lastRev,
        current: lists,
        baseline: lists,
        baseRev: 'r1',
        baselineAt: lastRev,
        rewriteAt: null,
        saving: false,
        baselineUnknown: false,
        views: 0,
        ...over,
      }
      shell.entries.set(keyOf(daemonId, path), e)
      return e
    },
    callsOf: cmd => shell.calls.filter(c => c.cmd === cmd).map(c => c.args),
    async listen(event, handler) {
      const set = listeners.get(event) ?? new Set()
      set.add(handler)
      listeners.set(event, set)
      return () => set.delete(handler)
    },
    async invoke<T>(cmd: string, raw?: Record<string, unknown>): Promise<T> {
      const args = raw ?? {}
      shell.calls.push({ cmd, args })
      const refused = refusals.get(cmd)
      if (refused) {
        refused.times -= 1
        if (refused.times <= 0) refusals.delete(cmd)
        throw refusal(refused.code, refused.message)
      }
      const answer = await run(cmd, args)
      const held = heldAnswers.get(cmd)
      if (held) {
        heldAnswers.delete(cmd)
        await held
      }
      return answer as T
    },
  }

  const changed = (e: FakeEntry, before: [boolean, boolean]) => {
    const now: [boolean, boolean] = [dirty(e), e.saving]
    if (now[0] !== before[0] || now[1] !== before[1]) {
      shell.emit('drafts:changed', { daemon_id: e.daemonId, path: e.path, dirty: now[0], saving: now[1] })
    }
  }
  // The window hears an entry change only when it holds a second view of it (it sent the change from the first).
  const mirror = (e: FakeEntry, fromWindow: boolean, map: MapNotice | null = null) => {
    if (e.views === 0 || (fromWindow && e.views < 2 && map === null)) return
    const notice: DraftNotice = { ...snapshot(e), map }
    shell.emit('preset-draft:updated', notice)
  }
  const held = (args: Record<string, unknown>): FakeEntry => {
    const e = shell.entry(String(args.daemonId), String(args.path))
    if (!e) throw refusal('draft-gone', `no draft of ${String(args.path)}`)
    return e
  }
  const retire = (e: FakeEntry) => {
    if (e.views === 0 && !dirty(e) && !e.saving) shell.entries.delete(keyOf(e.daemonId, e.path))
  }

  /** `fromWindow` = this window sent the save (`draft_save`); Save All comes from no window. */
  async function saveOne(e: FakeEntry, fromWindow: boolean): Promise<SaveAnswer> {
    if (e.saving) return { path: e.path, outcome: { outcome: 'busy' }, entry: snapshot(e) }
    if (!dirty(e)) return { path: e.path, outcome: { outcome: 'clean' }, entry: snapshot(e) }
    const sent = e.current as WireLists
    const fields: WireLists = {}
    for (const [name, list] of Object.entries(sent)) {
      if (e.baselineUnknown || e.baseline === null || !sameJson(list, e.baseline[name])) fields[name] = list
    }
    const before: [boolean, boolean] = [dirty(e), e.saving]
    e.saving = true
    changed(e, before)
    let outcome: SaveOutcome
    try {
      const rev = await shell.save(e.path, fields)
      const was: [boolean, boolean] = [dirty(e), e.saving]
      e.saving = false
      e.baseline = sent
      e.baseRev = rev
      e.baselineUnknown = false
      e.rev = ++lastRev
      e.baselineAt = e.rev
      outcome = { outcome: 'saved', same: sameJson(e.current, sent) }
      changed(e, was)
      mirror(e, fromWindow)
    } catch (error) {
      const was: [boolean, boolean] = [dirty(e), e.saving]
      e.saving = false
      const code = (error as { code?: unknown }).code
      if (typeof code === 'string') {
        outcome = { outcome: 'refused', code, message: String((error as { message?: unknown }).message ?? ''), args: (error as { args?: Record<string, unknown> | null }).args ?? null }
      } else {
        e.baselineUnknown = true
        outcome = { outcome: 'no-answer', message: error instanceof Error ? error.message : String(error) }
      }
      changed(e, was)
    }
    return { path: e.path, outcome, entry: snapshot(e) }
  }

  /** `fromWindow` = this window sent the revert (`draft_revert`); Discard All comes from no window. */
  function revertOne(e: FakeEntry, fromWindow: boolean) {
    const before: [boolean, boolean] = [dirty(e), e.saving]
    const reverted = dirty(e)
    if (reverted) {
      e.current = e.baseline
      e.rev = ++lastRev
      mirror(e, fromWindow)
      changed(e, before)
    }
    return { path: e.path, reverted, entry: snapshot(e) }
  }

  async function run(cmd: string, args: Record<string, unknown>): Promise<unknown> {
    switch (cmd) {
      case 'draft_open': {
        const daemonId = String(args.daemonId)
        const path = String(args.path)
        let e = shell.entry(daemonId, path)
        if (!e) {
          e = { daemonId, path, rev: 0, current: null, baseline: null, baseRev: null, baselineAt: 0, rewriteAt: null, saving: false, baselineUnknown: false, views: 0 }
          shell.entries.set(keyOf(daemonId, path), e)
        }
        e.views += 1
        return snapshot(e)
      }
      case 'draft_refresh': {
        const e = held(args)
        const file = args.file as { lists: WireLists; rev: string }
        const before: [boolean, boolean] = [dirty(e), e.saving]
        if (!dirty(e) && e.baselineAt <= Number(args.seenRev)) {
          if (!(e.current !== null && sameJson(e.current, file.lists) && sameJson(e.baseline, file.lists) && e.baseRev === file.rev)) {
            e.current = file.lists
            e.baseline = file.lists
            e.baseRev = file.rev
            e.baselineUnknown = false
            e.rev = ++lastRev
            e.baselineAt = e.rev
            mirror(e, true)
          }
          e.rewriteAt = null
        } else if (e.rewriteAt !== null && e.current !== null && Number(args.seenRev) >= e.rewriteAt) {
          // The first read at or after a structural rewrite: a file holding just that rewrite moves `baseRev` without the hint.
          e.rewriteAt = null
          if (sameJson(e.baseline, file.lists) && e.baseRev !== file.rev) {
            e.baseRev = file.rev
            e.rev = ++lastRev
            mirror(e, true)
          }
        }
        changed(e, before)
        return { ...snapshot(e), hint: dirty(e) && e.baseRev !== file.rev }
      }
      case 'draft_write': {
        const e = held(args)
        if (e.current === null) throw refusal('not-loaded')
        if (shell.holdWrites) await new Promise<void>(go => heldWrites.push(go))
        const current = args.current as WireLists
        if (!sameJson(e.current, current)) {
          const before: [boolean, boolean] = [dirty(e), e.saving]
          e.current = current
          e.rev = ++lastRev
          mirror(e, true)
          changed(e, before)
        }
        return e.rev
      }
      case 'draft_close': {
        const e = shell.entry(String(args.daemonId), String(args.path))
        if (e) {
          e.views = Math.max(0, e.views - 1)
          retire(e)
        }
        return null
      }
      case 'draft_save':
        return saveOne(held(args), true)
      case 'draft_revert':
        return revertOne(held(args), true)
      case 'draft_save_all': {
        const out: SaveAnswer[] = []
        for (const e of [...shell.entries.values()].filter(e => e.daemonId === args.daemonId && dirty(e)).sort((a, b) => (a.path < b.path ? -1 : 1))) {
          out.push(await saveOne(e, false))
        }
        return out
      }
      case 'draft_discard_all':
        return [...shell.entries.values()].filter(e => e.daemonId === args.daemonId && dirty(e)).map(e => revertOne(e, false))
      case 'draft_apply_map': {
        const daemonId = String(args.daemonId)
        const mapping = args.mapping as MapRow[]
        const removed = args.removed as string[]
        const removed_exact = args.removedExact as string[]
        const written = (args.written as string[]).map(pathKey)
        const displaced: FakeEntry[] = []
        for (const e of [...shell.entries.values()].filter(e => e.daemonId === daemonId)) {
          if (!(args.trashed as string[]).some(gone => atOrUnder(e.path, gone))) continue
          const before: [boolean, boolean] = [dirty(e), e.saving]
          shell.entries.delete(keyOf(daemonId, e.path))
          displaced.push(e)
          e.current = e.baseline
          changed(e, before)
        }
        const moved: { from: string; to: string }[] = []
        for (const e of [...shell.entries.values()].filter(e => e.daemonId === daemonId)) {
          const rewrite = (lists: WireLists) => entryArgs(mapLists(listsFromWire(lists), mapping, removed, removed_exact)) as unknown as WireLists
          let to = e.path
          for (const row of mapping) {
            if (row.exact ? pathKey(to) === pathKey(row.from) : pathKey(to) === pathKey(row.from) || pathKey(to).startsWith(`${pathKey(row.from)}/`)) {
              to = row.exact ? row.to : row.to + to.slice(row.from.length)
            }
          }
          if (e.current !== null) {
            const current = rewrite(e.current)
            const baseline = written.includes(pathKey(to)) ? rewrite(e.baseline as WireLists) : e.baseline
            const baselineChanged = !sameJson(baseline, e.baseline)
            if (!sameJson(current, e.current) || baselineChanged) {
              e.current = current
              e.baseline = baseline
              e.rev = ++lastRev
              if (baselineChanged) {
                e.baselineAt = e.rev
                e.rewriteAt = e.rev
              }
            }
          }
          if (to !== e.path) {
            moved.push({ from: e.path, to })
            shell.entries.delete(keyOf(daemonId, e.path))
            e.path = to
            shell.entries.set(keyOf(daemonId, to), e)
          }
        }
        const map: MapNotice = { op: ++lastOp, mapping, removed, removed_exact, moved, displaced: displaced.map(e => e.path) }
        for (const e of shell.entries.values()) if (e.daemonId === daemonId) mirror(e, false, map)
        return { map, stranded: [] }
      }
      case 'draft_list':
        return {
          drafts: [...shell.entries.values()]
            .filter(e => e.daemonId === args.daemonId && dirty(e))
            .map(e => ({ path: e.path, saving: e.saving }))
            .sort((a, b) => (a.path < b.path ? -1 : 1)),
          unwritten: false,
        }
      case 'draft_quit_held':
        return shell.quitHeld
      case 'draft_quit_cancel': {
        const ok = shell.quitHeld !== null && shell.quitHeld.hold === args.hold
        if (ok) shell.quitHeld = null
        return ok
      }
      default:
        throw new Error(`[fakeDraftShell] unexpected ${cmd}`)
    }
  }

  return shell
}

/** Routes the draft commands of this test through a new fake shell; pair with `removeFakeDraftShell` in `afterEach`. */
export function installFakeDraftShell(): FakeDraftShell {
  const shell = createFakeDraftShell()
  setDraftIpcForTest(shell)
  return shell
}

/** Tauri again, and this window's draft views and summary forgotten. */
export function removeFakeDraftShell(): void {
  setDraftIpcForTest(null)
  resetDraftViewsForTest()
  resetDraftSummaryForTest()
}
