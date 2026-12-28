// FloatingLayer — where it renders (top layer or in place), how it applies the placement and cap, and when it places again.
// jsdom has no layout: sizes come from a stubbed getBoundingClientRect, and the size observer is a fake whose callback the test fires.

import { act, cleanup, render, screen } from '@testing-library/react'
import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import FloatingLayer from './FloatingLayer'
import { ANCHOR_GAP, FLOATING_MARGIN } from './floatingPlacement'
import { ownerSlotOf, OwnerSlotContext } from './ownerSlot'
import { PopupSurface } from './PopupSurface'
import { TabShownContext } from './tabShown'

let size = { width: 100, height: 50 }
const origRect = HTMLElement.prototype.getBoundingClientRect
const origInner = { w: window.innerWidth, h: window.innerHeight }

class FakeResizeObserver {
  static callbacks: (() => void)[] = []
  constructor(cb: () => void) {
    FakeResizeObserver.callbacks.push(cb)
  }
  observe() {}
  disconnect() {}
}

beforeEach(() => {
  size = { width: 100, height: 50 }
  HTMLElement.prototype.getBoundingClientRect = function () {
    return { ...size, top: 0, left: 0, right: size.width, bottom: size.height, x: 0, y: 0, toJSON() {} } as DOMRect
  }
  FakeResizeObserver.callbacks = []
  vi.stubGlobal('ResizeObserver', FakeResizeObserver)
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1000 })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 800 })
})

afterEach(() => {
  cleanup()
  HTMLElement.prototype.getBoundingClientRect = origRect
  vi.unstubAllGlobals()
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: origInner.w })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: origInner.h })
})

const box = () => screen.getByRole('menu')
const px = (v: string) => parseInt(v, 10)

describe('FloatingLayer — knows the slot it was opened from', () => {
  const at = { kind: 'point', x: 10, y: 10 } as const
  const boxes = (
    // As the preset detail card, which registers as no popup, and a box opened from it.
    <PopupSurface closing="own" anchor={at} data-testid="card">
      <FloatingLayer onBack="not-a-layer" anchor={at} data-testid="nested" />
    </PopupSurface>
  )

  it('in the body, and one opened from another', () => {
    render(
      <div className="engram-slot-frame" data-slot-id="s1">
        <OwnerSlotContext value="s1">{boxes}</OwnerSlotContext>
      </div>,
    )
    for (const id of ['card', 'nested']) {
      expect(screen.getByTestId(id).closest('[data-slot-id]')).toBeNull()
      expect(ownerSlotOf(screen.getByTestId(id))).toBe('s1')
    }
    expect(ownerSlotOf(document.querySelector('[data-slot-id]'))).toBe('s1')
  })

  it('none for one opened outside the slots', () => {
    render(boxes)
    expect(ownerSlotOf(screen.getByTestId('nested'))).toBeNull()
  })
})

describe('FloatingLayer — goes with its tab', () => {
  const inTab = (shown: boolean, onTabHidden?: () => void) => (
    <TabShownContext value={shown}>
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} role="menu" onTabHidden={onTabHidden}>
        item
      </FloatingLayer>
    </TabShownContext>
  )
  const drawn = () => document.querySelector<HTMLElement>('[role="menu"]')!.style.display !== 'none'

  it('calls onTabHidden once when its tab stops being shown, not while it is shown', () => {
    const onTabHidden = vi.fn()
    const { rerender } = render(inTab(true, onTabHidden))
    rerender(inTab(true, onTabHidden))
    expect(onTabHidden).not.toHaveBeenCalled()
    rerender(inTab(false, onTabHidden))
    rerender(inTab(false, onTabHidden))
    expect(onTabHidden).toHaveBeenCalledTimes(1)
  })

  it('a box that does not close is not drawn while its tab is hidden, and is drawn again with it', () => {
    const { rerender } = render(inTab(true))
    expect(drawn()).toBe(true)
    rerender(inTab(false))
    expect(drawn()).toBe(false)
    rerender(inTab(true))
    expect(drawn()).toBe(true)
  })
})

describe('FloatingLayer — where it renders', () => {
  it('renders in the document body, outside the caller\'s DOM, by default', () => {
    const { container } = render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} role="menu">
        item
      </FloatingLayer>,
    )
    expect(container.contains(box())).toBe(false)
    expect(box().parentElement).toBe(document.body)
  })

  it('portal={false} renders in the caller\'s DOM', () => {
    const { container } = render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} portal={false} role="menu">
        item
      </FloatingLayer>,
    )
    expect(container.contains(box())).toBe(true)
  })

  it('passes attributes through and hands the element to the caller\'s ref', () => {
    const ref = createRef<HTMLDivElement>()
    render(
      <FloatingLayer onBack="not-a-layer" ref={ref} anchor={{ kind: 'point', x: 10, y: 10 }} role="menu" data-engram-overlay="1" className="look">
        item
      </FloatingLayer>,
    )
    expect(ref.current).toBe(box())
    expect(box().getAttribute('data-engram-overlay')).toBe('1')
    expect(box().className).toBe('look')
  })
})

