// PcConnectionTab (ADR-0463 · ADR-0466) — the PC connection tab over the real peer store and the real `peers.*` commands; only the
// daemon call and the dialog seam are fakes. Measures: the approved section order, the switch and the method switches with their
// descriptions, the cards of ① and the system questions of ② with the hold and the answered placeholder, the accept-new countdown and
// its turn-on hint, the rows of ③ and ④, ⑥ inert, the new-ID-key confirm (Cancel by default, Enter cancels), the language switch and
// the store's rule that a late read does not overwrite a newer broadcast.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'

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
import PcConnectionTab, { ago, clock } from './PcConnectionTab'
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
    accept_new: { open: false, closes_in_s: null },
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

function incoming(over: Partial<PeerState['requests'][number]> = {}): PeerState['requests'][number] {
  return request('incoming', {
    request: 'in1',
    agent_id: null,
    agent_name: null,
    heading: '“home” asked to connect. Add this PC?',
    lines: [groupId(PC_ID), 'Check that it matches the ID under “This PC” in the other PC’s settings. Add it only if it is your PC.'],
    ...over,
  })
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
  it('reads peer.list on mount and shows the sections in the approved order — ① only while something waits', async () => {
    await mount(state())
    expect(client.peerCommand).toHaveBeenCalledWith('peer.list', { agents: false })
    const rest = ['pc-this', 'pc-others', 'pc-nearby', 'pc-methods', 'pc-app-connection', 'pc-new-key-row']
    expect(sectionOrder()).toEqual(['pc-switch-section', ...rest])
    push(state({ requests: [request('add')] }))
    expect(sectionOrder()).toEqual(['pc-switch-section', 'pc-requests', ...rest])
    expect(screen.getByRole('region', { name: t('pcLink.requests') })).toBeTruthy()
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

describe('the switch and the connection methods', () => {
  it('a fresh install shows the switch and all four methods off, and 「Allow new PCs」 off with the turn-on hint', async () => {
    await mount(fresh())
    expect(screen.getByRole('switch', { name: t('pcLink.switch') }).getAttribute('aria-checked')).toBe('false')
    for (const method of ['lan', 'relay', 'direct', 'lookup']) {
      expect(screen.getByTestId(`pc-method-${method}`).getAttribute('aria-checked')).toBe('false')
    }
    expect(isOff(screen.getByTestId('pc-allow-new'))).toBe(true)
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

  it('turning the link, a method or the accept window on is held 1 s after anything moves; turning off never is', async () => {
    await mount(fresh())
    const tryOn = async () => {
      await click(screen.getByTestId('pc-switch'))
      await click(screen.getByTestId('pc-method-relay'))
    }
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
    await tryOn()
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.setNetwork', expect.anything())
    await pastHold()
    // ① appearing above moves everything below the switch: held again.
    push({ ...fresh(), endpoint: 'up', requests: [request('add')] })
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
    expect(isOff(screen.getByTestId('pc-allow-new'))).toBe(true)
    await tryOn()
    await click(screen.getByTestId('pc-allow-new'))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.setNetwork', expect.anything())
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.acceptNew', expect.anything())
    // Turning off is never held.
    push(state({ requests: [request('add'), request('add', { request: 'r2' })] }))
    await click(screen.getByTestId('pc-switch'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { enabled: false })
  })

  it('a turn-on press right after the panel scrolls is refused before React re-renders the hold', async () => {
    await mount(fresh())
    await pastHold()
    screen.getByTestId('panel').dispatchEvent(new Event('scroll'))
    fireEvent.click(screen.getByTestId('pc-switch'))
    fireEvent.click(screen.getByTestId('pc-method-lan'))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.setNetwork', expect.anything())
  })

  it.each([
    ['relay', 'pc-relay-value', 'https://my.relay'],
    ['lookup', 'pc-lookup-value', 'https://my.lookup'],
    ['direct', 'pc-port-value', '47200'],
  ] as const)('a typed %s value blocks every turn-on until Apply or Undo; turning off stays available', async (method, field, typed) => {
    const s = fresh()
    await mount({ ...s, endpoint: 'up', network: { ...s.network!, enabled: false, lan: true } })
    await pastHold()
    fireEvent.change(screen.getByTestId(field), { target: { value: typed } })
    const hint = screen.getByTestId('pc-dirty-hint')
    expect(hint.textContent).toBe(t('pcLink.dirtyHint'))
    // Beside ⑤'s Apply / Undo too; the switches there point to that one.
    const near = screen.getByTestId('pc-dirty-hint-methods')
    expect(near.textContent).toBe(t('pcLink.dirtyHint'))
    expect(near.previousElementSibling?.contains(screen.getByTestId('pc-methods-apply'))).toBe(true)
    for (const [id, by] of [
      ['pc-switch', hint],
      [`pc-method-${method}`, near],
      ['pc-method-lookup', near],
      ['pc-allow-new', hint],
    ] as const) {
      expect(isOff(screen.getByTestId(id))).toBe(true)
      expect(screen.getByTestId(id).getAttribute('aria-describedby')).toContain(by.id)
      await click(screen.getByTestId(id))
    }
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.setNetwork', expect.anything())
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.acceptNew', expect.anything())
    // Turning off is never blocked — Same network is on.
    await click(screen.getByTestId('pc-method-lan'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { lan: false })
    // Undo: the row shows the saved value again and turning on is back.
    await click(screen.getByTestId('pc-methods-undo'))
    expect((screen.getByTestId(field) as HTMLInputElement).value).toBe('')
    expect(screen.queryByTestId('pc-dirty-hint')).toBeNull()
    await pastHold()
    await click(screen.getByTestId(`pc-method-${method}`))
    const flag = { relay: 'relay_on', lookup: 'lookup_on', direct: 'direct' }[method]
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { [flag]: true })
  })
  it('a typed name blocks the switch too, and its Undo frees it; a switch never sends a draft', async () => {
    await mount(fresh())
    await pastHold()
    fireEvent.change(screen.getByLabelText(t('pcLink.name')), { target: { value: 'study' } })
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
    // The hint shows beside the name's Save / Undo; ⑤ has nothing typed, so its switches point to the line under the switch.
    expect(within(screen.getByTestId('pc-this')).getByTestId('pc-dirty-hint-name').textContent).toBe(t('pcLink.dirtyHint'))
    expect(screen.queryByTestId('pc-dirty-hint-methods')).toBeNull()
    expect(screen.getByTestId('pc-method-lan').getAttribute('aria-describedby')).toContain(screen.getByTestId('pc-dirty-hint').id)
    await click(screen.getByTestId('pc-name-undo'))
    expect((screen.getByLabelText(t('pcLink.name')) as HTMLInputElement).value).toBe('')
    await pastHold()
    await click(screen.getByTestId('pc-switch'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { enabled: true })
  })

  it('typing back the saved value leaves nothing to apply and blocks nothing', async () => {
    await mount(fresh())
    await pastHold()
    fireEvent.change(screen.getByTestId('pc-port-value'), { target: { value: '47200' } })
    fireEvent.change(screen.getByTestId('pc-port-value'), { target: { value: '' } })
    expect(screen.queryByTestId('pc-dirty-hint')).toBeNull()
    expect(screen.queryByTestId('pc-methods-apply')).toBeNull()
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(false)
  })
  it('a successful Apply drops a draft only while its row still shows the value sent — typing during the call stays', async () => {
    const s = fresh()
    await mount(s)
    let answer: (v: unknown) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.setNetwork' ? new Promise(resolve => (answer = resolve)) : Promise.resolve(s),
    )
    fireEvent.change(screen.getByTestId('pc-relay-value'), { target: { value: 'https://a.relay' } })
    fireEvent.change(screen.getByTestId('pc-lookup-value'), { target: { value: 'https://a.lookup' } })
    await click(screen.getByTestId('pc-methods-apply'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { relay: 'https://a.relay', address_lookup: 'https://a.lookup' })
    fireEvent.change(screen.getByTestId('pc-lookup-value'), { target: { value: 'https://b.lookup' } })
    const saved = { ...s, network: { ...s.network!, relay: 'https://a.relay', address_lookup: 'https://a.lookup' } }
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? saved : {}))
    await act(async () => {
      answer({ outcome: 'applied' })
    })
    push(saved)
    await act(async () => {})
    expect((screen.getByTestId('pc-relay-value') as HTMLInputElement).value).toBe('https://a.relay')
    expect((screen.getByTestId('pc-lookup-value') as HTMLInputElement).value).toBe('https://b.lookup')
    // The kept draft is now over the value sent: still pending, still blocking.
    expect(screen.getByTestId('pc-methods-apply')).toBeTruthy()
    expect(isOff(screen.getByTestId('pc-switch'))).toBe(true)
  })
  it('a draft survives re-reads that leave its own saved value alone; it goes when that value is changed elsewhere', async () => {
    const s = fresh()
    await mount(s)
    fireEvent.change(screen.getByTestId('pc-lookup-value'), { target: { value: 'https://my.lookup' } })
    fireEvent.change(screen.getByTestId('pc-port-value'), { target: { value: '47200' } })
    // Elsewhere (another window, an approved agent request) the relay and the port change.
    push({ ...s, network: { ...s.network!, relay: 'https://other.relay', port: 47300 } })
    await act(async () => {})
    expect((screen.getByTestId('pc-lookup-value') as HTMLInputElement).value).toBe('https://my.lookup')
    expect((screen.getByTestId('pc-relay-value') as HTMLInputElement).value).toBe('https://other.relay')
    // The port draft was typed over another saved port: it goes, the row shows the new saved one — no silent revert by Apply.
    expect((screen.getByTestId('pc-port-value') as HTMLInputElement).value).toBe('47300')
    await click(screen.getByTestId('pc-methods-apply'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { address_lookup: 'https://my.lookup' })
  })
  it('a refused Apply keeps the typed value and says why beside the methods', async () => {
    await mount(fresh())
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.setNetwork') throw new Error('INVALID_ARGUMENT: not a relay URL')
      return fresh()
    })
    fireEvent.change(screen.getByTestId('pc-relay-value'), { target: { value: 'nope' } })
    await click(screen.getByTestId('pc-methods-apply'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { relay: 'nope' })
    expect((screen.getByTestId('pc-relay-value') as HTMLInputElement).value).toBe('nope')
    const status = within(screen.getByTestId('pc-methods')).getByRole('status')
    expect(status.querySelector('bdi[data-outside]')?.textContent).toBe('INVALID_ARGUMENT: not a relay URL')
  })
  it('a link error shows at the switch as isolated text', async () => {
    await mount(state({ endpoint: 'error', endpoint_error: HOSTILE }))
    const alert = within(screen.getByTestId('pc-switch-section')).getByRole('alert')
    expect(alert.querySelector('bdi[data-outside]')?.textContent).toBe(HOSTILE)
  })

  it.each([
    ['lan', 'descLan', 'lan'],
    ['relay', 'descRelay', 'relay_on'],
    ['direct', 'descDirect', 'direct'],
    ['lookup', 'descLookup', 'lookup_on'],
  ] as const)('the %s method shows its description without expansion and toggles its own flag', async (method, desc, flag) => {
    await mount(fresh())
    const description = screen.getByTestId(`pc-method-${method}-description`)
    expect(description.textContent).toBe(t(`pcLink.${desc}`))
    expect(screen.getByTestId(`pc-method-${method}`).getAttribute('aria-describedby')).toBe(description.id)
    await pastHold()
    await click(screen.getByTestId(`pc-method-${method}`))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { [flag]: true })
  })

  it('a value is edited in its row and sent by one Apply shown only while it differs', async () => {
    await mount(state())
    expect(screen.queryByTestId('pc-methods-apply')).toBeNull()
    expect((screen.getByTestId('pc-relay-value') as HTMLInputElement).placeholder).toBe(t('pcLink.helperDefault'))
    fireEvent.change(screen.getByTestId('pc-relay-value'), { target: { value: 'https://relay.example' } })
    fireEvent.change(screen.getByTestId('pc-port-value'), { target: { value: '47200' } })
    await click(screen.getByTestId('pc-methods-apply'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { relay: 'https://relay.example', port: '47200' })
    // Back to the saved values: nothing to apply.
    fireEvent.change(screen.getByTestId('pc-relay-value'), { target: { value: '' } })
    fireEvent.change(screen.getByTestId('pc-port-value'), { target: { value: '' } })
    expect(screen.queryByTestId('pc-methods-apply')).toBeNull()
  })

  it('a saved URL shows in its row and clearing it applies default', async () => {
    const s = state()
    await mount({ ...s, network: { ...s.network!, address_lookup: 'https://lookup.example' } })
    expect((screen.getByTestId('pc-lookup-value') as HTMLInputElement).value).toBe('https://lookup.example')
    fireEvent.change(screen.getByTestId('pc-lookup-value'), { target: { value: '' } })
    await click(screen.getByTestId('pc-methods-apply'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { address_lookup: 'default' })
  })

  it('the port sits in the words of "Port {n}" and shows the port in use as its placeholder', async () => {
    await mount(state())
    const portRow = screen.getByTestId('pc-port-value').closest('label') as HTMLElement
    expect(portRow.textContent).toBe(t('pcLink.port', { n: '' }).trim())
    expect((screen.getByTestId('pc-port-value') as HTMLInputElement).placeholder).toBe('47120')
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

  it('an incoming card names no asking agent and answers Ignore with a plain peer.deny', async () => {
    await mount(state({ requests: [incoming()] }))
    const card = document.querySelector('[data-request="in1"]') as HTMLElement
    expect(card.textContent).not.toContain(t('peers.askedBySystem'))
    expect(within(card).getByText(groupId(PC_ID))).toBeTruthy()
    await click(within(card).getByTestId('peers-incoming-ignore'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.deny', { request: 'in1' })
  })

  it('an incoming card answers Add with peer.approve once the hold is over', async () => {
    await mount(state({ requests: [incoming()] }))
    await pastHold()
    await click(screen.getByTestId('peers-incoming-add'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.approve', { request: 'in1' })
  })

  it('Allow and Add are held for 1 s after the cards appear or change; no is never held', async () => {
    await mount(state())
    push(state({ requests: [request('add'), incoming()] }))
    expect(isOff(screen.getByTestId('peers-approve'))).toBe(true)
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(true)
    expect(screen.getByTestId('peers-deny').getAttribute('aria-disabled')).toBeNull()
    await click(screen.getByTestId('peers-incoming-add'))
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.approve', expect.anything())
    await pastHold()
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(false)
    // A new card above moves the rest: held again.
    push(state({ requests: [request('add', { request: 'r0' }), request('add'), incoming()] }))
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(true)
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
    await mount(state({ requests: [incoming()] }))
    await pastHold()
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(false)
    act(() => {
      setLanguage('ko')
    })
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(true)
  })

  it("a move of this slot's place in the layout (no resize) holds the answer buttons again", async () => {
    const rect = (x0: number) => ({ slot_id: 's1', x0, y0: 0, x1: x0 + 0.5, y1: 1 })
    const place = (x0: number) =>
      act(() => useViewStore.setState({ layouts: { v1: { slotRects: [rect(x0)] } } } as unknown as Parameters<typeof useViewStore.setState>[0]))
    place(0)
    await mount(state({ requests: [incoming()] }), 'v1')
    await pastHold()
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(false)
    place(0.25)
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(true)
  })

  it.each([
    ['incoming Add', () => [incoming()], 'peers-incoming-add'],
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
    await mount(state({ requests: [incoming()] }))
    const width = screen.getByTestId('peers-incoming-add').style.width
    expect(width).not.toBe('')
    expect(screen.getByTestId('peers-incoming-ignore').style.width).toBe(width)
    act(() => {
      setLanguage('ko')
    })
    expect(screen.getByTestId('peers-incoming-add').style.width).toBe(width)
  })

  it('an answered card keeps its place for 3 s, then ① goes when nothing else waits', async () => {
    await mount(state({ requests: [request('add'), incoming()] }))
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? state({ requests: [incoming()] }) : {}))
    await click(screen.getByTestId('peers-approve'))
    const order = () =>
      Array.from(document.querySelectorAll('[data-ghost], [data-request]')).map(el => el.getAttribute('data-ghost') ?? el.getAttribute('data-request'))
    expect(order()).toEqual(['r1', 'in1'])
    expect(document.querySelector('[data-ghost="r1"]')?.querySelector('button')).toBeNull()
    await act(async () => {
      vi.advanceTimersByTime(ANSWERED_MS)
    })
    expect(order()).toEqual(['in1'])
    // The card moved up into the answered one's place: held again.
    expect(isOff(screen.getByTestId('peers-incoming-add'))).toBe(true)
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? state() : {}))
    await click(screen.getByTestId('peers-incoming-ignore'))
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

  it('a name is saved through lan_name only while it differs; an empty name goes back to the computer name', async () => {
    const s = state()
    await mount({ ...s, network: { ...s.network!, lan_name: 'desk-home' }, name: 'desk-home' })
    const name = screen.getByLabelText(t('pcLink.name')) as HTMLInputElement
    expect(name.value).toBe('desk-home')
    expect(screen.queryByTestId('pc-name-save')).toBeNull()
    fireEvent.change(name, { target: { value: ' study ' } })
    await click(screen.getByTestId('pc-name-save'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { lan_name: 'study' })
    fireEvent.change(screen.getByLabelText(t('pcLink.name')), { target: { value: '' } })
    await click(screen.getByTestId('pc-name-save'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.setNetwork', { lan_name: 'default' })
  })
})

describe('③ other PCs and the accept-new window', () => {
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
    expect(word.textContent).toBe('연결 끊김 · 최근 연결: 2시간 전') // hangul-ok
  })

  it('[Edit] asks the dialog seam for that PC; 「Add another PC」 for an empty add dialog', async () => {
    await mount(state({ pcs: [pc('online')] }))
    await click(screen.getByRole('button', { name: t('pcLink.editTitle', { name: 'office' }) }))
    expect(lastDialog()).toEqual({ kind: 'edit', id: PC_ID })
    await click(screen.getByTestId('pc-add'))
    expect(lastDialog()).toEqual({ kind: 'add' })
  })

  it('「Allow new PCs」 opens the window; the countdown runs and [Stop allowing] closes it', async () => {
    await mount(state())
    expect(screen.queryByTestId('pc-turn-on-hint')).toBeNull()
    await pastHold()
    await click(screen.getByTestId('pc-allow-new'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.acceptNew', { open: true })
    push(state({ accept_new: { open: true, closes_in_s: 272 } }))
    const line = () => screen.queryByTestId('pc-accept-window')
    expect(line()?.textContent).toContain(t('pcLink.receiving', { time: '4:32' }))
    await act(async () => {
      vi.advanceTimersByTime(1000)
    })
    expect(line()?.textContent).toContain(t('pcLink.receiving', { time: '4:31' }))
    await click(screen.getByTestId('pc-stop-allowing'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.acceptNew', { open: false })
    push(state())
    expect(line()).toBeNull()
    expect(screen.queryByTestId('pc-stop-allowing')).toBeNull()
  })

  it('the countdown stops at 0:00 and keeps [Stop allowing] while the state says open; a closed state takes both away', async () => {
    await mount(state({ accept_new: { open: true, closes_in_s: 2 } }))
    expect(screen.getByTestId('pc-accept-window').textContent).toContain(t('pcLink.receiving', { time: '0:02' }))
    await act(async () => {
      vi.advanceTimersByTime(5000)
    })
    expect(screen.getByTestId('pc-accept-window').textContent).toContain(t('pcLink.receiving', { time: '0:00' }))
    expect(screen.getByTestId('pc-stop-allowing')).toBeTruthy()
    push(state())
    expect(screen.queryByTestId('pc-accept-window')).toBeNull()
    expect(screen.queryByTestId('pc-stop-allowing')).toBeNull()
  })

  it('after 0:00 a wall clock set back does not lift the countdown again', async () => {
    await mount(state({ accept_new: { open: true, closes_in_s: 2 } }))
    const line = () => screen.getByTestId('pc-accept-window').textContent
    await act(async () => {
      vi.advanceTimersByTime(3000)
    })
    expect(line()).toContain(t('pcLink.receiving', { time: '0:00' }))
    vi.setSystemTime(NOW)
    await act(async () => {
      vi.advanceTimersByTime(1000)
    })
    expect(line()).toContain(t('pcLink.receiving', { time: '0:00' }))
  })

  it('an open state with 0 seconds left (the daemon rounds down) still offers [Stop allowing] at 0:00', async () => {
    await mount(state({ accept_new: { open: true, closes_in_s: 0 } }))
    expect(screen.getByTestId('pc-accept-window').textContent).toContain(t('pcLink.receiving', { time: '0:00' }))
    await click(screen.getByTestId('pc-stop-allowing'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.acceptNew', { open: false })
    push(state())
    expect(screen.queryByTestId('pc-stop-allowing')).toBeNull()
  })

  it('with the peer link not up, 「Allow new PCs」 is off with the turn-on hint and sends nothing', async () => {
    await mount(state({ endpoint: 'off' }))
    const button = screen.getByTestId('pc-allow-new')
    expect(isOff(button)).toBe(true)
    expect(button.getAttribute('aria-describedby')).toBe(screen.getByTestId('pc-turn-on-hint').id)
    await click(button)
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.acceptNew', expect.anything())
  })

  it('clock() and ago() words', () => {
    expect(clock(272)).toBe('4:32')
    expect(clock(60)).toBe('1:00')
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

  it('a PC that tried to connect shows its ID end, tries and last time, and [Add] opens the add dialog prefilled', async () => {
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

  it('a press on the backdrop cancels, sends nothing and gives the focus back to the button', async () => {
    await open()
    browserMouseDown(screen.getByTestId('pc-new-key-overlay'))
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-new-key'))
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

describe('a failed read', () => {
  it('a failed read after an action says the shown state may be stale; the next state received takes the line away', async () => {
    await mount(state())
    expect(screen.queryByTestId('pc-read-failed')).toBeNull()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.list') throw new Error('connection down')
      return {}
    })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await pastHold()
    await click(screen.getByTestId('pc-allow-new'))
    expect(client.peerCommand).toHaveBeenCalledWith('peer.acceptNew', { open: true })
    expect(screen.getByTestId('pc-read-failed').textContent).toBe(t('pcLink.readFailedStale'))
    expect(screen.getByTestId('pc-switch-section')).toBeTruthy()
    push(state({ accept_new: { open: true, closes_in_s: 300 } }))
    expect(screen.queryByTestId('pc-read-failed')).toBeNull()
    warn.mockRestore()
  })

  it('a confirmed open whose follow-up read fails with no push still offers [Stop allowing]; a confirmed stop takes it away', async () => {
    await mount(state())
    let window: unknown = { open: true, closes_in_s: 300 }
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.list') throw new Error('connection down')
      if (name === 'peer.acceptNew') return { outcome: 'applied', request: null, accept_new: window, message: 'm' }
      return {}
    })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await pastHold()
    await click(screen.getByTestId('pc-allow-new'))
    expect(screen.getByTestId('pc-accept-window').textContent).toContain(t('pcLink.receiving', { time: '5:00' }))
    expect(screen.getByTestId('pc-read-failed')).toBeTruthy()
    window = { open: false }
    await click(screen.getByTestId('pc-stop-allowing'))
    expect(screen.queryByTestId('pc-stop-allowing')).toBeNull()
    warn.mockRestore()
  })

  it('the stale line coming or going holds the guarded controls again', async () => {
    await mount(state())
    await pastHold()
    const allow = () => screen.getByTestId('pc-allow-new')
    expect(isOff(allow())).toBe(false)
    act(() => usePeerStore.setState({ readFailed: true }))
    expect(isOff(allow())).toBe(true)
    await pastHold()
    expect(isOff(allow())).toBe(false)
    act(() => usePeerStore.setState({ readFailed: false }))
    expect(isOff(allow())).toBe(true)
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

  it('a read that fails after a drop came meanwhile still shows the stale line', async () => {
    await mount(state())
    let fail: (e: Error) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.list' ? new Promise((_, reject) => (fail = reject)) : Promise.resolve({}),
    )
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await pastHold()
    await click(screen.getByTestId('pc-allow-new'))
    act(() => usePeerStore.getState().dropRequests())
    await act(async () => fail(new Error('connection down')))
    expect(screen.getByTestId('pc-read-failed').textContent).toBe(t('pcLink.readFailedStale'))
    warn.mockRestore()
  })

  it('an acceptNew answer does not overwrite a broadcast that came during the call', () => {
    usePeerStore.getState().receive(state())
    const since = { broadcasts: usePeerStore.getState().broadcasts, drops: usePeerStore.getState().drops }
    usePeerStore.getState().receive(state({ id: 'newer' }))
    usePeerStore.getState().acceptNewAnswered({ open: true, closes_in_s: 300 }, since)
    expect(usePeerStore.getState().state?.accept_new.open).toBe(false)
    usePeerStore.getState().acceptNewAnswered({ open: true, closes_in_s: 300 }, { broadcasts: usePeerStore.getState().broadcasts, drops: usePeerStore.getState().drops })
    expect(usePeerStore.getState().state?.accept_new).toEqual({ open: true, closes_in_s: 300 })
  })
})
