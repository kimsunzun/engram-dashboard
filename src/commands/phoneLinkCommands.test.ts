// A phone's own settings on the LLM surface: on a phone only, off the bus, and what each sends to the shell.

import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: shell.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))

import { PC_ID, phoneState, thePc } from '../slots/settings/phoneLink/testing/phoneLinkState'

const IDS = ['askAgain', 'newId', 'removePc', 'setMethods', 'setPc', 'status'].map(name => `phoneLink.${name}`)

async function load(device: 'phone' | undefined) {
  vi.resetModules()
  if (device === undefined) delete document.documentElement.dataset.device
  else document.documentElement.dataset.device = device
  await import('./phoneLinkCommands')
  const registry = await import('./registry')
  const { usePhoneLinkStore } = await import('../store/phoneLinkStore')
  return { ...registry, store: usePhoneLinkStore }
}

beforeEach(() => {
  shell.invoke.mockReset().mockImplementation(async () => phoneState({ version: 9 }))
})
afterEach(() => {
  delete document.documentElement.dataset.device
})

it('exist on a phone only, none of them on the bus', async () => {
  expect((await load(undefined)).list()).toEqual([])
  const { list } = await load('phone')
  expect(list().map(c => c.id).sort()).toEqual(IDS)
  expect(list().every(c => c.help === undefined)).toBe(true)
})

it('setPc keeps what is left out for the same PC, however its ID is written, and nothing of another one', async () => {
  const { run, store } = await load('phone')
  const kept = phoneState({ version: 1, pc: thePc({ address: '10.0.2.2:47199' }) })
  const set = async (args: Record<string, unknown>) => {
    store.setState({ link: kept })
    await run('phoneLink.setPc', args)
  }
  await set({ name: 'home' })
  await set({ id: PC_ID.toUpperCase().replace(/(.{4})/g, '$1 ').trim() })
  await set({ id: 'f'.repeat(64) })
  expect(shell.invoke.mock.calls.map(([name, args]) => [name, args.name, args.address])).toEqual([
    ['phone_link_set_pc', 'home', '10.0.2.2:47199'],
    ['phone_link_set_pc', 'desk', '10.0.2.2:47199'],
    ['phone_link_set_pc', 'ffffffff', null],
  ])
  // The answer is the page's state too.
  expect(store.getState().link?.version).toBe(9)
  store.setState({ link: phoneState({ pc: null }) })
  await expect(run('phoneLink.setPc', { name: 'home' })).rejects.toThrow(/id required/)
})

it('null = left out', async () => {
  const { run, store } = await load('phone')
  store.setState({ link: phoneState({ version: 1, pc: thePc({ address: '10.0.2.2:47199' }), methods: { lan: true, relay_on: true, relay: 'default' } }) })
  await run('phoneLink.setPc', { id: null, name: 'home' })
  expect(shell.invoke).toHaveBeenLastCalledWith('phone_link_set_pc', { id: PC_ID, name: 'home', address: '10.0.2.2:47199' })
  store.setState({ link: phoneState({ version: 10, methods: { lan: true, relay_on: true, relay: 'default' } }) })
  await run('phoneLink.setMethods', { lan: false, relay_on: null, relay: null })
  expect(shell.invoke).toHaveBeenLastCalledWith('phone_link_set_methods', { methods: { lan: false, relay_on: true, relay: 'default' } })
})

it("setPc: address null, as the state says there is none, is refused; '' clears it", async () => {
  const { run, store } = await load('phone')
  store.setState({ link: phoneState({ version: 1, pc: thePc({ address: '10.0.2.2:47199' }) }) })
  await expect(run('phoneLink.setPc', { address: null })).rejects.toThrow(/address cannot be null.*give '' to clear it/)
  expect(shell.invoke).not.toHaveBeenCalled()
  await run('phoneLink.setPc', { address: '' })
  expect(shell.invoke).toHaveBeenLastCalledWith('phone_link_set_pc', { id: PC_ID, name: 'desk', address: null })
})

it("a refusal reaches the caller with the shell's text", async () => {
  const { run } = await load('phone')
  shell.invoke.mockRejectedValueOnce('the file could not be written')
  await expect(run('phoneLink.removePc')).rejects.toBe('the file could not be written')
})
