// ★Reject-leak safety is not retested here★: the menu calls only fireAndForget, so "swallows sync throw · async reject · thenable with no leak" is owned by dispatch.test.ts. The only concern here is "does the menu route through that shared helper".

import type { ReactNode } from 'react'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ResolvedSlotMenuItem } from '../../commands/slotMenu'
import { setLanguage } from '../../i18n'

const dispatchMock = vi.hoisted(() => ({ fireAndForget: vi.fn() }))
// Only the menu's path is stubbed; the keymap's own path (`runFromKey`) stays real for the Esc row.
vi.mock('../../commands/dispatch', async importOriginal => ({
  ...(await importOriginal<typeof import('../../commands/dispatch')>()),
  fireAndForget: (...args: unknown[]) => dispatchMock.fireAndForget(...args),
}))

import { ANCHOR_GAP, clampMenuPosition, FLOATING_MARGIN, placeFloating } from '../ui/floatingPlacement'
import { flyoutPosition, SUBMENU_CLOSE_DELAY_MS } from '../ui/ContextMenu'
import SlotContextMenu from './SlotContextMenu'
// ADR-0530: registers `popup.close` and its `popup` Esc row.
import '../../keymap/coreBindings'
import type { KeybindingsClient, KeybindingsSnapshot } from '../../api/keybindingsClient'
import { fakeKeybindingsClient, keybindingsSnapshot } from '../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
import { register } from '../../commands/registry'
import { POPUP_SELECTOR, SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { topmostOpenPopup } from '../../keymap/openPopups'

// A competing user `global` Esc row (tried before the default `global` row): while its `when` holds it runs instead of `popup.close`
//   there, so it shows which row a key took.
const globalEsc = vi.hoisted(() => ({ live: false, ran: vi.fn() }))
register({ id: 'test.globalEsc', title: () => 'global esc', when: () => globalEsc.live, run: globalEsc.ran })
const COMPETING: KeybindingsSnapshot = { rev: 1, file: 'ok', bindings: [{ key: 'escape', area: 'global', command: 'test.globalEsc' }] }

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
    expect(document.querySelector(POPUP_SELECTOR)).toBe(container.firstElementChild)
  })
})

