// EditPcDialog (ADR-0463, PRD R6a) — through the tab's seam over the real peer store, the real `peers.*` commands and the panel's real
// Remove guards (`RemoveGuards`); only the daemon call is a fake (no answer = it rejecting with `CommandDeadlineError`, the client
// deadline's own error). Measures: rename and address saved only when changed and only as shown, the remove confirm (Cancel by default,
// Enter cancels, only its [Remove] removes, only Close while it waits), a refusal in the dialog, the draft rule and a PC removed
// elsewhere, the waits (one lock group across both RPCs, no answer, the rebase after a refusal) and where a Remove's outcome shows.

import { act, cleanup, fireEvent, screen, within } from '@testing-library/react'
import { useLayoutEffect } from 'react'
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
import { groupId } from './peerUi'
import { advance, ask, click, daemon, isOff, later, open, pastHold, PC_ID, pc, push, seam, state, type } from './testing/dialogFixtures'

const NOW = Date.UTC(2026, 11, 8, 12, 0, 0)
const sent = (name: string) => daemon.sent(client.peerCommand, name)
const removed = { id: PC_ID, name: 'office', saved: true, message: 'm' }
const refusal = (code: string, message = 'refused') => () => {
  throw new BusCommandError({ code, message })
}

/** A state with External direct on, so the address field shows. */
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
    expect(screen.queryByTestId('pc-edit-address')).toBeNull()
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

  it('a refusal shows its text in the dialog, which stays open with the typed value', async () => {
    daemon.answers['peer.edit'] = () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'the name "home" is already used' })
    }
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'CONFLICT: the name "home" is already used' }))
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
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'CONFLICT: name used' }))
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
    expect(screen.queryByTestId('pc-edit-dialog')).toBeNull()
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

  it('a push turning External direct off while the address field has the focus moves it to the name field — Esc still closes', async () => {
    await edit(direct({ pcs: [pc('online')] }))
    screen.getByTestId('pc-edit-address').focus()
    push(state({ pcs: [pc('online')] }))
    expect(screen.queryByTestId('pc-edit-address')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('pc-edit-name'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  it('a PC removed elsewhere says so and offers only [Close]', async () => {
    await edit()
    push(state({ pcs: [] }))
    expect(screen.getByTestId('pc-edit-gone').textContent).toBe(t('pcLink.alreadyRemoved'))
    expect(screen.queryByTestId('pc-edit-save')).toBeNull()
    expect(screen.queryByTestId('pc-edit-remove')).toBeNull()
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(1)
  })
})

describe('removing', () => {
  async function confirm() {
    await click(screen.getByTestId('pc-edit-remove'))
    return screen.getByRole('alertdialog')
  }

  it('[Remove] asks first — Cancel has the focus, and Enter cancels and sends nothing', async () => {
    await edit()
    const dialog = await confirm()
    expect(within(dialog).getByRole('heading').textContent).toBe(t('pcLink.removeTitle', { name: 'office' }))
    expect(document.activeElement).toBe(within(dialog).getByTestId('pc-remove-cancel'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Enter' })
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.remove')).toEqual([])
    expect(screen.getByRole('dialog')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('pc-edit-remove'))
  })

  it('[Cancel] keeps the PC and the edit dialog', async () => {
    await edit()
    const dialog = await confirm()
    await click(within(dialog).getByTestId('pc-remove-cancel'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.remove')).toEqual([])
    expect(seam.closed).toBe(0)
  })

  it('only the confirm\'s [Remove] removes — held for 1 s, then peers.remove and the dialog closes', async () => {
    daemon.answers['peer.remove'] = () => removed
    await edit()
    const dialog = await confirm()
    await click(within(dialog).getByTestId('pc-remove-confirm'))
    expect(sent('peer.remove')).toEqual([])
    await pastHold()
    await click(within(dialog).getByTestId('pc-remove-confirm'))
    expect(sent('peer.remove')).toEqual([{ id: PC_ID }])
    expect(seam.closed).toBe(1)
  })

  it('removed but not saved closes the dialog and puts the restart warning in the Other PCs section line — never "already removed"', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.remove'] = () => {
      daemon.listed = state({ pcs: [] })
      return answer.promise
    }
    await edit()
    const dialog = await confirm()
    await pastHold()
    await click(within(dialog).getByTestId('pc-remove-confirm'))
    // The push that drops the PC comes before the answer: the dialog waits for its own outcome.
    push(state({ pcs: [] }))
    expect(screen.queryByTestId('pc-edit-gone')).toBeNull()
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await act(async () => answer.resolve({ ...removed, saved: false }))
    expect(seam.closed).toBe(1)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(seam.lines[seam.lines.length - 1]).toEqual({ kind: 'removeNotSaved' })
    expect(warn).toHaveBeenCalledWith('[RemoveGuards] peers.remove: removed for this run, not saved:', JSON.stringify(PC_ID))
    warn.mockRestore()
  })

  it('a PC removed by a push while the confirm is open takes the confirm away — nothing is sent, and it does not come back when the ID is listed again', async () => {
    // What each commit shows, read before passive effects run — the confirm must be gone in the very commit that says the PC is gone.
    const frames: { gone: boolean; confirm: boolean }[] = []
    function Probe() {
      usePeerStore(s => s.state)
      useLayoutEffect(() => {
        frames.push({ gone: screen.queryByTestId('pc-edit-gone') !== null, confirm: screen.queryByRole('alertdialog') !== null })
      })
      return null
    }
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }), tab => (
      <>
        {tab}
        <Probe />
      </>
    ))
    await confirm()
    push(state({ pcs: [] }))
    expect(frames.some(f => f.gone)).toBe(true)
    expect(frames.filter(f => f.gone && f.confirm)).toEqual([])
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(screen.getByTestId('pc-edit-gone')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('pc-edit-close'))
    push(state({ pcs: [pc('online')] }))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await pastHold()
    expect(sent('peer.remove')).toEqual([])
  })

  it('a refused removal shows its text in the dialog', async () => {
    daemon.answers['peer.remove'] = () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' })
    }
    await edit()
    const dialog = await confirm()
    await pastHold()
    await click(within(dialog).getByTestId('pc-remove-confirm'))
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'CONFLICT: the peer link is not running' }))
    expect(seam.closed).toBe(0)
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
    // [Remove] is off with it.
    expect(isOff(screen.getByTestId('pc-edit-remove'))).toBe(true)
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
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'INVALID_ARGUMENT: address: bad port' }))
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

