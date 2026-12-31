// EditPcDialog (ADR-0463, PRD R6a) — through the tab's seam over the real peer store and the real `peers.*` commands; only the daemon
// call is a fake (no answer = it rejecting with `CommandDeadlineError`, the client deadline's own error). Measures: rename and address
// saved only when changed and only as shown, only the way out and [Save] (no Remove — ADR-0518 d2), the address field's reason while it is unavailable, the address and the way in use, a refusal in the dialog, the draft rule
// and a PC removed elsewhere, the waits (one lock group across both RPCs, no answer, the rebase after a refusal).

import { act, cleanup, fireEvent, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import { BusCommandError, CommandDeadlineError } from '../../../api/agentClient'
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import '../../../commands/peerCommands' // side-effect: peers.* registration
import { t } from '../../../i18n'
import { usePeerStore } from '../../../store/peerStore'
import { MAX_NAME_BYTES } from './pcName'
import { groupId } from './peerUi'
import { advance, click, daemon, isOff, later, open, PC_ID, pc, push, seam, state, type } from './testing/dialogFixtures'

const NOW = Date.UTC(2026, 11, 8, 12, 0, 0)
const sent = (name: string) => daemon.sent(client.peerCommand, name)

/** A state with External direct on, so the address field can be used. */
function direct(over: Parameters<typeof state>[0] = {}) {
  const s = state(over)
  return { ...s, network: { ...s.network!, direct: true } }
}

async function edit(s = state({ pcs: [pc('online')] })) {
  await open({ kind: 'edit', id: PC_ID }, s)
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('saving', () => {
  it('shows the PC: the title with its name, the full grouped ID read-only, the name field focused', async () => {
    await edit()
    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByRole('heading').textContent).toBe(t('pcLink.editTitle', { name: 'office' }))
    expect(screen.getByTestId('pc-edit-id').textContent).toBe(groupId(PC_ID))
    expect(document.activeElement).toBe(screen.getByTestId('pc-edit-name'))
  })

  // ui-rules R37
  it('the address field is always there: empty, unavailable with the reason while External direct is off, usable while it is on', async () => {
    const listed = [pc('online')]
    await edit(state({ pcs: listed }))
    const field = screen.getByTestId('pc-edit-address') as HTMLInputElement
    expect(field.getAttribute('aria-disabled')).toBe('true')
    expect(field.value).toBe('')
    expect(screen.getByTestId('pc-edit-address-help').textContent).toBe(t('pcLink.addressOff'))
    expect(field.getAttribute('aria-describedby')).toContain(screen.getByTestId('pc-edit-address-help').id)
    push(direct({ pcs: listed }))
    expect(field.hasAttribute('aria-disabled')).toBe(false)
    expect(screen.getByTestId('pc-edit-address-help').textContent).toBe(t('pcLink.addressHelp'))
  })

  // ADR-0600 decision 6
  it('a saved address can be cleared and changed while External direct is off, under the same reason; the field stays usable while it is empty', async () => {
    await edit(state({ pcs: [pc('online', { address: '10.0.0.2:47120' })] }))
    const field = screen.getByTestId('pc-edit-address') as HTMLInputElement
    expect(field.value).toBe('10.0.0.2:47120')
    expect(isOff(field)).toBe(false)
    expect(screen.getByTestId('pc-edit-address-help').textContent).toBe(t('pcLink.addressOff'))
    type(field, '')
    expect(isOff(field)).toBe(false)
    type(field, '10.0.0.3:47120')
    type(field, '')
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([{ id: PC_ID, address: 'none' }])
  })

  // ui-rules R56: in the row the warning has what is left of one line.
  it('says the state of the PC and the whole warning about it', async () => {
    await edit(state({ pcs: [pc('refused')] }))
    expect(screen.getByTestId('pc-edit-state').textContent).toBe(t('pcLink.stateRequested', { name: 'office' }))
    push(state({ pcs: [pc('duplicate_identity', { warning: 'two running copies of it' })] }))
    expect(screen.getByTestId('pc-edit-state').textContent).toBe(`${t('peers.onlineDuplicateIdentity')}two running copies of it`)
  })

  // The daemon keeps a warning while it runs.
  it.each([
    ['the switch is off', { enabled: false }],
    ['every connection method is off', { lan: false, relay_on: false, direct: false, lookup_on: false }],
  ])('says no warning while %s: no PC links then', async (_name, network) => {
    const s = state({ endpoint: 'off', pcs: [pc('offline', { warning: 'two running copies of it' })] })
    await edit({ ...s, network: { ...s.network!, ...network } })
    expect(screen.getByTestId('pc-edit-state').textContent).toBe(t('pcLink.stateDisconnected'))
  })

  // ui-rules R36 · R37
  it('says how the link runs as the daemon says it now — nothing while that is not known — and the address found', async () => {
    await edit(state({ pcs: [pc('online')] }))
    expect(screen.queryByTestId('pc-edit-route')).toBeNull()
    push(state({ pcs: [pc('online', { route: 'relay' })] }))
    expect(screen.getByTestId('pc-edit-route').textContent).toBe(t('pcLink.routeRelay'))
    expect(screen.queryByTestId('pc-edit-address-in-use')).toBeNull()
    push(state({ pcs: [pc('online', { route: 'direct', address_in_use: '10.0.0.5:47120' })] }))
    expect(screen.getByTestId('pc-edit-route').textContent).toBe(t('pcLink.routeDirect'))
    expect(screen.getByTestId('pc-edit-address-in-use').textContent).toBe(t('pcLink.addressFound', { address: '10.0.0.5:47120' }))
    // The one typed in was not found.
    push(state({ pcs: [pc('online', { address: '10.0.0.5:47120', route: 'direct', address_in_use: '10.0.0.5:47120' })] }))
    expect(screen.getByTestId('pc-edit-address-in-use').textContent).toBe(t('pcLink.addressInUse', { address: '10.0.0.5:47120' }))
  })

  it('offers only [Cancel] and [Save] — no [Remove] (ADR-0518 d2: removing is the row\'s)', async () => {
    await edit()
    const buttons = within(screen.getByRole('dialog')).getAllByRole('button')
    expect(buttons.map(b => b.textContent)).toEqual([t('peers.cancel'), t('peers.save')])
  })

  it('the way out says Close once a [Save] was sent — it takes back nothing that landed', async () => {
    daemon.answers['peer.edit'] = () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'name used' })
    }
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByTestId('pc-edit-close').textContent).toBe(t('pcLink.close'))
  })

  it('renaming sends peers.rename with the name on screen and closes', async () => {
    await edit()
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    type(screen.getByTestId('pc-edit-name'), ' home ')
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([{ id: PC_ID, new_name: 'home' }])
    expect(seam.closed).toBe(1)
  })

  it('an address change sends peers.setAddress only; an empty address clears it', async () => {
    await edit(direct({ pcs: [pc('online', { address: '10.0.0.2:47120' })] }))
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([{ id: PC_ID, address: '10.0.0.9:47120' }])
    cleanup()
    client.peerCommand.mockClear()
    // The second dialog comes a while later: it does not follow the first.
    await advance(MODAL_GUARD_MS)
    await edit(direct({ pcs: [pc('online', { address: '10.0.0.2:47120' })] }))
    type(screen.getByTestId('pc-edit-address'), '')
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([{ id: PC_ID, address: 'none' }])
  })

  it('only a changed value is sent — an address typed back to its saved value is not', async () => {
    await edit(direct({ pcs: [pc('online', { address: '10.0.0.2:47120' })] }))
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.2:47120')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([{ id: PC_ID, new_name: 'home' }])
  })

  it('both changed send both, the name first', async () => {
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'home')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([
      { id: PC_ID, new_name: 'home' },
      { id: PC_ID, address: '10.0.0.9:47120' },
    ])
  })

  it('a blank name cannot be saved', async () => {
    await edit()
    type(screen.getByTestId('pc-edit-name'), '  ')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([])
  })

  it.each([
    ['too long', 'n'.repeat(MAX_NAME_BYTES + 1), 'pcLink.nameTooLong'],
    ['a space', 'office pc', 'pcLink.nameCharacters'],
    ['an @', 'me@office', 'pcLink.nameCharacters'],
  ] as const)('a name with %s shows its inline error, [Save] stays off and nothing is sent', async (_name, name, key) => {
    await edit()
    type(screen.getByTestId('pc-edit-name'), name)
    expect(screen.getByTestId('pc-edit-name-error').textContent).toBe(t(key))
    expect(screen.getByTestId('pc-edit-name').getAttribute('aria-invalid')).toBe('true')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([])
  })

  it('a refused name keeps [Save] off with an address change pending too — the address is not sent alone', async () => {
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'office pc')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([])
  })

  it('a refusal shows its text in the dialog, which stays open with the typed value', async () => {
    daemon.answers['peer.edit'] = () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'the name "home" is already used' })
    }
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedRename')} the name "home" is already used`)
    expect(seam.closed).toBe(0)
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).value).toBe('home')
  })

  it('while a save is on its way, Esc and the backdrop do not close it — the refusal then shows', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.edit'] = () => answer.promise
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    fireEvent.keyDown(screen.getByTestId('pc-edit-name'), { key: 'Escape' })
    fireEvent.mouseDown(screen.getByTestId('pc-edit-overlay'), { button: 0 })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    await act(async () => answer.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'name used' }))))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedRename')} name used`)
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(1)
  })

  it('a backdrop press does not close it — the typed name stays (settings-ui rule 12)', async () => {
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'home')
    fireEvent.mouseDown(screen.getByTestId('pc-edit-overlay'), { button: 0 })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).value).toBe('home')
  })

  it('[Close] closes while a save is on its way — the answer that comes later is not shown', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.edit'] = () => answer.promise
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    expect(isOff(screen.getByTestId('pc-edit-close'))).toBe(false)
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(1)
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    await act(async () => answer.resolve({}))
    expect(seam.closed).toBe(1)
    expect(screen.queryByTestId('pc-edit-overlay')).toBeNull()
    info.mockRestore()
  })

  it('a typed name stays over a name changed elsewhere — still pending, [Save] sends it; a saved name equal to it ends it', async () => {
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'mine')
    push(state({ pcs: [pc('online', { name: 'theirs' })] }))
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).value).toBe('mine')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(false)
    push(state({ pcs: [pc('online', { name: 'mine' })] }))
    push(state({ pcs: [pc('online', { name: 'later' })] }))
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).value).toBe('later')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
  })

  it('a push turning External direct off while the address field has the focus leaves it there — Esc still closes', async () => {
    await edit(direct({ pcs: [pc('online')] }))
    screen.getByTestId('pc-edit-address').focus()
    push(state({ pcs: [pc('online')] }))
    expect(document.activeElement).toBe(screen.getByTestId('pc-edit-address'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  // ADR-0519: the line names the command that was refused — the Save sends two.
  it('a rename refused with an address pending too says nothing was changed, and the address is not sent', async () => {
    daemon.answers['peer.edit'] = () => {
      throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'name: too long' })
    }
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'home')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedRename')} ${t('pcLink.refusalCheckValue')} name: too long`)
    expect(sent('peer.edit')).toEqual([{ id: PC_ID, new_name: 'home' }])
  })

  it('an address refused in a Save with no rename says only the address was not changed', async () => {
    daemon.answers['peer.edit'] = () => {
      throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'address: bad port' })
    }
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:99999')
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByRole('status').textContent).toBe(`${t('pcLink.refusedSetAddress')} ${t('pcLink.refusalCheckValue')} address: bad port`)
    expect(sent('peer.edit')).toEqual([{ id: PC_ID, address: '10.0.0.9:99999' }])
  })

  it('a PC removed elsewhere says so and offers only [Close]', async () => {
    await edit()
    push(state({ pcs: [] }))
    expect(screen.getByTestId('pc-edit-gone').textContent).toBe(t('pcLink.alreadyRemoved'))
    expect(screen.queryByTestId('pc-edit-save')).toBeNull()
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(1)
  })
})

