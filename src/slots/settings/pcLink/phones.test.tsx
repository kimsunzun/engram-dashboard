// The phones on the PC connection page (ADR-0552 · ADR-0553) — the tab with its real dialogs over the real peer store and the real `phones.*` commands; only
// the daemon call is a fake. Measures: a phone's request apart from the PCs' and what its [Add] and [Ignore] send, the step that lets it in, the switch with
// what holds it back, the list with Rename… and Remove…, the relay line, and that PCs' parts do not take a link kept up for phones as theirs.

import { act, cleanup, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import '../../../commands/peerCommands' // side-effect: peers.* and phones.* registration
import { BusCommandError, CommandDeadlineError } from '../../../api/agentClient'
import { Modal, MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { pressButton } from '../../../components/ui/testing/pressButton'
import { answerBack } from '../../../device/backLayers'
import { SettingsPanelHost } from '../SettingsPanelHost'
import PcConnectionTab from './PcConnectionTab'
import { groupId } from './peerUi'
import { advance, click, daemon, isOff, pc, push, state, type } from './testing/dialogFixtures'
import { focusCalls, WITHOUT_SCROLL } from './testing/focusCalls'

const PHONE = 'd'.repeat(56) + '77777777'
const OTHER = 'c'.repeat(56) + '4e0a4e0a'
const NOW = Date.UTC(2026, 11, 28, 12, 0, 0)

type Phone = NonNullable<PeerState['phones']>[number]
const phone = (over: Partial<Phone> = {}): Phone => ({ id: PHONE, name: 'Pixel 9', connected: false, last_connected_ms: null, ...over })
const asks = (id: string, kind?: string): PeerState['knocks'][number] => ({ ...(kind && { kind }), id, name: null, count: 1, last_at_ms: NOW })
const sent = (name: string) => daemon.sent(client.peerCommand, name)
const el = (id: string) => screen.getByTestId(id)
const isOn = (id: string) => el(id).getAttribute('aria-checked') === 'true'

async function mount(s: PeerState) {
  daemon.listed = s
  render(
    <SettingsPanelHost slotId="s1">
      <PcConnectionTab />
    </SettingsPanelHost>,
  )
  await act(async () => {})
}
/** A dialog that follows another act takes no press in its first second. */
const pastGuard = () => advance(MODAL_GUARD_MS)
async function menu(item: string) {
  await click(within(document.querySelector<HTMLElement>(`[data-phone="${PHONE}"]`)!).getByTestId('phone-more'))
  await click(document.querySelector<HTMLElement>(`[data-phone-menu-item="${item}"]`)!)
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('a phone that asks', () => {
  it('stands in a section of its own under the PCs that ask; one without a kind is a PC', async () => {
    await mount(state({ knocks: [asks(PHONE, 'phone'), asks(OTHER)] }))
    expect(el('phone-knocks').querySelectorAll('[data-knock]')).toHaveLength(1)
    expect(el('phone-knocks').querySelector(`[data-knock="${PHONE}"]`)?.textContent).toContain('Phone')
    expect(el('pc-knocks').querySelectorAll('[data-knock]')).toHaveLength(1)
    expect(el('pc-knocks').querySelector(`[data-knock="${OTHER}"]`)).not.toBeNull()
    push(state({ knocks: [asks(PHONE, 'phone')] }))
    expect(screen.queryByTestId('pc-knocks')).toBeNull()
  })

  it('[Add] shows the whole ID and sends phone.add with the name — never peer.add', async () => {
    await mount(state({ knocks: [asks(PHONE, 'phone')] }))
    await click(el('phone-knock-add'))
    expect(screen.queryByTestId('pc-add-overlay')).toBeNull()
    expect(el('phone-add-id').textContent).toBe(groupId(PHONE))
    type(el('phone-add-name'), ' Galaxy S24 ')
    await pastGuard()
    await click(el('phone-add-submit'))
    expect(sent('phone.add')).toEqual([{ id: PHONE, name: 'Galaxy S24' }])
    expect(sent('peer.add')).toEqual([])
    expect(screen.queryByTestId('phone-add-overlay')).toBeNull()
  })

  it('an empty name is the ID end; a name the daemon refuses is not sent', async () => {
    await mount(state({ knocks: [asks(PHONE, 'phone')] }))
    await click(el('phone-knock-add'))
    await pastGuard()
    type(el('phone-add-name'), 'me@home')
    expect(isOff(el('phone-add-submit'))).toBe(true)
    type(el('phone-add-name'), '')
    await click(el('phone-add-submit'))
    expect(sent('phone.add')).toEqual([{ id: PHONE, name: '77777777' }])
  })

  it('a refusal shows in the dialog and keeps the name; after no answer the list that has the phone closes it', async () => {
    daemon.answers['phone.add'] = () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'it is on the list as a PC' })
    }
    await mount(state({ knocks: [asks(PHONE, 'phone')] }))
    await click(el('phone-knock-add'))
    await pastGuard()
    type(el('phone-add-name'), 'mine')
    await click(el('phone-add-submit'))
    expect(within(el('phone-add-overlay')).getByRole('status').textContent).toBe('Couldn’t add the phone. it is on the list as a PC')
    expect((el('phone-add-name') as HTMLInputElement).value).toBe('mine')

    daemon.answers['phone.add'] = () => {
      throw new CommandDeadlineError('phone.add', 10_000)
    }
    await click(el('phone-add-submit'))
    expect(within(el('phone-add-overlay')).getByRole('status').textContent).toContain('Engram did not answer in time.')
    push(state({ phones: [phone()] }))
    expect(screen.queryByTestId('phone-add-overlay')).toBeNull()
  })

  it.each(['the list, then the dialog', 'the dialog, then the list'])('added, its [Add] goes and the focus stays on the page: %s', async order => {
    let answer = (_: unknown) => {}
    daemon.answers['phone.add'] = () => new Promise(resolve => (answer = resolve))
    await mount(state({ knocks: [asks(PHONE, 'phone')] }))
    pressButton(el('phone-knock-add'))
    await act(async () => {})
    await click(el('phone-add-submit'))
    const listed = () => push(state({ phones: [phone()] }))
    if (order.startsWith('the list')) {
      listed()
      expect(screen.queryByTestId('phone-add-overlay')).toBeNull()
      expect(document.activeElement).toBe(el('phone-more'))
    } else {
      await act(async () => answer({}))
      expect(document.activeElement).toBe(el('phone-knock-add'))
      listed()
      expect(screen.queryByTestId('phone-knock-add')).toBeNull()
      // The section hands it on by itself, and goes (`KnocksSection`).
      expect(screen.queryByTestId('phone-knocks')).toBeNull()
      expect(document.activeElement).toBe(el('pc-id-copy'))
    }
  })

  it.each(['the list, then the dialog', 'the dialog, then the list'])('a PC nearby that was added: the focus goes to its row when its [Add] has gone: %s', async order => {
    const other = pc('online', { id: OTHER, name: 'laptop' })
    const near = { nearby: [{ id: OTHER, name: 'laptop', addresses: [], last_seen_ms: NOW }], endpoint: 'off' }
    daemon.answers['peer.add'] = () => ({ outcome: 'applied', request: null, message: 'm', entry: 'e1' })
    await mount(state(near))
    pressButton(el('pc-nearby-add'))
    await act(async () => {})
    if (order.startsWith('the list')) push(state({ pcs: [other] }))
    // With no link up the add waits for no PC, so its answer closes the dialog.
    await click(el(order.startsWith('the list') ? 'pc-add-close' : 'pc-add-submit'))
    expect(screen.queryByTestId('pc-add-overlay')).toBeNull()
    if (!order.startsWith('the list')) {
      expect(document.activeElement).toBe(el('pc-nearby-add'))
      push(state({ pcs: [other] }))
    }
    expect(screen.queryByTestId('pc-nearby-add')).toBeNull()
    expect(document.activeElement).toBe(el('pc-more'))
  })

  it('[Ignore] sends phone.ignore', async () => {
    await mount(state({ knocks: [asks(PHONE, 'phone')] }))
    await click(el('phone-knock-ignore'))
    expect(sent('phone.ignore')).toEqual([{ id: PHONE }])
    expect(sent('peer.ignore')).toEqual([])
  })
})

