// ApprovalPopup (ADR-0468) — main's in-app approval popup over the real peer store, the real `peers.*` commands and the real modal
// stack; only the daemon call, the shortcut pause and the window API are fakes. Measures: one question at a time (only the `popup` row)
// with "{n} more waiting", the modal's 1 s hold on every button and Esc once per question (the focus on the box, nothing the window does holds it again),
// Esc = deny, the question from the daemon's fields and the asking its answer names, one put off left out, Tab from the plain no, a backdrop press answers nothing, the buttons per kind ("Start with a new ID" behind its confirm),
// topmost over the new-ID-key confirm, shortcuts paused, focus given back, no window raise, and the answers on the waiting piece — each
// reply settling only its own answer, no answer and a refusal said also once the row has gone (T-206); a success that says something,
// a block that ends the asking, and the question the person opened from the page (ADR-0586).

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError, CommandDeadlineError, OutcomeUnknownError } from '../../../api/agentClient'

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
import { Modal } from '../../../components/ui/Modal'
import { MODAL_LIVE, useModalLayer } from '../../../components/ui/modalStack'
import { setLanguage, t } from '../../../i18n'
import { en } from '../../../i18n/en'
import { ko } from '../../../i18n/ko'
import { usePeerStore } from '../../../store/peerStore'
import { useOpenedQuestion } from './openedQuestion'
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { forgetNotices, raised } from '../../../components/ui/testing/notices'
import ApprovalPopup from './ApprovalPopup'
import PcConnectionTab from './PcConnectionTab'
import { groupId, HOLD_MS } from './peerUi'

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
    waits_for_ready: false,
    ...over,
  }
}

const system = (kind: string, over: Partial<PeerStateRequest> = {}) =>
  request(kind, { agent_id: null, agent_name: null, heading: `question ${kind}`, ...over })

