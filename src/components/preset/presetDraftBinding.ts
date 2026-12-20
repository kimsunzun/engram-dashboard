// One editor's binding to the shell's draft of its preset (ADR-0525): it registers the view (`draft_open` / `draft_close`, balanced
//   whatever order the effects run in), hands the shell each `preset.get` it read (`draft_refresh`, with the `rev` it held when the
//   read started), sends each change as the whole lists (`draft_write`), takes the lists other views wrote from the shell's notices
//   (`draftViews.ts` routes them here) and asks the shell to save or revert. The view state is `presetDraft.ts`'s `ViewDraft`.
// Writes go one at a time, the latest lists after the answer of the one out: two writes out together could land in either order.
//   While one is out, the entries that arrive wait for its answer, so an entry older than this view's own write never replaces it;
//   an edit made meanwhile wins over them (it is written next — ui-rules R4, the last write wins).
// A save or revert waits until this view's writes are in. A save's failure shows in this view only (failure-reporting rule a).
// A structural reply rewrites the undo history once per operation (`op`), whatever the `rev`; a view whose draft it displaced drops
//   its history and opens the key again. A key the shell no longer holds (`draft-gone`) is opened again and read again.
// ADR-0525 · ADR-0522 · ADR-0338 decision 7

import {
  DRAFT_GONE,
  draftFailureText,
  draftRefusalCode,
  presetDrafts,
  type DraftSnapshot,
  type MapNotice,
  type SaveOutcome,
} from '../../api/presetDrafts'
import { escapeControls } from '../../lib/launchText'
import { pathKey } from '../../lib/libraryPath'
import { addBinding, removeBinding, bindingMoved } from './draftViews'
import {
  applyEdit,
  applyMap,
  emptyView,
  entryArgs,
  isDirty,
  redo,
  shownLists,
  takeEntry,
  undo,
  type DraftEdit,
  type DraftLists,
  type ViewDraft,
} from './presetDraft'
import { draftRefusalText, saveOutcomeText } from './presetWords'

export interface BindingState {
  view: ViewDraft
  /** The shell holds this view's open (it answered `draft_open`). */
  open: boolean
  /** A save asked in this view is out. */
  saveOut: boolean
  /** Why the last save asked in this view did not go through; `null` = it did, or the line was dismissed. */
  saveFailure: string | null
  /** The last refresh said the original changed meanwhile (M96). */
  hint: boolean
  /** Why a draft command of this view (open, refresh, write, revert) was refused; `null` = none since the last success. */
  failure: string | null
}

/** What the editor gives its binding. */
export interface BindingHost {
  /** Reads the preset again — its answer comes back through `refresh`. */
  reread(): void
  /** The editor's root — the close questions look for the views inside what closes. */
  element(): HTMLElement | null
}

type Refresh = { lists: DraftLists; rev: string; seenRev: number }

export class PresetDraftBinding {
  private state: BindingState
  private readonly listeners = new Set<() => void>()
  private stopped = false
  /** A write is out. */
  private writing = false
  /** The lists shown changed since the last write was sent. */
  private unsent = false
  /** Entries that arrived while a write was out. */
  private waiting: DraftSnapshot[] = []
  /** The structural operations already applied. */
  private readonly ops = new Set<number>()
  /** A refresh asked for before the open was answered. */
  private pendingRefresh: Refresh | null = null
  /** Callers waiting for this view's writes to be in. */
  private settledWaiters: Array<() => void> = []

