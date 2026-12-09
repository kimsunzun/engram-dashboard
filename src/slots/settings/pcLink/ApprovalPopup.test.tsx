// ApprovalPopup (ADR-0468) — main's in-app approval popup over the real peer store, the real `peers.*` commands and the real modal
// stack; only the daemon call, the shortcut pause and the window API are fakes. Measures: one question at a time (only the `popup` row)
// with "{n} more waiting", the 1 s hold on every answer but the plain no (which has the focus), ✕ / Esc = deny, a backdrop press answers
// nothing, the buttons per kind (Start fresh behind its confirm), topmost over the new-ID-key confirm, shortcuts paused, no window raise.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

const keys = vi.hoisted(() => ({ paused: [] as boolean[] }))
vi.mock('../../../commands/keybindings', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../commands/keybindings')>()),
  pauseKeybindings: () => {
    keys.paused.push(true)
    return () => keys.paused.push(false)
  },
}))

// Every way a page could raise, show, restore or focus its OS window — none may be called.
const win = vi.hoisted(() => ({
  label: 'main',
  show: vi.fn(),
  setFocus: vi.fn(),
  unminimize: vi.fn(),
  maximize: vi.fn(),
  requestUserAttention: vi.fn(),
  setAlwaysOnTop: vi.fn(),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => win }))
const invoke = vi.hoisted(() => vi.fn(async () => undefined))
vi.mock('@tauri-apps/api/core', () => ({ invoke }))

vi.mock('./PcDialogs', () => ({ PcDialogHost: () => null }))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { useModalLayer } from '../../../components/ui/modalStack'
import { t } from '../../../i18n'
import { usePeerStore } from '../../../store/peerStore'
import ApprovalPopup from './ApprovalPopup'
import PcConnectionTab from './PcConnectionTab'
import { HOLD_MS } from './peerUi'

const NOW = Date.UTC(2026, 11, 7, 12, 0, 0)

function request(kind: string, over: Partial<PeerStateRequest> = {}): PeerStateRequest {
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
    lines: ['Approving adds it.'],
    popup: false,
    ...over,
  }
}

const system = (kind: string, over: Partial<PeerStateRequest> = {}) =>
  request(kind, { agent_id: null, agent_name: null, heading: `question ${kind}`, ...over })

function state(requests: PeerStateRequest[]): PeerState {
  return {
    state: 'ready',
    reason: null,
    id: 'a'.repeat(64),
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
    requests,
    actions: [],
  }
}

/** A pushed state, as the store receives it — the reads after an answer get it too. */
function push(requests: PeerStateRequest[]) {
  const s = state(requests)
  client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? s : {}))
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

const popup = () => screen.queryByTestId('approval-popup')
const box = () => screen.getByTestId('approval-popup')
const inPopup = () => within(screen.getByTestId('approval-popup'))
const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'
/** The answer buttons of the shown question, in order (the ✕ is not one). */
const answers = () =>
  Array.from(screen.getByTestId('approval-popup').querySelectorAll<HTMLButtonElement>('[data-request] button')).map(b => b.textContent)
