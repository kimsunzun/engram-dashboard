import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: async () => undefined }))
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
      <LightWindowFrame title="Presets - reviewer" contentRef={contentRef} className="content">
        {children}
      </LightWindowFrame>
    </LightWindowContext>
  )
}

const content = () => document.querySelector<HTMLElement>('.content')
const x = () => screen.getByRole('button', { name: 'Close window' })

afterEach(() => {
  cleanup()
  close.mockReset()
})

describe('LightWindowFrame', () => {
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