describe('the switch', () => {
  const off = (over: Partial<PeerState> = {}) => {
    const s = state({ endpoint: 'off', ...over })
    return { ...s, network: { ...s.network!, enabled: false, lan: false } }
  }

  it("is off for a daemon that says nothing, and sends phone.setAccess — the PCs' switch stays as it is", async () => {
    await mount(off())
    expect(isOn('phone-access')).toBe(false)
    await click(el('phone-access'))
    expect(sent('phone.setAccess')).toEqual([{ enabled: true }])
    push(state({ phone_access: true }))
    expect(isOn('phone-access')).toBe(true)
    await click(el('phone-access'))
    expect(sent('phone.setAccess')).toEqual([{ enabled: true }, { enabled: false }])
    expect(sent('peer.setNetwork')).toEqual([])
  })

  // ui-rules R32
  it('its description says what a phone can do and what leaves this PC', async () => {
    await mount(off())
    expect(document.getElementById(el('phone-access').getAttribute('aria-describedby')!)!.firstChild!.textContent).toBe(
      'Phones you add can use everything in this app',
    )
    expect(el('phone-access-line').textContent).toBe('Turning this on makes this PC’s name and ID visible on the local network')
  })

  // ADR-0548 decision 3: it starts the same endpoint, so it does not start it with a value the screen shows as wrong.
  it('stays off while a value of a method that is on was refused, and names the field', async () => {
    daemon.answers['peer.setNetwork'] = () => {
      throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'relay: not a URL' })
    }
    const s = off()
    await mount({ ...s, network: { ...s.network!, relay_on: true } })
    type(el('pc-relay-value'), 'nonsense')
    await click(el('phone-access'))
    expect(sent('phone.setAccess')).toEqual([])
    expect(isOn('phone-access')).toBe(false)
    expect(el('phone-access-row-error').textContent).toBe('Correct “Relay server” under Connection methods first.')
  })

  it('switched off for this run only, it says that it was not saved', async () => {
    daemon.answers['phone.setAccess'] = () => ({ access: false, saved: false, message: '' })
    await mount(state({ phone_access: true }))
    await click(el('phone-access'))
    expect(el('phone-access-not-saved').textContent).toContain('Could not save the setting.')
  })

  it('an endpoint that does not run is said at the switch that is on', async () => {
    const s = state({ phone_access: true, endpoint: 'error', endpoint_error: 'port in use' })
    await mount({ ...s, network: { ...s.network!, enabled: false } })
    expect(within(el('phone-access-line')).getByRole('alert').textContent).toBe('The connection could not be started.')
    expect(within(el('pc-switch-line')).queryByRole('alert')).toBeNull()
  })
})

