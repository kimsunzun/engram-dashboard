// The one way a control waits for the daemon (`docs/conventions/settings-ui-conventions.md` rule 6 — app-wide): `useDaemonWait()` holds
//   one lock group's wait — every control that must not act while one of them waits shares the group's hook, nothing else is held — and
//   `WaitButton` is a button built on it. `run` while the group waits returns `{ busy }` and calls nothing.
// ★The piece has no deadline of its own★: each RPC carries its client deadline (`PEER_COMMAND_DEADLINE_MS`, `agentClient.peerCommand`),
//   so an action of several RPCs gives each its full wait while the group stays locked across all of them. An action whose RPCs carry no
//   deadline waits as long as they do.
// ★No answer is not a failure★: an outcome-unknown rejection (`OutcomeUnknownError` — a deadline, a connection lost after the send, the
//   shell's sent-without-reply or reply timeout, a reply with no outcome) or the daemon's `TIMEOUT` / `OUTCOME_UNKNOWN` ends the action as `noAnswer` (the
//   command may have been applied); any other rejection is `failed`, carried as a neutral [`Refusal`]. The controls are on again either way.
// ADR-0607 decisions 4 · 5: ★a run that did not land is said here★, in one of two sentences ([`FAILURE_WORDS`]) in the window's shared popup
//   (`noticeQueue.ts`) — a control needs no handling and no words of its own. A caller that says it itself names who does ([`SaidBy`]); a leave of the
//   settings that waits for the run says it in its own dialog ([`WaitScope`]). ★Every run is a person's press★: a command of an LLM never comes here.
// ADR-0519: ★a refusal is logged once, here★ — when it comes, by every run (`[<tag>] refused: …`, the tag the rejection carries); the
//   unmount log adds only what was not logged (a late success or no answer).
// ★After unmount★ the label timer clears and the run leaves its `WaitScope`; one that did not land is still said in the popup — a dialog closed while it
//   waited says nothing any more. Success and no answer are logged then too. `WaitButton` never hands an outcome to `onOutcome` once it has unmounted.
//   With [`DaemonWaitOptions.shownWhile`] the run of a control that can go before its panel (a list row the push removes) stays in the scope.

import { createContext, useCallback, useContext, useEffect, useId, useRef, useState, type ReactNode } from 'react'

import { BusCommandError } from '../../api/agentClient'
import type { PlainKey } from '../../i18n'
import { isNoAnswer } from '../../lib/refusalCode'
import { Button, type ButtonProps } from './Button'
import { raiseNotice } from './noticeQueue'
import { Spinner } from './Spinner'

/** How long a run waits before its button shows the caller's "<Verb>ing…" label with a spinner — under it nothing changes but the lock. */
export const SHOW_AFTER_MS = 1000

/**
 * A refused command, kept as data for its reader to word at render (ADR-0373). `code` / `args` = the daemon's refusal
 * (`BusCommandError`), absent for any other rejection; `detail` = its text without the `CODE: ` prefix; `tag` = the word the caller
 * tagged the rejection with at the command call (a `tag` property on it), which the reader knows and this piece does not.
 */
// ADR-0519
export type Refusal = { code?: string; args?: Record<string, unknown>; detail: string; tag?: string }

/** What a failed run carries: the refusal, for the caller to word. */
export type WaitFailure = { kind: 'failed'; refusal: Refusal }

/** How `run` ended. `busy` = the group was already waiting, so nothing was called. */
export type WaitResult<T> = { ok: T } | { failed: WaitFailure } | { noAnswer: true } | { busy: true }

/** How an admitted run ended. */
export type WaitOutcome = 'ok' | 'failed' | 'noAnswer'

/** How a run ended that did not land. */
export type Unlanded = Exclude<WaitOutcome, 'ok'>

/** The app's two sentences for a run that did not land. */
// ADR-0607 decision 4
export const FAILURE_WORDS = { failed: 'ui.commandFailed', noAnswer: 'ui.commandNoAnswer' } as const satisfies Record<Unlanded, PlainKey>

/** Says in the window's popup that what a person did failed or got no answer. */
export function raiseFailure(outcome: Unlanded): void {
  raiseNotice('error', FAILURE_WORDS[outcome])
}

function messageOf(e: unknown): string {
  return e instanceof Error ? e.message : String(e)
}

/** The [`Refusal`] a rejection carries. */
export function refusalOf(e: unknown): Refusal {
  const tag = typeof e === 'object' && e !== null && typeof (e as { tag?: unknown }).tag === 'string' ? (e as { tag: string }).tag : undefined
  const refusal: Refusal = { detail: messageOf(e) }
  if (e instanceof BusCommandError) {
    const prefix = `${e.code}: `
    refusal.code = e.code
    if (e.args !== null) refusal.args = e.args
    if (e.message.startsWith(prefix)) refusal.detail = e.message.slice(prefix.length)
  }
  if (tag !== undefined) refusal.tag = tag
  return refusal
}

