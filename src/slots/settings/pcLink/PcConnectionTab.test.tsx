// PcConnectionTab (ADR-0463 · ADR-0506 · ADR-0512) — the PC connection tab over the real peer store and the real `peers.*` commands; only
// the daemon call and the dialog seam are fakes. Measures: the section order, the switch, the Connection methods card (checkboxes,
// drafts, [Discard] [Save], its line), the instant Name, the panel's registration a leave reads (`../leaveCheck`), the cards of ① and the
// system questions of ② with the hold and the answered placeholder, the turn-on hint, the rows of ③ and ④ and of the PCs that tried to
// connect, ⑥ inert, the new-ID-key confirm (Cancel by default, Enter cancels), the language switch, the store's rule that a late read
// does not overwrite a newer broadcast, and each control's lock group while it waits for the daemon (no answer = the fake client
// rejecting with `CommandDeadlineError`, the client deadline's own error), a PC's Remove from its row — its confirm, the per-row guard
// and where its outcome shows (the confirm, the Other PCs section line) — and what the store's read() comes to.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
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
import { useViewStore } from '../../../store/viewStore'
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { useModalLayer } from '../../../components/ui/modalStack'
import { askedLeave, confirmLeave, registrationOf } from '../leaveCheck'
import LeavePrompt from '../LeavePrompt'
import PcConnectionTab, { ago } from './PcConnectionTab'
import { MAX_NAME_BYTES } from './pcName'
import { ANSWERED_MS, groupId, HOLD_MS } from './peerUi'

const MY_ID = 'a'.repeat(64)
const PC_ID = 'b'.repeat(56) + '12345678'
const NEAR_ID = 'c'.repeat(56) + '4e0a4e0a'
/** A right-to-left override and markup — must come out as plain, isolated text. */
const HOSTILE = String.fromCodePoint(0x202e) + 'evil<img src=x onerror=alert(1)>'
const NOW = Date.UTC(2026, 11, 7, 12, 0, 0)

function state(over: Partial<PeerState> = {}): PeerState {
  return {
    state: 'ready',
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
    ...over,
  }
}

async function mount(s: PeerState, viewId: string | null = null) {
  client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? s : {}))
  // The settings slot's panel scrolls the tab.
  render(
    <div data-testid="panel" style={{ overflow: 'auto' }}>
      <PcConnectionTab viewId={viewId} slotId="s1" />
    </div>,
  )
  await act(async () => {})
}

/** A pushed state, as the store receives it. */
function push(s: PeerState) {
  act(() => usePeerStore.getState().receive(s))
}

