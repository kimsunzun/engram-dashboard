// The modal rules of the PC connection tab's dialogs (the shared `Modal`, guard off) as the add and edit dialogs and the remove confirm keep them:
// a portal in the window's top layer on this window's modal stack (the rest inert, a confirm making the dialog beneath it inert), the
// shortcut pause taken and released, the overlay stopping events before the slot, a backdrop press doing nothing (settings-ui rule 12),
// Tab kept inside and the focus given back to the opener.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { useRef, type ReactElement } from 'react'
import { createPortal } from 'react-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

// Each modal pauses the shortcut dispatcher while it is open.
const keys = vi.hoisted(() => ({ paused: [] as boolean[] }))
vi.mock('../../../commands/keybindings', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../commands/keybindings')>()),
  pauseKeybindings: () => {
    keys.paused.push(true)
    return () => keys.paused.push(false)
  },
}))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { useModalLayer } from '../../../components/ui/modalStack'
import { CONNECT_WAIT_MS } from './AddPcDialog'
import { ask, click, daemon, isOff, open, pastHold, PC_ID, pc, push, seam, state } from './testing/dialogFixtures'

const NOW = Date.UTC(2026, 11, 8, 12, 0, 0)
const sent = (name: string) => daemon.sent(client.peerCommand, name)
const addAnswer = { outcome: 'applied', request: null, message: 'm', entry: 'e1' }

/** The slot around the tab, as `LayoutLeaf` listens: a portal's events bubble up the React tree to it. */
const slot = {
  onClick: vi.fn(),
  onContextMenu: vi.fn(),
  onMouseDown: vi.fn(),
  onPointerDown: vi.fn(),
  onKeyDown: vi.fn(),
}
const inSlot = (tab: ReactElement) => (
  <div data-testid="slot" {...slot}>
    <button type="button" data-testid="opener">
      Add PC
    </button>
    {tab}
  </div>
)

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
  keys.paused.length = 0
  for (const spy of Object.values(slot)) spy.mockClear()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('the top layer and the modal stack', () => {
  it.each([
    ['add', { kind: 'add' } as const, 'pc-add-overlay'],
    ['edit', { kind: 'edit', id: PC_ID } as const, 'pc-edit-overlay'],
  ])('the %s dialog renders as a child of the body; the window behind is inert and shortcuts paused until it closes', async (_name, request, overlayId) => {
    await open(request, state({ pcs: [pc('online')] }), inSlot)
    const overlay = screen.getByTestId(overlayId)
    expect(overlay.parentElement).toBe(document.body)
    const behind = screen.getByTestId('slot').closest('body > *') as HTMLElement
    expect(behind.hasAttribute('inert')).toBe(true)
    expect(overlay.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true])
    await ask(null)
    expect(behind.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true, false])
  })

  it('the remove confirm goes on top: the edit dialog is inert beneath it with its own pause, and active again after', async () => {
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }))
    const editOverlay = screen.getByTestId('pc-edit-overlay')
    await click(screen.getByTestId('pc-edit-remove'))
    const confirm = screen.getByTestId('pc-remove-overlay')
    expect(editOverlay.hasAttribute('inert')).toBe(true)
    expect(confirm.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true, true])
    fireEvent.keyDown(within(confirm).getByTestId('pc-remove-cancel'), { key: 'Escape' })
    await act(async () => {})
    expect(screen.queryByTestId('pc-remove-overlay')).toBeNull()
    expect(editOverlay.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true, true, false])
    // Esc in the confirm closed only the confirm.
    expect(screen.getByTestId('pc-edit-overlay')).toBeTruthy()
  })

  it('the focus goes back to the button that opened the dialog when it closes', async () => {
    await open(null, state(), inSlot)
    // The opener has the focus when the tab asks — as after a click on it.
    screen.getByTestId('opener').focus()
    await ask({ kind: 'add' })
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-id'))
    fireEvent.keyDown(screen.getByTestId('pc-add-id'), { key: 'Escape' })
    await act(async () => {})
    expect(screen.queryByTestId('pc-add-overlay')).toBeNull()
    expect(document.activeElement).toBe(screen.getByTestId('opener'))
  })
})

describe('on top again', () => {
  /** A newer modal on this window's stack — main's approval popup, as far as the stack can tell. */
  function Above() {
    const ref = useRef<HTMLDivElement>(null)
    useModalLayer(ref)
    return createPortal(
      <div ref={ref} data-testid="above">
        <button type="button" data-testid="above-button">
          Allow
        </button>
      </div>,
      document.body,
    )
  }

  async function aboveOpensAndCloses() {
    const above = render(<Above />)
    await act(async () => {})
    above.unmount()
    await act(async () => {})
  }

  it('[Add] waits out the hold again when a modal above the add dialog closes', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    await aboveOpensAndCloses()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([])
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(1)
  })

  it('a phase change under a modal above puts the focus on the new lead button once the dialog is on top again — Esc works', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    const above = render(<Above />)
    await act(async () => {})
    screen.getByTestId('above-button').focus()
    await act(async () => {
      vi.advanceTimersByTime(CONNECT_WAIT_MS)
    })
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
    // Inert beneath the modal above, the dialog does not take the focus.
    expect(document.activeElement).toBe(screen.getByTestId('above-button'))
    above.unmount()
    await act(async () => {})
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-retry'))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  it('the edit dialog ended under a modal above puts the focus on [Close] once it is on top again', async () => {
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }))
    const above = render(<Above />)
    await act(async () => {})
    screen.getByTestId('above-button').focus()
    push(state({ pcs: [] }))
    expect(screen.getByTestId('pc-edit-gone')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('above-button'))
    above.unmount()
    await act(async () => {})
    expect(document.activeElement).toBe(screen.getByTestId('pc-edit-close'))
  })

  it("a confirm's acting button waits out the hold again when a modal above it closes", async () => {
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }))
    await click(screen.getByTestId('pc-edit-remove'))
    await pastHold()
    expect(isOff(screen.getByTestId('pc-remove-confirm'))).toBe(false)
    await aboveOpensAndCloses()
    expect(isOff(screen.getByTestId('pc-remove-confirm'))).toBe(true)
    await click(screen.getByTestId('pc-remove-confirm'))
    expect(sent('peer.remove')).toEqual([])
  })
})