/**
 * Calls a command and tags its rejection with `tag`, which [`refusalOf`] reads and the refusal's log line starts with. The rejection is
 * rethrown as the same object — its class and fields kept, so the `instanceof` and `code` checks still work; one that is not an object
 * becomes an `Error` with its text.
 */
// ADR-0519
export async function tagged<T>(tag: string, call: () => T): Promise<Awaited<T>> {
  try {
    return await call()
  } catch (e) {
    throw Object.assign(typeof e === 'object' && e !== null ? e : new Error(String(e)), { tag })
  }
}

/** The one console line of a refusal (module head). The text is outside text, so it is quoted. */
function logRefusal(refusal: Refusal): void {
  const text = refusal.code === undefined ? refusal.detail : `${refusal.code}: ${refusal.detail}`
  console.warn(`[${refusal.tag ?? 'daemonWait'}] refused:`, JSON.stringify(text))
}

/**
 * The runs open under one panel, across all its lock groups — what a leave waits for. A run joins in the `run()` call that admits it, before
 * its action's first await, and leaves at its outcome, or when the component holding its hook unmounts (a dialog closed while it waits).
 */
export class WaitScope {
  private readonly runs = new Set<Promise<WaitOutcome>>()

  /**
   * `takes` = called with a run that did not land and that nobody said at its control; `true` = a leave is being asked that waits for it and says it from
   * then on, so the popup does not.
   */
  constructor(readonly takes: (run: Promise<WaitOutcome>, came: Unlanded) => boolean = () => false) {}

  /** The outcomes of the runs open now, in admission order — a snapshot; a run admitted later is not in it. */
  inFlight(): Promise<WaitOutcome>[] {
    return [...this.runs]
  }

  /** For `useDaemonWait` only. */
  join(run: Promise<WaitOutcome>): void {
    this.runs.add(run)
  }

  /** For `useDaemonWait` only. */
  leave(run: Promise<WaitOutcome>): void {
    this.runs.delete(run)
  }
}

const WaitScopeContext = createContext<WaitScope | null>(null)

/** Puts the waits below it into `scope`. A hook in the component that renders this provider is not below it. */
export function WaitScopeProvider({ scope, children }: { scope: WaitScope; children: ReactNode }) {
  return <WaitScopeContext.Provider value={scope}>{children}</WaitScopeContext.Provider>
}

/** One lock group's wait. */
export interface DaemonWait {
  /**
   * Runs `action` unless the group already waits (`{ busy }`, `action` not called). `tag` names the control that started it, so only that
   * control shows its waiting label ([`WaitLabel`]).
   */
  run<T>(action: () => Promise<T>, tag?: string): Promise<WaitResult<T>>
  /** From the admitting call to the outcome — the group's controls are off. */
  waiting: boolean
  /** Once the run has waited [`SHOW_AFTER_MS`] without an outcome. */
  showing: boolean
  /** The `tag` of the run waiting now, `null` when none or untagged. */
  tag: string | null
}

type OpenRun = { timer: ReturnType<typeof setTimeout>; outcome: Promise<WaitOutcome>; scope: WaitScope | null }

/**
 * Per settled result: its cause, and whether the hook already accounted for it (its component was gone at the outcome: logged, or its panel still there
 * by [`DaemonWaitOptions.shownWhile`]) — so `WaitButton` logs an outcome it cannot deliver exactly when the hook did not, in
 * either unmount order, with the same cause.
 */
const settled = new WeakMap<object, { cause: unknown; logged: boolean }>()

/** A late outcome's line — not a refusal, which `run` logged when it came. */
function logLate(where: string, result: WaitResult<unknown>, error?: unknown): void {
  if ('ok' in result) console.info(`[daemonWait] done after its ${where} unmounted`)
  else if ('noAnswer' in result) {
    console.warn(`[daemonWait] outcome after its ${where} unmounted:`, 'noAnswer', JSON.stringify(error === undefined ? '' : messageOf(error)))
  }
}

/**
 * Who says that a run did not land, instead of the popup — with the reason in a comment where it is given.
 * `here` = the control or its dialog, while it is there. `state` = a lasting state on the screen, whether the control is there or not. A function = the
 * caller for this failure: `refusal` is absent after no answer, `there` = the control is mounted.
 */
// ADR-0607 decision 6
export type SaidBy = 'here' | 'state' | ((failure: { refusal?: Refusal; there: boolean }) => boolean)

export interface DaemonWaitOptions {
  /** Absent = the popup says it. */
  saidBy?: SaidBy
  /**
   * The panel this control stands in is there. While it is, a run outlives this control's unmount: it stays in its `WaitScope` until its outcome and is
   * not logged as late. Without it (the default — a dialog closed during its wait) the run leaves the scope at unmount.
   */
  shownWhile?: () => boolean
  /** The runs send no value of the panel they stand in (a new try to connect), so a leave does not wait for them: they join no [`WaitScope`]. */
  holdsNoLeave?: boolean
}

