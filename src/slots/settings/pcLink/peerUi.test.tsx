// peerUi — the PC link's safety pieces measured on their own, apart from the screens that use them (the PC connection tab, its dialogs and the
// approval popup): the two-step button (`ConfirmButton`), the question drawn from the daemon's fields
// (`RequestBody`), the answers that name its asking, and which notice a new ID gets — by the operation the daemon's answer names
// (`id_change`), not by the button pressed or the state (`noticeOf`, `NoticeLine`); and what a refusal says by its reason instead of the app's
// sentence (`reasonWords` — ADR-0607).

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError } from '../../../api/agentClient'
import type { DaemonWait } from '../../../components/ui/daemonWait'
import { setLanguage, t } from '../../../i18n'
import { en } from '../../../i18n/en'
import { ko } from '../../../i18n/ko'
import { usePeerStore } from '../../../store/peerStore'
import {
  CONFIRM_MS,
  ConfirmButton,
  fieldNotSaved,
  HOLD_MS,
  NoticeLine,
  problemWords,
  reasonWords,
  RequestBody,
  RequestButtons,
  RequestTitle,
  groupId,
  noticeOf,
  peerCall,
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

  it('without a heading (an older daemon) the kind is the title and the summary stands in the body', () => {
    render(<RequestTitle request={question({ heading: '' })} />)
    expect(screen.getByText(t('peers.kindAdd'))).toBeTruthy()
    render(<RequestBody request={question({ heading: '', summary: 'add PC office (bbbb…)', lines: [] })} />)
    expect(screen.getByText('add PC office (bbbb…)')).toBeTruthy()
    cleanup()
    render(<RequestBody request={question({ summary: 'add PC office (bbbb…)' })} />)
    expect(screen.queryByText('add PC office (bbbb…)')).toBeNull()
  })

  it('an agent without a name is said without an empty name part; a name the daemon quoted keeps its quotes', () => {
    const agent = { agent_id: '6f1c2a90-0000-4000-8000-000000000001' }
    const { container } = render(<RequestBody request={question({ ...agent, agent_name: null })} />)
    expect(container.textContent).toContain(t('peers.askedByNoName', { id: '6f1c2a90' }))
    render(<RequestBody request={question({ ...agent, agent_name: '"builder"' })} />)
    expect(screen.getByText('"builder"').matches('bdi[data-outside]')).toBe(true)
  })

  // ADR-0586: a run of PCs in one column does not say where one ends.
  it.each([
    [
      'the changed list: phones, PCs and the network settings',
      [['Phones', '2'], ['Phone', '"a"'], ['Phone ID', ID], ['Phone', '"b"'], ['Phone ID', ID], ['PC list', '2'], ['PC name', '"c"'], ['PC ID', ID], ['Direct address', 'none'], ['PC name', '"d"'], ['PC ID', ID], ['Direct address', 'none'], ['Connect with other PCs', 'on'], ['Local network', 'on']],
      ['Phone "a"', 'Phone "b"', 'PC list 2', 'PC name "c"', 'PC name "d"', 'Connect with other PCs on'],
    ],
    [
      'the old ID: phones and their switch',
      [['Machine ID', '"m"'], ['Phones', '1'], ['Phone', '"a"'], ['Phone ID', ID], ['Allow phones to connect', 'on']],
      ['Phone "a"', 'Allow phones to connect on'],
    ],
    ['an agent\'s request', [['PC name', '"c"'], ['Direct address', 'none']], []],
  ])('each PC and phone stands apart — %s', (_name, lines, apart) => {
    render(<RequestBody request={question({ title_text: 'question', changes: lines.map(([label, to]) => ({ label, to: to === ID ? groupId(ID) : to })) })} />)
    expect([...screen.getByTestId('peers-request-changes').children].filter(el => el.classList.contains('mt-2.5')).map(el => el.textContent)).toEqual(apart)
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
    ['[Start with a new ID] on the adopt question', 'peers.approve', 'fresh', 'startedFresh'],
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

describe('settings that had changed since the request', () => {
  const said = (moved: string[]) => {
    render(<NoticeLine notice={noticeOf('peers.approve', { moved })} />)
    return screen.getByRole('status').textContent
  }

  it('are named as the page names them, each name once', () => {
    const { switch: master, methodLan, methodRelay, methodDirect, port, methodLookup, name } = en.pcLink
    const names = [master, methodLan, methodRelay, methodDirect, port, methodLookup, name, en.phones.access]
    const fields = ['enabled', 'lan', 'relay_on', 'relay', 'direct', 'port', 'lookup_on', 'address_lookup', 'lan_name', 'phone_access']
    expect(said(fields)).toBe(en.peers.networkMoved.replace('{fields}', names.join(', ')))
  })

  it('one this build does not know stays as it came', () => {
    expect(said(['lan_name', 'constructor'])).toBe(en.peers.networkMoved.replace('{fields}', `${en.pcLink.name}, constructor`))
  })

  it('follow a language switch', () => {
    const notice = noticeOf('peers.approve', { moved: ['lan_name'] })
    try {
      act(() => setLanguage('ko'))
      render(<NoticeLine notice={notice} />)
      expect(screen.getByRole('status').textContent).toBe(ko.peers.networkMoved.replace('{fields}', ko.pcLink.name))
    } finally {
      act(() => setLanguage('en'))
    }
  })
})

// ADR-0607 decisions 4 · 6
describe('what a refusal says', () => {
  const inDialog = (refusal: { code?: string; args?: Record<string, unknown>; tag?: PeerOp }) => {
    render(<NoticeLine notice={{ kind: 'failed', refusal: { ...refusal, detail: 'daemon words' } }} />)
    return screen.getByRole('status').textContent
  }

  it.each<[string, string, Record<string, unknown>, PeerOp, string]>([
    ['the switch is off', 'CONFLICT', { reason: 'link_off' }, 'redial', en.pcLink.refusalLinkOff],
    ['an approval used up', 'INTERNAL', { reason: 'applied_failed' }, 'answer', en.pcLink.refusedAppliedFailed],
    ['an approval used up, whatever its code', 'NOT_FOUND', { reason: 'applied_failed' }, 'answer', en.pcLink.refusedAppliedFailed],
    ['a question that changed', 'CONFLICT', { reason: 'question_changed' }, 'answer', en.pcLink.questionChanged],
    ['a request that is gone', 'NOT_FOUND', {}, 'answer', en.pcLink.noLongerWaiting],
    ['asked again', 'CONFLICT', { reason: 'reasked', reask: 'asked', request: 'r2' }, 'answer', en.pcLink.reaskedAsked],
    ['the same change waits already', 'CONFLICT', { reason: 'reasked', reask: 'pending' }, 'answer', en.pcLink.reaskedPending],
    ['it could not be asked again', 'CONFLICT', { reason: 'reasked', reask: 'not_asked' }, 'answer', en.pcLink.reaskedNotAsked],
    ['the address after the name was saved, whatever its reason', 'CONFLICT', { reason: 'link_busy' }, 'setAddressAfterRename', en.pcLink.refusedSetAddressAfterRename],
    ['a server address, at a switch', 'INVALID_ARGUMENT', { reason: 'bad_value', field: 'relay' }, 'networkSwitch', en.pcLink.switchHeldBack.replace('{field}', en.pcLink.methodRelay)],
    ['the Name, at a method', 'INVALID_ARGUMENT', { reason: 'bad_value', field: 'lan_name' }, 'methods', en.pcLink.switchNameHeldBack.replace('{field}', en.pcLink.name)],
    ['an address', 'INVALID_ARGUMENT', { reason: 'bad_value', field: 'address' }, 'setAddress', en.pcLink.badAddress],
    ['a PC name', 'INVALID_ARGUMENT', { reason: 'bad_value', field: 'name' }, 'rename', en.pcLink.nameCharacters],
    ['a phone name, by the phones\' rule', 'INVALID_ARGUMENT', { reason: 'bad_value', field: 'name' }, 'phoneRename', en.phones.nameCharacters],
    ['a name another PC has', 'CONFLICT', { reason: 'name_taken', kind: 'pc' }, 'phoneAdd', en.pcLink.nameTaken],
    ['a name a phone has', 'INVALID_ARGUMENT', { reason: 'name_taken', kind: 'phone' }, 'add', en.phones.nameTaken],
    ['a PC listed already', 'INVALID_ARGUMENT', { reason: 'already_listed', kind: 'pc' }, 'add', en.pcLink.alreadyAdded],
    ['a phone listed already', 'CONFLICT', { reason: 'already_listed', kind: 'phone' }, 'phoneAdd', en.phones.alreadyAdded],
    ['this PC\'s own ID', 'INVALID_ARGUMENT', { reason: 'own_id', kind: 'pc' }, 'add', en.pcLink.ownId],
  ])('what a person can correct, or what did happen: %s', (_name, code, args, tag, words) => {
    expect(inDialog({ code, args, tag })).toBe(words)
  })

  it.each<[string, { code?: string; args?: Record<string, unknown>; tag?: PeerOp }]>([
    ['no code, as without a connection', {}],
    ['a failure of the daemon', { code: 'INTERNAL', tag: 'remove' }],
    ['an entry that is not there', { code: 'NOT_FOUND', tag: 'rename' }],
    ['a value refused without a reason', { code: 'INVALID_ARGUMENT', tag: 'methods' }],
    ['the link is down', { code: 'CONFLICT', args: { reason: 'link_down' }, tag: 'redial' }],
    ['the link is busy', { code: 'CONFLICT', args: { reason: 'link_busy' }, tag: 'redial' }],
    ['the list cannot be written', { code: 'CONFLICT', args: { reason: 'list_not_writable' }, tag: 'add' }],
    ['a block', { code: 'CONFLICT', args: { reason: 'blocked', state: 'list_corrupt' }, tag: 'add' }],
    ['a reason this build does not know', { code: 'CONFLICT', args: { reason: 'later' } }],
    ['a field this page does not know', { code: 'INVALID_ARGUMENT', args: { reason: 'bad_value', field: 'later' }, tag: 'add' }],
    ['a re-ask outcome this build does not know', { code: 'CONFLICT', args: { reason: 'reasked', reask: 'toString' } }],
    ['a reason on a code it does not go with', { code: 'INTERNAL', args: { reason: 'link_off' } }],
  ])('anything else is the app\'s sentence, without the daemon\'s words: %s', (_name, refusal) => {
    expect(reasonWords({ ...refusal, detail: 'daemon words' })).toBeNull()
    expect(inDialog(refusal)).toBe(en.ui.commandFailed)
  })

  it('no answer is the other sentence; both follow a language switch', () => {
    render(<NoticeLine notice={{ kind: 'noAnswer' }} />)
    expect(screen.getByRole('status').textContent).toBe(en.ui.commandNoAnswer)
    cleanup()
    try {
      act(() => setLanguage('ko'))
      render(<NoticeLine notice={{ kind: 'noAnswer' }} />)
      expect(screen.getByRole('status').textContent).toBe(ko.ui.commandNoAnswer)
      cleanup()
      expect(inDialog({ code: 'INTERNAL' })).toBe(ko.ui.commandFailed)
    } finally {
      act(() => setLanguage('en'))
    }
  })

  it.each([
    ['relay', true, en.pcLink.switchHeldBack.replace('{field}', en.pcLink.methodRelay)],
    ['relay', false, en.pcLink.switchNotConfirmed.replace('{field}', en.pcLink.methodRelay)],
    // The Name is not under Connection methods, where the other lines send the person.
    ['lan_name', true, en.pcLink.switchNameHeldBack.replace('{field}', en.pcLink.name)],
    ['lan_name', false, en.pcLink.switchNameNotConfirmed.replace('{field}', en.pcLink.name)],
  ] as const)('the switch held back by %s names it and where it is; refused %s', (field, wrong, words) => {
    const { code, args } = fieldNotSaved(field, wrong)
    expect(problemWords({ fields: ['enabled'], refusal: { code, args: args!, detail: 'x' } })).toBe(words)
  })

  it('a settings control says nothing about no answer', () => {
    expect(problemWords({ fields: ['enabled'] })).toBeNull()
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

  const gone = () => new BusCommandError({ code: 'NOT_FOUND', message: 'nothing there' })

  // ADR-0607: what the person asked for holds.
  it.each<PeerOp>(['remove', 'phoneRemove'])('%s of what is not there any more is done; any other refusal of it is one', async op => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    await expect(peerCall(op, () => Promise.reject(gone()))).resolves.toBeUndefined()
    expect(info).toHaveBeenCalledWith(`[${op}] not there any more:`, JSON.stringify('NOT_FOUND: nothing there'))
    info.mockRestore()
    const refused = new BusCommandError({ code: 'CONFLICT', message: 'no' })
    await expect(peerCall(op, () => Promise.reject(refused))).rejects.toBe(refused)
  })

  it.each<PeerOp>(['addCancel', 'redial', 'rename', 'setAddress', 'setAddressAfterRename', 'answer', 'phoneRename', 'ignore', 'phoneIgnore'])('%s that finds nothing did not happen', async op => {
    const refused = gone()
    await expect(peerCall(op, () => Promise.reject(refused))).rejects.toBe(refused)
  })

  it('a Remove that finds nothing while the daemon could not take the list in is a failure: the entry is still in the file', async () => {
    const refused = gone()
    const read = vi.spyOn(usePeerStore.getState(), 'read').mockResolvedValue({ ok: { state: 'list_refused' } as PeerState })
    try {
      await expect(peerCall('remove', () => Promise.reject(refused))).rejects.toBe(refused)
    } finally {
      read.mockRestore()
    }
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
