import { cleanup, fireEvent, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import ContextMenu, { type ContextMenuItem } from './ContextMenu'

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
