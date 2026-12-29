import { act, cleanup, fireEvent, render } from '@testing-library/react'
import { StrictMode, useState, type MouseEvent } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
// ADR-0530: registers `popup.close` and its `popup` / `global` Esc rows.
import '../../keymap/coreBindings'
import { topmostOpenPopup } from '../../keymap/openPopups'
import ContextMenu, { SUBMENU_CLOSE_DELAY_MS, type ContextMenuItem } from './ContextMenu'
import { FLOATING_MARGIN } from './floatingPlacement'
import { TabShownContext } from './tabShown'

afterEach(cleanup)

const row = (id: string) => document.querySelector(`[data-context-menu-item="${id}"]`) as HTMLElement

describe('ContextMenu — the shared menu (PRD R59 · ADR-0493)', () => {
  it("renders in the window's top layer by default, not inside the caller", () => {
    const { container } = render(
      <div data-testid="host">
        <ContextMenu x={10} y={10} items={[{ id: 'a', label: 'A', onSelect: () => {} }]} onClose={() => {}} />
      </div>,
    )
    expect(container.querySelector('[role="menu"]')).toBeNull()
    expect(document.body.querySelector('[role="menu"]')).not.toBeNull()
  })

  it("a contextmenu inside the menu goes no further — the box behind it opens no menu of its own (the Menu key's keyup lands here)", () => {
    const behind = vi.fn()
    render(
      <div onContextMenu={behind}>
        <ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A', onSelect: () => {} }]} onClose={() => {}} />
      </div>,
    )
    expect(fireEvent.contextMenu(row('a'))).toBe(false)
    expect(fireEvent.contextMenu(document.querySelector('[role="menu"]') as HTMLElement)).toBe(false)
    expect(behind).not.toHaveBeenCalled()
  })

  it('a click or a double click inside the menu, on its padding or a submenu row too, does not reach the row it was opened from', () => {
    const behind = vi.fn()
    render(
      <div onClick={behind} onDoubleClick={behind}>
        <ContextMenu x={0} y={0} items={[{ id: 'new', label: 'New', children: [{ id: 'a', label: 'A' }] }]} onClose={() => {}} />
      </div>,
    )
    for (const el of [document.querySelector('[role="menu"]')!, document.querySelector('[data-context-menu-container="new"] [role="menuitem"]')!]) {
      fireEvent.click(el)
      fireEvent.doubleClick(el)
    }
    expect(behind).not.toHaveBeenCalled()
  })

  it("opened for a row's rectangle it sits under the row at its left edge, and above it — clear of the row — when there is no room below", () => {
    const menuSize = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      return this.getAttribute('role') === 'menu' ? new DOMRect(0, 0, 150, 100) : new DOMRect(0, 0, 0, 0)
    })
    const items = [{ id: 'a', label: 'A', onSelect: () => {} }]
    const below = render(<ContextMenu rect={{ left: 20, top: 100, right: 220, bottom: 124 }} items={items} onClose={() => {}} />)
    const box = () => document.querySelector<HTMLElement>('[role="menu"]')!
    expect(parseFloat(box().style.left)).toBe(20)
    expect(parseFloat(box().style.top)).toBeGreaterThanOrEqual(124)
    below.unmount()

    const bottom = window.innerHeight
    render(<ContextMenu rect={{ left: 20, top: bottom - 30, right: 220, bottom: bottom - 6 }} items={items} onClose={() => {}} />)
    expect(parseFloat(box().style.top) + 100).toBeLessThanOrEqual(bottom - 30)
    menuSize.mockRestore()
  })

  it('a row runs its action and closes; a disabled row neither runs nor closes', () => {
    const run = vi.fn()
    const off = vi.fn()
    const onClose = vi.fn()
    const items: ContextMenuItem[] = [
      { id: 'run', label: 'Run', onSelect: run },
      { id: 'off', label: 'Off', onSelect: off, disabled: true, separatorBefore: true },
    ]
    render(<ContextMenu x={0} y={0} items={items} onClose={onClose} />)
    fireEvent.click(row('off'))
    expect(off).not.toHaveBeenCalled()
    expect(onClose).not.toHaveBeenCalled()
    expect(row('off').getAttribute('aria-disabled')).toBe('true')
    expect(row('off').hasAttribute('data-context-menu-disabled')).toBe(true)
    fireEvent.click(row('run'))
    expect(run).toHaveBeenCalledTimes(1)
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(document.querySelectorAll('[role="separator"]')).toHaveLength(1)
  })

  // The attribute is the behaviour: `uiParts.css` draws the red text from it.
  it('a danger row is marked for the red look and runs like any other', () => {
    const remove = vi.fn()
    render(
      <ContextMenu
        x={0}
        y={0}
        items={[
          { id: 'edit', label: 'Edit…' },
          { id: 'remove', label: 'Remove…', danger: true, onSelect: remove },
        ]}
        onClose={() => {}}
      />,
    )
    expect(row('edit').hasAttribute('data-danger')).toBe(false)
    expect(row('remove').hasAttribute('data-danger')).toBe(true)
    fireEvent.click(row('remove'))
    expect(remove).toHaveBeenCalledTimes(1)
  })

  it('a check row is a menuitemcheckbox with its state; a plain row is a menuitem', () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        items={[
          { id: 'on', label: 'On', checked: true },
          { id: 'plain', label: 'Plain' },
        ]}
        onClose={() => {}}
      />,
    )
    expect(row('on').getAttribute('role')).toBe('menuitemcheckbox')
    expect(row('on').getAttribute('aria-checked')).toBe('true')
    expect(row('plain').getAttribute('role')).toBe('menuitem')
  })

  it('a submenu opens on hover and its row runs the same way', () => {
    const child = vi.fn()
    const onClose = vi.fn()
    render(
      <ContextMenu
        x={0}
        y={0}
        items={[{ id: 'new', label: 'New', children: [{ id: 'folder', label: 'Folder', onSelect: child }] }]}
        onClose={onClose}
      />,
    )
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    fireEvent.mouseEnter(document.querySelector('[data-context-menu-container="new"]') as HTMLElement)
    expect(document.querySelector('[data-context-menu-flyout="new"]')).not.toBeNull()
    fireEvent.click(row('folder'))
    expect(child).toHaveBeenCalledTimes(1)
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  // T-280: jsdom lays nothing out, so the cap and the scroll are read off the style.
  it('both submenu levels are capped at the window height and scroll inside', () => {
    render(
      <ContextMenu
        x={10}
        y={10}
        onClose={() => {}}
        items={[{ id: 'one', label: 'One', children: [{ id: 'two', label: 'Two', children: [{ id: 'three', label: 'Three' }] }] }]}
      />,
    )
    for (const id of ['one', 'two']) {
      fireEvent.mouseEnter(document.querySelector(`[data-context-menu-container="${id}"]`)!)
      const { maxHeight, overflow } = document.querySelector<HTMLElement>(`[data-context-menu-flyout="${id}"]`)!.style
      expect({ maxHeight, overflow }, id).toEqual({ maxHeight: `calc(100vh - ${2 * FLOATING_MARGIN}px)`, overflow: 'auto' })
    }
  })

  it('a disabled submenu row opens neither on hover nor on focus', () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        items={[{ id: 'new', label: 'New', disabled: true, children: [{ id: 'folder', label: 'Folder', onSelect: () => {} }] }]}
        onClose={() => {}}
      />,
    )
    const container = document.querySelector('[data-context-menu-container="new"]') as HTMLElement
    fireEvent.mouseEnter(container)
    const row = container.querySelector('[role="menuitem"]') as HTMLElement
    fireEvent.focus(row)
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    expect(row.getAttribute('aria-disabled')).toBe('true')
    expect(row.hasAttribute('data-context-menu-disabled')).toBe(true)
  })

  it('a submenu disabled while open closes, and enabling it again does not reopen it', () => {
    const menu = (disabled: boolean) => (
      <ContextMenu
        x={0}
        y={0}
        items={[{ id: 'new', label: 'New', disabled, children: [{ id: 'folder', label: 'Folder', onSelect: () => {} }] }]}
        onClose={() => {}}
      />
    )
    const { rerender } = render(menu(false))
    const container = document.querySelector('[data-context-menu-container="new"]') as HTMLElement
    const parent = () => container.querySelector('[role="menuitem"]') as HTMLElement
    const flyout = () => document.querySelector('[data-context-menu-flyout="new"]')
    fireEvent.mouseEnter(container)
    expect(parent().getAttribute('aria-expanded')).toBe('true')
    expect(flyout()).not.toBeNull()
    rerender(menu(true))
    expect(parent().getAttribute('aria-expanded')).toBe('false')
    expect(flyout()).toBeNull()
    rerender(menu(false))
    expect(parent().getAttribute('aria-expanded')).toBe('false')
    expect(flyout()).toBeNull()
  })

  // ADR-0514: two submenu levels at most — a third level is not drawn.
  it('a submenu row opens a second-level flyout; a row with children inside that flyout is a plain row', () => {
    const deep = vi.fn()
    render(
      <ContextMenu
        x={0}
        y={0}
        items={[
          {
            id: 'one',
            label: 'One',
            children: [{ id: 'two', label: 'Two', children: [{ id: 'three', label: 'Three', onSelect: deep, children: [{ id: 'four', label: 'Four' }] }] }],
          },
        ]}
        onClose={() => {}}
      />,
    )
    fireEvent.mouseEnter(document.querySelector('[data-context-menu-container="one"]') as HTMLElement)
    fireEvent.mouseEnter(document.querySelector('[data-context-menu-container="two"]') as HTMLElement)
    expect(document.querySelector('[data-context-menu-flyout="two"]')).not.toBeNull()
    expect(document.querySelector('[data-context-menu-container="three"]')).toBeNull()
    expect(row('three').getAttribute('aria-haspopup')).toBeNull()
    fireEvent.mouseEnter(row('three'))
    expect(document.querySelector('[data-context-menu-flyout="three"]')).toBeNull()
    fireEvent.click(row('three'))
    expect(deep).toHaveBeenCalledTimes(1)
  })

  it('a press outside closes it; a press inside does not', () => {
    const onClose = vi.fn()
    render(<ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A' }]} onClose={onClose} />)
    fireEvent.mouseDown(row('a'))
    expect(onClose).not.toHaveBeenCalled()
    fireEvent.mouseDown(document.body)
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('the marker prefix names the row attributes', () => {
    render(<ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A' }]} onClose={() => {}} markerPrefix="tree-menu" />)
    expect(document.querySelector('[data-tree-menu-item="a"]')).not.toBeNull()
  })
})

/** The menu takes the focus as soon as the layer has placed (and shown) it; a frame later everything it did has settled. */
async function nextFrame() {
  await act(async () => {
    await new Promise(resolve => requestAnimationFrame(() => resolve(null)))
  })
}

/** A focused opener, and a menu that unmounts when it closes. */
function Opened({ items, outer }: { items: ContextMenuItem[]; outer?: () => void }) {
  const [open, setOpen] = useState(true)
  return (
    <div onKeyDown={outer}>
      {open ? <ContextMenu x={0} y={0} items={items} onClose={() => setOpen(false)} /> : null}
    </div>
  )
}

function opener(): HTMLButtonElement {
  const button = document.createElement('button')
  button.textContent = 'opener'
  document.body.appendChild(button)
  button.focus()
  return button
}

const menu = () => document.querySelector('[role="menu"]') as HTMLElement | null
const press = (key: string) => fireEvent.keyDown(document.activeElement!, { key })

describe('ContextMenu — keyboard', () => {
  afterEach(() => document.body.querySelectorAll('button').forEach(b => b.remove()))

  it('takes the focus when it opens; ↓ / ↑ wrap over the enabled rows and Home / End go to the ends', async () => {
    opener()
    const items: ContextMenuItem[] = [
      { id: 'a', label: 'A' },
      { id: 'b', label: 'B', disabled: true },
      { id: 'c', label: 'C' },
    ]
    render(<Opened items={items} />)
    await nextFrame()
    expect(document.activeElement).toBe(menu())
    press('ArrowDown')
    expect(document.activeElement).toBe(row('a'))
    press('ArrowDown')
    expect(document.activeElement).toBe(row('c'))
    press('ArrowDown')
    expect(document.activeElement).toBe(row('a'))
    press('ArrowUp')
    expect(document.activeElement).toBe(row('c'))
    press('Home')
    expect(document.activeElement).toBe(row('a'))
    press('End')
    expect(document.activeElement).toBe(row('c'))
  })

  it('Enter and Space run the focused row and close the menu; the focus goes back to the opener', async () => {
    for (const key of ['Enter', ' ']) {
      const back = opener()
      const run = vi.fn()
      render(<Opened items={[{ id: 'run', label: 'Run', onSelect: run }]} />)
      await nextFrame()
      press('ArrowDown')
      press(key)
      expect(run, key).toHaveBeenCalledTimes(1)
      expect(menu(), key).toBeNull()
      expect(document.activeElement, key).toBe(back)
      cleanup()
    }
  })

  it('Esc and Tab close it with the focus back on the opener; the keys it handles reach neither the tree around it nor the window', async () => {
    for (const key of ['Escape', 'Tab']) {
      const back = opener()
      const outer = vi.fn()
      const onWindow = vi.fn()
      window.addEventListener('keydown', onWindow)
      render(<Opened items={[{ id: 'a', label: 'A' }]} outer={outer} />)
      await nextFrame()
      press('ArrowDown')
      press(key)
      window.removeEventListener('keydown', onWindow)
      expect(menu(), key).toBeNull()
      expect(document.activeElement, key).toBe(back)
      expect(outer, key).not.toHaveBeenCalled()
      expect(onWindow, key).not.toHaveBeenCalled()
      cleanup()
    }
  })

  it('without a keymap (the launch-block window) Esc closes the flyout first, then the menu', async () => {
    opener()
    render(<Opened items={[{ id: 'new', label: 'New', children: [{ id: 'folder', label: 'Folder' }] }]} />)
    await nextFrame()
    press('ArrowDown')
    press('ArrowRight')
    expect(document.activeElement).toBe(row('folder'))
    press('Escape')
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    expect(menu()).not.toBeNull()
    press('Escape')
    expect(menu()).toBeNull()
  })

  // React hears no focus event during a commit, so a focus given back only when the menu unmounts leaves the tree behind it drawn as unfocused.
  it('Esc and a press outside give the focus back before the menu goes, so the opener hears it', async () => {
    const heard = vi.fn()
    function Owner() {
      const [open, setOpen] = useState(false)
      return (
        <>
          <div tabIndex={0} onFocus={heard} onClick={() => setOpen(true)}>
            open
          </div>
          {open ? <ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A' }]} onClose={() => setOpen(false)} /> : null}
        </>
      )
    }
    const view = render(<Owner />)
    const owner = view.getByText('open')
    act(() => owner.focus())
    for (const [how, close] of [
      ['Esc', () => press('Escape')],
      ['a press outside', () => fireEvent.mouseDown(document.body)],
    ] as const) {
      fireEvent.click(owner)
      await nextFrame()
      expect(document.activeElement, how).toBe(menu())
      heard.mockClear()
      close()
      expect(menu(), how).toBeNull()
      expect(heard, how).toHaveBeenCalledTimes(1)
    }
  })

  it('asks to close once: the focus going back to the opener is no second close', async () => {
    const back = opener()
    const onClose = vi.fn()
    function Once() {
      const [open, setOpen] = useState(true)
      const close = () => {
        onClose()
        setOpen(false)
      }
      return open ? <ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A' }]} onClose={close} /> : null
    }
    render(<Once />)
    await nextFrame()
    press('Escape')
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(back)
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  // Moving the focus closes the open menu, and the same handler opens one: both updates land in one render, so the instance stays.
  it.each(['a press outside', 'Escape', 'Tab', 'a row'])('opened again in the same update as its close, it is a new opening: %s closes it', async how => {
    const onClose = vi.fn()
    function Owner() {
      const [at, setAt] = useState<{ x: number; y: number } | null>(null)
      // The same point each time: the layer reports no new place, so the menu itself has to take the focus again.
      const open = (e: MouseEvent<HTMLElement>) => {
        e.currentTarget.focus()
        setAt({ x: 10, y: 0 })
      }
      const close = () => {
        onClose()
        setAt(null)
      }
      return (
        <>
          <div data-testid="first" tabIndex={0} onContextMenu={open} />
          <div data-testid="second" tabIndex={0} onContextMenu={open} />
          {at !== null ? <ContextMenu {...at} items={[{ id: 'a', label: 'A' }]} onClose={close} /> : null}
        </>
      )
    }
    const view = render(<Owner />)
    fireEvent.contextMenu(view.getByTestId('first'))
    await nextFrame()
    const kept = menu()
    press('ArrowDown')
    fireEvent.contextMenu(view.getByTestId('second'))
    await nextFrame()
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(menu()).toBe(kept)
    expect(document.activeElement).toBe(kept)
    expect(topmostOpenPopup()?.element).toBe(kept)

    if (how === 'a press outside') fireEvent.mouseDown(document.body)
    else if (how === 'a row') fireEvent.click(row('a'))
    else press(how)
    expect(menu()).toBeNull()
    expect(onClose).toHaveBeenCalledTimes(2)
    expect(topmostOpenPopup()).toBeUndefined()
    // Back at the opener of the second opening, not of the first.
    expect(document.activeElement).toBe(view.getByTestId('second'))
  })

  it('a close asked for while its tab is being hidden is no new opening: it stays out of the open popups', async () => {
    opener()
    const onClose = vi.fn()
    const inTab = (shown: boolean) => (
      <TabShownContext value={shown}>
        <ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A' }]} onClose={onClose} />
      </TabShownContext>
    )
    const view = render(inTab(true))
    await nextFrame()
    expect(topmostOpenPopup()?.element).toBe(menu())
    view.rerender(inTab(false))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('a menu its owner takes away gives the focus back and asks nothing', async () => {
    const back = opener()
    const onClose = vi.fn()
    const view = render(<ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A' }]} onClose={onClose} />)
    await nextFrame()
    view.unmount()
    expect(document.activeElement).toBe(back)
    expect(onClose).not.toHaveBeenCalled()
  })

  it('→ opens a submenu with the focus on its first row; ← closes it onto its row; Esc in it closes only the submenu', async () => {
    opener()
    const child = vi.fn()
    render(
      <Opened
        items={[
          { id: 'new', label: 'New', children: [{ id: 'off', label: 'Off', disabled: true }, { id: 'folder', label: 'Folder', onSelect: child }] },
          { id: 'other', label: 'Other' },
        ]}
      />,
    )
    await nextFrame()
    press('ArrowDown')
    const parent = document.querySelector('[data-context-menu-container="new"] [role="menuitem"]') as HTMLElement
    expect(document.activeElement).toBe(parent)
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    press('ArrowRight')
    expect(document.activeElement).toBe(row('folder'))
    press('ArrowLeft')
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    expect(document.activeElement).toBe(parent)
    press('Enter')
    expect(document.activeElement).toBe(row('folder'))
    press('ArrowDown')
    expect(document.activeElement).toBe(row('folder'))
    press('Escape')
    expect(document.activeElement).toBe(parent)
    expect(menu()).not.toBeNull()
    press('ArrowRight')
    press('Enter')
    expect(child).toHaveBeenCalledTimes(1)
    expect(menu()).toBeNull()
  })

  it('↓ from a row whose submenu is open closes that submenu', async () => {
    opener()
    render(<Opened items={[{ id: 'new', label: 'New', children: [{ id: 'folder', label: 'Folder' }] }, { id: 'other', label: 'Other' }]} />)
    await nextFrame()
    press('ArrowDown')
    fireEvent.mouseEnter(document.querySelector('[data-context-menu-container="new"]') as HTMLElement)
    expect(document.querySelector('[data-context-menu-flyout="new"]')).not.toBeNull()
    press('ArrowDown')
    expect(document.activeElement).toBe(row('other'))
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
  })

  it('a window resize closing a submenu that holds the focus puts the focus on its row, so the arrows still work', async () => {
    opener()
    render(<Opened items={[{ id: 'new', label: 'New', children: [{ id: 'folder', label: 'Folder' }] }, { id: 'other', label: 'Other' }]} />)
    await nextFrame()
    press('ArrowDown')
    press('ArrowRight')
    expect(document.activeElement).toBe(row('folder'))
    act(() => {
      window.dispatchEvent(new Event('resize'))
    })
    const parent = document.querySelector('[data-context-menu-container="new"] [role="menuitem"]') as HTMLElement
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    expect(document.activeElement).toBe(parent)
    press('ArrowDown')
    expect(document.activeElement).toBe(row('other'))
  })

  it('the pointer leaving a submenu that holds the focus puts the focus on its row, so Esc still closes the menu', async () => {
    const back = opener()
    render(<Opened items={[{ id: 'new', label: 'New', children: [{ id: 'folder', label: 'Folder' }] }]} />)
    await nextFrame()
    press('ArrowDown')
    press('ArrowRight')
    expect(document.activeElement).toBe(row('folder'))
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      fireEvent.mouseLeave(document.querySelector('[data-context-menu-container="new"]') as HTMLElement)
      expect(vi.getTimerCount()).toBe(1)
      act(() => {
        vi.advanceTimersByTime(SUBMENU_CLOSE_DELAY_MS)
      })
    } finally {
      vi.useRealTimers()
    }
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    expect(document.activeElement).toBe(document.querySelector('[data-context-menu-container="new"] [role="menuitem"]'))
    press('Escape')
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(back)
  })

  it('a submenu disabled while it holds the focus closes with the focus on its row', async () => {
    opener()
    const items = (disabled: boolean): ContextMenuItem[] => [
      { id: 'new', label: 'New', disabled, children: [{ id: 'folder', label: 'Folder' }] },
    ]
    const { rerender } = render(<ContextMenu x={0} y={0} items={items(false)} onClose={() => {}} />)
    await nextFrame()
    press('ArrowDown')
    press('ArrowRight')
    expect(document.activeElement).toBe(row('folder'))
    rerender(<ContextMenu x={0} y={0} items={items(true)} onClose={() => {}} />)
    expect(document.querySelector('[data-context-menu-flyout="new"]')).toBeNull()
    expect(document.activeElement).toBe(document.querySelector('[data-context-menu-container="new"] [role="menuitem"]'))
  })

  it('a row whose action moves the focus keeps it there after the menu closes', async () => {
    opener()
    const field = document.createElement('input')
    document.body.appendChild(field)
    render(<Opened items={[{ id: 'rename', label: 'Rename', onSelect: () => field.focus() }]} />)
    await nextFrame()
    press('ArrowDown')
    press('Enter')
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(field)
    field.remove()
  })
})

// The pointer leaving a submenu row closes its flyout only after SUBMENU_CLOSE_DELAY_MS — a diagonal move from the row toward its
//   flyout crosses the space outside both on the way.
describe('ContextMenu — submenu close delay on pointer leave', () => {
  const items: ContextMenuItem[] = [
    {
      id: 'new',
      label: 'New',
      children: [
        { id: 'tree', label: 'Tree' },
        { id: 'library', label: 'Library', children: [1, 2, 3, 4].map(n => ({ id: `lib${n}`, label: `Library ${n}` })) },
      ],
    },
    { id: 'other', label: 'Other' },
  ]
  const container = (id: string) => document.querySelector(`[data-context-menu-container="${id}"]`) as HTMLElement
  const flyout = (id: string) => document.querySelector(`[data-context-menu-flyout="${id}"]`)
  const openBoth = () => {
    render(<ContextMenu x={0} y={0} items={items} onClose={() => {}} />)
    fireEvent.mouseEnter(container('new'))
    fireEvent.mouseEnter(container('library'))
    expect(flyout('library')).not.toBeNull()
    dropFocusTimers()
  }
  /** The menu takes the focus as it opens, and a focus move leaves a timer of jsdom's own — the counts below are the component's. */
  const dropFocusTimers = () => vi.clearAllTimers()
  const advance = (ms: number) =>
    act(() => {
      vi.advanceTimersByTime(ms)
    })

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('leaving both rows and reaching the second-level flyout within the delay keeps both flyouts open', () => {
    openBoth()
    // Out of the Library row past the bottom of the New flyout: outside every row (relatedTarget null = left to nowhere in the menu).
    fireEvent.mouseLeave(container('library'))
    expect(vi.getTimerCount()).toBe(2)
    advance(SUBMENU_CLOSE_DELAY_MS - 1)
    expect(flyout('library')).not.toBeNull()
    // Into "Library 3" in the second-level flyout, which sits inside both rows' elements.
    fireEvent.mouseEnter(row('lib3'))
    expect(vi.getTimerCount()).toBe(0)
    advance(SUBMENU_CLOSE_DELAY_MS)
    expect(flyout('new')).not.toBeNull()
    expect(flyout('library')).not.toBeNull()
  })

  it('the pointer going elsewhere closes both flyouts once the delay has passed, not before', () => {
    openBoth()
    // From the Library row (where the pointer is) straight to "Other" in the top menu: both rows are left.
    fireEvent.mouseOut(container('library'), { relatedTarget: row('other') })
    expect(vi.getTimerCount()).toBe(2)
    advance(SUBMENU_CLOSE_DELAY_MS - 1)
    expect(flyout('new')).not.toBeNull()
    expect(flyout('library')).not.toBeNull()
    advance(1)
    expect(flyout('new')).toBeNull()
    expect(flyout('library')).toBeNull()
  })

  it('a key in the second-level flyout\'s row cancels the pending close of the first-level row too', async () => {
    vi.useRealTimers()
    render(<ContextMenu x={0} y={0} items={items} onClose={() => {}} />)
    await nextFrame()
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    press('ArrowDown')
    press('ArrowRight')
    press('ArrowDown')
    const libraryRow = container('library').querySelector('[role="menuitem"]') as HTMLElement
    expect(document.activeElement).toBe(libraryRow)
    // Hover "Library", then leave both flyouts: both rows arm their close. Counted as a change — the focus moves above leave
    //   timers of their own in jsdom (not this component's).
    fireEvent.mouseEnter(container('library'))
    const armedBefore = vi.getTimerCount()
    fireEvent.mouseLeave(container('library'))
    expect(vi.getTimerCount()).toBe(armedBefore + 2)
    advance(100)
    press('ArrowRight')
    expect(document.activeElement).toBe(row('lib1'))
    advance(SUBMENU_CLOSE_DELAY_MS)
    expect(flyout('new')).not.toBeNull()
    expect(flyout('library')).not.toBeNull()
    expect(document.activeElement).toBe(row('lib1'))
  })

  it('a keyboard open cancels a pending pointer-leave close', () => {
    render(<ContextMenu x={0} y={0} items={items} onClose={() => {}} />)
    dropFocusTimers()
    fireEvent.mouseEnter(container('new'))
    fireEvent.mouseLeave(container('new'))
    expect(vi.getTimerCount()).toBe(1)
    const parentRow = container('new').querySelector('[role="menuitem"]') as HTMLElement
    parentRow.focus()
    fireEvent.keyDown(parentRow, { key: 'ArrowRight' })
    advance(SUBMENU_CLOSE_DELAY_MS)
    expect(flyout('new')).not.toBeNull()
  })
})

// ADR-0533: every menu registers as an open popup, and the keymap's Esc rows reach it and its submenus. The cases above run without the
//   keymap — as in the launch-block window, where the menu's own Esc branch answers.
describe('ContextMenu — with the keymap installed', () => {
  let dispose: (() => void) | null = null
  beforeEach(() => {
    dispose = installKeybindings(fakeKeybindingsClient().client)
  })
  afterEach(() => {
    dispose?.()
    dispose = null
  })
  const items: ContextMenuItem[] = [
    { id: 'new', label: 'New', children: [{ id: 'library', label: 'Library', children: [{ id: 'lib1', label: 'Library 1' }] }] },
    { id: 'other', label: 'Other' },
  ]
  const container = (id: string) => document.querySelector(`[data-context-menu-container="${id}"]`) as HTMLElement
  const flyout = (id: string) => document.querySelector(`[data-context-menu-flyout="${id}"]`)

  it('Esc closes the innermost submenu holding the focus first, then the outer one, then the menu, and the focus goes back to the opener', () => {
    const back = opener()
    render(<Opened items={items} />)
    press('ArrowDown')
    press('ArrowRight')
    press('ArrowRight')
    expect(document.activeElement).toBe(row('lib1'))
    expect(press('Escape')).toBe(false)
    expect(flyout('library')).toBeNull()
    expect(flyout('new')).not.toBeNull()
    press('Escape')
    expect(flyout('new')).toBeNull()
    expect(menu()).not.toBeNull()
    press('Escape')
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(back)
    back.remove()
  })

  // ADR-0527 decision 3: an unbind row leaves the key to the element — and the menu does nothing with it.
  it('Esc unbound in the popup area closes neither the submenu nor the menu', () => {
    dispose?.()
    dispose = installKeybindings(
      fakeKeybindingsClient({ rev: 1, file: 'ok', bindings: [{ key: 'escape', command: null, area: 'popup' }] }).client,
    )
    const back = opener()
    render(<Opened items={items} />)
    press('ArrowDown')
    press('ArrowRight')
    const inner = document.activeElement
    press('Escape')
    expect(flyout('new')).not.toBeNull()
    expect(document.activeElement).toBe(inner)
    press('ArrowLeft')
    press('Escape')
    expect(menu()).not.toBeNull()
    back.remove()
  })

  it('Esc in the second-level flyout cancels a pending pointer-leave close of the first level too', () => {
    render(<ContextMenu x={0} y={0} items={items} onClose={() => {}} />)
    press('ArrowDown')
    press('ArrowRight')
    press('ArrowRight')
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      fireEvent.mouseEnter(container('library'))
      const before = vi.getTimerCount()
      fireEvent.mouseLeave(container('library'))
      expect(vi.getTimerCount()).toBe(before + 2)
      press('Escape')
      act(() => {
        vi.advanceTimersByTime(SUBMENU_CLOSE_DELAY_MS)
      })
      expect(flyout('library')).toBeNull()
      expect(flyout('new')).not.toBeNull()
    } finally {
      vi.useRealTimers()
    }
  })

  it('a menu in the top layer is the topmost registered popup while open; Esc on the body closes it', () => {
    render(<Opened items={items} />)
    expect(topmostOpenPopup()?.element).toBe(menu())
    act(() => (document.activeElement as HTMLElement).blur())
    expect(document.activeElement).toBe(document.body)
    expect(fireEvent.keyDown(document.body, { key: 'Escape' })).toBe(false)
    expect(menu()).toBeNull()
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('the focus moving outside closes it; a row whose action opens nothing leaves it on the opener', () => {
    const back = opener()
    const other = document.body.appendChild(document.createElement('button'))
    const onClose = vi.fn()
    const view = render(<ContextMenu x={0} y={0} items={items} onClose={onClose} />)
    act(() => other.focus())
    expect(onClose).toHaveBeenCalledTimes(1)
    view.unmount()
    act(() => back.focus())
    const seen: (Element | null)[] = []
    render(<Opened items={[{ id: 'a', label: 'A', onSelect: () => seen.push(document.activeElement) }]} />)
    fireEvent.click(row('a'))
    expect(seen).toEqual([back])
    expect(document.activeElement).toBe(back)
    back.remove()
    other.remove()
  })

  it('under StrictMode (the dev double effect) the open menu still holds the focus and is registered', () => {
    const back = opener()
    render(
      <StrictMode>
        <Opened items={items} />
      </StrictMode>,
    )
    expect(document.activeElement).toBe(menu())
    expect(topmostOpenPopup()?.element).toBe(menu())
    press('Escape')
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(back)
    back.remove()
  })

  it('a disabled row says why in its tooltip; an enabled one does not', () => {
    const items = [{ id: 'a', label: 'A', disabled: true, disabledReason: 'Not here' }, { id: 'b', label: 'B', disabledReason: 'Not here' }]
    render(<ContextMenu x={0} y={0} items={items} onClose={() => {}} />)
    expect(row('a').title).toBe('Not here')
    expect(row('b').hasAttribute('title')).toBe(false)
  })

  it('a row shows the key it is given, right-aligned after the label; without one it shows none', () => {
    render(<ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A', keyLabel: 'Ctrl+K' }, { id: 'b', label: 'B' }]} onClose={() => {}} />)
    const key = row('a').querySelector<HTMLElement>('[data-context-menu-key]')
    expect(key?.textContent).toBe('Ctrl+K')
    expect(row('a').lastElementChild).toBe(key)
    expect(row('b').textContent).toBe('B')
  })
})
