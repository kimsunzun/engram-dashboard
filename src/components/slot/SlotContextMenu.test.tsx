// ★Reject-leak safety is not retested here★: the menu calls only fireAndForget, so "swallows sync throw · async reject · thenable with no leak" is owned by dispatch.test.ts. The only concern here is "does the menu route through that shared helper".

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ResolvedSlotMenuItem } from '../../commands/slotMenu'
import { setLanguage } from '../../i18n'

const dispatchMock = vi.hoisted(() => ({ fireAndForget: vi.fn() }))
vi.mock('../../commands/dispatch', () => ({
  fireAndForget: (...args: unknown[]) => dispatchMock.fireAndForget(...args),
}))

import { ANCHOR_GAP, clampMenuPosition, FLOATING_MARGIN, placeFloating } from '../ui/floatingPlacement'
import { flyoutPosition, SUBMENU_CLOSE_DELAY_MS } from '../ui/ContextMenu'
import SlotContextMenu from './SlotContextMenu'
import { OVERLAY_SELECTOR } from './interruptKey'

function item(id: string, over: Partial<ResolvedSlotMenuItem> = {}): ResolvedSlotMenuItem {
  return { id, title: id, run: vi.fn(), group: 'slot-ops', separatorBefore: false, ...over }
}

beforeEach(() => {
  dispatchMock.fireAndForget.mockClear()
})
afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

describe('SlotContextMenu — overlay marker (ADR-0237)', () => {
  it('the root carries the marker — while open the chat area\'s Esc does not interrupt the turn', () => {
    const { container } = render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('slot.close')]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: 'a1' }}
        onClose={vi.fn()}
      />,
    )
    expect(document.querySelector(OVERLAY_SELECTOR)).toBe(container.firstElementChild)
  })
})

describe('SlotContextMenu — close on outside press', () => {
  it('it also closes on pressing the window-drag spot — even if the document bubble-phase listener hooked later by Tauri `drag.js` cuts it', () => {
    const drag = document.createElement('div')
    drag.setAttribute('data-tauri-drag-region', '')
    document.body.appendChild(drag)
    // Imitates `drag.js` — a document bubble-phase listener registered before the menu cuts the press on a draggable spot.
    const dragJs = (e: MouseEvent) => {
      if (e.target !== drag) return
      e.preventDefault()
      e.stopImmediatePropagation()
    }
    document.addEventListener('mousedown', dragJs)
    try {
      const onClose = vi.fn()
      render(
        <SlotContextMenu
          x={0}
          y={0}
          items={[item('slot.close')]}
          ctx={{ viewId: 'v1', slotId: 's1', agentId: 'a1' }}
          onClose={onClose}
        />,
      )
      fireEvent.mouseDown(drag)
      expect(onClose).toHaveBeenCalledTimes(1)
    } finally {
      document.removeEventListener('mousedown', dragJs)
      drag.remove()
    }
  })
})

describe('SlotContextMenu — shared dispatch path (FIX-3)', () => {
  it('item click → routed with fireAndForget(item.id, ctx) (not a direct run call)', () => {
    const onClose = vi.fn()
    const it0 = item('slot.close')
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[it0]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: 'a1' }}
        onClose={onClose}
      />,
    )
    fireEvent.click(screen.getByText('slot.close'))
    expect(dispatchMock.fireAndForget).toHaveBeenCalledWith('slot.close', {
      viewId: 'v1',
      slotId: 's1',
      agentId: 'a1',
    })
    expect(it0.run).not.toHaveBeenCalled()
    expect(onClose).toHaveBeenCalled()
  })

  it('container (children) item: the flyout opens on hover and a child click → fireAndForget(child.id, ctx)', () => {
    const onClose = vi.fn()
    const container = item('container:slot.newContent', {
      title: 'New content',
      children: [item('slot.fill.agentList', { title: 'Tree' })],
    })
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[container]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: null }}
        onClose={onClose}
      />,
    )
    expect(screen.getByText('New content')).toBeTruthy()
    expect(screen.queryByText('Tree')).toBeNull()
    fireEvent.mouseEnter(screen.getByText('New content'))
    const child = screen.getByText('Tree')
    expect(child).toBeTruthy()
    fireEvent.click(child)
    expect(dispatchMock.fireAndForget).toHaveBeenCalledWith('slot.fill.agentList', {
      viewId: 'v1',
      slotId: 's1',
      agentId: null,
    })
    expect(onClose).toHaveBeenCalled()
  })

  it('an unassigned agentId (null) is also passed through as ctx', () => {
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('slot.split')]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: null }}
        onClose={vi.fn()}
      />,
    )
    fireEvent.click(screen.getByText('slot.split'))
    expect(dispatchMock.fireAndForget).toHaveBeenCalledWith('slot.split', {
      viewId: 'v1',
      slotId: 's1',
      agentId: null,
    })
  })
})

