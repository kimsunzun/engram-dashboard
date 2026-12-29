// peerUi — the PC link's safety pieces measured on their own, apart from the screens that use them (the PC connection tab, its dialogs and the
// approval popup): the two-step button (`ConfirmButton`), the question drawn from the daemon's fields
// (`RequestBody`), the answers that name its asking, and which notice a new ID gets — by the operation the daemon's answer names
// (`id_change`), not by the button pressed or the state (`noticeOf`, `NoticeLine`); and a refusal's line by its tagged operation, code
// and reason (`peerCall`, `refusalLine` — ADR-0519).

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError } from '../../../api/agentClient'
import type { DaemonWait } from '../../../components/ui/daemonWait'
import { t } from '../../../i18n'
import { en } from '../../../i18n/en'
import {
  CONFIRM_MS,
  ConfirmButton,
  fieldNotSaved,
  HOLD_MS,
  NoticeLine,
  ProblemText,
  RequestBody,
  RequestButtons,
  groupId,
  noticeOf,
  peerCall,
  refusalLine,
  type PeerOp,
} from './peerUi'

beforeEach(() => {
  vi.useFakeTimers()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

const waitOf = (over: Partial<DaemonWait> = {}): DaemonWait => ({ run: vi.fn(), waiting: false, showing: false, tag: null, ...over })

describe('ConfirmButton', () => {
  function mountConfirm() {
    const onConfirm = vi.fn()
    render(
      <ConfirmButton onConfirm={onConfirm} warning="warning" testId="two-step">
        act
      </ConfirmButton>,
    )
    return onConfirm
  }

  // A browser clicks a button on every keydown of a held Enter unless that keydown is prevented.
  it('a held Enter arms it and never confirms: its repeats make no click, however long it is held', async () => {
    const onConfirm = mountConfirm()
    const button = screen.getByTestId('two-step')
    const enter = (repeat: boolean) => {
      if (fireEvent.keyDown(button, { key: 'Enter', repeat })) fireEvent.click(button, { detail: 0 })
    }
    enter(false)
    expect(button.textContent).toBe(t('peers.confirmAgain'))
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    enter(true)
    expect(onConfirm).not.toHaveBeenCalled()
    enter(false)
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })

  it('the first click arms it; a second click within HOLD_MS is not taken; an unhurried one acts', async () => {
    const onConfirm = mountConfirm()
    fireEvent.click(screen.getByTestId('two-step'))
    expect(screen.getByTestId('two-step').textContent).toBe(t('peers.confirmAgain'))
    expect(screen.getByRole('alert').textContent).toBe('warning')
    fireEvent.click(screen.getByTestId('two-step'))
    expect(onConfirm).not.toHaveBeenCalled()
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    fireEvent.click(screen.getByTestId('two-step'))
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })

  it('an armed button disarms after a while, and a click then only arms it again', async () => {
    const onConfirm = mountConfirm()
    fireEvent.click(screen.getByTestId('two-step'))
    await act(async () => {
      vi.advanceTimersByTime(CONFIRM_MS)
    })
    expect(screen.getByTestId('two-step').textContent).toBe('act')
    fireEvent.click(screen.getByTestId('two-step'))
    expect(onConfirm).not.toHaveBeenCalled()
    expect(screen.getByTestId('two-step').textContent).toBe(t('peers.confirmAgain'))
  })

})

const question = (over: Partial<PeerStateRequest> = {}): PeerStateRequest => ({
  request: 'r1',
  kind: 'add',
  summary: 'summary',
  agent_id: 'a1',
  agent_name: '"builder"',
  origin: null,
  asked_at_ms: 0,
  expires_in_s: 100,
  title: 'Engram — approval needed',
  heading: 'Agent “builder” wants to add a PC',
  lines: ['the finished text'],
  popup: false,
  waits_for_ready: false,
  ...over,
})

describe('RequestBody (ADR-0549)', () => {
  const ID = 'ab12cd34'.repeat(8)
  const fields = question({
    title_text: 'Agent “builder” wants to add a PC',
    changes: [
      { label: 'PC name', to: '"office"' },
      { label: 'Local network', from: 'off', to: 'on' },
    ],
    compare_id: groupId(ID),
    consequence: 'It may link to this PC.',
    notes: ['It asks after mail from PC "laptop".'],
    details: [{ label: 'Request', value: 'r1' }],
  })

  it('shows what changes, the whole ID to compare, what follows and the notes; the details only once opened', () => {
    render(<RequestBody request={fields} />)
    expect(screen.getByTestId('peers-request-changes').textContent).toBe(`PC name "office"Local network off → on${groupId(ID)}`)
    expect(screen.getByTestId('peers-request-compare-id').textContent).toBe(groupId(ID))
    expect(screen.getByText('It may link to this PC.')).toBeTruthy()
    expect(screen.getByText('It asks after mail from PC "laptop".')).toBeTruthy()
    expect(screen.queryByText('the finished text')).toBeNull()
    expect(screen.queryByTestId('peers-request-details')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: t('pcLink.details') }))
    expect(screen.getByTestId('peers-request-details').textContent).toBe('Request r1')
  })

  // jsdom measures nothing: what is checked is that the last line gives back no margin, which the popup's scroller would count as 2 px to scroll.
  it('the closed details line keeps no negative margin below it', () => {
    render(<RequestBody request={fields} />)
    const margins = screen.getByRole('button', { name: t('pcLink.details') }).className.split(' ').filter(c => /^-?m[yb]-/.test(c))
    expect(margins).toEqual(['-my-0.5', 'mb-0'])
  })

  it('a change without a label shows only its values', () => {
    render(<RequestBody request={question({ title_text: 'Agent “builder” wants to rename the PC “laptop”', changes: [{ label: '', from: '"laptop"', to: '"office"' }] })} />)
    expect(screen.getByTestId('peers-request-changes').textContent).toBe('"laptop" → "office"')
  })

  it('a daemon without the fields: its finished lines and who asks', () => {
    render(<RequestBody request={question()} />)
    expect(screen.getByTestId('peers-request-lines').textContent).toBe('the finished text')
    expect(screen.queryByTestId('peers-request-body')).toBeNull()
  })

  it.each([
    ['with a number the answer names it', { presentation: 7 }, { request: 'r1', presentation: 7 }],
    ['without one nothing is added — an older daemon refuses it', {}, { request: 'r1' }],
    ['an absent one sent as null is none', { presentation: null }, { request: 'r1' }],
  ])('%s', (_name, over, args) => {
    const answer = vi.fn()
    render(<RequestButtons request={question(over)} wait={waitOf()} answer={answer} />)
    fireEvent.click(screen.getByTestId('peers-approve'))
    fireEvent.click(screen.getByTestId('peers-deny'))
    expect(answer.mock.calls.map(([given]) => given)).toEqual([
      { command: 'peers.approve', tag: 'yes', args },
      { command: 'peers.deny', tag: 'no', args },
    ])
  })
})

