// One editor's binding to the shell's draft of its preset (ADR-0525): it registers the view (`draft_open` / `draft_close`, balanced
//   whatever order the effects run in), hands the shell each `preset.get` it adopted (`draft_refresh`, with the `rev` it held when that
//   read started), sends each change as the whole lists (`draft_write`), takes the lists other views wrote from the shell's notices
//   (`draftViews.ts` routes them here) and asks the shell to save or revert. The view state is `presetDraft.ts`'s `ViewDraft`.
// Reads: only a read started after the shell answered this view's open is adopted (`beginRead`), each with its own answer — a cached or
//   earlier read could carry a `rev` from before the open and would be refused, or seed an unloaded draft with an old file. The open's
//   answer asks for a fresh read.
// Writes go one at a time, the latest lists after the answer of the one out: two writes out together could land in either order.
//   While one is out, the entries that arrive wait for its answer, so an entry older than this view's own write never replaces it;
//   a change of this view the shell has not taken yet wins over them (it is written next — ui-rules R4, the last write wins). A change
//   stays pending until the shell takes it: a refused write is tried again by the next change or a save, and the view's end
//   (`stop`) closes the key only after its pending changes are written.
// No write goes while a revert is out: the shell could take it first and the revert would then erase it. A change made meanwhile stays
//   on screen and is written once the revert has settled, either way.
// A save or revert waits until this view's changes are with the shell; one that cannot be (a refused write, a draft that cannot be
//   opened or read) answers why instead of waiting, and the save tries the open, the read or the write again first. A save's failure
//   shows in this view only (failure-reporting rule a).
// A draft the shell turns clean without moving its baseline (a revert here or elsewhere, Discard All, an undo back to it in another
//   view) is read again: that baseline may be older than the file. So is a draft that stays unsaved while the shell rewrote its
//   baseline without a file rev (a structural reply that rewrote the file): only a read started at or after that `rev` lets the shell
//   take the file's rev without the "original changed" hint (its one pass after a rewrite), and the read a `library-changed` started
//   predates the rewrite.
// A structural reply rewrites the undo history once per operation (`op`), whatever the `rev`; a view whose draft it displaced drops
//   its history and opens the key again. A key the shell no longer holds (`draft-gone`) is opened again and read again, the changes
//   it never took kept and written once it is loaded.
// Known limits:
// - A notice that arrives before this view's draft_open answer is dropped (two views overlapping; the person's own overlap).
// - A failed event-listener registration leaves that window's mirror / summary stale until another surface subscribes.
// - Row selection / expansion / focus are not remapped in other views after a structural rewrite.
// - An edit whose write the shell refuses while the editor is being torn down (a preset switch) is logged, not kept.
// - A failed first draft_open leaves the editor empty until it is shown again; a read answered by a daemon the link has just
//   switched to, before library.status names it, is taken as the old daemon's.
// - A Revert answer that lands after a newer mirrored edit from another view shows the reverted lists until the next notice.
// - In the quit question, a draft_list answer older than the person's last answer can bring a resolved draft back (Cancel and
//   quit again clears it); a hold whose key an earlier list omitted waits for the list before showing Cancel.
// - [Save] in a close question that finds the draft already clean closes (nothing is left unsaved).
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
import type { PresetGetOk } from '../../api/busTypes'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { pathKey } from '../../lib/libraryPath'
import type { PresetReadEnd } from '../../slots/library/libraryQueries'
import { addBinding, removeBinding, bindingMoved } from './draftViews'
import {
  applyEdit,
  applyMap,
  emptyView,
  entryArgs,
  isDirty,
  listsOf,
  redo,
  sameJson,
  showEntry,
  shownLists,
  takeEntry,
  undo,
  type DraftEdit,
  type ViewDraft,
} from './presetDraft'
import { draftRefusalText, failureText, saveOutcomeText } from './presetWords'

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
  /** Reads the preset again — the editor hands a read started after the open to `beginRead`. */
  reread(): void
  /** The editor's root — the close questions look for the views inside what closes. */
  element(): HTMLElement | null
}

/** What a save asked in this view came to: the shell's outcome, or why it was not asked or not answered (`failure`). */
export type SaveTry = { outcome: SaveOutcome; failure?: undefined } | { failure: string; outcome?: undefined }

