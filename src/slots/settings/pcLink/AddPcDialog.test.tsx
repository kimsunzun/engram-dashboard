// AddPcDialog (ADR-0463, PRD R6) — through the tab's seam (`PcDialogHost`) over the real peer store and the real `peers.*` commands;
// only the daemon call is a fake (no answer = it rejecting with `CommandDeadlineError`, the client deadline's own error). Measures: the
// checks that send nothing (format, own ID, already added), the held [Add], the wait that starts at the add answer and ends on a pushed
// online / refused or after CONNECT_WAIT_MS, [Try again], [Cancel] with the entry token and its outcomes, the peer link not up and back
// up, the daemon's refusals shown in the dialog, the swapped buttons held, each send on the dialog's lock group (its label, no answer)
// and the submitted-ID push rule.

import { act, cleanup, fireEvent, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import { BusCommandError, CommandDeadlineError } from '../../../api/agentClient'
import { SHOW_AFTER_MS, WaitScope, WaitScopeProvider } from '../../../components/ui/daemonWait'
import '../../../commands/peerCommands' // side-effect: peers.* registration
import { t } from '../../../i18n'
import { usePeerStore } from '../../../store/peerStore'
import { CONNECT_WAIT_MS, parsePeerId } from './AddPcDialog'
import { MAX_NAME_BYTES } from './pcName'
import { groupId } from './peerUi'
import { advance, ask, click, daemon, isOff, later, MY_ID, open, pastHold, PC_ID, pc, push, seam, state, type } from './testing/dialogFixtures'

const NOW = Date.UTC(2026, 11, 8, 12, 0, 0)
const sent = (name: string) => daemon.sent(client.peerCommand, name)
const addAnswer = { outcome: 'applied', request: null, message: 'm', entry: 'e1' }
const refusal = (code: string, message = 'refused') => () => {
  throw new BusCommandError({ code, message })
}

/** The add dialog prefilled with PC_ID, past its hold, [Add] pressed and answered — the dialog waits. */
async function connecting(s = state()) {
  daemon.answers['peer.add'] = () => addAnswer
  await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, s)
  await pastHold()
  await click(screen.getByTestId('pc-add-submit'))
  expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('the checks before anything is sent', () => {
  it.each([
    ['a malformed ID', 'not-an-id', 'pcLink.badId'],
    ['too few digits', 'b'.repeat(63), 'pcLink.badId'],
    ["this PC's own ID", MY_ID, 'pcLink.ownId'],
    ['an already listed ID', PC_ID, 'pcLink.alreadyAdded'],
  ] as const)('%s shows its inline error, [Add] stays off and nothing is sent', async (_name, id, key) => {
    await open({ kind: 'add' }, state({ pcs: [pc('offline')] }))
    type(screen.getByTestId('pc-add-id'), id)
    await pastHold()
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t(key))
    const add = screen.getByTestId('pc-add-submit')
    expect(isOff(add)).toBe(true)
    await click(add)
    expect(sent('peer.add')).toEqual([])
  })

  it('reads the ID in the daemon forms — grouped and uppercase — and sends the canonical text with the full grouped ID shown', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add' })
    type(screen.getByTestId('pc-add-id'), ` ${groupId(PC_ID).toUpperCase()} `)
    type(screen.getByTestId('pc-add-name'), 'office')
    await pastHold()
    expect(screen.queryByTestId('pc-add-id-error')).toBeNull()
    expect(screen.getByTestId('pc-add-grouped').textContent).toBe(groupId(PC_ID))
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: 'office' }])
  })

  it('parsePeerId takes the canonical, grouped and uppercase forms and refuses anything else', () => {
    expect(parsePeerId(PC_ID)).toBe(PC_ID)
    expect(parsePeerId(groupId(PC_ID).toUpperCase())).toBe(PC_ID)
    expect(parsePeerId(`+${PC_ID.slice(1)}`)).toBeNull()
    expect(parsePeerId(`${PC_ID}0`)).toBeNull()
    expect(parsePeerId(PC_ID.replace(/b/g, 'g'))).toBeNull()
  })

  it('an empty name becomes the ID end', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: '12345678' }])
  })

  it.each([
    ['too long', 'n'.repeat(MAX_NAME_BYTES + 1), 'pcLink.nameTooLong'],
    ['a space', 'office pc', 'pcLink.nameCharacters'],
    ['an @', 'me@office', 'pcLink.nameCharacters'],
  ] as const)('a name with %s shows its inline error, [Add] stays off and nothing is sent', async (_name, name, key) => {
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    type(screen.getByTestId('pc-add-name'), name)
    await pastHold()
    expect(screen.getByTestId('pc-add-name-error').textContent).toBe(t(key))
    expect(screen.getByTestId('pc-add-name').getAttribute('aria-invalid')).toBe('true')
    const add = screen.getByTestId('pc-add-submit')
    expect(isOff(add)).toBe(true)
    await click(add)
    expect(sent('peer.add')).toEqual([])
  })

  it('a name with U+0085 at an end shows no error and is sent — the daemon trims it (Rust str::trim)', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    type(screen.getByTestId('pc-add-name'), '\u0085office')
    await pastHold()
    expect(screen.queryByTestId('pc-add-name-error')).toBeNull()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: '\u0085office' }])
  })

  it('the name is checked as it is sent — trimmed — so a name at the byte limit with spaces around it is sent', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    const name = 'n'.repeat(MAX_NAME_BYTES)
    type(screen.getByTestId('pc-add-name'), ` ${name} `)
    await pastHold()
    expect(screen.queryByTestId('pc-add-name-error')).toBeNull()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name }])
  })
})

