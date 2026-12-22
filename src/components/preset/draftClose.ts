// The close questions (ADR-0338 decision 10 · ADR-0525 · ui-rules R7): a person's tab ✕ (or `tab.close`), slot close, or a pop-out's in-app title-bar ✕
//   that closes a view of a dirty draft asks "Save changes to <name>?" [Save] [Don't save] [Cancel] inside that gesture, before the
//   shell command — one question per draft, also when another view still shows it. [Save] asks the shell to save and goes on only when
//   it saved what the view showed (`saved` with `same`) or there was nothing to save; [Don't save] reverts the draft. When either
//   does not go through, the question says why (failure-reporting rule a) and the person answers again. [Cancel] stops the
//   close. Not asked: switching presets, a programmatic close — the bus and LLM callers of the same registry commands (`run`; only
//   `runAsHuman` asks) —, the OS close and quitting (the draft stays, ● at the next look — T-239 (5)).
// ★The question stays up while its answer is carried out★, so nothing else in the window can be pressed before the close ran or was
//   given up. [Close] during that wait gives the close up: the view stays whatever comes of the save or revert, which goes on.
// ★One close is asked about at a time in this window★: while one is, another close of a person — and every in-page leave
//   (`blockLeaves`) — does nothing.
// The question is drawn by this window's `DraftQuestionHost`.
// ADR-0338 decision 10 · ADR-0525 decision 4

import { useSyncExternalStore } from 'react'

import { t } from '../../i18n'
import { pathKey, presetName } from '../../lib/libraryPath'
import { blockLeaves } from '../../slots/settings/leaveCheck'
import { viewsIn } from './draftViews'
import type { PresetDraftBinding } from './presetDraftBinding'
import { closeSaveText } from './presetWords'

export interface DraftQuestion {
  /** Tells one draft's question from the next. */
  key: number
  /** Counts the times this draft was asked about: 0, then one more each time an answer did not go through. */
  asks: number
  /** The preset's shown name. */
  name: string
  /** A line under the title, as shown — why the last answer did not go through. */
  failure: string | null
  /** Saves or reverts the draft; resolves once the close goes on, or the question says why it does not. Not called again before that. */
  carryOut: (choice: 'save' | 'discard') => Promise<void>
  /** Gives the close up, also while an answer is carried out. */
  cancel: () => void
}

let open: DraftQuestion | null = null
let asked = 0
/** Lets the in-page leaves run again; `null` = no close is being asked about. */
let endClose: (() => void) | null = null
const listeners = new Set<() => void>()

function show(question: DraftQuestion | null): void {
  open = question
  for (const listener of listeners) listener()
}

/**
 * Asks about `view`'s draft until an answer goes through (`true`) or the person gives the close up (`false`). After `true` the
 * question is still drawn, for the caller to replace or take down.
 */
function askAbout(view: PresetDraftBinding): Promise<boolean> {
  const key = ++asked
  return new Promise(resolve => {
    let over = false
    const end = (go: boolean) => {
      over = true
      resolve(go)
    }
    const ask = (asks: number, failure: string | null) =>
      show({
        key,
        asks,
        name: presetName(view.path),
        failure,
        carryOut: async choice => {
          // The last failure goes as the next try starts.
          if (failure !== null) ask(asks, null)
          const why = choice === 'save' ? await saveLine(view) : await revertLine(view)
          if (over) return
          if (why === null) end(true)
          else ask(asks + 1, why)
        },
        cancel: () => {
          if (over) return
          show(null)
          end(false)
        },
      })
    ask(0, null)
  })
}

/** The question shown now, for the host. */
export function useDraftQuestion(): DraftQuestion | null {
  return useSyncExternalStore(
    listener => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => open,
  )
}

/** What a person closes: a tab canvas or a slot frame, `'window'` = this whole pop-out, `null` = no element of it here (nothing to ask). */
export type CloseScope = Node | 'window' | null

/** The dirty drafts shown inside `scope`, one view each, in document order. */
function dirtyDrafts(scope: CloseScope): PresetDraftBinding[] {
  if (scope === null) return []
  const seen = new Set<string>()
  const out: PresetDraftBinding[] = []
  for (const view of viewsIn(scope === 'window' ? null : scope)) {
    const key = `${view.daemonId}\n${pathKey(view.path)}`
    if (!view.dirty || seen.has(key)) continue
    seen.add(key)
    out.push(view)
  }
  return out
}

/** Asks for each draft in turn; `false` = the person gave the close up. */
async function askEach(drafts: PresetDraftBinding[]): Promise<boolean> {
  for (const view of drafts) if (!(await askAbout(view))) return false
  return true
}

/** [Save]: `null` = the close goes on, else the line saying why not. */
async function saveLine(view: PresetDraftBinding): Promise<string | null> {
  const saved = await view.save()
  return saved.outcome !== undefined ? closeSaveText(saved.outcome) : t('presetEditor.saveFailed', { why: saved.failure })
}

/** [Don't save]: `null` = the close goes on, else the line saying why not. */
async function revertLine(view: PresetDraftBinding): Promise<string | null> {
  const why = await view.revert()
  return why === null ? null : t('presetDrafts.revertFailed', { why })
}

/**
 * Before a person closes `scope`: `true` at once when it shows no dirty draft — so the close runs in the same turn — else a promise
 * of whether to go on, which is `false` at once while another close is being asked about.
 */
export function beforeClosing(scope: CloseScope): true | Promise<boolean> {
  if (endClose !== null) {
    console.warn('[draftClose] beforeClosing: a close is already being asked about — this one does not run')
    return Promise.resolve(false)
  }
  const drafts = dirtyDrafts(scope)
  if (drafts.length === 0) return true
  endClose = blockLeaves()
  return askEach(drafts).finally(finishClose)
}

function finishClose(): void {
  endClose?.()
  endClose = null
  if (open !== null) show(null)
}

/** Runs `close` after `beforeClosing(scope)` let it; resolves what `close` resolved, or `undefined` when it did not run. */
export function closeAsking<T>(scope: CloseScope, close: () => T | Promise<T>): T | Promise<T | undefined> {
  const go = beforeClosing(scope)
  if (go === true) return close()
  return go.then(ok => (ok ? close() : undefined))
}

/** The tab canvas of view (tab) `viewId` in this window. */
export function tabCanvas(viewId: string): Element | null {
  return [...document.querySelectorAll('[data-testid="tab-canvas"]')].find(el => el.getAttribute('data-view-id') === viewId) ?? null
}

/** The frame of slot `slotId` in this window. */
export function slotFrame(slotId: string): Element | null {
  return [...document.querySelectorAll('[data-slot-id]')].find(el => el.getAttribute('data-slot-id') === slotId) ?? null
}

/** Tests only: give up the close being asked about. */
export function resetDraftQuestionForTest(): void {
  open?.cancel()
  finishClose()
}
