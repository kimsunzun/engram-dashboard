// PcConnectionTab (ADR-0463 · ADR-0506 · ADR-0548) — the PC connection tab over the real peer store and the real `peers.*` commands; only
// the daemon call and the dialog seam are fakes. Measures: the section order, the settings controls that each send on their own (the switch,
// the Name, a connection method with its value) and how the switch waits for the Name and the values of the methods that are on, the panel's registration a
// leave reads (`../leaveCheck`), the request cards and the system questions with the answered placeholder and the place an answered card
// keeps, every button acting on its first press (ADR-0547), the turn-on hint, the rows of the other PCs with their ⋮ menu, of PCs nearby and
// of PCs asking to connect, the new-ID-key confirm (Cancel by default, Enter cancels), the language switch, the
// store's rule that a late read does not overwrite a newer broadcast, and each control's lock group while it waits for the daemon (no
// answer = the fake client rejecting with `CommandDeadlineError`, the client deadline's own error), a PC's Remove from its row — its
// confirm, the per-row guard and where its outcome shows (the confirm, the Other PCs section line) — and what the store's read() comes to.
// The send rules themselves: `../settingSender.test.ts`.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { useLayoutEffect } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { BusCommandError, CommandDeadlineError } from '../../../api/agentClient'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

// The add and edit dialogs are measured by their own tests (`AddPcDialog.test`, `EditPcDialog.test`) — the seam records what the tab
// asked for.
const dialogs = vi.hoisted(() => ({ requests: [] as unknown[] }))
// The confirm pauses the shortcut dispatcher while it is open.
const keys = vi.hoisted(() => ({ paused: [] as boolean[] }))
vi.mock('../../../commands/keybindings', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../commands/keybindings')>()),
  pauseKeybindings: () => {
    keys.paused.push(true)
    return () => keys.paused.push(false)
  },
}))

vi.mock('./PcDialogs', () => ({
  PcDialogHost: ({ request }: { request: unknown }) => {
    if (request !== null) dialogs.requests.push(request)
    return null
  },
}))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { setLanguage, t } from '../../../i18n'
import { en } from '../../../i18n/en'
import { ko } from '../../../i18n/ko'
import { usePeerStore } from '../../../store/peerStore'
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { askedLeave, confirmLeave, registrationOf } from '../leaveCheck'
import { SettingsPanelHost } from '../SettingsPanelHost'
import LeavePrompt from '../LeavePrompt'
import PcConnectionTab from './PcConnectionTab'
import { MAX_NAME_BYTES } from './pcName'
import { ANSWERED_MS, groupId, HOLD_MS } from './peerUi'
import { ago } from './rowParts'

const MY_ID = 'a'.repeat(64)
const PC_ID = 'b'.repeat(56) + '12345678'
const NEAR_ID = 'c'.repeat(56) + '4e0a4e0a'
/** A right-to-left override and markup — must come out as plain, isolated text. */
const HOSTILE = String.fromCodePoint(0x202e) + 'evil<img src=x onerror=alert(1)>'
const NOW = Date.UTC(2026, 11, 7, 12, 0, 0)

function state(over: Partial<PeerState> = {}): PeerState {
  return {
    state: 'ready',
    retrying: false,
    reason: null,
    id: MY_ID,
    addresses: [],
    network: {
      enabled: true,
      lan: true,
      relay_on: false,
      relay: 'default',
      direct: false,
      port: null,
      listen_port: 47120,
      lookup_on: false,
      address_lookup: 'default',
      lan_name: null,
    },
    name: 'DESKTOP-1',
    endpoint: 'up',
    endpoint_error: null,
    endpoint_reason: null,
    pcs: [],
    knocks: [],
    nearby: [],
    requests: [],
    actions: [],
    ...over,
  }
}

/** A fresh install: the switch and every method off, the peer link down (ADR-0463 d1). */
function fresh(): PeerState {
  const s = state({ endpoint: 'off' })
  return { ...s, network: { ...s.network!, enabled: false, lan: false } }
}

function pc(online: string, over: Partial<PeerState['pcs'][number]> = {}): PeerState['pcs'][number] {
  return { id: PC_ID, name: 'office', address: null, online, warning: null, directory: 'unknown', agents: [], last_connected_ms: null, ...over }
}

function request(kind: string, over: Partial<PeerState['requests'][number]> = {}): PeerState['requests'][number] {
  return {
    request: 'r1',
    kind,
    summary: 'summary',
    agent_id: '6f1c2a90-0000-4000-8000-000000000001',
    agent_name: '"builder"',
    origin: null,
    asked_at_ms: 0,
    expires_in_s: 100,
    title: 'Engram — approval needed',
    heading: 'Allow agent “builder” to add PC “office”?',
    lines: [`PC ID: ${groupId(PC_ID)}`, '', 'Approving adds it.'],
    popup: false,
    waits_for_ready: false,
    ...over,
  }
}

/** The tab as the settings slot mounts it. */
const Panel = () => (
  <SettingsPanelHost slotId="s1">
    <PcConnectionTab />
  </SettingsPanelHost>
)

async function mount(s: PeerState) {
  client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? s : {}))
  // The settings slot's panel scrolls the tab.
  render(
    <div data-testid="panel" style={{ overflow: 'auto' }}>
      <Panel />
    </div>,
  )
  await act(async () => {})
}

/** A pushed state, as the store receives it. */
function push(s: PeerState) {
  act(() => usePeerStore.getState().receive(s))
}

async function click(el: HTMLElement) {
  fireEvent.click(el)
  await act(async () => {})
}

/**
 * A mouse press as a browser makes it: unless the mousedown is cancelled, its default moves the focus — to the focusable element
 * under the pointer, else to the body. `fireEvent.mouseDown` alone runs no default.
 */
function browserMouseDown(el: HTMLElement) {
  if (!fireEvent.mouseDown(el)) return
  const target = el.closest<HTMLElement>('button, input, a, [tabindex]')
  if (target) target.focus()
  else (document.activeElement as HTMLElement | null)?.blur()
}

const knock = (id: string, over: Partial<PeerState['knocks'][number]> = {}): PeerState['knocks'][number] => ({
  id,
  name: null,
  count: 1,
  last_at_ms: NOW,
  ...over,
})
const cardOf = (id: string) => document.querySelector(`[data-request="${id}"]`) as HTMLElement
const knockOf = (id: string) => document.querySelector(`[data-knock="${id}"]`) as HTMLElement
const sent = (name: string) => client.peerCommand.mock.calls.filter(([n]) => n === name)
const noAnswer = (name: string) => new CommandDeadlineError(name, 10_000)
const notFound = () => new BusCommandError({ code: 'NOT_FOUND', message: 'nothing there' })

/** `peer.list` answers `s`; each `name` call waits until the returned function settles the latest one. */
function holdCommand(s: PeerState, name: string) {
  let settle: (r: { ok: unknown } | { error: unknown }) => void = () => {}
  client.peerCommand.mockImplementation((n: string) =>
    n === name
      ? new Promise((resolve, reject) => (settle = r => ('ok' in r ? resolve(r.ok) : reject(r.error))))
      : Promise.resolve(n === 'peer.list' ? s : {}),
  )
  return (r: { ok: unknown } | { error: unknown }) =>
    act(async () => {
      settle(r)
    })
}

async function advance(ms: number) {
  await act(async () => {
    vi.advanceTimersByTime(ms)
  })
}

const method = (id: string) => screen.getByTestId(`pc-method-${id}`)
const isOn = (el: HTMLElement) => el.getAttribute('aria-checked') === 'true'
const value = (testId: string) => (screen.getByTestId(testId) as HTMLInputElement).value
const type = (testId: string, text: string) => fireEvent.change(screen.getByTestId(testId), { target: { value: text } })
const enterIn = (testId: string) => fireEvent.keyDown(screen.getByTestId(testId), { key: 'Enter' })
const settled = () => act(async () => {})
const lastDialog = () => dialogs.requests[dialogs.requests.length - 1]
const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'
const sectionOrder = () =>
  Array.from(document.querySelectorAll('[data-testid="settings-pc-connection"] > [data-testid]')).map(el => el.getAttribute('data-testid'))

/** Opens the ⋮ menu of a PC's row and presses one of its items. */
async function rowAction(action: 'edit' | 'copy-id' | 'remove', id: string = PC_ID) {
  await click(within(document.querySelector<HTMLElement>(`[data-pc="${id}"]`)!).getByTestId('pc-more'))
  const item = document.querySelector<HTMLElement>(`[data-pc-menu-item="${action}"]`)!
  await click(item)
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  dialogs.requests.length = 0
  keys.paused.length = 0
  usePeerStore.setState({ state: null, broadcasts: 0, readFailed: false })
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  setLanguage('en')
})

describe('layout', () => {
  // ui-rules R31
  it('reads peer.list on mount and shows the sections in order — the asking sections, only while something waits, right under the switch', async () => {
    await mount(state())
    expect(client.peerCommand).toHaveBeenCalledWith('peer.list', { agents: false })
    const lists = ['pc-others', 'pc-nearby', 'phones', 'pc-methods']
    expect(sectionOrder()).toEqual(['pc-switch-section', 'pc-this', ...lists])
    push(state({ requests: [request('add')], knocks: [knock(PC_ID)] }))
    expect(sectionOrder()).toEqual(['pc-switch-section', 'pc-knocks', 'pc-requests', 'pc-this', ...lists])
    expect(screen.getByRole('region', { name: t('pcLink.requests') })).toBeTruthy()
    expect(screen.getByRole('region', { name: t('pcLink.knocks') })).toBeTruthy()
    // Make a new ID key sits in This PC.
    expect(within(screen.getByTestId('pc-this')).getByTestId('pc-new-key')).toBeTruthy()
  })

  it('text from outside is text inside an isolated <bdi>, never markup', async () => {
    await mount(state({ pcs: [pc('online', { name: HOSTILE })], nearby: [{ id: NEAR_ID, name: HOSTILE, addresses: [], last_seen_ms: 0 }] }))
    expect(document.querySelector('img')).toBeNull()
    const hostile = Array.from(document.querySelectorAll('bdi[data-outside]')).filter(el => el.textContent === HOSTILE)
    expect(hostile).toHaveLength(2)
  })

  it('every PC connection string has its Korean twin', () => {
    expect(Object.keys(ko.pcLink).sort()).toEqual(Object.keys(en.pcLink).sort())
  })

  it('a language switch re-words the tab without a reload', async () => {
    await mount(state())
    expect(screen.getByRole('switch', { name: en.pcLink.switch })).toBeTruthy()
    act(() => {
      setLanguage('ko')
    })
    expect(screen.getByRole('switch', { name: ko.pcLink.switch })).toBeTruthy()
    expect(screen.getByRole('region', { name: ko.pcLink.methods })).toBeTruthy()
  })
})

/** Everything that used to hold the buttons (T-302): the page scrolls, the window is resized, gets the focus or is shown, the language changes, a line appears. */
function everythingMoves() {
  act(() => {
    screen.getByTestId('panel').dispatchEvent(new Event('scroll'))
    window.dispatchEvent(new Event('resize'))
    window.dispatchEvent(new Event('focus'))
    document.dispatchEvent(new Event('visibilitychange'))
    setLanguage('ko')
    usePeerStore.setState({ readFailed: true })
  })
}

/** What the switch sends on a page that shows relay, direct and lookup off: them named so, `lan` left to the daemon's rule. */
const ONLY_THE_SWITCH = { enabled: true, relay_on: false, direct: false, lookup_on: false, lan_name: 'default' }