export function useDaemonWait(options: DaemonWaitOptions = {}): DaemonWait {
  const panelScope = useContext(WaitScopeContext)
  const scope = options.holdsNoLeave ? null : panelScope
  const shownWhile = useRef(options.shownWhile)
  shownWhile.current = options.shownWhile
  const saidBy = useRef(options.saidBy)
  saidBy.current = options.saidBy
  const [shown, setShown] = useState<{ tag: string | null; showing: boolean } | null>(null)
  // The admission check reads this ref, not state, so a second press before the re-render is refused too.
  const open = useRef<OpenRun | null>(null)
  const mounted = useRef(false)

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      const r = open.current
      if (r !== null) {
        clearTimeout(r.timer)
        if (!(shownWhile.current?.() ?? false)) r.scope?.leave(r.outcome)
      }
    }
  }, [])

  const run = useCallback(
    async <T,>(action: () => Promise<T>, tag?: string): Promise<WaitResult<T>> => {
      if (open.current !== null) return { busy: true }
      let settle: (o: WaitOutcome) => void = () => {}
      const outcome = new Promise<WaitOutcome>(r => {
        settle = r
      })
      const me: OpenRun = {
        timer: setTimeout(() => {
          if (open.current === me) setShown(s => (s === null ? s : { ...s, showing: true }))
        }, SHOW_AFTER_MS),
        outcome,
        scope,
      }
      open.current = me
      scope?.join(outcome)
      setShown({ tag: tag ?? null, showing: false })
      let result: Exclude<WaitResult<T>, { busy: true }>
      let error: unknown
      try {
        result = { ok: await action() }
      } catch (e) {
        error = e
        if (isNoAnswer(e)) result = { noAnswer: true }
        else {
          const refusal = refusalOf(e)
          logRefusal(refusal)
          result = { failed: { kind: 'failed', refusal } }
        }
      }
      clearTimeout(me.timer)
      open.current = null
      me.scope?.leave(outcome)
      const came: WaitOutcome = 'ok' in result ? 'ok' : 'noAnswer' in result ? 'noAnswer' : 'failed'
      if (came !== 'ok') {
        const by = saidBy.current
        const there = mounted.current
        const said = typeof by === 'function' ? by({ there, ...('failed' in result && { refusal: result.failed.refusal }) }) : by === 'state' || (by === 'here' && there)
        if (!said && !me.scope?.takes(outcome, came)) raiseFailure(came)
      }
      settle(came)
      const shownAbove = !mounted.current && (shownWhile.current?.() ?? false)
      settled.set(result, { cause: error, logged: !mounted.current })
      if (mounted.current) setShown(null)
      else if (!shownAbove) logLate('control', result, error)
      return result
    },
    [scope],
  )

  return { run, waiting: shown !== null, showing: shown?.showing ?? false, tag: shown?.tag ?? null }
}

/**
 * A waiting control's label: `label`, or `busyLabel` with a spinner once the run this control started (`tag`; any run of the group when
 * `tag` is absent) shows.
 */
export function WaitLabel({ wait, tag, label, busyLabel }: { wait: DaemonWait; tag?: string; label: ReactNode; busyLabel: ReactNode }) {
  if (!wait.showing || (tag !== undefined && wait.tag !== tag)) return <>{label}</>
  return (
    <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
      <Spinner />
      {busyLabel}
    </span>
  )
}

/**
 * A [`Button`] whose action waits for the daemon: off (`aria-disabled`, so it keeps the focus) while its group waits or `off` is set, and
 * labelled `busyLabel` with a spinner once its own run shows. `onOutcome` gets what the run came to — `{ busy }` never, since a press
 * while the group waits sends nothing.
 */
export function WaitButton<T>({
  wait,
  action,
  onOutcome,
  label,
  busyLabel,
  off,
  ...button
}: Omit<ButtonProps, 'busy' | 'disabled' | 'onClick' | 'children'> & {
  wait: DaemonWait
  action: () => Promise<T>
  onOutcome?: (result: WaitResult<T>) => void
  label: ReactNode
  busyLabel: ReactNode
  off?: boolean
}) {
  const tag = useId()
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const mine = wait.waiting && wait.tag === tag
  const busy = mine && wait.showing
  return (
    <Button
      {...button}
      disabled={wait.waiting || off}
      busy={busy}
      aria-busy={mine || undefined}
      onClick={() => {
        void wait.run(action, tag).then(result => {
          if ('busy' in result) return
          if (mounted.current) {
            onOutcome?.(result)
          } else {
            const s = settled.get(result)
            if (!s?.logged) logLate('button', result, s?.cause)
          }
        })
      }}
    >
      {busy ? busyLabel : label}
    </Button>
  )
}