describe('waiting for the daemon (settings-ui rule 6)', () => {
  const noAnswer = (name: string) => () => Promise.reject(new CommandDeadlineError(name, 10_000))

  it('[Save] is one lock group across rename and address: off at once, "Saving…" after 1 s, on again only after both', async () => {
    const rename = later<unknown>()
    const address = later<unknown>()
    daemon.answers['peer.edit'] = args => ('new_name' in args ? rename.promise : address.promise)
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'home')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    await click(screen.getByTestId('pc-edit-save'))
    const save = () => screen.getByTestId('pc-edit-save')
    expect(isOff(save())).toBe(true)
    expect(save().textContent).toBe(t('peers.save'))
    await advance(SHOW_AFTER_MS)
    expect(save().textContent).toBe(t('pcLink.saving'))
    await click(save())
    expect(sent('peer.edit')).toHaveLength(1)
    await act(async () => rename.resolve({}))
    expect(sent('peer.edit')).toHaveLength(2)
    expect(isOff(save())).toBe(true)
    expect(save().textContent).toBe(t('pcLink.saving'))
    await act(async () => address.resolve({}))
    expect(seam.closed).toBe(1)
  })

  it('rename lands and the address gets no answer: the may-or-may-not line, the fields as typed, [Save] and [Close] on again — nothing read', async () => {
    daemon.answers['peer.edit'] = args => ('new_name' in args ? {} : noAnswer('peer.edit')())
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'home')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    const reads = sent('peer.list').length
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect(seam.closed).toBe(0)
    // The rename's own command reads the list after its answer; the dialog reads nothing after no answer.
    expect(sent('peer.list').length).toBe(reads + 1)
    expect((screen.getByTestId('pc-edit-address') as HTMLInputElement).value).toBe('10.0.0.9:47120')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-edit-close'))).toBe(false)
    // A second [Save] sends the fields as they stand.
    daemon.answers['peer.edit'] = () => ({})
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit').slice(2)).toEqual([
      { id: PC_ID, new_name: 'home' },
      { id: PC_ID, address: '10.0.0.9:47120' },
    ])
    expect(seam.closed).toBe(1)
  })

  it('rename lands and the address is refused: the dialog reads the list and rebases — [Save] then sends only the address', async () => {
    daemon.answers['peer.edit'] = args => {
      if ('new_name' in args) return {}
      throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'address: bad port' })
    }
    // The rename landed, but its push never comes and the read its command starts answers from before it: only the dialog's own read
    //   (the second) shows the new name.
    let reads = 0
    client.peerCommand.mockImplementation(async (name: string, args: Record<string, unknown>) => {
      if (name === 'peer.list') {
        reads += 1
        return reads === 1 ? direct({ pcs: [pc('online')] }) : direct({ pcs: [pc('online', { name: 'home' })] })
      }
      const answer = daemon.answers[name]
      return answer ? answer(args) : {}
    })
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'home')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:99999')
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByRole('status').textContent).toBe(
      `${t('pcLink.refusedSetAddressAfterRename')} ${t('pcLink.refusalCheckValue')} address: bad port`,
    )
    expect(screen.queryByTestId('pc-edit-read-failed')).toBeNull()
    expect(reads).toBe(2)
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    daemon.answers['peer.edit'] = () => ({})
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit').slice(2)).toEqual([{ id: PC_ID, address: '10.0.0.9:47120' }])
  })

  it('a refusal whose rebase read fails keeps both pending and says the state may be out of date', async () => {
    let reads = 0
    daemon.answers['peer.edit'] = args => {
      if ('new_name' in args) return {}
      throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'address: bad port' })
    }
    client.peerCommand.mockImplementation(async (name: string, args: Record<string, unknown>) => {
      if (name === 'peer.list') {
        reads += 1
        throw new Error('connection lost')
      }
      const answer = daemon.answers[name]
      return answer ? answer(args) : {}
    })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'home')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:99999')
    await click(screen.getByTestId('pc-edit-save'))
    expect(reads).toBeGreaterThan(0)
    expect(screen.getByTestId('pc-edit-read-failed').textContent).toBe(t('pcLink.readFailedStale'))
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit').slice(2)).toEqual([
      { id: PC_ID, new_name: 'home' },
      { id: PC_ID, address: '10.0.0.9:99999' },
    ])
    warn.mockRestore()
  })
})

