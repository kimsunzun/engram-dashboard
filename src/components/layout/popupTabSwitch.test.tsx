// A popup in the window's top layer goes with its tab (`ui/tabShown.ts`): the window's real tab switch — the keymap's Ctrl+Tab row and
//   the LLM's `tab.switch` — with a menu or a search popover open in the tab that is left.

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const listeners = new Map<string, (e: { payload: unknown }) => void>()
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (event: string, handler: (e: { payload: unknown }) => void) => {
    listeners.set(event, handler)
    return () => {}
  }),
}))

// The shell's tab state: `switch_tab` changes the active tab and announces it, as the shell does.
const shell = vi.hoisted(() => ({ active: 'v1', version: 1 }))
const tabsOf = () => ({
  label: 'main',
  window_id: 'wid-main',
  tabs: [{ id: 'v1', name: 'Tab 1', named: true, expanded: false }, { id: 'v2', name: 'Tab 2', named: true, expanded: false }],
  active: shell.active,
  version: shell.version,
})
vi.mock('@tauri-apps/api/core', () => ({
  invoke: async (cmd: string, args?: Record<string, unknown>) => {
    switch (cmd) {
      case 'window_role':
        return { role: 'model', generation: null }
      case 'list_tabs':
        return tabsOf()
      case 'switch_tab':
        shell.active = args!.view as string
        shell.version += 1
        listeners.get('window:tabs-updated')!({ payload: tabsOf() })
        return undefined
      case 'get_view': {
        const viewId = args!.viewId as string
        return {
          view_id: viewId,
          layout: { type: 'slot', id: `s-${viewId}`, content: { type: 'empty' } },
          focused_slot_id: `s-${viewId}`,
          expanded: false,
          foreign_slots: [],
          slot_spatial: [],
          slot_rects: [],
          split_rects: [],
          ratio_min: 0.1,
          ratio_max: 0.9,
          slot_generations: [],
          version: 1,
        }
      }
      default:
        return undefined
    }
  },
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('../../theme/firstPaint', () => ({ reportFirstPaint: vi.fn() }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: async (name: string) => {
      if (name === 'agent.newAgentPreset') return { set: false }
      throw new Error(`unexpected ${name}`)
    },
    onLibraryChanged: () => () => {},
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
  },
}))

const picked = vi.hoisted(() => vi.fn())
/** The slot content of tab v1 is the popup's owner; v2 is empty. */
const content = vi.hoisted(() => ({ popup: 'menu' as 'menu' | 'popover' }))
vi.mock('./ViewLayoutRenderer', async () => {
  const { default: ContextMenu } = await import('../ui/ContextMenu')
  const { default: NewAgentPresetPicker } = await import('../preset/NewAgentPresetPicker')
  function MenuOwner() {
    const [open, setOpen] = useState(false)
    return (
      <>
        <button data-testid="menu-owner" onClick={() => setOpen(true)} />
        {open ? <ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A', onSelect: picked }]} onClose={() => setOpen(false)} /> : null}
      </>
    )
  }
  return {
    default: ({ viewIdOverride }: { viewIdOverride?: string | null }) =>
      viewIdOverride !== 'v1' ? null : content.popup === 'menu' ? <MenuOwner /> : <NewAgentPresetPicker />,
  }
})

import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
import { run } from '../../commands/registry'
import '../../commands/tabCommands'
import '../../keymap/coreBindings'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { useViewStore } from '../../store/viewStore'
import WindowLayout from './WindowLayout'

let dispose: (() => void) | null = null
beforeEach(() => {
  listeners.clear()
  shell.active = 'v1'
  shell.version = 1
  picked.mockClear()
  useViewStore.setState({ layouts: {}, windows: {}, renderModeOverride: {} })
  dispose = installKeybindings(fakeKeybindingsClient().client)
})
afterEach(() => {
  cleanup()
  dispose?.()
  dispose = null
})

const canvas = (view: string) => screen.getAllByTestId('tab-canvas').find(c => c.getAttribute('data-view-id') === view)!
const shownTab = (view: string) => waitFor(() => expect(canvas(view).style.display).toBe('block'))

/** Opens the popup of tab v1 from its button, as a person does; answers the button. */
async function openPopup(testId: string, role: string): Promise<HTMLElement> {
  render(<WindowLayout label="main" />)
  const button = await screen.findByTestId(testId)
  act(() => button.focus())
  fireEvent.click(button)
  expect(screen.getByRole(role).contains(document.activeElement)).toBe(true)
  return button
}

/** The popup in the document, drawn or not — a box of a hidden tab that did not close is only not drawn. */
const popup = (role: string) => screen.queryByRole(role, { hidden: true })
const ctrlTab = () => fireEvent.keyDown(document.activeElement!, { key: 'Tab', ctrlKey: true })

describe('a popup in the top layer when its tab is left', () => {
  it('Ctrl+Tab closes a menu: Enter runs no row of the hidden tab, and the focus is not pulled back into it', async () => {
    content.popup = 'menu'
    const owner = await openPopup('menu-owner', 'menu')
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    ctrlTab()
    await shownTab('v2')
    expect(popup('menu')).toBeNull()
    expect(topmostOpenPopup()).toBeUndefined()
    expect(canvas('v1').contains(document.activeElement)).toBe(false)
    fireEvent.keyDown(document.activeElement!, { key: 'Enter' })
    expect(picked).not.toHaveBeenCalled()

    // Back in the tab, the menu stays closed and opens again as usual.
    ctrlTab()
    await shownTab('v1')
    expect(popup('menu')).toBeNull()
    fireEvent.click(owner)
    expect(screen.getByRole('menu')).toBeTruthy()
  })

  it("the LLM's tab.switch closes a menu too", async () => {
    content.popup = 'menu'
    await openPopup('menu-owner', 'menu')
    await act(async () => {
      await run('tab.switch', { view: 'v2' })
    })
    await shownTab('v2')
    expect(popup('menu')).toBeNull()
    expect(canvas('v1').contains(document.activeElement)).toBe(false)
  })

  it('Ctrl+Tab from the search field of a popover closes it, and the focus is not pulled back to its button', async () => {
    content.popup = 'popover'
    await openPopup('new-agent-preset-button', 'dialog')
    ctrlTab()
    await shownTab('v2')
    expect(popup('dialog')).toBeNull()
    expect(canvas('v1').contains(document.activeElement)).toBe(false)
  })
})
