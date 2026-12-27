// The PC connection tab of a phone (ADR-0552 · ADR-0553) — over the real stores and the real `phoneLink.*` commands, with the shell's invokes and the daemon
// call as fakes. Measures: adding a PC from the page, the PC's row with its state and ⋮, this phone's ID and a new one, the methods sent as a whole, a change
// the shell refused shown where it was made, and the other PCs read from the PC without a way to add one.

import { act, cleanup, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PhoneLinkState } from '../../../../src-tauri/bindings/PhoneLinkState'

const shell = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: shell.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
const client = vi.hoisted(() => {
  const heard = new Set<(s: string) => void>()
  return {
    heard,
    connectionState: 'connected',
    connectionBand: null as unknown,
    connectionError: null,
    onConnectionStateChange(cb: (s: string) => void) {
      heard.add(cb)
      cb(client.connectionState)
      return () => heard.delete(cb)
    },
    peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
  } as {
    heard: Set<(s: string) => void>
    connectionState: string
    connectionBand: unknown
    connectionError: null
    onConnectionStateChange(cb: (s: string) => void): () => void
    peerCommand: ReturnType<typeof vi.fn<(name: string, args: Record<string, unknown>) => Promise<unknown>>>
  }
})
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { registerPhoneLinkCommands } from '../../../commands/phoneLinkCommands'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { usePeerStore } from '../../../store/peerStore'
import { usePhoneLinkStore } from '../../../store/phoneLinkStore'
import { groupId } from '../pcLink/peerUi'
import { advance, click, daemon, isOff, pc, state, type } from '../pcLink/testing/dialogFixtures'
import { SettingsPanelHost } from '../SettingsPanelHost'
import PhoneConnectionTab from './PhoneConnectionTab'
import { PhoneLinkDialogHost } from './PhoneLinkDialogHost'
import { PC_ID, PHONE_ID, phoneState, thePc } from './testing/phoneLinkState'

registerPhoneLinkCommands()

const el = (id: string) => screen.getByTestId(id)
const calls = (name: string) => shell.invoke.mock.calls.filter(c => c[0] === name).map(c => c[1])
const refuse = (why: string) => shell.invoke.mockRejectedValueOnce(why)

async function mount(link: Partial<PhoneLinkState> = {}) {
  usePhoneLinkStore.setState({ link: phoneState(link), dialog: null })
  render(
    <>
      <SettingsPanelHost slotId="s1">
        <PhoneConnectionTab />
      </SettingsPanelHost>
      <PhoneLinkDialogHost />
    </>,
  )
  await act(async () => {})
}
async function menu(item: string) {
  await click(el('phone-pc-more'))
  await click(document.querySelector<HTMLElement>(`[data-phone-pc-menu-item="${item}"]`)!)
  await advance(MODAL_GUARD_MS)
}
const connection = (s: string, band: unknown = null) =>
  act(() => {
    client.connectionState = s
    client.connectionBand = band
    for (const cb of [...client.heard]) cb(s)
  })

