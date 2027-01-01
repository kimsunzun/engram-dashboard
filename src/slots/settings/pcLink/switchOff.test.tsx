// ADR-0586 decision 5 — the page while "Connect with other PCs" is off, over the real peer store, commands and dialogs (only the daemon call is a fake):
// what is off with and without phone access and what stays, the one line of each group, a method whose typed value has not landed, and what a row
// offers. The lines of the PCs' group while the switch is on are here too, as they stand in the same place.

import { act, cleanup, fireEvent, screen, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { BusCommandError } from '../../../api/agentClient'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { en } from '../../../i18n/en'
import { SettingsPanelHost } from '../SettingsPanelHost'
import PcConnectionTab from './PcConnectionTab'
import { click, daemon, isOff, pc, PC_ID, push, state as ready, type } from './testing/dialogFixtures'
import { focusCalls, WITHOUT_SCROLL } from './testing/focusCalls'

const NOW = Date.UTC(2026, 11, 7, 12, 0, 0)

/** A page with something in every group, the switch off. */
function page(over: Partial<PeerState> = {}, network: Partial<NonNullable<PeerState['network']>> = {}): PeerState {
  const s = ready({ endpoint: 'off' })
  return {
    ...s,
    network: { ...s.network!, enabled: false, relay: 'https://relay.example.com', ...network },
    pcs: [pc('offline')],
    knocks: [{ id: 'c'.repeat(64), name: null, count: 1, last_at_ms: NOW }],
    nearby: [{ id: 'd'.repeat(64), name: 'near', addresses: [], last_seen_ms: NOW }],
    ...over,
  }
}
const on = (over: Partial<PeerState> = {}, network: Partial<NonNullable<PeerState['network']>> = {}) => page({ endpoint: 'up', ...over }, { enabled: true, ...network })

async function mount(s: PeerState) {
  push(s)
  render(
    <SettingsPanelHost slotId="s1">
      <PcConnectionTab />
    </SettingsPanelHost>,
  )
  await act(async () => {})
}
const el = (id: string) => screen.getByTestId(id)
const text = (id: string) => el(id).textContent
const value = (id: string) => (el(id) as HTMLInputElement).value
const settle = () => act(async () => {})
async function leave(id: string) {
  fireEvent.blur(el(id))
  await settle()
}
const sent = () => daemon.sent(client.peerCommand, 'peer.setNetwork')

const METHODS = ['pc-method-lan', 'pc-method-relay', 'pc-relay-value', 'pc-method-direct', 'pc-port-value', 'pc-method-lookup', 'pc-lookup-value']
const RELAY = ['pc-method-relay', 'pc-relay-value']
const offOf = (ids: readonly string[]) => ids.filter(id => isOff(el(id)))

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('what is off', () => {
  it.each([
    ['off', false, METHODS, en.pcLink.methodsOff],
    ['on', true, [], en.pcLink.methodsNote],
  ])('with phone access %s: Other PCs and PCs nearby, and the methods only when neither uses them — values readable, one line for each group', async (_name, phone_access, methods, note) => {
    await mount(page({ phone_access }))
    expect(offOf(['pc-add', ...METHODS])).toEqual(['pc-add', ...methods])
    expect(offOf(['pc-switch', 'pc-name', 'pc-id-copy', 'pc-new-key', 'phone-access', 'pc-knock-ignore'])).toEqual([])
    expect(value('pc-relay-value')).toBe('https://relay.example.com')
    expect([text('pc-others-why'), text('pc-nearby-none'), text('pc-methods-note')]).toEqual([en.pcLink.othersOff, en.pcLink.nearbySwitchOff, note])
    push(on({ phone_access }))
    expect(offOf(['pc-add', 'pc-nearby-add', ...METHODS])).toEqual([])
    // No empty line is left under the list.
    expect([screen.queryByTestId('pc-others-why'), text('pc-methods-note')]).toEqual([null, en.pcLink.methodsNote])
  })

  it('it follows the switch at the press, and is back when the daemon refuses', async () => {
    await mount(on())
    let refuse = (_: Error) => {}
    daemon.answers['peer.setNetwork'] = () => new Promise((_, reject) => (refuse = reject))
    await click(el('pc-switch'))
    expect(offOf(['pc-add', 'pc-method-relay'])).toEqual(['pc-add', 'pc-method-relay'])
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await act(async () => refuse(new BusCommandError({ code: 'INTERNAL', message: 'not saved' })))
    expect(offOf(['pc-add', 'pc-method-relay'])).toEqual([])
    vi.restoreAllMocks()
  })

  it('in a row of the list Edit…, Copy ID and Remove… work; Edit… saves a name, Remove… removes', async () => {
    await mount(page())
    await click(el('pc-more'))
    const items = [...document.querySelectorAll<HTMLElement>('[data-pc-menu-item]')]
    expect(items.map(item => [item.dataset.pcMenuItem, item.hasAttribute('data-pc-menu-disabled')])).toEqual([
      ['edit', false],
      ['copy-id', false],
      ['remove', false],
    ])
    await click(items[0])
    await act(async () => {
      vi.advanceTimersByTime(MODAL_GUARD_MS)
    })
    fireEvent.change(el('pc-edit-name'), { target: { value: 'attic' } })
    await click(el('pc-edit-save'))
    expect(daemon.sent(client.peerCommand, 'peer.edit')).toEqual([{ id: PC_ID, new_name: 'attic' }])
    await click(el('pc-more'))
    await click(document.querySelector<HTMLElement>('[data-pc-menu-item="remove"]')!)
    await act(async () => {
      vi.advanceTimersByTime(MODAL_GUARD_MS)
    })
    await click(el('pc-remove-confirm'))
    expect(daemon.sent(client.peerCommand, 'peer.remove')).toEqual([{ id: PC_ID }])
  })

  it('a PC that asks can be ignored, not added, and one line under them says why; a phone can be added', async () => {
    const base = page()
    await mount({ ...base, knocks: [...base.knocks, { id: 'e'.repeat(64), name: null, kind: 'phone', count: 1, last_at_ms: NOW }] })
    expect(offOf(['pc-knock-add', 'pc-knock-ignore', 'phone-knock-add', 'phone-knock-ignore'])).toEqual(['pc-knock-add'])
    expect(text('pc-knocks-why')).toBe(en.pcLink.knocksOff)
    push(on())
    expect(offOf(['pc-knock-add'])).toEqual([])
    expect(screen.queryByTestId('pc-knocks-why')).toBeNull()
  })

  it('a block says it once for the whole page: none of these lines', async () => {
    await mount(page({ state: 'list_changed_outside' }))
    expect([screen.queryByTestId('pc-others-why'), text('pc-nearby-none'), screen.queryByTestId('pc-methods-note')]).toEqual([null, en.pcLink.nearbyBlocked, null])
  })
})

describe('a method whose typed value has not landed', () => {
  const refused = () => {
    throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'no', args: { reason: 'bad_value', field: 'relay' } })
  }

  it('refused, then the switch off and on: it stays usable, the switch waits for it, and it turns off once the value landed', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    daemon.answers['peer.setNetwork'] = args => ('relay' in args ? refused() : {})
    await mount(on({}, { relay_on: true }))
    type(el('pc-relay-value'), 'nope')
    await leave('pc-relay-value')
    push(page({}, { relay_on: true }))
    expect(offOf(METHODS)).toEqual(METHODS.filter(id => !RELAY.includes(id)))
    await click(el('pc-switch'))
    expect(text('pc-switch-row-error')).toBe(en.pcLink.switchHeldBack.replace('{field}', en.pcLink.methodRelay))
    expect(offOf(RELAY)).toEqual([])
    daemon.answers = {}
    type(el('pc-relay-value'), 'https://other.example.com')
    await leave('pc-relay-value')
    expect(offOf(METHODS)).toEqual(METHODS)
    expect(value('pc-relay-value')).toBe('https://other.example.com')
    vi.restoreAllMocks()
  })

  // The daemon checks a stored address only when something is to use it, so it can hold one it refuses then.
  it.each([
    ['pc-switch', 'peer.setNetwork', 'relay', 'relay_on', RELAY, en.pcLink.methodRelay],
    ['pc-switch', 'peer.setNetwork', 'address_lookup', 'lookup_on', ['pc-method-lookup', 'pc-lookup-value'], en.pcLink.methodLookup],
    ['phone-access', 'phone.setAccess', 'relay', 'relay_on', RELAY, en.pcLink.methodRelay],
  ])('%s refused by %s for the stored %s: that method can be used, until its value is another one', async (button, command, field, on, ids, label) => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const stored = page({}, { [on]: true, [field]: 'https://xn--a.example' })
    await mount(stored)
    expect(offOf(METHODS)).toEqual(METHODS)
    daemon.answers[command] = () => {
      throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'no', args: { reason: 'bad_value', field } })
    }
    await click(el(button))
    expect(text(`${button}-row-error`)).toBe(en.pcLink.switchHeldBack.replace('{field}', label))
    expect(offOf(METHODS)).toEqual(METHODS.filter(id => !ids.includes(id)))
    daemon.answers = {}
    type(el(ids[1]), 'https://good.example.com')
    push(page({}, { [on]: true, [field]: 'https://good.example.com' }))
    await leave(ids[1])
    expect(offOf(METHODS)).toEqual(METHODS)
    expect(screen.queryByTestId(`${button}-row-error`)).toBeNull()
    vi.restoreAllMocks()
  })

  it('refused for a stored value whose method is then switched off: the line goes and the method is off with the others', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount(page({}, { relay_on: true }))
    daemon.answers['peer.setNetwork'] = args => ('enabled' in args ? refused() : {})
    await click(el('pc-switch'))
    await click(el('pc-method-relay'))
    expect(sent()[1]).toEqual({ relay_on: false })
    push(page())
    expect(screen.queryByTestId('pc-switch-row-error')).toBeNull()
    expect(offOf(METHODS)).toEqual(METHODS)
    vi.restoreAllMocks()
  })

  it('only typed when the switch goes off elsewhere: it can still be sent', async () => {
    await mount(on())
    type(el('pc-relay-value'), 'https://other.example.com')
    push(page())
    expect(offOf(RELAY)).toEqual([])
    await leave('pc-relay-value')
    expect(sent()).toEqual([{ relay: 'https://other.example.com' }])
    expect(offOf(RELAY)).toEqual(RELAY)
  })

  it('typed back to the saved value it turns off when its field is left, not under the typing', async () => {
    await mount(on())
    act(() => el('pc-relay-value').focus())
    type(el('pc-relay-value'), 'https://other.example.com')
    push(page())
    type(el('pc-relay-value'), 'https://relay.example.com')
    expect(offOf(RELAY)).toEqual([])
    act(() => el('pc-relay-value').blur())
    await settle()
    expect(offOf(RELAY)).toEqual(RELAY)
    expect(sent()).toEqual([])
    // A press on a field that is off does not bring it back.
    act(() => el('pc-relay-value').focus())
    expect(offOf(RELAY)).toEqual(RELAY)
  })
})

