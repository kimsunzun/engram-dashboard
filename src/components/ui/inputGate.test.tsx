// The input gate of `Modal` (ADR-0547, ui-rules R24): which presses reach a dialog, and when its one second counts. The shell's word on the window is
// faked at Tauri's window API; the clock is the test's.
// jsdom presses no button on Enter or Space, so a held key is measured by what a browser goes by: `defaultPrevented` of its keydown and keyup.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useContext, useRef, type ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({ present: false, visible: true, minimized: false, answer: null as null | (() => Promise<never>) }))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => {
    if (!shell.present) throw new TypeError('no __TAURI_INTERNALS__')
    return { isVisible: async () => (shell.answer ? shell.answer() : shell.visible), isMinimized: async () => shell.minimized }
  },
}))

import { Button } from './Button'
import { Modal, MODAL_GUARD_MS, type ModalProps } from './Modal'
import { mayTakeFocus } from './modalStack'
import { PressHoldContext } from './pressHold'

const pressed = vi.fn()
const escape = vi.fn()

function Dialog({ id = 'a', children, ...modal }: { id?: string; children?: ReactNode } & Partial<ModalProps>) {
  const first = useRef<HTMLButtonElement>(null)
  return (
    <Modal testId={`${id}-overlay`} labelledBy={`${id}-title`} onEscape={escape} initialFocus={first} {...modal}>
      <h2 id={`${id}-title`}>{id}</h2>
      <input data-testid={`${id}-field`} />
      <Button ref={first} testId={`${id}-button`} onClick={() => pressed(id)}>
        Allow
      </Button>
      {children}
    </Modal>
  )
}

const button = (id = 'a') => screen.getByTestId(`${id}-button`)
const box = (id = 'a') => screen.getByRole('dialog', { name: id, hidden: true })
const held = (id = 'a') => button(id).getAttribute('aria-disabled') === 'true'
/** Runs what is due within `ms`, and first what already is: React draws only at the end of an `act`, so a word of the shell counts from the next one. */
const advance = async (ms: number) => {
  await act(async () => void (await vi.advanceTimersByTimeAsync(0)))
  await act(async () => void (await vi.advanceTimersByTimeAsync(ms)))
}
const down = (el: HTMLElement, detail = 1) => fireEvent.mouseDown(el, { button: 0, detail })
/** The rest of a mouse press, after its mousedown. */
const release = (el: HTMLElement, detail = 1) => {
  fireEvent.mouseUp(el, { button: 0, detail })
  return fireEvent.click(el, { button: 0, detail })
}
const press = (el: HTMLElement, detail = 1) => {
  down(el, detail)
  return release(el, detail)
}
const esc = (el: HTMLElement, repeat = false) => fireEvent.keyDown(el, { key: 'Escape', repeat })
/** How often the button and Esc acted. */
const acted = () => [pressed.mock.calls.length, escape.mock.calls.length]
const windowEvents = () =>
  act(() => {
    for (const type of ['blur', 'focus', 'resize']) window.dispatchEvent(new Event(type))
    document.dispatchEvent(new Event('visibilitychange'))
    box().dispatchEvent(new Event('scroll'))
  })