function state(requests: PeerStateRequest[]): PeerState {
  return {
    state: 'ready',
    retrying: false,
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
    endpoint_reason: null,
    pcs: [],
    knocks: [],
    nearby: [],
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

const popup = () => screen.queryByTestId('approval-popup-overlay')
const box = () => within(screen.getByTestId('approval-popup-overlay')).getByRole('alertdialog')
const inPopup = () => within(box())
const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'
/** The answer buttons of the shown question, in order. */
const answerButtons = () => Array.from(box().querySelectorAll<HTMLButtonElement>('.ui-dialog-actions button'))
const answers = () => answerButtons().map(b => b.textContent)
const answerCalls = () => client.peerCommand.mock.calls.filter(([name]) => name !== 'peer.list')

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  client.peerCommand.mockImplementation(async () => ({}))
  keys.paused.length = 0
  forgetNotices()
  usePeerStore.setState({ state: null, broadcasts: 0, readFailed: false })
  useOpenedQuestion.setState({ opened: false })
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
    expect(screen.getByRole('alertdialog', { name: 'second' })).toBeTruthy()
    expect(screen.getByTestId('approval-popup-more').textContent).toBe(t('pcLink.moreWaiting', { count: '2' }))

    push([request('rename', { request: 'r2', heading: 'second', popup: true })])
    expect(screen.queryByTestId('approval-popup-more')).toBeNull()
  })

  // ADR-0549 decision 6
  it('a question put off is neither shown nor counted', () => {
    render(<ApprovalPopup />)
    const later = system('acceptList', { request: 's1', put_off: 'later' })
    push([request('add', { popup: true }), later])
    expect(screen.queryByTestId('approval-popup-more')).toBeNull()
    for (const put_off of ['later', 'run']) {
      push([{ ...later, put_off, popup: true }])
      expect(popup()).toBeNull()
    }
  })

  // ADR-0586 decision 6
  it('a request the state blocks is not counted: nobody is asked it now', () => {
    render(<ApprovalPopup />)
    push([
      system('acceptList', { request: 's1', popup: true }),
      request('add', { request: 'r1', waits_for_ready: true }),
      request('rename', { request: 'r2' }),
    ])
    expect(screen.getByTestId('approval-popup-more').textContent).toBe(t('pcLink.moreWaiting', { count: '1' }))
    push([system('acceptList', { request: 's1', popup: true }), request('add', { request: 'r1', waits_for_ready: true })])
    expect(screen.queryByTestId('approval-popup-more')).toBeNull()
  })

  it('draws the question from the daemon\'s fields: who wants to do what as the title, the change, the ID to compare; the buttons outside what scrolls', () => {
    render(<ApprovalPopup />)
    const id = 'ab12 '.repeat(16).trim()
    push([request('add', { popup: true, title_text: 'Agent “builder” wants to add a PC', changes: [{ label: 'PC name', to: '"office"' }], compare_id: id, consequence: 'c' })])
    expect(screen.getByRole('alertdialog', { name: 'Agent “builder” wants to add a PC' })).toBe(box())
    expect(inPopup().getByTestId('peers-request-compare-id').textContent).toBe(id)
    const scrolls = inPopup().getByTestId('peers-request-body').parentElement!
    expect(scrolls.style.overflowY).toBe('auto')
    expect(answerButtons().some(b => scrolls.contains(b))).toBe(false)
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
  it('Allow and Deny wait out the 1 s hold when the question appears; the focus stays on the box', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    const allow = inPopup().getByTestId('peers-approve')
    const deny = inPopup().getByTestId('peers-deny')
    expect(document.activeElement).toBe(box())
    expect([isOff(allow), isOff(deny)]).toEqual([true, true])
    for (const b of [allow, deny]) await click(b)
    expect(answerCalls()).toEqual([])

    await pastHold()
    expect([isOff(allow), isOff(deny)]).toEqual([false, false])
    expect(document.activeElement).toBe(box())
    await click(deny)
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  // ui-rules R24: the popup refuses every press of its first second, so nothing in it may look pressable then.
  it('Details looks off with the answers, keeps shut at a press, and opens after the hold', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true, title_text: 'question', details: [{ label: 'Request', value: 'r1' }] })])
    const details = () => inPopup().getByRole('button', { name: t('pcLink.details') }) as HTMLButtonElement
    expect([...box().querySelectorAll('button')].map(isOff)).toEqual([true, true, true])
    // Not `disabled`: that would drop a focus on it.
    expect([details().disabled, details().className.includes('hover:text-foreground')]).toEqual([false, false])
    await click(details())
    expect(details().getAttribute('aria-expanded')).toBe('false')
    await pastHold()
    expect([...box().querySelectorAll('button')].map(isOff)).toEqual([false, false, false])
    await click(details())
    expect(inPopup().getByTestId('peers-request-details')).toBeTruthy()
  })

  // ADR-0549: the answer names the asking on screen.
  it('an answer to a question that changed meanwhile is refused: the same dialog shows the new one, held for its first second, and the next answer names it', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true, title_text: 'old question', presentation: 1 })])
    await pastHold()
    const changed = state([request('add', { popup: true, title_text: 'new question', presentation: 2 })])
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.approve') throw new BusCommandError({ code: 'CONFLICT', message: 'another asking', args: { reason: 'question_changed' } })
      return name === 'peer.list' ? changed : {}
    })
    await click(inPopup().getByTestId('peers-approve'))
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r1', presentation: 1 }]])
    // The read after the refusal brought it.
    expect(screen.getByRole('alertdialog', { name: 'new question' })).toBe(box())
    expect(inPopup().getByRole('status').textContent).toBe(en.pcLink.questionChanged)
    expect(isOff(inPopup().getByTestId('peers-deny'))).toBe(true)
    await pastHold()
    await click(inPopup().getByTestId('peers-deny'))
    expect(answerCalls()[1]).toEqual(['peer.deny', { request: 'r1', presentation: 2 }])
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

  it('Esc does nothing for 1 s after the question appears and denies after it; the focus stays on the box', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
    await act(async () => {
      vi.advanceTimersByTime(999)
    })
    fireEvent.keyDown(box(), { key: 'Escape' })
    await act(async () => {})
    expect(answerCalls()).toEqual([])
    await act(async () => {
      vi.advanceTimersByTime(1)
    })
    expect(document.activeElement).toBe(box())
    fireEvent.keyDown(box(), { key: 'Escape' })
    await act(async () => {})
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  it('a click at exactly 1000 ms acts, even before the render that lifts the look', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    const allow = inPopup().getByTestId('peers-approve')
    act(() => {
      vi.advanceTimersByTime(1000)
      // The release render has not run yet: Allow still looks held.
      expect(isOff(allow)).toBe(true)
      fireEvent.click(allow)
    })
    await act(async () => {})
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r1' }]])
  })

  it('the first Tab from the box lands on the plain no, a Shift+Tab on the button before it; the modal wraps at the ends', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    const deny = inPopup().getByTestId('peers-deny')
    const allow = inPopup().getByTestId('peers-approve')
    expect(fireEvent.keyDown(box(), { key: 'Tab' })).toBe(false)
    expect(document.activeElement).toBe(deny)
    box().focus()
    fireEvent.keyDown(box(), { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(allow)
    // From a button the modal's trap goes by page order.
    fireEvent.keyDown(allow, { key: 'Tab' })
    expect(document.activeElement).toBe(deny)
    fireEvent.keyDown(deny, { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(allow)
  })

  // ADR-0547: the click that brings Engram to the front acts.
  it.each([
    ['the window gets the focus', () => window.dispatchEvent(new Event('focus'))],
    ['the page becomes visible', () => document.dispatchEvent(new Event('visibilitychange'))],
    ['the window is resized', () => window.dispatchEvent(new Event('resize'))],
  ])('%s after its first second: nothing is held, the focus stays where the person put it, and Allow acts at once', async (_name, happen) => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    fireEvent.keyDown(box(), { key: 'Tab' })
    act(() => void happen())
    expect(document.activeElement).toBe(inPopup().getByTestId('peers-deny'))
    await click(inPopup().getByTestId('peers-approve'))
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r1' }]])
  })

  it('a push that changes the rows around the question does not hold it again', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    push([request('add', { popup: true }), request('rename', { request: 'r2' })])
    await click(inPopup().getByTestId('peers-approve'))
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r1' }]])
  })

  it('the question describes the dialog its heading names', () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true, heading: 'Allow it?' })])
    expect(screen.getByRole('alertdialog', { name: 'Allow it?' })).toBe(box())
    const described = document.getElementById(box().getAttribute('aria-describedby') as string)
    expect(described?.textContent).toContain('Approving adds it.')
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

  it('a refusal that comes after a push took the row away still shows — [Close] in place of the answers closes it and sends nothing', async () => {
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
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect(answers()).toEqual([t('pcLink.close')])
    const close = inPopup().getByTestId('approval-popup-close')
    const sentBefore = answerCalls().length
    await click(close)
    expect(popup()).toBeNull()
    expect(answerCalls()).toHaveLength(sentBefore)
  })

  it('a question pushed again after its answer failed on a dropped connection is a new dialog — held again, focus on the box', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    let refuse: (e: Error) => void = () => {}
    client.peerCommand.mockImplementation((name: string) =>
      name === 'peer.deny' ? new Promise((_, reject) => (refuse = reject)) : Promise.resolve(name === 'peer.list' ? state([]) : {}),
    )
    const deny = inPopup().getByTestId('peers-deny')
    deny.focus()
    await click(deny)
    act(() => usePeerStore.getState().dropRequests())
    await act(async () => refuse(new Error('connection lost')))
    push([request('add', { popup: true })])
    expect(document.activeElement).toBe(box())
    expect(isOff(inPopup().getByTestId('peers-approve'))).toBe(true)
    const sentBefore = answerCalls().length
    await click(inPopup().getByTestId('peers-deny'))
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
    await act(async () => {})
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

  // ADR-0549 decision 6
  it('a question put off in another window after an answer here was refused: only the outcome and [Close] stay', async () => {
    render(<ApprovalPopup />)
    const question = (over: Partial<PeerStateRequest>) => system('acceptList', { presentation: 1, ...over })
    push([question({ popup: true })])
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.approve') throw new BusCommandError({ code: 'INTERNAL', message: 'not saved' })
      return name === 'peer.list' ? state([question({ popup: true })]) : {}
    })
    await click(inPopup().getByTestId('peers-accept'))
    expect(answers()).toEqual([t('peers.notNow'), t('peers.acceptList')])
    push([question({ put_off: 'later', presentation: 2 })])
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect(answers()).toEqual([t('pcLink.close')])
    fireEvent.keyDown(box(), { key: 'Escape' })
    await act(async () => {})
    expect(popup()).toBeNull()
    expect(answerCalls()).toHaveLength(1)
  })

  it('a question put off in another window while it is only shown goes', async () => {
    render(<ApprovalPopup />)
    push([system('acceptList', { popup: true, presentation: 1 })])
    push([system('acceptList', { put_off: 'later', presentation: 2 })])
    expect(popup()).toBeNull()
  })

  it('a failed answer is said there and keeps the question', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.deny') throw new Error('NOT_FOUND')
      return {}
    })
    await click(inPopup().getByTestId('peers-deny'))
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect(raised()).toEqual([])
    expect(popup()).not.toBeNull()
  })
})