describe('the notice for a new ID — by the operation the daemon names (`id_change`)', () => {
  const ID = 'abababababababababababababababababababababababababababababababab'

  it.each([
    ['the tab\'s own [Make a new ID key…] that made a new key', 'peers.regenerateKey', 'new_key', 'regenerated'],
    ['the tab\'s own [Make a new ID key…] the daemon turned into a fresh start', 'peers.regenerateKey', 'fresh', 'startedFresh'],
    ['[Start fresh] on the adopt question', 'peers.approve', 'fresh', 'startedFresh'],
    ['an approved agent new-key request done as a new key', 'peers.approve', 'new_key', 'regenerated'],
    ['an approved agent new-key request done as a fresh start', 'peers.approve', 'fresh', 'startedFresh'],
  ] as const)('%s shows its whole line with the grouped ID', (_, command, idChange, key) => {
    render(<NoticeLine notice={noticeOf(command, { id: ID, id_change: idChange })} />)
    expect(screen.getByRole('status').textContent).toBe(en.peers[key].replace('{id}', groupId(ID)))
  })

  it('an approve without an ID is a plain done', () => {
    expect(noticeOf('peers.approve', { id: null, id_change: null })).toEqual({ kind: 'done' })
  })
})

describe('a refusal line (ADR-0519)', () => {
  it.each([
    ['add', 'pcLink.refusedAdd'],
    ['redial', 'pcLink.refusedRedial'],
    ['addCancel', 'pcLink.refusedAddCancel'],
    ['rename', 'pcLink.refusedRename'],
    ['setAddress', 'pcLink.refusedSetAddress'],
    ['setAddressAfterRename', 'pcLink.refusedSetAddressAfterRename'],
    ['remove', 'pcLink.refusedRemove'],
    ['networkSwitch', 'pcLink.refusedSetting'],
    ['lanName', 'pcLink.refusedSetting'],
    ['methods', 'pcLink.refusedSetting'],
    ['answer', 'pcLink.refusedAnswer'],
    ['ignore', 'pcLink.refusedIgnore'],
    ['newKey', 'pcLink.refusedNewKey'],
  ] as const)('the head of a refused %s says which action did not happen', (op, head) => {
    expect(refusalLine({ code: 'INTERNAL', detail: 'x', tag: op })).toStrictEqual({ head, action: 'pcLink.refusalTryAgain' })
  })

  it.each([
    ['no tag', undefined],
    ['an unknown tag', 'reboot'],
    ['an inherited property name', 'toString'],
  ])('a refusal with %s has the generic head and keeps the code\'s action', (_name, tag) => {
    expect(refusalLine({ code: 'INTERNAL', detail: 'x', ...(tag === undefined ? {} : { tag }) })).toStrictEqual({
      head: 'pcLink.refusedOther',
      action: 'pcLink.refusalTryAgain',
    })
  })

  it.each(['CONFLICT', 'NOT_FOUND', 'INVALID_ARGUMENT', 'INTERNAL'])(
    'an approval used up whose apply failed (%s) replaces the head and has no action',
    code => {
      expect(refusalLine({ code, args: { reason: 'applied_failed' }, detail: 'x', tag: 'answer' })).toStrictEqual({
        head: 'pcLink.refusedAppliedFailed',
      })
    },
  )

  it.each([
    ['asked', 'pcLink.reaskedAsked'],
    ['pending', 'pcLink.reaskedPending'],
    ['not_asked', 'pcLink.reaskedNotAsked'],
  ] as const)('a re-asked request (%s) replaces the head and has no action', (reask, head) => {
    expect(refusalLine({ code: 'CONFLICT', args: { reason: 'reasked', reask, request: 'r2' }, detail: 'x', tag: 'answer' })).toStrictEqual({ head })
  })

  it('an answer to a question that changed replaces the head, has no action and shows no cause', () => {
    const refusal = { code: 'CONFLICT', args: { reason: 'question_changed' }, detail: 'another asking', tag: 'answer' }
    expect(refusalLine(refusal)).toStrictEqual({ head: 'pcLink.questionChanged' })
    render(<NoticeLine notice={{ kind: 'failed', refusal }} />)
    expect(screen.getByRole('status').textContent).toBe(en.pcLink.questionChanged)
  })

  it.each([
    [true, 'switchHeldBack'],
    [false, 'switchNotConfirmed'],
  ] as const)('the switch held back names the field; refused %s', (wrong, key) => {
    const { code, args } = fieldNotSaved('relay', wrong)
    render(<ProblemText problem={{ fields: ['enabled'], refusal: { code, args: args!, detail: 'x' } }} noAnswer="pcLink.noAnswerSwitch" />)
    expect(document.body.textContent).toBe(en.pcLink[key].replace('{field}', en.pcLink.methodRelay))
  })

  // The Name is not under Connection methods, where the other lines send the person.
  it.each([
    [true, 'switchNameHeldBack'],
    [false, 'switchNameNotConfirmed'],
  ] as const)('the switch held back by the Name names it under This PC; refused %s', (wrong, key) => {
    const { code, args } = fieldNotSaved('lan_name', wrong)
    render(<ProblemText problem={{ fields: ['enabled'], refusal: { code, args: args!, detail: 'x' } }} noAnswer="pcLink.noAnswerSwitch" />)
    expect(document.body.textContent).toBe(en.pcLink[key].replace('{field}', en.pcLink.name))
    expect(document.body.textContent).toContain(en.pcLink.thisPc)
  })

  const answer = (code: string | undefined, args?: Record<string, unknown>, tag: PeerOp = 'add') =>
    refusalLine({ ...(code === undefined ? {} : { code }), ...(args === undefined ? {} : { args }), detail: 'x', tag })
  it.each([
    ['CONFLICT, link off', 'CONFLICT', { reason: 'link_off' }, 'pcLink.refusalLinkOff'],
    ['CONFLICT, link down', 'CONFLICT', { reason: 'link_down' }, 'pcLink.refusalLinkDown'],
    ['CONFLICT, no reason', 'CONFLICT', undefined, undefined],
    ['CONFLICT, a reason this build does not know', 'CONFLICT', { reason: 'later' }, undefined],
    ['CONFLICT, a re-ask outcome this build does not know', 'CONFLICT', { reason: 'reasked', reask: 'later' }, undefined],
    ['a link reason on a code it does not go with', 'INTERNAL', { reason: 'link_off' }, 'pcLink.refusalTryAgain'],
    ['a re-ask reason on a code it does not go with', 'INTERNAL', { reason: 'reasked', reask: 'asked' }, 'pcLink.refusalTryAgain'],
    // ADR-0586 decision 4: known, with no line of their own here.
    ['CONFLICT, blocked', 'CONFLICT', { reason: 'blocked', state: 'list_corrupt' }, undefined],
    ['CONFLICT, the list not writable', 'CONFLICT', { reason: 'list_not_writable' }, undefined],
    ['CONFLICT, link busy', 'CONFLICT', { reason: 'link_busy' }, undefined],
    ['CONFLICT, a name taken', 'CONFLICT', { reason: 'name_taken', kind: 'pc' }, undefined],
    ['INVALID_ARGUMENT, a bad value', 'INVALID_ARGUMENT', { reason: 'bad_value', field: 'address' }, 'pcLink.refusalCheckValue'],
    ['INVALID_ARGUMENT, listed already', 'INVALID_ARGUMENT', { reason: 'already_listed', kind: 'phone' }, 'pcLink.refusalCheckValue'],
    ['NOT_FOUND', 'NOT_FOUND', undefined, 'pcLink.refusalNotListed'],
    ['INTERNAL', 'INTERNAL', undefined, 'pcLink.refusalTryAgain'],
    ['any other code', 'PERMISSION_DENIED', undefined, undefined],
    ['no code', undefined, undefined, undefined],
  ] as const)('%s: the operation\'s head and its action', (_name, code, args, action) => {
    expect(answer(code, args)).toStrictEqual(action === undefined ? { head: 'pcLink.refusedAdd' } : { head: 'pcLink.refusedAdd', action })
  })

  it.each([
    ['add', true],
    ['rename', true],
    ['setAddress', true],
    ['setAddressAfterRename', true],
    ['lanName', true],
    ['methods', true],
    ['redial', false],
    ['addCancel', false],
    ['remove', false],
    ['networkSwitch', false],
    ['answer', false],
    ['ignore', false],
    ['newKey', false],
  ] as const)('INVALID_ARGUMENT on %s asks to check the value only when it sends a typed value', (op, input) => {
    expect(answer('INVALID_ARGUMENT', undefined, op).action).toBe(input ? 'pcLink.refusalCheckValue' : undefined)
  })

  it('the notice shows head, action and the detail as the cause — the cause isolated outside text, no code', () => {
    render(<NoticeLine notice={{ kind: 'failed', refusal: { code: 'INTERNAL', detail: 'disk full', tag: 'remove' } }} />)
    const status = screen.getByRole('status')
    expect(status.textContent).toBe(`${en.pcLink.refusedRemove} ${en.pcLink.refusalTryAgain} disk full`)
    expect(status.querySelector('bdi[data-outside]')?.textContent).toBe('disk full')
  })

  it('a refusal with no detail shows no cause', () => {
    render(<NoticeLine notice={{ kind: 'failed', refusal: { code: 'CONFLICT', detail: '', tag: 'remove' } }} />)
    expect(screen.getByRole('status').textContent).toBe(en.pcLink.refusedRemove)
    expect(screen.getByRole('status').querySelector('bdi')).toBeNull()
  })
})

