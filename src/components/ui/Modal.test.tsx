// Modal (ADR-0484) — the shared modal: the top layer and the modal stack, the cap at the area below the title row, the caller's Esc / focus policy, a
// backdrop press doing nothing (settings-ui rule 12) unless `lightDismiss` is given, the Tab trap skipping disabled controls, the
// native press inside the box, the shortcut pause, and the input guard (held after mount, window focus, visibility and on top again; button clicks — pointer and
// keyboard — and Esc dropped; released at 1000 ms; off by default; onAttention after each rearm; no focus moved by the guard itself).

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useRef, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const keys = vi.hoisted(() => ({ paused: [] as boolean[] }))
vi.mock('../../commands/keybindings', async importOriginal => ({
  ...(await importOriginal<typeof import('../../commands/keybindings')>()),
  pauseKeybindings: () => {
    keys.paused.push(true)
    return () => keys.paused.push(false)
  },
}))

import { Modal, MODAL_GUARD_MS, useModalGuard } from './Modal'
import { useModalLayer } from './modalStack'

const pressed = vi.fn()
const escape = vi.fn()
const attention = vi.fn()
const keyDown = vi.fn()

function Look() {
  return <span data-testid="look" data-held={useModalGuard() ? '' : undefined} />
}

function Dialog({
  guard,
  initialFocus,
  withEscape = true,
  children,
}: {
  guard?: boolean
  initialFocus?: RefObject<HTMLElement | null>
  withEscape?: boolean
  children?: ReactNode
}) {
  return (
    <Modal
      testId="overlay"
      labelledBy="title"
      maxWidth={420}
      guard={guard}
      initialFocus={initialFocus}
      onEscape={withEscape ? escape : undefined}
      onAttention={attention}
      onKeyDown={keyDown}
    >
      <h2 id="title">Title</h2>
      <p data-testid="text">Some text to select</p>
      <input data-testid="field" />
      <button type="button" data-testid="first" onClick={pressed}>
        First
      </button>
      <button type="button" data-testid="last" onClick={pressed}>
        Last
      </button>
      <button type="button" data-testid="off" disabled>
        Off
      </button>
      <Look />
      {children}
    </Modal>
  )
}

/** A newer modal on this window's stack. */
function Above() {
  const ref = useRef<HTMLDivElement>(null)
  useModalLayer(ref)
  return createPortal(<div ref={ref} data-testid="above" />, document.body)
}

const box = () => screen.getByRole('dialog')
const advance = async (ms: number) => {
  await act(async () => {
    vi.advanceTimersByTime(ms)
  })
}