// What a refused answer says — by the daemon's reason, worded at render.
describe('a refused answer', () => {
  async function refusedWith(error: unknown) {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.approve') throw error
      return name === 'peer.list' ? usePeerStore.getState().state : {}
    })
    await click(inPopup().getByTestId('peers-approve'))
    return inPopup().getByRole('status')
  }
  const appliedFailed = (code: string) =>
    new BusCommandError({ code, message: 'the request was approved and is used up, but applying it failed: x', args: { reason: 'applied_failed' } })

  it.each(['NOT_FOUND', 'INTERNAL', 'CONFLICT'])(
    'an approval used up whose apply failed (%s) says it was recorded and not applied — no other line, no action',
    async code => {
      const status = await refusedWith(appliedFailed(code))
      expect(status.textContent).toBe(t('pcLink.refusedAppliedFailed'))
    },
  )

  it.each([
    ['asked', 'pcLink.reaskedAsked'],
    ['pending', 'pcLink.reaskedPending'],
    ['not_asked', 'pcLink.reaskedNotAsked'],
  ] as const)('a re-asked request (%s) says nothing was changed and why, in the page\'s words alone (ADR-0600)', async (reask, key) => {
    const status = await refusedWith(new BusCommandError({ code: 'CONFLICT', message: 'asked again', args: { reason: 'reasked', reask, request: 'r9' } }))
    expect(status.textContent).toBe(t(key))
  })

  it('a language switch re-words the kept refusal', async () => {
    const status = await refusedWith(new BusCommandError({ code: 'INTERNAL', message: 'could not save the decision' }))
    expect(status.textContent).toBe(en.ui.commandFailed)
    try {
      act(() => {
        setLanguage('ko')
      })
      expect(inPopup().getByRole('status').textContent).toBe(ko.ui.commandFailed)
    } finally {
      act(() => {
        setLanguage('en')
      })
    }
  })
})

