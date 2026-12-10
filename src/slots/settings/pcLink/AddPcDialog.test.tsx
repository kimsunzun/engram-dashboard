// AddPcDialog (ADR-0463, PRD R6) — through the tab's seam (`PcDialogHost`) over the real peer store and the real `peers.*` commands;
// only the daemon call is a fake. Measures: the checks that send nothing (format, own ID, already added), the held [Add], the wait that
// starts at the add answer and ends on a pushed online / refused or after CONNECT_WAIT_MS, [Try again], [Cancel] with the entry token
// and its outcomes, the peer link not up, and the daemon's refusals shown in the dialog.

import { act, cleanup, fireEvent, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import { BusCommandError } from '../../../api/agentClient'
import '../../../commands/peerCommands' // side-effect: peers.* registration
import { t } from '../../../i18n'
import { CONNECT_WAIT_MS, parsePeerId } from './AddPcDialog'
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
    await click(screen.getByTestId('pc-add-retry'))
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'NOT_FOUND: no trusted PC has the ID' }))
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
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'INVALID_ARGUMENT: name: too long' }))
    expect((screen.getByTestId('pc-add-name') as HTMLInputElement).readOnly).toBe(false)
    expect(seam.closed).toBe(0)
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