async function pastHold() {
  await act(async () => {
    vi.advanceTimersByTime(HOLD_MS)
  })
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

const box = (method: string) => screen.getByTestId(`pc-method-${method}`) as HTMLInputElement
const value = (testId: string) => (screen.getByTestId(testId) as HTMLInputElement).value
const type = (testId: string, text: string) => fireEvent.change(screen.getByTestId(testId), { target: { value: text } })
const saveButton = () => screen.getByTestId('pc-methods-save')
const discardButton = () => screen.getByTestId('pc-methods-discard')
const lastDialog = () => dialogs.requests[dialogs.requests.length - 1]
const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'
const sectionOrder = () =>
  Array.from(document.querySelectorAll('[data-testid="settings-pc-connection"] > [data-testid]')).map(el => el.getAttribute('data-testid'))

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
  it('reads peer.list on mount and shows the sections in the order of settings-ui rule 9 — the asking sections only while something waits', async () => {
    await mount(state())
    expect(client.peerCommand).toHaveBeenCalledWith('peer.list', { agents: false })
    const lists = ['pc-others', 'pc-nearby', 'pc-app-connection', 'pc-methods']
    expect(sectionOrder()).toEqual(['pc-switch-section', 'pc-this', ...lists])
    push(state({ requests: [request('add')], knocks: [knock(PC_ID)] }))
    expect(sectionOrder()).toEqual(['pc-switch-section', 'pc-this', 'pc-requests', 'pc-knocks', ...lists])
    expect(screen.getByRole('region', { name: t('pcLink.requests') })).toBeTruthy()
    expect(screen.getByRole('region', { name: t('pcLink.knocks') })).toBeTruthy()
    // Make a new ID key… sits in This PC.
    expect(within(screen.getByTestId('pc-this')).getByTestId('pc-new-key')).toBeTruthy()
  })

  it('⑥ app connection is dimmed and inert — nothing in it takes focus or a click', async () => {
    await mount(state())
    const six = screen.getByTestId('pc-app-connection')
    expect(six.hasAttribute('inert')).toBe(true)
    expect(six.getAttribute('aria-disabled')).toBe('true')
    expect(six.style.opacity).toBe('0.5')
    expect(six.querySelector('button, input, a, [tabindex]')).toBeNull()
    expect(six.textContent).toBe(t('pcLink.appConnection') + t('settings.comingSoon'))
  })

  it('text from outside is text inside an isolated <bdi>, never markup', async () => {
    await mount(state({ pcs: [pc('online', { name: HOSTILE })], nearby: [{ id: NEAR_ID, name: HOSTILE, addresses: [], last_seen_ms: 0 }] }))
    expect(document.querySelector('img')).toBeNull()
    const hostile = Array.from(document.querySelectorAll('bdi[data-outside]')).filter(el => el.textContent === HOSTILE)
    expect(hostile).toHaveLength(2)
  })

  it('an unbroken run wraps inside the tab instead of widening it', async () => {
    await mount(state())
    expect(screen.getByTestId('settings-pc-connection').style.overflowWrap).toBe('anywhere')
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

describe('the switch', () => {
  it('a fresh install shows the switch and all four methods off, and the turn-on hint', async () => {
    await mount(fresh())
    expect(screen.getByRole('switch', { name: t('pcLink.switch') }).getAttribute('aria-checked')).toBe('false')
    for (const method of ['lan', 'relay', 'direct', 'lookup']) expect(box(method).checked).toBe(false)
    expect(screen.getByTestId('pc-turn-on-hint').textContent).toBe(t('pcLink.turnOnHint'))
  })

  it('the switch turns the peer link on and off through peers.setNetwork --enabled', async () => {
    await mount(fresh())
    await pastHold()
    await click(screen.getByTestId('pc-switch'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { enabled: true })
    client.peerCommand.mockClear()
    push(state())
    await click(screen.getByTestId('pc-switch'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { enabled: false })
  })

  it('turning the link on is held 1 s after anything moves; turning off never is', async () => {
    await mount(fresh())
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
    // ui-rules R16
    expect(screen.getByTestId('pc-switch').style.cursor).toBe('default')
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork')).toHaveLength(0)
    await pastHold()
    // A section appearing above moves everything below the switch: held again.
    push({ ...fresh(), endpoint: 'up', requests: [request('add')] })
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork')).toHaveLength(0)
    // Turning off is never held.
    push(state({ requests: [request('add'), request('add', { request: 'r2' })] }))
    await click(screen.getByTestId('pc-switch'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { enabled: false })
  })

  it("a turn-on press right after the panel scrolls is refused before React re-renders the hold — the switch and the card's Save", async () => {
    await mount(fresh())
    fireEvent.click(box('relay'))
    await pastHold()
    screen.getByTestId('panel').dispatchEvent(new Event('scroll'))
    fireEvent.click(screen.getByTestId('pc-switch'))
    fireEvent.click(saveButton())
    expect(sent('peer.setNetwork')).toHaveLength(0)
  })

  it('acts at once with card drafts pending — never blocked by them, and no hint about them', async () => {
    await mount(fresh())
    await pastHold()
    type('pc-relay-value', 'https://my.relay')
    fireEvent.click(box('lan'))
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(false)
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { enabled: true }]])
    expect(document.body.textContent).not.toContain('Apply or undo')
  })

  it('a link error shows at the switch as isolated text', async () => {
    await mount(state({ endpoint: 'error', endpoint_error: HOSTILE }))
    const alert = within(screen.getByTestId('pc-switch-section')).getByRole('alert')
    expect(alert.querySelector('bdi[data-outside]')?.textContent).toBe(HOSTILE)
  })
})

describe('the Connection methods card', () => {
  it('holds the four methods as checkboxes in one bordered card with its subtitle; [Discard] [Save] are always shown, off while clean', async () => {
    await mount(state())
    const card = screen.getByTestId('pc-methods')
    expect(card.style.border).toBe('1px solid var(--border)')
    expect(within(card).getByRole('heading', { name: t('pcLink.methods') })).toBeTruthy()
    expect(card.textContent).toContain(t('pcLink.methodsSubtitle'))
    for (const method of ['lan', 'relay', 'direct', 'lookup']) {
      expect(box(method).type).toBe('checkbox')
      expect(card.contains(box(method))).toBe(true)
    }
    expect(within(card).queryByRole('switch')).toBeNull()
    // Bottom-right of the card: Discard, then Save (primary, last).
    const buttons = within(card).getAllByRole('button')
    expect(buttons.map(b => b.getAttribute('data-testid'))).toEqual(['pc-methods-discard', 'pc-methods-save'])
    expect(discardButton().textContent).toBe(t('pcLink.discard'))
    expect(saveButton().textContent).toBe(t('peers.save'))
    expect(isOff(discardButton())).toBe(true)
    expect(isOff(saveButton())).toBe(true)
  })

  it.each([
    ['lan', 'descLan', 'lan'],
    ['relay', 'descRelay', 'relay_on'],
    ['direct', 'descDirect', 'direct'],
    ['lookup', 'descLookup', 'lookup_on'],
  ] as const)('the %s method shows its description without expansion; a tick sends its own flag only on Save', async (method, desc, flag) => {
    await mount(fresh())
    const description = screen.getByTestId(`pc-method-${method}-description`)
    expect(description.textContent).toBe(t(`pcLink.${desc}`))
    expect(box(method).getAttribute('aria-describedby')).toBe(description.id)
    await pastHold()
    await click(box(method))
    expect(box(method).checked).toBe(true)
    expect(sent('peer.setNetwork')).toHaveLength(0)
    await click(saveButton())
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { [flag]: true }]])
  })

  it('a tick and typed values change only the draft; one Save sends one setNetwork with every changed field', async () => {
    await mount(fresh())
    await pastHold()
    await click(box('relay'))
    type('pc-relay-value', 'https://relay.example')
    type('pc-port-value', '47200')
    expect(sent('peer.setNetwork')).toHaveLength(0)
    expect(isOff(saveButton())).toBe(false)
    expect(isOff(discardButton())).toBe(false)
    await click(saveButton())
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay_on: true, relay: 'https://relay.example', port: '47200' }]])
  })

  it('a saved URL shows in its row and clearing it saves default', async () => {
    const s = state()
    await mount({ ...s, network: { ...s.network!, address_lookup: 'https://lookup.example' } })
    expect(value('pc-lookup-value')).toBe('https://lookup.example')
    type('pc-lookup-value', '')
    await click(saveButton())
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { address_lookup: 'default' })
  })

  it('Discard drops every draft: the fields show the saved values and both buttons turn off', async () => {
    await mount(fresh())
    fireEvent.click(box('lookup'))
    type('pc-relay-value', 'https://my.relay')
    await click(discardButton())
    expect(box('lookup').checked).toBe(false)
    expect(value('pc-relay-value')).toBe('')
    expect(isOff(saveButton())).toBe(true)
    expect(isOff(discardButton())).toBe(true)
    expect(sent('peer.setNetwork')).toHaveLength(0)
  })

  it('a field ticked or typed back to the pushed value holds no draft', async () => {
    await mount(fresh())
    fireEvent.click(box('relay'))
    fireEvent.click(box('relay'))
    type('pc-port-value', '47200')
    type('pc-port-value', '')
    expect(isOff(saveButton())).toBe(true)
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
  })

  it('an edit back that only words the same (a trailing space, default) is no draft; its text stays while focused and goes on blur', async () => {
    const s = state()
    await mount({ ...s, network: { ...s.network!, address_lookup: 'https://lookup.example' } })
    const lookup = screen.getByTestId('pc-lookup-value')
    fireEvent.focus(lookup)
    type('pc-lookup-value', 'https://lookup.example ')
    expect(value('pc-lookup-value')).toBe('https://lookup.example ')
    expect(isOff(saveButton())).toBe(true)
    fireEvent.blur(lookup)
    expect(value('pc-lookup-value')).toBe('https://lookup.example')
    const relay = screen.getByTestId('pc-relay-value')
    fireEvent.focus(relay)
    type('pc-relay-value', 'default')
    expect(isOff(saveButton())).toBe(true)
    fireEvent.blur(relay)
    expect(value('pc-relay-value')).toBe('')
  })

  it('a push equal to a draft ends it also in the focused field: its text stays while it words the push; a push with another value shows that value, no draft', async () => {
    const s = fresh()
    await mount(s)
    const relay = screen.getByTestId('pc-relay-value')
    fireEvent.focus(relay)
    type('pc-relay-value', 'https://a.relay ')
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(true)
    push({ ...s, network: { ...s.network!, relay: 'https://a.relay' } })
    expect(value('pc-relay-value')).toBe('https://a.relay ')
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
    push({ ...s, network: { ...s.network!, relay: 'https://b.relay' } })
    expect(value('pc-relay-value')).toBe('https://b.relay')
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
    expect(isOff(saveButton())).toBe(true)
  })

  it('the focused text that words the push goes on blur, and with the card when the settings become unknown — never shown stale after', async () => {
    const s = fresh()
    await mount({ ...s, network: { ...s.network!, relay: 'https://a.relay' } })
    const withRelay = { ...s, network: { ...s.network!, relay: 'https://a.relay' } }
    fireEvent.focus(screen.getByTestId('pc-relay-value'))
    type('pc-relay-value', 'https://a.relay ')
    fireEvent.blur(screen.getByTestId('pc-relay-value'))
    expect(value('pc-relay-value')).toBe('https://a.relay')
    // Unmounted without a blur: the settings become unknown (a reconnect), then come back.
    fireEvent.focus(screen.getByTestId('pc-relay-value'))
    type('pc-relay-value', 'https://a.relay ')
    push({ ...withRelay, network: null })
    expect(screen.queryByTestId('pc-methods')).toBeNull()
    push(withRelay)
    expect(value('pc-relay-value')).toBe('https://a.relay')
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
  })

  it('an edit back that only words the same, then a push with another value: still no draft — nothing to send', async () => {
    const s = state()
    await mount({ ...s, network: { ...s.network!, address_lookup: 'https://lookup.example' } })
    fireEvent.focus(screen.getByTestId('pc-lookup-value'))
    type('pc-lookup-value', 'https://lookup.example ')
    push({ ...s, network: { ...s.network!, address_lookup: 'https://moved.example' } })
    expect(value('pc-lookup-value')).toBe('https://moved.example')
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
    expect(isOff(saveButton())).toBe(true)
  })

  it('a successful Save ends the drafts it sent before its run settles — a leave awaiting inFlight() reads no pending edit', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://a.relay')
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(saveButton())
    const reg = registrationOf('s1')!
    const [open] = reg.inFlight()
    // What a leave does: wait for the run, then ask — no render in between.
    const asked = open.then(() => reg.hasPendingEdits())
    await reply({ ok: { outcome: 'applied' } })
    await expect(asked).resolves.toBe(false)
  })

  it('the port sits in the words of "Port {n}" and shows the port in use as its placeholder', async () => {
    await mount(state())
    const portRow = screen.getByTestId('pc-port-value').closest('label') as HTMLElement
    expect(portRow.textContent).toBe(t('pcLink.port', { n: '' }).trim())
    expect((screen.getByTestId('pc-port-value') as HTMLInputElement).placeholder).toBe('47120')
  })

  it('while its Save waits: Save and Discard off at once and nothing else, "Saving…" after 1 s, every field read-only', async () => {
    const s = { ...state(), requests: [request('add')], knocks: [knock(PC_ID)] }
    await mount(s)
    await pastHold()
    type('pc-relay-value', 'https://my.relay')
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(saveButton())
    expect(isOff(saveButton())).toBe(true)
    expect(isOff(discardButton())).toBe(true)
    for (const id of ['pc-switch', 'peers-deny', 'pc-knock-ignore', 'pc-new-key', 'pc-add']) expect(isOff(screen.getByTestId(id))).toBe(false)
    // A second press sends nothing.
    await click(saveButton())
    expect(sent('peer.setNetwork')).toHaveLength(1)
    // Read-only: a click on a box and typing change nothing.
    await click(box('direct'))
    expect(box('direct').checked).toBe(false)
    expect(box('direct').getAttribute('aria-readonly')).toBe('true')
    expect((screen.getByTestId('pc-port-value') as HTMLInputElement).readOnly).toBe(true)
    type('pc-relay-value', 'https://typed.during')
    expect(value('pc-relay-value')).toBe('https://my.relay')
    await advance(SHOW_AFTER_MS - 1)
    expect(saveButton().textContent).toBe(t('peers.save'))
    await advance(1)
    expect(saveButton().textContent).toBe(t('pcLink.saving'))
    await reply({ ok: { outcome: 'applied' } })
    expect(box('direct').hasAttribute('aria-readonly')).toBe(false)
    expect(saveButton().textContent).toBe(t('peers.save'))
  })

  it('a successful Save ends the drafts it sent — nothing pending, both buttons off', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://a.relay')
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(saveButton())
    await reply({ ok: { outcome: 'applied' } })
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
    expect(isOff(saveButton())).toBe(true)
    push({ ...s, network: { ...s.network!, relay: 'https://a.relay' } })
    expect(value('pc-relay-value')).toBe('https://a.relay')
  })

  it.each([
    ['refused', () => new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'relay: not a URL' }), null],
    ['not answered', () => noAnswer('peer.setNetwork'), en.pcLink.noAnswerMethods],
  ] as const)('a Save %s keeps the drafts with its line beside the buttons, both back on', async (_name, error, line) => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'nope')
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(saveButton())
    await reply({ error: error() })
    expect(value('pc-relay-value')).toBe('nope')
    const status = within(screen.getByTestId('pc-methods-line')).getByRole('status')
    if (line === null) {
      expect(status.textContent).toBe(`${en.pcLink.refusedSetting} ${en.pcLink.refusalCheckValue} relay: not a URL`)
      expect(status.querySelector('bdi[data-outside]')?.textContent).toBe('relay: not a URL')
    } else expect(status.textContent).toBe(line)
    // Beside the buttons: in the same row.
    expect(screen.getByTestId('pc-methods-line').parentElement?.contains(saveButton())).toBe(true)
    expect(isOff(saveButton())).toBe(false)
    expect(isOff(discardButton())).toBe(false)
    expect(registrationOf('s1')!.patch()).toEqual({ relay: 'nope' })
  })

  it('a push with another value never changes or drops a draft; a push equal to it ends it', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://mine.relay')
    fireEvent.click(box('lookup'))
    push({ ...s, network: { ...s.network!, relay: 'https://other.relay', lookup_on: false, port: 47300 } })
    expect(value('pc-relay-value')).toBe('https://mine.relay')
    expect(value('pc-port-value')).toBe('47300')
    expect(registrationOf('s1')!.patch()).toEqual({ relay: 'https://mine.relay', lookup_on: true })
    push({ ...s, network: { ...s.network!, relay: 'https://mine.relay', lookup_on: true, port: 47300 } })
    expect(value('pc-relay-value')).toBe('https://mine.relay')
    expect(box('lookup').checked).toBe(true)
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
    expect(isOff(saveButton())).toBe(true)
    // The draft is gone: a later change elsewhere shows as is.
    push({ ...s, network: { ...s.network!, relay: 'https://third.relay' } })
    expect(value('pc-relay-value')).toBe('https://third.relay')
  })

  it("the card's line goes on Discard and when the next Save is sent", async () => {
    const s = fresh()
    await mount(s)
    const refuse = async () => {
      const reply = holdCommand(s, 'peer.setNetwork')
      await click(saveButton())
      await reply({ error: new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'no' }) })
      expect(within(screen.getByTestId('pc-methods-line')).queryByRole('status')).not.toBeNull()
    }
    const lineShown = () => within(screen.getByTestId('pc-methods-line')).queryByRole('status') !== null
    type('pc-relay-value', 'nope')
    await refuse()
    await click(discardButton())
    expect(lineShown()).toBe(false)
    type('pc-relay-value', 'nope')
    await refuse()
    holdCommand(s, 'peer.setNetwork')
    await click(saveButton())
    expect(lineShown()).toBe(false)
  })

  it('the line goes when a push makes the card clean, and does not come back with a later edit', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://a.relay')
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(saveButton())
    await reply({ error: noAnswer('peer.setNetwork') })
    expect(within(screen.getByTestId('pc-methods-line')).getByRole('status').textContent).toBe(t('pcLink.noAnswerMethods'))
    push({ ...s, network: { ...s.network!, relay: 'https://a.relay' } })
    expect(within(screen.getByTestId('pc-methods-line')).queryByRole('status')).toBeNull()
    type('pc-port-value', '47200')
    expect(within(screen.getByTestId('pc-methods-line')).queryByRole('status')).toBeNull()
  })

  it('no answer landing on a card a push already made clean: no line, both off — while its run still settles as no answer for a leave', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://a.relay')
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(saveButton())
    const open = registrationOf('s1')!.inFlight()
    expect(open).toHaveLength(1)
    push({ ...s, network: { ...s.network!, relay: 'https://a.relay' } })
    await reply({ error: noAnswer('peer.setNetwork') })
    await expect(open[0]).resolves.toStrictEqual({ outcome: 'noAnswer', label: 'pcLink.noAnswerMethods' })
    expect(within(screen.getByTestId('pc-methods-line')).queryByRole('status')).toBeNull()
    expect(isOff(saveButton())).toBe(true)
    expect(isOff(discardButton())).toBe(true)
  })

  it('Save is held when it turns a method on; a Save that only turns one off, and Discard, never are', async () => {
    await mount(state())
    await pastHold()
    fireEvent.click(box('relay'))
    // A section appearing above moves the card: held again.
    push(state({ requests: [request('add')] }))
    expect(isOff(saveButton())).toBe(true)
    await click(saveButton())
    expect(sent('peer.setNetwork')).toHaveLength(0)
    expect(isOff(discardButton())).toBe(false)
    await pastHold()
    await click(saveButton())
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay_on: true }]])
    client.peerCommand.mockClear()
    push(state({ requests: [request('add'), request('add', { request: 'r2' })] }))
    fireEvent.click(box('lan'))
    expect(isOff(saveButton())).toBe(false)
    await click(saveButton())
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan: false }]])
  })

  it('the drafts are the panel\'s own state: an unmount and a new mount show no draft', async () => {
    await mount(fresh())
    type('pc-relay-value', 'https://a.relay')
    cleanup()
    await mount(fresh())
    expect(value('pc-relay-value')).toBe('')
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
  })
})

