// peerCommands — the PC link UI's commands (ADR-0394): every trust action is human-only and off the bus, and each runs the
// right daemon `peer.*` with the daemon's argument names. The screens that call them are measured by their own tests
// (`slots/settings/pcLink/*.test.tsx`).

import { beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../api/clientFactory', () => ({ agentClient: client }))

import './peerCommands' // side-effect: register
import { getCommand, list, run, runAsHuman } from './registry'

/** Every UI action that changes trust plus the UI's other writes. */
const HUMAN_ONLY = [
  'peers.add',
  'peers.rename',
  'peers.setAddress',
  'peers.remove',
  'peers.approve',
  'peers.deny',
  'peers.setNetwork',
  'peers.regenerateKey',
  'peers.redial',
  'peers.ignore',
  'phones.setAccess',
  'phones.add',
  'phones.rename',
  'phones.remove',
  'phones.ignore',
] as const

beforeEach(() => {
  client.peerCommand.mockClear()
})

describe('the human-only gate', () => {
  it.each(HUMAN_ONLY)('%s is human-only, has no help and is refused on the LLM surface', id => {
    const cmd = getCommand(id)
    expect(cmd?.humanOnly).toBeTruthy()
    expect(cmd?.help).toBeUndefined()
    expect(() => run(id, { id: 'x', name: 'n', request: 'r' })).toThrow(/not run through this surface/)
    expect(client.peerCommand).not.toHaveBeenCalled()
  })

  it('no peers.* and no phones.* command is offered to the bus (no help on any)', () => {
    const offered = list().filter(c => /^(peers|phones)\./.test(c.id) && c.help !== undefined)
    expect(offered).toEqual([])
  })

  it('reading stays open — it changes no trust', async () => {
    expect(getCommand('peers.read')?.humanOnly).toBeUndefined()
    client.peerCommand.mockResolvedValueOnce({ state: 'ready' })
    await run('peers.read')
    expect(client.peerCommand).toHaveBeenCalledWith('peer.list', { agents: false })
  })
})

describe('the daemon command each runs', () => {
  const cases: [string, Record<string, unknown>, string, Record<string, unknown>][] = [
    ['peers.add', { id: ' abcd ', name: 'office', address: '' }, 'peer.add', { id: 'abcd', name: 'office' }],
    ['peers.add', { id: 'abcd', name: 'office', address: '10.0.0.2:47120' }, 'peer.add', { id: 'abcd', name: 'office', address: '10.0.0.2:47120' }],
    ['phones.setAccess', { enabled: false }, 'phone.setAccess', { enabled: false }],
    ['phones.add', { id: ' abcd ', name: 'Galaxy S24' }, 'phone.add', { id: 'abcd', name: 'Galaxy S24' }],
    ['phones.rename', { id: 'abcd', name: 'old one' }, 'phone.rename', { id: 'abcd', new_name: 'old one' }],
    ['phones.remove', { id: 'abcd' }, 'phone.remove', { id: 'abcd' }],
    ['phones.ignore', { id: 'abcd' }, 'phone.ignore', { id: 'abcd' }],
    ['peers.rename', { id: 'abcd', name: 'home' }, 'peer.edit', { id: 'abcd', new_name: 'home' }],
    ['peers.setAddress', { id: 'abcd', address: '' }, 'peer.edit', { id: 'abcd', address: 'none' }],
    ['peers.remove', { id: 'abcd' }, 'peer.remove', { id: 'abcd' }],
    // The add dialog's [Cancel]: only the entry its add made.
    ['peers.remove', { id: 'abcd', entry: ' e1 ' }, 'peer.remove', { id: 'abcd', entry: 'e1' }],
    ['peers.approve', { request: 'r1' }, 'peer.approve', { request: 'r1' }],
    // The adopt question's third answer is an approve with start_fresh — never a deny.
    ['peers.approve', { request: 'r1', startFresh: true }, 'peer.approve', { request: 'r1', start_fresh: true }],
    ['peers.deny', { request: 'r1' }, 'peer.deny', { request: 'r1' }],
    ['peers.deny', { request: 'r1', stopAsking: true }, 'peer.deny', { request: 'r1', stop_asking: true }],
    // The asking an answer is about (ADR-0549) — only when the caller has one: an older daemon refuses the argument (the bare rows above).
    ['peers.approve', { request: 'r1', presentation: 7 }, 'peer.approve', { request: 'r1', presentation: 7 }],
    ['peers.deny', { request: 'r1', presentation: 0 }, 'peer.deny', { request: 'r1', presentation: 0 }],
    [
      'peers.setNetwork',
      { port: 'default', relay: 'default', address_lookup: 'https://lookup.example', lan: false },
      'peer.setNetwork',
      { port: 'default', relay: 'default', address_lookup: 'https://lookup.example', lan: false },
    ],
    [
      'peers.setNetwork',
      { enabled: true, relay_on: false, direct: true, lookup_on: true, lan_name: ' desk-home ' },
      'peer.setNetwork',
      { lan_name: 'desk-home', enabled: true, relay_on: false, direct: true, lookup_on: true },
    ],
    ['peers.setNetwork', { lan_name: 'default' }, 'peer.setNetwork', { lan_name: 'default' }],
    // null = not given.
    ['peers.setNetwork', { lan: true, enabled: null, relay: null }, 'peer.setNetwork', { lan: true }],
    ['peers.approve', { request: 'r1', startFresh: null, presentation: null }, 'peer.approve', { request: 'r1' }],
    ['peers.regenerateKey', {}, 'peer.regenerateKey', {}],
    ['peers.redial', { id: ' abcd ' }, 'peer.redial', { id: 'abcd' }],
    ['peers.ignore', { id: ' abcd ' }, 'peer.ignore', { id: 'abcd' }],
  ]
  it.each(cases)('%s %j → %s %j', async (id, args, daemon, daemonArgs) => {
    await runAsHuman(id, args)
    expect(client.peerCommand).toHaveBeenNthCalledWith(1, daemon, daemonArgs)
  })

  it('a missing required argument throws before anything is sent', async () => {
    await expect(runAsHuman('peers.add', { id: 'abcd' }) as Promise<unknown>).rejects.toThrow(/name required/)
    await expect(runAsHuman('peers.redial', {}) as Promise<unknown>).rejects.toThrow(/id required/)
    expect(client.peerCommand).not.toHaveBeenCalled()
  })

  it.each([' ', null])('a given but blank entry (%j) is refused before anything is sent — never dropped into a plain remove', async entry => {
    await expect(runAsHuman('peers.remove', { id: 'abcd', entry }) as Promise<unknown>).rejects.toThrow(/entry required/)
    expect(client.peerCommand).not.toHaveBeenCalled()
  })

  it.each(['port', 'lan_name'])('setNetwork: %s null, as the state says the default is used, is refused before anything is sent', async key => {
    await expect(runAsHuman('peers.setNetwork', { lan: true, [key]: null }) as Promise<unknown>).rejects.toThrow(/cannot be null.*give 'default'/)
    expect(client.peerCommand).not.toHaveBeenCalled()
  })

  it('a switch flag that is not a boolean throws before anything is sent', async () => {
    await expect(runAsHuman('peers.setNetwork', { enabled: 'yes' }) as Promise<unknown>).rejects.toThrow(/enabled must be a boolean/)
    expect(client.peerCommand).not.toHaveBeenCalled()
  })
})