// ── on/off items · disabled · role (ADR-0252) ──
describe('SlotContextMenu — checked · enabled · role', () => {
  const slotCtx = {
    viewId: 'v1',
    slotId: 's1',
    agentId: null,
    content: { type: 'agent_list' as const },
  }
  const row = (id: string) => document.querySelector(`[data-slot-menu-item="${id}"]`) as HTMLElement

  it('with checked it is menuitemcheckbox + aria-checked, without it menuitem · no aria-checked — checked receives ctx', () => {
    const seen: unknown[] = []
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[
          item('on', {
            checked: ctx => {
              seen.push(ctx)
              return true
            },
          }),
          item('off', { checked: () => false }),
          item('plain'),
        ]}
        ctx={slotCtx}
        onClose={vi.fn()}
      />,
    )
    expect(row('on').getAttribute('role')).toBe('menuitemcheckbox')
    expect(row('on').getAttribute('aria-checked')).toBe('true')
    expect(row('off').getAttribute('aria-checked')).toBe('false')
    expect(row('plain').getAttribute('role')).toBe('menuitem')
    expect(row('plain').hasAttribute('aria-checked')).toBe(false)
    expect(seen[0]).toBe(slotCtx)
  })

  it('role — root · submenu = menu · divider = separator · container line = a menuitem that opens a submenu', () => {
    const container = item('container:group', { title: 'Group', children: [item('kid')] })
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('a'), { ...container, separatorBefore: true }]}
        ctx={slotCtx}
        onClose={vi.fn()}
      />,
    )
    const menus = () => document.querySelectorAll('[role="menu"]')
    expect(menus()).toHaveLength(1)
    expect(document.querySelectorAll('[role="separator"]')).toHaveLength(1)
    const opener = screen.getByText('Group').parentElement as HTMLElement
    expect(opener.getAttribute('role')).toBe('menuitem')
    expect(opener.getAttribute('aria-haspopup')).toBe('menu')
    expect(opener.getAttribute('aria-expanded')).toBe('false')
    fireEvent.mouseEnter(screen.getByText('Group'))
    expect(menus()).toHaveLength(2)
    expect(opener.getAttribute('aria-expanded')).toBe('true')
    expect(row('kid').getAttribute('role')).toBe('menuitem')
  })

  it('execution argument = coordinates + slot content (content) — neither other fields added to ctx nor a caller marker are passed', () => {
    const withState = { ...slotCtx, menuState: true } // A case where the assembler added a menu state field
    render(<SlotContextMenu x={0} y={0} items={[item('toggle.x')]} ctx={withState} onClose={vi.fn()} />)
    fireEvent.click(screen.getByText('toggle.x'))
    const [id, args] = dispatchMock.fireAndForget.mock.calls[0] as [string, Record<string, unknown>]
    expect(id).toBe('toggle.x')
    expect(args).toStrictEqual({ viewId: 'v1', slotId: 's1', agentId: null, content: slotCtx.content })
  })

  it('enabled false → aria-disabled on a line with a role · clicking does not run · does not close the menu — enabled receives ctx', () => {
    const onClose = vi.fn()
    const enabled = vi.fn(() => false)
    render(<SlotContextMenu x={0} y={0} items={[item('gated.x', { enabled })]} ctx={slotCtx} onClose={onClose} />)
    expect(row('gated.x').getAttribute('role')).toBe('menuitem')
    expect(row('gated.x').getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(row('gated.x'))
    expect(dispatchMock.fireAndForget).not.toHaveBeenCalled()
    expect(onClose).not.toHaveBeenCalled()
    expect(enabled).toHaveBeenCalledWith(slotCtx)
  })

  it('enabled true (or absent) → runs as usual', () => {
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('gated.x', { enabled: () => true }), item('plain')]}
        ctx={slotCtx}
        onClose={vi.fn()}
      />,
    )
    expect(row('gated.x').hasAttribute('aria-disabled')).toBe(false)
    expect(row('plain').hasAttribute('aria-disabled')).toBe(false)
    fireEvent.click(row('gated.x'))
    expect(dispatchMock.fireAndForget).toHaveBeenCalledTimes(1)
  })

  it('if ctx changes the open menu re-judges in place', () => {
    const enabled = (ctx: { agentId?: string | null }) => ctx.agentId != null
    const menu = (agentId: string | null) => (
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('gated.x', { enabled })]}
        ctx={{ ...slotCtx, agentId }}
        onClose={vi.fn()}
      />
    )
    const { rerender } = render(menu('a1'))
    expect(row('gated.x').hasAttribute('aria-disabled')).toBe(false)
    rerender(menu(null))
    expect(row('gated.x').getAttribute('aria-disabled')).toBe('true')
  })

  it('checked · enabled throw → rendering survives and draws off · disabled', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const boom = () => {
      throw new Error('boom')
    }
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('a', { checked: boom }), item('b', { enabled: boom })]}
        ctx={slotCtx}
        onClose={vi.fn()}
      />,
    )
    expect(row('a').getAttribute('aria-checked')).toBe('false')
    expect(row('b').getAttribute('aria-disabled')).toBe('true')
    // It is decided on every redraw, so look per item rather than per count.
    expect(error).toHaveBeenCalledWith(expect.stringMatching(/checked verdict failed — drawing "a"/), expect.any(Error))
    expect(error).toHaveBeenCalledWith(expect.stringMatching(/enabled verdict failed — drawing "b"/), expect.any(Error))
  })

  it('submenu children are drawn as the same line (checked · enabled)', () => {
    const container = item('container:group', {
      title: 'Group',
      children: [item('kid', { checked: () => true, enabled: () => false })],
    })
    render(<SlotContextMenu x={0} y={0} items={[container]} ctx={slotCtx} onClose={vi.fn()} />)
    fireEvent.mouseEnter(screen.getByText('Group'))
    expect(row('kid').getAttribute('aria-checked')).toBe('true')
    expect(row('kid').getAttribute('aria-disabled')).toBe('true')
  })
})