describe("a Remove's wait — the panel's per-row guard", () => {
  async function confirmed() {
    await click(screen.getByTestId('pc-edit-remove'))
    await pastHold()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-confirm'))
  }

  it('no answer: the confirm closes, the dialog that sent it shows the line and offers only [Close] — [Remove] does not come back', async () => {
    daemon.answers['peer.remove'] = () => Promise.reject(new CommandDeadlineError('peer.remove', 10_000))
    await edit()
    await confirmed()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect(screen.queryByTestId('pc-edit-remove')).toBeNull()
    expect(screen.queryByTestId('pc-edit-save')).toBeNull()
    expect(screen.queryByTestId('pc-edit-gone')).toBeNull()
    expect(seam.lines).toEqual([undefined])
    await pastHold()
    expect(screen.queryByTestId('pc-edit-remove')).toBeNull()
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(1)
  })

  it('while it waits the confirm says Removing… after 1 s and only its Close closes it — Esc, the backdrop and Enter elsewhere do nothing', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.remove'] = () => answer.promise
    await edit()
    await confirmed()
    const dialog = screen.getByRole('alertdialog')
    const confirmButton = within(dialog).getByTestId('pc-remove-confirm')
    const close = within(dialog).getByTestId('pc-remove-cancel')
    expect(isOff(confirmButton)).toBe(true)
    expect(close.textContent).toBe(t('pcLink.close'))
    await advance(SHOW_AFTER_MS)
    expect(confirmButton.textContent).toBe(t('pcLink.removing'))
    fireEvent.keyDown(confirmButton, { key: 'Escape' })
    fireEvent.keyDown(confirmButton, { key: 'Enter' })
    fireEvent.keyDown(dialog, { key: 'Enter' })
    fireEvent.mouseDown(screen.getByTestId('pc-remove-overlay'), { button: 0 })
    await act(async () => {})
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    fireEvent.keyDown(close, { key: 'Enter' })
    await act(async () => {})
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sent('peer.remove')).toEqual([{ id: PC_ID }])
    await act(async () => answer.resolve(removed))
    expect(seam.closed).toBe(1)
  })

  it('Close → reopen while the first Remove waits: [Remove] is off, and on again once it settles', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.remove'] = () => answer.promise
    await edit()
    await confirmed()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-cancel'))
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(1)
    await ask({ kind: 'edit', id: PC_ID })
    expect(isOff(screen.getByTestId('pc-edit-remove'))).toBe(true)
    await click(screen.getByTestId('pc-edit-remove'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await act(async () => answer.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'the peer link is not running' }))))
    // The outcome goes to the dialog open now, and its [Remove] comes back.
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'CONFLICT: the peer link is not running' }))
    expect(isOff(screen.getByTestId('pc-edit-remove'))).toBe(false)
    expect(seam.lines).toEqual([undefined])
  })

  it('no answer with a dialog reopened during the wait: the line shows there and its [Remove] comes back', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.remove'] = () => answer.promise
    await edit()
    await confirmed()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-cancel'))
    await click(screen.getByTestId('pc-edit-close'))
    await ask({ kind: 'edit', id: PC_ID })
    await act(async () => answer.resolve(Promise.reject(new CommandDeadlineError('peer.remove', 10_000))))
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.noAnswerChange'))
    expect(isOff(screen.getByTestId('pc-edit-remove'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-edit-close'))).toBe(false)
  })

  it('a reopened dialog of a PC whose Remove waits does not say "already removed" when the push drops it — it closes on the outcome', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.remove'] = () => answer.promise
    await edit()
    await confirmed()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-cancel'))
    await click(screen.getByTestId('pc-edit-close'))
    await ask({ kind: 'edit', id: PC_ID })
    push(state({ pcs: [] }))
    expect(screen.queryByTestId('pc-edit-gone')).toBeNull()
    await act(async () => answer.resolve(removed))
    expect(seam.closed).toBe(2)
    expect(screen.queryByTestId('pc-edit-dialog')).toBeNull()
  })

  it('NOT_FOUND closes the dialog and the section line says the PC is no longer in the list — never "already removed"', async () => {
    daemon.answers['peer.remove'] = refusal('NOT_FOUND', 'no trusted PC has the ID')
    await edit()
    await confirmed()
    expect(seam.closed).toBe(1)
    expect(screen.queryByTestId('pc-edit-gone')).toBeNull()
    expect(seam.lines[seam.lines.length - 1]).toEqual({ kind: 'line', key: 'pcLink.ignoreGone' })
  })

  it.each([
    ['removed and saved', () => removed, { kind: 'done' }],
    ['removed but not saved', () => ({ ...removed, saved: false }), { kind: 'removeNotSaved' }],
    ['NOT_FOUND', refusal('NOT_FOUND', 'gone'), { kind: 'line', key: 'pcLink.ignoreGone' }],
    ['a refusal', refusal('CONFLICT', 'the peer link is not running'), { kind: 'failed', message: 'CONFLICT: the peer link is not running' }],
    ['no answer', () => Promise.reject(new CommandDeadlineError('peer.remove', 10_000)), { kind: 'line', key: 'pcLink.noAnswerChange' }],
  ] as const)('with no Edit dialog for that PC open, %s shows in the Other PCs section line', async (_name, answer, line) => {
    const pending = later<unknown>()
    daemon.answers['peer.remove'] = () => pending.promise
    await edit()
    await confirmed()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-cancel'))
    await click(screen.getByTestId('pc-edit-close'))
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await act(async () => pending.resolve(Promise.resolve().then(answer)))
    warn.mockRestore()
    expect(seam.lines).toEqual([undefined, line])
  })

  it.each([
    ['removed', () => removed],
    ['a refusal', refusal('CONFLICT', 'no')],
    ['no answer', () => Promise.reject(new CommandDeadlineError('peer.remove', 10_000))],
  ] as const)('the confirm closes on every outcome — %s', async (_name, answer) => {
    daemon.answers['peer.remove'] = answer
    await edit()
    await confirmed()
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it("the Remove outlives the dialog in the panel's wait scope, settling with its line", async () => {
    const scope = new WaitScope()
    const answer = later<unknown>()
    daemon.answers['peer.remove'] = () => answer.promise
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }), tab => <WaitScopeProvider scope={scope}>{tab}</WaitScopeProvider>)
    await confirmed()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-cancel'))
    await click(screen.getByTestId('pc-edit-close'))
    push(state({ pcs: [] }))
    const runs = scope.inFlight()
    expect(runs).toHaveLength(1)
    await act(async () => answer.resolve(Promise.reject(new CommandDeadlineError('peer.remove', 10_000))))
    await expect(runs[0]).resolves.toEqual({ outcome: 'noAnswer', label: t('pcLink.noAnswerChange') })
    expect(scope.inFlight()).toEqual([])
  })
})

