// peerUi — the PC link's safety pieces measured on their own, apart from the screens that use them (the PC connection tab and its
// dialogs): the button (`Btn`), its fixed width and its look in a dialog that holds presses, the two-step button (`ConfirmBtn`), and which notice a new ID gets — by the operation the daemon's answer names
// (`id_change`), not by the button pressed or the state (`noticeOf`, `NoticeLine`); and a refusal's line by its tagged operation, code
// and reason (`peerCall`, `refusalLine` — ADR-0519).

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { BusCommandError } from '../../../api/agentClient'
import { PressHoldContext } from '../../../components/ui/pressHold'
import { t } from '../../../i18n'
import { en } from '../../../i18n/en'
import {
  Btn,
  CONFIRM_MS,
  ConfirmBtn,
  HOLD_MS,
  NoticeLine,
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

describe('Btn', () => {
  it('a focused button that becomes unavailable keeps the keyboard focus — aria-disabled, not disabled — and its press does nothing', () => {
    const onClick = vi.fn()
    const { rerender } = render(
      <Btn onClick={onClick} testId="btn">
        btn
      </Btn>,
    )
    const button = screen.getByTestId('btn')
    button.focus()
    expect(document.activeElement).toBe(button)
    rerender(
      <Btn off onClick={onClick} testId="btn">
        btn
      </Btn>,
    )
    expect(document.activeElement).toBe(button)
    expect(button.hasAttribute('disabled')).toBe(false)
    expect(button.getAttribute('aria-disabled')).toBe('true')
    // ui-rules R16
    expect(button.style.cursor).toBe('default')
    fireEvent.click(button)
    expect(onClick).not.toHaveBeenCalled()
  })

  it('looks off in a dialog that holds presses (the dialog refuses the press)', () => {
    render(
      <PressHoldContext.Provider value={true}>
        <Btn onClick={() => {}} testId="btn">
          btn
        </Btn>
      </PressHoldContext.Provider>,
    )
    expect(screen.getByTestId('btn').getAttribute('aria-disabled')).toBe('true')
  })

  it('a fixed-width answer button never grows past a narrow slot', () => {
    render(
      <Btn fixed onClick={() => {}} testId="fixed">
        answer
      </Btn>,
    )
    expect(screen.getByTestId('fixed').style.width).not.toBe('')
    expect(screen.getByTestId('fixed').style.maxWidth).toBe('100%')
  })
})

describe('ConfirmBtn', () => {
  function mountConfirm() {
    const onConfirm = vi.fn()
    render(
      <ConfirmBtn onConfirm={onConfirm} warning="warning" testId="two-step">
        act
      </ConfirmBtn>,
    )
    return onConfirm
  }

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