describe('waiting for the daemon (T-206 — each answer by its token)', () => {
  /** Each `name` call waits until the returned function settles the latest one; `peer.list` answers the requests now pushed. */
  function holdCommand(name: string) {
    let settle: (r: { ok: unknown } | { error: unknown }) => void = () => {}
    client.peerCommand.mockImplementation((n: string) =>
      n === name
        ? new Promise((resolve, reject) => (settle = r => ('ok' in r ? resolve(r.ok) : reject(r.error))))
        : Promise.resolve(n === 'peer.list' ? usePeerStore.getState().state : {}),
    )
    return (r: { ok: unknown } | { error: unknown }) =>
      act(async () => {
        settle(r)
      })
  }
  /** A push that keeps the reads after it answering the same state — and the held command still held. */
  function pushOnly(requests: PeerStateRequest[]) {
    act(() => usePeerStore.getState().receive(state(requests)))
  }
  const noAnswer = () => new CommandDeadlineError('peer.deny', 10_000)
  const notFound = () => new BusCommandError({ code: 'NOT_FOUND', message: 'no request r1 is waiting' })

  it('the answers are off at once while an answer waits; only the pressed one says Denying… after 1 s', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    holdCommand('peer.deny')
    await click(inPopup().getByTestId('peers-deny'))
    for (const id of ['peers-approve', 'peers-deny']) expect(isOff(inPopup().getByTestId(id))).toBe(true)
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
    expect(answerCalls()).toHaveLength(1)
    await act(async () => {
      vi.advanceTimersByTime(SHOW_AFTER_MS)
    })
    expect(inPopup().getByTestId('peers-deny').textContent).toBe(t('pcLink.denying'))
    expect(inPopup().getByTestId('peers-approve').textContent).toBe(t('peers.approve'))
  })

  it('no answer: the line stays and the answers come back on while the request is listed; once its row goes the line stays with [Close]', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const reply = holdCommand('peer.deny')
    await click(inPopup().getByTestId('peers-deny'))
    await reply({ error: noAnswer() })
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    for (const id of ['peers-approve', 'peers-deny']) expect(isOff(inPopup().getByTestId(id))).toBe(false)
    pushOnly([])
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    expect(answers()).toEqual([t('pcLink.close')])
    await click(inPopup().getByTestId('approval-popup-close'))
    expect(popup()).toBeNull()
    expect(answerCalls()).toHaveLength(1)
  })

  // The daemon lists a request no more while it applies its yes, so the row is always gone by then.
  it.each<[string, PeerStateRequest, string]>([
    ['[Allow]', request('add', { popup: true }), 'peers-approve'],
    ['[Accept]', system('acceptList', { popup: true }), 'peers-accept'],
    ['"Keep using the old ID"', system('adopt', { popup: true }), 'peers-adopt'],
    ['"Start with a new ID"', system('adopt', { popup: true }), 'peers-start-fresh'],
  ])('%s without an answer in time: said with [Close], and what is asked next waits for it', async (_name, r, button) => {
    render(<ApprovalPopup />)
    push([r])
    await pastHold()
    const reply = holdCommand('peer.approve')
    await click(inPopup().getByTestId(button))
    if (button === 'peers-start-fresh') {
      await pastHold()
      await click(inPopup().getByTestId(button))
    }
    pushOnly([])
    await reply({ error: noAnswer() })
    pushOnly([system('acceptList', { request: 'r2', popup: true, heading: 'the next one' })])
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1)
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    expect(answers()).toEqual([t('pcLink.close')])
    await click(inPopup().getByTestId('approval-popup-close'))
    expect(inPopup().getByRole('heading').textContent).toBe('the next one')
    expect(answerCalls()).toHaveLength(1)
  })

  it('a connection lost with an answer on its way: said with [Close]; the request listed again is a new dialog without the line', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const reply = holdCommand('peer.approve')
    await click(inPopup().getByTestId('peers-approve'))
    act(() => usePeerStore.getState().dropRequests())
    await reply({ error: new OutcomeUnknownError('connection lost') })
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    expect(answers()).toEqual([t('pcLink.close')])
    pushOnly([request('add', { popup: true })])
    expect(inPopup().queryByRole('status')).toBeNull()
    expect(answers()).toEqual([t('peers.deny'), t('peers.approve')])
  })

  it('no answer to the question the person opened, and its failed yes is asked anew: the line about the first stays until [Close]', async () => {
    render(<ApprovalPopup openedOnly />)
    push([system('acceptList', { put_off: 'run' })])
    act(() => useOpenedQuestion.getState().open())
    const reply = holdCommand('peer.approve')
    await click(inPopup().getByTestId('peers-accept'))
    pushOnly([])
    await reply({ error: noAnswer() })
    pushOnly([system('acceptList', { request: 'r2', put_off: 'run', heading: 'asked anew' })])
    expect(inPopup().getByRole('heading').textContent).toBe('question acceptList')
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    await click(inPopup().getByTestId('approval-popup-close'))
    expect(popup()).toBeNull()
  })

  it.each<[string, { ok: unknown } | { error: unknown }, string[]]>([
    ['a success', { ok: {} }, []],
    ['a refusal for the block', { error: new BusCommandError({ code: 'CONFLICT', message: 'no', args: { reason: 'blocked', state: 'list_changed_outside' } }) }, [en.ui.commandFailed]],
    ['no answer', { error: new CommandDeadlineError('peer.deny', 10_000) }, [en.ui.commandNoAnswer]],
  ])('a dialog closed over its answer and opened again: the late reply (%s) changes nothing in it, a failure is in the popup', async (_name, late, words) => {
    render(<ApprovalPopup />)
    push([system('acceptList', { put_off: null })])
    act(() => useOpenedQuestion.getState().open())
    const reply = holdCommand('peer.deny')
    await click(inPopup().getByTestId('peers-later'))
    await click(inPopup().getByTestId('peers-question-close'))
    expect(popup()).toBeNull()
    act(() => useOpenedQuestion.getState().open())
    await reply(late)
    expect(popup()).not.toBeNull()
    expect(inPopup().queryByRole('status')).toBeNull()
    expect(raised()).toEqual(words)
  })

  it('an opened question that started over is not closed by the reply to the answer before', async () => {
    render(<ApprovalPopup />)
    push([system('acceptList')])
    act(() => useOpenedQuestion.getState().open())
    const reply = holdCommand('peer.deny')
    await click(inPopup().getByTestId('peers-later'))
    pushOnly([])
    pushOnly([system('acceptList')])
    await reply({ ok: {} })
    expect(popup()).not.toBeNull()
  })

  it('after no answer Esc still denies; a repeat to a question already answered says that the request is no longer waiting, also once the row goes', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const first = holdCommand('peer.deny')
    await click(inPopup().getByTestId('peers-deny'))
    await first({ error: noAnswer() })
    const repeat = holdCommand('peer.deny')
    fireEvent.keyDown(box(), { key: 'Escape' })
    await act(async () => {})
    expect(answerCalls()).toEqual([
      ['peer.deny', { request: 'r1' }],
      ['peer.deny', { request: 'r1' }],
    ])
    await repeat({ error: notFound() })
    expect(inPopup().getByRole('status').textContent).toBe(t('pcLink.noLongerWaiting'))
    pushOnly([])
    expect(inPopup().getByRole('status').textContent).toBe(t('pcLink.noLongerWaiting'))
    await click(inPopup().getByTestId('approval-popup-close'))
    expect(popup()).toBeNull()
    expect(answerCalls()).toHaveLength(2)
  })

  it('an answer to a request that is gone, whose row this window still shows: it says so, and the row goes by the state read again', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.list') return state([])
      throw notFound()
    })
    await click(inPopup().getByTestId('peers-approve'))
    expect(inPopup().getByRole('status').textContent).toBe(en.pcLink.noLongerWaiting)
    expect(answers()).toEqual([en.pcLink.close])
    expect(raised()).toEqual([])
    vi.restoreAllMocks()
  })

  it('a refusal that comes before the push removing the row survives that push — [Close] then closes it', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const reply = holdCommand('peer.deny')
    await click(inPopup().getByTestId('peers-deny'))
    await reply({ error: new Error('INTERNAL: could not save the decision') })
    // Still listed: the refusal with the answers on again.
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect(isOff(inPopup().getByTestId('peers-deny'))).toBe(false)
    pushOnly([])
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect(inPopup().queryByTestId('peers-approve')).toBeNull()
    await click(inPopup().getByTestId('approval-popup-close'))
    expect(popup()).toBeNull()
  })

  it('the reply to an answer from before the dialog started over settles nothing — the newer answer keeps its question up', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const old = holdCommand('peer.deny')
    await click(inPopup().getByTestId('peers-deny'))
    // The row goes and is pushed again (a dropped connection): a new dialog, answered again.
    act(() => usePeerStore.getState().dropRequests())
    pushOnly([request('add', { popup: true })])
    await pastHold()
    let resolveNew: (v: unknown) => void = () => {}
    client.peerCommand.mockImplementation((n: string) =>
      n === 'peer.approve' ? new Promise(resolve => (resolveNew = resolve)) : Promise.resolve(n === 'peer.list' ? usePeerStore.getState().state : {}),
    )
    await click(inPopup().getByTestId('peers-approve'))
    await old({ ok: {} })
    pushOnly([])
    expect(popup()).not.toBeNull()
    await act(async () => resolveNew({}))
    expect(popup()).toBeNull()
  })
})

