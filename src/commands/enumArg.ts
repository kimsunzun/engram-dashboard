// The one place that folds an enum word from the command argument bag to its **declared spelling**. ★Only letter case is folded — the valid set is not widened★: the value going out is always the spelling in `declared`; an unknown word still falls to `undefined` and each call site does its own rejection (wording · condition) — except the render mode, whose check the create commands share (`optionalModeArg`).

import type { AgentOutputFormat } from '../api/types'
import { badArgument } from './args'

/**
 * Returns the item of `declared` equal to `raw` ignoring case; `undefined` if not found or not a string.
 * ★The return is always an element of `declared`, not the caller's string★ — the wire value to the backend must be byte-identical to the declared spelling.
 * ★Exact match is checked first★ — even if two spellings differing only in case enter `declared`, a caller writing it exactly gets what they wrote.
 * Folding uses `toLowerCase` (locale-independent) — `toLocaleLowerCase` folds `I` to `ı` in the Turkish locale, so the same word would be decided differently per machine.
 */
export function matchDeclaredSpelling<T extends string>(
  raw: unknown,
  declared: readonly T[],
): T | undefined {
  if (typeof raw !== 'string') return undefined
  if (declared.includes(raw as T)) return raw as T
  const folded = raw.toLowerCase()
  return declared.find(d => d.toLowerCase() === folded)
}

/**
 * The words a render-mode argument takes and the mode each names (ADR-0044 · ADR-0078): the declared spellings, and `Chat`, the word
 * `harness.list` lists for `StreamJson` — the wire and the stored launch keep that one name (ADR-0194). The same words as the bus
 * declarations (`AgentModeWord` in the agent crate's `commands.rs`, `SpawnOutputFormat` in the shell's `bus/mod.rs`).
 */
const AGENT_MODE_WORDS = { Terminal: 'Terminal', StreamJson: 'StreamJson', Chat: 'StreamJson' } as const satisfies Record<string, AgentOutputFormat>
const MODE_WORDS = Object.keys(AGENT_MODE_WORDS) as readonly (keyof typeof AGENT_MODE_WORDS)[]

/**
 * A render-mode argument of a create command (`agent.spawn` · `agent.spawnInto` · `agentlist.createAgent`): absent (`undefined` · `null`) =
 * `undefined` — the caller decides what that means; a mode word in any letter case = the declared spelling of its mode; anything else throws before
 * anything is sent, as `<prefix> invalid <name>: …` — `prefix` = the command's own error prefix (`agent.spawn:` · `[agent.spawnInto]`), `name` =
 * its argument.
 */
export function optionalModeArg(prefix: string, name: string, raw: unknown): AgentOutputFormat | undefined {
  if (raw === undefined || raw === null) return undefined
  const matched = matchDeclaredSpelling(raw, MODE_WORDS)
  if (matched) return AGENT_MODE_WORDS[matched]
  throw badArgument(`${prefix} invalid ${name}: ${String(raw)} (valid: 'Terminal' | 'StreamJson' | 'Chat')`)
}