describe('the switch', () => {
  // ADR-0547
  it('turning it on, and turning a method on, act on the first press — also right after everything moved', async () => {
    await mount(fresh())
    everythingMoves()
    await click(method('lan'))
    everythingMoves()
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork').map(c => c[1])).toEqual([{ lan: true }, ONLY_THE_SWITCH])
  })

  it('a fresh install shows the switch and all four methods off, and the turn-on hint', async () => {
    await mount(fresh())
    expect(isOn(screen.getByRole('switch', { name: t('pcLink.switch') }))).toBe(false)
    for (const id of ['lan', 'relay', 'direct', 'lookup']) expect(isOn(method(id))).toBe(false)
    expect(screen.getByTestId('pc-turn-on-hint').textContent).toBe(t('pcLink.turnOnHint'))
  })

  it('the switch turns the peer link on and off through peers.setNetwork --enabled — that Local network goes with it is the daemon\'s', async () => {
    await mount(fresh())
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', ONLY_THE_SWITCH]])
    client.peerCommand.mockClear()
    push(state())
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { enabled: false }]])
  })

  it('its description says what it is for and that both ways are chosen under Connection methods', async () => {
    await mount(fresh())
    const described = document.getElementById(screen.getByTestId('pc-switch').getAttribute('aria-describedby')!)!
    expect(described.textContent).toBe(t('pcLink.switchLine') + t('pcLink.switchHow'))
  })

  // ADR-0548 decision 3: it never starts a method the screen does not show, nor with another value.
  describe('goes on only with what the screen shows, once that landed', () => {
    const relayOn = (over: Partial<NonNullable<PeerState['network']>> = {}) => {
      const s = fresh()
      return { ...s, network: { ...s.network!, relay_on: true, relay: 'https://a.relay', ...over } }
    }
    const press = () => click(screen.getByTestId('pc-switch'))
    const enabling = () => sent('peer.setNetwork').filter(c => c[1].enabled === true)
    const line = () => screen.queryByTestId('pc-switch-row-error')?.textContent ?? null
    const refusal = (message = 'relay: not a URL') => new BusCommandError({ code: 'INVALID_ARGUMENT', message })
    /** A refusal that says nothing about the value. */
    const notSaved = () => new BusCommandError({ code: 'INTERNAL', message: 'not saved' })

    /** Every `peer.setNetwork` waits; `answer(i, …)` settles the i-th. */
    function holdEach(s: PeerState) {
      const waiting: Array<{ resolve: (v: unknown) => void; reject: (e: unknown) => void }> = []
      client.peerCommand.mockImplementation((n: string) =>
        n === 'peer.setNetwork' ? new Promise((resolve, reject) => waiting.push({ resolve, reject })) : Promise.resolve(n === 'peer.list' ? s : {}),
      )
      return (i: number, r: { ok: true } | { error: unknown }) => act(async () => ('ok' in r ? waiting[i].resolve({}) : waiting[i].reject(r.error)))
    }

    it('names relay, direct and lookup as shown, with the value of each that is on — whatever another window changed meanwhile — and leaves Local network out', async () => {
      await mount(relayOn({ direct: true, port: 47200, address_lookup: 'https://off.lookup' }))
      await press()
      expect(sent('peer.setNetwork')).toEqual([
        ['peer.setNetwork', { enabled: true, relay_on: true, relay: 'https://a.relay', direct: true, port: '47200', lookup_on: false, lan_name: 'default' }],
      ])
    })

    it('a value still typed goes first, then the switch with it', async () => {
      await mount(relayOn())
      type('pc-relay-value', 'https://b.relay')
      const answer = holdEach(relayOn())
      await press()
      expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay: 'https://b.relay' }]])
      await answer(0, { ok: true })
      expect(enabling()).toEqual([['peer.setNetwork', { enabled: true, relay_on: true, relay: 'https://b.relay', direct: false, lookup_on: false, lan_name: 'default' }]])
    })

    it('pressed off again while it waits: on is never sent', async () => {
      await mount(relayOn())
      type('pc-relay-value', 'https://b.relay')
      const answer = holdEach(relayOn())
      await press()
      await press()
      await answer(0, { ok: true })
      expect(enabling()).toEqual([])
      expect(sent('peer.setNetwork')[1]).toEqual(['peer.setNetwork', { enabled: false }])
    })

    it('the page going while it waits: on is never sent', async () => {
      const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
      await mount(relayOn())
      type('pc-relay-value', 'https://b.relay')
      const answer = holdEach(relayOn())
      await press()
      cleanup()
      await answer(0, { ok: true })
      expect(enabling()).toEqual([])
      expect(warn).toHaveBeenCalledWith(expect.stringContaining('[pcLink] the switch was not turned on'))
      warn.mockRestore()
    })

    it.each([
      ['refused', () => new BusCommandError({ code: 'INTERNAL', message: 'not saved' })],
      ['not answered', () => noAnswer('peer.setNetwork')],
    ] as const)('a method switched off whose off is %s holds it: that method would start', async (_name, error) => {
      await mount(relayOn())
      const answer = holdEach(relayOn())
      await click(method('relay'))
      await press()
      expect(enabling()).toEqual([])
      await answer(0, { error: error() })
      expect(enabling()).toEqual([])
      expect(isOn(screen.getByTestId('pc-switch'))).toBe(false)
      const printed = t('pcLink.switchNotConfirmed', { field: t('pcLink.methodRelay') })
      expect(line()).toBe(printed)
      // The second click of a double click has not read it.
      await press()
      expect(enabling()).toEqual([])
      expect(line()).toBe(printed)
      // As the line says: checked there — on again, as the daemon has it — then turned on.
      await advance(HOLD_MS)
      expect(isOn(method('relay'))).toBe(true)
      await press()
      expect(enabling()).toEqual([['peer.setNetwork', { enabled: true, relay_on: true, relay: 'https://a.relay', direct: false, lookup_on: false, lan_name: 'default' }]])
      await answer(1, { ok: true })
      push({ ...relayOn(), network: { ...relayOn().network, enabled: true } })
      expect(isOn(screen.getByTestId('pc-switch'))).toBe(true)
      expect(line()).toBeNull()
    })

    // ADR-0548 decision 5: Local network goes on with the switch whatever its own switch shows, so a failed press of it changes nothing.
    //   Its own line stays only while the state is not what that press asked for.
    it.each([
      ['on', fresh, false],
      ['off', () => ({ ...fresh(), network: { ...fresh().network!, lan: true } }), true],
    ] as const)('Local network whose switching %s did not land does not hold it', async (_name, of, lineStays) => {
      const lanLine = () => document.querySelector('[data-method="lan"] [role="alert"]')?.textContent ?? null
      const printed = `${t('pcLink.refusedSetting')} ${t('pcLink.refusalTryAgain')} not saved`
      await mount(of())
      const answer = holdEach(of())
      await click(method('lan'))
      await press()
      expect(enabling()).toEqual([])
      await answer(0, { error: notSaved() })
      expect(enabling()).toEqual([['peer.setNetwork', ONLY_THE_SWITCH]])
      expect(line()).toBeNull()
      expect(lanLine()).toBe(printed)
      await answer(1, { ok: true })
      push({ ...of(), network: { ...of().network!, enabled: true, lan: true } })
      expect(isOn(method('lan'))).toBe(true)
      expect(lanLine()).toBe(lineStays ? printed : null)
    })

    it('a method whose turning on got no answer: pressed again after the line, the switch goes on without it, though its value is still typed', async () => {
      await mount(fresh())
      const answer = holdEach(fresh())
      type('pc-relay-value', 'https://b.relay')
      await click(method('relay'))
      await answer(0, { error: noAnswer('peer.setNetwork') })
      await press()
      expect(line()).toBe(t('pcLink.switchNotConfirmed', { field: t('pcLink.methodRelay') }))
      await advance(HOLD_MS)
      await press()
      expect(enabling()).toEqual([['peer.setNetwork', ONLY_THE_SWITCH]])
    })

    describe.each([
      ['refused', notSaved, `${en.pcLink.refusedSetting} ${en.pcLink.refusalTryAgain} not saved`],
      ['not answered', () => noAnswer('peer.setNetwork'), en.pcLink.noAnswerMethods],
    ] as const)('a turning on that was %s', (_name, error, why) => {
      it.each([
        ['relay', 'pc-relay-value', () => t('pcLink.methodRelay'), { relay_on: true }],
        ['direct', 'pc-port-value', () => t('pcLink.port'), { direct: true }],
        ['lookup', 'pc-lookup-value', () => t('pcLink.methodLookup'), { lookup_on: true }],
      ] as const)('%s: a state that comes with it still off keeps its line, and it holds the switch; one with it on ends both', async (id, field, label, on) => {
        const s = fresh()
        await mount(s)
        const answer = holdEach(s)
        await click(method(id))
        await answer(0, { error: error() })
        push(fresh())
        expect(isOn(method(id))).toBe(false)
        expect(screen.getByTestId(`${field}-error`).textContent).toBe(why)
        await press()
        expect(enabling()).toEqual([])
        expect(isOn(screen.getByTestId('pc-switch'))).toBe(false)
        expect(line()).toBe(t('pcLink.switchNotConfirmed', { field: label() }))
        push({ ...s, network: { ...s.network!, ...on } })
        expect(isOn(method(id))).toBe(true)
        expect(screen.queryByTestId(`${field}-error`)).toBeNull()
        expect(line()).toBeNull()
      })
    })

    it('an on or off that fails again after that holds it again', async () => {
      await mount(relayOn())
      const answer = holdEach(relayOn())
      const fail = async (i: number) => {
        await click(method('relay'))
        await answer(i, { error: refusal('not saved') })
      }
      await fail(0)
      await press()
      await advance(HOLD_MS)
      await press()
      await answer(1, { error: refusal('not now') })
      expect(enabling()).toHaveLength(1)
      await fail(2)
      await press()
      expect(enabling()).toHaveLength(1)
      expect(line()).toBe(t('pcLink.switchNotConfirmed', { field: t('pcLink.methodRelay') }))
    })

    it('a refused value of a method that is on still holds it, however often it is pressed', async () => {
      await mount(relayOn())
      type('pc-relay-value', 'nope')
      const answer = holdEach(relayOn())
      for (let i = 0; i < 3; i++) {
        await press()
        await answer(i, { error: refusal() })
        await advance(HOLD_MS)
      }
      expect(enabling()).toEqual([])
      expect(line()).toBe(t('pcLink.switchHeldBack', { field: t('pcLink.methodRelay') }))
    })

    it('text typed while it waits holds it — it would start with a value the screen does not show', async () => {
      await mount(relayOn())
      type('pc-relay-value', 'https://b.relay')
      const answer = holdEach(relayOn())
      await press()
      type('pc-relay-value', 'https://c.relay')
      await answer(0, { ok: true })
      expect(enabling()).toEqual([])
      expect(line()).toBe(t('pcLink.switchNotConfirmed', { field: t('pcLink.methodRelay') }))
    })

    it('a value sent while it waits is waited for too, and goes with it', async () => {
      await mount(relayOn())
      type('pc-relay-value', 'https://b.relay')
      const answer = holdEach(relayOn())
      await press()
      type('pc-relay-value', 'https://c.relay')
      enterIn('pc-relay-value')
      await answer(0, { ok: true })
      expect(enabling()).toEqual([])
      await answer(1, { ok: true })
      expect(enabling()[0][1]).toMatchObject({ relay_on: true, relay: 'https://c.relay' })
    })

    it('a method switched off while the switch is on its way goes after it — before, that send would turn it on again', async () => {
      await mount(relayOn())
      const answer = holdEach(relayOn())
      await press()
      expect(enabling()).toHaveLength(1)
      await click(method('relay'))
      expect(sent('peer.setNetwork')).toHaveLength(1)
      await answer(0, { ok: true })
      expect(sent('peer.setNetwork')[1]).toEqual(['peer.setNetwork', { relay_on: false }])
    })

    it.each([
      ['refused', refusal, 'pcLink.switchHeldBack'],
      ['not answered', () => noAnswer('peer.setNetwork'), 'pcLink.switchNotConfirmed'],
    ] as const)('a value %s keeps it off and its row says so; the line goes once that value landed', async (_name, error, key) => {
      await mount(relayOn())
      type('pc-relay-value', 'nope')
      const answer = holdEach(relayOn())
      await press()
      await answer(0, { error: error() })
      expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay: 'nope' }]])
      expect(isOn(screen.getByTestId('pc-switch'))).toBe(false)
      expect(line()).toBe(t(key, { field: t('pcLink.methodRelay') }))
      expect(screen.getByTestId('pc-relay-value-error')).toBeTruthy()
      // Being corrected: not wrong any more, not the daemon's yet.
      type('pc-relay-value', 'https://good.relay')
      expect(line()).toBe(t('pcLink.switchNotConfirmed', { field: t('pcLink.methodRelay') }))
      enterIn('pc-relay-value')
      await settled()
      await answer(1, { ok: true })
      expect(line()).toBeNull()
      // It does not come back with a later refusal.
      type('pc-relay-value', 'worse')
      enterIn('pc-relay-value')
      await settled()
      await answer(2, { error: refusal() })
      expect(line()).toBeNull()
    })

    it('a method whose turning on is refused for another reason than its value has nothing to correct: pressed again after the line, the switch goes on without it', async () => {
      await mount(fresh())
      const answer = holdEach(fresh())
      type('pc-relay-value', 'https://b.relay')
      await click(method('relay'))
      await answer(0, { error: notSaved() })
      await press()
      expect(line()).toBe(t('pcLink.switchNotConfirmed', { field: t('pcLink.methodRelay') }))
      await advance(HOLD_MS)
      await press()
      expect(enabling()).toEqual([['peer.setNetwork', ONLY_THE_SWITCH]])
    })

    it('a method whose turning on is refused for its value has it to correct, however often the switch is pressed', async () => {
      await mount(fresh())
      const answer = holdEach(fresh())
      type('pc-relay-value', 'nope')
      await click(method('relay'))
      await answer(0, { error: refusal() })
      for (let i = 0; i < 2; i++) {
        await press()
        await advance(HOLD_MS)
      }
      expect(enabling()).toEqual([])
      expect(line()).toBe(t('pcLink.switchHeldBack', { field: t('pcLink.methodRelay') }))
    })

    describe('the Name, which turning on always announces', () => {
      const lanOn = (over: Partial<NonNullable<PeerState['network']>> = {}) => {
        const s = fresh()
        return { ...s, network: { ...s.network!, lan: true, ...over } }
      }
      const names = () => sent('peer.setNetwork').filter(c => 'lan_name' in c[1] && !('enabled' in c[1])).map(c => c[1])
      const nameLine = (key: 'pcLink.switchNameHeldBack' | 'pcLink.switchNameNotConfirmed') => t(key, { field: t('pcLink.name') })

      it.each([
        ['Local network on', lanOn, { ...ONLY_THE_SWITCH, lan_name: 'study' }],
        ['no method on', fresh, { ...ONLY_THE_SWITCH, lan_name: 'study' }],
        ['another method on and Local network off', relayOn, { ...ONLY_THE_SWITCH, relay_on: true, relay: 'https://a.relay', lan_name: 'study' }],
      ] as const)('%s: a Name still typed goes first, and the switch waits for it', async (_name, of, patch) => {
        await mount(of())
        type('pc-name', 'study')
        const answer = holdEach(of())
        await press()
        expect(sent('peer.setNetwork').map(c => c[1])).toEqual([{ lan_name: 'study' }])
        await answer(0, { ok: true })
        expect(sent('peer.setNetwork').map(c => c[1])).toEqual([{ lan_name: 'study' }, patch])
      })

      it('the switch goes with the Name shown, whatever another window changed meanwhile', async () => {
        await mount(lanOn({ lan_name: 'desk-home' }))
        await press()
        expect(sent('peer.setNetwork').map(c => c[1])).toEqual([{ ...ONLY_THE_SWITCH, lan_name: 'desk-home' }])
      })

      it('one sent while the switch is on its way goes after it — before, that send would undo it', async () => {
        await mount(lanOn())
        const answer = holdEach(lanOn())
        await press()
        type('pc-name', 'study')
        enterIn('pc-name')
        expect(names()).toEqual([])
        await answer(0, { ok: true })
        expect(names()).toEqual([{ lan_name: 'study' }])
      })

      it('one already on its way is waited for, not sent twice', async () => {
        await mount(lanOn())
        const answer = holdEach(lanOn())
        type('pc-name', 'study')
        enterIn('pc-name')
        await press()
        expect(enabling()).toEqual([])
        await answer(0, { ok: true })
        expect(names()).toEqual([{ lan_name: 'study' }])
        expect(enabling()).toHaveLength(1)
      })

      it.each([
        ['refused for what it is', () => refusal('lan_name: not allowed'), 'pcLink.switchNameHeldBack'],
        ['refused for another reason', notSaved, 'pcLink.switchNameNotConfirmed'],
        ['not answered', () => noAnswer('peer.setNetwork'), 'pcLink.switchNameNotConfirmed'],
      ] as const)('%s: sent again with each press and never accepted by one; the line goes once it landed', async (_name, error, key) => {
        await mount(lanOn())
        type('pc-name', 'study')
        const answer = holdEach(lanOn())
        for (let i = 0; i < 3; i++) {
          await press()
          await answer(i, { error: error() })
          expect(line()).toBe(nameLine(key))
          await advance(HOLD_MS)
        }
        expect(names()).toHaveLength(3)
        expect(enabling()).toEqual([])
        expect(isOn(screen.getByTestId('pc-switch'))).toBe(false)
        type('pc-name', 'studio')
        expect(line()).toBe(nameLine('pcLink.switchNameNotConfirmed'))
        enterIn('pc-name')
        await answer(3, { ok: true })
        expect(line()).toBeNull()
        await press()
        expect(enabling()).toHaveLength(1)
      })

      it('one the page itself refuses is not sent and has to be corrected', async () => {
        await mount(lanOn())
        type('pc-name', 'my study')
        await press()
        await advance(HOLD_MS)
        await press()
        expect(sent('peer.setNetwork')).toEqual([])
        expect(line()).toBe(nameLine('pcLink.switchNameHeldBack'))
      })

      it('one typed while the switch waits holds it', async () => {
        await mount(lanOn())
        type('pc-name', 'study')
        const answer = holdEach(lanOn())
        await press()
        type('pc-name', 'studio')
        await answer(0, { ok: true })
        expect(enabling()).toEqual([])
        expect(line()).toBe(nameLine('pcLink.switchNameNotConfirmed'))
      })

      it('the line stays when Local network is switched off: turning on would turn it on again', async () => {
        const s = lanOn({ relay_on: true })
        await mount(s)
        type('pc-name', 'my study')
        await press()
        expect(line()).toBe(nameLine('pcLink.switchNameHeldBack'))
        await click(method('lan'))
        expect(line()).toBe(nameLine('pcLink.switchNameHeldBack'))
      })

      describe('Local network turned on while the switch is on', () => {
        const linked = () => {
          const s = relayOn()
          return { ...s, network: { ...s.network, enabled: true } }
        }
        const patches = () => sent('peer.setNetwork').map(c => c[1])
        const lanLine = () => within(method('lan').closest<HTMLElement>('[data-method]')!).queryByRole('alert')?.textContent ?? null

        it('a Name still typed goes first, then Local network', async () => {
          await mount(linked())
          type('pc-name', 'study')
          const answer = holdEach(linked())
          await click(method('lan'))
          expect(patches()).toEqual([{ lan_name: 'study' }])
          await answer(0, { ok: true })
          expect(patches()).toEqual([{ lan_name: 'study' }, { lan: true }])
        })

        it.each([
          ['refused for what it is', () => refusal('lan_name: not allowed'), 'pcLink.switchNameHeldBack'],
          ['refused for another reason', notSaved, 'pcLink.switchNameNotConfirmed'],
          ['not answered', () => noAnswer('peer.setNetwork'), 'pcLink.switchNameNotConfirmed'],
        ] as const)('a Name %s keeps it off, however often it is pressed, and its row says so until the Name landed', async (_name, error, key) => {
          await mount(linked())
          type('pc-name', 'study')
          const answer = holdEach(linked())
          for (let i = 0; i < 2; i++) {
            await click(method('lan'))
            await answer(i, { error: error() })
            expect(lanLine()).toBe(nameLine(key))
            await advance(HOLD_MS)
          }
          expect(patches()).toEqual([{ lan_name: 'study' }, { lan_name: 'study' }])
          expect(isOn(method('lan'))).toBe(false)
          type('pc-name', 'studio')
          expect(lanLine()).toBe(nameLine('pcLink.switchNameNotConfirmed'))
          enterIn('pc-name')
          await answer(2, { ok: true })
          expect(lanLine()).toBeNull()
          await click(method('lan'))
          expect(patches()[3]).toEqual({ lan: true })
        })

        it('one typed while it waits holds it', async () => {
          await mount(linked())
          type('pc-name', 'study')
          const answer = holdEach(linked())
          await click(method('lan'))
          type('pc-name', 'studio')
          await answer(0, { ok: true })
          expect(patches()).toEqual([{ lan_name: 'study' }])
          expect(lanLine()).toBe(nameLine('pcLink.switchNameNotConfirmed'))
        })

        it('pressed off again while it waits: on is never sent', async () => {
          await mount(linked())
          type('pc-name', 'study')
          const answer = holdEach(linked())
          await click(method('lan'))
          await click(method('lan'))
          await answer(0, { ok: true })
          expect(patches()).toEqual([{ lan_name: 'study' }, { lan: false }])
        })

        it('the page going while it waits: on is never sent', async () => {
          const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
          try {
            await mount(linked())
            type('pc-name', 'study')
            const answer = holdEach(linked())
            await click(method('lan'))
            cleanup()
            await answer(0, { ok: true })
            expect(patches()).toEqual([{ lan_name: 'study' }])
            expect(warn).toHaveBeenCalledWith(expect.stringContaining('[pcLink] Local network was not turned on'))
          } finally {
            warn.mockRestore()
          }
        })

        it('the line goes when the switch is turned off, and then no Name holds it', async () => {
          await mount(linked())
          type('pc-name', 'my study')
          await click(method('lan'))
          expect(lanLine()).toBe(nameLine('pcLink.switchNameHeldBack'))
          holdEach(linked())
          await press()
          expect(lanLine()).toBeNull()
          await click(method('lan'))
          expect(patches()).toEqual([{ enabled: false }, { lan: true }])
        })

        it('while the switch still waits it goes at once — the switch itself waits for the Name', async () => {
          await mount(relayOn())
          type('pc-relay-value', 'https://b.relay')
          type('pc-name', 'my study')
          const answer = holdEach(relayOn())
          await press()
          await click(method('lan'))
          expect(patches()).toEqual([{ relay: 'https://b.relay' }, { lan: true }])
          await answer(0, { ok: true })
          await answer(1, { ok: true })
          expect(enabling()).toEqual([])
        })

        it('pressed while the switch is on its way, which then fails: the link is off, so no Name holds it', async () => {
          await mount(relayOn())
          const answer = holdEach(relayOn())
          await press()
          type('pc-name', 'my study')
          await click(method('lan'))
          expect(patches()).toHaveLength(1)
          await answer(0, { error: notSaved() })
          expect(patches()[1]).toEqual({ lan: true })
        })
      })
    })

    it('the value of a method that is off does not hold it, and is not sent with it', async () => {
      await mount(fresh())
      type('pc-relay-value', 'nope')
      await press()
      expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', ONLY_THE_SWITCH]])
    })

    it('turning it off waits for nothing', async () => {
      const s = state()
      await mount({ ...s, network: { ...s.network!, relay_on: true } })
      type('pc-relay-value', 'nope')
      await press()
      expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { enabled: false }]])
    })
  })

  it('a link error shows at the switch as isolated text', async () => {
    await mount(state({ endpoint: 'error', endpoint_error: HOSTILE }))
    const alert = within(screen.getByTestId('pc-switch-section')).getByRole('alert')
    expect(alert.querySelector('bdi[data-outside]')?.textContent).toBe(HOSTILE)
  })
})