describe("the panel's registration (ADR-0512)", () => {
  it('registered under its slot id while mounted, removed when it unmounts', async () => {
    await mount(state())
    expect(registrationOf('s1')).toBeDefined()
    cleanup()
    expect(registrationOf('s1')).toBeUndefined()
  })

  it('hasPendingEdits() and patch() are exactly the drafted fields, in card order; the Name never counts', async () => {
    const s = fresh()
    await mount(s)
    const reg = registrationOf('s1')!
    expect(reg.hasPendingEdits()).toBe(false)
    expect(reg.patch()).toEqual({})
    type('pc-lookup-value', 'https://my.lookup')
    fireEvent.click(box('relay'))
    type('pc-port-value', '47200')
    expect(reg.hasPendingEdits()).toBe(true)
    expect(Object.entries(reg.patch())).toEqual([
      ['relay_on', true],
      ['port', '47200'],
      ['address_lookup', 'https://my.lookup'],
    ])
    await click(discardButton())
    const name = screen.getByTestId('pc-name')
    fireEvent.focus(name)
    type('pc-name', 'study')
    expect(reg.hasPendingEdits()).toBe(false)
    expect(reg.patch()).toEqual({})
  })

  it('save(patch) sends the fields of the patch still drafted, with the values read — a field typed since is sent as read', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://read.relay')
    type('pc-port-value', '47200')
    const reg = registrationOf('s1')!
    const patch = reg.patch()
    type('pc-relay-value', 'https://typed.after')
    // The port's draft ends by a push showing it.
    push({ ...s, network: { ...s.network!, port: 47200 } })
    const reply = holdCommand(s, 'peer.setNetwork')
    const saving = reg.save(patch)
    await act(async () => {})
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay: 'https://read.relay' }]])
    await reply({ ok: { outcome: 'applied' } })
    await expect(saving).resolves.toStrictEqual({ outcome: 'ok' })
  })

  it('save(patch) of a patch pushes made clean resolves ok without sending', async () => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://a.relay')
    const reg = registrationOf('s1')!
    const patch = reg.patch()
    push({ ...s, network: { ...s.network!, relay: 'https://a.relay' } })
    await expect(reg.save(patch)).resolves.toStrictEqual({ outcome: 'ok' })
    await expect(reg.save({})).resolves.toStrictEqual({ outcome: 'ok' })
    expect(sent('peer.setNetwork')).toHaveLength(0)
  })

  it.each([
    [
      'a refusal',
      () => new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'relay: no' }),
      { outcome: 'failed', refusal: { code: 'INVALID_ARGUMENT', detail: 'relay: no', tag: 'methods' } },
    ],
    ['no answer', () => noAnswer('peer.setNetwork'), { outcome: 'noAnswer', label: 'pcLink.noAnswerMethods' }],
  ] as const)('save(patch) resolves with %s and the card shows it like its own Save — never a rejection', async (_name, error, expected) => {
    const s = fresh()
    await mount(s)
    type('pc-relay-value', 'https://a.relay')
    const reg = registrationOf('s1')!
    const reply = holdCommand(s, 'peer.setNetwork')
    const saving = reg.save(reg.patch())
    await act(async () => {})
    expect(isOff(saveButton())).toBe(true)
    await reply({ error: error() })
    await expect(saving).resolves.toStrictEqual(expected)
    expect(within(screen.getByTestId('pc-methods-line')).queryByRole('status')).not.toBeNull()
    expect(value('pc-relay-value')).toBe('https://a.relay')
  })

  it('save(patch) resolves as not saved at once when the panel unmounts first; the late outcome is only logged', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const s = fresh()
      await mount(s)
      type('pc-relay-value', 'https://a.relay')
      const reg = registrationOf('s1')!
      const reply = holdCommand(s, 'peer.setNetwork')
      const saving = reg.save(reg.patch())
      await act(async () => {})
      cleanup()
      await expect(saving).resolves.toStrictEqual({ outcome: 'failed' })
      await reply({ error: noAnswer('peer.setNetwork') })
      expect(warn.mock.calls.filter(([first]) => String(first).startsWith('[daemonWait]'))).toHaveLength(1)
    } finally {
      warn.mockRestore()
    }
  })

  it("inFlight() lists every open run of the panel's lock groups — the switch, the Name, the card, a request's answer, a knock's [Ignore]", async () => {
    const s = { ...state(), requests: [request('add')], knocks: [knock(PC_ID)] }
    await mount(s)
    await pastHold()
    const settles: Array<() => void> = []
    client.peerCommand.mockImplementation((n: string) =>
      n === 'peer.list' ? Promise.resolve(s) : new Promise(resolve => settles.push(() => resolve({}))),
    )
    const reg = registrationOf('s1')!
    await click(screen.getByTestId('pc-switch'))
    fireEvent.focus(screen.getByTestId('pc-name'))
    type('pc-name', 'study')
    fireEvent.keyDown(screen.getByTestId('pc-name'), { key: 'Enter' })
    type('pc-relay-value', 'https://a.relay')
    await click(saveButton())
    await click(screen.getByTestId('peers-deny'))
    await click(screen.getByTestId('pc-knock-ignore'))
    const open = reg.inFlight()
    expect(open).toHaveLength(5)
    await act(async () => settles.forEach(settle => settle()))
    for (const run of open) await expect(run).resolves.toStrictEqual({ outcome: 'ok' })
    expect(reg.inFlight()).toHaveLength(0)
  })

  it('inFlight() keeps admission order across the lock groups', async () => {
    const s = fresh()
    await mount(s)
    await pastHold()
    const settles: Array<(error: unknown) => void> = []
    client.peerCommand.mockImplementation((n: string) =>
      n === 'peer.list' ? Promise.resolve(s) : new Promise((_, reject) => settles.push(reject)),
    )
    type('pc-relay-value', 'https://a.relay')
    await click(saveButton())
    await click(screen.getByTestId('pc-switch'))
    const open = registrationOf('s1')!.inFlight()
    expect(open).toHaveLength(2)
    await act(async () => settles.forEach(settle => settle(noAnswer('peer.setNetwork'))))
    await expect(open[0]).resolves.toStrictEqual({ outcome: 'noAnswer', label: 'pcLink.noAnswerMethods' })
    await expect(open[1]).resolves.toStrictEqual({ outcome: 'noAnswer', label: 'pcLink.noAnswerSwitch' })
  })

  it('a Name commit started by a blur is in inFlight() before the blur handler returns', async () => {
    const s = state()
    await mount(s)
    holdCommand(s, 'peer.setNetwork')
    const name = screen.getByTestId('pc-name')
    fireEvent.focus(name)
    type('pc-name', 'study')
    fireEvent.blur(name)
    expect(registrationOf('s1')!.inFlight()).toHaveLength(1)
  })
})