describe('the backdrop', () => {
  it('a backdrop press does not close the form — the typed ID and name stay (settings-ui rule 12)', async () => {
    await open({ kind: 'add' })
    type(screen.getByTestId('pc-add-id'), PC_ID)
    type(screen.getByTestId('pc-add-name'), 'office')
    fireEvent.mouseDown(screen.getByTestId('pc-add-overlay'), { button: 0 })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    expect((screen.getByTestId('pc-add-id') as HTMLInputElement).value).toBe(PC_ID)
    expect((screen.getByTestId('pc-add-name') as HTMLInputElement).value).toBe('office')
  })
})

describe('the hold of [Add]', () => {
  it('[Add] is held for 1 s after the dialog opens — a press then sends nothing', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    const add = screen.getByTestId('pc-add-submit')
    expect(isOff(add)).toBe(true)
    await click(add)
    expect(sent('peer.add')).toEqual([])
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(1)
  })

  it('typing a different valid ID leaves [Add] actionable — a press at once sends that ID', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    type(screen.getByTestId('pc-add-id'), 'c'.repeat(64))
    await act(async () => {})
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: 'c'.repeat(64), name: 'office' }])
  })

  it.each([
    ['the dialog box scrolls', () => fireEvent.scroll(screen.getByRole('dialog'))],
    ['the window is resized', () => window.dispatchEvent(new Event('resize'))],
  ])('[Add] stays actionable when %s — a press at once sends', async (_name, happen) => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    act(happen)
    await act(async () => {})
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(1)
  })

  it('[Add] stays actionable when the dialog box is resized — a press at once sends', async () => {
    // A fake ResizeObserver (as in `peerUi.test`): every box watched reports a first size, then a changed one.
    const observers: { cb: ResizeObserverCallback; targets: Element[] }[] = []
    vi.stubGlobal(
      'ResizeObserver',
      class {
        private entry: { cb: ResizeObserverCallback; targets: Element[] }
        constructor(cb: ResizeObserverCallback) {
          this.entry = { cb, targets: [] }
          observers.push(this.entry)
        }
        observe(target: Element) {
          this.entry.targets.push(target)
        }
        disconnect() {}
        unobserve() {}
      },
    )
    try {
      daemon.answers['peer.add'] = () => addAnswer
      await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
      await pastHold()
      const resize = (width: number) => {
        for (const o of observers) {
          for (const target of o.targets) {
            o.cb([{ target, contentRect: { width, height: 40 } } as unknown as ResizeObserverEntry], {} as ResizeObserver)
          }
        }
      }
      act(() => resize(300))
      act(() => resize(200))
      expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
      await click(screen.getByTestId('pc-add-submit'))
      expect(sent('peer.add')).toHaveLength(1)
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('a page that becomes hidden does not hold [Add]', async () => {
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden')
    try {
      daemon.answers['peer.add'] = () => addAnswer
      await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
      await pastHold()
      act(() => {
        document.dispatchEvent(new Event('visibilitychange'))
      })
      expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    } finally {
      visibility.mockRestore()
    }
  })

  it.each([
    ['the window gains the focus', () => window.dispatchEvent(new Event('focus'))],
    [
      'the page becomes visible',
      () => {
        vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible')
        document.dispatchEvent(new Event('visibilitychange'))
      },
    ],
  ])('[Add] is held again for 1 s when %s — a press at once sends nothing', async (_name, happen) => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    act(happen)
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([])
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(1)
  })

  it('[Add] is held again for 1 s after the prefill changes', async () => {
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    const other = 'c'.repeat(64)
    await ask({ kind: 'add', prefill: { id: other, name: 'study' } })
    expect(screen.getByTestId('pc-add-grouped').textContent).toBe(groupId(other))
    const add = screen.getByTestId('pc-add-submit')
    expect(isOff(add)).toBe(true)
    await click(add)
    expect(sent('peer.add')).toEqual([])
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
  })
})

