import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useRef } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import type { ContextMenuItem } from './ContextMenu'
import { RowMenu } from './RowMenu'

afterEach(cleanup)

const menu = () => screen.queryByRole('menu')
/** A mouse press as a browser sends it. */
function press(el: HTMLElement) {
  fireEvent.pointerDown(el)
  // The focus is the default action of the mouse button going down.
  if (fireEvent.mouseDown(el)) act(() => el.focus())
  fireEvent.click(el, { detail: 1 })
}

describe('RowMenu', () => {
  it('opens the menu, runs a row and gives the focus back to the button', () => {
    const remove = vi.fn()
    render(<RowMenu label="More actions for laptop" items={[{ id: 'edit', label: 'Edit…' }, { id: 'remove', label: 'Remove…', danger: true, onSelect: remove }]} />)
    const button = screen.getByRole('button', { name: 'More actions for laptop' })
    expect(button.getAttribute('aria-haspopup')).toBe('menu')
    expect(button.getAttribute('aria-expanded')).toBe('false')
    press(button)
    expect(button.getAttribute('aria-expanded')).toBe('true')
    fireEvent.click(screen.getByRole('menuitem', { name: 'Remove…' }))
    expect(remove).toHaveBeenCalledTimes(1)
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(button)
  })

  it('a second press on the button closes the menu and does not open it again; the next one opens it', () => {
    render(<RowMenu items={[{ id: 'edit', label: 'Edit…' }]} />)
    const button = screen.getByRole('button', { name: 'More actions' })
    press(button)
    expect(menu()).not.toBeNull()
    press(button)
    expect(menu()).toBeNull()
    press(button)
    expect(menu()).not.toBeNull()
  })

  it('Enter opens it also after a press that was let go elsewhere', () => {
    render(<RowMenu items={[{ id: 'edit', label: 'Edit…' }]} />)
    const button = screen.getByRole('button')
    press(button)
    fireEvent.pointerDown(button)
    fireEvent.mouseDown(button)
    expect(menu()).toBeNull()
    // The browser turns Enter on a focused button into a click with `detail` 0.
    fireEvent.click(button, { detail: 0 })
    expect(menu()).not.toBeNull()
  })

  describe('in a row that selects on a click and opens on a double click or Enter', () => {
    const row = { onClick: vi.fn(), onDoubleClick: vi.fn(), onKeyDown: vi.fn() }
    const heard = () => Object.values(row).map(f => f.mock.calls.length)
    afterEach(() => Object.values(row).forEach(f => f.mockReset()))
    const twice = (el: Element) => {
      fireEvent.click(el, { detail: 1 })
      fireEvent.click(el, { detail: 2 })
      fireEvent.doubleClick(el)
    }
    const items: ContextMenuItem[] = [
      { id: 'more', label: 'More', children: [{ id: 'child', label: 'Child' }] },
      { id: 'off', label: 'Off', disabled: true, separatorBefore: true },
    ]
    const inRow = (disabled: boolean) => (
      <div {...row}>
        <RowMenu items={items} disabled={disabled} />
      </div>
    )

    it.each([false, true])('the row hears no press and no Enter or Space of the button (disabled: %s)', disabled => {
      render(inRow(disabled))
      const button = screen.getByRole('button')
      twice(button)
      fireEvent.keyDown(button, { key: 'Enter' })
      fireEvent.keyDown(button, { key: ' ' })
      expect(heard()).toEqual([0, 0, 0])
      expect(menu() === null).toBe(disabled)
      // Its other keys are the list's.
      fireEvent.keyDown(button, { key: 'ArrowDown' })
      expect(heard()).toEqual([0, 0, 1])
    })

    it('nor a press on the menu: its padding, a separator, a submenu row, a disabled row, a submenu', () => {
      render(inRow(false))
      press(screen.getByRole('button'))
      twice(menu()!)
      twice(screen.getByRole('separator'))
      const parent = screen.getByRole('menuitem', { name: /More/ })
      twice(parent)
      twice(screen.getByRole('menuitem', { name: 'Off' }))
      fireEvent.mouseEnter(parent.parentElement!)
      twice(document.querySelector('[data-context-menu-flyout="more"]')!)
      // Still open: these presses run nothing.
      expect(parent.isConnected).toBe(true)
      expect(heard()).toEqual([0, 0, 0])
    })
  })

  it('nothing that happens in the open menu reaches the row or list around the button: no key, no focus change', () => {
    const around = { onKeyDown: vi.fn(), onKeyUp: vi.fn(), onFocus: vi.fn(), onBlur: vi.fn() }
    render(
      <div {...around}>
        <RowMenu items={[{ id: 'edit', label: 'Edit…' }, { id: 'copy', label: 'Copy ID' }]} />
      </div>,
    )
    press(screen.getByRole('button'))
    expect(document.activeElement).toBe(menu())
    Object.values(around).forEach(f => f.mockClear())
    for (const key of ['ArrowDown', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'a', '*', 'PageDown', 'ContextMenu', 'F10']) {
      fireEvent.keyDown(document.activeElement!, { key })
      fireEvent.keyUp(document.activeElement!, { key })
    }
    // The arrows still work in the menu.
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: 'Edit…' }))
    expect(Object.values(around).map(f => f.mock.calls.length)).toEqual([0, 0, 0, 0])
  })

  it('tells its list that the menu opens, before the list takes the focus; not on the press that closes it', () => {
    const order: string[] = []
    render(
      <RowMenu
        items={[{ id: 'edit', label: 'Edit…' }]}
        onOpen={() => order.push('open')}
        returnFocusTo={() => {
          order.push('focus')
          return null
        }}
      />,
    )
    const button = screen.getByRole('button')
    press(button)
    expect(order.slice(0, 2)).toEqual(['open', 'focus'])
    press(button)
    expect(menu()).toBeNull()
    expect(order.filter(what => what === 'open')).toHaveLength(1)
  })

  // `LibraryListPane`: the list holds the focus, its rows are no tab stops.
  it('in a list that holds the focus itself it is no tab stop, and the list has the focus after every way out of the menu', () => {
    function List({ disabled }: { disabled?: boolean }) {
      const list = useRef<HTMLDivElement>(null)
      return (
        <div ref={list} data-testid="list" tabIndex={0}>
          <RowMenu items={[{ id: 'edit', label: 'Edit…' }]} disabled={disabled} tabIndex={-1} returnFocusTo={() => list.current} />
        </div>
      )
    }
    const { rerender } = render(<List />)
    const list = screen.getByTestId('list')
    const button = screen.getByRole('button')
    expect(button.tabIndex).toBe(-1)
    press(button)
    expect(document.activeElement).toBe(menu())
    fireEvent.keyDown(menu()!, { key: 'Escape' })
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(list)
    press(button)
    fireEvent.click(screen.getByRole('menuitem'))
    expect(document.activeElement).toBe(list)
    press(button)
    press(button)
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(list)
    rerender(<List disabled />)
    press(button)
    expect(menu()).toBeNull()
    expect(document.activeElement).toBe(list)
    act(() => list.blur())
    press(button)
    expect(document.activeElement).toBe(list)
  })
})