describe('buttons per kind', () => {
  it.each<[string, PeerStateRequest, string[], string]>([
    ['an agent request', request('add', { popup: true }), [t('peers.deny'), t('peers.approve')], t('peers.deny')],
    ['the trusted-list question', system('acceptList', { popup: true }), [t('peers.notNow'), t('peers.acceptList')], t('peers.notNow')],
    ['the adopt question', system('adopt', { popup: true }), [t('peers.startFresh'), t('peers.cancel'), t('peers.adopt')], t('peers.cancel')],
  ])('%s', async (_name, r, labels, plainNo) => {
    render(<ApprovalPopup />)
    push([r])
    expect(answers()).toEqual(labels)
    // Every answer is held when the question appears; after the hold all are open and the first Tab lands on the plain no.
    const buttons = answerButtons()
    expect(buttons.map(b => isOff(b))).toEqual(labels.map(() => true))
    await pastHold()
    expect(buttons.map(b => isOff(b))).toEqual(labels.map(() => false))
    fireEvent.keyDown(box(), { key: 'Tab' })
    expect((document.activeElement as HTMLElement).textContent).toBe(plainNo)
  })

  it('the adopt question offers no yes the daemon would refuse — its other answers stand', () => {
    render(<ApprovalPopup />)
    push([system('adopt', { popup: true, takes_yes: false })])
    expect(answers()).toEqual([t('peers.cancel'), t('peers.startFresh')])
  })

  it('none of them is filled or takes the accent — nothing invites an unread press (ADR-0549 decision 3)', () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    expect(answerButtons().map(b => b.dataset.kind)).toEqual(['ordinary', 'ordinary'])
  })

  // ui-rules R34: starting fresh leaves the saved identity where it is.
  it('"Start with a new ID" is not red, armed or not', async () => {
    render(<ApprovalPopup />)
    push([system('adopt', { popup: true })])
    const isRed = () => inPopup().getByTestId('peers-start-fresh').hasAttribute('data-danger')
    expect(isRed()).toBe(false)
    await pastHold()
    await click(inPopup().getByTestId('peers-start-fresh'))
    expect(inPopup().getByTestId('peers-start-fresh').textContent).toBe(t('peers.confirmAgain'))
    expect(isRed()).toBe(false)
  })

  it('"Start with a new ID" is behind its confirm — a second click no sooner than the hold', async () => {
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

/** Every command but `peer.list` settles as `result` says; `peer.list` answers `requests`. */
function answersWith(requests: PeerStateRequest[], result: () => Promise<unknown>) {
  client.peerCommand.mockImplementation((name: string) => (name === 'peer.list' ? Promise.resolve(state(requests)) : result()))
}
const NEW_ID = 'ab'.repeat(32)
const refusedAs = (args: Record<string, unknown>) => () => Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'the daemon says no', args }))