describe('waiting for the new PC', () => {
  it.each(['online', 'refused'])('a pushed %s for that PC closes the dialog', async online => {
    await connecting()
    push(state({ pcs: [pc('offline')] }))
    expect(seam.closed).toBe(0)
    push(state({ pcs: [pc(online)] }))
    expect(seam.closed).toBe(1)
    expect(screen.queryByTestId('pc-add-dialog')).toBeNull()
  })

  it('the wait starts when the add answer arrives, not at the click — no response after CONNECT_WAIT_MS from the answer', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    await advance(CONNECT_WAIT_MS)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await act(async () => answer.resolve(addAnswer))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    await advance(CONNECT_WAIT_MS - 1)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await advance(1)
    expect(screen.getByTestId('pc-add-no-response').textContent).toBe(t('pcLink.noResponse'))
    expect(screen.getByTestId('pc-add-close').textContent).toBe(t('pcLink.close'))
    expect(screen.getByTestId('pc-add-retry').textContent).toBe(t('pcLink.tryAgain'))
    expect(seam.closed).toBe(0)
  })

  it('a PC that connects after no response closes the dialog', async () => {
    await connecting()
    await advance(CONNECT_WAIT_MS)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
    push(state({ pcs: [pc('online')] }))
    expect(seam.closed).toBe(1)
  })

  it('[Close] after no response keeps the PC listed — nothing is removed', async () => {
    await connecting()
    await advance(CONNECT_WAIT_MS)
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
    expect(sent('peer.remove')).toEqual([])
  })

  it('[Try again] runs peers.redial for that PC and waits again from its answer', async () => {
    const redial = later<unknown>()
    daemon.answers['peer.redial'] = () => redial.promise
    await connecting()
    await advance(CONNECT_WAIT_MS)
    await pastHold()
    await click(screen.getByTestId('pc-add-retry'))
    expect(sent('peer.redial')).toEqual([{ id: PC_ID }])
    // The redial answers late: a whole wait passes before its answer, and the wait starts only then.
    await advance(CONNECT_WAIT_MS)
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
    await act(async () => redial.resolve({}))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    await advance(CONNECT_WAIT_MS - 1)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await advance(1)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
    push(state({ pcs: [pc('online')] }))
    expect(seam.closed).toBe(1)
  })

  it('a refused redial shows the reason and stays at no response', async () => {
    daemon.answers['peer.redial'] = refusal('NOT_FOUND', 'no trusted PC has the ID')
    await connecting()
    await advance(CONNECT_WAIT_MS)
    await pastHold()
    await click(screen.getByTestId('pc-add-retry'))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedRedial')} ${t('pcLink.refusalNotListed')} no trusted PC has the ID`)
    expect(screen.getByTestId('pc-add-retry')).toBeTruthy()
  })

  it('the peer link going down while it waits says how to turn it on and offers only [Close]', async () => {
    await connecting()
    push(state({ endpoint: 'error', endpoint_error: 'bind failed', pcs: [pc('endpoint_error')] }))
    expect(screen.getByTestId('pc-add-turn-on').textContent).toContain(t('pcLink.turnOnHint'))
    expect(screen.getByTestId('pc-add-turn-on').textContent).toContain('bind failed')
    expect(screen.queryByTestId('pc-add-retry')).toBeNull()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    await advance(CONNECT_WAIT_MS)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })
})

