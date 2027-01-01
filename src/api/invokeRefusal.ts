import { BusCommandError } from './agentClient'

/**
 * What the shell invoke `name` rejected with, as an error: a refusal of the command (`{code, message, args?}`) as a `BusCommandError`; anything else — it
 * never reached the command — as an `Error` naming it.
 */
export function invokeRefusal(name: string, e: unknown): Error {
  if (e !== null && typeof e === 'object' && 'code' in e) return new BusCommandError(e as Record<string, unknown>)
  return e instanceof Error ? e : new Error(`${name}: ${String(e)}`)
}