describe('① requests and ② system questions', () => {
  it("an agent request (here: turn on connecting) shows the daemon question with Allow / Deny / Deny & don't ask again", async () => {
    const heading = 'Allow agent “builder” to turn on connecting with other PCs?'
    await mount(state({ requests: [request('enable', { heading })] }))
    const card = document.querySelector('[data-request="r1"]') as HTMLElement
    expect(within(screen.getByTestId('pc-requests')).getByText(heading)).toBeTruthy()
    expect(within(card).getByTestId('peers-approve').textContent).toBe(t('peers.approve'))
    expect(within(card).getByTestId('peers-deny').textContent).toBe(t('peers.deny'))
    expect(within(card).getByTestId('peers-deny-stop').textContent).toBe(t('peers.denyAndStop'))
    await click(within(card).getByTestId('peers-deny-stop'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.deny', { request: 'r1', stop_asking: true })
  })

  it('Allow and Accept are held for 1 s after the cards appear or change; no is never held', async () => {
    const accept = () => request('acceptList', { request: 'q1', agent_id: null, agent_name: null })
    await mount(state())
    push(state({ requests: [request('add'), accept()] }))
    expect(isOff(screen.getByTestId('peers-approve'))).toBe(true)
    expect(isOff(screen.getByTestId('peers-accept'))).toBe(true)
    expect(screen.getByTestId('peers-deny').getAttribute('aria-disabled')).toBeNull()
    await click(screen.getByTestId('peers-accept'))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.approve', expect.anything())
    await pastHold()
    expect(isOff(screen.getByTestId('peers-accept'))).toBe(false)
    // A new card above moves the rest: held again.
    push(state({ requests: [request('add', { request: 'r0' }), request('add'), accept()] }))
    expect(isOff(screen.getByTestId('peers-accept'))).toBe(true)
  })

  it('a press right after the panel scrolls is refused before React re-renders the hold', async () => {
    await mount(state({ requests: [request('add')] }))
    await pastHold()
    screen.getByTestId('panel').dispatchEvent(new Event('scroll'))
    fireEvent.click(screen.getByTestId('peers-approve'))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.approve', expect.anything())
    await act(async () => {})
    await pastHold()
    await click(screen.getByTestId('peers-approve'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.approve', { request: 'r1' })
  })

  it('a language switch holds the answer buttons again', async () => {
    await mount(state({ requests: [request('add')] }))
    await pastHold()
    expect(isOff(screen.getByTestId('peers-approve'))).toBe(false)
    act(() => {
      setLanguage('ko')
    })
    expect(isOff(screen.getByTestId('peers-approve'))).toBe(true)
  })

  it("a move of this slot's place in the layout (no resize) holds the answer buttons again", async () => {
    const rect = (x0: number) => ({ slot_id: 's1', x0, y0: 0, x1: x0 + 0.5, y1: 1 })
    const place = (x0: number) =>
      act(() => useViewStore.setState({ layouts: { v1: { slotRects: [rect(x0)] } } } as unknown as Parameters<typeof useViewStore.setState>[0]))
    place(0)
    await mount(state({ requests: [request('add')] }), 'v1')
    await pastHold()
    expect(isOff(screen.getByTestId('peers-approve'))).toBe(false)
    place(0.25)
    expect(isOff(screen.getByTestId('peers-approve'))).toBe(true)
  })

  it.each([
    ['Accept', () => [request('acceptList', { agent_id: null, agent_name: null })], 'peers-accept'],
    ['Adopt', () => [request('adopt', { agent_id: null, agent_name: null })], 'peers-adopt'],
  ] as const)('%s is refused at click time right after the panel scrolls', async (_name, make, testId) => {
    await mount(state({ requests: make() }))
    await pastHold()
    screen.getByTestId('panel').dispatchEvent(new Event('scroll'))
    fireEvent.click(screen.getByTestId(testId))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.approve', expect.anything())
  })

  it('the answer buttons keep one width in both languages', async () => {
    await mount(state({ requests: [request('add')] }))
    const width = screen.getByTestId('peers-approve').style.width
    expect(width).not.toBe('')
    expect(screen.getByTestId('peers-deny').style.width).toBe(width)
    act(() => {
      setLanguage('ko')
    })
    expect(screen.getByTestId('peers-approve').style.width).toBe(width)
  })

  it('an answered card keeps its place for 3 s, then ① goes when nothing else waits', async () => {
    const second = () => request('add', { request: 'r2' })
    await mount(state({ requests: [request('add'), second()] }))
    await pastHold()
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
    // The card moved up into the answered one's place: held again.
    expect(isOff(screen.getByTestId('peers-approve'))).toBe(true)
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
    await pastHold()
    await click(screen.getByTestId('peers-approve'))
    const ghost = document.querySelector('[data-ghost="r1"]') as HTMLElement
    expect(ghost.textContent).toContain(t('peers.answeredApproved', { what: request('add').heading }))
    expect(ghost.textContent).not.toContain('add PC office (bbbb…)')
  })

  it('an approve that replaced moved network fields says so in the answered card', async () => {
    await mount(state({ requests: [request('setNetwork')] }))
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) =>
      name === 'peer.approve' ? { outcome: 'applied', message: 'm', id: null, moved: ['relay'] } : state(),
    )
    await click(screen.getByTestId('peers-approve'))
    const ghost = document.querySelector('[data-ghost="r1"]') as HTMLElement
    expect(within(ghost).getByRole('status').textContent).toBe(t('peers.networkMoved', { fields: 'relay' }))
  })

  it('a notice follows a language switch — kept as data, worded at render', async () => {
    await mount(state({ requests: [request('setNetwork')] }))
    await pastHold()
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
    await pastHold()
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

  it('a refused answer keeps the card and says why in ①', async () => {
    await mount(state({ requests: [request('add')] }))
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.approve') throw new Error('NOT_FOUND: no such request')
      return state({ requests: [request('add')] })
    })
    await click(screen.getByTestId('peers-approve'))
    expect(document.querySelector('[data-request="r1"]')).not.toBeNull()
    const status = within(screen.getByTestId('pc-requests')).getByRole('status')
    expect(status.querySelector('bdi[data-outside]')?.textContent).toBe('NOT_FOUND: no such request')
  })

  it('a new system question is brought into view, and ② names its group apart from ①', async () => {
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

  it('a system question shows as a warning line in ② with its own buttons, not in ①', async () => {
    await mount(
      state({ state: 'list_changed_outside', requests: [request('acceptList', { agent_id: null, agent_name: null, heading: 'Accept the list?' })] }),
    )
    expect(screen.queryByTestId('pc-requests')).toBeNull()
    const line = within(screen.getByTestId('pc-this')).getByTestId('pc-system-questions')
    expect(within(line).getByText('Accept the list?')).toBeTruthy()
    expect(within(screen.getByTestId('pc-this')).getAllByRole('alert')[0].textContent).toBe(t('peers.stateListChangedOutside'))
    await pastHold()
    await click(within(line).getByTestId('peers-accept'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.approve', { request: 'r1' })
  })
})

describe('② this PC', () => {
  it('shows the name it is shown as, and the full grouped ID with Copy', async () => {
    await mount(state())
    const hint = screen.getByLabelText(t('pcLink.name')).getAttribute('aria-describedby')
    expect(document.getElementById(hint ?? '')?.textContent).toBe(t('pcLink.nameHint', { name: 'DESKTOP-1' }))
    expect(screen.getByTestId('pc-my-id').textContent).toBe(groupId(MY_ID))
    expect(within(screen.getByTestId('pc-this')).getByRole('button', { name: t('peers.copy') })).toBeTruthy()
  })
})

describe('② this PC — the Name applies at once (ADR-0512)', () => {
  /** A state whose saved name is `name` (`null` = the computer name). */
  const named = (name: string | null, over: Partial<PeerState> = {}): PeerState => {
    const s = state(over)
    return { ...s, network: { ...s.network!, lan_name: name }, name: name ?? 'DESKTOP-1' }
  }
  const nameField = () => screen.getByTestId('pc-name') as HTMLInputElement
  const enter = () => fireEvent.keyDown(nameField(), { key: 'Enter' })
  const nameLine = () => screen.queryByTestId('pc-name-line')

  it('has no [Save] / [Undo] and no hint about typed values', async () => {
    await mount(named('desk-home'))
    fireEvent.focus(nameField())
    type('pc-name', 'study')
    expect(screen.queryByTestId('pc-name-save')).toBeNull()
    expect(screen.queryByTestId('pc-name-undo')).toBeNull()
    expect(within(screen.getByTestId('pc-this')).queryByRole('button', { name: t('peers.save') })).toBeNull()
  })

  it('Enter sends one setNetwork with lan_name only; Enter then Tab sends nothing more — during the wait or after the answer', async () => {
    const s = named('desk-home')
    await mount(s)
    type('pc-relay-value', 'https://card.relay')
    fireEvent.focus(nameField())
    type('pc-name', ' study ')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { lan_name: 'study' }]])
    // Read-only, not disabled, while it waits; Enter again or a blur sends nothing.
    expect(nameField().readOnly).toBe(true)
    expect(nameField().disabled).toBe(false)
    enter()
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toHaveLength(1)
    await reply({ ok: { outcome: 'applied' } })
    fireEvent.focus(nameField())
    fireEvent.blur(nameField())
    expect(sent('peer.setNetwork')).toHaveLength(1)
    expect(nameField().readOnly).toBe(false)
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
    expect(nameField().readOnly).toBe(true)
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
    // Until the push carrying the rename arrives, the old name shows (accepted).
    expect(nameField().value).toBe('desk-home')
    push(named('study'))
    expect(nameField().value).toBe('study')
    push(named('other'))
    expect(nameField().value).toBe('other')
    expect(nameLine()).toBeNull()
  })

  it('B saved but its push not yet in, A typed back while A is still pushed: nothing sent (accepted window)', async () => {
    const s = named('A')
    await mount(s)
    fireEvent.focus(nameField())
    type('pc-name', 'B')
    const reply = holdCommand(s, 'peer.setNetwork')
    enter()
    await reply({ ok: { outcome: 'applied' } })
    type('pc-name', 'A')
    enter()
    expect(sent('peer.setNetwork')).toHaveLength(1)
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
    expect(registrationOf('s1')!.hasPendingEdits()).toBe(false)
    push(named('other'))
    expect(nameField().value).toBe('bad-name')
    // After a refusal even a push showing its word leaves it.
    push(named('bad-name'))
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
    expect(nameField().hasAttribute('aria-invalid')).toBe(false)
    push(named('other'))
    expect(nameField().value).toBe('study')
    push(named('study'))
    expect(nameLine()).toBeNull()
    push(named('later'))
    expect(nameField().value).toBe('later')
  })

  it("the card's Save never carries lan_name, and the name call never carries a card field", async () => {
    const s = named('desk-home')
    await mount(s)
    type('pc-relay-value', 'https://card.relay')
    fireEvent.focus(nameField())
    type('pc-name', 'study')
    await click(saveButton())
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay: 'https://card.relay' }]])
    enter()
    expect(sent('peer.setNetwork')[1]).toEqual(['peer.setNetwork', { lan_name: 'study' }])
  })
})