describe('peerCall (ADR-0519)', () => {
  it('passes the answer through', async () => {
    await expect(peerCall('add', () => Promise.resolve({ entry: 'e1' }))).resolves.toEqual({ entry: 'e1' })
  })

  it('rethrows the same rejection object, its class and fields kept, tagged with the operation', async () => {
    const refused = new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { reason: 'applied_failed' } })
    const caught = await peerCall('answer', () => Promise.reject(refused)).catch((e: unknown) => e)
    expect(caught).toBe(refused)
    expect(caught).toBeInstanceOf(BusCommandError)
    expect(caught).toMatchObject({ code: 'NOT_FOUND', message: 'NOT_FOUND: gone', args: { reason: 'applied_failed' }, tag: 'answer' })
  })

  it('a call that throws at once is tagged the same way', async () => {
    const caught = await peerCall('remove', () => {
      throw new Error('no such command')
    }).catch((e: unknown) => e)
    expect(caught).toMatchObject({ message: 'no such command', tag: 'remove' })
  })

  it('a rejection that is not an object becomes an Error with its text, tagged', async () => {
    const caught = await peerCall('ignore', () => Promise.reject('not connected')).catch((e: unknown) => e)
    expect(caught).toBeInstanceOf(Error)
    expect(caught).toMatchObject({ message: 'not connected', tag: 'ignore' })
  })
})
