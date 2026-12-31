import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { Layers } from 'lucide-react'
import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: async () => undefined }))
interface Target {
  kind: string
  label: string
}
const listeners = vi.hoisted(() => new Map<string, { handler: (e: { payload: unknown }) => void; target?: Target }>())
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void, options?: { target?: Target }) => {
    listeners.set(event, { handler, target: options?.target })
    return () => listeners.delete(event)
  },
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'light-1' }) }))
vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { ConfirmDialog } from '../ui/ConfirmDialog'
import { TITLE_ROW_HEIGHT_VAR } from '../ui/modalStack'
import { LightWindowContext } from './lightWindow'
import LightWindowFrame from './LightWindowFrame'

const close = vi.fn()

function Window({ children }: { children?: ReactNode }) {
  const contentRef = useRef<HTMLDivElement>(null)
  return (
    <LightWindowContext value={{ close, hold: () => {} }}>
      <LightWindowFrame icon={Layers} title="Presets - reviewer" contentRef={contentRef} className="content">
        {children}
      </LightWindowFrame>
    </LightWindowContext>
  )
}

const content = () => document.querySelector<HTMLElement>('.content')
const row = () => screen.getByTestId('light-title-row')
const x = () => screen.getByRole('button', { name: 'Close window' })

afterEach(() => {
  cleanup()
  close.mockReset()
  vi.restoreAllMocks()
})

