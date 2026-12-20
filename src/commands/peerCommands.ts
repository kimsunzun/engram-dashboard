// Commands of the PC link UI (`slots/settings/pcLink/` — the PC connection tab, its dialogs and main's approval popup) — each one
//   runs one daemon `peer.*` on this app's own daemon connection, which the daemon types as the human.
//
// ★Every action that changes trust is `humanOnly` and has no `help`★: `run` (the LLM surface — `window.__engramCmd.run`, the bus
//   bridge) refuses them, the bus never lists them, and the shell command table declares none of them — so an agent cannot relay one and
//   have it arrive at the daemon as the human. The UI calls them through `runAsHuman` from its buttons. Agents have the daemon's own
//   `peer.*` instead, where their trust changes only become requests a human approves.
//   The UI's write actions that the daemon leaves open to agents (remove, an address edit) are human-only here too — an agent calls
//   `peer.remove` / `peer.edit` itself; one rule for every UI write keeps the list short to check.
// ★Reading stays open★: `peers.read` (peer.list) is what the tab does on mount — no trust change, so it is not human-only; it has no `help`
//   either, because agents read `peer.list` directly (one query per area — `docs/reference/llm-command-conventions.md`).
// ADR-0394

import { agentClient } from '../api/clientFactory'
import type { PeerCommandName } from '../api/agentClient'
import { t } from '../i18n'
import { usePeerStore } from '../store/peerStore'
import { register, type CommandArgs } from './registry'

/** The reason carried by a refusal on the LLM surface. */
export const PEER_HUMAN_ONLY =
  'a trust change for other PCs is a human act (ADR-0394) — agents call the daemon `peer.*` commands, whose changes wait for a human to approve'

function str(args: CommandArgs | undefined, key: string, cmd: string): string {
  const v = args?.[key]
  if (typeof v !== 'string' || v.trim().length === 0) throw new Error(`[${cmd}] ${key} required`)
  return v.trim()
}

function optStr(args: CommandArgs | undefined, key: string, cmd: string): string | undefined {
  const v = args?.[key]
  if (v === undefined || v === null) return undefined
  if (typeof v !== 'string') throw new Error(`[${cmd}] ${key} must be a string`)
  const trimmed = v.trim()
  return trimmed.length === 0 ? undefined : trimmed
}

function optBool(args: CommandArgs | undefined, key: string, cmd: string): boolean | undefined {
  const v = args?.[key]
  if (v === undefined) return undefined
  if (typeof v !== 'boolean') throw new Error(`[${cmd}] ${key} must be a boolean`)
  return v
}

/**
 * One human-only UI action: builds the daemon arguments, runs the command, hands the answer to `answered` (with the store's counters
 * from before the call), then reads the state again (the broadcast also comes).
 */
function registerHumanOnly(
  id: string,
  title: () => string,
  daemon: PeerCommandName,
  requires: readonly string[],
  build: (args: CommandArgs | undefined) => Record<string, unknown>,
  answered?: (answer: unknown, since: { broadcasts: number; drops: number }) => void,
): void {
  register({
    id,
    title,
    category: 'peers',
    humanOnly: PEER_HUMAN_ONLY,
    requires,
    run: async args => {
      const daemonArgs = build(args)
      const { broadcasts, drops } = usePeerStore.getState()
      const answer = await agentClient.peerCommand(daemon, daemonArgs)
      answered?.(answer, { broadcasts, drops })
      void usePeerStore.getState().read()
      return answer
    },
  })
}

/** The `accept_new` row of a `peer.acceptNew` answer, or `null` when the answer has none in that shape (an older daemon). */
function acceptNewOf(answer: unknown): { open: boolean; closes_in_s: number | null } | null {
  const row = (answer as { accept_new?: unknown } | null)?.accept_new as { open?: unknown; closes_in_s?: unknown } | undefined
  if (typeof row !== 'object' || row === null || typeof row.open !== 'boolean') return null
  return { open: row.open, closes_in_s: typeof row.closes_in_s === 'number' ? row.closes_in_s : null }
}

register({
  id: 'peers.read',
  title: () => t('peers.refresh'),
  category: 'peers',
  run: () => usePeerStore.getState().read(),
})