describe('the focus on the dialog box', () => {
  it('a press on the dialog text gives the box the focus, and a push that changes the form leaves it there', async () => {
    await edit(direct({ pcs: [pc('online')] }))
    const box = screen.getByRole('dialog')
    box.focus()
    push(state({ pcs: [pc('online')] }))
    expect(document.activeElement).toBe(box)
  })
})

describe('review fixes', () => {
  it('after a refusal, a rebase read showing another saved name (changed elsewhere) keeps the refused name pending', async () => {
    daemon.answers['peer.edit'] = () => {
      daemon.listed = state({ pcs: [pc('online', { name: 'theirs' })] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'the name "mine" is already used' })
    }
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'mine')
    await click(screen.getByTestId('pc-edit-save'))
    expect(usePeerStore.getState().state?.pcs[0].name).toBe('theirs')
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).value).toBe('mine')
    daemon.answers['peer.edit'] = () => ({})
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([
      { id: PC_ID, new_name: 'mine' },
      { id: PC_ID, new_name: 'mine' },
    ])
  })

  it('the fields are read-only while [Save] waits', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.edit'] = () => answer.promise
    await edit(direct({ pcs: [pc('online')] }))
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).readOnly).toBe(true)
    expect((screen.getByTestId('pc-edit-address') as HTMLInputElement).readOnly).toBe(true)
    await act(async () => answer.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'no' }))))
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).readOnly).toBe(false)
  })

  it('the fields are read-only once a push has dropped the PC', async () => {
    await edit()
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).readOnly).toBe(false)
    push(state({ pcs: [] }))
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).readOnly).toBe(true)
  })
})