describe('a warning about a PC', () => {
  const doubled = { pcs: [pc('online', { warning: 'two copies' })] }
  const said = () => text('pc-state')
  const dot = () => el('pc-state').querySelector<HTMLElement>('.ui-state-dot')!.style.color
  // The daemon keeps the warning while it runs, and links nothing while the state blocks.
  it.each<[string, PeerState]>([
    ['the switch is off', page(doubled)],
    ['the page is blocked', on({ ...doubled, state: 'list_changed_outside', endpoint: 'off' })],
    ['every connection method is off', on({ ...doubled, endpoint: 'off' }, { lan: false, relay_on: false, direct: false, lookup_on: false })],
  ])('stands after its state in its colour, and neither while %s', async (_name, unlinked) => {
    await mount(on(doubled))
    expect(said()).toBe(`${en.pcLink.stateConnected} · two copies`)
    expect(dot()).toBe('var(--status-blocked)')
    push(unlinked)
    expect(said()).toBe(en.pcLink.stateConnected)
    expect(dot()).toBe('var(--status-running)')
  })
})

describe('a nearby PC that goes with the focus on its [Add]', () => {
  it.each<[string, PeerState, () => Element | null]>([
    ['gone: [Add PC]', on({ nearby: [] }), () => el('pc-add')],
    ['the switch off elsewhere, [Add PC] with it: the last ⋮ of the list', page(), () => el('pc-more')],
    ['the page blocked with no PC listed: the ID', on({ nearby: [], pcs: [], state: 'list_changed_outside' }), () => el('pc-id-copy')],
  ])('%s', async (_name, next, heir) => {
    await mount(on())
    act(() => el('pc-nearby-add').focus())
    // It went by itself, so the page does not scroll to where the focus is now.
    expect(focusCalls(() => push(next))).toEqual(WITHOUT_SCROLL)
    expect(document.activeElement).toBe(heir())
  })
})

describe('the line under Other PCs', () => {
  const NO_METHOD = { lan: false, relay_on: false, direct: false, lookup_on: false }
  it.each<[string, PeerState, string | undefined]>([
    ['every method off', on({ endpoint: 'off' }, NO_METHOD), en.pcLink.othersNoMethod],
    ['an endpoint error, which the switch says', on({ endpoint: 'error', endpoint_error: 'bind failed' }), undefined],
    ['the endpoint off for a moment', on({ endpoint: 'off' }), undefined],
  ])('with the switch on, %s', async (_name, s, line) => {
    await mount(s)
    expect(screen.queryByTestId('pc-others-why')?.textContent).toBe(line)
  })

  it('is there only while a PC is listed', async () => {
    await mount(page({ pcs: [] }))
    expect(screen.queryByTestId('pc-others-why')).toBeNull()
  })
})
