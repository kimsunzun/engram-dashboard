// The reason code of a refusal: a daemon refusal carries it in `args.code` (`BusCommandError`), a shell local-OS refusal is
//   `{code, args}` itself (`LocalOsRefusal`). And whether a rejection is no refusal at all but a lost answer (`isNoAnswer`).

import { BusCommandError, OutcomeUnknownError } from '../api/agentClient'

/** The daemon's answers that leave the outcome unknown (`engram-dashboard-command` `ErrorCode`). */
const NO_ANSWER_CODES: ReadonlySet<string> = new Set(['TIMEOUT', 'OUTCOME_UNKNOWN'])

/**
 * Whether `e`, a sent command's rejection, leaves its outcome unknown — a deadline, a connection lost after the send, the daemon's own
 * "no outcome": the command may have been applied, so it must not be worded as failed.
 */
export function isNoAnswer(e: unknown): boolean {
  return e instanceof OutcomeUnknownError || (e instanceof BusCommandError && NO_ANSWER_CODES.has(e.code))
}

/** The refusal's reason code; `null` = no code (a transport failure). */
export function reasonCode(e: unknown): string | null {
  if (e instanceof BusCommandError) {
    const code = e.args?.code
    return typeof code === 'string' ? code : e.code
  }
  if (e !== null && typeof e === 'object' && 'code' in e && typeof e.code === 'string') return e.code
  return null
}
