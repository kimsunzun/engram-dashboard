import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'

import { PopupFrame, PopupSurface } from './PopupSurface'

afterEach(cleanup)

describe('PopupSurface', () => {
  it("is placed in the window's top layer with the caller's role and look on the shared frame", () => {
    const { container } = render(
      <PopupSurface onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} role="dialog" aria-label="Drafts" className="p-2" style={{ width: 300 }}>
        body
      </PopupSurface>,
    )
    const box = screen.getByRole('dialog', { name: 'Drafts' })
    expect(container.contains(box)).toBe(false)
    expect(box.style.position).toBe('fixed')
    expect(box.style.width).toBe('300px')
    // The class is the behaviour: the frame, and the raised button fill inside it, come from `uiParts.css` by this name.
    expect([...box.classList]).toEqual(['ui-popup-frame', 'p-2'])
  })

  it('PopupFrame is the same frame where the caller is', () => {
    const { container } = render(<PopupFrame role="status">notice</PopupFrame>)
    const box = screen.getByRole('status')
    expect(container.contains(box)).toBe(true)
    expect(box.classList.contains('ui-popup-frame')).toBe(true)
  })
})