export class PresetDraftBinding {
  private state: BindingState
  private readonly listeners = new Set<() => void>()
  private stopped = false
  /** The shell answered this view's current open — it holds a view of the key. */
  private registered = false
  /** A `draft_open` is out. */
  private opening = false
  /** Counts opens: an open, read or write answer from before the last one belongs to a registration that is gone. */
  private epoch = 0
  /** Changes made in this view (edits, undo, redo, a rewrite over a write out), and how many of them the shell has taken. */
  private changes = 0
  private written = 0
  /** The person's changes among them (edits, undo, redo). */
  private edits = 0
  /** A write is out. */
  private writing = false
  /** Reverts out (head). */
  private reverting = 0
  /** Why the shell refused the last write — none goes again until the next change or a save. */
  private writeRefusal: string | null = null
  /** Why the lists cannot be loaded (the open or the read failed) — a save waits for nothing while it stands. */
  private loadFailure: string | null = null
  /** Reads adopted and not answered yet. */
  private reads = 0
  /** Entries that arrived while a write was out. */
  private waiting: DraftSnapshot[] = []
  /** The structural operations already applied. */
  private readonly ops = new Set<number>()
  /** Callers waiting for this view's changes to be with the shell — told `null`, or why they cannot be. */
  private settledWaiters: Array<(failure: string | null) => void> = []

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

  /** The highest entry `rev` this view has taken. */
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

  /** Ends the view: its open is closed once the shell has answered it and has taken this view's pending changes. */
  stop(): void {
    if (this.stopped) return
    this.stopped = true
    removeBinding(this)
    this.flush()
  }