// ── ★Viewport clamp (Bug1)★: the pure helper clampMenuPosition is unit-tested broadly — jsdom's getBoundingClientRect returns 0, so the component path cannot overflow; the component places itself through FloatingLayer, whose rule (`placeFloating`) gives the same results as this helper for a point anchor (GUI measurement is separate). ──
describe('clampMenuPosition — flips on overflow (the anchor stays at the gap outside the menu)', () => {
  const VW = 1000
  const VH = 800
  const W = 150
  const H = 300

  /**
   * ★The required value is written apart from the implementation constant (ANCHOR_GAP)★: using `ANCHOR_GAP` in the assertion would neutralize it if the constant became 0. This is a *lower bound* derived from the OS — Windows' default double-click tolerance rectangle is 4px (radius 2px), so twice that is required. Passes if the implementation shrinks from 8 to 6, fails below the radius.
   */
  const REQUIRED_GAP = 4

  /**
   * The *larger* of the per-axis distances from the anchor to the menu rectangle. The second click lands on the menu only if both axes are inside the rectangle, so one axis this far off does not reach it within the tolerance radius. 0 = the anchor is inside the rectangle (an item under the cursor).
   */
  function anchorClearance(x: number, y: number, pos: { top: number; left: number }, w: number, h: number) {
    const dx = Math.max(pos.left - x, x - (pos.left + w), 0)
    const dy = Math.max(pos.top - y, y - (pos.top + h), 0)
    return Math.max(dx, dy)
  }

  it('if it does not overflow a position the gap away from the anchor (below and right of the anchor)', () => {
    expect(clampMenuPosition(100, 100, W, H, VW, VH)).toEqual({
      top: 100 + ANCHOR_GAP,
      left: 100 + ANCHOR_GAP,
    })
  })

  it('bottom overflow → flips up and also keeps the gap in that direction (menu bottom is above the anchor)', () => {
    const pos = clampMenuPosition(100, 700, W, H, VW, VH)
    expect(pos.top).toBe(700 - ANCHOR_GAP - H)
    expect(pos.top + H).toBeLessThanOrEqual(VH)
    expect(anchorClearance(100, 700, pos, W, H)).toBeGreaterThanOrEqual(REQUIRED_GAP)
  })

  it('right overflow → flips left and also keeps the gap in that direction', () => {
    const pos = clampMenuPosition(950, 100, W, H, VW, VH)
    expect(pos.left).toBe(950 - ANCHOR_GAP - W)
    expect(pos.left + W).toBeLessThanOrEqual(VW)
    expect(anchorClearance(950, 100, pos, W, H)).toBeGreaterThanOrEqual(REQUIRED_GAP)
  })

  it('bottom-right corner overflow → flips both axes and keeps the gap on both axes', () => {
    const pos = clampMenuPosition(950, 700, W, H, VW, VH)
    expect(pos).toEqual({ top: 700 - ANCHOR_GAP - H, left: 950 - ANCHOR_GAP - W })
    expect(anchorClearance(950, 700, pos, W, H)).toBeGreaterThanOrEqual(REQUIRED_GAP)
  })

  it('the menu is larger than the viewport (h>vh) → it does not fit even flipped, so push fallback (top fixed, prevents negative)', () => {
    // In a degenerate case "it is inside the screen" beats the anchor rule (including the gap) — the anchor is allowed to come inside.
    const { top } = clampMenuPosition(100, 700, W, 900, VW, VH)
    expect(top).toBe(4)
  })

  it('an exact fit including the gap (y+GAP+h===vh) is not an overflow → it does not flip', () => {
    // Pins that the overflow decision boundary includes the gap (deciding without the gap lets the menu go 1..GAP px off screen).
    const y = VH - H - ANCHOR_GAP
    expect(clampMenuPosition(0, y, W, H, VW, VH).top).toBe(VH - H)
  })

  // ★Property assertion★: pins "the anchor is at least the required gap from the menu + the menu is on screen" rather than a number, so touching the placement formula again is caught (the whole normal range where menu ≤ viewport). ★Strengthened (ADR-0143 decision 4)★: a placement flush against a corner passed the old "does not go inside" assertion, yet a double-click's second click executed an item.
  it('from any anchor inside the viewport the anchor stays at least the required gap from the menu and the menu is on screen', () => {
    for (const x of [0, 1, 100, 500, 841, 842, 843, 950, 999, VW]) {
      for (const y of [0, 1, 100, 400, 491, 492, 493, 700, 799, VH]) {
        const pos = clampMenuPosition(x, y, W, H, VW, VH)
        expect(
          anchorClearance(x, y, pos, W, H),
          `the anchor (${x},${y}) is too close to the menu`,
        ).toBeGreaterThanOrEqual(REQUIRED_GAP)
        expect(pos.left >= 0 && pos.left + W <= VW, `left off screen (${x},${y})`).toBe(true)
        expect(pos.top >= 0 && pos.top + H <= VH, `top off screen (${x},${y})`).toBe(true)
      }
    }
  })
})

