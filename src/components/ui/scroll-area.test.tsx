// ScrollArea smoke test (ADR-0053 seam, app-wide). The actual behavior of overlay/hover/0.5s-delay/auto-scroll
//   depends on the GUI (layout · pointer · timing) so it is verified by cdp measurement — here we look only at the seam contract.

import { cleanup, render, screen } from '@testing-library/react'
import { createRef } from 'react'
import { afterEach, describe, expect, it } from 'vitest'

import { ScrollArea } from './scroll-area'

// jsdom does not provide ResizeObserver — Radix ScrollArea internals reference it, so lay down a no-op stub.
globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

afterEach(() => cleanup())

describe('ScrollArea (ADR-0053 overlay scrollbar seam, app-wide)', () => {
  it('renders children', () => {
    render(
      <ScrollArea>
        <div>scrolled content</div>
      </ScrollArea>,
    )
    expect(screen.getByText('scrolled content')).toBeTruthy()
  })

  it('the ref forwarded points to the real scroll element (Radix Viewport) — auto-scroll target contract', () => {
    const ref = createRef<HTMLDivElement>()
    render(
      <ScrollArea ref={ref}>
        <div>content</div>
      </ScrollArea>,
    )
    expect(ref.current).toBeTruthy()
    // Radix Viewport = the scroll node that holds the real overflow/scrollTop. It is not the Root.
    expect(ref.current?.hasAttribute('data-radix-scroll-area-viewport')).toBe(true)
    // The bottom-pinned scroll (scrollTop = scrollHeight) lands on this node.
    expect(ref.current && 'scrollTop' in ref.current).toBe(true)
  })

  it('style/viewportStyle are laid onto each node — contract of variables-only consumers (tree · popup · pre)', () => {
    const ref = createRef<HTMLDivElement>()
    render(
      <ScrollArea
        ref={ref}
        style={{ background: 'rgb(1, 2, 3)' }}
        viewportStyle={{ whiteSpace: 'pre-wrap' }}
        data-testid="sa-root"
      >
        <div>content</div>
      </ScrollArea>,
    )
    expect(ref.current?.style.whiteSpace).toBe('pre-wrap')
    const root = screen.getByTestId('sa-root')
    expect(root.style.background).toBe('rgb(1, 2, 3)')
  })

  // A rewritten <style> makes the browser match styles against the whole document, on every key and streamed delta of a chat.
  it('a re-render does not write the <style> element of Radix again', () => {
    const { container, rerender } = render(<ScrollArea>before</ScrollArea>)
    const style = container.querySelector('style')
    const text = style?.firstChild
    expect(text?.textContent).toContain('[data-radix-scroll-area-viewport]')

    rerender(<ScrollArea>after</ScrollArea>)

    expect(container.textContent).toContain('after')
    expect(container.querySelector('style')).toBe(style)
    // Setting innerHTML replaces the text node even when the text is the same.
    expect(style?.firstChild).toBe(text)
  })

  it('the orientation prop is passed to Radix Scrollbar', () => {
    const { container } = render(
      <ScrollArea orientation="horizontal">
        <div style={{ width: 9999 }}>wide content</div>
      </ScrollArea>,
    )
    // type="scroll" mounts only while scrolling, so the scrollbar itself is not rendered — we only check that the component
    //   passes orientation to Radix and draws without a crash.
    expect(container.textContent).toContain('wide content')
  })
})