  constructor(
    readonly daemonId: string,
    path: string,
    private readonly host: BindingHost,
  ) {
    this.state = { view: emptyView(path), open: false, saveOut: false, saveFailure: null, hint: false, failure: null }
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  getState = (): BindingState => this.state

  /** The key as the shell spells it now. */
  get path(): string {
    return this.state.view.path
  }

  /** The highest entry `rev` this view has taken — what a read started now passes as `seenRev`. */
  get rev(): number {
    return this.state.view.rev
  }

  get dirty(): boolean {
    return isDirty(this.state.view)
  }

  element(): HTMLElement | null {
    return this.host.element()
  }

  start(): void {
    addBinding(this)
    this.open()
  }

  /** Ends the view: its open is closed once the shell has answered it. */
  stop(): void {
    this.stopped = true
    removeBinding(this)
    if (this.state.open) this.closeKey(this.path)
    this.release()
  }

  /** What the editor read: `seenRev` = the `rev` this view held when that read started. */
  refresh(lists: DraftLists, rev: string, seenRev: number): void {
    if (this.stopped) return
    if (!this.state.open) {
      this.pendingRefresh = { lists, rev, seenRev }
      return
    }
    const path = this.path
    presetDrafts.refresh(this.daemonId, path, seenRev, { lists: entryArgs(lists), rev }).then(
      answer => {
        if (this.stopped) return
        this.set({ hint: answer.hint, failure: null })
        this.take(answer)
        this.flush()
      },
      (e: unknown) => this.refused('draft_refresh', e),
    )
  }

  edit(edit: DraftEdit): void {
    this.change(applyEdit(this.state.view, edit))
  }

  undo(): void {
    this.change(undo(this.state.view))
  }

  redo(): void {
    this.change(redo(this.state.view))
  }

  /** [Save] · Ctrl+S · the close question: the shell saves; the outcome's failure shows here. `null` = the shell refused the command. */
  async save(): Promise<SaveOutcome | null> {
    if (this.state.saveOut) return { outcome: 'busy' }
    this.set({ saveOut: true, saveFailure: null })
    await this.settled()
    try {
      const answer = await presetDrafts.save(this.daemonId, this.path)
      if (!this.stopped) {
        if (answer.entry !== null) this.take(answer.entry)
        const failure = saveOutcomeText(answer.outcome)
        if (failure === null && answer.outcome.outcome === 'saved') this.set({ hint: false })
        this.set({ saveFailure: failure })
      }
      if (answer.outcome.outcome !== 'saved' && answer.outcome.outcome !== 'clean') {
        console.warn(`[PresetDraftBinding] draft_save: ${answer.outcome.outcome}`)
      }
      return answer.outcome
    } catch (e) {
      console.error(`[PresetDraftBinding] draft_save failed: ${escapeControls(draftFailureText(e))}`)
      if (!this.stopped) {
        this.set({ saveFailure: draftRefusalText(e) })
        if (draftRefusalCode(e) === DRAFT_GONE) this.reopen(false)
      }
      return null
    } finally {
      if (!this.stopped) this.set({ saveOut: false })
    }
  }

  /** [Revert] and the close question's [Don't save]: the shell puts the baseline back; the preset is read again. `false` = refused. */
  async revert(): Promise<boolean> {
    await this.settled()
    try {
      const answer = await presetDrafts.revert(this.daemonId, this.path)
      if (!this.stopped) {
        this.take(answer.entry)
        this.set({ saveFailure: null, hint: false, failure: null })
        this.host.reread()
      }
      return true
    } catch (e) {
      this.refused('draft_revert', e)
      return false
    }
  }

  dismissSaveFailure(): void {
    this.set({ saveFailure: null })
  }

  /** An entry the shell sent for this key (`draftViews` routes it). */
  receive(entry: DraftSnapshot): void {
    if (this.stopped || !this.state.open) return
    this.take(entry)
  }

  /** A structural rewrite — once per operation, from the command's answer or any notice. */
  applyMap(map: MapNotice): void {
    if (this.stopped || this.ops.has(map.op)) return
    this.ops.add(map.op)
    if (map.displaced.some(path => pathKey(path) === pathKey(this.path))) {
      // The shell forgot the draft with this window's views of it: a new open registers with what holds the key now.
      this.reopen(true)
      return
    }
    const before = this.path
    this.set({ view: applyMap(this.state.view, map) })
    // The write out carries the paths from before the rewrite: the rewritten lists go after it.
    if (this.writing) this.unsent = true
    if (pathKey(before) !== pathKey(this.path)) bindingMoved()
  }

  private open(): void {
    const path = this.path
    presetDrafts.open(this.daemonId, path).then(
      entry => {
        if (this.stopped) {
          this.closeKey(entry.path)
          return
        }
        this.set({ open: true, failure: null, view: takeEntry(this.state.view, entry) })
        const pending = this.pendingRefresh
        this.pendingRefresh = null
        if (pending !== null) this.refresh(pending.lists, pending.rev, pending.seenRev)
        // An edit made while the key was opened again goes once the shell holds the lists.
        this.flush()
      },
      (e: unknown) => {
        console.error(`[PresetDraftBinding] draft_open failed: ${escapeControls(draftFailureText(e))}`)
        if (!this.stopped) this.set({ failure: draftRefusalText(e) })
      },
    )
  }

  /** Opens the key again and reads the preset again; `dropHistory` = the draft was displaced, so its undo history is no longer this one's. */
  private reopen(dropHistory: boolean): void {
    this.waiting = []
    this.unsent = false
    // The baseline goes with the key: nothing is written until the shell holds the lists again.
    const view = dropHistory ? emptyView(this.path) : { ...this.state.view, rev: 0, baseline: null }
    this.set({ open: false, view, hint: false })
    this.open()
    this.host.reread()
  }

  private closeKey(path: string): void {
    presetDrafts.close(this.daemonId, path).catch((e: unknown) => {
      console.error(`[PresetDraftBinding] draft_close failed: ${escapeControls(draftFailureText(e))}`)
    })
  }

  private change(next: ViewDraft): void {
    if (this.stopped || next === this.state.view) return
    this.set({ view: next })
    this.unsent = true
    this.flush()
  }

  /** Sends the lists shown when they changed and no write is out. */
  private flush(): void {
    const lists = shownLists(this.state.view)
    // No baseline = the shell does not hold this key's lists yet (`not-loaded`).
    if (this.writing || !this.unsent || !this.state.open || this.stopped || lists === null || this.state.view.baseline === null) {
      if (!this.writing && !this.unsent) this.release()
      return
    }
    this.unsent = false
    this.writing = true
    presetDrafts.write(this.daemonId, this.path, entryArgs(lists)).then(
      rev => {
        this.writing = false
        if (this.stopped) return
        let view: ViewDraft = { ...this.state.view, rev: Math.max(this.state.view.rev, rev) }
        for (const entry of this.drain()) view = takeEntry(view, entry, this.unsent)
        this.set({ view, failure: null })
        this.flush()
      },
      (e: unknown) => {
        this.writing = false
        if (this.stopped) return
        let view = this.state.view
        for (const entry of this.drain()) view = takeEntry(view, entry)
        this.set({ view })
        this.refused('draft_write', e)
        this.flush()
      },
    )
  }

  private drain(): DraftSnapshot[] {
    const waiting = this.waiting
    this.waiting = []
    return waiting
  }

  private take(entry: DraftSnapshot): void {
    if (this.writing) this.waiting.push(entry)
    else this.set({ view: takeEntry(this.state.view, entry) })
  }

  private refused(what: string, e: unknown): void {
    console.error(`[PresetDraftBinding] ${what} failed: ${escapeControls(draftFailureText(e))}`)
    if (this.stopped) return
    if (draftRefusalCode(e) === DRAFT_GONE) this.reopen(false)
    else this.set({ failure: draftRefusalText(e) })
  }

  /** Resolves once no write of this view is out or waiting to go. */
  private settled(): Promise<void> {
    if (!this.writing && !this.unsent) return Promise.resolve()
    return new Promise(resolve => this.settledWaiters.push(resolve))
  }

  private release(): void {
    const waiters = this.settledWaiters
    this.settledWaiters = []
    for (const resolve of waiters) resolve()
  }

  private set(change: Partial<BindingState>): void {
    this.state = { ...this.state, ...change }
    for (const listener of this.listeners) listener()
  }
}