// ── ★Submenu flyout placement (ADR-0065)★ ──
describe('flyoutPosition — submenu right/left expansion', () => {
  const VW = 1000
  const VH = 800
  const FW = 150 // flyout width
  const FH = 200 // flyout height

  it('enough room on the right → opens to the right from the parent\'s right edge (anchorRight)', () => {
    expect(flyoutPosition(100, 250, 100, FW, FH, VW, VH)).toEqual({ top: 100, left: 250 })
  })

  it('right overflow + room on the left → flips left (anchorLeft - FW)', () => {
    const { left } = flyoutPosition(900, 980, 100, FW, FH, VW, VH)
    expect(left).toBe(900 - FW)
    expect(left + FW).toBeLessThanOrEqual(VW)
  })

  it('bottom overflow → pushes top up so the whole flyout is inside the viewport', () => {
    const { top } = flyoutPosition(100, 250, 700, FW, FH, VW, VH)
    expect(top).toBe(VH - FH - 4)
    expect(top + FH).toBeLessThanOrEqual(VH)
  })

  it('the flyout is larger than the viewport (FH>VH) → top is fixed at the minimum margin (prevents negative)', () => {
    const { top } = flyoutPosition(100, 250, 700, FW, 900, VW, VH)
    expect(top).toBe(4)
  })
})