describe('[Cancel] while connecting', () => {
  it('removes the PC with the entry token peer.add answered, and closes once removed and saved', async () => {
    daemon.answers['peer.remove'] = () => ({ id: PC_ID, name: 'office', saved: true, message: 'm' })
    await connecting()
    expect(screen.getByTestId('pc-add-cancel').textContent).toBe(t('peers.cancel'))
    await pastHold()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(sent('peer.remove')).toEqual([{ id: PC_ID, entry: 'e1' }])
    expect(seam.closed).toBe(1)
  })

  it.each([
    ['removed but not saved', () => ({ id: PC_ID, name: 'office', saved: false, message: 'm' }), 'pcLink.removeNotSaved'],
    ['CONFLICT (another entry is listed)', refusal('CONFLICT'), 'pcLink.staysListed'],
    ['NOT_FOUND (removed elsewhere)', refusal('NOT_FOUND'), 'pcLink.alreadyRemoved'],
  ] as const)('%s keeps the dialog with its line and only [Close]', async (_name, answer, key) => {
    daemon.answers['peer.remove'] = answer
    await connecting()
    await pastHold()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(screen.getByTestId('pc-add-outcome').textContent).toBe(t(key))
    expect(seam.closed).toBe(0)
    expect(screen.queryByTestId('pc-add-retry')).toBeNull()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    // A later push of that PC online does not close it — the outcome stays until [Close].
    push(state({ pcs: [pc('online')] }))
    expect(seam.closed).toBe(0)
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })

  it('any other refusal says the cancel did not happen, with the action and the cause, and offers [Close]', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    daemon.answers['peer.remove'] = refusal('INTERNAL', 'could not save the list')
    await connecting()
    await pastHold()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedAddCancel')} ${t('pcLink.refusalTryAgain')} could not save the list`)
    expect(screen.getByTestId('pc-add-close')).toBeTruthy()
    // ADR-0519: logged once, by the wait that ran it, under the operation's tag.
    expect(warn.mock.calls.filter(call => String(call[0]).includes('refused'))).toEqual([['[addCancel] refused:', JSON.stringify('INTERNAL: could not save the list')]])
  })
})

describe('the focus when the buttons change', () => {
  it('no response puts the focus on [Try again]; Esc from there closes the dialog', async () => {
    await connecting()
    screen.getByTestId('pc-add-connecting').focus()
    await advance(CONNECT_WAIT_MS)
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-retry'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  it('a cancel outcome puts the focus on [Close]; Esc from there closes the dialog', async () => {
    daemon.answers['peer.remove'] = refusal('CONFLICT')
    await connecting()
    await pastHold()
    screen.getByTestId('pc-add-cancel').focus()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-close'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  it('the peer link going down puts the focus on [Close]', async () => {
    await connecting()
    screen.getByTestId('pc-add-cancel').focus()
    push(state({ endpoint: 'off' }))
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-close'))
  })

  it('a focus kept on a field stays there', async () => {
    await connecting()
    const field = screen.getByTestId('pc-add-name')
    field.focus()
    await advance(CONNECT_WAIT_MS)
    expect(document.activeElement).toBe(field)
  })
})

describe('the peer link not up', () => {
  it.each([
    ['the switch off', state({ endpoint: 'off' })],
    ['an endpoint error', state({ endpoint: 'error', endpoint_error: 'bind failed' })],
  ])('with %s the dialog says how to turn it on, and [Add] adds without waiting and closes', async (_name, s) => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, s)
    expect(screen.getByTestId('pc-add-turn-on').textContent).toContain(t('pcLink.turnOnHint'))
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: 'office' }])
    expect(seam.closed).toBe(1)
    expect(screen.queryByTestId('pc-add-retry')).toBeNull()
  })
})

