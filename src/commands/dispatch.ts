// ADR-0055 ★Separation of the execution paths★:
//   - fireAndForget(id, args)  ← human UI clicks (FIX-4): the result does not matter; a failure is a warn and a band in this window
//     (failure-reporting rule a). A click whose work is no single command run reports with reportClickFailure.
//   - runFromKey(id, args, key) ← the keymap: a failure is a warn and a band naming the key.
//   - runAutomatic(id, args)   ← the screen itself, nobody acted: a failure is only a warn (rule c).
//   - run(id, args)            ← cdp/__engramCmd/await call sites: expose the return · throw as is (await · error observation).
//   A lost answer is no failure (settings-ui rule 6): the band says the command may still finish (`bandMessage`).
//   Click/key consumers must reuse these helpers (do not reimplement the safety net — this file is the copy template).

import { reportKeyFailure } from '../keymap/keyFailures'
import { keyLabel } from '../keymap/labels'
import { loggable } from '../lib/launchFeedback'
import { isNoAnswer } from '../lib/refusalCode'
import { getCommand, runAsHuman } from './registry'
import type { CommandArgs, KeyContext } from './registry'

/**
 * Runs `id` on the human path and hands a failure to `failed` (`how` = the log line's mark of an async one); nothing propagates.
 * - Synchronous throw: caught, so the listener does not die.
 * - Asynchronous reject: taken with Promise.resolve(result).catch — it does not narrow with instanceof Promise, so
 *   it also covers thenable/cross-realm Promises (FIX-3). run() itself is not touched, so await call sites lose nothing.
 */
function runGuarded(id: string, args: CommandArgs | undefined, failed: (err: unknown, how: string) => void): void {
  try {
    // ★It is `runAsHuman`, not `registry.run`★: the callers of this path are human clicks and what the screen itself starts for the person (keys: [`runFromKey`]), so they
    //   do not pass the `humanOnly` gate (the doc of that field is canonical). Reverting this to `run` would block the path by which a human
    //   creates codex from the tree menu — the gate was aimed only at the LLM path.
    Promise.resolve(runAsHuman(id, args)).catch((err) => failed(err, ' (async)'))
  } catch (err) {
    failed(err, '')
  }
}

function warnFailure(id: string, err: unknown, how: string): void {
  // ADR-0348: a launch refusal is logged without the rows it carries (`loggable`).
  console.warn(`[commands] '${id}' ${outcomeWord(err)}${how}:`, loggable(err))
}

function outcomeWord(err: unknown): string {
  return isNoAnswer(err) ? 'no answer' : 'failed'
}

/**
 * For a person's click that does not await the result: a failure is a warn line and a band naming the command, one band per command —
 * only the warn line for a command that shows its failures itself (`showsFailures`).
 */
export function fireAndForget(id: string, args?: CommandArgs): void {
  runGuarded(id, args, (err, how) => (getCommand(id)?.showsFailures ? warnFailure : reportClickFailure)(id, err, how))
}

/**
 * The failure of a click whose work the caller runs itself, shown as [`fireAndForget`]'s is — `id` = the command that work belongs to.
 * Not for a caller that shows the failure in its own place. `shown` = the band's words where the caller has plainer ones than `err`'s
 * text; the log line keeps `err`.
 */
export function reportClickFailure(id: string, err: unknown, how = '', shown = bandMessage(err)): void {
  warnFailure(id, err, how)
  reportKeyFailure({ key: null, commandId: id, message: shown })
}

/**
 * What a click's command left undone although it went through, on the same band: `item` = what it was done to, `left` = the caller's
 * words for the rest. Not worded as a failure.
 */
export function reportClickLeft(id: string, item: string, left: string): void {
  console.warn(`[commands] '${id}' done, not all:`, left)
  reportKeyFailure({ key: null, commandId: id, message: left, done: item })
}

/** For a run the screen starts itself, with nobody waiting on it: as [`fireAndForget`], but a failure is only a warn line (rule c). */
export function runAutomatic(id: string, args?: CommandArgs): void {
  runGuarded(id, args, (err, how) => warnFailure(id, err, how))
}

/** `KeyFailure.message` of `err`: its text, or `null` when the answer was lost. */
function bandMessage(err: unknown): string | null {
  if (isNoAnswer(err)) return null
  return err instanceof Error ? err.message : String(err)
}

/** `quietKeyFailures` of `id` matches `err` — a predicate that throws counts as no match, so the failure is still shown. */
function expectedFailure(id: string, err: unknown): boolean {
  const quiet = getCommand(id)?.quietKeyFailures
  if (!quiet) return false
  try {
    return quiet(err)
  } catch (predicateErr) {
    console.warn(`[commands] quietKeyFailures of '${id}' threw:`, predicateErr)
    return false
  }
}

/**
 * The keymap's run: as [`fireAndForget`] (human path, nothing propagates), with the key context handed to the run, and a failure —
 * sync throw or async reject — shown as a band naming the key, the command title and the error (a lost answer: that it may still finish), one band per key and command,
 * unless the command declares that failure expected (`quietKeyFailures`, ADR-0237) or shows its failures itself (`showsFailures`), which
 * keeps only the warn line.
 */
export function runFromKey(id: string, args: CommandArgs, key: KeyContext): void {
  const fail = (err: unknown): void => {
    console.warn(`[commands] '${id}' ${outcomeWord(err)} (key ${key.key}):`, loggable(err))
    if (getCommand(id)?.showsFailures || expectedFailure(id, err)) return
    reportKeyFailure({ key: keyLabel(key.key), commandId: id, message: bandMessage(err) })
  }
  try {
    Promise.resolve(runAsHuman(id, args, key)).catch(fail)
  } catch (err) {
    fail(err)
  }
}