// ── Component path ──
describe('SlotContextMenu — viewport placement applied after mount (Bug1)', () => {
  const origRect = HTMLElement.prototype.getBoundingClientRect
  afterEach(() => {
    HTMLElement.prototype.getBoundingClientRect = origRect
  })

  it('opening near the bottom flips the menu up and the anchor stays outside the menu\'s lower gap', () => {
    HTMLElement.prototype.getBoundingClientRect = function () {
      return { width: 150, height: 300, top: 0, left: 0, right: 150, bottom: 300, x: 0, y: 0, toJSON() {} } as DOMRect
    }
    const vh = window.innerHeight
    render(
      <SlotContextMenu
        x={10}
        y={vh - 50}
        items={[item('slot.close')]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: null }}
        onClose={vi.fn()}
      />,
    )
    const fixed = document.querySelector('div[style*="fixed"]') as HTMLElement
    expect(fixed).toBeTruthy()
    const topPx = parseInt(fixed.style.top, 10)
    expect(topPx).toBe(vh - 50 - ANCHOR_GAP - 300)
    expect(topPx + 300).toBeLessThanOrEqual(vh)
    // The menu bottom is ANCHOR_GAP above the anchor (y) = no item under the cursor, and the second click of a double-click cannot reach it either.
    expect(topPx + 300).toBe(vh - 50 - ANCHOR_GAP)
  })
})

// A window resize re-places the menu (FloatingLayer) but the flyout is fixed at its old point — it closes instead.
describe('SlotContextMenu — window resize with a submenu open', () => {
  it('closes the flyout; hovering the row opens it again', () => {
    render(
      <SlotContextMenu
        x={10}
        y={10}
        items={[item('container:c', { title: 'c', children: [item('kid')] })]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: null }}
        onClose={vi.fn()}
      />,
    )
    const container = document.querySelector('[data-slot-menu-container="container:c"]') as HTMLElement
    const flyout = () => document.querySelector('[data-slot-menu-flyout="container:c"]')
    fireEvent.mouseEnter(container)
    expect(flyout()).not.toBeNull()
    act(() => {
      window.dispatchEvent(new Event('resize'))
    })
    expect(flyout()).toBeNull()
    expect(screen.getByText('c').parentElement!.getAttribute('aria-expanded')).toBe('false')
    fireEvent.mouseEnter(container)
    expect(flyout()).not.toBeNull()
  })
})