describe('a success that says something (ADR-0586)', () => {
  it.each([
    ['settings that had moved', { moved: ['relay'] }, en.peers.networkMoved.replace('{fields}', en.pcLink.methodRelay)],
    ['a new ID', { id: NEW_ID, id_change: 'new_key' }, en.peers.regenerated.replace('{id}', groupId(NEW_ID))],
  ])('%s: it stays with [Close], also when the row has gone, and the next question waits for it', async (_name, answered, line) => {
    render(<ApprovalPopup />)
    push([request('setNetwork', { popup: true })])
    await pastHold()
    answersWith([], () => Promise.resolve(answered))
    await click(inPopup().getByTestId('peers-approve'))
    act(() => usePeerStore.getState().receive(state([request('add', { request: 'r2', popup: true, heading: 'the next one' })])))
    expect(inPopup().getByRole('status').textContent).toBe(line)
    expect(answers()).toEqual([t('pcLink.close')])
    // The answers went with the focus maybe: it is in the dialog, on no button.
    expect(document.activeElement).toBe(box())
    await click(inPopup().getByTestId('approval-popup-close'))
    expect(inPopup().getByRole('heading').textContent).toBe('the next one')
  })

  it('any other success closes it', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    answersWith([], () => Promise.resolve({ moved: [] }))
    await click(inPopup().getByTestId('peers-approve'))
    push([])
    expect(popup()).toBeNull()
  })
})

