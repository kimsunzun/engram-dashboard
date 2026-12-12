// A graph node's right-click "Go to location" (PRD OD6 · SD17, main's default Q8): a library node goes to its place in the library
//   (`libraryView.reveal {path}` with no number = the library area touched last, else one opens — the shell's find-and-focus); an
//   agent node follows the agent-link rule (`showAgentLink`, `src/commands/agentLinks.ts`). A Missing or Unknown node, a folder entry
//   and any other node that is no library path have no location: no item.
// Both are commands the LLM sends too, so the menu is one more caller of them — nothing here is reachable only by a click.

import type { GraphNodeRow } from '../../api/busTypes'
import { runLibraryScreenCommand, type LibraryScreenCommands } from '../../api/libraryScreenCommand'

export type NodeLocation = { kind: 'library'; path: string } | { kind: 'agent'; agentId: string }

const AGENT_PREFIX = 'agent:'

/** Where "Go to location" takes `row`; `null` = the node has no item. */
export function nodeLocation(row: GraphNodeRow): NodeLocation | null {
  if (row.kind === 'Missing' || row.kind === 'Unknown') return null
  if (row.kind === 'Agent') {
    const id = row.id.startsWith(AGENT_PREFIX) ? row.id.slice(AGENT_PREFIX.length) : ''
    return id !== '' && !id.includes('#') ? { kind: 'agent', agentId: id } : null
  }
  // Only a library path's node names a mount (`GraphNodeRow.mount`); a folder entry's absolute folder is no library place.
  return row.mount ? { kind: 'library', path: row.id } : null
}

/** Shows `path` in the library area touched last (none open = one opens); rejects with the shell's refusal. */
export async function revealInLibrary(path: string): Promise<void> {
  // The shell takes `number` as optional (number omitted = find-and-focus); the screen's type still requires it — the cast
  //   goes once `LibraryScreenCommands['libraryView.reveal']` makes it optional (inventory §0 fact 12).
  await runLibraryScreenCommand('libraryView.reveal', { path } as LibraryScreenCommands['libraryView.reveal']['args'])
}
