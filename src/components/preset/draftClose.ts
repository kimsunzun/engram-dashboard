// The close questions (ADR-0338 decision 10 · ADR-0525 · ui-rules R7): a person's tab ✕ (or `tab.close`), slot close, or a pop-out's in-app title-bar ✕
//   that closes a view of a dirty draft asks "Save changes to <name>?" [Save] [Don't save] [Cancel] inside that gesture, before the
//   shell command — one question per draft, also when another view still shows it. [Save] asks the shell to save and goes on only when
//   it saved what the view showed (`saved` with `same`) or there was nothing to save; [Don't save] reverts the draft. When either
//   does not go through, the question says why (failure-reporting rule a) and the person answers again. [Cancel] stops the
//   close. Not asked: switching presets, a programmatic close — the bus and LLM callers of the same registry commands (`run`; only
//   `runAsHuman` asks) —, the OS close and quitting (the draft stays, ● at the next look — T-239 (5)).
// ★The question stays up from the answer until the close command has settled★, so nothing else in the window can be pressed meanwhile but
//   the live parts of the title row (move, minimize, maximize, main's hide — ADR-0540); then it goes, whether the command succeeded or
//   not (its rejection is the caller's to report). [Close] during that wait gives it up and frees the window: a save or a close already
//   sent goes on, a discard not sent yet is not (`PresetDraftBinding.revert`), and the close is not sent after it.
// ★One close is asked about at a time in this window★: from its first question to its end, another close of a person — and every in-page
//   leave (`blockLeaves`) — does nothing. A close that asks nothing runs at once and holds nothing: with no dialog there would be no way
//   out of a command that never answers, and quick closes of several tabs would be dropped.
// The question is drawn by this window's `DraftQuestionHost`.
// ADR-0338 decision 10 · ADR-0525 decision 4

import { useSyncExternalStore } from 'react'

import { draftFailureText } from '../../api/presetDrafts'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { pathKey, presetName } from '../../lib/libraryPath'
import { blockLeaves } from '../../slots/settings/leaveCheck'
import { viewsIn } from './draftViews'
import type { PresetDraftBinding } from './presetDraftBinding'
import { closeSaveText, draftRefusalText } from './presetWords'

export interface DraftQuestion {
  /** Tells one draft's question from the next. */
  key: number
  /** Counts the times this draft was asked about: 0, then one more each time an answer did not go through. */
  asks: number
  /** The preset's shown name. */
  name: string
  /** A line under the title, as shown — why the last answer did not go through. */
  failure: string | null
  /** The answer went through and the close command is out. */
  closing: boolean
  /**
   * Saves or reverts the draft; resolves when the question says why that did not go through, or, once it did, when the next question or
   * the end of the close takes this one's place. Not called again before that.
   */
  carryOut: (choice: 'save' | 'discard') => Promise<void>
  /** Gives the close up, also while an answer is carried out or the close command is out. */
  cancel: () => void
}

let open: DraftQuestion | null = null
let asked = 0
/** Ends the close that runs: takes its question down and lets other closes and leaves run. `null` = none runs. */
let endClose: (() => void) | null = null
/** Resolves the `carryOut` of a question whose answer went through, once that question is replaced. */
let replaced: (() => void) | null = null
const listeners = new Set<() => void>()

function show(question: DraftQuestion | null): void {
  const same = question?.key === open?.key
  open = question
  if (!same) {
    replaced?.()
    replaced = null
  }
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
    const ask = (asks: number, failure: string | null, closing = false) =>
      show({
        key,
        asks,
        name: presetName(view.path),
        failure,
        closing,
        carryOut: async choice => {
          // The last failure goes as the next try starts.
          if (failure !== null) ask(asks, null)
          const why = await answerLine(view, choice, () => !over)
          if (over) return
          if (why !== null) {
            ask(asks + 1, why)
            return
          }
          ask(asks, null, true)
          const gone = new Promise<void>(resolve => {
            replaced = resolve
          })
          end(true)
          await gone
        },
        cancel: () => {
          if (open?.key !== key) return
          end(false)
          endClose?.()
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

/** Carries out an answer: `null` = the close goes on, else the line saying why not. `still` = the close was not given up. */
async function answerLine(view: PresetDraftBinding, choice: 'save' | 'discard', still: () => boolean): Promise<string | null> {
  const failed = (why: string) => (choice === 'save' ? t('presetEditor.saveFailed', { why }) : t('presetDrafts.revertFailed', { why }))
  try {
    if (choice === 'discard') {
      const why = await view.revert(still)
      return why === null ? null : failed(why)
    }
    const saved = await view.save()
    return saved.outcome !== undefined ? closeSaveText(saved.outcome) : failed(saved.failure)
  } catch (e) {
    console.error(`[draftClose] ${choice} failed: ${escapeControls(draftFailureText(e))}`)
    return failed(draftRefusalText(e))
  }
}

/** Starts the one close of this window; returns what ends it — nothing once the close was given up. */
function startClose(): () => void {
  const unblock = blockLeaves()
  const end = () => {
    if (endClose !== end) return
    endClose = null
    unblock()
    show(null)
  }
  endClose = end
  return end
}

/**
 * Runs a person's `close` of `scope` — in the same turn when it shows no dirty draft, else once every question about them let it — and
 * resolves what it resolved; `undefined` when it did not run: given up, or another close is being asked about.
 */
export function closeAsking<T>(scope: CloseScope, close: () => T | Promise<T>): T | Promise<T | undefined> {
  if (endClose !== null) {
    console.warn('[draftClose] closeAsking: a close is already being asked about — this one does not run')
    return Promise.resolve(undefined)
  }
  const drafts = dirtyDrafts(scope)
  if (drafts.length === 0) return close()
  const end = startClose()
  return askEach(drafts)
    .then(go => (go ? close() : undefined))
    .finally(end)
}

/** Gives up the close being asked about, if any — the host's teardown: with no dialog drawn nothing could answer or end it. */
export function giveUpClose(): void {
  open?.cancel()
}

/** The tab canvas of view (tab) `viewId` in this window. */
export function tabCanvas(viewId: string): Element | null {
  return [...document.querySelectorAll('[data-testid="tab-canvas"]')].find(el => el.getAttribute('data-view-id') === viewId) ?? null
}

/** The frame of slot `slotId` in this window. */
export function slotFrame(slotId: string): Element | null {
  return [...document.querySelectorAll('[data-slot-id]')].find(el => el.getAttribute('data-slot-id') === slotId) ?? null
}