// ADR-0373: a language switch changes the titles' width, so the open menu and its flyout are placed again.
describe('SlotContextMenu — placement after a language switch', () => {
  const origRect = HTMLElement.prototype.getBoundingClientRect
  afterEach(() => {
    HTMLElement.prototype.getBoundingClientRect = origRect
    act(() => {
      setLanguage('en')
    })
  })

  it('measures the menu and the open flyout again', () => {
    // The sizes the titles would give in each language.
    let size = { menuH: 300, flyW: 100 }
    HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
      const w = this.hasAttribute('data-slot-menu-flyout') ? size.flyW : 150
      const h = this.hasAttribute('data-slot-menu-flyout') ? 50 : size.menuH
      return { width: w, height: h, top: 0, left: 0, right: w, bottom: h, x: 0, y: 0, toJSON() {} } as DOMRect
    }
    const vh = window.innerHeight
    const vw = window.innerWidth
    render(
      <SlotContextMenu
        x={10}
        y={vh - 50}
        items={[item('container:c', { title: 'c', children: [item('kid')] })]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: null }}
        onClose={vi.fn()}
      />,
    )
    fireEvent.mouseEnter(document.querySelector('[data-slot-menu-container="container:c"]') as HTMLElement)
    const menu = document.querySelector('[role="menu"][data-engram-overlay]') as HTMLElement
    const flyout = () => document.querySelector('[data-slot-menu-flyout="container:c"]') as HTMLElement
    expect(parseInt(menu.style.top, 10)).toBe(vh - 50 - ANCHOR_GAP - 300)
    expect(parseInt(flyout().style.left, 10)).toBe(150)

    size = { menuH: 200, flyW: vw - 100 }
    act(() => {
      setLanguage('ko')
    })

    expect(parseInt(menu.style.top, 10)).toBe(vh - 50 - ANCHOR_GAP - 200)
    expect(parseInt(flyout().style.left, 10)).not.toBe(150)
  })
})