const answerCalls = () => client.peerCommand.mock.calls.filter(([name]) => name !== 'peer.list')

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  client.peerCommand.mockImplementation(async () => ({}))
  keys.paused.length = 0
  usePeerStore.setState({ state: null, broadcasts: 0, readFailed: false })
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('what it shows', () => {
  it('nothing while no row carries popup — no overlay, no pause', () => {
    render(<ApprovalPopup />)
    push([request('add'), system('acceptList', { request: 's1' })])
    expect(popup()).toBeNull()
    expect(screen.queryByTestId('approval-popup-overlay')).toBeNull()
    expect(keys.paused).toEqual([])
  })

  it('one question at a time — only the popup row — with "{n} more waiting" for the rest', () => {
    render(<ApprovalPopup />)
    push([
      request('add', { request: 'r1', heading: 'first' }),
      request('rename', { request: 'r2', heading: 'second', popup: true }),
      system('acceptList', { request: 's1' }),
    ])
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1)
    expect(inPopup().getByText('second')).toBeTruthy()
    expect(inPopup().queryByText('first')).toBeNull()
    expect(screen.getByRole('alertdialog', { name: 'Engram — approval needed' })).toBeTruthy()
    expect(screen.getByTestId('approval-popup-more').textContent).toBe(t('pcLink.moreWaiting', { count: '2' }))

    push([request('rename', { request: 'r2', heading: 'second', popup: true })])
    expect(screen.queryByTestId('approval-popup-more')).toBeNull()
  })

  it('goes when the daemon moves the flag off, and shows the next flagged question in its place', () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true, heading: 'first' })])
    push([request('add', { request: 'r2', popup: true, heading: 'next' })])
    expect(inPopup().getByText('next')).toBeTruthy()
    push([request('add', { request: 'r2', heading: 'next' })])
    expect(popup()).toBeNull()
  })
})