beforeEach(() => {
  vi.useFakeTimers()
  keys.paused.length = 0
  for (const spy of [pressed, escape, attention, keyDown]) spy.mockClear()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('the top layer, the stack and the shortcut pause', () => {
  it('renders as a child of the body over an inert window, pauses shortcuts and gives both back when it closes', () => {
    const app = render(<p>app</p>).container
    const modal = render(<Dialog />)
    const overlay = screen.getByTestId('overlay')
    expect(overlay.parentElement).toBe(document.body)
    expect(app.hasAttribute('inert')).toBe(true)
    expect(overlay.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true])
    modal.unmount()
    expect(app.hasAttribute('inert')).toBe(false)
    expect(keys.paused).toEqual([true, false])
  })

  it('a newer modal goes on top and this one is inert beneath it until it closes', () => {
    render(<Dialog />)
    const above = render(<Above />)
    expect(screen.getByTestId('overlay').hasAttribute('inert')).toBe(true)
    above.unmount()
    expect(screen.getByTestId('overlay').hasAttribute('inert')).toBe(false)
  })

  it('the box is capped at the overlay — the area below the title row — with its own scroll, at the width the caller gives', () => {
    render(<Dialog />)
    expect(box().style.maxWidth).toBe('420px')
    expect(box().style.maxHeight).toBe('100%')
    expect(box().style.overflowY).toBe('auto')
  })

  // On e-ink there is no dimming and no shadow: the border, 2px there, is the only edge of the box.
  it('the box is a raised surface with the dialog border and shadow of the theme', () => {
    render(<Dialog />)
    expect(box().style.background).toBe('var(--surface-elevated)')
    expect(box().style.border).toBe('var(--dialog-border-width) solid var(--elevated-border)')
    expect(box().style.boxShadow).toBe('var(--dialog-shadow)')
  })

  // ADR-0540: jsdom lays nothing out — the numbers in the app are the GUI check's.
  it('the overlay starts below the title row and dims the row with a strip that takes no pointer; without a row it covers the window', () => {
    render(<Dialog />)
    const overlay = screen.getByTestId('overlay')
    expect([overlay.style.position, overlay.style.top, overlay.style.right, overlay.style.bottom, overlay.style.left]).toEqual([
      'fixed',
      'var(--title-row-height, 0px)',
      '0px',
      '0px',
      '0px',
    ])
    const strip = overlay.querySelector('[data-modal-row-dimming]') as HTMLElement
    expect(strip.parentElement).toBe(overlay)
    expect([strip.style.position, strip.style.bottom, strip.style.height, strip.style.pointerEvents]).toEqual([
      'absolute',
      '100%',
      'var(--title-row-height, 0px)',
      'none',
    ])
    expect(overlay.style.background).toBe('var(--scrim)')
    expect(strip.style.background).toBe(overlay.style.background)
  })

  it('the overlay stops click, context menu, mouse, pointer and key events before the tree around it', () => {
    const around = { onClick: vi.fn(), onContextMenu: vi.fn(), onMouseDown: vi.fn(), onPointerDown: vi.fn(), onKeyDown: vi.fn() }
    render(
      <div {...around}>
        <Dialog />
      </div>,
    )
    const field = screen.getByTestId('field')
    fireEvent.click(field)
    fireEvent.contextMenu(field)
    fireEvent.mouseDown(field)
    fireEvent.pointerDown(field)
    fireEvent.keyDown(field, { key: 'a' })
    for (const spy of Object.values(around)) expect(spy).not.toHaveBeenCalled()
  })
})

describe("the caller's policy", () => {
  it('the focus starts on the box by default, so Enter presses no button', () => {
    render(<Dialog />)
    expect(document.activeElement).toBe(box())
  })

  it('the focus starts on initialFocus when given', () => {
    function WithInitial() {
      const ref = useRef<HTMLInputElement>(null)
      return (
        <Dialog initialFocus={ref}>
          <input ref={ref} data-testid="initial" />
        </Dialog>
      )
    }
    render(<WithInitial />)
    expect(document.activeElement).toBe(screen.getByTestId('initial'))
  })

  it('Esc calls onEscape after onKeyDown; a key onKeyDown prevents goes no further; without onEscape Esc does nothing', () => {
    const { unmount } = render(<Dialog />)
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
    expect(keyDown).toHaveBeenCalledTimes(1)
    expect(escape).toHaveBeenCalledTimes(1)
    keyDown.mockImplementationOnce(e => e.preventDefault())
    fireEvent.keyDown(box(), { key: 'Escape' })
    expect(escape).toHaveBeenCalledTimes(1)
    unmount()
    render(<Dialog withEscape={false} />)
    expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(true)
    expect(escape).toHaveBeenCalledTimes(1)
  })

  it('a press on the backdrop does nothing — primary or right, its mousedown default and its context menu prevented, the focus kept', () => {
    render(<Dialog />)
    const field = screen.getByTestId('field')
    field.focus()
    const overlay = screen.getByTestId('overlay')
    expect(fireEvent.mouseDown(overlay, { button: 0 })).toBe(false)
    expect(fireEvent.mouseDown(overlay, { button: 2 })).toBe(false)
    expect(fireEvent.contextMenu(overlay)).toBe(false)
    fireEvent.click(overlay)
    expect([pressed, escape, keyDown, attention].map(f => f.mock.calls.length)).toEqual([0, 0, 0, 0])
    expect(screen.getByRole('dialog')).toBeTruthy()
    expect(document.activeElement).toBe(field)
  })

  it('with lightDismiss a primary press on the backdrop calls it once; a right press and a press inside the box do not', () => {
    const dismiss = vi.fn()
    render(
      <Modal testId="overlay" labelledBy="title" lightDismiss={dismiss}>
        <h2 id="title">Title</h2>
      </Modal>,
    )
    const overlay = screen.getByTestId('overlay')
    expect(fireEvent.mouseDown(overlay, { button: 2 })).toBe(false)
    fireEvent.mouseDown(screen.getByText('Title'), { button: 0 })
    expect(dismiss).not.toHaveBeenCalled()
    expect(fireEvent.mouseDown(overlay, { button: 0 })).toBe(false)
    expect(dismiss).toHaveBeenCalledTimes(1)
  })

  it('a press inside the box keeps its native default — text can be selected, a field takes the caret', () => {
    render(<Dialog />)
    expect(fireEvent.mouseDown(screen.getByTestId('text'))).toBe(true)
    expect(fireEvent.mouseDown(screen.getByTestId('field'))).toBe(true)
    expect(fireEvent.mouseDown(screen.getByTestId('first'))).toBe(true)
  })

  it('Tab stays inside the box and skips disabled, hidden and tabIndex -1 controls — from the box itself too', () => {
    render(
      <Modal testId="overlay" labelledBy="title">
        <h2 id="title">Title</h2>
        <button type="button" data-testid="first">
          First
        </button>
        <button type="button" data-testid="last">
          Last
        </button>
        <button type="button" disabled>
          Off
        </button>
        <button type="button" tabIndex={-1}>
          Out of order
        </button>
        <button type="button" hidden>
          Hidden
        </button>
      </Modal>,
    )
    const first = screen.getByTestId('first')
    const last = screen.getByTestId('last')
    last.focus()
    fireEvent.keyDown(last, { key: 'Tab' })
    expect(document.activeElement).toBe(first)
    fireEvent.keyDown(first, { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(last)
    box().focus()
    fireEvent.keyDown(box(), { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(last)
  })
})

describe('the guard', () => {
  it('is off by default — a click and Esc act at once', () => {
    render(<Dialog />)
    fireEvent.click(screen.getByTestId('first'))
    fireEvent.keyDown(box(), { key: 'Escape' })
    expect([pressed, escape].map(f => f.mock.calls.length)).toEqual([1, 1])
    expect(attention).not.toHaveBeenCalled()
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(false)
  })

  it('after mount drops button clicks (pointer and keyboard-made) and Esc before onKeyDown — until 1000 ms, not 999', async () => {
    render(<Dialog guard />)
    const first = screen.getByTestId('first')
    const drop = () => {
      expect(fireEvent.click(first)).toBe(false)
      // A keyboard-made click (Enter / Space on a focused button) is a click with no pointer.
      act(() => first.click())
      expect(fireEvent.keyDown(box(), { key: 'Escape' })).toBe(false)
      expect([pressed, escape, keyDown].map(f => f.mock.calls.length)).toEqual([0, 0, 0])
    }
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(true)
    drop()
    await advance(999)
    drop()
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(true)
    // 1000 ms after the mount.
    await advance(1)
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(false)
    fireEvent.click(first)
    act(() => first.click())
    fireEvent.keyDown(box(), { key: 'Escape' })
    expect([pressed, escape, keyDown].map(f => f.mock.calls.length)).toEqual([2, 1, 1])
  })

  it('a click on text is not a button press and is not dropped', () => {
    const text = vi.fn()
    render(
      <Dialog guard>
        <span data-testid="label" onClick={text}>
          label
        </span>
      </Dialog>,
    )
    fireEvent.click(screen.getByTestId('label'))
    expect(text).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['the window gains the focus', () => window.dispatchEvent(new Event('focus'))],
    ['the page becomes visible', () => document.dispatchEvent(new Event('visibilitychange'))],
  ])('rearms when %s — held again for the full 1000 ms, onAttention called', async (_name, happen) => {
    render(<Dialog guard />)
    await advance(MODAL_GUARD_MS)
    expect(attention).toHaveBeenCalledTimes(1)
    act(happen)
    expect(attention).toHaveBeenCalledTimes(2)
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(true)
    fireEvent.click(screen.getByTestId('first'))
    await advance(MODAL_GUARD_MS - 1)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).not.toHaveBeenCalled()
    await advance(1)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).toHaveBeenCalledTimes(1)
  })

  it('a late fire of the earlier release timer does not lift a rearmed hold — both inside one act', async () => {
    render(<Dialog guard />)
    act(() => {
      vi.advanceTimersByTime(999)
      window.dispatchEvent(new Event('focus'))
      vi.advanceTimersByTime(1)
    })
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(true)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).not.toHaveBeenCalled()
    await advance(998)
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(true)
    await advance(1)
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(false)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).toHaveBeenCalledTimes(1)
  })

  it('turned on in a mounted modal, it holds and releases after 1000 ms with no attention event', async () => {
    const { rerender } = render(<Dialog />)
    rerender(<Dialog guard />)
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(true)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).not.toHaveBeenCalled()
    await advance(1000)
    expect(screen.getByTestId('look').hasAttribute('data-held')).toBe(false)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).toHaveBeenCalledTimes(1)
  })

  it('a page that becomes hidden does not rearm it', async () => {
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden')
    render(<Dialog guard />)
    await advance(MODAL_GUARD_MS)
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'))
    })
    expect(attention).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).toHaveBeenCalledTimes(1)
    visibility.mockRestore()
  })

  it('rearms when the modal is on top again — a modal above it closed', async () => {
    render(<Dialog guard />)
    await advance(MODAL_GUARD_MS)
    const above = render(<Above />)
    await advance(MODAL_GUARD_MS)
    expect(attention).toHaveBeenCalledTimes(1)
    above.unmount()
    expect(attention).toHaveBeenCalledTimes(2)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).not.toHaveBeenCalled()
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).toHaveBeenCalledTimes(1)
  })

  it('acts only on its own buttons — a modal opened as its React child is clickable at once', () => {
    const child = vi.fn()
    const { rerender } = render(<Dialog guard />)
    rerender(
      <Dialog guard>
        <Modal testId="child" labelledBy="child-title">
          <h2 id="child-title">Child</h2>
          <button type="button" data-testid="child-button" onClick={child}>
            Child
          </button>
        </Modal>
      </Dialog>,
    )
    fireEvent.click(screen.getByTestId('child-button'))
    expect(child).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByTestId('first'))
    expect(pressed).not.toHaveBeenCalled()
  })

  it('moves no focus itself — onAttention places it', async () => {
    render(<Dialog guard />)
    await advance(MODAL_GUARD_MS)
    const field = screen.getByTestId('field')
    field.focus()
    act(() => {
      window.dispatchEvent(new Event('focus'))
    })
    expect(attention).toHaveBeenCalledTimes(2)
    expect(document.activeElement).toBe(field)
  })

  it('onAttention is not called without the guard', () => {
    render(<Dialog />)
    act(() => {
      window.dispatchEvent(new Event('focus'))
    })
    expect(attention).not.toHaveBeenCalled()
  })
})