describe('a block ends the asking (ADR-0586 decision 6)', () => {
  it('an approve refused for the block closes the popup before the push takes the flag back; the request comes up again after it', async () => {
    render(<ApprovalPopup />)
    const flagged = request('add', { popup: true, presentation: 1 })
    push([flagged])
    await pastHold()
    answersWith([flagged], refusedAs({ reason: 'blocked', state: 'list_changed_outside' }))
    await click(inPopup().getByTestId('peers-approve'))
    expect(popup()).toBeNull()
    push([request('add', { waits_for_ready: true, presentation: 1 })])
    expect(popup()).toBeNull()
    push([flagged])
    expect(popup()).not.toBeNull()
  })

  it('a request withdrawn goes, also one whose answer was refused before', async () => {
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    answersWith([request('add', { popup: true })], () => Promise.reject(new BusCommandError({ code: 'INTERNAL', message: 'disk full' })))
    await click(inPopup().getByTestId('peers-approve'))
    expect(inPopup().getByRole('status').textContent).toBe(t('ui.commandFailed'))
    push([request('add', { waits_for_ready: true })])
    expect(popup()).toBeNull()
  })
})

describe('the question the person opened (ADR-0586 decision 2)', () => {
  const open = () => act(() => useOpenedQuestion.getState().open())

  it('answers at once, with the focus on [Cancel], which answers nothing — as Esc does', async () => {
    render(<ApprovalPopup />)
    push([system('acceptList', { put_off: 'later' })])
    expect(popup()).toBeNull()
    open()
    expect(answerButtons().map(isOff)).toEqual([false, false, false])
    expect((document.activeElement as HTMLElement).textContent).toBe(t('peers.cancel'))
    await click(document.activeElement as HTMLElement)
    expect(popup()).toBeNull()
    // A dialog that comes right after another one has a second of its own (ui-rules R24).
    await pastHold()
    open()
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(popup()).toBeNull()
    expect(answerCalls()).toEqual([])
    await pastHold()
    open()
    await click(inPopup().getByTestId('peers-accept'))
    expect(answerCalls()).toEqual([['peer.approve', { request: 'r1' }]])
    expect(popup()).toBeNull()
  })

  it.each([
    ['not put off', null, ['peers.notThisRun', 'peers.notNow', 'peers.cancel', 'peers.acceptList']],
    ['put off for later', 'later', ['peers.notThisRun', 'peers.cancel', 'peers.acceptList']],
    ['put off for this run', 'run', ['peers.cancel', 'peers.acceptList']],
  ] as const)('the changed list, %s: only what still puts it off further', (_name, put_off, labels) => {
    render(<ApprovalPopup />)
    push([system('acceptList', { put_off })])
    open()
    expect(answers()).toEqual(labels.map(key => t(key)))
  })

  it('"Not this run" silences it for the run and closes the dialog', async () => {
    render(<ApprovalPopup />)
    push([system('acceptList')])
    open()
    await click(inPopup().getByTestId('peers-not-this-run'))
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1', stop_asking: true }]])
    expect(popup()).toBeNull()
  })

  it('the old ID: [Cancel] is the way out, not the answer it is in the popup that came up by itself', async () => {
    render(<ApprovalPopup />)
    push([system('adopt', { put_off: 'run' })])
    open()
    expect(answers()).toEqual([t('peers.startFresh'), t('peers.cancel'), t('peers.adopt')])
    await click(inPopup().getByText(t('peers.cancel')))
    expect(answerCalls()).toEqual([])
    push([system('adopt', { popup: true })])
    await pastHold()
    await click(inPopup().getByText(t('peers.cancel')))
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  it.each([
    ['the same request asked anew', { presentation: 2 }],
    ['a request made anew', { request: 'r2', presentation: 1 }],
  ])('one that changes under it (%s) holds its first second', async (_name, now) => {
    render(<ApprovalPopup />)
    push([system('acceptList', { put_off: 'run', presentation: 1 })])
    open()
    expect(answerButtons().map(isOff)).toEqual([false, false])
    push([system('acceptList', { put_off: 'run', heading: 'another list', ...now })])
    expect(inPopup().getByRole('heading').textContent).toBe('another list')
    expect(answerButtons().map(isOff)).toEqual([true, true])
    await pastHold()
    expect(answerButtons().map(isOff)).toEqual([false, false])
  })

  it('closes when the question goes, and one asked later does not open by itself', () => {
    render(<ApprovalPopup />)
    push([system('acceptList', { put_off: 'run' })])
    open()
    push([])
    expect(popup()).toBeNull()
    push([system('acceptList', { put_off: 'run' })])
    expect(popup()).toBeNull()
  })

  it('a refused answer stays readable after the question went, with [Close]', async () => {
    render(<ApprovalPopup />)
    push([system('acceptList', { put_off: 'run' })])
    open()
    answersWith([], () => Promise.reject(new BusCommandError({ code: 'INTERNAL', message: 'not saved', args: { reason: 'applied_failed' } })))
    await click(inPopup().getByTestId('peers-accept'))
    push([system('acceptList', { request: 'r2', put_off: 'run' })])
    expect(inPopup().getByRole('status').textContent).toBe(en.pcLink.refusedAppliedFailed)
    await click(inPopup().getByTestId('approval-popup-close'))
    expect(popup()).toBeNull()
  })

  it('it goes before the question the daemon puts forward: one dialog', () => {
    render(<ApprovalPopup />)
    push([system('acceptList', { put_off: 'run' })])
    open()
    push([system('acceptList', { put_off: 'run' }), request('regenerateKey', { request: 'r2', popup: true })])
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1)
    expect(inPopup().getByRole('heading').textContent).toBe('question acceptList')
  })

  it('in a window that has only the opened one, what the daemon puts forward does not come up', () => {
    render(<ApprovalPopup openedOnly />)
    push([system('acceptList', { popup: true })])
    expect(popup()).toBeNull()
    open()
    expect(popup()).not.toBeNull()
  })
})

describe('the window', () => {
  it('is topmost on the modal stack — over the new-ID-key confirm open before it, which gets its turn back after', async () => {
    client.peerCommand.mockImplementation(async (name: string) => (name === 'peer.list' ? state([]) : {}))
    render(
      <>
        <PcConnectionTab />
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

  it('on top again when a modal above it closes — the box takes the focus, the rest of a multi-click answers nothing, and the next press acts', async () => {
    function Above() {
      const ref = useRef<HTMLDivElement>(null)
      useModalLayer(ref)
      return createPortal(
        <div ref={ref} data-above="">
          <button type="button" data-testid="above-button">
            Allow
          </button>
        </div>,
        document.body,
      )
    }
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    await pastHold()
    const above = render(<Above />)
    expect(screen.getByTestId('approval-popup-overlay').hasAttribute('inert')).toBe(true)
    screen.getByTestId('above-button').focus()
    await pastHold()
    above.unmount()
    expect(screen.getByTestId('approval-popup-overlay').hasAttribute('inert')).toBe(false)
    expect(document.activeElement).toBe(box())
    const allow = inPopup().getByTestId('peers-approve')
    expect(isOff(allow)).toBe(false)
    fireEvent.mouseDown(allow, { detail: 2 })
    fireEvent.click(allow, { detail: 2 })
    fireEvent.keyDown(box(), { key: 'Escape', repeat: true })
    await act(async () => {})
    expect(answerCalls()).toEqual([])
    fireEvent.keyUp(box(), { key: 'Escape' })
    fireEvent.keyDown(box(), { key: 'Escape' })
    await act(async () => {})
    expect(answerCalls()).toEqual([['peer.deny', { request: 'r1' }]])
  })

  it('gives the focus back to what had it when the last question goes — not to something gone', async () => {
    const input = document.createElement('input')
    document.body.appendChild(input)
    input.focus()
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    expect(document.activeElement).toBe(box())
    const opener = vi.fn()
    input.addEventListener('focus', opener)
    push([request('add', { request: 'r2', popup: true })])
    // The swap to the next question gives main no focus in between.
    expect(opener).not.toHaveBeenCalled()
    expect(document.activeElement).toBe(box())
    push([])
    expect(document.activeElement).toBe(input)

    push([request('add', { popup: true })])
    input.remove()
    push([])
    expect(document.activeElement).not.toBe(input)
  })

  // ADR-0540: a title-row button is not inert under a modal, so it could take the focus out of the modal still open.
  it('closing beneath another modal does not give the focus to a title-row button that had it', () => {
    render(<button type="button" data-testid="caption" {...MODAL_LIVE} />)
    screen.getByTestId('caption').focus()
    render(<ApprovalPopup />)
    push([request('add', { popup: true })])
    render(
      <Modal onBack="must-answer" testId="above" labelledBy="above-title">
        <p id="above-title">above</p>
      </Modal>,
    )
    const above = document.activeElement
    expect(screen.getByTestId('above').contains(above)).toBe(true)
    push([])
    expect(popup()).toBeNull()
    expect(document.activeElement).toBe(above)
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
