// ADR-0586 — a state that blocks the whole PC connection page: what `pageBlock` makes of each state word, and the page over the real peer store, the real
// `peers.*` commands, the real dialogs and main's popup (only the daemon call and the clipboard are fakes): the one line and its button, when it comes,
// what is off meanwhile and what stays, what a refusal `blocked` does, what was typed, the dialogs open then, and where the focus goes as the block ends.
// And the page while the daemon is not reached (ADR-0607), which is no block.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError } from '../../../api/agentClient'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { raised } from '../../../components/ui/testing/notices'
import { en } from '../../../i18n/en'
import { usePeerStore } from '../../../store/peerStore'
import { registrationOf } from '../leaveCheck'
import { SettingsPanelHost } from '../SettingsPanelHost'
import { CONNECT_WAIT_MS } from './AddPcDialog'
import ApprovalPopup from './ApprovalPopup'
import { useOpenedQuestion } from './openedQuestion'
import { pageBlock, type WayOut } from './pageBlock'
import PcConnectionTab from './PcConnectionTab'
import { click, daemon, isOff, later, pc, PC_ID, push, state as ready, type } from './testing/dialogFixtures'
import { focusCalls, WITHOUT_SCROLL } from './testing/focusCalls'

const NOW = Date.UTC(2026, 11, 7, 12, 0, 0)
const PHONE = 'f'.repeat(64)

const question = (kind: string, over: Partial<PeerStateRequest> = {}): PeerStateRequest => ({
  request: 'q1',
  kind,
  summary: '',
  agent_id: null,
  agent_name: null,
  origin: null,
  asked_at_ms: 0,
  expires_in_s: null,
  title: '',
  heading: `question ${kind}`,
  lines: [],
  popup: false,
  waits_for_ready: false,
  ...over,
})

/** A page with something in every group. */
const page = (over: Partial<PeerState> = {}): PeerState => {
  const s = ready()
  return {
    ...s,
    network: { ...s.network!, relay: 'https://relay.example.com', lan_name: 'desk' },
    pcs: [pc('offline')],
    knocks: [
      { id: 'c'.repeat(64), name: null, count: 1, last_at_ms: NOW },
      { id: 'e'.repeat(64), name: null, kind: 'phone', count: 1, last_at_ms: NOW },
    ],
    nearby: [{ id: 'd'.repeat(64), name: 'near', addresses: [], last_seen_ms: NOW }],
    phones: [{ id: PHONE, name: 'pixel', connected: false, last_connected_ms: null }],
    ...over,
  }
}
const changed = (over: Partial<PeerState> = {}) => page({ state: 'list_changed_outside', requests: [question('acceptList')], ...over })

/** The tab in its panel, with main's popup beside it. */
async function mount(s: PeerState) {
  push(s)
  render(
    <>
      <SettingsPanelHost slotId="s1">
        <PcConnectionTab />
      </SettingsPanelHost>
      <ApprovalPopup />
    </>,
  )
  await act(async () => {})
}
async function advance(ms: number) {
  await act(async () => {
    vi.advanceTimersByTime(ms)
  })
}
const line = () => screen.queryByTestId('pc-state-line')
const wayOut = () => screen.queryByTestId('pc-way-out')
const refuses = (code: string, args: Record<string, unknown>, message = 'the daemon says no') => () => {
  throw new BusCommandError({ code, message, args })
}
const blockedBy = (word: string) => refuses('CONFLICT', { reason: 'blocked', state: word })
const value = (testId: string) => (screen.getByTestId(testId) as HTMLInputElement).value
const sent = (name: string) => daemon.sent(client.peerCommand, name)

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
  useOpenedQuestion.setState({ opened: false })
})
afterEach(() => {
  cleanup()
  usePeerStore.getState().connection(true)
  window.location.hash = ''
  vi.useRealTimers()
})