describe('the window comes to the front', () => {
  it.each([
    ['the window gains the focus', () => window.dispatchEvent(new Event('focus'))],
    ['the window is resized', () => window.dispatchEvent(new Event('resize'))],
    ['the page becomes visible', () => document.dispatchEvent(new Event('visibilitychange'))],
  ])("a confirm's acting button waits out the hold again when %s", async (_name, happen) => {
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }))
    await click(screen.getByTestId('pc-edit-remove'))
    await pastHold()
    expect(isOff(screen.getByTestId('pc-remove-confirm'))).toBe(false)
    act(happen)
    expect(isOff(screen.getByTestId('pc-remove-confirm'))).toBe(true)
    await click(screen.getByTestId('pc-remove-confirm'))
    expect(sent('peer.remove')).toEqual([])
  })
})

describe('events and keys', () => {
  it('the overlay stops click, context menu, mouse, pointer and key events before the slot', async () => {
    await open({ kind: 'add' }, state(), inSlot)
    const field = screen.getByTestId('pc-add-id')
    fireEvent.click(field)
    fireEvent.contextMenu(field)
    fireEvent.mouseDown(field)
    fireEvent.pointerDown(field)
    fireEvent.keyDown(field, { key: 'a' })
    for (const spy of Object.values(slot)) expect(spy).not.toHaveBeenCalled()
  })

  it('a press on the dialog text keeps its default (text can be selected); the box takes the focus, and Esc and Tab still work', async () => {
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }))
    const id = screen.getByTestId('pc-edit-id')
    expect(fireEvent.mouseDown(id)).toBe(true)
    // The browser's default: the focus goes to the nearest focusable ancestor — the dialog box.
    const box = id.closest<HTMLElement>('[tabindex]')!
    expect(box).toBe(screen.getByRole('dialog'))
    box.focus()
    fireEvent.keyDown(box, { key: 'Tab', shiftKey: true })
    expect(screen.getByRole('dialog').contains(document.activeElement)).toBe(true)
    expect(document.activeElement).not.toBe(box)
    box.focus()
    fireEvent.keyDown(box, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  it('Tab stays inside the dialog', async () => {
    await open({ kind: 'add' }, state())
    const dialog = screen.getByRole('dialog')
    const focusable = dialog.querySelectorAll<HTMLElement>('button, input')
    const first = focusable[0]
    const last = focusable[focusable.length - 1]
    last.focus()
    fireEvent.keyDown(last, { key: 'Tab' })
    expect(document.activeElement).toBe(first)
    fireEvent.keyDown(first, { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(last)
  })
})

describe('the backdrop', () => {
  it.each([
    ['add', { kind: 'add' } as const, 'pc-add-overlay'],
    ['edit', { kind: 'edit', id: PC_ID } as const, 'pc-edit-overlay'],
  ])('a press on the backdrop of the %s dialog does nothing — primary or right, its default prevented, the dialog stays open', async (_n, request, overlayId) => {
    await open(request, state({ pcs: [pc('online')] }))
    expect(fireEvent.mouseDown(screen.getByTestId(overlayId), { button: 2 })).toBe(false)
    expect(fireEvent.mouseDown(screen.getByTestId(overlayId), { button: 0 })).toBe(false)
    await act(async () => {})
    expect(seam.closed).toBe(0)
    expect(screen.getByTestId(overlayId)).toBeTruthy()
  })

  it("a press on the backdrop of the edit dialog's remove confirm does nothing — the confirm stays and nothing is sent", async () => {
    await open({ kind: 'edit', id: PC_ID }, state({ pcs: [pc('online')] }))
    await click(screen.getByTestId('pc-edit-remove'))
    expect(fireEvent.mouseDown(screen.getByTestId('pc-remove-overlay'), { button: 0 })).toBe(false)
    await act(async () => {})
    expect(screen.getByTestId('pc-remove-overlay')).toBeTruthy()
    expect(seam.closed).toBe(0)
    expect(sent('peer.remove')).toEqual([])
  })

  it('while the add dialog waits for the new PC, a backdrop press and Esc do nothing — nothing is removed', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, state())
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(fireEvent.mouseDown(screen.getByTestId('pc-add-overlay'), { button: 0 })).toBe(false)
    fireEvent.keyDown(screen.getByTestId('pc-add-id'), { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    expect(sent('peer.remove')).toEqual([])
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
  })
})
