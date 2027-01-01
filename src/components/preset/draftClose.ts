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
// ★Plain terminals are asked about first★ (`slot/terminalClose.ts`): "Close the terminal?" [Close] [Cancel], once for all of them, and only when something runs in one
//   the close would end. First, because [Don't save] of a draft cannot be taken back when the person then keeps the terminal. Emptying such a slot or putting
//   something else there ends the terminal too and asks the same ([`replaceAsking`]), but not about a draft.
// ★A question never comes up over a dialog the person did not have when they closed★: the look at the terminals takes up to a second, and a close that would have
//   to ask over a dialog that came up meanwhile does not run.
// The question is drawn by this window's `DraftQuestionHost`.
// ADR-0338 decision 10 · ADR-0525 decision 4 · ADR-0603 decision 3

import { useSyncExternalStore } from 'react'

import { draftFailureText } from '../../api/presetDrafts'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { pathKey, presetName } from '../../lib/libraryPath'
import { blockLeaves } from '../../slots/settings/leaveCheck'
import { busyTerminalsIn, holdsTerminal } from '../slot/terminalClose'
import { topModal } from '../ui/modalStack'
import { viewsIn } from './draftViews'
import type { PresetDraftBinding } from './presetDraftBinding'
import { closeSaveText, draftRefusalText } from './presetWords'

export interface DraftQuestion {
  about: 'draft'
  /** Tells one draft's question from the next. */
  key: number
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

/** The question about plain terminals. */
// ADR-0603
export interface TerminalQuestion {
  about: 'terminals'
  key: number
  /** How many of them have something running in them. */
  count: number
  /** Lets them end; resolves when the next question or the end of the close takes this one's place. Not called again before that. */
  carryOut: () => Promise<void>
  /** Gives the close up, also while the close command is out. */
  cancel: () => void
}

export type CloseQuestion = DraftQuestion | TerminalQuestion

let open: CloseQuestion | null = null
let asked = 0
/** Ends the close that runs: takes its question down and lets other closes and leaves run. `null` = none runs. */
let endClose: (() => void) | null = null
/** Resolves the `carryOut` of a question whose answer went through, once that question is replaced. */
let replaced: (() => void) | null = null
const listeners = new Set<() => void>()

function show(question: CloseQuestion | null): void {
  const same = question?.key === open?.key
  open = question
  if (!same) {
    replaced?.()
    replaced = null
  }
  for (const listener of listeners) listener()
}

/** Until the question whose answer went through is replaced. */
const untilReplaced = (): Promise<void> =>
  new Promise<void>(resolve => {
    replaced = resolve
  })

/** Asks once about `count` busy terminals: `true` = they may end, `false` = the person gave the close up. The question stays drawn as after [`askAbout`]. */
// ADR-0603
function askAboutTerminals(count: number): Promise<boolean> {
  const key = ++asked
  return new Promise(resolve => {
    show({
      about: 'terminals',
      key,
      count,
      carryOut: async () => {
        const gone = untilReplaced()
        resolve(true)
        await gone
      },
      cancel: () => {
        if (open?.key !== key) return
        resolve(false)
        endClose?.()
      },
    })
  })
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
    const ask = (failure: string | null, closing = false) =>
      show({
        about: 'draft',
        key,
        name: presetName(view.path),
        failure,
        closing,
        carryOut: async choice => {
          // The last failure goes as the next try starts.
          if (failure !== null) ask(null)
          const why = await answerLine(view, choice, () => !over)
          if (over) return
          if (why !== null) {
            ask(why)
            return
          }
          ask(null, true)
          const gone = untilReplaced()
          end(true)
          await gone
        },
        cancel: () => {
          if (open?.key !== key) return
          end(false)
          endClose?.()
        },
      })
    ask(null)
  })
}

/** The question shown now, for the host. */
export function useCloseQuestion(): CloseQuestion | null {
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

/** Another close is being asked about, so this one does not run. */
function held(): boolean {
  if (endClose === null) return false
  console.warn('[draftClose] closeAsking: a close is already being asked about — this one does not run')
  return true
}

/** Runs `act` in the same turn when there is nothing to ask, else once every question let it. */
function asking<T>(busyTerminals: number, drafts: PresetDraftBinding[], act: () => T | Promise<T>): T | Promise<T | undefined> {
  if (busyTerminals === 0 && drafts.length === 0) return act()
  const end = startClose()
  return (busyTerminals === 0 ? Promise.resolve(true) : askAboutTerminals(busyTerminals))
    .then(go => go && askEach(drafts))
    .then(go => (go ? act() : undefined))
    .finally(end)
}

/** ★The look at the terminals holds nothing★: it takes up to a second with no dialog up, and another close meanwhile runs by itself. */
function afterLook<T>(scope: CloseScope, drafts: () => PresetDraftBinding[], act: () => T | Promise<T>, library?: number): T | Promise<T | undefined> {
  if (held()) return Promise.resolve(undefined)
  if (!holdsTerminal(scope)) return asking(0, drafts(), act)
  const under = topModal()
  return busyTerminalsIn(scope, library).then(busy => {
    if (held()) return undefined
    const dirty = drafts()
    const top = topModal()
    if ((busy > 0 || dirty.length > 0) && top !== null && top !== under) {
      console.warn('[draftClose] closeAsking: another dialog came up before the question — this close does not run')
      return undefined
    }
    return asking(busy, dirty, act)
  })
}

/**
 * Runs a person's `close` of `scope` — in the same turn when it shows no dirty draft and no plain terminal, else once every question about them let it — and
 * resolves what it resolved; `undefined` when it did not run: given up, or another close is being asked about.
 */
export function closeAsking<T>(scope: CloseScope, close: () => T | Promise<T>): T | Promise<T | undefined> {
  return afterLook(scope, () => dirtyDrafts(scope), close)
}

/**
 * As [`closeAsking`], for a person's `act` that empties the slot in `frame` or puts something else there: only its plain terminal is asked about. `library` =
 * it puts that Library number there, which is shown where it is instead when some slot has it.
 */
// ADR-0603
export function replaceAsking<T>(frame: Element | null, act: () => T | Promise<T>, library?: number): T | Promise<T | undefined> {
  return afterLook(frame, () => [], act, library)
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