  /**
   * A `preset.get` of this preset (of this daemon) starts: the end to tell its answer or failure, or `null` when this view does not
   * adopt it — before the shell answered the open, the read may predate it (the open asks for a fresh one).
   */
  beginRead(): PresetReadEnd | null {
    if (this.stopped || !this.registered) return null
    const epoch = this.epoch
    const seenRev = this.state.view.rev
    // Counted until the shell answered its refresh: a stopped view waits for a read that may load the lists its changes need.
    this.reads += 1
    return {
      done: answer => {
        if (epoch === this.epoch) {
          this.refresh(answer, seenRev)
          return
        }
        this.reads -= 1
        this.flush()
      },
      failed: error => {
        this.reads -= 1
        if (epoch === this.epoch && this.state.view.baseline === null && this.reads === 0) {
          this.loadFailure = t('presetDrafts.whyNotRead', { why: failureText(error) })
        }
        this.flush()
      },
    }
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

  /**
   * [Save] · Ctrl+S · the close question: the shell saves once this view's changes are with it; the failure shows here. A saved
   * outcome's `same` is false also when this view changed after the save was sent (the shell had not taken that change yet).
   */
  async save(): Promise<SaveTry> {
    if (this.state.saveOut) return { outcome: { outcome: 'busy' } }
    this.set({ saveOut: true, saveFailure: null })
    try {
      const pending = await this.settled()
      if (pending !== null) {
        if (!this.stopped) this.set({ saveFailure: pending })
        return { failure: pending }
      }
      const asked = this.changes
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
      // ADR-0338 decision 7: only a save of what this view shows lets a close go on.
      if (answer.outcome.outcome === 'saved' && answer.outcome.same && this.changes > asked) return { outcome: { outcome: 'saved', same: false } }
      return { outcome: answer.outcome }
    } catch (e) {
      console.error(`[PresetDraftBinding] draft_save failed: ${escapeControls(draftFailureText(e))}`)
      const failure = draftRefusalText(e)
      if (!this.stopped) {
        this.set({ saveFailure: failure })
        if (draftRefusalCode(e) === DRAFT_GONE) this.reopen(false)
      }
      return { failure }
    } finally {
      if (!this.stopped) this.set({ saveOut: false })
    }
  }

  /**
   * [Revert] and the close question's [Don't save]: the shell puts the baseline back, and the changes of this view it never took go
   * with it. `null` = reverted (a draft the shell no longer holds has nothing to revert); else why not.
   * ★It discards only what was shown when it was asked★: it waits for the changes on their way, and is dropped (`null`, nothing sent)
   * when this view was edited meanwhile or `still` — whether the person still wants it — answers no.
   */
  async revert(still: () => boolean = () => true): Promise<string | null> {
    const edits = this.edits
    await this.settled()
    if (this.edits !== edits || !still()) return null
    const upTo = this.changes
    this.reverting += 1
    try {
      const answer = await presetDrafts.revert(this.daemonId, this.path).finally(() => {
        this.reverting -= 1
      })
      this.written = Math.max(this.written, upTo)
      this.writeRefusal = null
      if (!this.stopped) {
        this.set({ saveFailure: null, hint: false, failure: null })
        // A change made since the revert was sent stays: it is written next.
        if (this.changes > upTo) this.take(answer.entry)
        else this.adopt(showEntry(this.state.view, answer.entry))
      }
      this.flush()
      return null
    } catch (e) {
      console.error(`[PresetDraftBinding] draft_revert failed: ${escapeControls(draftFailureText(e))}`)
      if (draftRefusalCode(e) === DRAFT_GONE) {
        this.written = Math.max(this.written, upTo)
        this.writeRefusal = null
        if (!this.stopped) this.reopen(false)
        this.flush()
        return null
      }
      const failure = draftRefusalText(e)
      if (!this.stopped) this.set({ failure })
      this.flush()
      return failure
    }
  }

  dismissSaveFailure(): void {
    this.set({ saveFailure: null })
  }

  /** An entry the shell sent or answered for this key (`draftViews` routes it). */
  receive(entry: DraftSnapshot): void {
    if (this.stopped || !this.registered) return
    this.take(entry)
  }

  /** A structural rewrite — once per operation, from the command's answer or any notice. */
  applyMap(map: MapNotice): void {
    if (this.stopped || this.ops.has(map.op)) return
    this.ops.add(map.op)
    if (map.displaced.some(path => pathKey(path) === pathKey(this.path))) {
      // The shell forgot the draft with this window's views of it: a new open registers with what holds the key now.
      this.written = this.changes
      this.writeRefusal = null
      this.reopen(true)
      return
    }
    const before = this.path
    this.set({ view: applyMap(this.state.view, map) })
    // The write out carries the paths from before the rewrite: the rewritten lists go after it.
    if (this.writing) this.changes += 1
    if (pathKey(before) !== pathKey(this.path)) bindingMoved()
  }

  private open(): void {
    const epoch = ++this.epoch
    const path = this.path
    this.registered = false
    this.opening = true
    this.loadFailure = null
    presetDrafts.open(this.daemonId, path).then(
      entry => {
        if (epoch !== this.epoch) {
          // A later open took over: this registration is not this view's any more.
          this.closeKey(entry.path)
          return
        }
        this.opening = false
        if (pathKey(entry.path) !== pathKey(this.path)) {
          // A rewrite moved this view's key while it was opened — register at the key it has now rather than go back. When the
          //   shell took the open before the move, that registration moved along and this view holds one more until its window goes.
          this.closeKey(entry.path)
          this.open()
          return
        }
        this.registered = true
        this.adopt(takeEntry(this.state.view, entry, this.changes > this.written))
        if (!this.stopped) {
          this.set({ open: true, failure: null })
          // A read started from now passes a `rev` at or above the open's — the one that brings the file in.
          this.host.reread()
        }
        this.flush()
      },
      (e: unknown) => {
        if (epoch !== this.epoch) return
        this.opening = false
        console.error(`[PresetDraftBinding] draft_open failed: ${escapeControls(draftFailureText(e))}`)
        this.loadFailure = draftRefusalText(e)
        if (!this.stopped) this.set({ failure: this.loadFailure })
        this.flush()
      },
    )
  }

  /** Opens the key again and reads the preset again; `dropHistory` = the draft was displaced, so its undo history is no longer this one's. */
  private reopen(dropHistory: boolean): void {
    this.waiting = []
    // The baseline goes with the key: nothing is written until the shell holds the lists again.
    const view = dropHistory ? emptyView(this.path) : { ...this.state.view, rev: 0, baseline: null }
    if (!this.stopped) this.set({ open: false, view, hint: false })
    else this.state = { ...this.state, open: false, view }
    this.open()
  }

  /** What the editor read, with the `rev` this view held when that read started. */
  private refresh(answer: PresetGetOk, seenRev: number): void {
    const epoch = this.epoch
    presetDrafts.refresh(this.daemonId, this.path, seenRev, { lists: entryArgs(listsOf(answer)), rev: answer.rev }).then(
      refreshed => {
        this.reads -= 1
        if (epoch === this.epoch) {
          this.loadFailure = null
          if (!this.stopped) this.set({ hint: refreshed.hint, failure: null })
          this.take(refreshed)
        }
        this.flush()
      },
      (e: unknown) => {
        this.reads -= 1
        if (epoch === this.epoch) {
          if (this.state.view.baseline === null && draftRefusalCode(e) !== DRAFT_GONE) this.loadFailure = draftRefusalText(e)
          this.refused('draft_refresh', e)
        }
        this.flush()
      },
    )
  }

  private closeKey(path: string): void {
    presetDrafts.close(this.daemonId, path).catch((e: unknown) => {
      console.error(`[PresetDraftBinding] draft_close failed: ${escapeControls(draftFailureText(e))}`)
    })
  }

  private change(next: ViewDraft): void {
    if (this.stopped || next === this.state.view) return
    this.set({ view: next })
    this.changes += 1
    this.edits += 1
    this.writeRefusal = null
    this.flush()
  }

  /** The shell holds this key's lists and this view has lists to send. */
  private canWrite(): boolean {
    return this.registered && this.writeRefusal === null && this.state.view.baseline !== null && shownLists(this.state.view) !== null
  }

  /** Sends the lists shown when the shell has not taken them and no write or revert is out; then tells the waiters, and ends a stopped view. */
  private flush(): void {
    if (!this.writing && this.reverting === 0 && this.changes > this.written && this.canWrite()) this.send()
    this.settle()
    if (this.stopped) this.closeIfDone()
  }

  private send(): void {
    const epoch = this.epoch
    const sent = this.changes
    this.writing = true
    presetDrafts.write(this.daemonId, this.path, entryArgs(shownLists(this.state.view)!)).then(
      rev => {
        this.writing = false
        if (epoch === this.epoch) {
          this.written = Math.max(this.written, sent)
          let view: ViewDraft = { ...this.state.view, rev: Math.max(this.state.view.rev, rev) }
          for (const entry of this.drain()) view = takeEntry(view, entry, this.changes > this.written)
          this.adopt(view)
          if (!this.stopped) this.set({ failure: null })
        }
        this.flush()
      },
      (e: unknown) => {
        this.writing = false
        if (epoch === this.epoch) {
          // The change stays pending: shown, and sent again by the next change or a save.
          let view = this.state.view
          for (const entry of this.drain()) view = takeEntry(view, entry, true)
          this.adopt(view)
          if (draftRefusalCode(e) !== DRAFT_GONE) this.writeRefusal = draftRefusalText(e)
          this.refused('draft_write', e)
        }
        this.flush()
      },
    )
  }

  /** A stopped view closes its key once nothing of it is on its way; a change it could not write is logged. */
  private closeIfDone(): void {
    if (this.writing || this.opening) return
    if (this.changes > this.written && (this.canWrite() || this.reads > 0)) return
    if (this.changes > this.written) {
      console.warn(`[PresetDraftBinding] ${escapeControls(this.path)}: changes not written when the view closed (${this.writeRefusal ?? this.loadFailure ?? 'not loaded'})`)
      this.written = this.changes
    }
    if (this.registered) {
      this.registered = false
      this.closeKey(this.path)
    }
  }

  private drain(): DraftSnapshot[] {
    const waiting = this.waiting
    this.waiting = []
    return waiting
  }

  private take(entry: DraftSnapshot): void {
    if (this.writing) this.waiting.push(entry)
    else this.adopt(takeEntry(this.state.view, entry, this.changes > this.written))
  }

  /**
   * Shows `next`; a draft the shell turned clean without moving its baseline is read again (that baseline may be older than the file),
   * and so is one that stays unsaved while its baseline moved without its file rev (a structural rewrite — the shell takes the rev
   * of the file it wrote from a later read).
   */
  private adopt(next: ViewDraft): void {
    const before = this.state.view
    if (next === before) return
    if (this.stopped) {
      this.state = { ...this.state, view: next }
      return
    }
    this.set({ view: next })
    if (isDirty(before) && !isDirty(next) && before.baseline !== null && sameJson(before.baseline, next.baseline)) this.host.reread()
    else if (isDirty(next) && before.baseline !== null && before.baseRev === next.baseRev && !sameJson(before.baseline, next.baseline)) {
      this.host.reread()
    }
  }

  private refused(what: string, e: unknown): void {
    // Not a failure: the shell forgot the draft (a discard that left no view), and opening it again is all there is to do.
    if (draftRefusalCode(e) === DRAFT_GONE) {
      this.reopen(false)
      return
    }
    console.error(`[PresetDraftBinding] ${what} failed: ${escapeControls(draftFailureText(e))}`)
    if (!this.stopped) this.set({ failure: draftRefusalText(e) })
  }

  /** Whether this view's changes are with the shell: `null` = they are, a text = why they cannot be, `undefined` = not yet. */
  private writeState(): string | null | undefined {
    if (this.writing) return undefined
    if (this.changes <= this.written) return null
    return this.writeRefusal ?? this.loadFailure ?? undefined
  }

  /** Resolves once this view's changes are with the shell (`null`) or cannot be (why); a failed open, read or write is tried again first. */
  private settled(): Promise<string | null> {
    if (!this.stopped) {
      if (this.writeRefusal !== null) this.writeRefusal = null
      if (!this.registered && !this.opening) this.open()
      else if (this.registered && this.state.view.baseline === null && this.reads === 0 && this.loadFailure !== null) {
        this.loadFailure = null
        this.host.reread()
      }
      this.flush()
    }
    const now = this.writeState()
    if (now !== undefined) return Promise.resolve(now)
    return new Promise(resolve => this.settledWaiters.push(resolve))
  }

  /** Tells the waiters once this view's changes are with the shell or cannot be. */
  private settle(): void {
    const now = this.writeState()
    if (now === undefined || this.settledWaiters.length === 0) return
    const waiters = this.settledWaiters
    this.settledWaiters = []
    for (const resolve of waiters) resolve(now)
  }

  private set(change: Partial<BindingState>): void {
    this.state = { ...this.state, ...change }
    for (const listener of this.listeners) listener()
  }
}
