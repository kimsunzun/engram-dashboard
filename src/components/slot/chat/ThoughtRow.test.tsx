// ★FIX-1 regression safety net★: the height cap of the expanded reasoning box (max-h-200px) must sit on the Radix Viewport (= the real scroll node)
//   (not the Root). If it sits only on the Root, the Viewport (height:100%) resolves to auto against an indefinite parent, grows to the content
//   height, and the Root overflow-hidden cuts it so scrolling cannot reach it (the original bug). Real scroll behavior (reaching the
//   last line by wheel/drag) depends on the layout engine so jsdom cannot — cdp measurement (manual check). Here we assert only which DOM
//   node (Viewport vs Root) carries max-h.

import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'

import { setLanguage } from '../../../i18n'
import { en } from '../../../i18n/en'
import { ko } from '../../../i18n/ko'
import { ThoughtRow } from './ThoughtRow'

// jsdom does not provide ResizeObserver — the Radix ScrollArea internals refer to it, so a no-op stub.
globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

afterEach(() => {
  cleanup()
  setLanguage('en')
})

describe('ThoughtRow', () => {
  // T-340 (1)
  it('its head is in the UI language', () => {
    const { unmount } = render(<ThoughtRow content="x" />)
    expect(screen.getByRole('button').textContent).toBe(en.chat.thought)
    unmount()
    setLanguage('ko')
    render(<ThoughtRow content="x" />)
    expect(screen.getByRole('button').textContent).toBe(ko.chat.thought)
    expect(ko.chat.thought).not.toBe(en.chat.thought)
  })

  it('with content it is interactive — clicking to expand shows the reasoning text', () => {
    render(<ThoughtRow content="line-a\nline-b" />)
    expect(screen.queryByText(/line-a/)).toBeNull()
    fireEvent.click(screen.getByRole('button'))
    expect(screen.getByText(/line-a/)).toBeTruthy()
  })

  it('empty content (encrypted thinking) → non-interactive label only (no content to expand)', () => {
    render(<ThoughtRow content="" />)
    const btn = screen.getByRole('button')
    fireEvent.click(btn)
    expect(document.querySelector('[data-radix-scroll-area-viewport]')).toBeNull()
  })

  it('★FIX-1★ the max-h cap of the expanded box attaches to the Viewport (scroll node) — not the Root', () => {
    render(<ThoughtRow content="x" />)
    fireEvent.click(screen.getByRole('button'))
    const viewport = document.querySelector('[data-radix-scroll-area-viewport]') as HTMLElement
    expect(viewport).toBeTruthy()
    expect(viewport.className).toContain('max-h-[200px]')
    const root = viewport.parentElement as HTMLElement
    expect(root.className).not.toContain('max-h-[200px]')
  })

  // ADR-0602. jsdom has no layout: the classes are what keeps the text off the bar (measured in the browser once).
  it('the text of the expanded box is no wider than the box and ends before the bar that stays in view; on a phone, whose bar does not, it goes to the edge', () => {
    const classes = () => {
      render(<ThoughtRow content="x" />)
      fireEvent.click(screen.getByRole('button'))
      const found = screen.getByText('x').className.split(' ')
      cleanup()
      return found
    }
    expect(classes()).toEqual(expect.arrayContaining(['contain-inline-size', 'pr-[var(--scrollbar-size)]']))
    document.documentElement.dataset.device = 'phone'
    try {
      const phone = classes()
      expect(phone).toContain('contain-inline-size')
      expect(phone.filter(c => c.startsWith('pr-'))).toEqual([])
    } finally {
      delete document.documentElement.dataset.device
    }
  })
})
