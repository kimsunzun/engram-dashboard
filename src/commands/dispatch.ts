// ADR-0055 ★Separation of the execution paths★:
//   - fireAndForget(id, args)  ← human UI clicks (FIX-4): the result does not matter, a failure is only a warn. Swallowed.
//   - runFromKey(id, args, key) ← the keymap: a failure is a warn and a band in this window (failure-reporting rule a).
//   - run(id, args)            ← cdp/__engramCmd/await call sites: expose the return · throw as is (await · error observation).
//   Click/key consumers must reuse these helpers (do not reimplement the safety net — this file is the copy template).

import { reportKeyFailure } from '../keymap/keyFailures'
import { keyLabel } from '../keymap/labels'
import { loggable } from '../lib/launchFeedback'
import { getCommand, runAsHuman } from './registry'
import type { CommandArgs, KeyContext } from './registry'

/**
 * For consumers that do not await the result, such as clicks.
 * - Synchronous throw: catch with try/catch and warn (so the listener does not die).
 * - Asynchronous reject: swallow with Promise.resolve(result).catch — it does not narrow with instanceof Promise, so
 *   it also covers thenable/cross-realm Promises (FIX-3). run() itself is not touched, so await call sites lose nothing.
 */
export function fireAndForget(id: string, args?: CommandArgs): void {
  try {
    // ★It is `runAsHuman`, not `registry.run`★: the callers of this path are human clicks (keys: [`runFromKey`]), so they
    //   do not pass the `humanOnly` gate (the doc of that field is canonical). Reverting this to `run` would block the path by which a human
    //   creates codex from the tree menu — the gate was aimed only at the LLM path.
    const result = runAsHuman(id, args)
    // ADR-0348: a launch refusal is logged without the rows it carries (`loggable`).
    Promise.resolve(result).catch((err) => console.warn(`[commands] '${id}' failed (async):`, loggable(err)))
  } catch (err) {
    console.warn(`[commands] '${id}' failed:`, loggable(err))
  }
}

function errorText(err: unknown): string {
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
 * sync throw or async reject — shown as a band naming the key, the command title and the error, one band per key and command,
 * unless the command declares that failure expected (`quietKeyFailures`, ADR-0237), which keeps only the warn line.
 */
export function runFromKey(id: string, args: CommandArgs, key: KeyContext): void {
  const fail = (err: unknown): void => {
    console.warn(`[commands] '${id}' failed (key ${key.key}):`, loggable(err))
    if (expectedFailure(id, err)) return
    reportKeyFailure({ key: keyLabel(key.key), commandId: id, message: errorText(err) })
  }
  try {
    Promise.resolve(runAsHuman(id, args, key)).catch(fail)
  } catch (err) {
    fail(err)
  }
}