beforeEach(() => {
  vi.useFakeTimers()
  let version = 1
  shell.invoke.mockReset().mockImplementation(async (name: string, args: Record<string, never>) => {
    const now = usePhoneLinkStore.getState().link!
    const next = { ...now, version: ++version }
    if (name === 'phone_link_set_pc') return { ...next, pc: { ...thePc(), ...(args as object) } }
    if (name === 'phone_link_remove_pc') return { ...next, pc: null }
    if (name === 'phone_link_set_methods') return { ...next, methods: args.methods }
    return next
  })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
  client.connectionState = 'connected'
  client.connectionBand = null
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('the PC', () => {
  it('with none, [Add PC] takes the pasted ID, a name and an address, and the row stands for it then', async () => {
    await mount({ pc: null })
    expect(el('phone-pc').textContent).toContain('No PC added yet.')
    // The band would cover this [Add PC] to say the same.
    expect(usePhoneLinkStore.getState().saying).toBe(1)
    expect(screen.queryByTestId('pc-others')).toBeNull()
    await click(el('phone-pc-add'))
    await advance(MODAL_GUARD_MS)
    expect(isOff(el('phone-pc-save'))).toBe(true)
    type(el('phone-pc-id'), 'b'.repeat(12))
    expect(el('phone-pc-overlay').textContent).toContain('That is not a valid ID. Paste all 64 characters.')
    type(el('phone-pc-id'), PHONE_ID)
    expect(el('phone-pc-overlay').textContent).toContain('That ID belongs to this phone.')
    expect(isOff(el('phone-pc-save'))).toBe(true)
    type(el('phone-pc-id'), groupId(PC_ID).toUpperCase())
    type(el('phone-pc-name'), 'desk')
    type(el('phone-pc-address'), ' 10.0.2.2:47199 ')
    await click(el('phone-pc-save'))
    expect(calls('phone_link_set_pc')).toEqual([{ id: PC_ID, name: 'desk', address: '10.0.2.2:47199' }])
    expect(screen.queryByTestId('phone-pc-overlay')).toBeNull()
    expect(el('phone-pc-row').textContent).toContain('desk')
    expect(screen.queryByTestId('phone-pc-add')).toBeNull()
    expect(usePhoneLinkStore.getState().saying).toBe(0)
  })

  it('a refusal of the shell shows in the dialog, and what was typed stays', async () => {
    await mount({ pc: null })
    await click(el('phone-pc-add'))
    await advance(MODAL_GUARD_MS)
    type(el('phone-pc-id'), PC_ID)
    type(el('phone-pc-address'), 'nowhere')
    refuse('the address is not ip:port')
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el('phone-pc-save'))
    expect(within(el('phone-pc-overlay')).getByRole('status').textContent).toBe('Couldn’t add the PC. the address is not ip:port')
    expect((el('phone-pc-address') as HTMLInputElement).value).toBe('nowhere')
    vi.restoreAllMocks()
  })

  it('its row says how the connection stands, in the words of the band', async () => {
    await mount()
    expect(el('phone-pc-row').querySelector('[data-online]')?.textContent).toBe('Connected')
    connection('down', { kind: 'access_off' })
    expect(el('phone-pc-row').querySelector('[data-online]')?.textContent).toBe('Phone access is turned off on the PC.')
    connection('down')
    expect(el('phone-pc-row').querySelector('[data-online]')?.textContent).toBe('Connecting to desk…')
  })

  it('Edit… changes the name and the address of the same ID', async () => {
    await mount({ pc: thePc({ address: '10.0.2.2:1' }) })
    await menu('edit')
    expect(el('phone-pc-id').textContent).toBe(groupId(PC_ID))
    expect(isOff(el('phone-pc-save'))).toBe(true)
    type(el('phone-pc-address'), '')
    await click(el('phone-pc-save'))
    expect(calls('phone_link_set_pc')).toEqual([{ id: PC_ID, name: 'desk', address: null }])
  })

  it('Remove… asks once; a change that could not be saved is told there, and the PC stays', async () => {
    await mount()
    await menu('remove')
    refuse('disk full')
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el('phone-pc-remove-confirm'))
    expect(screen.getByRole('alertdialog').textContent).toContain('Couldn’t remove the PC. disk full')
    await click(el('phone-pc-remove-confirm'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(el('phone-pc').textContent).toContain('No PC added yet.')
    vi.restoreAllMocks()
  })
})

describe('this phone', () => {
  it('shows its whole ID, what went wrong with it, and that the PC has to add a new one', async () => {
    await mount({ id_changed: true, problem: 'the key was damaged' })
    expect(el('phone-my-id').textContent).toBe(groupId(PHONE_ID))
    expect(el('phone-problem').textContent).toBe('A problem on this phone: the key was damaged')
    expect(el('phone-pc-row').textContent).toContain('It has to be added again on desk.')
  })

  it('makes a new ID after one question', async () => {
    await mount()
    await click(el('phone-new-id'))
    await advance(MODAL_GUARD_MS)
    expect(calls('phone_link_new_id')).toHaveLength(0)
    await click(el('phone-new-id-confirm'))
    expect(calls('phone_link_new_id')).toHaveLength(1)
  })
})

describe('the methods', () => {
  it('a switch sends all of them, with the value on screen', async () => {
    await mount({ methods: { lan: true, relay_on: false, relay: 'https://r.example' } })
    await click(el('phone-method-relay'))
    await click(el('phone-method-lan'))
    await act(async () => {})
    expect(calls('phone_link_set_methods')).toEqual([
      { methods: { lan: true, relay_on: true, relay: 'https://r.example' } },
      { methods: { lan: false, relay_on: true, relay: 'https://r.example' } },
    ])
  })

  it('a refused one goes back, with the reason in its row', async () => {
    await mount()
    refuse('could not be written')
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el('phone-method-lan'))
    expect(el('phone-method-lan').getAttribute('aria-checked')).toBe('true')
    expect(el('phone-methods').textContent).toContain('Couldn’t change the setting. could not be written')
    vi.restoreAllMocks()
  })
})

describe('the other PCs of the PC', () => {
  it('are read from it once connected, and none can be added here', async () => {
    daemon.listed = state({ pcs: [pc('online')] })
    connection('down')
    await mount()
    usePeerStore.setState({ state: null })
    await act(async () => {})
    expect(el('pc-others').textContent).toBe('Other PCs of deskShown once this phone is connected.')
    connection('connected')
    await act(async () => {})
    expect(client.peerCommand).toHaveBeenCalledWith('peer.list', { agents: false })
    expect(el('pc-others').textContent).toContain('office')
    expect(screen.queryByTestId('pc-add')).toBeNull()
    expect(screen.queryByTestId('pc-turn-on-hint')).toBeNull()
  })
})