describe('pageBlock', () => {
  it.each(['ready', 'no_identity'])('%s blocks nothing', word => {
    expect(pageBlock({ state: word, retrying: false })).toBeNull()
  })

  it.each<[string, WayOut | null]>([
    ['list_changed_outside', 'acceptList'],
    ['list_corrupt', 'acceptList'],
    ['adopt_or_fresh', 'adopt'],
    ['key_unreadable', 'newKey'],
    ['key_transient', null],
    ['identity_in_use', null],
    ['list_refused', null],
    ['unavailable', null],
    ['not_started', null],
    ['a_word_from_a_newer_daemon', null],
    ['constructor', null],
  ])('%s blocks, with the way out %s', (word, way) => {
    expect(pageBlock({ state: word, retrying: true })).toStrictEqual({ word, retrying: true, way })
  })
})

describe('the line', () => {
  it.each<[string, boolean, string, string | null]>([
    ['list_changed_outside', false, en.peers.stateListChangedOutside, en.pcLink.reviewList],
    ['list_corrupt', false, en.peers.stateListCorrupt, en.pcLink.reviewList],
    ['adopt_or_fresh', false, en.peers.stateAdoptOrFresh, en.pcLink.chooseId],
    ['key_unreadable', false, en.peers.stateKeyUnreadable, en.pcLink.makeNewKey],
    ['key_transient', true, en.peers.stateKeyTransient, null],
    ['identity_in_use', true, en.peers.stateIdentityInUse, null],
    ['list_refused', true, en.peers.stateListRetrying, null],
    ['list_refused', false, en.peers.stateListNewer, null],
    ['unavailable', false, en.peers.stateUnavailable, null],
    ['not_started', false, en.peers.stateNotStarted, null],
    ['new_word', false, en.peers.stateOther.replace('{word}', 'new_word'), null],
  ])('%s (retrying %s) is said once, at the top of This PC', async (word, retrying, text, button) => {
    await mount(page({ state: word, retrying, requests: [question('acceptList')] }))
    await advance(SHOW_AFTER_MS)
    expect(line()!.querySelector('[role="alert"]')!.textContent).toBe(text)
    expect(wayOut()?.textContent ?? null).toBe(button)
    expect(document.body.textContent!.split(text)).toHaveLength(2)
    expect(screen.getByTestId('pc-this').querySelector('.ui-settings-row')).toBe(line())
  })

  it.each([
    ['no_identity', en.peers.stateNoIdentity],
    ['adopt_or_fresh', en.peers.stateNoIdentity],
    ['key_unreadable', en.pcLink.idUnreadable],
    ['key_transient', en.pcLink.idUnreadable],
    ['unavailable', en.pcLink.idUnreadable],
    ['list_refused', en.peers.stateNoIdentity],
    // A PC with an ID reads it at every start.
    ['not_started', en.pcLink.idLoading],
    ['a_word_from_a_newer_daemon', undefined],
  ])('%s without an ID: its row says no ID yet only where there is none; [Copy] is off', async (word, text) => {
    await mount(page({ state: word, id: null }))
    expect(screen.queryByTestId('pc-no-id')?.textContent).toBe(text)
    // With nothing to say it is a row with a description all the same (ui-rules R57).
    expect(screen.getByTestId('pc-id-copy').closest('.ui-settings-row')!.hasAttribute('data-described')).toBe(true)
    expect(isOff(screen.getByTestId('pc-id-copy'))).toBe(true)
  })

  it('a state without a button brings line and grey only once it has lasted a second', async () => {
    await mount(page({ state: 'not_started' }))
    await advance(SHOW_AFTER_MS - 1)
    expect(line()).toBeNull()
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(false)
    await advance(1)
    expect(line()).not.toBeNull()
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
  })

  it('one that ends within the second shows nothing, and the next one waits a second of its own', async () => {
    await mount(page({ state: 'key_transient' }))
    await advance(SHOW_AFTER_MS - 1)
    push(page())
    push(page({ state: 'key_transient' }))
    await advance(SHOW_AFTER_MS - 1)
    expect(line()).toBeNull()
    await advance(1)
    expect(line()).not.toBeNull()
  })

  it('a page opened later, and another such state after it, show it at once', async () => {
    push(page({ state: 'not_started' }))
    await advance(SHOW_AFTER_MS)
    await mount(page({ state: 'not_started' }))
    expect(line()).not.toBeNull()
    push(page({ state: 'key_transient' }))
    expect(line()).not.toBeNull()
  })

  it('without a listed question its button is busy, and comes back with the question', async () => {
    await mount(changed({ requests: [] }))
    expect(wayOut()!.getAttribute('aria-busy')).toBe('true')
    await click(wayOut()!)
    push(changed())
    expect(wayOut()!.getAttribute('aria-busy')).toBeNull()
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })
})