describe('answers', () => {
  it('Allow, the third answer, the plain no and ✕ all wait out the 1 s hold when the question appears; the focus stays on the box', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    const allow = inPopup().getByTestId('peers-approve')
    const deny = inPopup().getByTestId('peers-deny')
    const stop = inPopup().getByTestId('peers-deny-stop')
    const close = screen.getByTestId('approval-popup-close')
    expect(document.activeElement).toBe(box())
    expect([isOff(allow), isOff(deny), isOff(stop), isOff(close)]).toEqual([true, true, true, true])
    for (const b of [allow, deny, stop, close]) await click(b)
    expect(answerCalls()).toEqual([])

    await pastHold()
    expect([isOff(allow), isOff(deny), isOff(stop), isOff(close)]).toEqual([false, false, false, false])
    expect(document.activeElement).toBe(box())
    await click(stop)
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1', stop_asking: true }]])
  })

  it('a new question is held again — the hold starts when it appears', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    push([request('add', { request: 'r2', popup: true })])
    const allow = inPopup().getByTestId('peers-approve')
    expect(isOff(allow)).toBe(true)
    expect(document.activeElement).toBe(box())
    await pastHold()
    await click(allow)
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r2' }]])
  })

  it('✕ denies — once its hold is over (a click aimed at main can land on it)', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await click(screen.getByTestId('approval-popup-close'))
    expect(answerCalls()).toEqual([])
    await pastHold()
    await click(screen.getByTestId('approval-popup-close'))
    expect(screen.getByTestId('approval-popup-close').getAttribute('aria-label')).toBe(t('pcLink.popupClose'))
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  it('not engaged, Enter, Space and Esc do nothing — after the hold too, and the focus stays on the box', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    await pastHold()
    expect(document.activeElement).toBe(box())
    for (const key of ['Enter', ' ', 'Escape']) {
      expect(fireEvent.keyDown(box(), { key })).toBe(false)
      expect(fireEvent.keyUp(box(), { key })).toBe(false)
    }
    // Even on a button the focus reached without engaging, Space (a button acts at key-up) is stopped.
    const deny = inPopup().getByTestId('peers-deny')
    deny.focus()
    expect(fireEvent.keyUp(deny, { key: ' ' })).toBe(false)
    await act(async () => {})
    expect(answerCalls()).toEqual([])
  })

  it('Tab engages once the hold is over: the plain no first, then the rest in order, wrapping; Esc then denies', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    // A Tab during the hold (typed for main) engages nothing and moves nothing.
    expect(fireEvent.keyDown(box(), { key: 'Tab' })).toBe(false)
    expect(document.activeElement).toBe(box())
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
    await pastHold()
    const deny = inPopup().getByTestId('peers-deny')
    const stop = inPopup().getByTestId('peers-deny-stop')
    const close = screen.getByTestId('approval-popup-close')
    const allow = inPopup().getByTestId('peers-approve')
    fireEvent.keyDown(box(), { key: 'Tab' })
    expect(document.activeElement).toBe(deny)
    const order = [deny]
    for (let i = 0; i < 4; i++) {
      fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Tab' })
      order.push(document.activeElement as HTMLButtonElement)
    }
    expect(order).toEqual([deny, stop, close, allow, deny])
    fireEvent.keyDown(deny, { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(allow)
    // Engaged: Enter and Space are not stopped (the focused button takes them), Esc denies.
    expect(fireEvent.keyDown(allow, { key: 'Enter' })).toBe(true)
    expect(fireEvent.keyUp(allow, { key: ' ' })).toBe(true)
    fireEvent.keyDown(allow, { key: 'Escape' })
    await act(async () => {})
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  it('a pointer press inside the dialog engages it', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
    fireEvent.mouseDown(inPopup().getByText('Approving adds it.'))
    expect(box().hasAttribute('data-engaged')).toBe(true)
    fireEvent.keyDown(box(), { key: 'Escape' })
    await act(async () => {})
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  it('every attention event re-arms it: the box takes the focus, keys stop again, ✕ and the plain no are held again', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    fireEvent.keyDown(box(), { key: 'Tab' })
    const deny = inPopup().getByTestId('peers-deny')
    expect(document.activeElement).toBe(deny)
    for (const event of ['focus', 'visibilitychange'] as const) {
      act(() => {
        ;(event === 'focus' ? window : document).dispatchEvent(new Event(event))
      })
      expect(document.activeElement).toBe(box())
      expect(box().hasAttribute('data-engaged')).toBe(false)
      expect([isOff(inPopup().getByTestId('peers-approve')), isOff(deny), isOff(screen.getByTestId('approval-popup-close'))]).toEqual([
        true,
        true,
        true,
      ])
      expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
      await pastHold()
      expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
      fireEvent.keyDown(box(), { key: 'Tab' })
      expect(document.activeElement).toBe(deny)
    }
    await act(async () => {})
    expect(answerCalls()).toEqual([])
  })

  it('a layout move holds the yes-buttons again but not ✕ or the plain no', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    act(() => {
      window.dispatchEvent(new Event('resize'))
    })
    expect(isOff(inPopup().getByTestId('peers-approve'))).toBe(true)
    expect(isOff(inPopup().getByTestId('peers-deny'))).toBe(false)
    expect(isOff(screen.getByTestId('approval-popup-close'))).toBe(false)
    await click(inPopup().getByTestId('peers-deny'))
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  it('the question\'s heading describes the dialog', () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true, heading: 'Allow it?' })])
    const described = document.getElementById(box().getAttribute('aria-describedby') as string)
    expect(described?.textContent).toBe('Allow it?')
  })

  it('a press on the backdrop answers nothing and keeps the focus inside', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const overlay = screen.getByTestId('approval-popup-overlay')
    expect(fireEvent.mouseDown(overlay, { button: 0 })).toBe(false)
    fireEvent.click(overlay)
    await act(async () => {})
    expect(answerCalls()).toEqual([])
    expect(popup()).not.toBeNull()
  })

  it('a question answered here stays up until its reply when a push takes its row first; a success then closes it', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    let reply: (value: unknown) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.deny' ? new Promise(resolve => (reply = resolve)) : Promise.resolve(name === 'peer.list' ? state([]) : {}),
    )
    await click(inPopup().getByTestId('peers-deny'))
    push([])
    expect(popup()).not.toBeNull()
    await act(async () => reply({}))
    expect(popup()).toBeNull()
  })

  it('a refusal that comes after a push took the row away still shows — the answers off, ✕ closes it and sends nothing', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    let refuse: (e: Error) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.deny' ? new Promise((_, reject) => (refuse = reject)) : Promise.resolve(name === 'peer.list' ? state([]) : {}),
    )
    await click(inPopup().getByTestId('peers-deny'))
    push([])
    await act(async () => refuse(new Error('INTERNAL: could not save the decision')))
    expect(inPopup().getByRole('status').textContent).toContain('could not save the decision')
    expect(isOff(inPopup().getByTestId('peers-approve'))).toBe(true)
    const close = inPopup().getByTestId('approval-popup-close')
    expect(close.getAttribute('aria-label')).toBe(t('pcLink.close'))
    const sentBefore = answerCalls().length
    await click(close)
    expect(popup()).toBeNull()
    expect(answerCalls()).toHaveLength(sentBefore)
  })

  it('a question pushed again after its answer failed on a dropped connection is a new dialog — held, not engaged, focus on the box', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    let refuse: (e: Error) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.deny' ? new Promise((_, reject) => (refuse = reject)) : Promise.resolve(name === 'peer.list' ? state([]) : {}),
    )
    const deny = inPopup().getByTestId('peers-deny')
    fireEvent.mouseDown(deny)
    await click(deny)
    expect(box().hasAttribute('data-engaged')).toBe(true)
    act(() => usePeerStore.getState().dropRequests())
    await act(async () => refuse(new Error('connection lost')))
    push([request('add', { popup: true })])
    expect(box().hasAttribute('data-engaged')).toBe(false)
    expect(document.activeElement).toBe(box())
    expect(isOff(inPopup().getByTestId('peers-approve'))).toBe(true)
    const sentBefore = answerCalls().length
    expect(fireEvent.keyDown(box(), { key: 'Enter' })).toBe(false)
    expect(answerCalls()).toHaveLength(sentBefore)
  })

  it('a refused answer whose row is listed again without the flag leaves no dialog behind when that row goes later', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    let refuse: (e: Error) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.deny' ? new Promise((_, reject) => (refuse = reject)) : Promise.resolve(name === 'peer.list' ? state([]) : {}),
    )
    await click(inPopup().getByTestId('peers-deny'))
    push([])
    await act(async () => refuse(new Error('INTERNAL: could not save the decision')))
    expect(popup()).not.toBeNull()
    push([request('add')])
    expect(popup()).toBeNull()
    push([])
    expect(popup()).toBeNull()
  })

  it('a failed answer says why and keeps the question', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.deny') throw new Error('NOT_FOUND')
      return {}
    })
    await click(inPopup().getByTestId('peers-deny'))
    expect(inPopup().getByRole('status').textContent).toContain('NOT_FOUND')
    expect(popup()).not.toBeNull()
  })
})