// ADR-0514: New content › Library › Library 1–4 — a flyout opened from a flyout row, by pointer and by keyboard.
describe('SlotContextMenu — second submenu level (ADR-0514)', () => {
  const ctx = { viewId: 'v1', slotId: 's1', agentId: null }
  const LIBRARY = 'container:slot.newContent.library'
  const menuItems = (): ResolvedSlotMenuItem[] => [
    item('container:slot.newContent', {
      title: 'New content',
      children: [
        item('slot.fill.agentList', { title: 'Open agent tree' }),
        item(LIBRARY, {
          title: 'Library',
          children: [1, 2, 3, 4].map(n => item(`slot.fill.library${n}`, { title: `Library ${n}` })),
        }),
      ],
    }),
    item('slot.close', { title: 'Close', separatorBefore: true }),
  ]
  const container = (id: string) => document.querySelector(`[data-slot-menu-container="${id}"]`) as HTMLElement
  const containerRow = (id: string) => container(id).querySelector('[role="menuitem"]') as HTMLElement
  const flyout = (id: string) => document.querySelector(`[data-slot-menu-flyout="${id}"]`) as HTMLElement | null
  const row = (id: string) => document.querySelector(`[data-slot-menu-item="${id}"]`) as HTMLElement
  const press = (key: string) => fireEvent.keyDown(document.activeElement!, { key })
  const nextFrame = () =>
    act(async () => {
      await new Promise(resolve => requestAnimationFrame(() => resolve(null)))
    })

  it('hovering the Library row in the New content flyout opens its flyout; clicking "Library 2" runs slot.fill.library2 and closes', () => {
    const onClose = vi.fn()
    render(<SlotContextMenu x={0} y={0} items={menuItems()} ctx={ctx} onClose={onClose} />)
    fireEvent.mouseEnter(container('container:slot.newContent'))
    expect(flyout(LIBRARY)).toBeNull()
    fireEvent.mouseEnter(container(LIBRARY))
    expect(flyout(LIBRARY)).not.toBeNull()
    expect(containerRow(LIBRARY).getAttribute('aria-haspopup')).toBe('menu')
    expect(containerRow(LIBRARY).getAttribute('aria-expanded')).toBe('true')
    expect([...flyout(LIBRARY)!.querySelectorAll('[role="menuitem"]')].map(r => r.textContent)).toEqual([
      'Library 1',
      'Library 2',
      'Library 3',
      'Library 4',
    ])
    fireEvent.click(screen.getByText('Library 2'))
    expect(dispatchMock.fireAndForget).toHaveBeenCalledTimes(1)
    expect(dispatchMock.fireAndForget).toHaveBeenCalledWith('slot.fill.library2', ctx)
    expect(onClose).toHaveBeenCalled()
  })

  it('the pointer leaving the New content row closes both flyouts; moving from the Library row to its sibling closes only its flyout', () => {
    render(<SlotContextMenu x={0} y={0} items={menuItems()} ctx={ctx} onClose={vi.fn()} />)
    fireEvent.mouseEnter(container('container:slot.newContent'))
    fireEvent.mouseEnter(container(LIBRARY))
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    const afterCloseDelay = () =>
      act(() => {
        vi.advanceTimersByTime(SUBMENU_CLOSE_DELAY_MS)
      })
    try {
      // React derives leave from mouseout's relatedTarget — the sibling row keeps the pointer inside the New content row.
      fireEvent.mouseOut(container(LIBRARY), { relatedTarget: row('slot.fill.agentList') })
      expect(vi.getTimerCount()).toBe(1)
      afterCloseDelay()
      expect(flyout(LIBRARY)).toBeNull()
      expect(flyout('container:slot.newContent')).not.toBeNull()
      fireEvent.mouseEnter(container(LIBRARY))
      // From the Library row straight to "Close" in the top menu: both rows are left.
      fireEvent.mouseOut(container(LIBRARY), { relatedTarget: row('slot.close') })
      expect(vi.getTimerCount()).toBe(2)
      afterCloseDelay()
    } finally {
      vi.useRealTimers()
    }
    expect(flyout('container:slot.newContent')).toBeNull()
    expect(flyout(LIBRARY)).toBeNull()
  })

  it('keyboard: → / Enter open the Library flyout onto "Library 1"; ← and Esc close only it; Enter on "Library 2" runs it', async () => {
    const onClose = vi.fn()
    render(<SlotContextMenu x={0} y={0} items={menuItems()} ctx={ctx} onClose={onClose} />)
    await nextFrame()
    press('ArrowDown')
    expect(document.activeElement).toBe(containerRow('container:slot.newContent'))
    press('ArrowRight')
    expect(document.activeElement).toBe(row('slot.fill.agentList'))
    press('ArrowDown')
    expect(document.activeElement).toBe(containerRow(LIBRARY))
    press('ArrowRight')
    expect(document.activeElement).toBe(row('slot.fill.library1'))
    // ↓ moves within the Library flyout only (wraps there).
    press('End')
    expect(document.activeElement).toBe(row('slot.fill.library4'))
    press('ArrowDown')
    expect(document.activeElement).toBe(row('slot.fill.library1'))
    press('ArrowLeft')
    expect(flyout(LIBRARY)).toBeNull()
    expect(flyout('container:slot.newContent')).not.toBeNull()
    expect(document.activeElement).toBe(containerRow(LIBRARY))
    press('Enter')
    expect(document.activeElement).toBe(row('slot.fill.library1'))
    press('Escape')
    expect(flyout(LIBRARY)).toBeNull()
    expect(flyout('container:slot.newContent')).not.toBeNull()
    expect(document.activeElement).toBe(containerRow(LIBRARY))
    expect(onClose).not.toHaveBeenCalled()
    press(' ')
    press('ArrowDown')
    expect(document.activeElement).toBe(row('slot.fill.library2'))
    press('Enter')
    expect(dispatchMock.fireAndForget).toHaveBeenCalledTimes(1)
    expect(dispatchMock.fireAndForget).toHaveBeenCalledWith('slot.fill.library2', ctx)
    expect(onClose).toHaveBeenCalled()
  })

  it('keyboard: ← on the Library row closes the New content flyout with the Library flyout in it', async () => {
    render(<SlotContextMenu x={0} y={0} items={menuItems()} ctx={ctx} onClose={vi.fn()} />)
    await nextFrame()
    press('ArrowDown')
    press('ArrowRight')
    press('ArrowDown')
    fireEvent.mouseEnter(container(LIBRARY))
    expect(flyout(LIBRARY)).not.toBeNull()
    press('ArrowLeft')
    expect(flyout('container:slot.newContent')).toBeNull()
    expect(flyout(LIBRARY)).toBeNull()
    expect(document.activeElement).toBe(containerRow('container:slot.newContent'))
  })

  describe('placement (ADR-0498 placeFloating)', () => {
    const origRect = HTMLElement.prototype.getBoundingClientRect
    afterEach(() => {
      HTMLElement.prototype.getBoundingClientRect = origRect
    })

    it('opens to the right of its row; near the right edge it flips left, near the bottom it is pushed up, and it flips by the shared rule (not flyoutPosition)', () => {
      const vw = window.innerWidth
      const vh = window.innerHeight
      let libraryRow = { left: 200, right: 350, top: 100 }
      const rect = (left: number, top: number, w: number, h: number) =>
        ({ left, top, width: w, height: h, right: left + w, bottom: top + h, x: left, y: top, toJSON() {} }) as DOMRect
      HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
        if (this.getAttribute('data-slot-menu-flyout') === LIBRARY) return rect(0, 0, 120, 90)
        if (this.getAttribute('data-slot-menu-container') === LIBRARY) {
          return rect(libraryRow.left, libraryRow.top, libraryRow.right - libraryRow.left, 24)
        }
        return rect(0, 0, 150, 60)
      }
      const open = () => {
        render(<SlotContextMenu x={0} y={0} items={menuItems()} ctx={ctx} onClose={vi.fn()} />)
        fireEvent.mouseEnter(container('container:slot.newContent'))
        fireEvent.mouseEnter(container(LIBRARY))
        return flyout(LIBRARY)!
      }

      let fly = open()
      expect(fly.style.visibility).toBe('visible')
      expect([parseInt(fly.style.left, 10), parseInt(fly.style.top, 10)]).toEqual([350, 100])
      cleanup()

      libraryRow = { left: vw - 160, right: vw - 10, top: vh - 40 }
      fly = open()
      expect(parseInt(fly.style.left, 10)).toBe(vw - 160 - 120)
      expect(parseInt(fly.style.top, 10)).toBe(vh - 90 - FLOATING_MARGIN)
      cleanup()

      // 2 px of room on the left: placeFloating flips there; flyoutPosition (the first level) would need FLOATING_MARGIN and stay right.
      libraryRow = { left: 122, right: vw - 10, top: 100 }
      fly = open()
      expect(parseInt(fly.style.left, 10)).toBe(2)
    })

    it('is placed again when the New content flyout moves — a language switch places that flyout after this one measured', () => {
      let newContentWidth = 100
      const rect = (left: number, top: number, w: number, h: number) =>
        ({ left, top, width: w, height: h, right: left + w, bottom: top + h, x: left, y: top, toJSON() {} }) as DOMRect
      HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
        if (this.getAttribute('data-slot-menu-flyout') === LIBRARY) return rect(0, 0, 120, 90)
        if (this.getAttribute('data-slot-menu-flyout') === 'container:slot.newContent') return rect(0, 0, newContentWidth, 60)
        if (this.getAttribute('data-slot-menu-container') === LIBRARY) {
          // The Library row sits inside the New content flyout, so it follows that flyout's placed left edge.
          const left = parseInt(flyout('container:slot.newContent')!.style.left, 10)
          return rect(left, 130, newContentWidth, 24)
        }
        return rect(0, 100, 150, 24)
      }
      render(<SlotContextMenu x={0} y={0} items={menuItems()} ctx={ctx} onClose={vi.fn()} />)
      fireEvent.mouseEnter(container('container:slot.newContent'))
      fireEvent.mouseEnter(container(LIBRARY))
      // New content opens right of its 150 px row; Library opens right of its row in that flyout.
      expect(parseInt(flyout('container:slot.newContent')!.style.left, 10)).toBe(150)
      expect(parseInt(flyout(LIBRARY)!.style.left, 10)).toBe(150 + 100)

      // Wider labels: New content no longer fits on the right and flips left of its row; the Library row moves with it.
      newContentWidth = window.innerWidth - 100
      act(() => {
        setLanguage('ko')
      })
      const newLeft = parseInt(flyout('container:slot.newContent')!.style.left, 10)
      expect(newLeft).not.toBe(150)
      expect(flyout(LIBRARY)!.style.left).toBe(`${placeFloating({
        anchor: { kind: 'side', rect: rect(newLeft, 130, newContentWidth, 24), side: 'right' },
        size: { width: 120, height: 90 },
        boundary: { left: 0, top: 0, right: window.innerWidth, bottom: window.innerHeight },
        gap: 0,
      }).left}px`)
      act(() => {
        setLanguage('en')
      })
    })
  })
})