describe('the focus on the dialog box', () => {
  it('a press on the dialog text gives the box the focus, and a push taking the address field away leaves it there', async () => {
    await edit(direct({ pcs: [pc('online')] }))
    const box = screen.getByRole('dialog')
    box.focus()
    push(state({ pcs: [pc('online')] }))
    expect(screen.queryByTestId('pc-edit-address')).toBeNull()
    expect(document.activeElement).toBe(box)
  })
})

describe('review fixes', () => {
  it('a refused Remove removed nothing: a removal elsewhere afterwards says "already removed"', async () => {
    daemon.answers['peer.remove'] = refusal('CONFLICT', 'the peer link is not running')
    await edit()
    await click(screen.getByTestId('pc-edit-remove'))
    await pastHold()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-confirm'))
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'CONFLICT: the peer link is not running' }))
    push(state({ pcs: [] }))
    expect(screen.getByTestId('pc-edit-gone').textContent).toBe(t('pcLink.alreadyRemoved'))
  })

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

  it('the fields are read-only once a push has dropped the PC while its Remove waits', async () => {
    daemon.answers['peer.remove'] = () => later<unknown>().promise
    await edit()
    await click(screen.getByTestId('pc-edit-remove'))
    await pastHold()
    await click(within(screen.getByRole('alertdialog')).getByTestId('pc-remove-confirm'))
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
    type(field, 'office 2')
    expect(isOff(screen.getByTestId('pc-edit-save'))).toBe(false)
    type(field, 'office ')
    fireEvent.blur(field)
    expect(field.value).toBe('office')
  })
})