describe('buttons per kind (the tab\'s, in their dialog form)', () => {
  it.each<[string, PeerStateRequest, string[], string]>([
    ['an agent request', request('add', { popup: true }), [t('peers.approve'), t('peers.deny'), t('peers.denyAndStop')], t('peers.deny')],
    ['the trusted-list question', system('acceptList', { popup: true }), [t('peers.acceptList'), t('peers.notNow'), t('peers.notThisRun')], t('peers.notNow')],
    ['the adopt question', system('adopt', { popup: true }), [t('peers.adopt'), t('peers.notThisRun'), t('peers.startFresh')], t('peers.notThisRun')],
    ['an incoming card', system('incoming', { popup: true }), [t('pcLink.add'), t('pcLink.ignore')], t('pcLink.ignore')],
  ])('%s', async (_name, r, labels, plainNo) => {
    render(<ApprovalPopup />)
    push([r])
    expect(answers()).toEqual(labels)
    // Every answer is held when the question appears; after the hold all are open and the first Tab lands on the plain no.
    const buttons = Array.from(screen.getByTestId('approval-popup').querySelectorAll<HTMLButtonElement>('[data-request] button'))
    expect(buttons.map(b => isOff(b))).toEqual(labels.map(() => true))
    await pastHold()
    expect(buttons.map(b => isOff(b))).toEqual(labels.map(() => false))
    fireEvent.keyDown(box(), { key: 'Tab' })
    expect((document.activeElement as HTMLElement).textContent).toBe(plainNo)
  })

  it('the trusted-list question: "Not this run" (its third answer) waits out the hold too', async () => {
    render(<ApprovalPopup />)
    push([system('acceptList', { popup: true })])
    await click(inPopup().getByText(t('peers.notThisRun')))
    expect(answerCalls()).toEqual([])
    await pastHold()
    await click(inPopup().getByText(t('peers.notThisRun')))
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1', stop_asking: true }]])
  })

  it('Start fresh is behind its confirm — a second click no sooner than the hold', async () => {
    render(<ApprovalPopup />)
    push([system('adopt', { popup: true })])
    await pastHold()
    await click(inPopup().getByTestId('peers-start-fresh'))
    expect(answerCalls()).toEqual([])
    expect(inPopup().getByTestId('peers-start-fresh').textContent).toBe(t('peers.confirmAgain'))
    await click(inPopup().getByTestId('peers-start-fresh'))
    expect(answerCalls()).toEqual([])
    await pastHold()
    await click(inPopup().getByTestId('peers-start-fresh'))
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r1', start_fresh: true }]])
  })
})