describe('the draft rule (ADR-0512 card rule)', () => {
  it('a name typed and deleted back, then a rename elsewhere: no draft — the field follows and [Save] sends nothing', async () => {
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'office 2')
    type(screen.getByTestId('pc-edit-name'), 'office')
    push(state({ pcs: [pc('online', { name: 'theirs' })] }))
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).value).toBe('theirs')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    await click(screen.getByTestId('pc-edit-save'))
    expect(sent('peer.edit')).toEqual([])
  })

  it('an address typed and deleted back, then a change elsewhere: no draft — the field follows and [Save] sends nothing', async () => {
    await edit(direct({ pcs: [pc('online', { address: '10.0.0.2:47120' })] }))
    type(screen.getByTestId('pc-edit-address'), '10.0.0.9:47120')
    type(screen.getByTestId('pc-edit-address'), '10.0.0.2:47120')
    push(direct({ pcs: [pc('online', { address: '10.0.0.7:47120' })] }))
    expect((screen.getByTestId('pc-edit-address') as HTMLInputElement).value).toBe('10.0.0.7:47120')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
  })

  it('a space typed on the way stays on screen; the text equal to the saved name goes when the field loses the focus', async () => {
    await edit()
    const field = screen.getByTestId('pc-edit-name') as HTMLInputElement
    type(field, 'office ')
    expect(field.value).toBe('office ')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(true)
    type(field, 'office-2')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(false)
    type(field, 'office ')
    fireEvent.blur(field)
    expect(field.value).toBe('office')
  })
})