describe('the Connection methods (ADR-0548: no [Save] — each method is one control)', () => {
  it('holds the four methods as switches, each named and described by its row, and no button to save', async () => {
    await mount(state())
    const group = screen.getByRole('region', { name: t('pcLink.methods') })
    for (const [id, name, desc] of [
      ['lan', 'methodLan', t('pcLink.descLan')],
      ['relay', 'methodRelay', t('pcLink.descRelay')],
      ['direct', 'methodDirect', t('pcLink.descDirect')],
      ['lookup', 'methodLookup', t('pcLink.descLookup') + t('pcLink.descLookupExposes')],
    ] as const) {
      const control = within(group).getByRole('switch', { name: t(`pcLink.${name}`) })
      expect(control).toBe(method(id))
      expect(document.getElementById(control.getAttribute('aria-describedby')!)!.textContent).toBe(desc)
    }
    expect(within(group).queryAllByRole('button')).toEqual([])
  })

  it.each([
    ['lan', { lan: true }, { lan: false }],
    ['relay', { relay_on: true, relay: 'default' }, { relay_on: false }],
    ['direct', { direct: true, port: 'default' }, { direct: false }],
    ['lookup', { lookup_on: true, address_lookup: 'default' }, { lookup_on: false }],
  ] as const)('%s is sent as it is pressed: on with the value on screen in one patch, off alone', async (id, on, off) => {
    const s = fresh()
    await mount(s)
    await click(method(id))
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', on]])
    push({ ...s, network: { ...s.network!, lan: true, relay_on: true, direct: true, lookup_on: true } })
    await click(method(id))
    expect(sent('peer.setNetwork')[1]).toEqual(['peer.setNetwork', off])
  })

  it('a value typed goes with the switch in one patch when the press comes before a commit', async () => {
    await mount(fresh())
    type('pc-relay-value', ' https://relay.example ')
    await click(method('relay'))
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay_on: true, relay: 'https://relay.example' }]])
  })

  it.each([
    ['pc-relay-value', 'https://relay.example', { relay: 'https://relay.example' }],
    ['pc-port-value', '47200', { port: '47200' }],
    ['pc-lookup-value', 'https://lookup.example', { address_lookup: 'https://lookup.example' }],
  ] as const)('%s is sent alone on Enter, once — the blur after it sends nothing more', async (testId, text, patch) => {
    await mount(fresh())
    type(testId, text)
    expect(sent('peer.setNetwork')).toHaveLength(0)
    enterIn(testId)
    fireEvent.blur(screen.getByTestId(testId))
    await settled()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', patch]])
  })

  describe.each([
    ['refused', () => new BusCommandError({ code: 'INTERNAL', message: 'not saved' })],
    ['not answered', () => noAnswer('peer.setNetwork')],
  ] as const)('a value sent alone and %s', (_name, error) => {
    it.each([
      ['pc-relay-value', 'https://b.relay', { relay: 'https://b.relay' }],
      ['pc-port-value', '47200', { port: 47200 }],
      ['pc-lookup-value', 'https://b.lookup', { address_lookup: 'https://b.lookup' }],
      ['pc-name', 'study', { lan_name: 'study' }],
    ] as const)('%s: its line ends with the state that holds it, not with another', async (testId, text, held) => {
      const s = fresh()
      await mount(s)
      const reply = holdCommand(s, 'peer.setNetwork')
      type(testId, text)
      enterIn(testId)
      await reply({ error: error() })
      push(fresh())
      expect(screen.getByTestId(`${testId}-error`)).toBeTruthy()
      expect(value(testId)).toBe(text)
      push({ ...s, network: { ...s.network!, ...held } })
      expect(screen.queryByTestId(`${testId}-error`)).toBeNull()
      expect(value(testId)).toBe(text)
    })
  })

  it('a saved URL shows in its row; cleared and left it saves default', async () => {
    const s = state()
    await mount({ ...s, network: { ...s.network!, address_lookup: 'https://lookup.example' } })
    expect(value('pc-lookup-value')).toBe('https://lookup.example')
    type('pc-lookup-value', '')
    fireEvent.blur(screen.getByTestId('pc-lookup-value'))
    await settled()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { address_lookup: 'default' }]])
  })

  it('a method refused goes back off with why; its value stays with the error under it until it is typed in again', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'nope')
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(method('relay'))
    expect(isOn(method('relay'))).toBe(true)
    expect(method('relay').getAttribute('aria-busy')).toBe('true')
    await reply({ error: new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'relay: not a URL' }) })
    expect(isOn(method('relay'))).toBe(false)
    expect(value('pc-relay-value')).toBe('nope')
    const error = screen.getByTestId('pc-relay-value-error')
    expect(error.textContent).toBe(`${en.pcLink.refusedSetting} ${en.pcLink.refusalCheckValue} relay: not a URL`)
    expect(error.querySelector('bdi[data-outside]')?.textContent).toBe('relay: not a URL')
    expect(screen.getByTestId('pc-relay-value').getAttribute('aria-invalid')).toBe('true')
    type('pc-relay-value', 'nope.example')
    expect(screen.queryByTestId('pc-relay-value-error')).toBeNull()
  })

  it('a method without a value refused shows why in its row', async () => {
    const s = fresh()
    await mount(s)
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(method('lan'))
    await reply({ error: new BusCommandError({ code: 'INTERNAL', message: 'not saved' }) })
    expect(isOn(method('lan'))).toBe(false)
    const row = method('lan').closest<HTMLElement>('[data-method]')!
    expect(within(row).getByRole('alert').textContent).toBe(`${en.pcLink.refusedSetting} ${en.pcLink.refusalTryAgain} not saved`)
  })

  it('no answer: the state is read again before anything is said — found there it is on, else off with the line', async () => {
    const s = fresh()
    await mount(s)
    const landed = { ...s, network: { ...s.network!, lan: true } }
    let reply = holdCommand(landed, 'peer.setNetwork')
    await click(method('lan'))
    await reply({ error: noAnswer('peer.setNetwork') })
    expect(isOn(method('lan'))).toBe(true)
    expect(screen.queryByText(t('pcLink.noAnswerMethods'))).toBeNull()
    push(s)
    reply = holdCommand(s, 'peer.setNetwork')
    await click(method('lan'))
    await reply({ error: noAnswer('peer.setNetwork') })
    expect(isOn(method('lan'))).toBe(false)
    expect(screen.getByText(t('pcLink.noAnswerMethods'))).toBeTruthy()
  })

  it('while a method waits only it is busy — nothing on the page turns off, and a newer press goes after the answer', async () => {
    const s = { ...state(), requests: [request('add')], knocks: [knock(PC_ID)] }
    await mount(s)
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(method('relay'))
    for (const id of ['pc-switch', 'peers-deny', 'pc-knock-ignore', 'pc-new-key', 'pc-add', 'pc-method-relay', 'pc-method-direct']) {
      expect(isOff(screen.getByTestId(id))).toBe(false)
    }
    expect(method('direct').getAttribute('aria-busy')).toBeNull()
    await click(method('relay'))
    expect(sent('peer.setNetwork')).toHaveLength(1)
    await reply({ ok: {} })
    expect(sent('peer.setNetwork')[1]).toEqual(['peer.setNetwork', { relay_on: false }])
  })

  it('a push with another value never replaces one being typed; the other fields follow it', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://mine.relay')
    push({ ...s, network: { ...s.network!, relay: 'https://other.relay', port: 47300 } })
    expect(value('pc-relay-value')).toBe('https://mine.relay')
    expect(value('pc-port-value')).toBe('47300')
  })

  it.each<[string, string, () => string, () => string, () => string]>([
    ['relay', 'pc-relay-value', () => t('pcLink.serverAddress'), () => t('pcLink.helperDefault'), () => t('pcLink.serverHelp')],
    ['lookup', 'pc-lookup-value', () => t('pcLink.serverAddress'), () => t('pcLink.helperDefault'), () => t('pcLink.serverHelp')],
    ['direct', 'pc-port-value', () => t('pcLink.port'), () => '47120', () => t('pcLink.portHelp', { port: '47120' })],
  ])('%s: its field is named by the label on screen, says what empty means and is described by its help line', async (id, field, label, empty, help) => {
    await mount(fresh())
    const row = method(id).closest<HTMLElement>('[data-method]')!
    const input = within(row).getByRole('textbox', { name: label() }) as HTMLInputElement
    expect(input).toBe(screen.getByTestId(field))
    expect(within(row).getByText(label()).tagName).toBe('LABEL')
    expect(input.placeholder).toBe(empty())
    const line = within(row).getByText(help())
    expect(input.getAttribute('aria-describedby')!.split(' ')).toContain(line.id)
  })

  it('a refused value is described by its error and still by its help line', async () => {
    const s = fresh()
    await mount(s)
    const reply = holdCommand(s, 'peer.setNetwork')
    type('pc-relay-value', 'nope')
    enterIn('pc-relay-value')
    await reply({ error: new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'no' }) })
    const described = screen.getByTestId('pc-relay-value').getAttribute('aria-describedby')!.split(' ')
    expect(described).toEqual([screen.getByTestId('pc-relay-value-help').id, screen.getByTestId('pc-relay-value-error').id])
  })

  it('the example of the port help follows the port that is set', async () => {
    const s = fresh()
    await mount(s)
    push({ ...s, network: { ...s.network!, port: 47300, listen_port: 47300 } })
    expect(screen.getByTestId('pc-port-value-help').textContent).toBe(t('pcLink.portHelp', { port: '47300' }))
  })
})

describe("the panel's registration (ADR-0512 · ADR-0548 decision 4)", () => {
  it('registered under its slot id while mounted, removed when it unmounts', async () => {
    await mount(state())
    expect(registrationOf('s1')).toBeDefined()
    cleanup()
    expect(registrationOf('s1')).toBeUndefined()
  })

  it('commit() sends every value typed and not sent — the Name and the methods\' — in flight before it returns', async () => {
    const s = fresh()
    await mount(s)
    holdCommand(s, 'peer.setNetwork')
    type('pc-name', 'study')
    type('pc-lookup-value', 'https://my.lookup')
    const reg = registrationOf('s1')!
    act(() => reg.commit())
    expect(reg.inFlight()).toHaveLength(2)
    expect(sent('peer.setNetwork').map(c => c[1])).toEqual([{ lan_name: 'study' }, { address_lookup: 'https://my.lookup' }])
  })

  it('hasPendingEdits() is a typed value the daemon does not have: refused, or one the page does not send — not one that landed', async () => {
    const s = fresh()
    await mount(s)
    const reg = registrationOf('s1')!
    expect(reg.hasPendingEdits()).toBe(false)
    type('pc-name', 'my study')
    act(() => reg.commit())
    expect(sent('peer.setNetwork')).toHaveLength(0)
    expect(reg.hasPendingEdits()).toBe(true)
    type('pc-name', 'study')
    const reply = holdCommand(s, 'peer.setNetwork')
    act(() => reg.commit())
    await reply({ ok: {} })
    expect(reg.hasPendingEdits()).toBe(false)
    type('pc-relay-value', 'nope')
    const refuse = holdCommand(s, 'peer.setNetwork')
    act(() => reg.commit())
    await refuse({ error: new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'no' }) })
    expect(reg.hasPendingEdits()).toBe(true)
  })

  it("inFlight() lists every open run of the panel's lock groups in admission order — the switch, the Name, a method, a request's answer, a knock's [Ignore]", async () => {
    const s = { ...state(), requests: [request('add')], knocks: [knock(PC_ID)] }
    await mount(s)
    const settles: Array<() => void> = []
    client.peerCommand.mockImplementation((n: string) =>
      n === 'peer.list' ? Promise.resolve(s) : new Promise(resolve => settles.push(() => resolve({}))),
    )
    const reg = registrationOf('s1')!
    await click(screen.getByTestId('pc-switch'))
    const [first] = reg.inFlight()
    type('pc-name', 'study')
    enterIn('pc-name')
    await click(method('relay'))
    await click(screen.getByTestId('peers-deny'))
    await click(screen.getByTestId('pc-knock-ignore'))
    const open = reg.inFlight()
    expect(open).toHaveLength(5)
    expect(open[0]).toBe(first)
    await act(async () => settles.forEach(settle => settle()))
    for (const run of open) await expect(run).resolves.toStrictEqual({ outcome: 'ok' })
    expect(reg.inFlight()).toHaveLength(0)
  })

  it('a send started by a blur is in inFlight() before the blur handler returns', async () => {
    const s = state()
    await mount(s)
    holdCommand(s, 'peer.setNetwork')
    type('pc-name', 'study')
    fireEvent.blur(screen.getByTestId('pc-name'))
    expect(registrationOf('s1')!.inFlight()).toHaveLength(1)
  })
})