describe('③ other PCs', () => {
  it.each([
    ['online', () => t('pcLink.stateConnected')],
    ['refused', () => t('pcLink.stateRequested')],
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
    expect(word.textContent).toBe('연결 끊김 · 마지막 연결: 2시간 전') // hangul-ok
  })

  it('[Edit] asks the dialog seam for that PC; 「Add PC」 for an empty add dialog', async () => {
    await mount(state({ pcs: [pc('online')] }))
    await click(screen.getByRole('button', { name: t('pcLink.editTitle', { name: 'office' }) }))
    expect(lastDialog()).toEqual({ kind: 'edit', id: PC_ID })
    await click(screen.getByTestId('pc-add'))
    expect(lastDialog()).toEqual({ kind: 'add' })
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

describe('④ PCs nearby and PCs that tried to connect', () => {
  it('with Same network off, one line says so', async () => {
    await mount(fresh())
    expect(within(screen.getByTestId('pc-nearby')).getByText(t('pcLink.nearbyOff'))).toBeTruthy()
  })

  it('a nearby PC shows its name · ID end · address, and [Add] opens the add dialog prefilled', async () => {
    await mount(state({ nearby: [{ id: NEAR_ID, name: 'study-pc', addresses: ['192.168.0.31:47120'], last_seen_ms: 0 }] }))
    const rowEl = document.querySelector(`[data-nearby="${NEAR_ID}"]`) as HTMLElement
    expect(rowEl.textContent).toBe(`study-pc · …4e0a4e0a · 192.168.0.31:47120${t('pcLink.add')}`)
    await click(within(rowEl).getByTestId('pc-nearby-add'))
    expect(lastDialog()).toEqual({ kind: 'add', prefill: { id: NEAR_ID, name: 'study-pc' } })
  })

  it('a PC that tried to connect shows its ID end, attempts and last attempt time, and [Add] opens the add dialog prefilled', async () => {
    await mount(state({ knocks: [{ id: PC_ID, name: null, count: 3, last_at_ms: NOW - 5 * 60_000 }] }))
    const rowEl = document.querySelector(`[data-knock="${PC_ID}"]`) as HTMLElement
    expect(rowEl.textContent).toContain('…12345678')
    expect(rowEl.textContent).toContain(t('peers.knockCount', { count: '3' }))
    expect(rowEl.textContent).toContain(t('pcLink.knockLast', { when: '5 minutes ago' }))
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
          <PcConnectionTab viewId={null} slotId="s1" />
        </div>
      </div>,
    )
    await act(async () => {})
    await click(screen.getByTestId('pc-new-key'))
    onClick.mockClear()
    onMouseDown.mockClear()
    const dialog = screen.getByRole('alertdialog')
    fireEvent.contextMenu(dialog)
    fireEvent.mouseDown(within(dialog).getByText(t('pcLink.newKeyLine')))
    fireEvent.click(within(dialog).getByText(t('pcLink.newKeyLine')))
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
    const event = fireEvent.mouseDown(within(dialog).getByText(t('pcLink.newKeyLine')))
    expect(event).toBe(true)
    // The browser's default: the focus goes to the nearest focusable ancestor — the dialog box itself.
    browserMouseDown(within(dialog).getByText(t('pcLink.newKeyLine')))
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

  it('the confirm button is held for 1 s after the dialog opens, then makes the key and says the new ID', async () => {
    const dialog = await open()
    const confirm = within(dialog).getByTestId('pc-new-key-confirm')
    expect(isOff(confirm)).toBe(true)
    await click(confirm)
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.regenerateKey', expect.anything())
    await pastHold()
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
    await pastHold()
    const reply = holdCommand(s, 'peer.approve')
    await click(within(cardOf('r1')).getByTestId('peers-approve'))
    for (const id of ['peers-approve', 'peers-deny', 'peers-deny-stop']) {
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
    await pastHold()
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
    expect(shown).toEqual(['study-pc', '…4e0a4e0a', ...addresses])
    await click(within(knockOf(NEAR_ID)).getByTestId('pc-knock-add'))
    expect(lastDialog()).toEqual({ kind: 'add', prefill: { id: NEAR_ID, name: 'study-pc' } })
  })

  it('the master switch waits alone: off at once with a spinner after 1 s, then the no-answer line and on again', async () => {
    const s = { ...fresh(), requests: [request('add')], knocks: [knock(PC_ID)] }
    await mount(s)
    await pastHold()
    const reply = holdCommand(s, 'peer.setNetwork')
    await click(screen.getByTestId('pc-switch'))
    expect(sent('peer.setNetwork')).toHaveLength(1)
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
    for (const id of ['peers-deny', 'pc-knock-ignore', 'pc-method-lan']) expect(isOff(screen.getByTestId(id))).toBe(false)
    const spinner = () => screen.getByTestId('pc-switch-section').querySelector('.engram-loading-spinner')
    await advance(SHOW_AFTER_MS - 1)
    expect(spinner()).toBeNull()
    await advance(1)
    expect(spinner()).not.toBeNull()
    await reply({ error: noAnswer('peer.setNetwork') })
    expect(within(screen.getByTestId('pc-switch-section')).getByRole('status').textContent).toBe(t('pcLink.noAnswerSwitch'))
    expect(spinner()).toBeNull()
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(false)
  })

  it('the new-key confirm waits open ("Making a new key…"); with no answer it closes, says so in This PC and does not open again', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    await pastHold()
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
    await advance(HOLD_MS * 5)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.regenerateKey')).toHaveLength(1)
  })

  it('while the new key is made only the confirm\'s Close closes it — Esc, the backdrop and Enter elsewhere do nothing', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    await pastHold()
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

  it('a knock row removed by a push while its [Ignore] waits: the run stays in the scope, its outcome shows below the rows, nothing logged late', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    try {
      const s = state({ knocks: [knock(PC_ID)] })
      await mount(s)
      const reply = holdCommand(s, 'peer.ignore')
      await click(screen.getByTestId('pc-knock-ignore'))
      push(state())
      expect(document.querySelector('[data-knock]')).toBeNull()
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

  it('a request card removed by a push while its answer waits: the run stays in the scope, ① shows the refusal, nothing logged late', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const s = state({ requests: [request('add'), request('add', { request: 'r2' })] })
      await mount(s)
      await pastHold()
      const reply = holdCommand(s, 'peer.deny')
      await click(within(cardOf('r1')).getByTestId('peers-deny'))
      push(state({ requests: [request('add', { request: 'r2' })] }))
      expect(cardOf('r1')).toBeNull()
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
  ] as const)('the only card gone before its answer settles (%s): ① stays to show the line', async (_name, error, line) => {
    const s = state({ requests: [request('add')] })
    await mount(s)
    await pastHold()
    const reply = holdCommand(state(), 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    push(state())
    await reply({ error: error() })
    expect(document.querySelector('[data-request]')).toBeNull()
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(line)
  })

  it('a line for a card still listed stays when a new request shows; an answer sent then clears it', async () => {
    await mount(state({ requests: [request('add')] }))
    await pastHold()
    const reply = holdCommand(state({ requests: [request('add')] }), 'peer.approve')
    await click(screen.getByTestId('peers-approve'))
    await reply({ error: noAnswer('peer.approve') })
    const both = state({ requests: [request('add'), request('add', { request: 'r3' })] })
    push(both)
    expect(within(screen.getByTestId('pc-requests')).getByRole('status').textContent).toBe(t('pcLink.noAnswerAnswer'))
    await pastHold()
    const second = holdCommand(both, 'peer.deny')
    await click(within(cardOf('r3')).getByTestId('peers-deny'))
    expect(within(screen.getByTestId('pc-requests')).queryByRole('status')).toBeNull()
    await second({ ok: {} })
  })

  it('a kept line in ① goes when a request not listed before shows there — not under the new card', async () => {
    await mount(state({ requests: [request('add')] }))
    await pastHold()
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
    await pastHold()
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
    await pastHold()
    const second = holdCommand(again, 'peer.deny')
    await click(within(cardOf('r2')).getByTestId('peers-deny'))
    expect(line()).toBeNull()
    await second({ ok: {} })
  })

  it('the only system question gone before its refusal: its group stays in ② to show the line, until a new question shows', async () => {
    const q = request('acceptList', { agent_id: null, agent_name: null })
    await mount(state({ requests: [q] }))
    await pastHold()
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
      () => within(screen.getByTestId('pc-switch-section')).getByRole('status'),
      `${en.pcLink.refusedSetting} ${en.pcLink.refusalLinkDown} the peer link is restarting`,
      '[networkSwitch] refused:',
    ],
    [
      'the new-key confirm',
      'peer.regenerateKey',
      new BusCommandError({ code: 'INTERNAL', message: 'key not saved' }),
      async () => {
        await click(screen.getByTestId('pc-new-key'))
        await pastHold()
        await click(screen.getByTestId('pc-new-key-confirm'))
      },
      () => within(screen.getByTestId('pc-new-key-row')).getByRole('status'),
      `${en.pcLink.refusedNewKey} ${en.pcLink.refusalTryAgain} key not saved`,
      '[newKey] refused:',
    ],
    [
      "the card's [Save]",
      'peer.setNetwork',
      new BusCommandError({ code: 'CONFLICT', message: 'the switch is off', args: { reason: 'link_off' } }),
      async () => {
        type('pc-relay-value', 'https://a.relay')
        await click(saveButton())
      },
      () => within(screen.getByTestId('pc-methods-line')).getByRole('status'),
      `${en.pcLink.refusedSetting} ${en.pcLink.refusalLinkOff} the switch is off`,
      '[methods] refused:',
    ],
  ] as const)('a refusal of %s shows its line and is logged once under its operation', async (_name, command, error, press, status, text, prefix) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const s = state()
      await mount(s)
      await pastHold()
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
    await pastHold()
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
    await pastHold()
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
    expect(document.activeElement).toBe(within(knockOf(ids[to])).getByTestId('pc-knock-ignore'))
  })

  it('the only knock row ignored with the focus on its [Ignore], the push removing it before the answer: the section stays and its heading takes the focus', async () => {
    const s = state({ knocks: [knock(PC_ID)] })
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    screen.getByTestId('pc-knock-ignore').focus()
    await click(screen.getByTestId('pc-knock-ignore'))
    push(state())
    const heading = within(screen.getByTestId('pc-knocks')).getByRole('heading', { name: t('pcLink.knocks') })
    expect(document.activeElement).toBe(heading)
    await reply({ ok: { ignored: true } })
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
    expect(document.activeElement).toBe(within(knockOf(ids[1])).getByTestId('pc-knock-ignore'))
  })

  it.each([
    ['with a nearby PC listed', [{ id: NEAR_ID, name: 'study-pc', addresses: [] as string[], last_seen_ms: 0 }]],
    ['with Same network off', []],
  ])('the only knock row going with the focus hands it to its section heading (%s) — PCs nearby is a section of its own', async (_name, nearby) => {
    const base = state({ knocks: [knock(PC_ID)], nearby })
    const s = nearby.length === 0 ? { ...base, network: { ...base.network!, lan: false } } : base
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    screen.getByTestId('pc-knock-ignore').focus()
    await click(screen.getByTestId('pc-knock-ignore'))
    await reply({ ok: { ignored: true } })
    push({ ...s, knocks: [] })
    const heading = within(screen.getByTestId('pc-knocks')).getByRole('heading', { name: t('pcLink.knocks') })
    expect(document.activeElement).toBe(heading)
    // Focusable only until it loses the focus — it is no tab stop afterwards.
    act(() => heading.blur())
    expect(heading.hasAttribute('tabindex')).toBe(false)
  })

  it('a key made after a no-answer takes that line out of This PC', async () => {
    await mount(state())
    await click(screen.getByTestId('pc-new-key'))
    await pastHold()
    let reply = holdCommand(state(), 'peer.regenerateKey')
    await click(screen.getByTestId('pc-new-key-confirm'))
    await reply({ error: noAnswer('peer.regenerateKey') })
    expect(within(screen.getByTestId('pc-this')).getByRole('status').textContent).toBe(t('pcLink.noAnswerNewKey'))
    await click(screen.getByTestId('pc-new-key'))
    await pastHold()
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
    await pastHold()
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

  it('the stale line coming or going holds the guarded controls again', async () => {
    await mount(fresh())
    await pastHold()
    const turnOn = () => screen.getByTestId('pc-switch')
    expect(isOff(turnOn())).toBe(false)
    act(() => usePeerStore.setState({ readFailed: true }))
    expect(isOff(turnOn())).toBe(true)
    await pastHold()
    expect(isOff(turnOn())).toBe(false)
    act(() => usePeerStore.setState({ readFailed: false }))
    expect(isOff(turnOn())).toBe(true)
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

// ADR-0512: the in-page leave prompt over this panel's real registration — its [Save] goes through the card's save, a stopped leave
//   shows the card's own outcome.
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

  it("the prompt's [Save] sends the card's drafts in one setNetwork and the leave goes on", async () => {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    type('pc-relay-value', 'https://relay.example')
    type('pc-port-value', '47200')
    const answer = await leave()
    await click(screen.getByTestId('leave-prompt-save'))
    expect(sent('peer.setNetwork')).toEqual([['peer.setNetwork', { relay: 'https://relay.example', port: '47200' }]])
    expect(answer()).toBe(true)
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

  it.each([
    ['a name the name rule refuses', 'office pc'],
    ['the saved name', ''],
  ])('a leave by a key with %s in the Name goes on unasked with the focus still there; the next blur sends nothing', async (_what, text) => {
    const name = await typingName('x')
    type('pc-name', text)
    const answer = await leave()
    expect(answer()).toBe(true)
    expect(document.activeElement).toBe(name)
    act(() => name.blur())
    expect(sent('peer.setNetwork')).toEqual([])
    expect(value('pc-name')).toBe(text)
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

  it('a refused prompt save keeps the prompt open with the refusal; the card keeps its draft and shows the refusal too', async () => {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    type('pc-relay-value', 'nope')
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.setNetwork') throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'relay: not a URL' })
      return name === 'peer.list' ? fresh() : {}
    })
    const answer = await leave()
    await click(screen.getByTestId('leave-prompt-save'))
    expect(screen.getByTestId('leave-prompt-error').textContent).toContain('relay: not a URL')
    expect(screen.getByTestId('pc-methods-line').textContent).toContain('relay: not a URL')
    expect(value('pc-relay-value')).toBe('nope')
    expect(answer()).toBeUndefined()
  })

  it("a leave waiting for a card's answer whose approval was used up stops with that line, not the card's \"no longer waiting\"", async () => {
    const s = state({ requests: [request('add')] })
    await mount(s)
    render(<LeavePrompt label="main" />)
    await pastHold()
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

  it("a leave waiting for the card's Save that gets no answer stops with the card's no-answer line, drafts kept", async () => {
    await mount(fresh())
    render(<LeavePrompt label="main" />)
    type('pc-relay-value', 'https://relay.example')
    const reply = holdCommand(fresh(), 'peer.setNetwork')
    await click(saveButton())
    const answer = await leave()
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    await reply({ error: noAnswer('peer.setNetwork') })
    expect(screen.getByTestId('leave-prompt-error').textContent).toBe(en.pcLink.noAnswerMethods)
    expect(value('pc-relay-value')).toBe('https://relay.example')
    expect(answer()).toBeUndefined()
  })
})

describe("a PC's Remove — the row's [Remove] and its confirm (ADR-0518 d2)", () => {
  const rowOf = (id: string) => document.querySelector(`[data-pc="${id}"]`) as HTMLElement
  const removeButton = (id: string = PC_ID) => within(rowOf(id)).getByTestId('pc-remove')
  const line = () => screen.getByTestId('pc-others-line').textContent
  const confirmButton = () => screen.getByTestId('pc-remove-confirm')
  const cancelButton = () => screen.getByTestId('pc-remove-cancel')
  /** Opens the confirm from the row and presses its [Remove] past the hold. */
  async function removeFromRow(id: string = PC_ID) {
    await click(removeButton(id))
    await pastHold()
    await click(confirmButton())
  }

  it('each row shows [Edit] and [Remove] side by side; [Remove] is named for its PC', async () => {
    await mount(state({ pcs: [pc('online')] }))
    const buttons = within(rowOf(PC_ID)).getAllByRole('button')
    expect(buttons.map(b => b.textContent)).toEqual([t('pcLink.edit'), t('peers.remove')])
    expect(screen.getByRole('button', { name: t('pcLink.removeLabel', { name: 'office' }) })).toBe(removeButton())
  })

  it('[Remove] opens one confirm from the page — no dialog asked of the seam; Cancel has the focus, Enter cancels and sends nothing', async () => {
    await mount(state({ pcs: [pc('online')] }))
    await click(removeButton())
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
    expect(document.activeElement).toBe(removeButton())
  })

  it("only the confirm's [Remove] removes — held for 1 s; removed and saved closes it, the row goes and no line shows", async () => {
    await mount(state({ pcs: [pc('online')] }))
    // The list read after the answer no longer has the PC.
    const reply = holdCommand(state(), 'peer.remove')
    await click(removeButton())
    expect(isOff(confirmButton())).toBe(true)
    await click(confirmButton())
    expect(sent('peer.remove')).toEqual([])
    await pastHold()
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
    await pastHold()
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
    await pastHold()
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
    await pastHold()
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
          <PcConnectionTab viewId={null} slotId="s1" />
        </div>
        <Probe />
      </>,
    )
    await act(async () => {})
    await click(removeButton())
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    push(state())
    expect(frames.some(f => !f.row)).toBe(true)
    expect(frames.filter(f => !f.row && f.confirm)).toEqual([])
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add'))
    push(s)
    await pastHold()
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
    await pastHold()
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
    await pastHold()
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

  it("the answer before the push: the focus goes back to the row's [Remove], then to [Add PC] when the push takes the row", async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    // The read after the answer still lists the PC; the push that drops it comes later.
    const reply = holdCommand(s, 'peer.remove')
    await removeFromRow()
    await reply({ ok: { id: PC_ID, name: 'office', saved: true, message: 'm' } })
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(removeButton())
    push(state())
    expect(rowOf(PC_ID)).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add'))
  })

  it("Close while it waits, then the push: the focus goes back to the row's [Remove], then to [Add PC] when the push takes the row", async () => {
    const s = state({ pcs: [pc('online')] })
    await mount(s)
    const reply = holdCommand(state(), 'peer.remove')
    await removeFromRow()
    await click(cancelButton())
    expect(document.activeElement).toBe(removeButton())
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

  it('while it waits: Removing… after 1 s and only Close closes the confirm; the row\'s [Remove] is off, the rest of the tab is not held', async () => {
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
    expect(document.activeElement).toBe(removeButton())
    expect(isOff(removeButton())).toBe(true)
    for (const id of ['pc-edit', 'pc-add', 'pc-switch', 'pc-new-key']) expect(isOff(screen.getByTestId(id))).toBe(false)
    // An off [Remove] opens nothing.
    await click(removeButton())
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await reply({ error: new BusCommandError({ code: 'CONFLICT', message: 'no' }) })
    expect(isOff(removeButton())).toBe(false)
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
    expect(isOff(removeButton(PC_ID))).toBe(true)
    expect(isOff(removeButton(OTHER))).toBe(false)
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
    await pastHold()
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
    await click(removeButton())
    browserMouseDown(screen.getByTestId('pc-remove-overlay'))
    await act(async () => {})
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    expect(document.activeElement).toBe(cancelButton())
    expect(sent('peer.remove')).toEqual([])
  })

  it("the confirm's [Remove] waits out the hold again when a modal above it closes", async () => {
    /** A newer modal on this window's stack — main's approval popup, as far as the stack can tell. */
    function Above() {
      const ref = useRef<HTMLDivElement>(null)
      useModalLayer(ref)
      return createPortal(<div ref={ref} data-testid="above" />, document.body)
    }
    await mount(state({ pcs: [pc('online')] }))
    await click(removeButton())
    await pastHold()
    expect(isOff(confirmButton())).toBe(false)
    const above = render(<Above />)
    await act(async () => {})
    above.unmount()
    await act(async () => {})
    expect(isOff(confirmButton())).toBe(true)
    await click(confirmButton())
    expect(sent('peer.remove')).toEqual([])
  })

  it.each([
    ['the window gains the focus', () => window.dispatchEvent(new Event('focus'))],
    ['the window is resized', () => window.dispatchEvent(new Event('resize'))],
    ['the page becomes visible', () => document.dispatchEvent(new Event('visibilitychange'))],
  ])("the confirm's [Remove] waits out the hold again when %s", async (_name, happen) => {
    await mount(state({ pcs: [pc('online')] }))
    await click(removeButton())
    await pastHold()
    expect(isOff(confirmButton())).toBe(false)
    act(happen)
    expect(isOff(confirmButton())).toBe(true)
    await click(confirmButton())
    expect(sent('peer.remove')).toEqual([])
  })
})