describe("the daemon's refusals", () => {
  it.each([['no entry', {}], ['a blank entry', { entry: '  ' }]])(
    'an add answer with %s says the dialog cannot cancel it and offers only [Close]',
    async (_name, extra) => {
      daemon.answers['peer.add'] = () => ({ outcome: 'applied', request: null, message: 'm', ...extra })
      await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
      await pastHold()
      await click(screen.getByTestId('pc-add-submit'))
      expect(screen.getByTestId('pc-add-outcome').textContent).toBe(t('pcLink.noEntry'))
      expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
      expect(sent('peer.remove')).toEqual([])
    },
  )

  it('a refusal shows its text in the dialog and the fields stay editable', async () => {
    daemon.answers['peer.add'] = refusal('INVALID_ARGUMENT', 'name: too long')
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedAdd')} ${t('pcLink.refusalCheckValue')} name: too long`)
    expect((screen.getByTestId('pc-add-name') as HTMLInputElement).readOnly).toBe(false)
    expect(seam.closed).toBe(0)
  })

  it('a refusal because the link is off says to turn it on', async () => {
    daemon.answers['peer.add'] = () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'the peer link is off', args: { reason: 'link_off' } })
    }
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedAdd')} ${t('pcLink.refusalLinkOff')} the peer link is off`)
  })

  it('after a refusal [Add] waits out the hold again and the focus is on the ID field — a press at once sends nothing', async () => {
    let refuse = true
    daemon.answers['peer.add'] = () => {
      if (refuse) throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'name: too long' })
      return addAnswer
    }
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    screen.getByTestId('pc-add-submit').focus()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-id'))
    refuse = false
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(1)
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(2)
  })

  it('a refusal for a PC the list holds by now (added elsewhere) shows "already added", not the daemon words', async () => {
    daemon.answers['peer.add'] = () => {
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
    expect(screen.queryByRole('status')).toBeNull()
  })
})

