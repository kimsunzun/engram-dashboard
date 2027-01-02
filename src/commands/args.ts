// Checks the page commands share on their argument bag. `cmd` = the command id every message starts with.
// ★`null` for an optional argument = not given★, in every command, also where the check is the command's own: an LLM writes `null` for what it leaves
//   out. ★Except where `null` already says something else★: a caller copies it from an answer, and "not given" would then do another thing without a word.
//   There it is refused, with what to give instead — `command` of `keybindings.list` and `keybindings.reset` (unbound), `address` of `phoneLink.setPc`
//   (none), `port` and `lan_name` of `peers.setNetwork` (the default) — or taken as what it says (`name` of `agent.rename`, `address` of
//   `peers.setAddress`). `entry` of `peers.remove` is refused too: without it the call removes more.

import { CommandFailure, type CommandArgs } from './registry'

/** The failure of a command called with an argument it does not take. ★Never a plain `Error`★: on the bus that reads `INTERNAL`, a fault of ours. */
export function badArgument(message: string): CommandFailure {
  return new CommandFailure('INVALID_ARGUMENT', message)
}

/** Names of the coordinates [`requireCoords`] throws without — declared as `requires` by its window-only users. */
export const SLOT_COORDS = ['viewId', 'slotId'] as const

/** A string that is not empty. */
export function requireText(args: CommandArgs | undefined, key: string, cmd: string): string {
  const v = args?.[key]
  if (typeof v !== 'string' || v.length === 0) throw badArgument(`[${cmd}] ${key} required`)
  return v
}

/**
 * The slot a command acts on, in the shell's coordinates. ★The ids come back as the layout spells them★: the shell takes other spellings of a UUID too,
 * but the page compares ids as text. One that is no UUID is refused here: the shell refuses it with a text that carries no code.
 */
export function requireCoords(args: CommandArgs | undefined, cmd: string): { viewId: string; slotId: string } {
  const given = { viewId: requireText(args, 'viewId', cmd), slotId: requireText(args, 'slotId', cmd) }
  const id = (key: keyof typeof given) => {
    const uuid = canonicalUuid(given[key])
    if (uuid === null) throw badArgument(`[${cmd}] ${key} must be a UUID (got: ${quoteArg(given[key])})`)
    return uuid
  }
  return { viewId: id('viewId'), slotId: id('slotId') }
}

export function optionalText(args: CommandArgs | undefined, key: string, cmd: string): string | undefined {
  const v = args?.[key] ?? undefined
  if (v !== undefined && typeof v !== 'string') throw badArgument(`[${cmd}] ${key} must be a string`)
  return v
}

export function optionalFlag(args: CommandArgs | undefined, key: string, cmd: string): boolean | undefined {
  const v = args?.[key] ?? undefined
  if (v !== undefined && typeof v !== 'boolean') throw badArgument(`[${cmd}] ${key} must be a boolean`)
  return v
}

/** For an argument whose `null` says something in an answer (file head); `instead` = what it says there and what to give. */
export function refuseNull(args: CommandArgs | undefined, key: string, cmd: string, instead: string): void {
  if (args?.[key] === null) throw badArgument(`[${cmd}] ${key} cannot be null: ${instead}`)
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

/** Agent, tab and slot ids are UUIDs. */
export function isUuid(v: unknown): v is string {
  return typeof v === 'string' && UUID.test(v)
}

/** The UUID `text` spells in any form the bus's commands take (`uuid_arg` in `src-tauri/src/bus/args.rs`), in lower case with hyphens; `null` = none. */
export function canonicalUuid(text: string): string | null {
  const bare = text.trim().replace(/^\{(.{36})\}$|^urn:uuid:(?=.{36}$)/, '$1')
  const uuid = bare.replace(/^([0-9a-f]{8})([0-9a-f]{4})([0-9a-f]{4})([0-9a-f]{4})([0-9a-f]{12})$/i, '$1-$2-$3-$4-$5')
  return isUuid(uuid) ? uuid.toLowerCase() : null
}

/** An id a caller gave, as the page spells it where it compares ids as text; what is no UUID stays as it is. */
export function pageId(id: string): string {
  return canonicalUuid(id) ?? id
}

/** A value as a message quotes it. */
// JSON.stringify throws on BigInt and cyclic objects — then that TypeError would go out instead of the error prefixed with `[<cmd>]`.
export function quoteArg(v: unknown): string {
  try {
    return JSON.stringify(v) ?? String(v)
  } catch {
    return typeof v === 'bigint' ? `${String(v)}n` : typeof v
  }
}