describe('FloatingLayer — placement and cap', () => {
  it('is fixed at the placement computed from its measured size (flipped above a point near the bottom)', () => {
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 780 }} role="menu" style={{ position: 'static' }}>
        item
      </FloatingLayer>,
    )
    expect(box().style.position).toBe('fixed')
    expect(px(box().style.left)).toBe(10 + ANCHOR_GAP)
    expect(px(box().style.top)).toBe(780 - ANCHOR_GAP - 50)
    expect(box().style.visibility).toBe('visible')
  })

  it('a full-height anchor gives the box the area\'s top and height', () => {
    const area = { left: 600, top: 40, right: 1000, bottom: 760 }
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'fullHeight', rect: area, side: 'left', area }} gap={0} role="menu">
        card
      </FloatingLayer>,
    )
    expect(px(box().style.left)).toBe(600 - 100)
    expect(px(box().style.top)).toBe(40)
    expect(px(box().style.height)).toBe(720)
  })

  it('a full-height box as tall as the boundary gets its full height and no cap that would shorten it', () => {
    const slot = { left: 100, top: 300, right: 500, bottom: 500 }
    const area = { left: 0, top: 0, right: 1000, bottom: 800 }
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'fullHeight', rect: slot, side: 'right', area }} gap={0} role="menu">
        card
      </FloatingLayer>,
    )
    expect(px(box().style.height)).toBe(800)
    expect(box().style.maxHeight).toBe('')
  })

  it('is capped at the boundary less the margin on each side, and scrolls inside', () => {
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} boundary={{ left: 100, top: 50, right: 500, bottom: 350 }} role="menu">
        item
      </FloatingLayer>,
    )
    expect(px(box().style.maxWidth)).toBe(400 - 2 * FLOATING_MARGIN)
    expect(px(box().style.maxHeight)).toBe(300 - 2 * FLOATING_MARGIN)
    expect(box().style.overflow).toBe('auto')
    expect(box().style.pointerEvents).toBe('')
  })

  it('a tooltip takes no pointer and is clipped at the cap', () => {
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} tooltip role="tooltip">
        tip
      </FloatingLayer>,
    )
    const tip = screen.getByRole('tooltip')
    expect(tip.style.overflow).toBe('hidden')
    expect(tip.style.pointerEvents).toBe('none')
    expect(px(tip.style.maxHeight)).toBe(800 - 2 * FLOATING_MARGIN)
  })
})

describe('FloatingLayer — placing again', () => {
  it('when the anchor moves', () => {
    const { rerender } = render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} role="menu">
        item
      </FloatingLayer>,
    )
    rerender(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 300, y: 10 }} role="menu">
        item
      </FloatingLayer>,
    )
    expect(px(box().style.left)).toBe(300 + ANCHOR_GAP)
  })

  it('when its own size changes without a render (the size observer)', () => {
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 700 }} role="menu">
        item
      </FloatingLayer>,
    )
    expect(px(box().style.top)).toBe(700 + ANCHOR_GAP)
    size = { width: 100, height: 200 }
    expect(FakeResizeObserver.callbacks).toHaveLength(1)
    act(() => FakeResizeObserver.callbacks[0]())
    expect(px(box().style.top)).toBe(700 - ANCHOR_GAP - 200)
  })

  it('when the window is resized (the default boundary and the cap follow)', () => {
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 700 }} role="menu">
        item
      </FloatingLayer>,
    )
    expect(px(box().style.top)).toBe(700 + ANCHOR_GAP)
    act(() => {
      Object.defineProperty(window, 'innerHeight', { configurable: true, value: 720 })
      window.dispatchEvent(new Event('resize'))
    })
    expect(px(box().style.top)).toBe(700 - ANCHOR_GAP - 50)
    expect(px(box().style.maxHeight)).toBe(720 - 2 * FLOATING_MARGIN)
  })
})

describe('FloatingLayer — first focus', () => {
  it('focuses the element marked data-autofocus once the box is shown, not while it is still hidden for measuring', () => {
    const seen: string[] = []
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} role="menu">
        <input aria-label="field" data-autofocus="" onFocus={() => seen.push(box().style.visibility)} />
      </FloatingLayer>,
    )
    expect(document.activeElement).toBe(screen.getByRole('textbox', { name: 'field' }))
    expect(seen).toEqual(['visible'])
  })

  it('takes the focus only the first time: placing again later does not pull it back', () => {
    render(
      <>
        <button type="button">outside</button>
        <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 700 }} role="menu">
          <input aria-label="field" data-autofocus="" />
        </FloatingLayer>
      </>,
    )
    const outside = screen.getByRole('button', { name: 'outside' })
    act(() => outside.focus())
    size = { width: 100, height: 200 }
    act(() => FakeResizeObserver.callbacks[0]())
    expect(px(box().style.top)).toBe(700 - ANCHOR_GAP - 200)
    expect(document.activeElement).toBe(outside)
  })
})

describe('FloatingLayer — default look', () => {
  // It renders under the document body, which sets no font or color: without this the box shows the browser's 16px black text.
  it('sets the UI font, 12px and the theme text color', () => {
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} role="menu">
        item
      </FloatingLayer>,
    )
    expect(box().style.fontFamily).toBe('var(--font-ui)')
    expect(box().style.fontSize).toBe('12px')
    expect(box().style.color).toBe('var(--text)')
  })

  it("the caller's style wins over the default look", () => {
    render(
      <FloatingLayer onBack="not-a-layer" anchor={{ kind: 'point', x: 10, y: 10 }} role="menu" style={{ fontSize: '14px', color: 'var(--text-muted)' }}>
        item
      </FloatingLayer>,
    )
    expect(box().style.fontSize).toBe('14px')
    expect(box().style.color).toBe('var(--text-muted)')
    expect(box().style.fontFamily).toBe('var(--font-ui)')
  })
})