describe('LightWindowFrame', () => {
  // ADR-0599
  it('dims its row while the window has not the focus, by the events Tauri sends this window', async () => {
    const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(true)
    const { unmount } = render(<Window />)
    await act(async () => {})
    expect(row().dataset.windowActive).toBe('true')
    const tell = (event: string) => act(() => listeners.get(event)!.handler({ payload: null }))
    // Tauri sends them to a target of this kind only.
    for (const event of ['tauri://focus', 'tauri://blur']) expect(listeners.get(event)!.target).toEqual({ kind: 'Window', label: 'light-1' })
    tell('tauri://blur')
    expect(row().dataset.windowActive).toBe('false')
    tell('tauri://focus')
    expect(row().dataset.windowActive).toBe('true')
    unmount()
    await act(async () => {})
    expect([...listeners.keys()]).toEqual([])

    // Opened behind another window it is told nothing.
    hasFocus.mockReturnValue(false)
    render(<Window />)
    await act(async () => {})
    expect(row().dataset.windowActive).toBe('false')
  })

  it('has a title row with the title and ×, which moves the window; the content does not', () => {
    render(<Window>text</Window>)
    const row = screen.getByTestId('light-title-row')
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Presets - reviewer')
    // The mark counts on the pressed element only (`dragRegion.ts`): the row's empty part and the title.
    expect(row.hasAttribute('data-tauri-drag-region')).toBe(true)
    expect(screen.getByRole('heading', { level: 1 }).hasAttribute('data-tauri-drag-region')).toBe(true)
    expect(x().hasAttribute('data-tauri-drag-region')).toBe(false)
    expect(content()!.closest('[data-tauri-drag-region]')).toBeNull()
    fireEvent.click(x())
    expect(close).toHaveBeenCalledTimes(1)
  })

  it('puts the first focus into the content, never on <body>, and leaves it to a content that takes it', () => {
    const { unmount } = render(<Window />)
    expect(document.activeElement).toBe(content())
    unmount()

    function Takes() {
      const ref = useRef<HTMLInputElement>(null)
      useLayoutEffect(() => ref.current?.focus(), [])
      return <input ref={ref} aria-label="own" />
    }
    render(
      <Window>
        <Takes />
      </Window>,
    )
    expect(document.activeElement).toBe(screen.getByLabelText('own'))
  })

  it('closes on Esc after the control that uses it had its turn', () => {
    let open = true
    render(
      <Window>
        <input
          aria-label="field"
          onKeyDown={e => {
            if (e.key !== 'Escape' || !open) return
            open = false
            e.stopPropagation()
          }}
        />
      </Window>,
    )
    const field = screen.getByLabelText('field')
    fireEvent.keyDown(field, { key: 'Escape' })
    expect(close).not.toHaveBeenCalled()
    fireEvent.keyDown(field, { key: 'Escape' })
    expect(close).toHaveBeenCalledTimes(1)
  })

  // A second request closes without waiting for the edits.
  it('takes a double-clicked × or a held Esc once, and an Esc of an IME composition not at all', () => {
    render(<Window />)
    fireEvent.click(x(), { detail: 1 })
    fireEvent.click(x(), { detail: 2 })
    expect(close).toHaveBeenCalledTimes(1)
    close.mockReset()
    fireEvent.keyDown(window, { key: 'Escape', isComposing: true })
    expect(close).not.toHaveBeenCalled()
    fireEvent.keyDown(window, { key: 'Escape' })
    fireEvent.keyDown(window, { key: 'Escape', repeat: true })
    expect(close).toHaveBeenCalledTimes(1)
  })

  // The browser presses a focused button at every Enter keydown that is not prevented; jsdom does not, so the prevention is what is read.
  it('takes an Enter held on × once', () => {
    render(<Window />)
    expect(fireEvent.keyDown(x(), { key: 'Enter' }), 'the first press goes through').toBe(true)
    expect(fireEvent.keyDown(x(), { key: 'Enter', repeat: true })).toBe(false)
  })

  it('a press elsewhere or a lost focus closes nothing', () => {
    render(<Window />)
    fireEvent.mouseDown(document.body)
    fireEvent.pointerDown(document.body)
    fireEvent.blur(window)
    expect(close).not.toHaveBeenCalled()
  })

  // WebView2's own menu offers Reload; `fireEvent` answers false when the default was prevented.
  it("keeps the browser's menu off everything but text fields and selected text, in a popover outside the root too", () => {
    const own = vi.fn()
    render(
      <Window>
        <span>plain</span>
        <input aria-label="field" />
        <textarea aria-label="area" />
        <input type="checkbox" aria-label="check" />
        <div data-testid="row" onContextMenu={own} />
        {createPortal(<div data-testid="popover" onContextMenu={e => e.stopPropagation()} />, document.body)}
      </Window>,
    )
    const plain = screen.getByText('plain')
    for (const el of [plain, content()!, screen.getByTestId('light-title-row'), screen.getByLabelText('check'), screen.getByTestId('popover')])
      expect(fireEvent.contextMenu(el, { clientX: 15, clientY: 15 })).toBe(false)
    fireEvent.contextMenu(screen.getByTestId('row'))
    expect(own, "the content's own menu still opens").toHaveBeenCalledTimes(1)
    for (const name of ['field', 'area']) expect(fireEvent.contextMenu(screen.getByLabelText(name))).toBe(true)

    // jsdom lays nothing out: the selected text stands at 10..50 by 10..20.
    const rects = [new DOMRect(10, 10, 40, 10)] as unknown as DOMRectList
    Range.prototype.getClientRects = () => rects
    try {
      document.getSelection()!.selectAllChildren(plain)
      expect(fireEvent.contextMenu(plain, { clientX: 15, clientY: 15 })).toBe(true)
      expect(fireEvent.contextMenu(plain, { clientX: 90, clientY: 15 }), 'beside it').toBe(false)
      document.getSelection()!.removeAllRanges()
      expect(fireEvent.contextMenu(plain, { clientX: 15, clientY: 15 })).toBe(false)
    } finally {
      delete (Range.prototype as Partial<Range>).getClientRects
    }
  })

  // Ctrl+A: `getClientRects` of a range answers the boxes of the elements it holds next to those of its text. jsdom has none, so this stands for it:
  //   every element 0..200 by 0..200, and each text node's selected characters 10 wide each from 10, on a line of its own.
  describe('with everything selected', () => {
    const LINES = ['first', 'second', 'fixed']

    afterEach(() => {
      document.getSelection()!.removeAllRanges()
      delete (Range.prototype as Partial<Range>).getClientRects
    })

    function open() {
      Range.prototype.getClientRects = function (this: Range) {
        const { startContainer: node, startOffset, endOffset } = this
        if (!(node instanceof Text)) return [new DOMRect(0, 0, 200, 200)] as unknown as DOMRectList
        const line = LINES.indexOf(node.data)
        if (line < 0) return [] as unknown as DOMRectList
        return [new DOMRect(10 + startOffset * 10, 20 * (line + 1), (endOffset - startOffset) * 10, 10)] as unknown as DOMRectList
      }
      render(
        <Window>
          <p>first</p>
          <p>second</p>
          <p style={{ userSelect: 'none' }}>fixed</p>
        </Window>,
      )
    }
    /** Whether the browser's menu comes up there. */
    const menuAt = (clientX: number, clientY: number) => fireEvent.contextMenu(content()!, { clientX, clientY })

    it("brings the browser's menu up on the text only, not on blank space or on text that cannot be selected", () => {
      open()
      document.getSelection()!.selectAllChildren(document.body)
      expect(menuAt(15, 25), 'the first line').toBe(true)
      expect(menuAt(15, 45), 'the second line').toBe(true)
      expect(menuAt(150, 25), 'right of a line').toBe(false)
      expect(menuAt(15, 150), 'below the text').toBe(false)
      expect(menuAt(15, 65), 'user-select: none').toBe(false)
    })

    it('counts only the selected part of the first and the last text', () => {
      open()
      const [first, second] = LINES.map(line => screen.getByText(line).firstChild!)
      document.getSelection()!.setBaseAndExtent(first, 2, second, 3)
      expect(menuAt(15, 25), 'before the start').toBe(false)
      expect(menuAt(35, 25)).toBe(true)
      expect(menuAt(35, 45)).toBe(true)
      expect(menuAt(55, 45), 'after the end').toBe(false)
      document.getSelection()!.setBaseAndExtent(first, 1, first, 2)
      expect([menuAt(25, 25), menuAt(45, 25)], 'inside one text').toEqual([true, false])
    })
  })

  // ADR-0540
  it('under a dialog the title still moves the window, × is blocked, and Esc answers the dialog', () => {
    const answered = vi.fn()
    const dialog = <ConfirmDialog testId="detach" title="Detach?" confirmLabel="Detach" onAnswer={answered} />
    render(<Window>{dialog}</Window>)
    expect(document.documentElement.style.getPropertyValue(TITLE_ROW_HEIGHT_VAR)).toBe('32px')
    expect(screen.getByText('Presets - reviewer').closest('[inert]')).toBeNull()
    expect(screen.getByTestId('light-window-close').closest('[inert]')).not.toBeNull()
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(answered).toHaveBeenCalledExactlyOnceWith('cancel')
    expect(close).not.toHaveBeenCalled()
  })
})