beforeEach(() => {
  vi.useFakeTimers()
  Object.assign(shell, { present: false, visible: true, minimized: false, answer: null })
  pressed.mockClear()
  escape.mockClear()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('a dialog the person opened', () => {
  it('is never held: the first press acts, also right after the window got the focus, was resized or scrolled', () => {
    render(<Dialog />)
    expect(held()).toBe(false)
    press(button())
    windowEvents()
    expect(held()).toBe(false)
    press(button())
    esc(button())
    expect(acted()).toEqual([2, 1])
  })
})

describe('a question that came up by itself', () => {
  it('refuses a click, a click made by the keyboard, and Esc until 1000 ms, not 999 — then the first press acts', async () => {
    render(<Dialog appearedByItself />)
    const refused = () => {
      expect(press(button())).toBe(false)
      act(() => button().click())
      expect(esc(button())).toBe(false)
      expect(fireEvent.keyDown(button(), { key: 'Enter' })).toBe(false)
      expect(acted()).toEqual([0, 0])
      expect(held()).toBe(true)
    }
    refused()
    await advance(MODAL_GUARD_MS - 1)
    refused()
    fireEvent.keyUp(button(), { key: 'Escape' })
    await advance(1)
    expect(held()).toBe(false)
    press(button())
    act(() => button().click())
    esc(button())
    expect(acted()).toEqual([2, 1])
  })

  it('is held once: nothing the window or the page does starts the second again', async () => {
    const { rerender } = render(<Dialog appearedByItself questionKey="q" />)
    await advance(MODAL_GUARD_MS / 2)
    windowEvents()
    await advance(MODAL_GUARD_MS / 2)
    expect(held()).toBe(false)
    windowEvents()
    rerender(
      <Dialog appearedByItself questionKey="q">
        <p>a new line</p>
      </Dialog>,
    )
    expect(held()).toBe(false)
    press(button())
    expect(acted()).toEqual([1, 0])
  })

  it('lets a Space be typed into a field meanwhile, but no Enter', () => {
    render(<Dialog appearedByItself />)
    const field = screen.getByTestId('a-field')
    expect(fireEvent.keyDown(field, { key: ' ' })).toBe(true)
    expect(fireEvent.keyUp(field, { key: ' ' })).toBe(true)
    expect(fireEvent.keyDown(field, { key: 'Enter' })).toBe(false)
  })
})

describe('the second counts only while the question can be read', () => {
  it.each([
    ['minimized', { minimized: true }, { minimized: false }],
    ['hidden to the tray', { visible: false }, { visible: true }],
  ])('a window %s does not use it up; once it is back — also with no event — the whole second runs', async (_name, away, back) => {
    Object.assign(shell, { present: true }, away)
    render(<Dialog appearedByItself />)
    await advance(MODAL_GUARD_MS * 5)
    press(button())
    esc(button())
    expect(acted()).toEqual([0, 0])
    Object.assign(shell, back)
    // The next time it is asked, at the latest.
    await advance(500)
    await advance(MODAL_GUARD_MS - 1)
    press(button())
    expect(acted()).toEqual([0, 0])
    await advance(1)
    press(button())
    expect(acted()).toEqual([1, 0])
  })

  it('it starts at the window focus when that comes first', async () => {
    Object.assign(shell, { present: true, minimized: true })
    render(<Dialog appearedByItself />)
    await advance(MODAL_GUARD_MS + 100)
    shell.minimized = false
    act(() => void window.dispatchEvent(new Event('focus')))
    await advance(MODAL_GUARD_MS)
    expect(held()).toBe(false)
  })

  it('a window minimized during the second stops it there, and it goes on where it stood', async () => {
    shell.present = true
    render(<Dialog appearedByItself />)
    await advance(400)
    shell.minimized = true
    act(() => void window.dispatchEvent(new Event('blur')))
    await advance(MODAL_GUARD_MS * 3)
    expect(held()).toBe(true)
    shell.minimized = false
    act(() => void window.dispatchEvent(new Event('focus')))
    await advance(599)
    expect(held()).toBe(true)
    await advance(1)
    expect(held()).toBe(false)
  })

  it('a page that says it is hidden is believed, whatever the shell says', async () => {
    shell.present = true
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden')
    render(<Dialog appearedByItself />)
    await advance(MODAL_GUARD_MS * 2)
    expect(held()).toBe(true)
    visibility.mockReturnValue('visible')
    act(() => void document.dispatchEvent(new Event('visibilitychange')))
    await advance(MODAL_GUARD_MS)
    expect(held()).toBe(false)
  })

  it('no answer from the shell keeps it held; a refusal leaves the word of the page, so the question can be answered', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    Object.assign(shell, { present: true, answer: () => new Promise<never>(() => {}) })
    render(<Dialog appearedByItself />)
    await advance(MODAL_GUARD_MS * 3)
    expect(held()).toBe(true)
    shell.answer = () => Promise.reject(new Error('not allowed'))
    await advance(500)
    await advance(MODAL_GUARD_MS)
    expect(held()).toBe(false)
    expect(warn).toHaveBeenCalled()
  })

  it('a question covered by another modal does not use it up: what is left runs once it is on top', async () => {
    const both = (above: boolean) => (
      <>
        <Dialog appearedByItself />
        {above && <Dialog id="b" />}
      </>
    )
    const { rerender } = render(both(false))
    await advance(300)
    rerender(both(true))
    await advance(MODAL_GUARD_MS * 3)
    rerender(both(false))
    press(button())
    await advance(699)
    press(button())
    expect(acted()).toEqual([0, 0])
    await advance(1)
    press(button())
    expect(acted()).toEqual([1, 0])
  })
})

describe('a press or key that began inside the second', () => {
  it('a mouse press begun in it does nothing when released after it; the next press acts', async () => {
    render(<Dialog appearedByItself />)
    await advance(MODAL_GUARD_MS - 100)
    down(button())
    await advance(200)
    expect(held()).toBe(false)
    expect(release(button())).toBe(false)
    expect(acted()).toEqual([0, 0])
    press(button())
    expect(acted()).toEqual([1, 0])
  })

  it('a mouse press begun before the dialog was there does nothing either', async () => {
    render(<Dialog appearedByItself />)
    await advance(MODAL_GUARD_MS)
    expect(release(button())).toBe(false)
    expect(acted()).toEqual([0, 0])
  })

  it('Space, Enter and Esc held down from before the end of the second do nothing after it; pressed anew they act', async () => {
    render(<Dialog appearedByItself />)
    await advance(MODAL_GUARD_MS - 100)
    for (const key of [' ', 'Enter', 'Escape']) expect(fireEvent.keyDown(button(), { key })).toBe(false)
    await advance(200)
    for (const key of [' ', 'Enter', 'Escape']) expect(fireEvent.keyDown(button(), { key, repeat: true })).toBe(false)
    // The release of Space is what presses a button.
    expect(fireEvent.keyUp(button(), { key: ' ' })).toBe(false)
    expect(acted()).toEqual([0, 0])
    for (const key of [' ', 'Enter']) {
      expect(fireEvent.keyDown(button(), { key })).toBe(true)
      expect(fireEvent.keyUp(button(), { key })).toBe(true)
    }
    esc(button())
    expect(acted()).toEqual([0, 1])
  })
})

describe('a new question in a dialog that stays mounted', () => {
  it('is held from the render that shows it, for a second of its own — a return to an earlier key too', async () => {
    const looks: [string, boolean][] = []
    function Look({ k }: { k: string }) {
      looks.push([k, useContext(PressHoldContext)])
      return null
    }
    const ask = (k: string) => (
      <Dialog questionKey={k}>
        <Look k={k} />
      </Dialog>
    )
    const { rerender } = render(ask('1'))
    expect(held()).toBe(false)
    for (const k of ['2', '1']) {
      looks.length = 0
      rerender(ask(k))
      expect(looks[0]).toEqual([k, true])
      press(button())
      esc(button())
      await advance(MODAL_GUARD_MS - 1)
      press(button())
      expect(acted()).toEqual([0, 0])
      await advance(1)
      expect(held()).toBe(false)
    }
    press(button())
    expect(acted()).toEqual([1, 0])
  })

  it('a press begun on the question before does nothing, however late it is released', async () => {
    const { rerender } = render(<Dialog questionKey="1" />)
    down(button())
    fireEvent.keyDown(button(), { key: 'Escape', repeat: false })
    escape.mockClear()
    rerender(<Dialog questionKey="2" />)
    await advance(MODAL_GUARD_MS)
    expect(release(button())).toBe(false)
    expect(esc(button(), true)).toBe(false)
    expect(acted()).toEqual([0, 0])
  })

  it('puts the focus where it starts, not on the button that answered the question before', () => {
    const other = <button data-testid="other" />
    const { rerender } = render(<Dialog questionKey="1">{other}</Dialog>)
    screen.getByTestId('other').focus()
    rerender(<Dialog questionKey="2">{other}</Dialog>)
    expect(document.activeElement).toBe(button())
  })
})

describe('a dialog that comes right after another one, with nothing passed', () => {
  it('is held when a modal closed less than a second before, and not after that', async () => {
    render(<Dialog />)
    cleanup()
    await advance(MODAL_GUARD_MS - 1)
    render(<Dialog id="b" />)
    press(button('b'))
    esc(button('b'))
    expect(acted()).toEqual([0, 0])
    await advance(MODAL_GUARD_MS)
    press(button('b'))
    expect(acted()).toEqual([1, 0])
    cleanup()
    await advance(MODAL_GUARD_MS)
    render(<Dialog id="c" />)
    press(button('c'))
    expect(acted()).toEqual([2, 0])
  })

  it('is held when it takes the place of another in one render, and when it comes up over one', async () => {
    const { rerender } = render(<Dialog key="a" />)
    rerender(<Dialog key="b" id="b" />)
    expect(held('b')).toBe(true)
    await advance(MODAL_GUARD_MS)
    expect(held('b')).toBe(false)
    rerender(
      <Dialog key="b" id="b">
        <Dialog id="c" />
      </Dialog>,
    )
    // A modal rendered as a child of another: its presses pass the outer one's gate, which is not theirs.
    expect(held('c')).toBe(true)
    await advance(MODAL_GUARD_MS)
    press(button('c'))
    expect(pressed.mock.calls).toEqual([['c']])
  })
})

describe('a dialog on top again', () => {
  const both = (above: boolean) => (
    <>
      <Dialog appearedByItself />
      {above && <Dialog id="b" />}
    </>
  )
  const resurface = async () => {
    const { rerender } = render(both(false))
    await advance(MODAL_GUARD_MS)
    rerender(both(true))
    await advance(MODAL_GUARD_MS)
    press(button('b'))
    pressed.mockClear()
    rerender(both(false))
  }

  it('is not held again, but the second and third click of a multi-click begun on the upper one do nothing', async () => {
    await resurface()
    expect(held()).toBe(false)
    expect(press(button(), 2)).toBe(false)
    expect(press(button(), 3)).toBe(false)
    expect(acted()).toEqual([0, 0])
    press(button(), 1)
    // Its own double click is its own.
    press(button(), 2)
    expect(acted()).toEqual([2, 0])
  })

  it('a key held down since the upper one answers nothing; pressed anew it does', async () => {
    await resurface()
    expect(esc(box(), true)).toBe(false)
    expect(acted()).toEqual([0, 0])
    fireEvent.keyUp(box(), { key: 'Escape' })
    esc(box())
    expect(acted()).toEqual([0, 1])
  })
})

describe('the focus of a question that came up by itself', () => {
  it('is on the box, whatever initialFocus says — when it appears, when its question changes and when it is on top again', async () => {
    const both = (above: boolean, k = '1') => (
      <>
        <Dialog appearedByItself questionKey={k} />
        {above && <Dialog id="b" />}
      </>
    )
    const { rerender } = render(both(false))
    expect(document.activeElement).toBe(box())
    button().focus()
    rerender(both(true))
    expect(document.activeElement).toBe(button('b'))
    // It changes under the upper one: the focus stays there.
    rerender(both(true, '2'))
    expect(document.activeElement).toBe(button('b'))
    rerender(both(false, '2'))
    expect(document.activeElement).toBe(box())
    // What closed over it may not hand the focus to its button.
    expect([mayTakeFocus(button()), mayTakeFocus(box())]).toEqual([false, true])
    button().focus()
    rerender(both(false, '3'))
    expect(document.activeElement).toBe(box())
  })

  it('a dialog the person opened starts on initialFocus', () => {
    render(<Dialog />)
    expect(document.activeElement).toBe(button())
  })
})