registerHumanOnly('peers.add', () => t('peers.add'), 'peer.add', ['id', 'name'], args => {
  const cmd = 'peers.add'
  const address = optStr(args, 'address', cmd)
  return { id: str(args, 'id', cmd), name: str(args, 'name', cmd), ...(address ? { address } : {}) }
})

registerHumanOnly('peers.rename', () => t('peers.rename'), 'peer.edit', ['id', 'name'], args => {
  const cmd = 'peers.rename'
  return { id: str(args, 'id', cmd), new_name: str(args, 'name', cmd) }
})

// `none` clears the address (the daemon's word).
registerHumanOnly('peers.setAddress', () => t('peers.editAddress'), 'peer.edit', ['id'], args => {
  const cmd = 'peers.setAddress'
  return { id: str(args, 'id', cmd), address: optStr(args, 'address', cmd) ?? 'none' }
})

// `entry` = the token `peer.add` answered: the daemon removes the PC only while it is still that entry (the add dialog's [Cancel]). A
//   given but blank entry is refused, never dropped — dropping it would make the call a plain remove of whatever entry is listed.
registerHumanOnly('peers.remove', () => t('peers.remove'), 'peer.remove', ['id'], args => {
  const cmd = 'peers.remove'
  const id = str(args, 'id', cmd)
  return args?.entry === undefined ? { id } : { id, entry: str(args, 'entry', cmd) }
})

// The adopt question's third answer is `startFresh` — `peer.approve --start_fresh true`, never a deny.
registerHumanOnly('peers.approve', () => t('peers.approve'), 'peer.approve', ['request'], args => {
  const cmd = 'peers.approve'
  const startFresh = optBool(args, 'startFresh', cmd)
  return { request: str(args, 'request', cmd), ...(startFresh ? { start_fresh: true } : {}) }
})

registerHumanOnly('peers.deny', () => t('peers.deny'), 'peer.deny', ['request'], args => {
  const cmd = 'peers.deny'
  const stopAsking = optBool(args, 'stopAsking', cmd)
  return { request: str(args, 'request', cmd), ...(stopAsking ? { stop_asking: true } : {}) }
})

// Absent fields keep their value (the daemon merges); `port` takes a number or `default`, `relay` / `address_lookup` `default` or a
//   URL, `lan_name` a name or `default` (the computer name). ADR-0463: `enabled` is the switch "Connect with other PCs", the other flags
//   the four connection methods.
registerHumanOnly('peers.setNetwork', () => t('peers.network'), 'peer.setNetwork', [], args => {
  const cmd = 'peers.setNetwork'
  const out: Record<string, unknown> = {}
  for (const key of ['port', 'relay', 'address_lookup', 'lan_name'] as const) {
    const v = optStr(args, key, cmd)
    if (v !== undefined) out[key] = v
  }
  for (const key of ['enabled', 'lan', 'relay_on', 'direct', 'lookup_on'] as const) {
    const v = optBool(args, key, cmd)
    if (v !== undefined) out[key] = v
  }
  return out
})

// ADR-0466: opens or closes the accept-new window. The daemon refuses an open while the peer link is not running (CONFLICT). The
//   answer carries the window as it is now, which the store takes at once — a failed read after it must not leave the tab without
//   [Stop allowing] for an open window.
registerHumanOnly(
  'peers.acceptNew',
  () => t('pcLink.allowNew'),
  'peer.acceptNew',
  ['open'],
  args => {
    const open = optBool(args, 'open', 'peers.acceptNew')
    if (open === undefined) throw new Error('[peers.acceptNew] open required')
    return { open }
  },
  (answer, since) => {
    const row = acceptNewOf(answer)
    if (row !== null) usePeerStore.getState().acceptNewAnswered(row, since)
  },
)

// Asks a listed PC's dialing to try now; no trust change — human-only here like every UI write (see the head).
registerHumanOnly('peers.redial', () => t('pcLink.tryAgain'), 'peer.redial', ['id'], args => ({
  id: str(args, 'id', 'peers.redial'),
}))

registerHumanOnly('peers.regenerateKey', () => t('peers.regenerate'), 'peer.regenerateKey', [], () => ({}))
