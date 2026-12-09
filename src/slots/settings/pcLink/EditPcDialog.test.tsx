// EditPcDialog (ADR-0463, PRD R6a) — through the tab's seam over the real peer store and the real `peers.*` commands; only the daemon
// call is a fake. Measures: rename and address saved only when changed and only as shown, the remove confirm (Cancel by default, Enter
// cancels, only its [Remove] removes), a refusal in the dialog, the draft rule and a PC removed elsewhere.

import { act, cleanup, fireEvent, screen, within } from '@testing-library/react'
import { useLayoutEffect } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import { BusCommandError } from '../../../api/agentClient'
import '../../../commands/peerCommands' // side-effect: peers.* registration
import { t } from '../../../i18n'
import { usePeerStore } from '../../../store/peerStore'
import { groupId } from './peerUi'
import { click, daemon, isOff, later, open, pastHold, PC_ID, pc, push, seam, state, type } from './testing/dialogFixtures'

const NOW = Date.UTC(2026, 11, 8, 12, 0, 0)
const sent = (name: string) => daemon.sent(client.peerCommand, name)
const removed = { id: PC_ID, name: 'office', saved: true, message: 'm' }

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

  it('while a save is on its way, Esc, the backdrop and [Close] do not close it — the refusal then shows', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.edit'] = () => answer.promise
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'home')
    await click(screen.getByTestId('pc-edit-save'))
    fireEvent.keyDown(screen.getByTestId('pc-edit-name'), { key: 'Escape' })
    fireEvent.mouseDown(screen.getByTestId('pc-edit-overlay'), { button: 0 })
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(0)
    await act(async () => answer.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'name used' }))))
    expect(screen.getByRole('status').textContent).toBe(t('peers.failed', { message: 'CONFLICT: name used' }))
    await click(screen.getByTestId('pc-edit-close'))
    expect(seam.closed).toBe(1)
  })

  it('a typed name over a name changed elsewhere goes — the field shows the new name, nothing to save', async () => {
    await edit()
    type(screen.getByTestId('pc-edit-name'), 'mine')
    push(state({ pcs: [pc('online', { name: 'theirs' })] }))
    expect((screen.getByTestId('pc-edit-name') as HTMLInputElement).value).toBe('theirs')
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

  it('removed but not saved stays with the restart warning and only [Close] — not dismissed while the removal is on its way', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.remove'] = () => {
      daemon.listed = state({ pcs: [] })
      return answer.promise
    }
    await edit()
    const dialog = await confirm()
    await pastHold()
    await click(within(dialog).getByTestId('pc-remove-confirm'))
    push(state({ pcs: [] }))
    fireEvent.keyDown(screen.getByTestId('pc-edit-name'), { key: 'Escape' })
    fireEvent.mouseDown(screen.getByTestId('pc-edit-overlay'), { button: 0 })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    await act(async () => answer.resolve({ ...removed, saved: false }))
    expect(screen.getByTestId('pc-edit-not-saved').textContent).toBe(t('pcLink.removeNotSaved'))
    expect(screen.queryByTestId('pc-edit-gone')).toBeNull()
    expect(screen.queryByTestId('pc-edit-save')).toBeNull()
    expect(seam.closed).toBe(0)
    // The focus left with [Remove]: it is on [Close], and Esc from there closes.
    expect(document.activeElement).toBe(screen.getByTestId('pc-edit-close'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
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