describe('the window', () => {
  it('is topmost on the modal stack — over the new-ID-key confirm open before it, which gets its turn back after', async () => {
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? state([]) : {}))
    render(
      <>
        <PcConnectionTab viewId={null} slotId="s1" />
        <ApprovalPopup />
      </>,
    )
    await act(async () => {})
    await click(screen.getByTestId('pc-new-key'))
    const confirm = screen.getByTestId('pc-new-key-overlay')
    expect(confirm.hasAttribute('inert')).toBe(false)

    push([request('add', { popup: true })])
    const overlay = screen.getByTestId('approval-popup-overlay')
    expect(overlay.parentElement).toBe(document.body)
    expect(overlay.hasAttribute('inert')).toBe(false)
    expect(confirm.hasAttribute('inert')).toBe(true)

    push([])
    expect(screen.queryByTestId('approval-popup-overlay')).toBeNull()
    expect(confirm.hasAttribute('inert')).toBe(false)
  })

  it('on top again when a modal above it closes — the box takes the focus and the hold starts over', async () => {
    function Above() {
      const ref = useRef<HTMLDivElement>(null)
      useModalLayer(ref)
      return createPortal(<div ref={ref} data-above="" />, document.body)
    }
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const above = render(<Above />)
    expect(screen.getByTestId('approval-popup-overlay').hasAttribute('inert')).toBe(true)
    await pastHold()
    above.unmount()
    expect(screen.getByTestId('approval-popup-overlay').hasAttribute('inert')).toBe(false)
    expect(document.activeElement).toBe(box())
    expect(isOff(inPopup().getByTestId('peers-approve'))).toBe(true)
    expect(isOff(inPopup().getByTestId('peers-deny'))).toBe(true)
    await pastHold()
    expect(document.activeElement).toBe(box())
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
  })

  it('gives the focus back to what had it when the last question goes — not to something gone', async () => {
    const input = document.createElement('input')
    document.body.appendChild(input)
    input.focus()
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    expect(document.activeElement).toBe(box())
    push([request('add', { request: 'r2', popup: true })])
    push([])
    expect(document.activeElement).toBe(input)

    push([request('add', { popup: true })])
    input.remove()
    push([])
    expect(document.activeElement).not.toBe(input)
  })

  it('pauses the shortcuts while it shows and releases them when it goes', () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    expect(keys.paused).toEqual([true])
    push([request('add')])
    expect(keys.paused).toEqual([true, false])
  })

  it('never raises, shows, restores or focuses the window — showing and answering alike', async () => {
    const focus = vi.spyOn(window, 'focus').mockImplementation(() => {})
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    await click(inPopup().getByTestId('peers-approve'))
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r1' }]])
    for (const fn of [win.show, win.setFocus, win.unminimize, win.maximize, win.requestUserAttention, win.setAlwaysOnTop]) {
      expect(fn).not.toHaveBeenCalled()
    }
    expect(focus).not.toHaveBeenCalled()
    expect(invoke).not.toHaveBeenCalled()
    focus.mockRestore()
  })
})