describe('the list', () => {
  it('says connected, when it last was, or neither', async () => {
    const day = 86_400_000
    await mount(
      state({
        phones: [phone({ connected: true, last_connected_ms: NOW }), phone({ id: OTHER, name: 'Tab', last_connected_ms: NOW - 3 * day }), phone({ id: 'f'.repeat(64), name: 'New' })],
      }),
    )
    const rows = [...document.querySelectorAll('[data-phone]')].map(row => row.querySelector('[data-testid="phone-state"]')?.textContent)
    expect(rows).toEqual(['Connected', 'Disconnected · Last connected 3 days ago', 'Disconnected'])
    push(state())
    expect(el('phones').textContent).toContain('No phones added yet.')
  })

  it('Rename… sends the new name once it is another one', async () => {
    await mount(state({ phones: [phone()] }))
    await menu('rename')
    await pastGuard()
    expect(isOff(el('phone-rename-save'))).toBe(true)
    type(el('phone-rename-name'), 'old phone')
    await click(el('phone-rename-save'))
    expect(sent('phone.rename')).toEqual([{ id: PHONE, new_name: 'old phone' }])
    expect(screen.queryByTestId('phone-rename-overlay')).toBeNull()
  })

  it.each([
    ['PC', 'pc-more', 'pc-add'],
    ['phone', 'phone-more', 'phone-access'],
  ])('a listed %s removed elsewhere with the focus on its ⋮ hands it on without scrolling the page', async (_name, more, heir) => {
    await mount(state({ pcs: [pc('online')], phones: [phone()] }))
    act(() => el(more).focus())
    expect(focusCalls(() => push(state()))).toEqual(WITHOUT_SCROLL)
    expect(document.activeElement).toBe(el(heir))
  })

  it('a phone removed elsewhere leaves the rename dialog with a way out only', async () => {
    await mount(state({ phones: [phone()] }))
    await menu('rename')
    push(state())
    expect(el('phone-rename-gone').textContent).toBe('That phone is no longer in the list.')
    expect(screen.queryByTestId('phone-rename-save')).toBeNull()
    expect(document.activeElement).toBe(el('phone-rename-close'))
  })

  it('gone while another dialog stood over the rename: the focus is on its way out once that has closed', async () => {
    await mount(state({ phones: [phone()] }))
    await menu('rename')
    const over = render(
      <Modal testId="over" labelledBy="over-title" onBack="must-answer">
        <button id="over-title">over</button>
      </Modal>,
    )
    push(state())
    over.unmount()
    expect(document.activeElement).toBe(el('phone-rename-close'))
  })

  it('Remove… asks once, with the whole ID, and sends phone.remove', async () => {
    await mount(state({ phones: [phone()] }))
    await menu('remove')
    expect(screen.getByRole('alertdialog').textContent).toContain('Remove the phone “Pixel 9”?')
    expect(el('phone-remove-id').textContent).toBe(groupId(PHONE))
    expect(sent('phone.remove')).toEqual([])
    await pastGuard()
    await click(el('phone-remove-confirm'))
    expect(sent('phone.remove')).toEqual([{ id: PHONE }])
    expect(sent('peer.remove')).toEqual([])
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('removed for this run only: the line says it may be back', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    daemon.answers['phone.remove'] = () => ({ saved: false })
    await mount(state({ phones: [phone()] }))
    await menu('remove')
    await pastGuard()
    await click(el('phone-remove-confirm'))
    push(state())
    expect(el('phones-line').textContent).toContain('The phone may be listed again after the daemon restarts.')
    vi.restoreAllMocks()
  })
})

// Dialogs of the PC's page; a touch PC's shell sends no Back, but every modal says what it would do.
describe('Back', () => {
  it.each([
    ['add', 'phone.add'],
    ['rename', 'phone.rename'],
  ] as const)('closes the dialog as [Cancel] does, but not while the write is out: %s', async (kind, command) => {
    await mount(state({ knocks: [asks(OTHER, 'phone')], phones: [phone()] }))
    const open = async () => {
      if (kind === 'add') await click(el('phone-knock-add'))
      else await menu('rename')
      await pastGuard()
    }
    const overlay = `phone-${kind}-overlay`
    await open()
    act(() => void answerBack())
    expect(screen.queryByTestId(overlay)).toBeNull()
    expect(sent(command)).toEqual([])

    await open()
    type(el(`phone-${kind}-name`), 'other')
    let refused = (_: Error) => {}
    daemon.answers[command] = () => new Promise((_, reject) => (refused = reject))
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el(kind === 'add' ? 'phone-add-submit' : 'phone-rename-save'))
    act(() => expect(answerBack()).toBe(true))
    expect(el(overlay)).toBeTruthy()
    await act(async () => refused(new BusCommandError({ code: 'CONFLICT', message: 'no' })))
    act(() => void answerBack())
    expect(screen.queryByTestId(overlay)).toBeNull()
    vi.restoreAllMocks()
  })
})