describe('requests to confirm and system questions', () => {
  // ADR-0549 decision 3
  it('an agent request (here: turn on connecting) shows the daemon question with two answers, Deny and Allow', async () => {
    const heading = 'Agent “builder” wants to turn on connecting with other PCs'
    await mount(state({ requests: [request('enable', { heading })] }))
    expect(within(screen.getByTestId('pc-requests')).getByText(heading)).toBeTruthy()
    expect(within(cardOf('r1')).getAllByRole('button').map(b => b.textContent)).toEqual([t('peers.deny'), t('peers.approve')])
    await click(within(cardOf('r1')).getByTestId('peers-deny'))
    expect(sent('peer.deny')).toEqual([['peer.deny', { request: 'r1' }]])
  })

  // ADR-0549 decisions 5 and 6
  it('the accept-the-list question has "Not this run" on its card; once put off it is listed as that, without "Later"', async () => {
    const question = (over: Partial<PeerState['requests'][number]> = {}) => state({ requests: [request('acceptList', { agent_id: null, agent_name: null, presentation: 3, ...over })] })
    await mount(question())
    const answers = () => within(cardOf('r1')).getAllByRole('button').map(b => b.textContent)
    expect(answers()).toEqual([t('peers.notThisRun'), t('peers.notNow'), t('peers.acceptList')])
    expect(cardOf('r1').textContent).not.toContain(t('pcLink.putOff'))
    push(question({ put_off: 'later' }))
    expect(answers()).toEqual([t('peers.notThisRun'), t('peers.acceptList')])
    expect(cardOf('r1').textContent).toContain(t('pcLink.putOff'))
    await click(within(cardOf('r1')).getByTestId('peers-not-this-run'))
    expect(sent('peer.deny')).toEqual([['peer.deny', { request: 'r1', stop_asking: true, presentation: 3 }]])
  })

  // ADR-0586 decision 3
  it('a question silenced for the run stays on its card and does not say it will be asked again', async () => {
    await mount(state({ requests: [request('acceptList', { agent_id: null, agent_name: null, put_off: 'run' })] }))
    const card = cardOf('r1')
    expect(within(card).queryByTestId('peers-later')).toBeNull()
    expect(within(card).getByTestId('peers-accept')).toBeTruthy()
    expect(card.textContent).not.toContain(t('pcLink.putOff'))
  })

  // The daemon draws a new number when the list changed again, and lists the question under the same request.
  describe('a question that changes in the middle of a gesture', () => {
    const listQuestion = (presentation: number) => state({ requests: [request('acceptList', { agent_id: null, agent_name: null, presentation })] })
    const accept = () => screen.getByTestId('peers-accept')
    const down = (detail: number) => {
      fireEvent.pointerDown(accept())
      fireEvent.mouseDown(accept(), { detail })
    }

    it('the second click of a double click does not answer the new question; a press of its own does', async () => {
      await mount(listQuestion(1))
      const reply = holdCommand(listQuestion(2), 'peer.approve')
      down(1)
      fireEvent.click(accept(), { detail: 1 })
      await settled()
      push(listQuestion(2))
      await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'x', args: { reason: 'question_changed' } }) })
      expect(isOff(accept())).toBe(false)
      down(2)
      fireEvent.click(accept(), { detail: 2 })
      await settled()
      expect(sent('peer.approve').map(c => c[1].presentation)).toEqual([1])
      down(1)
      fireEvent.click(accept(), { detail: 1 })
      await settled()
      expect(sent('peer.approve').map(c => c[1].presentation)).toEqual([1, 2])
    })

    it('a press begun on the old question does not answer the new one with its release — mouse, Space, a held Enter', async () => {
      await mount(listQuestion(1))
      down(1)
      push(listQuestion(2))
      fireEvent.click(accept(), { detail: 1 })
      // A browser clicks on the release of Space, and on every keydown of Enter, unless that event is prevented.
      fireEvent.keyDown(accept(), { key: ' ' })
      push(listQuestion(3))
      if (fireEvent.keyUp(accept(), { key: ' ' })) fireEvent.click(accept(), { detail: 0 })
      fireEvent.keyDown(accept(), { key: 'Enter' })
      push(listQuestion(4))
      if (fireEvent.keyDown(accept(), { key: 'Enter', repeat: true })) fireEvent.click(accept(), { detail: 0 })
      await settled()
      expect(sent('peer.approve')).toEqual([])
    })

    it('an armed "Start fresh" is armed for its question only', async () => {
      const adopt = (presentation: number) => state({ requests: [request('adopt', { agent_id: null, agent_name: null, presentation })] })
      await mount(adopt(1))
      await click(screen.getByTestId('peers-start-fresh'))
      push(adopt(2))
      await advance(HOLD_MS)
      await click(screen.getByTestId('peers-start-fresh'))
      expect(sent('peer.approve')).toEqual([])
      expect(screen.getByTestId('peers-start-fresh').textContent).toBe(t('peers.confirmAgain'))
    })
  })

  it('"Later" is said as put off — the daemon answers put_off, not denied — and the question is listed again after that', async () => {
    const question = request('acceptList', { agent_id: null, agent_name: null, heading: 'Accept the list?' })
    await mount(state({ requests: [question] }))
    const reply = holdCommand(state({ requests: [{ ...question, put_off: 'later' }] }), 'peer.deny')
    await click(screen.getByTestId('peers-later'))
    await reply({ ok: { outcome: 'put_off', message: 'm' } })
    expect(document.querySelector('[data-ghost="r1"]')!.textContent).toContain(t('peers.answeredPutOff', { what: 'Accept the list?' }))
    await advance(ANSWERED_MS)
    expect(cardOf('r1').textContent).toContain(t('pcLink.putOff'))
  })

  // The daemon consumes a request before it applies it, so the push that takes the row away can come before the reply.
  it('a double click on Allow answers one request: the card keeps its place from the press on, also when a push takes its row before the reply', async () => {
    const both = state({ requests: [request('add'), request('add', { request: 'r2' })] })
    const left = state({ requests: [request('add', { request: 'r2' })] })
    await mount(both)
    const reply = holdCommand(left, 'peer.approve')
    const allow = () => within(cardOf('r1')).getByTestId('peers-approve')
    await click(allow())
    push(left)
    const order = () => Array.from(document.querySelectorAll('[data-ghost], [data-request]')).map(el => el.getAttribute('data-ghost') ?? el.getAttribute('data-request'))
    expect(order()).toEqual(['r1', 'r2'])
    // The second click lands on the same button, which is off.
    await click(allow())
    expect(sent('peer.approve')).toEqual([['peer.approve', { request: 'r1' }]])
    await reply({ ok: { outcome: 'applied' } })
    expect(order()).toEqual(['r1', 'r2'])
    expect(document.querySelector('[data-ghost="r1"]')).not.toBeNull()
    await advance(ANSWERED_MS)
    expect(order()).toEqual(['r2'])
  })

  it('an answer refused within the second click of its press keeps that place too, its answers off; then the card goes', async () => {
    await mount(state({ requests: [request('add'), request('add', { request: 'r2' })] }))
    const left = state({ requests: [request('add', { request: 'r2' })] })
    const reply = holdCommand(left, 'peer.approve')
    await click(within(cardOf('r1')).getByTestId('peers-approve'))
    push(left)
    await reply({ error: new BusCommandError({ code: 'INTERNAL', message: 'not saved' }) })
    expect(isOff(within(cardOf('r1')).getByTestId('peers-approve'))).toBe(true)
    await advance(HOLD_MS - 1)
    expect(cardOf('r1')).not.toBeNull()
    await advance(1)
    expect(cardOf('r1')).toBeNull()
    expect(cardOf('r2')).not.toBeNull()
  })

  it('a question that changed meanwhile: said in its section, and the state is read for the new one', async () => {
    const question = (text: string, presentation: number) => state({ requests: [request('add', { title_text: text, presentation })] })
    await mount(question('old question', 1))
    const reply = holdCommand(question('new question', 2), 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'another asking', args: { reason: 'question_changed' } }) })
    expect(cardOf('r1').textContent).toContain('new question')
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(t('pcLink.questionChanged'))
    await click(screen.getByTestId('peers-approve'))
    expect(sent('peer.approve').map(c => c[1].presentation)).toEqual([1, 2])
  })

  // ADR-0547
  it.each([
    ['Allow', () => request('add'), 'peers-approve'],
    ['Accept', () => request('acceptList', { agent_id: null, agent_name: null }), 'peers-accept'],
    ['Adopt', () => request('adopt', { agent_id: null, agent_name: null }), 'peers-adopt'],
  ] as const)('%s acts on the first press, right after its card appeared and everything moved', async (_name, make, testId) => {
    await mount(state())
    push(state({ requests: [make()] }))
    everythingMoves()
    await click(screen.getByTestId(testId))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.approve', { request: 'r1' })
  })

  it('an answered card keeps its place for 3 s, then Requests to confirm goes when nothing else waits', async () => {
    const second = () => request('add', { request: 'r2' })
    await mount(state({ requests: [request('add'), second()] }))
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? state({ requests: [second()] }) : {}))
    await click(within(document.querySelector('[data-request="r1"]') as HTMLElement).getByTestId('peers-approve'))
    const order = () =>
      Array.from(document.querySelectorAll('[data-ghost], [data-request]')).map(el => el.getAttribute('data-ghost') ?? el.getAttribute('data-request'))
    expect(order()).toEqual(['r1', 'r2'])
    expect(document.querySelector('[data-ghost="r1"]')?.querySelector('button')).toBeNull()
    await act(async () => {
      vi.advanceTimersByTime(ANSWERED_MS)
    })
    expect(order()).toEqual(['r2'])
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? state() : {}))
    await click(screen.getByTestId('peers-deny'))
    expect(screen.getByTestId('pc-requests')).toBeTruthy()
    await act(async () => {
      vi.advanceTimersByTime(ANSWERED_MS)
    })
    expect(screen.queryByTestId('pc-requests')).toBeNull()
  })

  it("an answered card says what was answered by the request's heading, not the daemon's summary", async () => {
    await mount(state({ requests: [request('add', { summary: 'add PC office (bbbb…)' })] }))
    await click(screen.getByTestId('peers-approve'))
    const ghost = document.querySelector('[data-ghost="r1"]') as HTMLElement
    expect(ghost.textContent).toContain(t('peers.answeredApproved', { what: request('add').heading }))
    expect(ghost.textContent).not.toContain('add PC office (bbbb…)')
  })

  it('an approve that replaced moved network fields says so in the answered card', async () => {
    await mount(state({ requests: [request('setNetwork')] }))
    client.peerCommand.mockImplementation(async (name: string) =>
      name === 'peer.approve' ? { outcome: 'applied', message: 'm', id: null, moved: ['relay'] } : state(),
    )
    await click(screen.getByTestId('peers-approve'))
    const ghost = document.querySelector('[data-ghost="r1"]') as HTMLElement
    expect(within(ghost).getByRole('status').textContent).toBe(t('peers.networkMoved', { fields: 'relay' }))
  })

  it('a notice follows a language switch — kept as data, worded at render', async () => {
    await mount(state({ requests: [request('setNetwork')] }))
    client.peerCommand.mockImplementation(async (name: string) =>
      name === 'peer.approve' ? { outcome: 'applied', message: 'm', id: null, moved: ['relay'] } : state(),
    )
    await click(screen.getByTestId('peers-approve'))
    const status = within(document.querySelector('[data-ghost="r1"]') as HTMLElement).getByRole('status')
    expect(status.textContent).toBe(en.peers.networkMoved.replace('{fields}', 'relay'))
    act(() => {
      setLanguage('ko')
    })
    expect(status.textContent).toBe(ko.peers.networkMoved.replace('{fields}', 'relay'))
  })

  it('an older daemon without a heading: the answered card falls back to the kind word and the summary', async () => {
    await mount(state({ requests: [request('add', { heading: '', lines: [], summary: 'add PC office (bbbb…)' })] }))
    await click(screen.getByTestId('peers-approve'))
    const ghost = document.querySelector('[data-ghost="r1"]') as HTMLElement
    expect(ghost.textContent).toContain(t('peers.kindAdd'))
    expect(ghost.textContent).toContain(t('peers.answeredApproved', { what: 'add PC office (bbbb…)' }))
  })

  it('an older daemon without question lines: the kind word and the summary show', async () => {
    await mount(state({ requests: [request('add', { heading: '', lines: [] })] }))
    const card = document.querySelector('[data-request="r1"]') as HTMLElement
    expect(within(card).getByText(t('peers.kindAdd'))).toBeTruthy()
    expect(within(card).getByText(request('add').summary)).toBeTruthy()
  })

  it('an agent without a name is said without an empty name part; a daemon-quoted name keeps its quotes', async () => {
    await mount(state({ requests: [request('add', { agent_name: null }), request('add', { request: 'r2' })] }))
    const nameless = document.querySelector('[data-request="r1"]') as HTMLElement
    expect(nameless.textContent).toContain(t('peers.askedByNoName', { id: '6f1c2a90' }))
    expect(nameless.textContent).not.toContain(t('peers.askedBy', { id: '6f1c2a90', name: '' }))
    const named = document.querySelector('[data-request="r2"]') as HTMLElement
    expect(Array.from(named.querySelectorAll('bdi[data-outside]')).some(el => el.textContent === '"builder"')).toBe(true)
  })

  it('a refused answer keeps the card and says why in Requests to confirm', async () => {
    await mount(state({ requests: [request('add')] }))
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.approve') throw new Error('NOT_FOUND: no such request')
      return state({ requests: [request('add')] })
    })
    await click(screen.getByTestId('peers-approve'))
    expect(document.querySelector('[data-request="r1"]')).not.toBeNull()
    const status = within(screen.getByTestId('pc-requests')).getByRole('status')
    expect(status.querySelector('bdi[data-outside]')?.textContent).toBe('NOT_FOUND: no such request')
  })

  it('a new system question is brought into view, and This PC names its group apart from Requests to confirm', async () => {
    const reveal = vi.fn()
    const original = Element.prototype.scrollIntoView
    Element.prototype.scrollIntoView = reveal
    try {
      await mount(state())
      push(state({ requests: [request('acceptList', { agent_id: null, agent_name: null })] }))
      const group = screen.getByRole('group', { name: t('pcLink.systemQuestions') })
      expect(t('pcLink.systemQuestions')).not.toBe(t('pcLink.requests'))
      expect(reveal.mock.contexts).toContain(group)
    } finally {
      Element.prototype.scrollIntoView = original
    }
  })

  it('a system question shows as a warning line in This PC with its own buttons, not in Requests to confirm', async () => {
    await mount(
      state({ state: 'list_changed_outside', requests: [request('acceptList', { agent_id: null, agent_name: null, heading: 'Accept the list?' })] }),
    )
    expect(screen.queryByTestId('pc-requests')).toBeNull()
    const line = within(screen.getByTestId('pc-this')).getByTestId('pc-system-questions')
    expect(within(line).getByText('Accept the list?')).toBeTruthy()
    expect(within(screen.getByTestId('pc-this')).getAllByRole('alert')[0].textContent).toBe(t('peers.stateListChangedOutside'))
    await click(within(line).getByTestId('peers-accept'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.approve', { request: 'r1' })
  })
})

describe('this PC', () => {
  it('shows the name it is shown as, and the full grouped ID with Copy', async () => {
    await mount(state())
    const hint = screen.getByLabelText(t('pcLink.name')).getAttribute('aria-describedby')
    expect(document.getElementById(hint ?? '')?.textContent).toBe(t('pcLink.nameHint', { name: 'DESKTOP-1' }))
    expect(screen.getByTestId('pc-my-id').textContent).toBe(groupId(MY_ID))
    expect(within(screen.getByTestId('pc-this')).getByRole('button', { name: t('peers.copy') })).toBeTruthy()
  })
})

describe('this PC — the Name applies at once (ADR-0548)', () => {
  /** A state whose saved name is `name` (`null` = the computer name). */
  const named = (name: string | null, over: Partial<PeerState> = {}): PeerState => {
    const s = state(over)
    return { ...s, network: { ...s.network!, lan_name: name }, name: name ?? 'DESKTOP-1' }
  }
  const nameField = () => screen.getByTestId('pc-name') as HTMLInputElement
  const enter = () => fireEvent.keyDown(nameField(), { key: 'Enter' })
  const nameLine = () => screen.queryByTestId('pc-name-error')

  it('Enter sends one setNetwork with lan_name only; Enter then Tab sends nothing more — during the wait or after the answer', async () => {
    const s = named('desk-home')
    await mount(s)
    fireEvent.focus(nameField())
    type('pc-name', ' study ')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'study' }]])
    // Still editable while it waits; Enter again or a blur sends nothing.
    expect(nameField().readOnly).toBe(false)
    enter()
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toHaveLength(1)
    await reply({ ok: { outcome: 'applied' } })
    fireEvent.focus(nameField())
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toHaveLength(1)
  })

  it('a newer name typed while one is on its way goes after it', async () => {
    const s = named('desk-home')
    await mount(s)
    type('pc-name', 'study')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    type('pc-name', 'studio')
    enter()
    expect(sent('peer.setNetwork')).toHaveLength(1)
    await reply({ ok: {} })
    expect(sent('peer.setNetwork')[1]).toEqual(['peer.setNetwork', { lan_name: 'studio' }])
    expect(nameField().value).toBe('studio')
  })

  it.each([
    ['a refusal', () => new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'lan_name: too long' })],
    ['no answer', () => noAnswer('peer.setNetwork')],
  ] as const)('Enter then a blur after %s sends nothing more', async (_name, error) => {
    const s = named('desk-home')
    await mount(s)
    fireEvent.focus(nameField())
    type('pc-name', 'study')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    await reply({ error: error() })
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toHaveLength(1)
  })

  it.each([
    ['too long', 'n'.repeat(MAX_NAME_BYTES + 1), 'pcLink.nameTooLong'],
    ['a space', 'office pc', 'pcLink.nameCharacters'],
    ['an @', 'me@office', 'pcLink.nameCharacters'],
  ] as const)('a name with %s shows its line as it is typed; Enter or a blur sends nothing', async (_name, name, key) => {
    await mount(named('desk-home'))
    fireEvent.focus(nameField())
    type('pc-name', name)
    expect(screen.getByTestId('pc-name-error').textContent).toBe(t(key))
    expect(nameField().getAttribute('aria-invalid')).toBe('true')
    expect(nameField().getAttribute('aria-describedby')).toContain(screen.getByTestId('pc-name-error').id)
    enter()
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toEqual([])
    expect(nameField().value).toBe(name)
  })

  it('a refused name typed into one that passes loses its line, and Enter sends it', async () => {
    const s = named('desk-home')
    await mount(s)
    fireEvent.focus(nameField())
    type('pc-name', 'my study')
    enter()
    type('pc-name', 'study')
    expect(screen.queryByTestId('pc-name-error')).toBeNull()
    holdCommand(s, 'peer.setNetwork')
    enter()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'study' }]])
  })

  it('a blur after typing sends, leaving the focus where the person moved it', async () => {
    const s = named('desk-home')
    await mount(s)
    holdCommand(s, 'peer.setNetwork')
    nameField().focus()
    type('pc-name', 'study')
    const copy = within(screen.getByTestId('pc-this')).getByRole('button', { name: t('peers.copy') })
    act(() => copy.focus())
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'study' }]])
    expect(document.activeElement).toBe(copy)
  })

  it('tabbing or clicking in and out without typing sends nothing — also after a rename made elsewhere', async () => {
    await mount(named('desk-home'))
    fireEvent.focus(nameField())
    fireEvent.blur(nameField())
    push(named('renamed-elsewhere'))
    expect(nameField().value).toBe('renamed-elsewhere')
    fireEvent.focus(nameField())
    enter()
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toHaveLength(0)
  })

  it('typed text whose word equals the pushed word sends nothing, and the field follows pushes again', async () => {
    await mount(named('A'))
    fireEvent.focus(nameField())
    type('pc-name', '  A ')
    enter()
    expect(sent('peer.setNetwork')).toHaveLength(0)
    push(named('B'))
    expect(nameField().value).toBe('B')
  })

  it.each([
    ['isComposing', { isComposing: true }],
    ['keyCode 229', { keyCode: 229 }],
  ] as const)('an Enter that confirms IME composition (%s) sends nothing; the next Enter does', async (_name, ime) => {
    await mount(named('desk-home'))
    fireEvent.focus(nameField())
    type('pc-name', 'study')
    fireEvent.keyDown(nameField(), { key: 'Enter', ...ime })
    expect(sent('peer.setNetwork')).toHaveLength(0)
    enter()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'study' }]])
  })

  it('an empty name sends default — back to the computer name', async () => {
    await mount(named('desk-home'))
    fireEvent.focus(nameField())
    type('pc-name', '')
    enter()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'default' }]])
  })

  it('while focused with typed text, a push with another name does not change it', async () => {
    await mount(named('desk-home'))
    fireEvent.focus(nameField())
    type('pc-name', 'stu')
    push(named('renamed-elsewhere'))
    expect(nameField().value).toBe('stu')
  })

  it('on success the field follows pushes; a rename made elsewhere landing after ours shows with the next push', async () => {
    const s = named('desk-home')
    await mount(s)
    fireEvent.focus(nameField())
    type('pc-name', 'study')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    await reply({ ok: { outcome: 'applied' } })
    // The daemon confirmed it: it shows also while the state read after it is still the old one.
    push(named('study'))
    expect(nameField().value).toBe('study')
    push(named('other'))
    expect(nameField().value).toBe('other')
    expect(nameLine()).toBeNull()
  })

  it('B saved but its push not yet in, A typed back while A is still pushed: A is sent — the daemon has B', async () => {
    const s = named('A')
    await mount(s)
    type('pc-name', 'B')
    // The read after the answer never comes back.
    let ok: (v: unknown) => void = () => {}
    client.peerCommand.mockImplementation((n: string) => (n === 'peer.setNetwork' ? new Promise(resolve => (ok = resolve)) : new Promise(() => {})))
    enter()
    await act(async () => ok({}))
    expect(nameField().value).toBe('B')
    type('pc-name', 'A')
    enter()
    expect(sent('peer.setNetwork').map(c => c[1])).toEqual([{ lan_name: 'B' }, { lan_name: 'A' }])
  })

  it('a refusal is logged once under the Name operation (ADR-0519)', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const s = named('desk-home')
      await mount(s)
      fireEvent.focus(nameField())
      type('pc-name', 'bad-name')
      const reply = holdCommand(s, 'peer.setNetwork')
      enter()
      await reply({ error: new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'lan_name: not allowed' }) })
      expect(warn.mock.calls.filter(([first]) => String(first).includes('refused:'))).toEqual([
        ['[lanName] refused:', JSON.stringify('INVALID_ARGUMENT: lan_name: not allowed')],
      ])
    } finally {
      warn.mockRestore()
    }
  })

  it('a refusal keeps the typed text with its reason (aria-invalid) until the person types again — pushes do not change it', async () => {
    const s = named('desk-home')
    await mount(s)
    fireEvent.focus(nameField())
    type('pc-name', 'bad-name')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    await reply({ error: new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'lan_name: not allowed' }) })
    expect(nameField().value).toBe('bad-name')
    expect(nameField().getAttribute('aria-invalid')).toBe('true')
    const line = nameLine()!
    expect(line.textContent).toBe(`${en.pcLink.refusedSetting} ${en.pcLink.refusalCheckValue} lan_name: not allowed`)
    expect(line.querySelector('bdi[data-outside]')?.textContent).toBe('lan_name: not allowed')
    expect(nameField().getAttribute('aria-describedby')).toContain(line.id)
    push(named('other'))
    expect(nameField().value).toBe('bad-name')
    expect(nameLine()).not.toBeNull()
    fireEvent.blur(nameField())
    fireEvent.focus(nameField())
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toHaveLength(1)
    // Typing again takes the line away; Enter sends by the rule.
    fireEvent.focus(nameField())
    type('pc-name', 'good')
    expect(nameLine()).toBeNull()
    expect(nameField().hasAttribute('aria-invalid')).toBe(false)
    enter()
    expect(sent('peer.setNetwork')).toHaveLength(2)
  })

  it('no answer keeps the typed text with the no-answer line; a push showing its word ends both', async () => {
    const s = named('desk-home')
    await mount(s)
    fireEvent.focus(nameField())
    type('pc-name', 'study')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    await reply({ error: noAnswer('peer.setNetwork') })
    expect(nameField().value).toBe('study')
    expect(nameLine()?.textContent).toBe(t('pcLink.noAnswerName'))
    push(named('other'))
    expect(nameField().value).toBe('study')
    push(named('study'))
    expect(nameLine()).toBeNull()
    push(named('later'))
    expect(nameField().value).toBe('later')
  })

})

