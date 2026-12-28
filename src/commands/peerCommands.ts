// Commands of the PC link UI (`slots/settings/pcLink/` — the PC connection tab, its dialogs and main's approval popup) — each one
//   runs one daemon `peer.*` or `phone.*` on this app's own daemon connection, which the daemon types as the human.
//
// ★Every action that changes trust is `humanOnly` and has no `help`★: `run` (the LLM surface — `window.__engramCmd.run`, the bus
//   bridge) refuses them, the bus never lists them, and the shell command table declares none of them — so an agent cannot relay one and
//   have it arrive at the daemon as the human. The UI calls them through `runAsHuman` from its buttons. Agents have the daemon's own
//   `peer.*` instead, where their trust changes only become requests a human approves.
//   The UI's write actions that the daemon leaves open to agents (remove, an address edit, ignore) are human-only here too — an agent
//   calls `peer.remove` / `peer.edit` / `peer.ignore` itself; one rule for every UI write keeps the list short to check.
// ★Reading stays open★: `peers.read` (peer.list) is what the tab does on mount — no trust change, so it is not human-only; it has no `help`
//   either, because agents read `peer.list` directly (one query per area — `docs/conventions/llm-command-conventions.md`).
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

/** The number of the asking an answer is about, as the daemon's argument — left out when the row had none: an older daemon refuses it (ADR-0549). */
function presentationOf(args: CommandArgs | undefined, cmd: string): { presentation?: number } {
  const v = args?.presentation
  if (v === undefined || v === null) return {}
  if (typeof v !== 'number') throw new Error(`[${cmd}] presentation must be a number`)
  return { presentation: v }
}

/** One human-only UI action: builds the daemon arguments, runs the command, then reads the state again (the broadcast also comes). */
function registerHumanOnly(
  id: string,
  title: () => string,
  daemon: PeerCommandName,
  requires: readonly string[],
  build: (args: CommandArgs | undefined) => Record<string, unknown>,
): void {
  register({
    id,
    title,
    category: 'peers',
    humanOnly: PEER_HUMAN_ONLY,
    requires,
    run: async args => {
      const answer = await agentClient.peerCommand(daemon, build(args))
      void usePeerStore.getState().read()
      return answer
    },
  })
}

register({
  id: 'peers.read',
  title: () => t('peers.refresh'),
  category: 'peers',
  // Its answer stays empty: the read's result is for the UI's own callers.
  run: async () => {
    await usePeerStore.getState().read()
  },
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
  return { request: str(args, 'request', cmd), ...(startFresh ? { start_fresh: true } : {}), ...presentationOf(args, cmd) }
})

registerHumanOnly('peers.deny', () => t('peers.deny'), 'peer.deny', ['request'], args => {
  const cmd = 'peers.deny'
  const stopAsking = optBool(args, 'stopAsking', cmd)
  return { request: str(args, 'request', cmd), ...(stopAsking ? { stop_asking: true } : {}), ...presentationOf(args, cmd) }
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

// Asks a listed PC's dialing to try now; no trust change — human-only here like every UI write (see the head).
registerHumanOnly('peers.redial', () => t('pcLink.tryAgain'), 'peer.redial', ['id'], args => ({
  id: str(args, 'id', 'peers.redial'),
}))

// ADR-0506: a knock row's [Ignore] — the row goes and that PC adds none until the daemon restarts.
registerHumanOnly('peers.ignore', () => t('pcLink.ignore'), 'peer.ignore', ['id'], args => ({
  id: str(args, 'id', 'peers.ignore'),
}))

registerHumanOnly('peers.regenerateKey', () => t('peers.regenerate'), 'peer.regenerateKey', [], () => ({}))

// The phones that may use this PC (ADR-0552). The daemon refuses an agent all but remove and switching off (ADR-0553), which it calls as
//   `phone.remove` and `phone.setAccess` itself.
registerHumanOnly('phones.setAccess', () => t('phones.access'), 'phone.setAccess', ['enabled'], args => {
  const cmd = 'phones.setAccess'
  const enabled = optBool(args, 'enabled', cmd)
  if (enabled === undefined) throw new Error(`[${cmd}] enabled required`)
  return { enabled }
})

registerHumanOnly('phones.add', () => t('phones.addTitle'), 'phone.add', ['id', 'name'], args => {
  const cmd = 'phones.add'
  return { id: str(args, 'id', cmd), name: str(args, 'name', cmd) }
})

registerHumanOnly('phones.rename', () => t('phones.rename'), 'phone.rename', ['id', 'name'], args => {
  const cmd = 'phones.rename'
  return { id: str(args, 'id', cmd), new_name: str(args, 'name', cmd) }
})

registerHumanOnly('phones.remove', () => t('peers.remove'), 'phone.remove', ['id'], args => ({
  id: str(args, 'id', 'phones.remove'),
}))

registerHumanOnly('phones.ignore', () => t('pcLink.ignore'), 'phone.ignore', ['id'], args => ({
  id: str(args, 'id', 'phones.ignore'),
}))
