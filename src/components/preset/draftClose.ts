// The close questions (ADR-0338 decision 10 · ADR-0525 · ui-rules R7): a person's tab ✕, slot close, or a pop-out's in-app title-bar ✕
//   that closes a view of a dirty draft asks "Save changes to <name>?" [Save] [Don't save] [Cancel] inside that gesture, before the
//   shell command — one question per draft, also when another view still shows it. [Save] asks the shell to save and goes on only when
//   it saved and nothing changed meanwhile (`saved` with `same`); otherwise the view stays and shows why (failure-reporting rule a).
//   [Don't save] reverts the draft. [Cancel] stops the close. Not asked: switching presets, bus · LLM · registry closes, the OS close
//   and quitting (the draft stays, ● at the next look — T-217 (5)).
// The question is drawn by this window's `DraftQuestionHost`; one at a time — a new ask while one is open cancels it.
// ADR-0338 decision 10 · ADR-0525 decision 4

import { useSyncExternalStore } from 'react'

import { pathKey, presetName } from '../../lib/libraryPath'
import { viewsIn } from './draftViews'
import type { PresetDraftBinding } from './presetDraftBinding'

/** How the person answered: [Save] · [Don't save] · [Cancel] (Esc and the backdrop included). */
export type CloseAnswer = 'save' | 'discard' | 'cancel'

export interface DraftQuestion {
  key: number
  /** The preset's shown name. */
  name: string
  /** A line under the title — why the last answer did not go through. */
  failure: string | null
  answer: (answer: CloseAnswer) => void
}

let open: DraftQuestion | null = null
let asked = 0
const listeners = new Set<() => void>()

function show(question: DraftQuestion | null): void {
  open = question
  for (const listener of listeners) listener()
}

/** Shows the question for the preset `path` and resolves the answer; a question still open is answered [Cancel]. */
export function askDraftQuestion(path: string, failure: string | null = null): Promise<CloseAnswer> {
  open?.answer('cancel')
  return new Promise(resolve => {
    const key = ++asked
    show({
      key,
      name: presetName(path),
      failure,
      answer: choice => {
        if (open?.key === key) show(null)
        resolve(choice)
      },
    })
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

/** Asks for each draft in turn; `false` = stop the close (cancelled, or a save that did not go through — said in its view). */
async function askEach(drafts: PresetDraftBinding[]): Promise<boolean> {
  for (const view of drafts) {
    const answer = await askDraftQuestion(view.path)
    if (answer === 'cancel') return false
    if (answer === 'save') {
      const outcome = await view.save()
      // ADR-0338 decision 7: only a save that wrote what is shown now closes the view.
      if (outcome?.outcome !== 'saved' || !outcome.same) return false
    } else if (!(await view.revert())) return false
  }
  return true
}

/**
 * Before a person closes `scope`: `true` at once when it shows no dirty draft — so the close runs in the same turn — else a promise
 * of whether to go on.
 */
export function beforeClosing(scope: CloseScope): true | Promise<boolean> {
  const drafts = dirtyDrafts(scope)
  return drafts.length === 0 ? true : askEach(drafts)
}

/** Runs `close` after `beforeClosing(scope)` let it; resolves what `close` resolved, or `undefined` when the person stopped it. */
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

/** Tests only: drop the open question. */
export function resetDraftQuestionForTest(): void {
  show(null)
}