describe('other PCs', () => {
  it.each([
    ['online', () => t('pcLink.stateConnected')],
    ['refused', () => t('pcLink.stateRequested', { name: 'office' })],
    ['offline', () => t('pcLink.stateDisconnected')],
    ['version_mismatch', () => t('peers.onlineVersionMismatch')],
  ])('a PC in state %s shows one state word', async (word, text) => {
    await mount(state({ pcs: [pc(word)] }))
    expect((document.querySelector('[data-online]') as HTMLElement).textContent).toBe(text())
  })

  it('an unknown daemon state word shows inside an isolated <bdi>, never markup', async () => {
    await mount(state({ pcs: [pc(HOSTILE)] }))
    const bdi = (document.querySelector('[data-online]') as HTMLElement).querySelector('bdi[data-outside]') as HTMLElement
    expect(bdi.textContent).toBe(HOSTILE)
    expect(bdi.style.unicodeBidi).toBe('isolate')
    expect(document.querySelector('img')).toBeNull()
  })

  it('a duplicate-identity warning shows on its PC', async () => {
    await mount(state({ pcs: [pc('duplicate_identity', { warning: 'duplicate identity — two running copies' })] }))
    const row = document.querySelector(`[data-pc="${PC_ID}"]`) as HTMLElement
    expect(within(row).getByRole('alert').textContent).toBe('duplicate identity — two running copies')
  })

  it('a disconnected PC says when it was last connected, in the UI language', async () => {
    await mount(state({ pcs: [pc('offline', { last_connected_ms: NOW - 2 * 3600_000 })] }))
    const word = document.querySelector('[data-online]') as HTMLElement
    expect(word.textContent).toBe(`${t('pcLink.stateDisconnected')} · ${t('pcLink.lastConnected', { when: '2 hours ago' })}`)
    act(() => {
      setLanguage('ko')
    })
    expect(word.textContent).toBe('연결 끊김 · 마지막 연결 2시간 전') // hangul-ok
  })

  // ui-rules R31
  it('a disconnected PC says that another network needs the relay server — not while this PC uses it, nor in another state', async () => {
    await mount(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-relay-hint').textContent).toBe(t('pcLink.relayHint'))
    const s = state({ pcs: [pc('offline')] })
    push({ ...s, network: { ...s.network!, relay_on: true } })
    expect(screen.queryByTestId('pc-relay-hint')).toBeNull()
    push(state({ pcs: [pc('refused')] }))
    expect(screen.queryByTestId('pc-relay-hint')).toBeNull()
  })

  // ui-rules R34
  it('a row has one button, ⋮ named for its PC: Edit…, Copy ID and, apart and red, Remove…', async () => {
    await mount(state({ pcs: [pc('online')] }))
    const row = document.querySelector<HTMLElement>(`[data-pc="${PC_ID}"]`)!
    expect(within(row).getAllByRole('button')).toEqual([screen.getByRole('button', { name: t('ui.moreActionsFor', { name: 'office' }) })])
    await click(within(row).getByTestId('pc-more'))
    const menu = screen.getByRole('menu')
    expect(within(menu).getAllByRole('menuitem').map(i => i.textContent)).toEqual([t('pcLink.edit'), t('pcLink.copyId'), t('pcLink.removeItem')])
    expect(within(menu).getAllByRole('separator')).toHaveLength(1)
    expect(within(menu).getByRole('menuitem', { name: t('pcLink.removeItem') }).hasAttribute('data-danger')).toBe(true)
  })

  it('Edit… asks the dialog seam for that PC, with the focus back at its ⋮ for the dialog to return to; [Add PC] for an empty add dialog', async () => {
    await mount(state({ pcs: [pc('online')] }))
    await rowAction('edit')
    expect(lastDialog()).toEqual({ kind: 'edit', id: PC_ID })
    expect(document.activeElement).toBe(screen.getByTestId('pc-more'))
    await click(screen.getByTestId('pc-add'))
    expect(lastDialog()).toEqual({ kind: 'add' })
  })

  it('Copy ID copies the whole ID', async () => {
    const writeText = vi.fn(async () => {})
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
    try {
      await mount(state({ pcs: [pc('online')] }))
      await rowAction('copy-id')
      expect(writeText).toHaveBeenCalledWith(PC_ID)
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it.each([
    ['refused', { writeText: async () => Promise.reject(new Error('denied')) }],
    ['missing', undefined],
  ])('a copy that fails says so — in the section for a row, beside the button for this PC (clipboard %s)', async (_name, clipboard) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    vi.stubGlobal('navigator', { ...navigator, clipboard })
    try {
      await mount(state({ pcs: [pc('online')] }))
      await rowAction('copy-id')
      expect(screen.getByTestId('pc-others-line').textContent).toBe(t('pcLink.copyFailed'))
      const mine = within(screen.getByTestId('pc-this'))
      await click(mine.getByRole('button', { name: t('peers.copy') }))
      expect(mine.getByRole('alert').textContent).toBe(t('pcLink.copyFailed'))
      expect(mine.queryByText(t('peers.copied'))).toBeNull()
    } finally {
      vi.unstubAllGlobals()
      warn.mockRestore()
    }
  })

  it('a copy that works takes the line of a failed one away', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const writeText = vi.fn(async () => {})
    writeText.mockRejectedValueOnce(new Error('denied')).mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error('denied'))
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
    try {
      await mount(state({ pcs: [pc('online')] }))
      const line = () => screen.getByTestId('pc-others-line').textContent
      await rowAction('copy-id')
      expect(line()).toBe(t('pcLink.copyFailed'))
      await rowAction('copy-id')
      expect(line()).toBe('')
      const mine = within(screen.getByTestId('pc-this'))
      await click(mine.getByRole('button', { name: t('peers.copy') }))
      expect(mine.getByRole('alert')).toBeTruthy()
      await click(mine.getByRole('button', { name: t('peers.copy') }))
      expect(mine.queryByRole('alert')).toBeNull()
    } finally {
      vi.unstubAllGlobals()
      warn.mockRestore()
    }
  })

  // ADR-0506: no accept-new window — not even for a state from a daemon built while it existed (it still sends `accept_new`).
  it('shows no accept-new row, also for a state that still carries an open accept-new window', async () => {
    const old = { ...state(), accept_new: { open: true, closes_in_s: 272 } } as PeerState
    await mount(old)
    for (const gone of ['pc-allow-new', 'pc-accept-window', 'pc-stop-allowing']) expect(screen.queryByTestId(gone)).toBeNull()
    for (const words of ['Allow new PCs', 'Stop allowing', 'Receiving connection requests']) expect(document.body.textContent).not.toContain(words)
  })

  it('ago() words', () => {
    expect(ago(NOW - 30_000, NOW)).toBe('30 seconds ago')
    expect(ago(NOW + 5_000, NOW)).toBe('now')
    expect(ago(NOW - 3 * 86_400_000, NOW)).toBe('3 days ago')
  })
})

describe('PCs nearby and PCs asking to connect', () => {
  it('with Local network off, one line says so', async () => {
    await mount(fresh())
    expect(within(screen.getByTestId('pc-nearby')).getByText(t('pcLink.nearbyOff'))).toBeTruthy()
  })

  it('a nearby PC shows its name · ID end · address, and [Add] opens the add dialog prefilled', async () => {
    await mount(state({ nearby: [{ id: NEAR_ID, name: 'study-pc', addresses: ['192.168.0.31:47120'], last_seen_ms: 0 }] }))
    const rowEl = document.querySelector(`[data-nearby="${NEAR_ID}"]`) as HTMLElement
    expect(rowEl.textContent).toBe(`study-pc${t('pcLink.nearbyLine', { end: '4e0a4e0a' })} · 192.168.0.31:47120${t('pcLink.add')}`)
    await click(within(rowEl).getByTestId('pc-nearby-add'))
    expect(lastDialog()).toEqual({ kind: 'add', prefill: { id: NEAR_ID, name: 'study-pc' } })
  })

  it('a PC asking to connect shows its ID end and when, and [Add] opens the add dialog prefilled', async () => {
    await mount(state({ knocks: [{ id: PC_ID, name: null, count: 3, last_at_ms: NOW - 5 * 60_000 }] }))
    const rowEl = document.querySelector(`[data-knock="${PC_ID}"]`) as HTMLElement
    expect(rowEl.textContent).toContain(`…12345678${t('pcLink.knockLine', { when: '5 minutes ago', end: '12345678' })}`)
    await click(within(rowEl).getByTestId('pc-knock-add'))
    expect(lastDialog()).toEqual({ kind: 'add', prefill: { id: PC_ID, name: null } })
  })
})

describe('a new ID key', () => {
  async function open() {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    return screen.getByRole('alertdialog', { name: t('pcLink.newKeyTitle') })
  }

  // ui-rules R34: red is for what removes something.
  it('neither the button that opens it nor its confirm is red', async () => {
    const dialog = await open()
    expect(screen.getByTestId('pc-new-key').hasAttribute('data-danger')).toBe(false)
    expect(within(dialog).getByTestId('pc-new-key-confirm').hasAttribute('data-danger')).toBe(false)
  })

  it('opens a confirm whose focused default is Cancel; Enter cancels and sends nothing', async () => {
    const dialog = await open()
    expect(document.activeElement).toBe(within(dialog).getByTestId('pc-new-key-cancel'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Enter' })
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-new-key'))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.regenerateKey', expect.anything())
  })

  it('renders in the window top layer, capped with its own scroll; the window behind is inert and shortcuts paused while open', async () => {
    const dialog = await open()
    expect(screen.getByTestId('panel').contains(dialog)).toBe(false)
    const overlay = screen.getByTestId('pc-new-key-overlay')
    expect(overlay.parentElement).toBe(document.body)
    expect(dialog.style.maxHeight).toBe('100%')
    expect(dialog.style.overflowY).toBe('auto')
    const behind = screen.getByTestId('panel').parentElement as HTMLElement
    expect(behind.hasAttribute('inert')).toBe(true)
    expect(overlay.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true])
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(behind.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true, false])
  })

  it('events in the dialog do not bubble up the React tree to the slot (its click focus, its right-click menu)', async () => {
    const onClick = vi.fn()
    const onContextMenu = vi.fn()
    const onMouseDown = vi.fn()
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? state() : {}))
    render(
      <div data-testid="leaf" onClick={onClick} onContextMenu={onContextMenu} onMouseDown={onMouseDown}>
        <div data-testid="panel" style={{ overflow: 'auto' }}>
          <Panel />
        </div>
      </div>,
    )
    await act(async () => {})
    await click(screen.getByTestId('pc-new-key'))
    onClick.mockClear()
    onMouseDown.mockClear()
    const dialog = screen.getByRole('alertdialog')
    fireEvent.contextMenu(dialog)
    fireEvent.mouseDown(within(dialog).getByText(t('pcLink.newKeyBody')))
    fireEvent.click(within(dialog).getByText(t('pcLink.newKeyBody')))
    fireEvent.click(screen.getByTestId('pc-new-key-overlay'))
    expect(onContextMenu).not.toHaveBeenCalled()
    expect(onClick).not.toHaveBeenCalled()
    expect(onMouseDown).not.toHaveBeenCalled()
  })

  it('a portal added to the window while the dialog is open is made inert too, and freed when it closes', async () => {
    await open()
    const later = document.createElement('div')
    document.body.appendChild(later)
    await act(async () => {})
    expect(later.hasAttribute('inert')).toBe(true)
    fireEvent.keyDown(screen.getByTestId('pc-new-key-cancel'), { key: 'Escape' })
    await act(async () => {})
    expect(later.hasAttribute('inert')).toBe(false)
    later.remove()
  })

  it('a press on the backdrop does nothing — the confirm stays with the focus on Cancel, nothing is sent (settings-ui rule 12)', async () => {
    await open()
    browserMouseDown(screen.getByTestId('pc-new-key-overlay'))
    await act(async () => {})
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('pc-new-key-cancel'))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.regenerateKey', expect.anything())
  })

  it('a press on the dialog text keeps its default (text can be selected) and the focus inside: Esc still cancels', async () => {
    const dialog = await open()
    const event = fireEvent.mouseDown(within(dialog).getByText(t('pcLink.newKeyBody')))
    expect(event).toBe(true)
    // The browser's default: the focus goes to the nearest focusable ancestor — the dialog box itself.
    browserMouseDown(within(dialog).getByText(t('pcLink.newKeyBody')))
    expect(document.activeElement).toBe(dialog)
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('Esc cancels too, and Tab stays inside the dialog', async () => {
    const dialog = await open()
    const confirm = within(dialog).getByTestId('pc-new-key-confirm')
    confirm.focus()
    fireEvent.keyDown(confirm, { key: 'Tab' })
    expect(document.activeElement).toBe(within(dialog).getByTestId('pc-new-key-cancel'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(confirm)
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('the first press of the confirm button makes the key and says the new ID', async () => {
    const dialog = await open()
    client.peerCommand.mockImplementation(async (name: string) =>
      name === 'peer.regenerateKey' ? { outcome: 'applied', message: 'm', request: null, id: PC_ID } : state(),
    )
    await click(within(dialog).getByTestId('pc-new-key-confirm'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.regenerateKey', {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(within(screen.getByTestId('pc-new-key-row')).getByRole('status').textContent).toBe(
      t('peers.regenerated', { id: groupId(PC_ID) }),
    )
  })

  it.each(['key_transient', 'adopt_or_fresh', 'unavailable', 'not_started'])('is not offered while the state is %s', async word => {
    await mount(state({ state: word }))
    expect(screen.queryByTestId('pc-new-key')).toBeNull()
  })
})

describe('waiting for the daemon — one lock group per control (settings-ui rule 6)', () => {
  it("a request's answers lock together and nothing else turns off; no answer gives the line and turns them back on", async () => {
    const OTHER = 'd'.repeat(64)
    const s = state({ requests: [request('add'), request('add', { request: 'r2' })], knocks: [knock(OTHER)] })
    await mount(s)
    const reply = holdCommand(s, 'peer.approve')
    await click(within(cardOf('r1')).getByTestId('peers-approve'))
    for (const id of ['peers-approve', 'peers-deny']) {
      expect(isOff(within(cardOf('r1')).getByTestId(id))).toBe(true)
      expect(isOff(within(cardOf('r2')).getByTestId(id))).toBe(false)
    }
    for (const id of ['pc-switch', 'pc-knock-add', 'pc-knock-ignore', 'pc-add', 'pc-new-key']) expect(isOff(screen.getByTestId(id))).toBe(false)
    // A second answer while the first waits sends nothing.
    await click(within(cardOf('r1')).getByTestId('peers-deny'))
    expect(sent('peer.deny')).toHaveLength(0)
    // Its own label only, after 1 s.
    await advance(SHOW_AFTER_MS)
    expect(within(cardOf('r1')).getByTestId('peers-approve').textContent).toBe(t('pcLink.allowing'))
    expect(within(cardOf('r1')).getByTestId('peers-deny').textContent).toBe(t('peers.deny'))
    await reply({ error: noAnswer('peer.approve') })
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(t('pcLink.noAnswerAnswer'))
    expect(cardOf('r1')).not.toBeNull()
    expect(isOff(within(cardOf('r1')).getByTestId('peers-deny'))).toBe(false)
    // A repeat to a request already answered: the daemon finds nothing waiting — said plainly, not as a failure.
    const again = holdCommand(s, 'peer.deny')
    await click(within(cardOf('r1')).getByTestId('peers-deny'))
    await again({ error: notFound() })
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(t('pcLink.noLongerWaiting'))
  })

  it("a knock row's [Add] and [Ignore] lock together; [Ignore] sends peers.ignore and says Ignoring… after 1 s", async () => {
    const OTHER = 'd'.repeat(64)
    const s = state({ knocks: [knock(PC_ID), knock(OTHER)], requests: [request('add')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    await click(within(knockOf(PC_ID)).getByTestId('pc-knock-ignore'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.ignore', { id: PC_ID })
    expect(isOff(within(knockOf(PC_ID)).getByTestId('pc-knock-add'))).toBe(true)
    expect(isOff(within(knockOf(PC_ID)).getByTestId('pc-knock-ignore'))).toBe(true)
    expect(isOff(within(knockOf(OTHER)).getByTestId('pc-knock-add'))).toBe(false)
    expect(isOff(within(knockOf(OTHER)).getByTestId('pc-knock-ignore'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(false)
    expect(isOff(screen.getByTestId('peers-deny'))).toBe(false)
    // [Add] of the waiting row opens nothing.
    await click(within(knockOf(PC_ID)).getByTestId('pc-knock-add'))
    expect(dialogs.requests).toHaveLength(0)
    await advance(SHOW_AFTER_MS - 1)
    expect(within(knockOf(PC_ID)).getByTestId('pc-knock-ignore').textContent).toBe(t('pcLink.ignore'))
    await advance(1)
    expect(within(knockOf(PC_ID)).getByTestId('pc-knock-ignore').textContent).toBe(t('pcLink.ignoring'))
    await reply({ ok: { ignored: true } })
    expect(isOff(within(knockOf(PC_ID)).getByTestId('pc-knock-ignore'))).toBe(false)
    expect(within(knockOf(PC_ID)).getByTestId('pc-knock-ignore').textContent).toBe(t('pcLink.ignore'))
  })

  it('a double click on [Ignore] ignores one PC: the row keeps its place, off, when the push takes it before the reply, and goes a second after the press', async () => {
    const OTHER = 'd'.repeat(64)
    await mount(state({ knocks: [knock(PC_ID), knock(OTHER)] }))
    const left = state({ knocks: [knock(OTHER)] })
    const reply = holdCommand(left, 'peer.ignore')
    await click(within(knockOf(PC_ID)).getByTestId('pc-knock-ignore'))
    push(left)
    await reply({ ok: { ignored: true } })
    const order = () => Array.from(document.querySelectorAll('[data-knock]')).map(el => el.getAttribute('data-knock'))
    expect(order()).toEqual([PC_ID, OTHER])
    for (const id of ['pc-knock-ignore', 'pc-knock-add']) {
      expect(isOff(within(knockOf(PC_ID)).getByTestId(id))).toBe(true)
      await click(within(knockOf(PC_ID)).getByTestId(id))
    }
    expect(sent('peer.ignore')).toEqual([['peer.ignore', { id: PC_ID }]])
    expect(dialogs.requests).toEqual([])
    await advance(HOLD_MS)
    expect(order()).toEqual([OTHER])
  })

  it('a held Enter on [Ignore] ignores one PC: when its row goes and the focus moves on, the repeats press nothing there', async () => {
    const OTHER = 'd'.repeat(64)
    await mount(state({ knocks: [knock(PC_ID), knock(OTHER)] }))
    const left = state({ knocks: [knock(OTHER)] })
    const reply = holdCommand(left, 'peer.ignore')
    // A browser clicks on every keydown of a held Enter unless that keydown is prevented.
    const enter = async (repeat: boolean) => {
      const at = document.activeElement as HTMLElement
      if (fireEvent.keyDown(at, { key: 'Enter', repeat })) await click(at)
    }
    within(knockOf(PC_ID)).getByTestId('pc-knock-ignore').focus()
    await enter(false)
    push(left)
    await reply({ ok: { ignored: true } })
    await advance(HOLD_MS)
    expect(document.activeElement).toBe(within(knockOf(OTHER)).getByTestId('pc-knock-ignore'))
    await enter(true)
    expect(sent('peer.ignore')).toEqual([['peer.ignore', { id: PC_ID }]])
    await enter(false)
    expect(sent('peer.ignore')).toHaveLength(2)
  })

  it('[Ignore] with no answer says so; a row already gone (NOT_FOUND) is a plain line that stays when the row goes', async () => {
    const s = state({ knocks: [knock(PC_ID)] })
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    await click(screen.getByTestId('pc-knock-ignore'))
    await reply({ error: noAnswer('peer.ignore') })
    expect(within(screen.getByTestId('pc-knocks')).getByRole('status').textContent).toBe(t('pcLink.noAnswerIgnore'))
    expect(isOff(screen.getByTestId('pc-knock-ignore'))).toBe(false)
    const again = holdCommand(s, 'peer.ignore')
    await click(screen.getByTestId('pc-knock-ignore'))
    await again({ error: notFound() })
    push(state())
    await advance(HOLD_MS)
    expect(document.querySelector('[data-knock]')).toBeNull()
    expect(within(screen.getByTestId('pc-knocks')).getByRole('status').textContent).toBe(t('pcLink.ignoreGone'))
  })

  it('a knock row shows the addresses heard for its ID nearby; its [Add] still prefills no address', async () => {
    const addresses = ['192.168.0.31:47120', '[fe80::1]:47120']
    await mount(
      state({
        knocks: [knock(NEAR_ID, { name: 'study-pc', count: 2 })],
        nearby: [{ id: NEAR_ID, name: 'study-pc', addresses, last_seen_ms: 0 }],
      }),
    )
    const shown = Array.from(knockOf(NEAR_ID).querySelectorAll('bdi[data-outside]')).map(el => el.textContent)
    expect(shown).toEqual(['study-pc', ...addresses])
    // Unauthenticated, so never without the ID end (ADR-0465 d4).
    expect(knockOf(NEAR_ID).textContent).toContain('4e0a4e0a')
    await click(within(knockOf(NEAR_ID)).getByTestId('pc-knock-add'))
    expect(lastDialog()).toEqual({ kind: 'add', prefill: { id: NEAR_ID, name: 'study-pc' } })
  })

  it('the master switch waits alone: busy with a spinner after 1 s, then back at the daemon\'s state with the no-answer line', async () => {
    const s = { ...fresh(), requests: [request('add')], knocks: [knock(PC_ID)] }
    await mount(s)
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork')).toHaveLength(1)
    expect(screen.getByTestId('pc-switch').getAttribute('aria-busy')).toBe('true')
    for (const id of ['peers-deny', 'pc-knock-ignore', 'pc-method-lan']) expect(isOff(screen.getByTestId(id))).toBe(false)
    const spinner = () => screen.getByTestId('pc-switch-section').querySelector('.engram-loading-spinner')
    await advance(SHOW_AFTER_MS - 1)
    expect(spinner()).toBeNull()
    await advance(1)
    expect(spinner()).not.toBeNull()
    await reply({ error: noAnswer('peer.setNetwork') })
    expect(screen.getByTestId('pc-switch-row-error').textContent).toBe(t('pcLink.noAnswerSwitch'))
    expect(isOn(screen.getByTestId('pc-switch'))).toBe(false)
    expect(spinner()).toBeNull()
  })

  it('the new-key confirm waits open ("Making a new key…"); with no answer it closes, says so in This PC and does not open again', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    const reply = holdCommand(state(), 'peer.regenerateKey')
    const confirm = screen.getByTestId('pc-new-key-confirm')
    await click(confirm)
    expect(sent('peer.regenerateKey')).toHaveLength(1)
    expect(screen.getByRole('alertdialog', { name: t('pcLink.newKeyTitle') })).toBeTruthy()
    expect(isOff(confirm)).toBe(true)
    await click(confirm)
    expect(sent('peer.regenerateKey')).toHaveLength(1)
    await advance(SHOW_AFTER_MS)
    expect(confirm.textContent).toBe(t('pcLink.makingNewKey'))
    await reply({ error: noAnswer('peer.regenerateKey') })
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(within(screen.getByTestId('pc-this')).getByRole('status').textContent).toBe(t('pcLink.noAnswerNewKey'))
    expect(within(screen.getByTestId('pc-new-key-row')).queryByRole('status')).toBeNull()
    await advance(5000)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.regenerateKey')).toHaveLength(1)
  })

  it('while the new key is made only the confirm\'s Close closes it — Esc, the backdrop and Enter elsewhere do nothing', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    const reply = holdCommand(state(), 'peer.regenerateKey')
    await click(screen.getByTestId('pc-new-key-confirm'))
    const dialog = screen.getByRole('alertdialog', { name: t('pcLink.newKeyTitle') })
    const close = within(dialog).getByTestId('pc-new-key-cancel')
    expect(close.textContent).toBe(t('pcLink.close'))
    fireEvent.keyDown(close, { key: 'Escape' })
    fireEvent.keyDown(within(dialog).getByTestId('pc-new-key-confirm'), { key: 'Enter' })
    fireEvent.keyDown(dialog, { key: 'Enter' })
    browserMouseDown(screen.getByTestId('pc-new-key-overlay'))
    await act(async () => {})
    expect(screen.getByRole('alertdialog', { name: t('pcLink.newKeyTitle') })).toBeTruthy()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-new-key-cancel'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await reply({ ok: { outcome: 'applied', message: 'm', request: null, id: PC_ID } })
    expect(within(screen.getByTestId('pc-new-key-row')).getByRole('status').textContent).toBe(t('peers.regenerated', { id: groupId(PC_ID) }))
  })

  /** What a leave reads of this panel — its runs open now. */
  const inFlight = () => registrationOf('s1')?.inFlight() ?? []
  const lateLogs = (spy: { mock: { calls: unknown[][] } }) => spy.mock.calls.filter(([first]) => String(first).startsWith('[daemonWait]'))

  it('a knock row whose PC a push takes away while its [Ignore] waits: the run stays in the scope, its outcome shows below the rows, nothing logged late', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    try {
      const s = state({ knocks: [knock(PC_ID)] })
      await mount(s)
      const reply = holdCommand(s, 'peer.ignore')
      await click(screen.getByTestId('pc-knock-ignore'))
      push(state())
      expect(inFlight()).toHaveLength(1)
      const open = inFlight()[0]
      await reply({ error: noAnswer('peer.ignore') })
      await expect(open).resolves.toStrictEqual({ outcome: 'noAnswer', label: 'pcLink.noAnswerIgnore' })
      expect(inFlight()).toHaveLength(0)
      expect(within(screen.getByTestId('pc-knocks')).getByRole('status').textContent).toBe(t('pcLink.noAnswerIgnore'))
      expect(lateLogs(warn)).toEqual([])
      expect(lateLogs(info)).toEqual([])
    } finally {
      warn.mockRestore()
      info.mockRestore()
    }
  })

  it('a request whose row a push takes while its answer waits: the run stays in the scope, its section shows the refusal, nothing logged late', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const s = state({ requests: [request('add'), request('add', { request: 'r2' })] })
      await mount(s)
      const reply = holdCommand(s, 'peer.deny')
      await click(within(cardOf('r1')).getByTestId('peers-deny'))
      push(state({ requests: [request('add', { request: 'r2' })] }))
      expect(inFlight()).toHaveLength(1)
      const open = inFlight()[0]
      await reply({ error: new BusCommandError({ code: 'INTERNAL', message: 'could not save the decision' }) })
      await expect(open).resolves.toStrictEqual({
        outcome: 'failed',
        refusal: { code: 'INTERNAL', detail: 'could not save the decision', tag: 'answer' },
      })
      expect(inFlight()).toHaveLength(0)
      expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toContain('could not save the decision')
      expect(lateLogs(warn)).toEqual([])
    } finally {
      warn.mockRestore()
    }
  })

  it('the panel itself unmounted while a row waits: the outcome is logged as late', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const s = state({ knocks: [knock(PC_ID)] })
      await mount(s)
      const reply = holdCommand(s, 'peer.ignore')
      await click(screen.getByTestId('pc-knock-ignore'))
      cleanup()
      await reply({ error: noAnswer('peer.ignore') })
      expect(lateLogs(warn)).toHaveLength(1)
    } finally {
      warn.mockRestore()
    }
  })

  it.each([
    [
      'a refusal',
      () => new BusCommandError({ code: 'INTERNAL', message: 'could not save the decision' }),
      `${en.pcLink.refusedAnswer} ${en.pcLink.refusalTryAgain} could not save the decision`,
    ],
    ['no answer', () => noAnswer('peer.approve'), en.pcLink.noAnswerAnswer],
    ['NOT_FOUND', () => notFound(), en.pcLink.noLongerWaiting],
  ] as const)('the only card gone before its answer settles (%s): Requests to confirm stays to show the line', async (_name, error, line) => {
    const s = state({ requests: [request('add')] })
    await mount(s)
    const reply = holdCommand(state(), 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    push(state())
    await reply({ error: error() })
    await advance(HOLD_MS)
    expect(document.querySelector('[data-request]')).toBeNull()
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(line)
  })

  it('a line for a card still listed stays when a new request shows; an answer sent then clears it', async () => {
    await mount(state({ requests: [request('add')] }))
    const reply = holdCommand(state({ requests: [request('add')] }), 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    await reply({ error: noAnswer('peer.approve') })
    const both = state({ requests: [request('add'), request('add', { request: 'r3' })] })
    push(both)
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(t('pcLink.noAnswerAnswer'))
    const second = holdCommand(both, 'peer.deny')
    await click(within(cardOf('r3')).getByTestId('peers-deny'))
    expect(within(screen.getByTestId('pc-requests')).queryByRole('status')).toBeNull()
    await second({ ok: {} })
  })

  it('a kept line in Requests to confirm goes when a request not listed before shows there — not under the new card', async () => {
    await mount(state({ requests: [request('add')] }))
    const reply = holdCommand(state(), 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    push(state())
    await reply({ error: noAnswer('peer.approve') })
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(t('pcLink.noAnswerAnswer'))
    push(state({ requests: [request('add', { request: 'r3' })] }))
    expect(within(screen.getByTestId('pc-requests')).queryByRole('status')).toBeNull()
    expect(document.querySelector('[data-request="r3"]')).not.toBeNull()
  })

  // ADR-0519: the daemon consumes the request (a push may go out) before it asks again, and its reply and the push listing the new
  //   request come in either order — the re-asked line stays under the new card in both.
  it.each([
    ['the reply before the push that lists the new request', 'replyFirst'],
    ['the push that lists the new request before the reply', 'pushFirst'],
  ] as const)('a re-asked answer keeps its line with %s; answering the new request clears it', async (_name, order) => {
    await mount(state({ requests: [request('regenerateKey')] }))
    const again = state({ requests: [request('regenerateKey', { request: 'r2' })] })
    const reply = holdCommand(again, 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    push(state())
    const refused = new BusCommandError({
      code: 'CONFLICT',
      message: 'the request would now make a fresh start — asked again as r2',
      args: { reason: 'reasked', reask: 'asked', request: 'r2' },
    })
    if (order === 'pushFirst') push(again)
    await reply({ error: refused })
    if (order === 'replyFirst') push(again)
    const line = () => within(screen.getByTestId('pc-requests')).queryByRole('status')
    expect(line()?.textContent).toBe(`${en.pcLink.reaskedAsked} the request would now make a fresh start — asked again as r2`)
    expect(document.querySelector('[data-request="r2"]')).not.toBeNull()
    const second = holdCommand(again, 'peer.deny')
    await click(within(cardOf('r2')).getByTestId('peers-deny'))
    expect(line()).toBeNull()
    await second({ ok: {} })
  })

  it('the only system question gone before its refusal: its group stays in This PC to show the line, until a new question shows', async () => {
    const q = request('acceptList', { agent_id: null, agent_name: null })
    await mount(state({ requests: [q] }))
    const reply = holdCommand(state(), 'peer.approve')
    await click(screen.getByTestId('peers-accept'))
    push(state())
    await reply({ error: new BusCommandError({ code: 'INTERNAL', message: 'list not saved' }) })
    expect(within(screen.getByTestId('pc-system-questions')).getByRole('status').textContent).toBe(
      `${en.pcLink.refusedAnswer} ${en.pcLink.refusalTryAgain} list not saved`,
    )
    push(state({ requests: [request('adopt', { request: 'q2', agent_id: null, agent_name: null })] }))
    expect(within(screen.getByTestId('pc-system-questions')).queryByRole('status')).toBeNull()
  })

  it('NOT_FOUND is a refusal to the wait scope (a leave must not read it as sent) while the row says its plain line', async () => {
    const s = state({ knocks: [knock(PC_ID)] })
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    await click(screen.getByTestId('pc-knock-ignore'))
    const open = inFlight()[0]
    await reply({ error: notFound() })
    await expect(open).resolves.toStrictEqual({
      outcome: 'failed',
      refusal: { code: 'NOT_FOUND', detail: 'nothing there', tag: 'ignore' },
      label: 'pcLink.ignoreGone',
    })
    expect(within(screen.getByTestId('pc-knocks')).getByRole('status').textContent).toBe(t('pcLink.ignoreGone'))
  })

  // ADR-0519: each control's refusal names its own operation — in the line and in the one console line.
  it.each([
    [
      'the switch',
      'peer.setNetwork',
      new BusCommandError({ code: 'CONFLICT', message: 'the peer link is restarting', args: { reason: 'link_down' } }),
      async () => click(screen.getByTestId('pc-switch')),
      () => screen.getByTestId('pc-switch-row-error'),
      `${en.pcLink.refusedSetting} ${en.pcLink.refusalLinkDown} the peer link is restarting`,
      '[networkSwitch] refused:',
    ],
    [
      'the new-key confirm',
      'peer.regenerateKey',
      new BusCommandError({ code: 'INTERNAL', message: 'key not saved' }),
      async () => {
        await click(screen.getByTestId('pc-new-key'))
        await click(screen.getByTestId('pc-new-key-confirm'))
      },
      () => within(screen.getByTestId('pc-new-key-row')).getByRole('status'),
      `${en.pcLink.refusedNewKey} ${en.pcLink.refusalTryAgain} key not saved`,
      '[newKey] refused:',
    ],
    [
      'a method',
      'peer.setNetwork',
      new BusCommandError({ code: 'CONFLICT', message: 'the switch is off', args: { reason: 'link_off' } }),
      async () => click(method('relay')),
      () => screen.getByTestId('pc-relay-value-error'),
      `${en.pcLink.refusedSetting} ${en.pcLink.refusalLinkOff} the switch is off`,
      '[methods] refused:',
    ],
  ] as const)('a refusal of %s shows its line and is logged once under its operation', async (_name, command, error, press, status, text, prefix) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const s = state()
      await mount(s)
      const reply = holdCommand(s, command)
      await press()
      await reply({ error })
      expect(status().textContent).toBe(text)
      expect(warn.mock.calls.filter(([first]) => String(first).includes('refused:'))).toEqual([[prefix, JSON.stringify(`${error.code}: ${error.message.slice(error.code.length + 2)}`)]])
    } finally {
      warn.mockRestore()
    }
  })

  it('the master switch is aria-busy while its send waits — told apart from plain off', async () => {
    const s = fresh()
    await mount(s)
    expect(screen.getByTestId('pc-switch').getAttribute('aria-busy')).toBeNull()
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(screen.getByTestId('pc-switch'))
    expect(screen.getByTestId('pc-switch').getAttribute('aria-busy')).toBe('true')
    await reply({ ok: {} })
    expect(screen.getByTestId('pc-switch').getAttribute('aria-busy')).toBeNull()
  })

  it('while the new key is made, the confirm\'s Cancel says Close — closing does not stop it', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    expect(screen.getByTestId('pc-new-key-cancel').textContent).toBe(t('peers.cancel'))
    const reply = holdCommand(state(), 'peer.regenerateKey')
    await click(screen.getByTestId('pc-new-key-confirm'))
    expect(screen.getByTestId('pc-new-key-cancel').textContent).toBe(t('pcLink.close'))
    await click(screen.getByTestId('pc-new-key-cancel'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await reply({ ok: { outcome: 'applied', message: 'm', request: null, id: PC_ID } })
    expect(client.peerCommand.mock.calls.filter(([n]) => n === 'peer.regenerateKey')).toHaveLength(1)
    expect(within(screen.getByTestId('pc-new-key-row')).getByRole('status').textContent).toBe(t('peers.regenerated', { id: groupId(PC_ID) }))
  })

  it.each([
    ['a middle row', 1, ['k0', 'k2'], 'k2'],
    ['the last row', 2, ['k0', 'k1'], 'k1'],
  ] as const)('an ignored knock row that had the focus (%s) hands it to the [Ignore] now at its place, else the one before', async (_name, gone, left, to) => {
    const ids = { k0: '0'.repeat(64), k1: '1'.repeat(64), k2: '2'.repeat(64) }
    const all = (['k0', 'k1', 'k2'] as const).map(k => knock(ids[k]))
    const s = state({ knocks: all })
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    const button = within(knockOf(all[gone].id)).getByTestId('pc-knock-ignore')
    button.focus()
    await click(button)
    await reply({ ok: { ignored: true } })
    push(state({ knocks: left.map(k => knock(ids[k])) }))
    await advance(HOLD_MS)
    expect(document.activeElement).toBe(within(knockOf(ids[to])).getByTestId('pc-knock-ignore'))
  })

  it('the only knock row ignored with the focus on its [Ignore], the push removing it before the answer: the section stays and its heading takes the focus', async () => {
    const s = state({ knocks: [knock(PC_ID)] })
    await mount(s)
    const reply = holdCommand(state(), 'peer.ignore')
    screen.getByTestId('pc-knock-ignore').focus()
    await click(screen.getByTestId('pc-knock-ignore'))
    push(state())
    // The row keeps its place, and the focus, for a second.
    expect(document.activeElement).toBe(screen.getByTestId('pc-knock-ignore'))
    await reply({ ok: { ignored: true } })
    await advance(HOLD_MS)
    const heading = within(screen.getByTestId('pc-knocks')).getByRole('heading', { name: t('pcLink.knocks') })
    expect(document.activeElement).toBe(heading)
    expect(within(screen.getByTestId('pc-knocks')).getByRole('status').textContent).toBe(t('peers.done'))
    // Its line keeps it after the focus has left.
    act(() => screen.getByTestId('pc-add').focus())
    expect(screen.getByTestId('pc-knocks')).toBeTruthy()
  })

  it('a knock section without rows or a line goes when the focus leaves it', async () => {
    const s = state({ knocks: [knock(PC_ID)] })
    await mount(s)
    screen.getByTestId('pc-knock-ignore').focus()
    push(state())
    expect(document.activeElement).toBe(within(screen.getByTestId('pc-knocks')).getByRole('heading', { name: t('pcLink.knocks') }))
    act(() => screen.getByTestId('pc-add').focus())
    expect(screen.queryByTestId('pc-knocks')).toBeNull()
  })

  it('one push removing the focused row and the one before it: the focus goes to the nearest row still listed', async () => {
    const ids = ['0', '1', '2', '3'].map(c => c.repeat(64))
    const s = state({ knocks: ids.map(id => knock(id)) })
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    const button = within(knockOf(ids[3])).getByTestId('pc-knock-ignore')
    button.focus()
    await click(button)
    await reply({ ok: { ignored: true } })
    push(state({ knocks: [knock(ids[0]), knock(ids[1])] }))
    await advance(HOLD_MS)
    expect(document.activeElement).toBe(within(knockOf(ids[1])).getByTestId('pc-knock-ignore'))
  })

  it.each([
    ['with a nearby PC listed', [{ id: NEAR_ID, name: 'study-pc', addresses: [] as string[], last_seen_ms: 0 }]],
    ['with Local network off', []],
  ])('the only knock row going with the focus hands it to its section heading (%s) — PCs nearby is a section of its own', async (_name, nearby) => {
    const base = state({ knocks: [knock(PC_ID)], nearby })
    const s = nearby.length === 0 ? { ...base, network: { ...base.network!, lan: false } } : base
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    screen.getByTestId('pc-knock-ignore').focus()
    await click(screen.getByTestId('pc-knock-ignore'))
    await reply({ ok: { ignored: true } })
    push({ ...s, knocks: [] })
    await advance(HOLD_MS)
    const heading = within(screen.getByTestId('pc-knocks')).getByRole('heading', { name: t('pcLink.knocks') })
    expect(document.activeElement).toBe(heading)
    // Focusable only until it loses the focus — it is no tab stop afterwards.
    act(() => heading.blur())
    expect(heading.hasAttribute('tabindex')).toBe(false)
  })

  it('a key made after a no-answer takes that line out of This PC', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    let reply = holdCommand(state(), 'peer.regenerateKey')
    await click(screen.getByTestId('pc-new-key-confirm'))
    await reply({ error: noAnswer('peer.regenerateKey') })
    expect(within(screen.getByTestId('pc-this')).getByRole('status').textContent).toBe(t('pcLink.noAnswerNewKey'))
    // A while later: this confirm does not follow the one before (ADR-0547).
    await advance(MODAL_GUARD_MS)
    await click(screen.getByTestId('pc-new-key'))
    reply = holdCommand(state(), 'peer.regenerateKey')
    await click(screen.getByTestId('pc-new-key-confirm'))
    await reply({ ok: { outcome: 'applied', message: 'm', request: null, id: PC_ID } })
    // The new-ID-key row sits in This PC; its own line is the only one left there.
    expect(within(screen.getByTestId('pc-this')).queryByText(t('pcLink.noAnswerNewKey'))).toBeNull()
    expect(within(screen.getByTestId('pc-new-key-row')).getByRole('status').textContent).toBe(t('peers.regenerated', { id: groupId(PC_ID) }))
  })

  it('a new-key confirm cancelled while the key is made still shows the outcome, and its button stays off until then', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    const reply = holdCommand(state(), 'peer.regenerateKey')
    await click(screen.getByTestId('pc-new-key-confirm'))
    await click(screen.getByTestId('pc-new-key-cancel'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(isOff(screen.getByTestId('pc-new-key'))).toBe(true)
    await reply({ ok: { outcome: 'applied', message: 'm', request: null, id: PC_ID } })
    expect(within(screen.getByTestId('pc-new-key-row')).getByRole('status').textContent).toBe(t('peers.regenerated', { id: groupId(PC_ID) }))
    expect(isOff(screen.getByTestId('pc-new-key'))).toBe(false)
  })
})

describe('a failed read', () => {
  it('a failed read after an action says the shown state may be stale; the next state received takes the line away', async () => {
    await mount(state())
    expect(screen.queryByTestId('pc-read-failed')).toBeNull()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.list') throw new Error('connection down')
      return {}
    })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(screen.getByTestId('pc-switch'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { enabled: false })
    expect(screen.getByTestId('pc-read-failed').textContent).toBe(t('pcLink.readFailedStale'))
    expect(screen.getByTestId('pc-switch-section')).toBeTruthy()
    push(fresh())
    expect(screen.queryByTestId('pc-read-failed')).toBeNull()
    warn.mockRestore()
  })

})

describe('the store', () => {
  it('a read answer that comes after a broadcast does not overwrite it', async () => {
    let answer: (s: PeerState) => void = () => {}
    client.peerCommand.mockImplementation(() => new Promise(resolve => (answer = resolve as (s: PeerState) => void)))
    const reading = usePeerStore.getState().read()
    usePeerStore.getState().receive(state({ id: 'from-broadcast' }))
    answer(state({ id: 'from-read' }))
    await reading
    expect(usePeerStore.getState().state?.id).toBe('from-broadcast')
  })

  it('a read failure that comes after a broadcast does not mark the newer state stale', async () => {
    let fail: (e: Error) => void = () => {}
    client.peerCommand.mockImplementation(() => new Promise((_, reject) => (fail = reject)))
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const reading = usePeerStore.getState().read()
    usePeerStore.getState().receive(state({ id: 'from-broadcast' }))
    fail(new Error('connection down'))
    await reading
    expect(usePeerStore.getState().readFailed).toBe(false)
    warn.mockRestore()
  })

  it('read() comes to ok with its own answer, kept', async () => {
    client.peerCommand.mockImplementation(async () => state({ id: 'from-read' }))
    await expect(usePeerStore.getState().read()).resolves.toEqual({ ok: state({ id: 'from-read' }) })
    expect(usePeerStore.getState().state?.id).toBe('from-read')
  })

  it('of two reads the answer of the later one stays, whichever comes last (ADR-0548: an older read is dropped)', async () => {
    const answers: Array<(s: PeerState) => void> = []
    client.peerCommand.mockImplementation(() => new Promise(resolve => answers.push(resolve as (s: PeerState) => void)))
    const first = usePeerStore.getState().read()
    const second = usePeerStore.getState().read()
    answers[1](state({ id: 'later' }))
    await expect(second).resolves.toMatchObject({ ok: { id: 'later' } })
    answers[0](state({ id: 'earlier' }))
    await expect(first).resolves.toEqual({ failed: true })
    expect(usePeerStore.getState().state?.id).toBe('later')
  })

  it.each([
    ['a broadcast came during the call', () => usePeerStore.getState().receive(state({ id: 'from-broadcast' }))],
    ['a drop came during the call', () => usePeerStore.getState().dropRequests()],
  ])('read() comes to failed when %s — its answer is not kept', async (_name, meanwhile) => {
    usePeerStore.getState().receive(state({ id: 'before' }))
    let answer: (s: PeerState) => void = () => {}
    client.peerCommand.mockImplementation(() => new Promise(resolve => (answer = resolve as (s: PeerState) => void)))
    const reading = usePeerStore.getState().read()
    meanwhile()
    answer(state({ id: 'from-read' }))
    await expect(reading).resolves.toEqual({ failed: true })
    expect(usePeerStore.getState().state?.id).not.toBe('from-read')
  })

  it('read() comes to failed when the call fails', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    client.peerCommand.mockImplementation(async () => {
      throw new Error('connection down')
    })
    await expect(usePeerStore.getState().read()).resolves.toEqual({ failed: true })
    warn.mockRestore()
  })

  it('a read that fails after a drop came meanwhile still shows the stale line', async () => {
    await mount(state())
    let fail: (e: Error) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.list' ? new Promise((_, reject) => (fail = reject)) : Promise.resolve({}),
    )
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(screen.getByTestId('pc-switch'))
    act(() => usePeerStore.getState().dropRequests())
    await act(async () => fail(new Error('connection down')))
    expect(screen.getByTestId('pc-read-failed').textContent).toBe(t('pcLink.readFailedStale'))
    warn.mockRestore()
  })
})

// ADR-0548 decision 4: a leave over this panel's real registration — what is typed goes first, and only what did not land is asked about.
describe('the leave prompt over this panel', () => {
  afterEach(() => {
    act(() => askedLeave()?.settle(false))
  })

  async function leave() {
    let answer: boolean | undefined
    await act(async () => {
      void confirmLeave(['s1']).then(r => (answer = r))
    })
    return () => answer
  }

  it('a value still typed is sent first; it lands and the leave goes on with nothing asked', async () => {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    type('pc-relay-value', 'https://relay.example')
    const answer = await leave()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay: 'https://relay.example' }]])
    expect(answer()).toBe(true)
    expect(screen.queryByTestId('leave-prompt-overlay')).toBeNull()
  })

  // T-283
  it('a leave by a key with the Name still being typed sends it and waits; Cancel gives the focus back to the field', async () => {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    const frame = screen.getByTestId('panel')
    frame.className = 'engram-slot-frame'
    frame.dataset.slotId = 's1'
    const name = screen.getByTestId('pc-name')
    act(() => name.focus())
    type('pc-name', 'study')
    holdCommand(fresh(), 'peer.setNetwork')
    const answer = await leave()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'study' }]])
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    expect(answer()).toBeUndefined()
    await click(screen.getByTestId('leave-prompt-cancel'))
    expect(answer()).toBe(false)
    expect(document.activeElement).toBe(name)
  })

  /** Mounts the panel in slot `s1`'s frame with the focus in the Name; `text` typed there. */
  async function typingName(text: string) {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    const frame = screen.getByTestId('panel')
    frame.className = 'engram-slot-frame'
    frame.dataset.slotId = 's1'
    const name = screen.getByTestId('pc-name')
    act(() => name.focus())
    type('pc-name', text)
    return name
  }

  it('a leave by a key with the saved name typed again in the Name goes on unasked with the focus still there; the next blur sends nothing', async () => {
    const name = await typingName('x')
    type('pc-name', '')
    const answer = await leave()
    expect(answer()).toBe(true)
    expect(document.activeElement).toBe(name)
    act(() => name.blur())
    expect(sent('peer.setNetwork')).toEqual([])
    expect(value('pc-name')).toBe('')
  })

  // ADR-0548 decision 4: the leave would drop it.
  it('a leave by a key with a name the name rule refuses in the Name is asked and sends nothing; Cancel gives the focus back, the text still there', async () => {
    const name = await typingName('office pc')
    const answer = await leave()
    expect(answer()).toBeUndefined()
    expect(screen.queryByTestId('leave-prompt-waiting')).toBeNull()
    await click(screen.getByTestId('leave-prompt-cancel'))
    expect(answer()).toBe(false)
    expect(document.activeElement).toBe(name)
    act(() => name.blur())
    expect(sent('peer.setNetwork')).toEqual([])
    expect(value('pc-name')).toBe('office pc')
  })

  it('a typed Name is sent once: the leave goes on after its answer, and neither the focus it gives back nor the panel going sends it again', async () => {
    const name = await typingName('study')
    const reply = holdCommand(fresh(), 'peer.setNetwork')
    const answer = await leave()
    await reply({ ok: { outcome: 'applied' } })
    expect(answer()).toBe(true)
    expect(document.activeElement).toBe(name)
    act(() => name.blur())
    act(() => name.focus())
    cleanup()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'study' }]])
  })

  it.each([
    ['refused', () => new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'relay: not a URL' }), 'relay: not a URL'],
    ['not answered', () => noAnswer('peer.setNetwork'), en.pcLink.noAnswerMethods],
  ] as const)('a value %s keeps the view open with the question and the typed text; [Leave] drops it', async (_name, error, text) => {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    type('pc-relay-value', 'nope')
    const reply = holdCommand(fresh(), 'peer.setNetwork')
    const answer = await leave()
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    await reply({ error: error() })
    expect(screen.getByTestId('leave-prompt-error').textContent).toContain(text)
    expect(screen.getByTestId('pc-relay-value-error').textContent).toContain(text)
    expect(value('pc-relay-value')).toBe('nope')
    expect(answer()).toBeUndefined()
    await advance(MODAL_GUARD_MS)
    await click(screen.getByTestId('leave-prompt-leave'))
    expect(answer()).toBe(true)
  })

  it('a value refused before is asked about without sending it again', async () => {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    type('pc-relay-value', 'nope')
    const reply = holdCommand(fresh(), 'peer.setNetwork')
    enterIn('pc-relay-value')
    await reply({ error: new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'no' }) })
    const answer = await leave()
    expect(screen.getByRole('alertdialog', { name: t('pcLink.leaveTitle') })).toBeTruthy()
    expect(sent('peer.setNetwork')).toHaveLength(1)
    await click(screen.getByTestId('leave-prompt-cancel'))
    expect(answer()).toBe(false)
    expect(value('pc-relay-value')).toBe('nope')
  })

  it("a leave waiting for a card's answer whose approval was used up stops with that line, not the card's \"no longer waiting\"", async () => {
    const s = state({ requests: [request('add')] })
    await mount(s)
    render(<LeavePrompt label="main" />)
    const reply = holdCommand(state(), 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    await leave()
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    const detail = 'the request was approved and is used up, but applying it failed: no trusted PC has the ID'
    await reply({ error: new BusCommandError({ code: 'NOT_FOUND', message: detail, args: { reason: 'applied_failed' } }) })
    expect(screen.getByTestId('leave-prompt-error').querySelector('p')!.textContent).toBe(`${en.pcLink.refusedAppliedFailed} ${detail}`)
    // The card's own line says the same (`act`'s not-found branch).
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(`${en.pcLink.refusedAppliedFailed} ${detail}`)
  })

})