describe('the focus', () => {
  it('a push turning External direct off while the address field has the focus moves it to the ID field — Esc still closes', async () => {
    const s = state()
    await open({ kind: 'add' }, { ...s, network: { ...s.network!, direct: true } })
    screen.getByTestId('pc-add-address').focus()
    push(state())
    expect(screen.queryByTestId('pc-add-address')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-id'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })
})

describe('the swapped buttons are held (F1)', () => {
  it('the wait swaps [Close] for [Cancel]: [Cancel] is held for 1 s — a press then removes nothing', async () => {
    daemon.answers['peer.remove'] = () => ({ id: PC_ID, name: 'office', saved: true, message: 'm' })
    await connecting()
    const cancel = screen.getByTestId('pc-add-cancel')
    expect(isOff(cancel)).toBe(true)
    // ui-rules R16
    expect(cancel.style.cursor).toBe('default')
    await click(cancel)
    expect(sent('peer.remove')).toEqual([])
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-cancel'))).toBe(false)
    await click(screen.getByTestId('pc-add-cancel'))
    expect(sent('peer.remove')).toHaveLength(1)
  })

  it('no response swaps the wait for [Try again]: held for 1 s — the [Close] swapped in for [Cancel] is never held', async () => {
    await connecting()
    await pastHold()
    await advance(CONNECT_WAIT_MS)
    expect(isOff(screen.getByTestId('pc-add-retry'))).toBe(true)
    await click(screen.getByTestId('pc-add-retry'))
    expect(sent('peer.redial')).toEqual([])
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await pastHold()
    await click(screen.getByTestId('pc-add-retry'))
    expect(sent('peer.redial')).toHaveLength(1)
  })

  it('[Close] swapped in while [Cancel] waits works at once — the way out while Esc does nothing', async () => {
    daemon.answers['peer.remove'] = () => later<unknown>().promise
    await connecting()
    await pastHold()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })

  it('the token arriving after a push swaps [Close] for [Cancel] — the focus on [Close] moves to the wait, not out of the dialog', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    screen.getByTestId('pc-add-close').focus()
    await act(async () => answer.resolve(addAnswer))
    expect(screen.getByTestId('pc-add-cancel')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-connecting'))
  })

  it('a button that keeps its action keeps working: [Close] while [Add] waits closes at once', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })
})

describe('the peer link up again (F2)', () => {
  it('a push with the link up and the PC still listed leaves "down" for a new wait', async () => {
    await connecting()
    push(state({ endpoint: 'off', pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-turn-on')).toBeTruthy()
    await advance(CONNECT_WAIT_MS)
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-turn-on')).toBeNull()
    await advance(CONNECT_WAIT_MS - 1)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await advance(1)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
  })

  it('the link up again without the PC listed stays "down"', async () => {
    await connecting()
    push(state({ endpoint: 'off', pcs: [pc('offline')] }))
    push(state())
    expect(screen.getByTestId('pc-add-turn-on')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
  })
})

describe('waiting for the daemon (settings-ui rule 6)', () => {
  const noAnswer = (name: string) => () => Promise.reject(new CommandDeadlineError(name, 10_000))

  it('[Add] is off at once and says "Adding…" after 1 s; Esc and the backdrop do nothing meanwhile', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    const add = () => screen.getByTestId('pc-add-submit')
    expect(isOff(add())).toBe(true)
    expect(add().textContent).toBe(t('pcLink.add'))
    await advance(SHOW_AFTER_MS)
    expect(add().textContent).toBe(t('pcLink.adding'))
    await click(add())
    expect(sent('peer.add')).toHaveLength(1)
    fireEvent.keyDown(screen.getByTestId('pc-add-name'), { key: 'Escape' })
    fireEvent.mouseDown(screen.getByTestId('pc-add-overlay'), { button: 0 })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    await act(async () => answer.resolve(addAnswer))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
  })

  it('no answer to [Add]: the may-or-may-not line, the fields kept and editable, [Add] (past its hold) and [Close] on again — nothing read', async () => {
    daemon.answers['peer.add'] = noAnswer('peer.add')
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect((screen.getByTestId('pc-add-id') as HTMLInputElement).value).toBe(PC_ID)
    expect((screen.getByTestId('pc-add-name') as HTMLInputElement).readOnly).toBe(false)
    expect(sent('peer.list')).toEqual([])
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    expect(seam.closed).toBe(0)
  })

  it('no answer to [Try again]: "Retrying…" meanwhile, then the line with [Try again] and [Close] on again', async () => {
    const redial = later<unknown>()
    daemon.answers['peer.redial'] = () => redial.promise
    await connecting()
    await advance(CONNECT_WAIT_MS)
    await pastHold()
    await click(screen.getByTestId('pc-add-retry'))
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await advance(SHOW_AFTER_MS)
    expect(screen.getByTestId('pc-add-retry').textContent).toBe(t('pcLink.retrying'))
    await act(async () => redial.resolve(noAnswer('peer.redial')()))
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect(isOff(screen.getByTestId('pc-add-retry'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
  })

  it('no answer to [Cancel]: "Cancelling…" meanwhile with [Close] on, then the line with [Cancel] and [Close] on again; a repeat that finds it gone says so', async () => {
    const remove = later<unknown>()
    daemon.answers['peer.remove'] = () => remove.promise
    await connecting()
    await pastHold()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await advance(SHOW_AFTER_MS)
    expect(screen.getByTestId('pc-add-cancel').textContent).toBe(t('pcLink.cancelling'))
    await act(async () => remove.resolve(noAnswer('peer.remove')()))
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect(isOff(screen.getByTestId('pc-add-cancel'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    daemon.answers['peer.remove'] = refusal('NOT_FOUND')
    await click(screen.getByTestId('pc-add-cancel'))
    expect(sent('peer.remove')).toEqual([
      { id: PC_ID, entry: 'e1' },
      { id: PC_ID, entry: 'e1' },
    ])
    expect(screen.getByTestId('pc-add-outcome').textContent).toBe(t('pcLink.alreadyRemoved'))
  })
})

describe('the submitted ID (A5)', () => {
  const noAnswer = () => Promise.reject(new CommandDeadlineError('peer.add', 10_000))

  it('a push listing it before the answer takes the added path with [Close] only; the answer within its deadline brings [Cancel], held', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await act(async () => answer.resolve(addAnswer))
    const cancel = screen.getByTestId('pc-add-cancel')
    expect(isOff(cancel)).toBe(true)
    await click(cancel)
    expect(sent('peer.remove')).toEqual([])
    await pastHold()
    daemon.answers['peer.remove'] = () => ({ id: PC_ID, name: 'office', saved: true, message: 'm' })
    await click(screen.getByTestId('pc-add-cancel'))
    expect(sent('peer.remove')).toEqual([{ id: PC_ID, entry: 'e1' }])
  })

  it('a read listing it is not a push — the read after a refused repeat brings the list holding it, and no wait starts', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    await pastHold()
    daemon.answers['peer.add'] = () => {
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    const before = usePeerStore.getState().broadcasts
    await click(screen.getByTestId('pc-add-submit'))
    expect(usePeerStore.getState().state?.pcs.map(p => p.id)).toEqual([PC_ID])
    expect(usePeerStore.getState().broadcasts).toBe(before)
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
  })

  it('a push listing it after no answer takes the added path; a repeat in flight keeps [Close] on, counts in the scope, and its answer is dropped', async () => {
    const scope = new WaitScope()
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, state(), tab => <WaitScopeProvider scope={scope}>{tab}</WaitScopeProvider>)
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    await pastHold()
    const repeat = later<unknown>()
    daemon.answers['peer.add'] = () => repeat.promise
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(2)
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    expect(scope.inFlight()).toHaveLength(1)
    await act(async () => repeat.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' }))))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByText(/CONFLICT/)).toBeNull()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    expect(scope.inFlight()).toEqual([])
  })

  it('a repeat answered CONFLICT "already trusted as …" before any push says "already added", not a refusal', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    await pastHold()
    daemon.answers['peer.add'] = () => {
      // The first add landed: the daemon lists it, but no push has come.
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
    expect(screen.queryByText(/CONFLICT/)).toBeNull()
    // While it shows, [Add] stays off — a third press would be refused the same way.
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    // The daemon's state still wins: the push that comes later takes the added path.
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
  })

  it('a push listing it after no answer starts the wait and takes the no-answer line away', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('"already added" from a refused repeat goes when a push no longer lists that ID, and [Add] is on again', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    await pastHold()
    daemon.answers['peer.add'] = () => {
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    await click(screen.getByTestId('pc-add-submit'))
    await pastHold()
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    push(state())
    expect(screen.queryByTestId('pc-add-id-error')).toBeNull()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
  })

  it('the ID field edited after no answer: pushes for the old ID are ignored', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    type(screen.getByTestId('pc-add-id'), 'c'.repeat(64))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
    expect(screen.getByTestId('pc-add-submit')).toBeTruthy()
  })

  it('a refused first add stops the rule: a later push listing that ID (added elsewhere) takes no path', async () => {
    daemon.answers['peer.add'] = refusal('INVALID_ARGUMENT', 'name: too long')
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
  })

  it('once the dialog closes on its added path, its run leaves the scope — no leave waits for the repeat', async () => {
    const scope = new WaitScope()
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, state(), tab => <WaitScopeProvider scope={scope}>{tab}</WaitScopeProvider>)
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    await pastHold()
    const repeat = later<unknown>()
    daemon.answers['peer.add'] = () => repeat.promise
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    expect(scope.inFlight()).toHaveLength(1)
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
    expect(scope.inFlight()).toEqual([])
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await act(async () => repeat.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'already trusted' }))))
    warn.mockRestore()
  })
})

describe('the focus on the dialog box (F7)', () => {
  it('a press on the dialog text gives the box the focus, and a phase change leaves it there', async () => {
    await connecting()
    const box = screen.getByRole('dialog')
    box.focus()
    await advance(CONNECT_WAIT_MS)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
    expect(document.activeElement).toBe(box)
  })
})
