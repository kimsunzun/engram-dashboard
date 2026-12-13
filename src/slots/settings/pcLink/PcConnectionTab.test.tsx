// PcConnectionTab (ADR-0463 · ADR-0506) — the PC connection tab over the real peer store and the real `peers.*` commands; only the
// daemon call and the dialog seam are fakes. Measures: the approved section order, the switch and the method switches with their
// descriptions, the cards of ① and the system questions of ② with the hold and the answered placeholder, the turn-on hint, the rows
// of ③ and ④, ⑥ inert, the new-ID-key confirm (Cancel by default, Enter cancels), the language switch,
// the store's rule that a late read does not overwrite a newer broadcast, and each control's lock group while it waits for the daemon
// (no answer = the fake client rejecting with `CommandDeadlineError`, the client deadline's own error).

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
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
import { SHOW_AFTER_MS, WaitScope, WaitScopeProvider } from '../../../components/ui/daemonWait'
import PcConnectionTab, { ago } from './PcConnectionTab'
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
  it('a fresh install shows the switch and all four methods off, and the turn-on hint', async () => {
    await mount(fresh())
    expect(screen.getByRole('switch', { name: t('pcLink.switch') }).getAttribute('aria-checked')).toBe('false')
    for (const method of ['lan', 'relay', 'direct', 'lookup']) {
      expect(screen.getByTestId(`pc-method-${method}`).getAttribute('aria-checked')).toBe('false')
    }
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

  it('turning the link or a method on is held 1 s after anything moves; turning off never is', async () => {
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
    await tryOn()
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.setNetwork', expect.anything())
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
    ] as const) {
      expect(isOff(screen.getByTestId(id))).toBe(true)
      expect(screen.getByTestId(id).getAttribute('aria-describedby')).toContain(by.id)
      await click(screen.getByTestId(id))
    }
    expect(client.peerCommand).not.toHaveBeenCalledWith('peer.setNetwork', expect.anything())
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
    expect(word.textContent).toBe('연결 끊김 · 최근 연결: 2시간 전') // hangul-ok
  })

  it('[Edit] asks the dialog seam for that PC; 「Add another PC」 for an empty add dialog', async () => {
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

describe('waiting for the daemon — one lock group per control (settings-ui rule 6)', () => {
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
    expect(within(screen.getByTestId('pc-nearby')).getByRole('status').textContent).toBe(t('pcLink.noAnswerIgnore'))
    expect(isOff(screen.getByTestId('pc-knock-ignore'))).toBe(false)
    const again = holdCommand(s, 'peer.ignore')
    await click(screen.getByTestId('pc-knock-ignore'))
    await again({ error: notFound() })
    push(state())
    expect(document.querySelector('[data-knock]')).toBeNull()
    expect(within(screen.getByTestId('pc-nearby')).getByRole('status').textContent).toBe(t('pcLink.ignoreGone'))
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

  /** The tab under a wait scope, as a leave reads it. */
  async function mountIn(scope: WaitScope, s: PeerState) {
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? s : {}))
    const view = render(
      <WaitScopeProvider scope={scope}>
        <div data-testid="panel" style={{ overflow: 'auto' }}>
          <PcConnectionTab viewId={null} slotId="s1" />
        </div>
      </WaitScopeProvider>,
    )
    await act(async () => {})
    return view
  }
  const lateLogs = (spy: { mock: { calls: unknown[][] } }) => spy.mock.calls.filter(([first]) => String(first).startsWith('[daemonWait]'))

  it('a knock row removed by a push while its [Ignore] waits: the run stays in the scope, its outcome shows below the rows, nothing logged late', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    try {
      const scope = new WaitScope()
      const s = state({ knocks: [knock(PC_ID)] })
      await mountIn(scope, s)
      const reply = holdCommand(s, 'peer.ignore')
      await click(screen.getByTestId('pc-knock-ignore'))
      push(state())
      expect(document.querySelector('[data-knock]')).toBeNull()
      expect(scope.inFlight()).toHaveLength(1)
      const open = scope.inFlight()[0]
      await reply({ error: noAnswer('peer.ignore') })
      await expect(open).resolves.toBe('noAnswer')
      expect(scope.inFlight()).toHaveLength(0)
      expect(within(screen.getByTestId('pc-nearby')).getByRole('status').textContent).toBe(t('pcLink.noAnswerIgnore'))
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
      const scope = new WaitScope()
      const s = state({ requests: [request('add'), request('add', { request: 'r2' })] })
      await mountIn(scope, s)
      await pastHold()
      const reply = holdCommand(s, 'peer.deny')
      await click(within(cardOf('r1')).getByTestId('peers-deny'))
      push(state({ requests: [request('add', { request: 'r2' })] }))
      expect(cardOf('r1')).toBeNull()
      expect(scope.inFlight()).toHaveLength(1)
      await reply({ error: new BusCommandError({ code: 'INTERNAL', message: 'could not save the decision' }) })
      expect(scope.inFlight()).toHaveLength(0)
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
      const view = await mountIn(new WaitScope(), s)
      const reply = holdCommand(s, 'peer.ignore')
      await click(screen.getByTestId('pc-knock-ignore'))
      view.unmount()
      await reply({ error: noAnswer('peer.ignore') })
      expect(lateLogs(warn)).toHaveLength(1)
    } finally {
      warn.mockRestore()
    }
  })

  it.each([
    ['a refusal', () => new BusCommandError({ code: 'INTERNAL', message: 'could not save the decision' }), 'Failed: INTERNAL: could not save the decision'],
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

  it('the only system question gone before its refusal: its group stays in ② to show the line, until a new question shows', async () => {
    const q = request('acceptList', { agent_id: null, agent_name: null })
    await mount(state({ requests: [q] }))
    await pastHold()
    const reply = holdCommand(state(), 'peer.approve')
    await click(screen.getByTestId('peers-accept'))
    push(state())
    await reply({ error: new BusCommandError({ code: 'INTERNAL', message: 'list not saved' }) })
    expect(within(screen.getByTestId('pc-system-questions')).getByRole('status').textContent).toBe('Failed: INTERNAL: list not saved')
    push(state({ requests: [request('adopt', { request: 'q2', agent_id: null, agent_name: null })] }))
    expect(within(screen.getByTestId('pc-system-questions')).queryByRole('status')).toBeNull()
  })

  it('NOT_FOUND is a refusal to the wait scope (a leave must not read it as sent) while the row says its plain line', async () => {
    const scope = new WaitScope()
    const s = state({ knocks: [knock(PC_ID)] })
    await mountIn(scope, s)
    const reply = holdCommand(s, 'peer.ignore')
    await click(screen.getByTestId('pc-knock-ignore'))
    const open = scope.inFlight()[0]
    await reply({ error: notFound() })
    await expect(open).resolves.toBe('failed')
    expect(within(screen.getByTestId('pc-nearby')).getByRole('status').textContent).toBe(t('pcLink.ignoreGone'))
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

  it('the only knock row going with the focus hands it to the section\'s first button — a nearby PC\'s [Add]', async () => {
    const nearby = [{ id: NEAR_ID, name: 'study-pc', addresses: [], last_seen_ms: 0 }]
    const s = state({ knocks: [knock(PC_ID)], nearby })
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    screen.getByTestId('pc-knock-ignore').focus()
    await click(screen.getByTestId('pc-knock-ignore'))
    await reply({ ok: { ignored: true } })
    push(state({ nearby }))
    expect(document.activeElement).toBe(screen.getByTestId('pc-nearby-add'))
  })

  it('the only knock row going with the focus hands it to the section heading when the section has no button left', async () => {
    const s = { ...state({ knocks: [knock(PC_ID)] }), network: { ...state().network!, lan: false } }
    await mount(s)
    const reply = holdCommand(s, 'peer.ignore')
    screen.getByTestId('pc-knock-ignore').focus()
    await click(screen.getByTestId('pc-knock-ignore'))
    await reply({ ok: { ignored: true } })
    push({ ...s, knocks: [] })
    const heading = within(screen.getByTestId('pc-nearby')).getByRole('heading', { name: t('pcLink.nearby') })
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
    expect(within(screen.getByTestId('pc-this')).queryByRole('status')).toBeNull()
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