describe("a PC's Remove — the row's Remove… and its confirm (ADR-0518 d2)", () => {
  const rowOf = (id: string) => document.querySelector(`[data-pc="${id}"]`) as HTMLElement
  /** The row's ⋮, which the focus comes back to. */
  const more = (id: string = PC_ID) => within(rowOf(id)).getByTestId('pc-more')
  /** Whether Remove… is off in the menu of that row. */
  async function removeIsOff(id: string = PC_ID): Promise<boolean> {
    await click(more(id))
    const off = isOff(document.querySelector<HTMLElement>('[data-pc-menu-item="remove"], [data-pc-menu-disabled="remove"]')!)
    act(() => void fireEvent.mouseDown(document.body))
    return off
  }
  const line = () => screen.getByTestId('pc-others-line').textContent
  const confirmButton = () => screen.getByTestId('pc-remove-confirm')
  const cancelButton = () => screen.getByTestId('pc-remove-cancel')
  /** Opens the confirm from the row and presses its [Remove]. */
  async function removeFromRow(id: string = PC_ID) {
    await rowAction('remove', id)
    await click(confirmButton())
  }

  it('Remove… opens one confirm from the page — no dialog asked of the seam; Cancel has the focus, Enter cancels and sends nothing', async () => {
    await mount(state({ pcs: [pc('online')] }))
    await rowAction('remove')
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('heading').textContent).toBe(t('pcLink.removeTitle', { name: 'office' }))
    // One dialog at a time (settings-ui rule 11): the confirm is the only modal and the edit seam was not asked.
    expect(document.querySelectorAll('[role="dialog"], [role="alertdialog"]')).toHaveLength(1)
    expect(keys.paused).toEqual([true])
    expect(dialogs.requests).toEqual([])
    expect(document.activeElement).toBe(within(dialog).getByTestId('pc-remove-cancel'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Enter' })
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.remove')).toEqual([])
    expect(document.activeElement).toBe(more())
  })

  it("only the confirm's [Remove] removes, on its first press; removed and saved closes it, the row goes and no line shows", async () => {
    await mount(state({ pcs: [pc('online')] }))
    // The list read after the answer no longer has the PC.
    const reply = holdCommand(state(), 'peer.remove')
    await rowAction('remove')
    await click(confirmButton())
    expect(sent('peer.remove')).toEqual([['peer.remove', { id: PC_ID }]])
    push(state())
    // The confirm waits for its own outcome after the push took the row.
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    await reply({ ok: { id: PC_ID, name: 'office', saved: true, message: 'm' } })
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(rowOf(PC_ID)).toBeNull()
    expect(line()).toBe('')
    // The row is gone, so the focus goes to the section's [Add PC].
    expect(document.activeElement).toBe(screen.getByTestId('pc-add'))
  })

  it('a refusal shows in the confirm and its buttons turn back on (settings-ui rule 6)', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' }) })
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('status').textContent).toBe(`${t('pcLink.refusedRemove')} the peer link is not running`)
    expect(cancelButton().textContent).toBe(t('peers.cancel'))
    expect(isOff(cancelButton())).toBe(false)
    expect(isOff(confirmButton())).toBe(false)
    expect(line()).toBe('')
  })

  it('no answer shows the no-answer line in the confirm; [Remove] and [Cancel] are on again and a second press sends again (T-222)', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    let reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await reply({ error: noAnswer('peer.remove') })
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect(cancelButton().textContent).toBe(t('peers.cancel'))
    expect(isOff(cancelButton())).toBe(false)
    expect(isOff(confirmButton())).toBe(false)
    reply = holdCommand(s, 'peer.remove')
    await click(confirmButton())
    expect(sent('peer.remove')).toEqual([
      ['peer.remove', { id: PC_ID }],
      ['peer.remove', { id: PC_ID }],
    ])
    // A new send clears the line it showed.
    expect(within(dialog).queryByRole('status')).toBeNull()
    await reply({ ok: { id: PC_ID, name: 'office', saved: true, message: 'm' } })
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('no answer after a push took the row: the confirm keeps its [Remove], and a NOT_FOUND then closes it with the section line', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    let reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    push(state())
    await reply({ error: noAnswer('peer.remove') })
    expect(within(screen.getByRole('alertdialog')).getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect(isOff(confirmButton())).toBe(false)
    reply = holdCommand(state(), 'peer.remove')
    await click(confirmButton())
    expect(sent('peer.remove')).toHaveLength(2)
    await reply({ error: notFound() })
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(line()).toBe(t('pcLink.ignoreGone'))
  })

  it('a push dropping the PC takes away a confirm that has sent nothing in that same commit — nothing is sent, and it does not come back when the ID is listed again', async () => {
    // What each commit shows, read in a layout effect after the tab's — the confirm must be gone in the commit that drops the row.
    const frames: { row: boolean; confirm: boolean }[] = []
    function Probe() {
      usePeerStore(x => x.state)
      useLayoutEffect(() => {
        frames.push({ row: document.querySelector('[data-pc]') !== null, confirm: screen.queryByRole('alertdialog') !== null })
      })
      return null
    }
    const s = state({ pcs: [pc('online')] })
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? s : {}))
    render(
      <>
        <div data-testid="panel" style={{ overflow: 'auto' }}>
          <Panel />
        </div>
        <Probe />
      </>,
    )
    await act(async () => {})
    await rowAction('remove')
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    push(state())
    expect(frames.some(f => !f.row)).toBe(true)
    expect(frames.filter(f => !f.row && f.confirm)).toEqual([])
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add'))
    push(s)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.remove')).toEqual([])
  })

  it('a refused Remove removed nothing: a push dropping the PC afterwards takes the confirm away too', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' }) })
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    push(state())
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.remove')).toHaveLength(1)
  })

  it('a refusal after a push dropped the PC closes the confirm and its line goes to the Other PCs section line', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(state(), 'peer.remove')
    await removeFromRow()
    push(state())
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' }) })
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(line()).toBe(`${t('pcLink.refusedRemove')} the peer link is not running`)
    expect(sent('peer.remove')).toHaveLength(1)
  })

  it('the PC dropped and listed again while its Remove waits: the confirm closes, a refusal then shows in the section line, nothing more is sent', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    push(state())
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    push(s)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' }) })
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(line()).toBe(`${t('pcLink.refusedRemove')} the peer link is not running`)
    expect(sent('peer.remove')).toHaveLength(1)
  })

  it('the PC listed again after no answer: the confirm closes with its no-answer line in the section line, and no second send is possible from it', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(state(), 'peer.remove')
    await removeFromRow()
    push(state())
    await reply({ error: noAnswer('peer.remove') })
    expect(within(screen.getByRole('alertdialog')).getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    push(s)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(line()).toBe(t('pcLink.noAnswerChange'))
    expect(screen.queryByTestId('pc-remove-confirm')).toBeNull()
    expect(sent('peer.remove')).toHaveLength(1)
  })

  it('a Remove waiting when the push drops the PC keeps its confirm, which closes on its own outcome', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(state(), 'peer.remove')
    await removeFromRow()
    push(state())
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    await reply({ ok: { id: PC_ID, name: 'office', saved: true, message: 'm' } })
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it("the answer before the push: the focus goes back to the row's ⋮, then to [Add PC] when the push takes the row", async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    // The read after the answer still lists the PC; the push that drops it comes later.
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await reply({ ok: { id: PC_ID, name: 'office', saved: true, message: 'm' } })
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(more())
    push(state())
    expect(rowOf(PC_ID)).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add'))
  })

  it("Close while it waits, then the push: the focus goes back to the row's ⋮, then to [Add PC] when the push takes the row", async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(state(), 'peer.remove')
    await removeFromRow()
    await click(cancelButton())
    expect(document.activeElement).toBe(more())
    push(state())
    expect(rowOf(PC_ID)).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add'))
    await reply({ ok: { id: PC_ID, name: 'office', saved: true, message: 'm' } })
    expect(document.activeElement).toBe(screen.getByTestId('pc-add'))
  })

  it.each([
    ['removed but not saved', { ok: { id: PC_ID, name: 'office', saved: false, message: 'm' } }, () => t('pcLink.removeNotSaved')],
    ['no longer listed (NOT_FOUND)', { error: notFound() }, () => t('pcLink.ignoreGone')],
  ] as const)('%s closes the confirm and shows in the Other PCs section line', async (_name, answer, text) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await reply(answer)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(line()).toBe(text())
    warn.mockRestore()
  })

  it('while it waits: Removing… after 1 s and only Close closes the confirm; the row\'s Remove… is off, the rest of the tab is not held', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    const dialog = screen.getByRole('alertdialog')
    expect(isOff(confirmButton())).toBe(true)
    expect(cancelButton().textContent).toBe(t('pcLink.close'))
    await advance(SHOW_AFTER_MS)
    expect(confirmButton().textContent).toBe(t('pcLink.removing'))
    fireEvent.keyDown(confirmButton(), { key: 'Escape' })
    fireEvent.keyDown(confirmButton(), { key: 'Enter' })
    fireEvent.keyDown(dialog, { key: 'Enter' })
    browserMouseDown(screen.getByTestId('pc-remove-overlay'))
    await act(async () => {})
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    fireEvent.keyDown(cancelButton(), { key: 'Enter' })
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(more())
    expect(await removeIsOff()).toBe(true)
    for (const id of ['pc-more', 'pc-add', 'pc-switch', 'pc-new-key']) expect(isOff(screen.getByTestId(id))).toBe(false)
    expect(await removeIsOff()).toBe(true)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'no' }) })
    expect(await removeIsOff()).toBe(false)
  })

  it.each([
    ['removed and saved', { ok: { id: PC_ID, name: 'office', saved: true, message: 'm' } }, () => t('peers.done')],
    ['removed but not saved', { ok: { id: PC_ID, name: 'office', saved: false, message: 'm' } }, () => t('pcLink.removeNotSaved')],
    ['no longer listed (NOT_FOUND)', { error: notFound() }, () => t('pcLink.ignoreGone')],
    ['a refusal', { error: new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' }) }, () => `${t('pcLink.refusedRemove')} the peer link is not running`],
    ['no answer', { error: noAnswer('peer.remove') }, () => t('pcLink.noAnswerChange')],
  ] as const)('with the confirm closed while it waited, %s shows in the Other PCs section line, below the rows the push took', async (_name, answer, text) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await click(cancelButton())
    expect(screen.queryByRole('alertdialog')).toBeNull()
    push(state())
    expect(document.querySelector('[data-pc]')).toBeNull()
    await reply(answer)
    expect(line()).toBe(text())
    warn.mockRestore()
  })

  it("another PC's Remove is its own group while one waits", async () => {
    const OTHER = 'd'.repeat(64)
    const s = state({ pcs: [pc('online'), pc('online', { id: OTHER, name: 'study' })] })
    await mount(s)
    holdCommand(s, 'peer.remove')
    await removeFromRow(PC_ID)
    await click(cancelButton())
    expect(await removeIsOff(PC_ID)).toBe(true)
    expect(await removeIsOff(OTHER)).toBe(false)
    // A while later: this confirm does not follow the one before (ADR-0547).
    await advance(MODAL_GUARD_MS)
    await removeFromRow(OTHER)
    expect(sent('peer.remove')).toEqual([
      ['peer.remove', { id: PC_ID }],
      ['peer.remove', { id: OTHER }],
    ])
  })

  it('a new Remove clears the line', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await click(cancelButton())
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'no' }) })
    expect(line()).not.toBe('')
    holdCommand(s, 'peer.remove')
    await advance(MODAL_GUARD_MS)
    await removeFromRow()
    expect(line()).toBe('')
  })

  it('a leave waits for a Remove; removed but not saved settles as done, the leave goes on, and it is logged', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    render(<LeavePrompt label="main" />)
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await click(cancelButton())
    const open = registrationOf('s1')!.inFlight()
    expect(open).toHaveLength(1)
    let answer: boolean | undefined
    await act(async () => {
      void confirmLeave(['s1']).then(r => (answer = r))
    })
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    expect(answer).toBeUndefined()
    await reply({ ok: { id: PC_ID, name: 'office', saved: false, message: 'm' } })
    await expect(open[0]).resolves.toStrictEqual({ outcome: 'ok' })
    expect(answer).toBe(true)
    expect(warn).toHaveBeenCalledWith('[RemoveGuards] peers.remove: removed for this run, not saved:', JSON.stringify(PC_ID))
    warn.mockRestore()
  })

  it('a refused Remove settles in the scope with its message, a NOT_FOUND with the "no longer in the list" line', async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    let reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    let open = registrationOf('s1')!.inFlight()
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' }) })
    await expect(open[0]).resolves.toStrictEqual({
      outcome: 'failed',
      refusal: { code: 'CONFLICT', detail: 'the peer link is not running', tag: 'remove' },
    })
    reply = holdCommand(s, 'peer.remove')
    await click(confirmButton())
    open = registrationOf('s1')!.inFlight()
    await reply({ error: notFound() })
    await expect(open[0]).resolves.toStrictEqual({
      outcome: 'failed',
      refusal: { code: 'NOT_FOUND', detail: 'nothing there', tag: 'remove' },
      label: 'pcLink.ignoreGone',
    })
  })

  it('a press on the backdrop does nothing — the confirm stays with the focus on Cancel, nothing is sent (settings-ui rule 12)', async () => {
    await mount(state({ pcs: [pc('online')] }))
    await rowAction('remove')
    browserMouseDown(screen.getByTestId('pc-remove-overlay'))
    await act(async () => {})
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    expect(document.activeElement).toBe(cancelButton())
    expect(sent('peer.remove')).toEqual([])
  })

})