// ADR-0530 decision 4: the menu takes the focus, closes when it leaves, closes on Esc through its `popup` row, and returns the focus on close.
describe('SlotContextMenu — focus and Esc', () => {
  const keymapClient = fakeKeybindingsClient(COMPETING).client
  let disposeKeymap: (() => void) | null = null
  beforeEach(() => {
    disposeKeymap = installKeybindings(keymapClient)
  })
  afterEach(() => {
    disposeKeymap?.()
    disposeKeymap = null
    globalEsc.live = false
    globalEsc.ran.mockClear()
    document.body.replaceChildren()
  })

  const button = (label: string, parent: HTMLElement = document.body) => {
    const b = document.createElement('button')
    b.textContent = label
    parent.appendChild(b)
    return b
  }
  const menuEl = () => document.querySelector('[role="menu"][data-engram-overlay]') as HTMLElement
  const openMenu = (onClose: () => void = vi.fn(), items = [item('slot.close')], container?: HTMLElement) =>
    render(
      <SlotContextMenu x={0} y={0} items={items} ctx={{ viewId: 'v1', slotId: 's1', agentId: null }} onClose={onClose} />,
      container ? { container } : undefined,
    )

  it('takes the focus on the menu element itself, not an item — a container row keeps its flyout closed', () => {
    openMenu(vi.fn(), [item('container:c', { title: 'c', children: [item('kid')] }), item('slot.close')])
    expect(document.activeElement).toBe(menuEl())
    expect(document.querySelector('[data-slot-menu-flyout="container:c"]')).toBeNull()
  })

  it('Esc in the menu closes it through its popup row, ahead of a user global Esc row (the key is consumed)', () => {
    globalEsc.live = true
    const onClose = vi.fn()
    openMenu(onClose)
    expect(fireEvent.keyDown(menuEl(), { key: 'Escape' })).toBe(false)
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(globalEsc.ran).not.toHaveBeenCalled()
  })

  it('is the topmost registered open popup only while open', () => {
    expect(topmostOpenPopup()).toBeUndefined()
    const view = openMenu()
    expect(topmostOpenPopup()?.element).toBe(menuEl())
    view.unmount()
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('a menu that could not take the focus at open does not register', () => {
    const focus = HTMLElement.prototype.focus
    vi.spyOn(HTMLElement.prototype, 'focus').mockImplementation(function (this: HTMLElement, opts?: FocusOptions) {
      if (!this.matches('[role="menu"]')) focus.call(this, opts)
    })
    openMenu()
    expect(document.activeElement).not.toBe(menuEl())
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('an outside focusin takes it out of the registry before the parent\'s close commits', () => {
    const outside = button('outside')
    const onClose = vi.fn()
    openMenu(onClose)
    expect(topmostOpenPopup()?.element).toBe(menuEl())
    act(() => outside.focus())
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(menuEl()).not.toBeNull()
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('an outside press takes it out of the registry before the parent\'s close commits', () => {
    const outside = button('outside')
    const onClose = vi.fn()
    openMenu(onClose)
    fireEvent.mouseDown(outside)
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(menuEl()).not.toBeNull()
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('its focused row removed drops the focus to the body without a focusin — Esc there closes it through the global row', () => {
    const onClose = vi.fn()
    const ctx = { viewId: 'v1', slotId: 's1', agentId: null }
    const view = render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('container:c', { title: 'c', children: [item('kid')] }), item('slot.close')]}
        ctx={ctx}
        onClose={onClose}
      />,
    )
    const containerRow = screen.getByText('c').closest('[role="menuitem"]') as HTMLElement
    act(() => containerRow.focus())
    view.rerender(<SlotContextMenu x={0} y={0} items={[item('slot.close')]} ctx={ctx} onClose={onClose} />)
    expect(document.activeElement).toBe(document.body)
    expect(onClose).not.toHaveBeenCalled()
    // A live user global Esc row shadows the default there — the key went the global path.
    globalEsc.live = true
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(globalEsc.ran).toHaveBeenCalledTimes(1)
    expect(onClose).not.toHaveBeenCalled()
    globalEsc.live = false
    expect(fireEvent.keyDown(document.body, { key: 'Escape' })).toBe(false)
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('focus moving outside closes it, and the focus stays where it went', () => {
    const outside = button('outside')
    const onClose = vi.fn()
    openMenu(onClose)
    act(() => outside.focus())
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(document.activeElement).toBe(outside)
  })

  it('on close with the focus inside the menu, it goes back to the element that had it before opening', () => {
    const opener = button('opener')
    act(() => opener.focus())
    const view = openMenu()
    expect(document.activeElement).toBe(menuEl())
    view.unmount()
    expect(document.activeElement).toBe(opener)
  })

  it('on close with the focus already elsewhere (an item moved it), the focus is not taken back', () => {
    const opener = button('opener')
    const field = button('moved-to')
    act(() => opener.focus())
    const view = openMenu()
    act(() => field.focus())
    view.unmount()
    expect(document.activeElement).toBe(field)
  })

  it('on close with the opener gone, the tabIndex -1 element of the slot\'s frame takes the focus', () => {
    const frame = document.createElement('div')
    frame.className = 'engram-slot-frame'
    frame.setAttribute('data-slot-id', 's1')
    const root = document.createElement('div')
    root.tabIndex = -1
    frame.appendChild(root)
    const opener = button('opener', frame)
    const menuHost = document.createElement('div')
    frame.appendChild(menuHost)
    document.body.appendChild(frame)
    expect(frame.matches(SLOT_FRAME_SELECTOR)).toBe(true)
    act(() => opener.focus())
    const view = openMenu(vi.fn(), [item('slot.close')], menuHost)
    opener.remove()
    view.unmount()
    expect(document.activeElement).toBe(root)
  })

  it('on close with the opener refusing the focus (disabled), the tabIndex -1 element of the slot\'s frame takes it', () => {
    const frame = document.createElement('div')
    frame.className = 'engram-slot-frame'
    frame.setAttribute('data-slot-id', 's1')
    const root = document.createElement('div')
    root.tabIndex = -1
    frame.appendChild(root)
    const opener = button('opener', frame)
    const menuHost = document.createElement('div')
    frame.appendChild(menuHost)
    document.body.appendChild(frame)
    expect(frame.matches(SLOT_FRAME_SELECTOR)).toBe(true)
    act(() => opener.focus())
    const view = openMenu(vi.fn(), [item('slot.close')], menuHost)
    opener.disabled = true
    view.unmount()
    expect(document.activeElement).toBe(root)
  })

  it('an item returns the focus to the opener before it runs — a command that records the focused element sees the opener', () => {
    const opener = button('opener')
    act(() => opener.focus())
    let focusedAtRun: Element | null = null
    dispatchMock.fireAndForget.mockImplementationOnce(() => {
      focusedAtRun = document.activeElement
    })
    openMenu()
    expect(document.activeElement).toBe(menuEl())
    fireEvent.click(screen.getByText('slot.close'))
    expect(focusedAtRun).toBe(opener)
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

  it('danger marks the row red at the top level and in a submenu; a row without it is plain', () => {
    render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[item('ends', { danger: true }), item('plain'), item('container:c', { title: 'c', children: [item('kid', { danger: true })] })]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: 'a1' }}
        onClose={vi.fn()}
      />,
    )
    fireEvent.mouseEnter(screen.getByText('c'))
    const red = (label: string) => screen.getByText(label).closest('[role="menuitem"]')!.hasAttribute('data-danger')
    expect([red('ends'), red('plain'), red('kid')]).toEqual([true, false, true])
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

  it('neither side fits → the wider side, pulled into the viewport (covering as little of the row as it can)', () => {
    // Row 600..700 in a 1000 window, flyout 650: 300 room right, 600 left → left side, at the margin.
    expect(flyoutPosition(600, 700, 100, 650, FH, VW, VH).left).toBe(4)
    // Row 300..400: 600 room right, 300 left → right side, pulled in to the window's right margin.
    expect(flyoutPosition(300, 400, 100, 650, FH, VW, VH).left).toBe(VW - 650 - 4)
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

// R12: each item shows the key that would run its command in the slot the menu was opened on — the chain of the slot content's
//   innermost keyboard area, and only rows that act on this slot.
describe('SlotContextMenu — key labels', () => {
  register({ id: 'test.menuCmd', title: () => 'menu cmd', run: () => {} })
  register({ id: 'test.other', title: () => 'other', run: () => {} })
  register({ id: 'test.child', title: () => 'child', run: () => {} })

  const SLOT_ROW = { key: 'ctrl+shift+y', area: 'slot', command: 'test.menuCmd' }
  /** A row on SLOT_ROW's key in `area` for another command — it takes the key wherever `area` is in the place's chain. */
  const taken = (area: string) => ({ key: 'ctrl+shift+y', area, command: 'test.other' })
  const CHAT = <div data-rich-live="1" data-agent-id="a1" />

  /** The slot as `LayoutLeaf` draws it in its tab canvas: the menu inside the border element, after the content root. */
  function Slot({ client, content, items }: { client: KeybindingsClient; content: ReactNode; items: ResolvedSlotMenuItem[] }) {
    return (
      <div data-view-id="v1">
        <div className="engram-slot-frame" data-slot-id="s1">
          <div data-slot-border="">
            {content}
            <SlotContextMenu x={0} y={0} items={items} ctx={{ viewId: 'v1', slotId: 's1', agentId: 'a1' }} onClose={vi.fn()} keybindings={client} />
          </div>
        </div>
      </div>
    )
  }
  function openIn(client: KeybindingsClient, content: ReactNode = CHAT, items = [item('test.menuCmd')]) {
    return render(<Slot client={client} content={content} items={items} />)
  }
  const keysOf = (...rows: unknown[]) => fakeKeybindingsClient(keybindingsSnapshot(1, rows)).client
  const row = (id: string) => document.querySelector(`[data-slot-menu-item="${id}"]`) as HTMLElement
  const keyOn = (id: string) => row(id).querySelector<HTMLElement>('[data-slot-menu-key]')

  afterEach(() => {
    document.body.replaceChildren()
  })

  it('shows the key right-aligned after the title, in the menu format (Ctrl+Shift+Y)', () => {
    openIn(keysOf(SLOT_ROW))
    const key = keyOn('test.menuCmd')
    expect(key?.textContent).toBe('Ctrl+Shift+Y')
    expect(key?.style.marginLeft).toBe('auto')
    expect(row('test.menuCmd').style.display).toBe('flex')
    expect(row('test.menuCmd').lastElementChild).toBe(key)
  })

  it('a command with no key in that place shows none', () => {
    openIn(fakeKeybindingsClient(null).client)
    expect(keyOn('test.menuCmd')).toBeNull()
    expect(row('test.menuCmd').textContent).toBe('test.menuCmd')
  })

  it("the place is the content's chain: a chat row on that key for another command hides it; a popup row does not", () => {
    const view = openIn(keysOf(SLOT_ROW, taken('chat')))
    expect(keyOn('test.menuCmd')).toBeNull()
    view.unmount()
    openIn(keysOf(SLOT_ROW, taken('popup')))
    expect(keyOn('test.menuCmd')?.textContent).toBe('Ctrl+Shift+Y')
  })

  it("the place is the content's innermost keyboard area: a terminal's .xterm, the graph's canvas", () => {
    const terminal = (
      <div data-agent-id="a1">
        <div className="xterm" />
      </div>
    )
    const view = openIn(keysOf(SLOT_ROW, taken('terminal')), terminal)
    expect(keyOn('test.menuCmd')).toBeNull()
    view.unmount()
    const graph = (
      <div data-reference-graph-slot="">
        <div data-reference-graph="" />
      </div>
    )
    openIn(keysOf(SLOT_ROW, taken('referenceGraph')), graph)
    expect(keyOn('test.menuCmd')).toBeNull()
  })

  it('a row whose args name another slot or agent is not shown; one naming this slot is', () => {
    const view = openIn(keysOf({ ...SLOT_ROW, args: { slotId: 's2', viewId: 'v1' } }))
    expect(keyOn('test.menuCmd')).toBeNull()
    view.unmount()
    const other = openIn(keysOf({ ...SLOT_ROW, args: { agentId: 'a2' } }))
    expect(keyOn('test.menuCmd')).toBeNull()
    other.unmount()
    openIn(keysOf({ ...SLOT_ROW, args: { slotId: 's1', viewId: 'v1' } }))
    expect(keyOn('test.menuCmd')?.textContent).toBe('Ctrl+Shift+Y')
  })

  it("a command that needs the slot's agent shows its key only where the key gets one: a chat or a terminal, not a DOM view or a veil", () => {
    register({ id: 'test.kill', title: () => 'kill', requires: ['agentId'], run: () => {} })
    const keys = keysOf({ key: 'ctrl+k', area: 'slot', command: 'test.kill' })
    const terminal = (
      <div data-agent-id="a1">
        <div className="xterm" />
      </div>
    )
    const places: [string, ReactNode, string | null][] = [
      ['chat', CHAT, 'Ctrl+K'],
      ['terminal', terminal, 'Ctrl+K'],
      ['DOM view', <pre key="dom" />, null],
      ['connecting', <span key="c" className="engram-status-text" />, null],
      ['stopped veil', <div key="v" data-slot-unavailable-veil="" />, null],
    ]
    for (const [name, content, shown] of places) {
      const view = openIn(keys, content, [item('test.kill')])
      expect([name, keyOn('test.kill')?.textContent ?? null]).toEqual([name, shown])
      view.unmount()
    }
  })

  it('an open menu follows a keybindings change: a rebind shows the new key, an unbind shows none', () => {
    const keys = fakeKeybindingsClient(keybindingsSnapshot(1, [SLOT_ROW]))
    openIn(keys.client)
    act(() => keys.set(keybindingsSnapshot(2, [SLOT_ROW, { key: 'f6', area: 'slot', command: 'test.menuCmd' }])))
    expect(keyOn('test.menuCmd')?.textContent).toBe('F6')
    act(() => keys.set(keybindingsSnapshot(3, [SLOT_ROW, { key: 'ctrl+shift+y', area: 'slot', command: null }])))
    expect(keyOn('test.menuCmd')).toBeNull()
  })

  it("an open menu follows the slot's content: chat replaced by an empty slot under it", async () => {
    const client = keysOf(SLOT_ROW, taken('chat'))
    const items = [item('test.menuCmd')]
    const view = openIn(client, CHAT, items)
    expect(keyOn('test.menuCmd')).toBeNull()
    await act(async () => view.rerender(<Slot client={client} content={<span />} items={items} />))
    expect(keyOn('test.menuCmd')?.textContent).toBe('Ctrl+Shift+Y')
  })

  it('a flyout child shows its key too', () => {
    openIn(keysOf({ key: 'f7', area: 'slot', command: 'test.child' }), CHAT, [
      item('container:c', { title: 'c', children: [item('test.child')] }),
    ])
    fireEvent.mouseEnter(document.querySelector('[data-slot-menu-container="container:c"]')!)
    expect(keyOn('test.child')?.textContent).toBe('F7')
  })

  describe('placement with the keys', () => {
    const KEYLESS_W = 100
    const KEY_W = 80
    const FLYOUT_W = 120
    const rect = (left: number, top: number, width: number, height: number) =>
      ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) }) as DOMRect
    /** Natural width: wider by KEY_W when a key is shown in this box (the menu's own rows, or the flyout's). */
    const natural = (el: HTMLElement, base: number) => {
      const own = el.matches('[data-slot-menu-flyout]') ? el : null
      const keys = [...el.querySelectorAll('[data-slot-menu-key]')].filter(k => k.closest('[data-slot-menu-flyout]') === own)
      return base + (keys.length > 0 ? KEY_W : 0)
    }
    /**
     * A fixed box at its style coordinates; with no `max-content` width it shrinks to the room left of the window edge, and a
     * `calc(100vw - Npx)` (flyout) or `Npx` (`FloatingLayer`) max width caps it (its titles wrap).
     */
    const fixedBox = (el: HTMLElement, base: number, height: number) => {
      const left = parseFloat(el.style.left) || 0
      let width = el.style.width === 'max-content' ? natural(el, base) : Math.min(natural(el, base), window.innerWidth - left)
      const cap = /^calc\(100vw - (\d+)px\)$/.exec(el.style.maxWidth)
      if (cap) width = Math.min(width, window.innerWidth - Number(cap[1]))
      const px = /^(\d+)px$/.exec(el.style.maxWidth)
      if (px) width = Math.min(width, Number(px[1]))
      return rect(left, parseFloat(el.style.top) || 0, width, height)
    }
    let menuBase = KEYLESS_W
    let flyoutBase = FLYOUT_W
    const innerWidth = window.innerWidth
    afterEach(() => {
      menuBase = KEYLESS_W
      flyoutBase = FLYOUT_W
      Object.defineProperty(window, 'innerWidth', { value: innerWidth, configurable: true, writable: true })
    })
    beforeEach(() => {
      vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
        if (this.matches('[role="menu"][data-engram-overlay]')) return fixedBox(this, menuBase, 60)
        if (this.matches('[data-slot-menu-flyout]')) return fixedBox(this, flyoutBase, 40)
        const menu = this.closest<HTMLElement>('[role="menu"][data-engram-overlay]')
        if (this.matches('[data-slot-menu-container]') && menu) {
          const m = menu.getBoundingClientRect()
          return rect(m.left, m.top, m.width, 20)
        }
        return rect(0, 0, 0, 0)
      })
    })
    const menuEl = () => document.querySelector<HTMLElement>('[role="menu"][data-engram-overlay]')!
    const flyoutEl = () => document.querySelector<HTMLElement>('[data-slot-menu-flyout="container:c"]')!

    it('is placed by its width with the keys: near the right edge it flips left', () => {
      const x = window.innerWidth - 174
      render(
        <div className="engram-slot-frame" data-slot-id="s1">
          <div data-slot-border="">
            {CHAT}
            <SlotContextMenu x={x} y={10} items={[item('test.menuCmd')]} ctx={{ viewId: 'v1', slotId: 's1' }} onClose={vi.fn()} keybindings={keysOf(SLOT_ROW)} />
          </div>
        </div>,
      )
      expect(keyOn('test.menuCmd')).not.toBeNull()
      expect(menuEl().style.left).toBe(`${x - ANCHOR_GAP - (KEYLESS_W + KEY_W)}px`)
    })

    it("an open flyout follows its row when the parent menu widens with a key", () => {
      const keys = fakeKeybindingsClient(null)
      const x = 500
      render(
        <div className="engram-slot-frame" data-slot-id="s1">
          <div data-slot-border="">
            {CHAT}
            <SlotContextMenu
              x={x}
              y={10}
              items={[item('test.menuCmd'), item('container:c', { title: 'c', children: [item('test.child')] })]}
              ctx={{ viewId: 'v1', slotId: 's1' }}
              onClose={vi.fn()}
              keybindings={keys.client}
            />
          </div>
        </div>,
      )
      fireEvent.mouseEnter(document.querySelector('[data-slot-menu-container="container:c"]')!)
      expect(flyoutEl().style.left).toBe(`${x + ANCHOR_GAP + KEYLESS_W}px`)
      act(() => keys.set(keybindingsSnapshot(1, [SLOT_ROW])))
      expect(flyoutEl().style.left).toBe(`${x + ANCHOR_GAP + KEYLESS_W + KEY_W}px`)
    })

    it('an open flyout near the right edge flips left when a child key widens it', () => {
      const keys = fakeKeybindingsClient(null)
      const x = 750
      render(
        <div className="engram-slot-frame" data-slot-id="s1">
          <div data-slot-border="">
            {CHAT}
            <SlotContextMenu
              x={x}
              y={10}
              items={[item('container:c', { title: 'c', children: [item('test.child')] })]}
              ctx={{ viewId: 'v1', slotId: 's1' }}
              onClose={vi.fn()}
              keybindings={keys.client}
            />
          </div>
        </div>,
      )
      fireEvent.mouseEnter(document.querySelector('[data-slot-menu-container="container:c"]')!)
      const rowLeft = x + ANCHOR_GAP
      expect(flyoutEl().style.left).toBe(`${rowLeft + KEYLESS_W}px`)
      act(() => keys.set(keybindingsSnapshot(1, [{ key: 'f7', area: 'slot', command: 'test.child' }])))
      expect(flyoutEl().style.left).toBe(`${rowLeft - (FLYOUT_W + KEY_W)}px`)
    })

    it('on a window narrower than the menu and its flyout, both stay inside it', () => {
      Object.defineProperty(window, 'innerWidth', { value: 300, configurable: true, writable: true })
      menuBase = 500
      flyoutBase = 500
      render(
        <div className="engram-slot-frame" data-slot-id="s1">
          <div data-slot-border="">
            {CHAT}
            <SlotContextMenu
              x={100}
              y={10}
              items={[item('container:c', { title: 'c', children: [item('test.child')] })]}
              ctx={{ viewId: 'v1', slotId: 's1' }}
              onClose={vi.fn()}
              keybindings={fakeKeybindingsClient(null).client}
            />
          </div>
        </div>,
      )
      fireEvent.mouseEnter(document.querySelector('[data-slot-menu-container="container:c"]')!)
      for (const box of [menuEl().getBoundingClientRect(), flyoutEl().getBoundingClientRect()]) {
        expect(box.left).toBeGreaterThanOrEqual(4)
        expect(box.right).toBeLessThanOrEqual(300)
      }
    })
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