const REFUSED = ['pc-switch', 'pc-name', 'pc-knock-add', 'pc-knock-ignore', 'phone-knock-add', 'phone-knock-ignore', 'pc-add', 'phone-access', 'phone-more', 'pc-method-lan', 'pc-method-relay', 'pc-relay-value', 'pc-method-direct', 'pc-port-value', 'pc-method-lookup', 'pc-lookup-value']

describe('what is off meanwhile', () => {
  it('everything the daemon refuses, its values readable and without a reason there; the ID, its [Copy], Copy ID and a new key stay', async () => {
    await mount(changed())
    expect(REFUSED.filter(id => !isOff(screen.getByTestId(id)))).toEqual([])
    expect([value('pc-name'), value('pc-relay-value')]).toEqual(['desk', 'https://relay.example.com'])
    expect(document.querySelectorAll('.ui-settings-error, .ui-field-error')).toHaveLength(0)
    expect(screen.queryByTestId('pc-others-why')).toBeNull()
    expect(screen.queryByTestId('pc-knocks-why')).toBeNull()
    expect(screen.getByTestId('pc-nearby-none').textContent).toBe(en.pcLink.nearbyBlocked)
    expect(isOff(screen.getByTestId('pc-id-copy'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-new-key'))).toBe(false)
    await click(screen.getByTestId('pc-more'))
    const items = [...document.querySelectorAll<HTMLElement>('[data-pc-menu-item]')]
    expect(items.map(el => [el.dataset.pcMenuItem, el.hasAttribute('data-pc-menu-disabled')])).toEqual([
      ['edit', true],
      ['copy-id', false],
      ['remove', true],
    ])
    push(page())
    expect(REFUSED.filter(id => isOff(screen.getByTestId(id)))).toEqual([])
  })

  it('what was typed goes with the block: the saved value shows, and neither leaving the page nor a later commit sends it', async () => {
    await mount(page())
    type(screen.getByTestId('pc-relay-value'), 'https://other.example.com')
    type(screen.getByTestId('pc-name'), 'study')
    push(changed())
    expect([value('pc-name'), value('pc-relay-value')]).toEqual(['desk', 'https://relay.example.com'])
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
    registrationOf('s1')!.commit()
    push(page())
    fireEvent.blur(screen.getByTestId('pc-relay-value'))
    registrationOf('s1')!.commit()
    await act(async () => {})
    expect(sent('peer.setNetwork')).toEqual([])
  })
})

// ADR-0607 decisions 1 · 2 · 3, ADR-0600 decision 2
describe('a daemon that is not reached', () => {
  /** As the event bus does: the questions go with the connection. */
  const connection = (up: boolean) =>
    act(() => {
      if (!up) usePeerStore.getState().dropRequests()
      usePeerStore.getState().connection(up)
    })
  const linked = () =>
    page({
      pcs: [pc('online', { last_connected_ms: NOW, route: 'direct', address_in_use: '10.0.0.5:47120' })],
      phones: [{ id: PHONE, name: 'pixel', connected: true, last_connected_ms: NOW }],
    })
  const states = () => [...document.querySelectorAll('[data-online]')].map(el => el.textContent)
  /** Every command is refused at once, as the client does without a connection. */
  const refuseAll = () => client.peerCommand.mockRejectedValue(new Error('not connected'))
  async function gone() {
    refuseAll()
    connection(false)
    await advance(SHOW_AFTER_MS)
  }

  it('nothing is off and the page adds no line; after a second nothing is connected', async () => {
    await mount(linked())
    expect(states()).toContain(en.pcLink.stateConnected)
    await gone()
    expect([...REFUSED, 'pc-new-key', 'pc-id-copy'].filter(id => isOff(screen.getByTestId(id)))).toEqual([])
    expect([line(), wayOut()]).toEqual([null, null])
    expect(within(screen.getByTestId('settings-pc-connection')).queryAllByRole('alert')).toEqual([])
    expect([screen.getByTestId('pc-state'), screen.getByTestId('phone-state')].map(el => el.textContent)).toEqual([en.pcLink.stateDisconnected, en.pcLink.stateDisconnected])
    await click(screen.getByTestId('pc-more'))
    expect(document.querySelectorAll('[data-pc-menu-item]')).toHaveLength(3)
    expect(document.querySelectorAll('[data-pc-menu-disabled]')).toHaveLength(0)
  })

  it('a switch pressed goes back and the popup says it in one sentence, however often it is pressed', async () => {
    await mount(page())
    await gone()
    const relay = () => screen.getByTestId('pc-method-relay').getAttribute('aria-checked')
    let refuse = () => {}
    client.peerCommand.mockImplementationOnce(() => new Promise((_resolve, reject) => (refuse = () => reject(new Error('not connected')))))
    await click(screen.getByTestId('pc-method-relay'))
    expect(relay()).toBe('true')
    await act(async () => refuse())
    expect(relay()).toBe('false')
    for (let i = 0; i < 4; i++) await click(screen.getByTestId('pc-method-relay'))
    expect(sent('peer.setNetwork')).toHaveLength(5)
    expect(relay()).toBe('false')
    expect(raised()).toEqual([en.ui.commandFailed])
    expect(document.querySelectorAll('.ui-settings-error, .ui-field-error')).toHaveLength(0)
  })

  it('a name typed and left stays, and the popup says it; nothing goes out later by itself', async () => {
    await mount(page())
    await gone()
    type(screen.getByTestId('pc-name'), 'study')
    fireEvent.blur(screen.getByTestId('pc-name'))
    await act(async () => {})
    expect(value('pc-name')).toBe('study')
    expect(screen.queryByTestId('pc-name-error')).toBeNull()
    expect(raised()).toEqual([en.ui.commandFailed])
    daemon.install(client.peerCommand)
    connection(true)
    push(page())
    await act(async () => {})
    expect(sent('peer.setNetwork')).toHaveLength(1)
    expect(value('pc-name')).toBe('study')
    fireEvent.keyDown(screen.getByTestId('pc-name'), { key: 'Enter' })
    await act(async () => {})
    expect(sent('peer.setNetwork')).toEqual([{ lan_name: 'study' }, { lan_name: 'study' }])
    expect(raised()).toEqual([])
  })

  // Only this read makes the ID of a PC that has none (ADR-0389 d3).
  it('a page opened then reads the list once the daemon is back, and not before', async () => {
    usePeerStore.setState({ state: null })
    await gone()
    render(<PcConnectionTab />)
    await act(async () => {})
    expect(screen.getByTestId('settings-pc-connection').textContent).toBe(en.peers.readFailed)
    expect(sent('peer.list')).toHaveLength(1)
    daemon.install(client.peerCommand)
    daemon.listed = page()
    connection(true)
    await act(async () => {})
    expect(sent('peer.list')).toHaveLength(2)
    expect(value('pc-name')).toBe('desk')
  })

  it('a refused [Ignore] is said in the popup too', async () => {
    await mount(page())
    await gone()
    await click(screen.getByTestId('pc-knock-ignore'))
    expect(raised()).toEqual([en.ui.commandFailed])
  })

  // ui-rules R56
  it('the row of a phone does not hold the last time it had', async () => {
    const s = linked()
    await mount({ ...s, phones: [{ ...s.phones![0], connected: false, last_connected_ms: NOW - 3 * 3_600_000 }] })
    await gone()
    expect(document.querySelector('[data-phone]')!.textContent).toBe(`pixel${en.pcLink.stateDisconnected}`)
  })

  it('an endpoint that failed is not said to have, at either switch, until the daemon says so again', async () => {
    const down = page({ endpoint: 'error', endpoint_error: 'bind failed', endpoint_reason: { reason: 'port_in_use', port: 47120 }, phone_access: true })
    await mount(down)
    const said = () => ['pc-switch-line', 'phone-access-line'].map(id => screen.getByTestId(id).textContent)
    const failure = en.pcLink.endpointPortInUse.replace('{port}', '47120')
    expect(said()).toEqual([failure, failure])
    await gone()
    expect(said()).toEqual([en.pcLink.switchHow, en.phones.accessExposes])
    connection(true)
    expect(said()).toEqual([en.pcLink.switchHow, en.phones.accessExposes])
    push(down)
    expect(said()).toEqual([failure, failure])
  })

  it('what the PCs are is back with the next state', async () => {
    await mount(linked())
    await gone()
    connection(true)
    push(linked())
    expect(screen.getByTestId('pc-state').textContent).toBe(en.pcLink.stateConnected)
  })

  it('a typed value that was not sent yet stays', async () => {
    await mount(page())
    type(screen.getByTestId('pc-relay-value'), 'https://other.example.com')
    await gone()
    expect(value('pc-relay-value')).toBe('https://other.example.com')
    connection(true)
    expect(value('pc-relay-value')).toBe('https://other.example.com')
  })

  it('a state of the daemon that blocks the page keeps its line, its button and the focus on it', async () => {
    await mount(changed())
    wayOut()!.focus()
    await gone()
    expect(line()).not.toBeNull()
    expect(document.activeElement).toBe(wayOut())
  })

  it.each([
    ['[Review…]', () => changed(), en.pcLink.reviewList],
    ['[Choose ID…]', () => page({ state: 'adopt_or_fresh', requests: [question('adopt')] }), en.pcLink.chooseId],
  ])('%s of a blocked page looks and presses as always, and a press fails; with the question back it opens it', async (_name, blocked, label) => {
    await mount(blocked())
    for (const wait of [0, SHOW_AFTER_MS]) {
      connection(false)
      await advance(wait)
      expect([wayOut()!.textContent, isOff(wayOut()!), wayOut()!.getAttribute('aria-busy')]).toEqual([label, false, null])
    }
    expect(raised()).toEqual([])
    await click(wayOut()!)
    expect(raised()).toEqual([en.ui.commandFailed])
    expect(screen.queryByRole('alertdialog')).toBeNull()
    connection(true)
    push(blocked())
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await click(wayOut()!)
    expect(screen.getByRole('alertdialog')).toBeTruthy()
  })

  it('a page without a state keeps its one line of text', async () => {
    daemon.listed = null as never
    usePeerStore.setState({ state: null })
    await gone()
    render(<PcConnectionTab />)
    expect(screen.getByTestId('settings-pc-connection').textContent).toBe(en.peers.loading)
  })

  it.each([
    ['Edit', async () => {
      await click(screen.getByTestId('pc-more'))
      await click(document.querySelector<HTMLElement>('[data-pc-menu-item="edit"]')!)
      type(screen.getByTestId('pc-edit-name'), 'kitchen')
    }, 'pc-edit-save'],
    ['a Remove', async () => {
      await click(screen.getByTestId('pc-more'))
      await click(document.querySelector<HTMLElement>('[data-pc-menu-item="remove"]')!)
    }, 'pc-remove-confirm'],
    ['a new key', () => click(screen.getByTestId('pc-new-key')), 'pc-new-key-confirm'],
    ['a new key asked for at the line of the block', async () => {
      push(page({ state: 'key_unreadable' }))
      await click(wayOut()!)
    }, 'pc-new-key-confirm'],
    ['a phone that asks', () => click(screen.getByTestId('phone-knock-add')), 'phone-add-submit'],
    ['another PC', async () => {
      await click(screen.getByTestId('pc-add'))
      type(screen.getByTestId('pc-add-id'), '9'.repeat(64))
    }, 'pc-add-submit'],
  ] as const)('a dialog opens and works, and says itself that it failed: %s', async (_name, open, main) => {
    await mount(linked())
    await gone()
    await open()
    await advance(SHOW_AFTER_MS)
    expect(screen.queryByTestId('dialog-blocked')).toBeNull()
    expect(isOff(screen.getByTestId(main))).toBe(false)
    await click(screen.getByTestId(main))
    const dialog = screen.queryByRole('dialog') ?? screen.getByRole('alertdialog')
    expect(within(dialog).getAllByRole('status').map(el => el.textContent)).toContain(en.ui.commandFailed)
    expect(raised()).toEqual([])
  })

  it('the Edit dialog says no way in use, and no last time', async () => {
    await mount(linked())
    await click(screen.getByTestId('pc-more'))
    await click(document.querySelector<HTMLElement>('[data-pc-menu-item="edit"]')!)
    expect(screen.getByTestId('pc-edit-route')).toBeTruthy()
    await gone()
    expect(screen.getByTestId('pc-edit-state').textContent).toBe(en.pcLink.stateDisconnected)
    expect(screen.queryByTestId('pc-edit-route')).toBeNull()
    expect(screen.queryByTestId('pc-edit-address-in-use')).toBeNull()
  })

  it('Add PC, waiting for the new PC: it does not say that this one did not answer', async () => {
    const id = '9'.repeat(64)
    daemon.answers['peer.add'] = () => ({ outcome: 'applied', request: null, message: 'm', entry: 'e1' })
    await mount(page())
    await click(screen.getByTestId('pc-add'))
    type(screen.getByTestId('pc-add-id'), id)
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    await gone()
    expect(screen.queryByTestId('dialog-blocked')).toBeNull()
    await advance(CONNECT_WAIT_MS)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    connection(true)
    await advance(CONNECT_WAIT_MS)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
  })

  it('[Cancel adding] then is refused in the dialog', async () => {
    daemon.answers['peer.add'] = () => ({ outcome: 'applied', request: null, message: 'm', entry: 'e1' })
    await mount(page())
    await click(screen.getByTestId('pc-add'))
    type(screen.getByTestId('pc-add-id'), '9'.repeat(64))
    await click(screen.getByTestId('pc-add-submit'))
    await gone()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(within(screen.getByRole('dialog')).getByRole('status').textContent).toBe(en.ui.commandFailed)
    expect(raised()).toEqual([])
  })

  it('Add PC does not say why no PC can link: what was known of it is old', async () => {
    await mount(page({ endpoint: 'error', endpoint_error: 'bind failed' }))
    await click(screen.getByTestId('pc-add'))
    expect(screen.getByTestId('pc-add-not-linking')).toBeTruthy()
    await gone()
    expect(screen.queryByTestId('pc-add-not-linking')).toBeNull()
  })
})

describe('a refusal `blocked`', () => {
  it('with no block on the page the popup says it, and nothing at the control; as the line comes the saved value is back', async () => {
    daemon.answers['peer.setNetwork'] = blockedBy('key_transient')
    await mount(page())
    type(screen.getByTestId('pc-relay-value'), 'https://other.example.com')
    fireEvent.blur(screen.getByTestId('pc-relay-value'))
    await act(async () => {})
    expect(screen.queryByTestId('pc-relay-value-error')).toBeNull()
    expect(raised()).toEqual([en.ui.commandFailed])
    expect(value('pc-relay-value')).toBe('https://other.example.com')
    push(page({ state: 'key_transient', retrying: true }))
    await advance(SHOW_AFTER_MS)
    expect(value('pc-relay-value')).toBe('https://relay.example.com')
  })

  it.each([
    ['a switch', 'peer.setNetwork', 'pc-method-direct'],
    ['[Ignore]', 'peer.ignore', 'pc-knock-ignore'],
  ])('one that comes while the line stands draws nothing at its control: %s', async (_name, command, button) => {
    await mount(page())
    const answer = later<never>()
    const refusal = new BusCommandError({ code: 'CONFLICT', message: 'no', args: { reason: 'blocked', state: 'list_changed_outside' } })
    daemon.answers[command] = () => answer.promise.then(() => Promise.reject(refusal))
    await click(screen.getByTestId(button))
    push(changed())
    await act(async () => answer.resolve(undefined as never))
    push(page())
    expect(document.querySelectorAll('.ui-settings-error, .ui-field-error')).toHaveLength(0)
    expect(document.body.textContent).not.toContain(en.peers.stateListChangedOutside)
    expect(raised()).toEqual([en.ui.commandFailed])
  })
})

describe('the way out', () => {
  it('the button opens the question in the popup\'s dialog; accepted, the block ends and the focus is on [Copy]', async () => {
    await mount(changed())
    wayOut()!.focus()
    await click(wayOut()!)
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('heading').textContent).toBe('question acceptList')
    daemon.listed = page()
    await click(within(dialog).getByTestId('peers-accept'))
    push(page())
    await act(async () => {})
    expect(sent('peer.approve')).toEqual([{ request: 'q1' }])
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-id-copy'))
  })

  it('[Cancel] gives the focus back to the button', async () => {
    await mount(changed())
    wayOut()!.focus()
    await click(wayOut()!)
    await click(screen.getByTestId('peers-question-close'))
    expect(document.activeElement).toBe(wayOut())
  })

  it('a block that ends elsewhere with the focus on the button hands it to [Copy]', async () => {
    await mount(changed())
    wayOut()!.focus()
    // Nothing was pressed, so the page does not scroll.
    expect(focusCalls(() => push(page()))).toEqual(WITHOUT_SCROLL)
    expect(document.activeElement).toBe(screen.getByTestId('pc-id-copy'))
  })

  it('a key that cannot be read opens the confirm of a new one, which goes when the key can be read again', async () => {
    await mount(page({ state: 'key_unreadable', id: null }))
    wayOut()!.focus()
    await click(wayOut()!)
    expect(screen.getByRole('alertdialog').textContent).toContain(en.pcLink.newKeyTitle)
    push(page())
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await act(async () => {})
    expect(document.activeElement).toBe(screen.getByTestId('pc-id-copy'))
    expect(sent('peer.regenerateKey')).toEqual([])
  })

  it('two such pages side by side in a window of their own show one dialog', async () => {
    window.location.hash = '#/popup?window=w2'
    push(changed())
    render(
      <>
        <PcConnectionTab />
        <PcConnectionTab />
        <ApprovalPopup openedOnly />
      </>,
    )
    await act(async () => {})
    await click(screen.getAllByTestId('pc-way-out')[0])
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1)
  })
})

describe('a dialog open when the block begins', () => {
  const said = () => screen.getByTestId('dialog-blocked').textContent

  it('Edit keeps what was typed, its [Save] is off and the block stands in its error line; then it goes on', async () => {
    await mount(page())
    await click(screen.getByTestId('pc-more'))
    await click(document.querySelector<HTMLElement>('[data-pc-menu-item="edit"]')!)
    type(screen.getByTestId('pc-edit-name'), 'kitchen')
    push(changed())
    expect(value('pc-edit-name')).toBe('kitchen')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    expect(isOff(screen.getByTestId('pc-edit-name'))).toBe(false)
    expect(said()).toBe(en.peers.stateListChangedOutside)
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([])
    push(page())
    expect(screen.queryByTestId('dialog-blocked')).toBeNull()
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(false)
  })

  it('Add PC keeps the ID and does not say to turn the switch on', async () => {
    await mount(page())
    await click(screen.getByTestId('pc-add'))
    type(screen.getByTestId('pc-add-id'), 'e'.repeat(64))
    push(changed({ endpoint: 'off' }))
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    expect(value('pc-add-id').replace(/ /g, '')).toBe('e'.repeat(64))
    expect(screen.queryByTestId('pc-add-not-linking')).toBeNull()
    expect(said()).toBe(en.peers.stateListChangedOutside)
  })

  it('the confirm of a Remove', async () => {
    await mount(page())
    await click(screen.getByTestId('pc-more'))
    await click(document.querySelector<HTMLElement>('[data-pc-menu-item="remove"]')!)
    push(changed())
    expect(isOff(screen.getByTestId('pc-remove-confirm'))).toBe(true)
    expect(isOff(screen.getByTestId('pc-remove-cancel'))).toBe(false)
    expect(said()).toBe(en.peers.stateListChangedOutside)
  })
})

describe('refusals in the page\'s own words (ADR-0586 decision 4)', () => {
  const bad = (field: string) => refuses('INVALID_ARGUMENT', { reason: 'bad_value', field })

  it.each([
    // '' = no width of its own: it takes the rest of its line (`uiParts.test.tsx`).
    ['pc-relay-value', 'relay', 'ftp://x', en.pcLink.badServer, ''],
    ['pc-lookup-value', 'address_lookup', 'ftp://x', en.pcLink.badServer, ''],
    ['pc-port-value', 'port', '99999', en.pcLink.badPort, '0 1 120px'],
  ])('%s: what the value has to be stands under it, its help line above, and no popup; the text and the width stay', async (testId, field, text, words, flex) => {
    daemon.answers['peer.setNetwork'] = bad(field)
    await mount(page())
    const width = () => screen.getByTestId(testId).closest<HTMLElement>('.ui-settings-field-input')!.style.flex
    expect(width()).toBe(flex)
    type(screen.getByTestId(testId), text)
    fireEvent.blur(screen.getByTestId(testId))
    await act(async () => {})
    const alert = screen.getByRole('alert')
    const help = screen.getByTestId(`${testId}-help`)
    const input = screen.getByTestId(testId)
    expect(alert.textContent).toBe(words)
    expect(raised()).toEqual([])
    expect([value(testId), input.getAttribute('aria-invalid'), width()]).toEqual([text, 'true', flex])
    expect(input.getAttribute('aria-describedby')!.split(' ')).toEqual([help.id, alert.id])
    expect([help, alert].map(el => (input.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_PRECEDING ? 'above' : 'under'))).toEqual(['above', 'under'])
    type(input, '')
    expect(screen.queryByRole('alert')).toBeNull()
    expect(input.getAttribute('aria-describedby')).toBe(help.id)
  })

  it('a save that failed is the app\'s sentence, without the daemon\'s words', async () => {
    daemon.answers['peer.setNetwork'] = refuses('CONFLICT', { reason: 'list_not_writable' }, 'peers.json is read-only')
    await mount(page())
    await click(screen.getByTestId('pc-method-direct'))
    expect(screen.queryByRole('alert')).toBeNull()
    expect(raised()).toEqual([en.ui.commandFailed])
    expect(document.body.textContent).not.toContain('peers.json')
  })

  it.each([
    ['a refused address', { reason: 'bad_server', field: 'relay' }, en.pcLink.endpointBadServer.replace('{field}', en.pcLink.methodRelay)],
    ['a port in use', { reason: 'port_in_use', port: 47120 }, en.pcLink.endpointPortInUse.replace('{port}', '47120')],
    ['a cause it does not know', null, en.pcLink.endpointFailed],
  ])('%s of the endpoint is said at both switches', async (_name, endpoint_reason, words) => {
    await mount(page({ endpoint: 'error', endpoint_error: 'bind failed', endpoint_reason, phone_access: true }))
    expect(['pc-switch-line', 'phone-access-line'].map(id => within(screen.getByTestId(id)).getByRole('alert').textContent)).toEqual([words, words])
  })

  it('the address of the Edit dialog: at its field, and after a rename in the same Save that the name was saved', async () => {
    const direct = (name: string) => {
      const s = page({ pcs: [pc('offline', { name })] })
      return { ...s, network: { ...s.network!, direct: true } }
    }
    daemon.answers['peer.edit'] = args => {
      if ('address' in args) return bad('address')()
      daemon.listed = direct('kitchen')
      return {}
    }
    await mount(direct('office'))
    await click(within(document.querySelector<HTMLElement>(`[data-pc="${PC_ID}"]`)!).getByTestId('pc-more'))
    await click(document.querySelector<HTMLElement>('[data-pc-menu-item="edit"]')!)
    type(screen.getByTestId('pc-edit-name'), 'kitchen')
    type(screen.getByTestId('pc-edit-address'), 'nowhere')
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByTestId('pc-edit-address-error').textContent).toBe(en.pcLink.badAddress)
    expect(value('pc-edit-address')).toBe('nowhere')
    expect(screen.getByRole('dialog').textContent).toContain(en.pcLink.refusedSetAddressAfterRename)
    expect(screen.getByRole('dialog').textContent).not.toContain('the daemon says no')
  })
})
