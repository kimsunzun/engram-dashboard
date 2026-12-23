// ADR-0527 decision 4: choosing the row for one key. Walk the area chain deepest first; in each area take its rows for the key
//   candidates latest first; the first row that applies decides — an unbind stops (key not consumed), a registered command whose
//   `when` holds runs (exactly one command), an unknown command or a false `when` is skipped. Nothing applies = the key flows on.
// ADR-0505 decision 1: target arguments come from the chain under the names the commands already take from the LLM; with no slot
//   target, the window's focused slot.

import { getCommand, type Command, type KeyContext } from '../commands/registry'
import { chainTargetArgs, type ChainLink } from './areas'
import type { KeyRow, RowIndex } from './rows'

export interface KeyPress {
  chain: readonly ChainLink[]
  candidates: readonly string[]
  target: Element | null
  repeat: boolean
}

/** The window's focused slot (shell `focused_slot_id` of the active view) — `null` when there is none yet. */
export type FocusedSlot = () => { viewId: string; slotId: string } | null

export type Decision =
  | { kind: 'none' }
  | { kind: 'unbound'; row: KeyRow }
  | { kind: 'run'; row: KeyRow; command: Command; ctx: KeyContext }

function rowsInArea(index: RowIndex, link: ChainLink, candidates: readonly string[]): KeyRow[] {
  const rows = candidates.flatMap(key => index.rowsFor(link.area, key))
  return candidates.length > 1 ? rows.sort((a, b) => b.order - a.order) : rows
}

function targetArgs(press: KeyPress, cmd: Command, focusedSlot: FocusedSlot): Record<string, unknown> {
  const args: Record<string, unknown> = chainTargetArgs(press.chain, cmd.placesContent === true)
  if (args.slotId === undefined) {
    const focused = focusedSlot()
    if (focused !== null) {
      args.viewId = focused.viewId
      args.slotId = focused.slotId
    }
  }
  return args
}

function whenHolds(cmd: Command, ctx: KeyContext): boolean {
  if (!cmd.when) return true
  try {
    return cmd.when(ctx)
  } catch (err) {
    // A throwing gate counts as false (VS Code when-clause semantics) — the key flows on, and the throw is not hidden.
    console.warn(`[keymap] when of '${cmd.id}' threw — row skipped:`, err)
    return false
  }
}

/** The row that decides `press`, with the command and key context to run when it is a run. */
export function resolveKey(press: KeyPress, index: RowIndex, focusedSlot: FocusedSlot): Decision {
  for (const link of press.chain) {
    for (const row of rowsInArea(index, link, press.candidates)) {
      if (row.command === null) return { kind: 'unbound', row }
      const cmd = getCommand(row.command)
      if (cmd === undefined) continue
      // ADR-0528 decision 4 · ADR-0394: a user row never runs a human-only command (the file judge reports it too).
      if (row.user && cmd.humanOnly) continue
      const ctx: KeyContext = {
        key: row.key,
        area: row.area,
        args: { ...targetArgs(press, cmd, focusedSlot), ...row.args },
        target: press.target,
        areaElement: link.element,
        repeat: press.repeat,
      }
      if (!whenHolds(cmd, ctx)) continue
      return { kind: 'run', row, command: cmd, ctx }
    }
  }
  return { kind: 'none' }
}

/**
 * The row a key would land on in `chain`, ignoring `when` (which depends on the moment) — for labels. `null` = unbound or nothing.
 */
export function landingRow(chain: readonly ChainLink[], key: string, index: RowIndex): KeyRow | null {
  for (const link of chain) {
    for (const row of index.rowsFor(link.area, key)) {
      if (row.command === null) return null
      const cmd = getCommand(row.command)
      if (cmd === undefined || (row.user && cmd.humanOnly)) continue
      return row
    }
  }
  return null
}
