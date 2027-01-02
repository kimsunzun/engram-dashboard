// TabBar unit test — tab render · press to switch · close · add · inline name edit (ADR-0057, §7-2) + the tab drag source (TRD S21-slot-docking §4-2 · §4-4 · §4-6; `useTabDragSource` · `dragSource` real, invoke · events fake).
// Drag expectations by hand: row x 100..800 · y 40..68 · `+` 40 → usable width 660; four tabs at 160 → head x 0 · 160 · 320 · 480. Press tab a (head x 100..260) at x 180 (grab offset 80).

import { act, cleanup, createEvent, fireEvent, render, screen } from '@testing-library/react'
import { Network } from 'lucide-react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// The tab bar emits the window fact pull (`window_frame`) on every mount — answer in the contract shape so it raises no warning.
const invokeMock = vi.hoisted(() =>
  vi.fn(async (cmd: string, _args?: unknown): Promise<unknown> =>
    cmd === 'window_frame'
      ? {
          restored: null,
          maximized: false,
          fullscreen: false,
          insets: { t: 0, r: 0, b: 0, l: 0 },
          focused: true,
          caption: { buttons: true, leading_inset: 0, snap_overlay: false },
          zoom: 1,
        }
      : undefined,
  ),
)
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) }))
const handlers = vi.hoisted(() => new Map<string, (e: { payload: unknown }) => void>())
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (event: string, handler: (e: { payload: unknown }) => void) => {
    handlers.set(event, handler)
    return () => handlers.delete(event)
  }),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/api/app', () => ({ getIdentifier: async () => 'com.Engram.Test' }))

import TabBar from './TabBar'
// Registers `tab.close` and `tab.create`, whose keys the close and + tooltips show.
import '../../commands/tabCommands'
import '../../commands/slotExpandCommands'
// ADR-0505: registers `rename.commit` / `rename.cancel` and their default rows.
import '../../keymap/coreBindings'
import type { KeybindingsClient } from '../../api/keybindingsClient'
import { fakeKeybindingsClient, keybindingsSnapshot } from '../../api/testing/fakeKeybindingsClient'
import { t } from '../../i18n'
import { installKeybindings } from '../../commands/keybindings'
import type { ViewMeta } from '../../api/layoutTypes'
import { DOCK_CONSTANTS } from '../../../src-tauri/bindings/DockConstants'
import type { TabDrop } from '../../../src-tauri/bindings/TabDrop'
import { __resetKeyFailuresForTest, keyFailures } from '../../keymap/keyFailures'
import { useViewStore } from '../../store/viewStore'
import { localDrag } from './dock/localDrag'
import type { TabDragValue } from './dock/tabDragData'
import { TAB_EXPANDED_W, TAB_MIN_ACTIVE_W } from './tabStrip/layout'
import { __resetDragSourceForTest } from './tabStrip/useTabDragSource'
import { longPress, mainPointer } from '../../device/testing/finger'
import { clearTabMoveFailure } from '../../device/tabMoveFailure'
import NoticeOverlay from './NoticeOverlay'

afterEach(cleanup)

// ADR-0505: Enter/Esc in a rename field are keymap rows — the window listener is installed as in the app (no user rows).
const keymapClient = fakeKeybindingsClient().client
let disposeKeymap: (() => void) | null = null
beforeEach(() => {
  disposeKeymap = installKeybindings(keymapClient)
})
afterEach(() => {
  disposeKeymap?.()
  disposeKeymap = null
})

const TABS: ViewMeta[] = [
  { id: 'v1', name: 'View 1', named: true, expanded: false },
  { id: 'v2', name: 'View 2', named: true, expanded: false },
]

type Props = Parameters<typeof TabBar>[0]

function renderBar(active: string | null = 'v1', tabs: ViewMeta[] = TABS, label = 'main') {
  const props: Props = {
    label,
    tabs,
    active,
    onSwitch: vi.fn(),
    onCreate: vi.fn(),
    onClose: vi.fn(),
    onRename: vi.fn(),
    onCollapse: vi.fn(),
  }
  const view = render(<TabBar {...props} />)
  const rerender = (next: Partial<Props>) => {
    Object.assign(props, next)
    view.rerender(<TabBar {...props} />)
  }
  return { ...props, rerender }
}

const head = (id: string) => screen.getAllByTestId('tab').find(t => t.getAttribute('data-view-id') === id)!
const headIds = () => screen.getAllByTestId('tab').map(t => t.getAttribute('data-view-id'))
const nameOf = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-name"]')!

function openEdit(id: string) {
  fireEvent.doubleClick(nameOf(id))
  return screen.getByTestId('tab-rename-input') as HTMLInputElement
}

const openEditForV1 = () => openEdit('v1')

/** One mouse click on `el` with every event of it, as the browser sends them; `detail` = which one of the run of clicks it is (a pointer event does not say it). */
function mouseClick(el: Element, detail: number) {
  fireEvent.pointerDown(el, { button: 0, pointerId: 1 })
  fireEvent.mouseDown(el, { button: 0, detail })
  fireEvent.pointerUp(el, { button: 0, pointerId: 1 })
  fireEvent.mouseUp(el, { button: 0, detail })
  fireEvent.click(el, { button: 0, detail })
  if (detail === 2) fireEvent.doubleClick(el, { button: 0, detail })
}

describe('the menu a long press opens on a tab', () => {
  const three: ViewMeta[] = [...TABS, { id: 'v3', name: 'View 3', named: true, expanded: false }]
  const item = (name: string) => screen.getByRole('menuitem', { name })
  const drops = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'tab_drop').map(([, args]) => (args as { drop: TabDrop }).drop)
  const answer = invokeMock.getMockImplementation()!
  beforeEach(() => {
    mainPointer('finger')
    invokeMock.mockClear()
    invokeMock.mockImplementation(async (cmd, args) => (cmd === 'tab_drop' ? { type: 'applied' } : answer(cmd, args)))
  })
  afterEach(() => {
    vi.unstubAllGlobals()
    clearTabMoveFailure()
    invokeMock.mockImplementation(answer)
  })
  /** Presses `id` as a finger does: the press shows the tab, the menu comes after. */
  const press = (bar: ReturnType<typeof renderBar>, id: string) => {
    const e = longPress(head(id))
    bar.rerender({ active: id })
    return e
  }

  it('has none with a mouse', () => {
    renderBar('v1', three)
    fireEvent.contextMenu(head('v2'))
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('Rename opens the name field, Close closes that tab', () => {
    const bar = renderBar('v1', three)
    expect(press(bar, 'v2').defaultPrevented).toBe(true)
    fireEvent.click(item('Close'))
    expect(bar.onClose).toHaveBeenCalledWith('v2')
    press(bar, 'v2')
    fireEvent.click(item('Rename'))
    expect((screen.getByTestId('tab-rename-input') as HTMLInputElement).value).toBe('View 2')
    expect(document.activeElement).toBe(screen.getByTestId('tab-rename-input'))
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('Move left and Move right drop it one place further in the tab bar; at an end that way is off', () => {
    const bar = renderBar('v1', three)
    press(bar, 'v2')
    fireEvent.click(item('Move left'))
    press(bar, 'v2')
    fireEvent.click(item('Move right'))
    expect(drops().map(({ view, from, to }) => ({ view, from, to }))).toEqual([
      { view: 'v2', from: 'main', to: { type: 'tab_bar', index: 0 } },
      { view: 'v2', from: 'main', to: { type: 'tab_bar', index: 2 } },
    ])
    press(bar, 'v1')
    expect(item('Move left').getAttribute('aria-disabled')).toBe('true')
    press(bar, 'v3')
    expect(item('Move right').getAttribute('aria-disabled')).toBe('true')
  })

  it('Move into split goes on to four sides of the tab that was shown before the press', () => {
    const bar = renderBar('v3', three)
    press(bar, 'v1')
    fireEvent.click(item('Move into split…'))
    expect(screen.getByRole('menu').getAttribute('aria-label')).toBe('Which side of “View 3”?')
    fireEvent.click(item('Bottom'))
    expect(screen.queryByRole('menu')).toBeNull()
    expect(drops()).toMatchObject([
      { view: 'v1', from: 'main', initial: 'v3', to: { type: 'seam', target: 'v3', anchor: { type: 'outer' }, side: 'Bottom', share: 0.5 } },
    ])
  })

  it('pressed while it is the shown one, it goes into the neighbour a drag would show', () => {
    const bar = renderBar('v2', three)
    press(bar, 'v2')
    fireEvent.click(item('Move into split…'))
    fireEvent.click(item('Left'))
    expect(drops()).toMatchObject([{ view: 'v2', to: { type: 'seam', target: 'v3', side: 'Left' } }])
  })

  it('a tab alone has nothing to go into', () => {
    const bar = renderBar('v1', TABS.slice(0, 1))
    press(bar, 'v1')
    expect(screen.queryByRole('menuitem', { name: 'Move into split…' })).toBeNull()
  })

  it('has none by touch where the main pointer is a mouse: there the tab is dragged', () => {
    mainPointer('mouse')
    renderBar('v1', three)
    expect(longPress(head('v2')).defaultPrevented).toBe(false)
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('closes when the other tabs go while the sides are asked, and opens as usual when they are back', () => {
    const bar = renderBar('v1', TABS)
    press(bar, 'v2')
    fireEvent.click(item('Move into split…'))
    expect(screen.getByRole('menu').getAttribute('aria-label')).toBe('Which side of “View 1”?')
    bar.rerender({ tabs: TABS.slice(1) })
    expect(screen.queryByRole('menu')).toBeNull()
    bar.rerender({ tabs: TABS })
    expect(screen.queryByRole('menu')).toBeNull()
    press(bar, 'v2')
    fireEvent.mouseDown(document.body)
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it.each([
    ['a refusal', async () => ({ type: 'rejected', kind: 'TabNotFound', reason: 'the tab is gone' }), 'the tab is gone'],
    ['a call that failed', async () => Promise.reject('no answer from the shell'), 'no answer from the shell'],
  ])('tells %s of a move on a band, until it is dismissed or the next move', async (_what, reply, why) => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    vi.spyOn(console, 'error').mockImplementation(() => {})
    render(<NoticeOverlay>{null}</NoticeOverlay>)
    const bar = renderBar('v1', three)
    const refused = () => invokeMock.mockImplementation(async (cmd, args) => (cmd === 'tab_drop' ? reply() : answer(cmd, args)))
    const move = async () => {
      press(bar, 'v2')
      fireEvent.click(item('Move left'))
      await act(async () => {})
    }
    refused()
    await move()
    expect(screen.getByRole('alert').textContent).toContain(`Could not move the tab: ${why}`)
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss tab notice' }))
    expect(screen.queryByRole('alert')).toBeNull()
    await move()
    expect(screen.queryByRole('alert')).not.toBeNull()
    invokeMock.mockImplementation(async (cmd, args) => (cmd === 'tab_drop' ? { type: 'applied' } : answer(cmd, args)))
    await move()
    expect(screen.queryByRole('alert')).toBeNull()
  })
})

describe('TabBar', () => {
  it('draws a small dot after the name of a tab showing an unsaved preset draft (SD9)', () => {
    const bar = renderBar()
    expect(screen.queryByTestId('tab-unsaved')).toBeNull()
    bar.rerender({ unsaved: new Set(['v2']) })
    expect(head('v2').querySelector('[data-testid="tab-unsaved"]')!.getAttribute('aria-label')).toBe('Unsaved changes')
    expect(head('v1').querySelector('[data-testid="tab-unsaved"]')).toBeNull()
  })

  it('renders tabs and highlights the active tab with data-active=true', () => {
    renderBar('v2')
    const tabs = screen.getAllByTestId('tab')
    expect(tabs).toHaveLength(2)
    expect(head('v2').getAttribute('data-active')).toBe('true')
    expect(head('v1').getAttribute('data-active')).toBe('false')
  })

  it('the moment an inactive tab head is pressed with the left button, onSwitch(that view) — it does not wait for the click', () => {
    const { onSwitch } = renderBar('v1')
    fireEvent.pointerDown(nameOf('v2'), { button: 0, pointerId: 1 })
    expect(onSwitch).toHaveBeenCalledWith('v2')
    fireEvent.click(head('v2'))
    expect(onSwitch).toHaveBeenCalledTimes(1)
  })

  it('pressing the active tab · pressing with the right button does not switch', () => {
    const { onSwitch } = renderBar('v1')
    fireEvent.pointerDown(head('v1'), { button: 0, pointerId: 1 })
    fireEvent.pointerDown(head('v2'), { button: 2, pointerId: 1 })
    expect(onSwitch).not.toHaveBeenCalled()
  })

  // TRD S26-window-chrome §7-1 · §7-2 — the tab bar inside the title bar.
  it('tab row = window-drag spot (a valueless attribute — itself only) · so is the tab bar root (the empty width before the first tab) · absent on head · × · +', () => {
    renderBar('v1')
    for (const id of ['tab-strip-row', 'tab-bar']) expect(screen.getByTestId(id).getAttribute('data-tauri-drag-region'), id).toBe('')
    const others = [
      ...screen.getAllByTestId('tab'),
      ...screen.getAllByTestId('tab-close'),
      screen.getByTestId('tab-add'),
    ]
    for (const el of others) expect(el.hasAttribute('data-tauri-drag-region'), el.dataset.testid).toBe(false)
  })

  it('the tab bar root is the side that shrinks in the title row — flex 1 1 0 · min-width 0 · height 34 · 12 px empty before the first tab', () => {
    renderBar('v1')
    const s = screen.getByTestId('tab-bar').style
    expect([s.flexGrow, s.flexShrink, s.flexBasis, s.minWidth, s.height, s.paddingLeft]).toEqual(['1', '1', '0px', '0px', '34px', '12px'])
  })

  it('[+] click → onCreate', () => {
    const { onCreate } = renderBar()
    fireEvent.click(screen.getByTestId('tab-add'))
    expect(onCreate).toHaveBeenCalledTimes(1)
  })

  it('tab × click → onClose(that view id) · pressing × is not a head press (no switch)', () => {
    const { onClose, onSwitch } = renderBar('v1')
    const close = head('v2').querySelector<HTMLElement>('[data-testid="tab-close"]')!
    fireEvent.pointerDown(close, { button: 0, pointerId: 1 })
    fireEvent.click(close)
    expect(onClose).toHaveBeenCalledWith('v2')
    expect(onSwitch).not.toHaveBeenCalled()
  })

  // ADR-0572: with the right padding 5 the × glyph ends 12 px from the head's edge (13 in 22; lucide draws it from 6 to 18 of 24, half the stroke outside).
  it('close = a 13 px icon of stroke 3 in a 22 px circle, 5 px from the head end · + = a 16 px icon in a 28 px circle · the gap before the + circle is left padding, not margin', () => {
    renderBar('v1')
    const close = head('v1').querySelector<HTMLElement>('[data-testid="tab-close"]')!
    expect(close.style.width).toBe('22px')
    expect(close.style.height).toBe('22px')
    expect(close.style.borderRadius).toBe('50%')
    const glyph = close.querySelector('svg')!
    expect([glyph.getAttribute('width'), glyph.getAttribute('stroke-width')]).toEqual(['13', '3'])
    expect([close.parentElement!.style.paddingLeft, close.parentElement!.style.paddingRight]).toEqual(['12px', '5px'])
    expect(close.textContent).toBe('')
    const add = screen.getByTestId('tab-add')
    expect(add.style.paddingLeft).toBe('4px')
    expect(add.style.marginLeft).toBe('')
    const circle = screen.getByTestId('tab-add-circle')
    expect(circle.style.width).toBe('28px')
    expect(circle.style.height).toBe('28px')
    expect(circle.style.borderRadius).toBe('50%')
    expect(circle.querySelector('svg')!.getAttribute('width')).toBe('16')
  })

  // jsdom does not paint :hover — we check only that the class is attached and that there is no inline background that beats it.
  it('the hover color of the × · + circles is a theme token class · no inline background · the two circles are the same vertical band as the head content', () => {
    renderBar('v1')
    const close = head('v1').querySelector<HTMLElement>('[data-testid="tab-close"]')!
    expect(close.className.split(' ')).toContain('hover:bg-[var(--tab-button-hover-bg)]')
    expect(close.style.background).toBe('')
    expect(close.style.backgroundColor).toBe('')
    const add = screen.getByTestId('tab-add')
    const circle = screen.getByTestId('tab-add-circle')
    expect(add.className.split(' ')).toContain('group/add')
    expect(circle.className.split(' ')).toContain('group-hover/add:bg-[var(--tab-button-hover-bg)]')
    expect([circle.style.background, circle.style.backgroundColor]).toEqual(['', ''])

    const content = close.parentElement!
    expect([content.style.top, content.style.bottom, content.style.alignItems]).toEqual(['0px', '0px', 'center'])
    expect([add.style.top, add.style.bottom, add.style.alignItems]).toEqual([content.style.top, content.style.bottom, 'center'])
  })

  // T-401. A window that is not in front dims the two tab text tokens.
  it('a hovered × · collapse · + has a glyph color that does not dim: --text on a tab, over the inline color, and the resting gray itself on +', () => {
    renderBar('v1', TABS.map(tab => ({ ...tab, expanded: true })))
    for (const id of ['tab-close', 'tab-collapse'])
      expect(head('v1').querySelector(`[data-testid="${id}"]`)!.className.split(' '), id).toContain('hover:text-[color:var(--text)]!')
    const circle = screen.getByTestId('tab-add-circle')
    expect(circle.className.split(' ')).toContain('group-hover/add:text-[color:var(--grey-bar-text)]')
    expect(circle.style.color).toBe('')
  })

  // The name inherits the head's text color — if the inline colors of the head and × are equal, the name · × are one color.
  it('name · × share one foreground color — active · hover = --tab-text · at rest = --tab-text-inactive · + is also that gray at rest', () => {
    renderBar('v1')
    const close = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-close"]')!
    const colours = (id: string) => [nameOf(id).style.color, head(id).style.color, close(id).style.color]
    expect(colours('v1')).toEqual(['', 'var(--tab-text)', 'var(--tab-text)'])
    expect(colours('v2')).toEqual(['', 'var(--tab-text-inactive)', 'var(--tab-text-inactive)'])

    fireEvent.pointerEnter(head('v2'))
    expect(colours('v2')).toEqual(['', 'var(--tab-text)', 'var(--tab-text)'])
    fireEvent.pointerLeave(head('v2'))
    expect(colours('v2')).toEqual(['', 'var(--tab-text-inactive)', 'var(--tab-text-inactive)'])

    expect(screen.getByTestId('tab-add').style.color).toBe('var(--tab-text-inactive)')
  })

  it('+ circle (icon) click → onCreate · close icon click → onClose', () => {
    const { onCreate, onClose } = renderBar('v1')
    fireEvent.click(screen.getByTestId('tab-add-circle').querySelector('svg')!)
    expect(onCreate).toHaveBeenCalledTimes(1)
    fireEvent.click(head('v2').querySelector('[data-testid="tab-close"] svg')!)
    expect(onClose).toHaveBeenCalledWith('v2')
  })

  it('name double-click → enters inline edit (input appears, seeded with the current name)', () => {
    renderBar('v1')
    const input = openEditForV1()
    expect(input.value).toBe('View 1')
    expect(input.getAttribute('data-view-id')).toBe('v1')
  })

  it('Enter (new name) → onRename(id, trimmed new name) — exactly once (prevents the Enter+blur double call, FIX 3)', () => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: '  Renamed  ' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(onRename).toHaveBeenCalledWith('v1', 'Renamed')
    // A blur after unmount is not delivered by React 19 during commit and the input is detached, so this blur never reaches the root listener or commitEdit's `editingId` check — it does not measure that check.
    fireEvent.blur(input)
    expect(onRename).toHaveBeenCalledTimes(1)
  })

  it('select() runs exactly once on entering edit (prevents re-selecting on every keystroke, FIX 1)', () => {
    renderBar('v1')
    const selectSpy = vi.spyOn(HTMLInputElement.prototype, 'select')
    const input = openEditForV1()
    expect(selectSpy).toHaveBeenCalledTimes(1)
    // If a keystroke (setDraft→re-render) re-runs select, the character just typed is overwritten wholesale.
    fireEvent.change(input, { target: { value: 'N' } })
    fireEvent.change(input, { target: { value: 'Ne' } })
    fireEvent.change(input, { target: { value: 'New' } })
    expect(selectSpy).toHaveBeenCalledTimes(1)
    expect(input.value).toBe('New')
    selectSpy.mockRestore()
  })

  it('Esc → cancels edit (onRename not called, revert)', () => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: 'Whatever' } })
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('committing an empty/blank name (Enter) → onRename not called (revert)', () => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: '   ' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('committing an unchanged name (Enter) → onRename not called (no-op)', () => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  // TRD S26-window-chrome §3-1 — confirming an auto name with exactly those characters still counts as having set the name.
  it('committing the same text of an auto-named tab (Enter) → onRename(id, that text) once', () => {
    const { onRename } = renderBar('v1', [
      { id: 'v1', name: 'Agent tree', named: false, expanded: false },
      { id: 'v2', name: 'View 2', named: true, expanded: false },
    ])
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: ' Agent tree ' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    fireEvent.blur(input)
    expect(onRename).toHaveBeenCalledTimes(1)
    expect(onRename).toHaveBeenCalledWith('v1', 'Agent tree')
  })

  it('an auto-named tab also committing empty/blank (Enter) → onRename not called', () => {
    const { onRename } = renderBar('v1', [{ id: 'v1', name: 'Blank', named: false, expanded: false }])
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: '   ' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  // Unchanged text is sent only with Enter.
  it('auto-named tab — losing focus without changing the text does not call onRename and just ends the edit', () => {
    const { onRename } = renderBar('v1', [
      { id: 'v1', name: 'Agent tree', named: false, expanded: false },
      { id: 'v2', name: 'View 2', named: true, expanded: false },
    ])
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: ' Agent tree ' } })
    fireEvent.blur(input)
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('auto-named tab — changed text is also sent on focus loss · once', () => {
    const { onRename } = renderBar('v1', [
      { id: 'v1', name: 'Agent tree', named: false, expanded: false },
      { id: 'v2', name: 'View 2', named: true, expanded: false },
    ])
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: ' My tab ' } })
    fireEvent.blur(input)
    expect(onRename).toHaveBeenCalledTimes(1)
    expect(onRename).toHaveBeenCalledWith('v1', 'My tab')
  })

  it('even if the name changes during edit (auto name follows · LLM rename), focus loss · Enter on the untouched field do not write in the old name', () => {
    const bar = renderBar('v1', [
      { id: 'v1', name: 'Agent tree', named: false, expanded: false },
      { id: 'v2', name: 'View 2', named: true, expanded: false },
    ])
    let input = openEditForV1()
    bar.rerender({ tabs: [{ id: 'v1', name: 'claude', named: false, expanded: false }, bar.tabs[1]] })
    fireEvent.blur(input)
    expect(bar.onRename).not.toHaveBeenCalled()

    input = openEditForV1()
    bar.rerender({ tabs: [{ id: 'v1', name: 'LLM name', named: true, expanded: false }, bar.tabs[1]] })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(bar.onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  // Tauri `drag.js` blocks the default action of a press on the draggable area (focus move), so the input does not blur; imitated by a document bubble-phase listener attached first that also cuts off later listeners (jsdom moves no focus on press).
  it('pressing the window-drag spot during edit (empty part of the tab row) → ends the edit — the same rule as focus loss (only changed text is sent)', () => {
    const dragJs = (e: MouseEvent) => {
      if (!(e.target instanceof Element) || !e.target.hasAttribute('data-tauri-drag-region')) return
      e.preventDefault()
      e.stopImmediatePropagation()
    }
    document.addEventListener('mousedown', dragJs)
    try {
      const { onRename } = renderBar('v1')
      let input = openEditForV1()
      expect(document.activeElement).toBe(input)
      fireEvent.change(input, { target: { value: ' Renamed ' } })
      fireEvent.mouseDown(screen.getByTestId('tab-strip-row'))
      expect(screen.queryByTestId('tab-rename-input')).toBeNull()
      expect(onRename).toHaveBeenCalledTimes(1)
      expect(onRename).toHaveBeenCalledWith('v1', 'Renamed')

      input = openEditForV1()
      fireEvent.mouseDown(screen.getByTestId('tab-strip-row'))
      expect(screen.queryByTestId('tab-rename-input')).toBeNull()
      expect(onRename).toHaveBeenCalledTimes(1)
    } finally {
      document.removeEventListener('mousedown', dragJs)
    }
  })

  it('a press that is not a drag spot does not take focus away — the same rule where pressing × of the tab being edited keeps the input field focus', () => {
    renderBar('v1')
    const input = openEditForV1()
    fireEvent.mouseDown(head('v1').querySelector('[data-testid="tab-close"]')!)
    expect(document.activeElement).toBe(input)
    expect(screen.getByTestId('tab-rename-input')).toBe(input)
  })

  it('auto name with surrounding whitespace — losing focus untouched does not call onRename', () => {
    const { onRename } = renderBar('v1', [{ id: 'v1', name: ' proj ', named: false, expanded: false }])
    const input = openEditForV1()
    expect(input.value).toBe(' proj ')
    fireEvent.blur(input)
    expect(onRename).not.toHaveBeenCalled()
  })

  it('set name with surrounding whitespace — even if the LLM changes it during edit, focus loss · Enter on the untouched field do not write in the old name', () => {
    const bar = renderBar('v1', [{ id: 'v1', name: ' old ', named: true, expanded: false }])
    let input = openEditForV1()
    bar.rerender({ tabs: [{ id: 'v1', name: 'new', named: true, expanded: false }] })
    fireEvent.blur(input)

    bar.rerender({ tabs: [{ id: 'v1', name: ' old ', named: true, expanded: false }] })
    input = openEditForV1()
    bar.rerender({ tabs: [{ id: 'v1', name: 'new', named: true, expanded: false }] })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(bar.onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('input keystrokes during edit stop at the input — a document or window keydown listener does not receive them (stopPropagation), while the keymap rows still fire', () => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    const outside = vi.fn()
    document.addEventListener('keydown', outside)
    window.addEventListener('keydown', outside)
    try {
      fireEvent.keyDown(input, { key: 'a' })
      fireEvent.keyDown(input, { key: ' ', code: 'Space', shiftKey: true })
      expect(outside).not.toHaveBeenCalled()
      fireEvent.change(input, { target: { value: 'Renamed' } })
      expect(fireEvent.keyDown(input, { key: 'Enter' })).toBe(false)
    } finally {
      document.removeEventListener('keydown', outside)
      window.removeEventListener('keydown', outside)
    }
    expect(onRename).toHaveBeenCalledWith('v1', 'Renamed')
  })

  it('inactive tab name double-click gesture → switches to that tab on press · enters edit', () => {
    const { onSwitch } = renderBar('v1')
    const name = nameOf('v2')
    for (const detail of [1, 2]) {
      fireEvent.pointerDown(name, { button: 0, pointerId: 1 })
      fireEvent.pointerUp(name, { button: 0, pointerId: 1 })
      fireEvent.click(name, { detail })
    }
    fireEvent.doubleClick(name, { detail: 2 })
    expect(screen.getByTestId('tab-rename-input').getAttribute('data-view-id')).toBe('v2')
    expect(onSwitch).toHaveBeenCalled()
    expect(vi.mocked(onSwitch).mock.calls.every(c => c[0] === 'v2')).toBe(true)
  })

  it('while closing with consecutive × clicks, the × of the next tab pushed in (detail 2) closes — even for a tab made active earlier by a head press · it does not open name edit', () => {
    const { onClose } = renderBar('v1')
    fireEvent.pointerDown(nameOf('v2'), { button: 0, pointerId: 1 })
    const close = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-close"]')!
    fireEvent.click(close('v1'), { detail: 1 })
    fireEvent.click(close('v2'), { detail: 2 })
    fireEvent.doubleClick(close('v2'), { detail: 2 })
    expect(vi.mocked(onClose).mock.calls).toEqual([['v1'], ['v2']])
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('a head double-click outside the name field also opens edit · a double-click inside the input field during edit does not erase typed text', () => {
    renderBar('v1')
    fireEvent.doubleClick(head('v1'))
    const input = screen.getByTestId('tab-rename-input') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'Typed' } })
    fireEvent.doubleClick(input)
    expect((screen.getByTestId('tab-rename-input') as HTMLInputElement).value).toBe('Typed')
  })

  it('head = div · OS drag source (draggable)', () => {
    renderBar('v1')
    for (const el of screen.getAllByTestId('tab')) {
      expect(el.tagName).toBe('DIV')
      expect(el.getAttribute('draggable')).toBe('true')
    }
  })

  it('tab bar row = position reference · no scroll · no left padding · holds only heads and +', () => {
    renderBar('v1')
    const row = screen.getByTestId('tab-strip-row')
    expect(row.style.position).toBe('relative')
    expect(row.style.overflow).toBe('')
    expect(row.style.overflowX).toBe('')
    expect(row.style.paddingLeft).toBe('')
    expect(row.style.borderLeft).toBe('')
    const kinds = Array.from(row.children, c => (c as HTMLElement).dataset.testid)
    expect(kinds).toEqual(['tab', 'tab', 'tab-add'])
    expect(screen.getByTestId('tab-add').style.marginLeft).toBe('')
  })

  it('a divider exists between each pair of drawn neighbours · beside the active and hovered tab it disappears without detaching · the active surface is only on the active tab', () => {
    const tabs = ['a', 'b', 'c', 'd', 'e', 'f'].map(id => ({ id, name: id, named: true, expanded: false }))
    renderBar('b', tabs)
    // The divider sits on the head's left edge — the divider at head x = between (the neighbor before x | x).
    const sep = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-separator"]')
    const separated = () => tabs.map(t => t.id).filter(id => sep(id)?.style.opacity === '1')
    const has = (id: string, testid: string) => head(id).querySelector(`[data-testid="${testid}"]`) !== null
    expect(tabs.map(t => sep(t.id) !== null)).toEqual([false, true, true, true, true, true])
    expect(separated()).toEqual(['d', 'e', 'f'])
    expect(sep('c')!.style.opacity).toBe('0')
    expect(tabs.map(t => has(t.id, 'tab-surface'))).toEqual([false, true, false, false, false, false])

    fireEvent.pointerEnter(head('e'))
    expect(separated()).toEqual(['d'])
    expect(tabs.map(t => sep(t.id) !== null)).toEqual([false, true, true, true, true, true])
    expect(has('e', 'tab-hover')).toBe(true)

    // Hovering over the active tab does not draw a separate hover surface.
    fireEvent.pointerLeave(head('e'))
    fireEvent.pointerEnter(head('b'))
    expect(separated()).toEqual(['d', 'e', 'f'])
    expect(has('b', 'tab-hover')).toBe(false)
  })

  // PRD R27 · ADR-0295 decision 1 — top corner 10 · bottom wing 12 · left-right margin 2 · ADR-0298 — divider 1×16.
  it('active tab shape = top corner radius 10 · bottom outer wing radius 12 · divider thickness 1 · height 16 · side margin 2', () => {
    const tabs = ['a', 'b', 'c'].map(id => ({ id, name: id, named: true, expanded: false }))
    renderBar('b', tabs)
    const part = (id: string, testid: string) => head(id).querySelector<HTMLElement>(`[data-testid="${testid}"]`)!

    expect(part('b', 'tab-surface').style.borderRadius).toBe('10px 10px 0 0')
    const left = part('b', 'tab-flare-left').style
    const right = part('b', 'tab-flare-right').style
    expect([left.width, left.height, left.left, left.right]).toEqual(['12px', '12px', '-12px', ''])
    expect([right.width, right.height, right.right, right.left]).toEqual(['12px', '12px', '-12px', ''])
    for (const flare of [left, right]) {
      expect(flare.background).toContain('transparent 11.5px')
      expect(flare.background).toMatch(/var\(--tab-active-bg\) 12px/)
    }

    // The margin · thickness · margin (2 + 1 + 2) area hangs at the middle of the head boundary.
    const slot = part('c', 'tab-separator')
    expect([slot.style.width, slot.style.left, slot.style.paddingLeft, slot.style.paddingRight]).toEqual([
      '5px',
      '-2.5px',
      '2px',
      '2px',
    ])
    expect(slot.style.boxSizing).toBe('border-box')
    expect(slot.style.alignItems).toBe('center')
    const line = (slot.firstElementChild as HTMLElement).style
    expect([line.width, line.height, line.borderRadius]).toEqual(['1px', '16px', '0.5px'])
  })

  // Chrome `horizontal_tab_style_views.cc` `GetSeparatorOpacity` · `GetHoverInterpolatedSeparatorOpacity`.
  it('the divider disappears at once · only the two sides of a head whose hover ended appear with 200 ms EASE_IN · after that and where the active moved, revival is at once', () => {
    vi.useFakeTimers()
    try {
      const tabs = ['a', 'b', 'c', 'd'].map(id => ({ id, name: id, named: true, expanded: false }))
      const bar = renderBar('a', tabs)
      const sep = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-separator"]')!
      const FADE_IN = 'opacity 200ms cubic-bezier(0.3333, 0, 0.6667, 0.3333)'
      const d = sep('d')
      expect([d.style.opacity, d.style.transition]).toEqual(['1', ''])

      fireEvent.pointerEnter(head('d'))
      expect(sep('d')).toBe(d)
      expect([d.style.opacity, d.style.transition]).toEqual(['0', ''])

      fireEvent.pointerLeave(head('d'))
      expect([d.style.opacity, d.style.transition]).toEqual(['1', FADE_IN])
      act(() => {
        vi.advanceTimersByTime(200)
      })
      expect([d.style.opacity, d.style.transition]).toEqual(['1', ''])

      // When the active moves b → c, (a|b) revives at once without hover and (c|d) disappears at once.
      bar.rerender({ active: 'b' })
      bar.rerender({ active: 'c' })
      expect([sep('b').style.opacity, sep('b').style.transition]).toEqual(['1', ''])
      expect([d.style.opacity, d.style.transition]).toEqual(['0', ''])
    } finally {
      vi.useRealTimers()
    }
  })

  // The × and + of the last inactive head must not look stuck together.
  it('end divider on the right edge of the last head — only on the last head · centered on the boundary · shown only when inactive · not hovered', () => {
    const tabs = ['a', 'b', 'c'].map(id => ({ id, name: id, named: true, expanded: false }))
    const bar = renderBar('a', tabs)
    const trail = () => screen.getByTestId('tab-separator-trailing')
    expect(screen.getAllByTestId('tab-separator-trailing')).toHaveLength(1)
    expect(head('c').contains(trail())).toBe(true)
    expect([trail().style.right, trail().style.left, trail().style.width]).toEqual(['-2.5px', '', '5px'])
    expect(trail().style.opacity).toBe('1')

    fireEvent.pointerEnter(head('c'))
    expect(trail().style.opacity).toBe('0')
    fireEvent.pointerLeave(head('c'))
    expect(trail().style.opacity).toBe('1')

    bar.rerender({ active: 'c' })
    expect(trail().style.opacity).toBe('0')
  })
})

// ── Tab drag (OS drag source — TRD S21-slot-docking §4-2 · §4-4 · §4-6 · §8-2) ──
// jsdom has no DragEvent · DataTransfer, so events carry a drag data field. The source tab bar decision (`localDrag.setSourceStrip`) belongs to root receiving, so the test writes it directly; the engine's drag folding · real event spacing are not covered.

let rowWidth: number

const EASE = 'transform 200ms cubic-bezier(0.3333, 0.6667, 0.6667, 1)'
// Outside a drag — the property stays as is · only the time is 0 (a transition in progress is not cut).
const SNAP = 'transform 0ms cubic-bezier(0.3333, 0.6667, 0.6667, 1)'
/** The window fact the shell pushes (the answer to the `window_frame` pull). */
const FRAME = {
  restored: { w: 1000, h: 700 },
  maximized: false,
  fullscreen: false,
  insets: { t: 31, r: 8, b: 8, l: 8 },
  focused: true,
  caption: { buttons: true, leading_inset: 0, snap_overlay: false },
  zoom: 1,
}

const ticks = async (): Promise<void> => {
  for (let i = 0; i < 20; i++) await Promise.resolve()
}
const invokes = (cmd: string) => invokeMock.mock.calls.filter(c => c[0] === cmd).map(c => c[1])
const drops = () => invokes('tab_drop').map(a => (a as { drop: TabDrop }).drop)

function rect(left: number, top: number, width: number, height: number): DOMRect {
  return { left, top, width, height, right: left + width, bottom: top + height, x: left, y: top } as DOMRect
}

/** Width of a tab name's text. */
let nameWidth = 0

// Measure exactly as drawn — heads from `translateX` · width, the row · `+` from the constants of the hand calculation above.
function fakeRect(this: HTMLElement): DOMRect {
  const id = this.dataset.testid
  if (id === 'tab-strip-row') return rect(100, 40, rowWidth, 28)
  if (id === 'tab-add') return rect(0, 40, 40, 28)
  if (id === 'tab') return rect(100 + xOf(this), 40, parseFloat(this.style.width), 28)
  // A title does not follow its head: its text's width, up to its own limit.
  if (id === 'tab-name' && this.style.flex === '0 0 auto') return rect(0, 0, Math.min(nameWidth, parseFloat(this.style.maxWidth)), 28)
  // The title bar containing the tab bar — top margin 6 · a draggable blank area on the right · number marker · buttons stand, so it is wider than the tab bar row.
  if (id === 'title-row') return rect(100, 34, 1100, 34)
  // The tab canvas — in the viewport (jsdom 1024 × 768) the area minus the title bar 40.
  if (id === 'tab-canvas') return rect(0, 40, 1024, 728)
  return rect(0, 0, 0, 0)
}

function xOf(el: HTMLElement): number {
  return Number(/translateX\((-?[\d.]+)px\)/.exec(el.style.transform)![1])
}

function pointer(type: string, x: number, y = 50, buttons = type === 'pointermove' ? 1 : 0): void {
  act(() => {
    window.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, buttons, bubbles: true }))
  })
}

const emit = (event: string, payload: unknown) => act(() => handlers.get(event)!({ payload }))

interface FakeDt {
  data: Map<string, string>
  effectAllowed: string
  dropEffect: string
  setData: ReturnType<typeof vi.fn>
  clearData: ReturnType<typeof vi.fn>
  setDragImage: ReturnType<typeof vi.fn>
}

function fakeDt(dropEffect = 'none'): FakeDt {
  const data = new Map<string, string>()
  return {
    data,
    effectAllowed: 'uninitialized',
    dropEffect,
    setData: vi.fn((k: string, v: string) => void data.set(k, v)),
    clearData: vi.fn(() => data.clear()),
    setDragImage: vi.fn(),
  }
}

/** One drag event — carries `clientX` · `clientY` (testing-library drops those fields if there is no DragEvent). Return = not cancelled. */
function drag(type: 'dragStart' | 'dragEnd', el: HTMLElement, dt: FakeDt, x = 191, y = 50): boolean {
  const ev = createEvent[type](el, { dataTransfer: dt })
  Object.defineProperty(ev, 'clientX', { value: x })
  Object.defineProperty(ev, 'clientY', { value: y })
  let notCancelled = true
  act(() => {
    notCancelled = fireEvent(el, ev)
  })
  return notCancelled
}

const typeOf = (dt: FakeDt) => [...dt.data.keys()][0]
const valueOf = (dt: FakeDt) => JSON.parse(dt.data.get(typeOf(dt))!) as TabDragValue

/** A task different from dragstart — not a drag the engine folded. */
const nextTask = () =>
  act(async () => {
    await new Promise(resolve => setTimeout(resolve, 0))
    await ticks()
  })

const strip = (index: number, left: number, x: number) => act(() => localDrag.setSourceStrip({ index, left, x }))
const leaveZone = () => act(() => localDrag.setSourceStrip(null))

// The tab bar's transition — jsdom has no `getAnimations`, so attach it by hand (without it, it reads as no transition).
interface FakeAnimation {
  playState: string
  pending: boolean
  finished: Promise<unknown>
}
let running: FakeAnimation[] = []
const animatable = HTMLElement.prototype as unknown as { getAnimations?: () => unknown[] }

/** Settling starts at the timer after the event following the release — advance through that timer and the wait that follows. */
const flush = () =>
  act(async () => {
    await new Promise(resolve => setTimeout(resolve, 0))
    await ticks()
  })

/** Leave one position transition in progress — the returned function ends that transition. */
function holdTransition(): () => Promise<void> {
  let finish = (): void => {}
  const finished = new Promise<void>(resolve => (finish = resolve))
  const anim = { playState: 'running', pending: false, finished }
  running.push(anim)
  return async () => {
    running = running.filter(a => a !== anim)
    finish()
    await flush()
  }
}

const ABCD: ViewMeta[] = ['a', 'b', 'c', 'd'].map(id => ({ id, name: id.toUpperCase(), named: true, expanded: false }))
const BACD = [ABCD[1], ABCD[0], ABCD[2], ABCD[3]]

/**
 * Tab bar a b c d · active b before pressing. Press the a head (x 100..260) at x 180 (grab offset 80 · up to the transition echo) and dragstart at x 191.
 * Return = that drag's dataTransfer.
 */
async function startA(bar: ReturnType<typeof renderBar>): Promise<FakeDt> {
  fireEvent.pointerDown(head('a'), { button: 0, pointerId: 1, clientX: 180, clientY: 50 })
  expect(bar.onSwitch).toHaveBeenCalledWith('a')
  bar.rerender({ active: 'a' })
  const dt = fakeDt()
  drag('dragStart', head('a'), dt)
  await nextTask()
  return dt
}

describe('TabBar — tab drag (OS drag source)', () => {
  beforeEach(async () => {
    rowWidth = 700
    handlers.clear()
    invokeMock.mockReset()
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'window_frame') return FRAME
      if (cmd === 'tab_drop') return { type: 'ignored', why: 'lost-drop' }
      if (cmd === 'switch_tab_if') return true
      return undefined
    })
    __resetDragSourceForTest()
    act(() => {
      localDrag.setOutgoing(null)
      localDrag.setSourceStrip(null)
      localDrag.setTargetMarker(null)
    })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(fakeRect)
    window.matchMedia = vi.fn(() => ({ matches: false }) as MediaQueryList)
    Object.defineProperty(window.screen, 'availWidth', { value: 1920, configurable: true })
    Object.defineProperty(window.screen, 'availHeight', { value: 1080, configurable: true })
    running = []
    animatable.getAnimations = () => running
  })
  afterEach(() => {
    cleanup()
    delete animatable.getAnimations
    vi.restoreAllMocks()
  })

  /** After mount, until the identifier · window fact pull arrive. */
  async function mount(active: string | null = 'b', tabs: ViewMeta[] = ABCD, label = 'main') {
    const bar = renderBar(active, tabs, label)
    await act(async () => {
      await ticks()
    })
    return bar
  }

  // ── Drawing (outside a drag) ──

  it('head width · position = tab bar layout (usable width = row − +) · + is after the last head', async () => {
    await mount('a')
    expect(['a', 'b', 'c', 'd'].map(id => [xOf(head(id)), head(id).style.width])).toEqual([
      [0, '160px'],
      [160, '160px'],
      [320, '160px'],
      [480, '160px'],
    ])
    expect(xOf(screen.getByTestId('tab-add'))).toBe(640)
    expect(head('a').style.transition).toBe(SNAP)
  })

  it('narrow tab bar — draws only visible heads and an inactive head narrower than the active minimum width hides its close button', async () => {
    rowWidth = 140 // Usable width 100 → widths 45 · 32 · 32 · 32 · visible = the first two
    await mount('a')
    expect(headIds()).toEqual(['a', 'b'])
    expect(head('a').style.width).toBe(`${TAB_MIN_ACTIVE_W}px`)
    expect(head('a').querySelector('[data-testid="tab-close"]')).not.toBeNull()
    expect(head('b').style.width).toBe('32px')
    expect(head('b').querySelector('[data-testid="tab-close"]')).toBeNull()
  })

  // ADR-0574
  it('a tab that one slot fills: its head keeps room for the button, also in a narrow bar; an inactive one shows it where it fits', async () => {
    rowWidth = 140 // Usable width 100 → 73 for the active one, none fits beside it.
    const bar = await mount('a', [{ ...ABCD[0], expanded: true }, ...ABCD.slice(1)])
    const buttonOf = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-collapse"]')
    expect(head('a').style.width).toBe(`${TAB_EXPANDED_W}px`)
    expect(headIds()).toEqual(['a'])
    expect(buttonOf('a')).not.toBeNull()
    fireEvent.pointerDown(buttonOf('a')!, { button: 0 })
    fireEvent.click(buttonOf('a')!)
    expect(bar.onCollapse).toHaveBeenCalledExactlyOnceWith('a')
    expect(bar.onSwitch).not.toHaveBeenCalled()
    expect(bar.onClose).not.toHaveBeenCalled()
    bar.rerender({ active: 'b' })
    expect(head('a').style.width).toBe('32px')
    expect(buttonOf('a')).toBeNull()
  })

  // ADR-0574
  it('in a bar too full for the button to stay in sight the head of a tab that one slot fills is as without it, and has no button', async () => {
    rowWidth = 120 // Usable width 80 → 35 and 45.
    await mount('b', [ABCD[0], { ...ABCD[1], expanded: true }])
    expect(headIds()).toEqual(['a', 'b'])
    expect(head('b').style.width).toBe(`${TAB_MIN_ACTIVE_W}px`)
    expect(screen.queryByTestId('tab-collapse')).toBeNull()
  })

  // ADR-0574, ADR-0572: a head button like the ×, which stays the last one, 5 px from the head's edge.
  it('the button of a tab that one slot fills stands before the close button, in a circle and with an icon and stroke of the same size', async () => {
    await mount('a', [{ ...ABCD[0], expanded: true }, ...ABCD.slice(1)])
    const [collapse, close] = ['tab-collapse', 'tab-close'].map(id => head('a').querySelector<HTMLElement>(`[data-testid="${id}"]`)!)
    expect(collapse.nextElementSibling).toBe(close)
    expect(close.nextElementSibling).toBeNull()
    expect(close.parentElement!.style.paddingRight).toBe('5px')
    for (const { style } of [collapse, close]) expect([style.width, style.height, style.borderRadius]).toEqual(['22px', '22px', '50%'])
    const icon = collapse.querySelector('svg')!
    expect([icon.style.width, icon.style.height, icon.getAttribute('stroke-width')]).toEqual(['13px', '13px', close.querySelector('svg')!.getAttribute('stroke-width')])
  })

  // The browser gives each press of a run to what is under the pointer by then.
  describe('a run of clicks and the button of a tab that one slot fills', () => {
    const collapseOf = (id: string) => head(id).querySelector('[data-testid="tab-collapse"]')
    const closeOf = (id: string) => head(id).querySelector('[data-testid="tab-close"]')!
    const did = (bar: ReturnType<typeof renderBar>) => [bar.onClose, bar.onSwitch, bar.onCreate, bar.onRename].flatMap(fn => vi.mocked(fn).mock.calls)

    it.each<[string, number, () => Element, unknown[][]]>([
      ['the close button, in a narrow bar', 140, () => closeOf('a'), [['a']]],
      ['the name', 700, () => nameOf('a'), []],
      ['another head', 700, () => nameOf('b'), [['b']]],
      ["another tab's close button", 700, () => closeOf('b'), [['b']]],
      ['+', 700, () => screen.getByTestId('tab-add'), [[expect.anything()]]],
    ])('begun on it does nothing more on what takes its place: %s; a single click there works at once', async (_, width, next, acts) => {
      rowWidth = width
      const bar = await mount('a', [{ ...ABCD[0], expanded: true }, ABCD[1]])
      mouseClick(collapseOf('a')!, 1)
      expect(bar.onCollapse).toHaveBeenCalledExactlyOnceWith('a')
      bar.rerender({ tabs: ABCD.slice(0, 2) })
      expect(collapseOf('a')).toBeNull()
      for (const detail of [2, 3]) mouseClick(next(), detail)
      expect(did(bar)).toEqual([])
      expect(screen.queryByTestId('tab-rename-input')).toBeNull()

      mouseClick(next(), 1)
      expect(did(bar)).toEqual(acts)
      expect(bar.onCollapse).toHaveBeenCalledOnce()
    })

    it('begun on it while it still stands there: the tab is asked once', async () => {
      const bar = await mount('a', [{ ...ABCD[0], expanded: true }, ABCD[1]])
      for (const detail of [1, 2]) mouseClick(collapseOf('a')!, detail)
      expect(bar.onCollapse).toHaveBeenCalledOnce()
      expect(screen.queryByTestId('tab-rename-input')).toBeNull()
      // After it, the button of a tab in the background is no press on its head.
      bar.rerender({ tabs: [ABCD[0], { ...ABCD[1], expanded: true }] })
      mouseClick(collapseOf('b')!, 1)
      expect(bar.onCollapse).toHaveBeenLastCalledWith('b')
      expect(bar.onSwitch).not.toHaveBeenCalled()
    })

    it('begun on the head it appears in: the double click renames the tab and shows no other slot', async () => {
      rowWidth = 140 // Usable width 100 → a 50 of two; shown, it is 73.
      const bar = await mount('b', [{ ...ABCD[0], expanded: true }, ABCD[1]])
      expect(collapseOf('a')).toBeNull()
      mouseClick(nameOf('a'), 1)
      expect(bar.onSwitch).toHaveBeenCalledWith('a')
      bar.rerender({ active: 'a' })
      mouseClick(collapseOf('a')!, 2)
      expect(bar.onCollapse).not.toHaveBeenCalled()
      expect(screen.getByTestId('tab-rename-input').getAttribute('data-view-id')).toBe('a')
    })

    it('begun on the close button of the tab before it: that tab closes and no slot of the next is shown', async () => {
      const bar = await mount('a', [ABCD[0], { ...ABCD[1], expanded: true }])
      mouseClick(closeOf('a'), 1)
      bar.rerender({ tabs: [{ ...ABCD[1], expanded: true }], active: 'b' })
      mouseClick(collapseOf('b')!, 2)
      expect(bar.onClose).toHaveBeenCalledExactlyOnceWith('a')
      expect(bar.onCollapse).not.toHaveBeenCalled()
      expect(screen.queryByTestId('tab-rename-input')).toBeNull()
    })
  })

  // When the window is narrower than the title bar's minimum width — if row width 0 is counted as 「could not measure」, all heads stand at 160 and cover the right of the title bar.
  it('row width 0 (height present) = the measured value — draws no head at all · the tab bar root clips horizontally', async () => {
    rowWidth = 0
    await mount('a')
    expect(screen.queryAllByTestId('tab')).toEqual([])
    expect(xOf(screen.getByTestId('tab-add'))).toBe(0)
    expect(screen.getByTestId('tab-bar').style.overflowX).toBe('clip')
  })

  // ADR-0303: at the top edge of a maximized screen a press belongs to the tab under it, not to the window drag.
  it('maximized — each head also takes the press in the 6 px above it · in normal state it does not', async () => {
    const { onSwitch } = await mount('a')
    expect(screen.queryByTestId('tab-press-above')).toBeNull()
    emit('window:frame', { ...FRAME, maximized: true })
    const above = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-press-above"]')!
    expect(['a', 'b', 'c', 'd'].map(id => [above(id).style.top, above(id).style.height])).toEqual(Array(4).fill(['-6px', '6px']))
    fireEvent.pointerDown(above('b'), { button: 0, pointerId: 1 })
    expect(onSwitch).toHaveBeenCalledWith('b')
    emit('window:frame', FRAME)
    expect(screen.queryByTestId('tab-press-above')).toBeNull()
  })

  // TRD S26-window-chrome §7-9 (T-66): only where tabs are (first tab ~ `+`) is the tab bar zone; a drop on the blank to its right · draggable blank · number marker · window buttons creates a new window.
  it('tab bar zone background = 12 px before the first tab ~ + right end × tab bar row (the title row if inside the title row — including the top margin) · 15 above and below it', async () => {
    const bar = await mount('a')
    // Four heads 640 · + 640..680 → viewport 88..780 (the tab bar row goes to 800).
    expect(xOf(screen.getByTestId('tab-add'))).toBe(640)
    expect(localDrag.readStripGeometry()!.zoneViewport).toEqual({ x0: 88, y0: 25, x1: 780, y1: 83 })

    const title = document.createElement('div')
    title.dataset.testid = 'title-row'
    bar.rerender({ titleRow: { current: title } })
    expect(localDrag.readStripGeometry()).toMatchObject({ left: 100, available: 660 })
    // To the right of the + in the title bar (100..1200) is not the zone — only the vertical follows the title bar.
    expect(localDrag.readStripGeometry()!.zoneViewport).toEqual({ x0: 88, y0: 19, x1: 780, y1: 83 })
  })

  it('tab bar zone — if there are hidden heads up to the visible end where + stands · with no tabs only the 12 px and +', async () => {
    rowWidth = 140 // Usable width 100 → visible heads a(45) · b(32) · + 77..117
    const bar = await mount('a')
    expect(localDrag.readStripGeometry()!.zoneViewport).toEqual({ x0: 88, y0: 25, x1: 217, y1: 83 })

    bar.rerender({ tabs: [], active: null })
    expect(localDrag.readStripGeometry()!.zoneViewport).toEqual({ x0: 88, y0: 25, x1: 140, y1: 83 })
  })

  // ADR-0594
  it('compact — the tab is a title: no shape, no button, no rename on a double click; it is dragged as a tab, and the zone ends at its right edge', async () => {
    nameWidth = 90.3
    const bar = await mount('a', [ABCD[0]], 'slot-popup-1')
    const drawn = () =>
      ['tab-surface', 'tab-flare-left', 'tab-flare-right', 'tab-separator-trailing', 'tab-close', 'tab-add'].filter(id => screen.queryByTestId(id) !== null)
    expect(drawn()).toHaveLength(6)
    expect(localDrag.readStripGeometry()!.zoneViewport).toEqual({ x0: 88, y0: 25, x1: 300, y1: 83 })
    const title = head('a')

    bar.rerender({ compactIcon: Network })
    expect(head('a')).toBe(title)
    expect(drawn()).toEqual([])
    expect(nameOf('a').textContent).toBe(ABCD[0].name)
    expect(title.draggable).toBe(true)
    expect(localDrag.readStripGeometry()).toMatchObject({ left: 100, available: 700, zoneViewport: { x0: 95, y0: 25, x1: 228, y1: 83 } })
    // The sign that it can be dragged, all over the head and under the text.
    expect(screen.queryByTestId('tab-hover')).toBeNull()
    fireEvent.pointerEnter(title)
    const fill = screen.getByTestId('tab-hover')
    expect([fill.style.borderRadius, fill.style.background, fill.style.pointerEvents]).toEqual(['5px', 'var(--tab-hover-bg)', 'none'])
    expect([fill.style.left, fill.style.right]).toEqual(['0px', '0px'])
    expect(fill.compareDocumentPosition(nameOf('a')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    fireEvent.pointerLeave(title)
    expect(screen.queryByTestId('tab-hover')).toBeNull()
    fireEvent.doubleClick(nameOf('a'))
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()

    bar.rerender({ compactIcon: null })
    expect(drawn()).toHaveLength(6)
    expect(title.style.width).toBe('160px')
    expect(localDrag.readStripGeometry()).toMatchObject({ available: 660 })
  })

  // ADR-0594, ADR-0599: a title has 37 beside its text: 7, the icon 15, 7 and 8. What the head does not cover is the row, and a press on that goes to the window.
  it('compact — the head is as wide as its title: what is right of it drags the window, takes its double press and is no place to drop a tab', async () => {
    const named = (name: string) => [{ ...ABCD[0], name }]
    nameWidth = 90.3
    const bar = await mount('a', named('Reference graph'), 'slot-popup-1')
    bar.rerender({ compactIcon: Network })
    const width = () => {
      const w = parseFloat(head('a').style.width)
      expect(localDrag.readStripGeometry()!.zoneViewport.x1).toBe(100 + w)
      return w
    }
    expect(width()).toBe(128)
    const row = head('a').parentElement!
    expect(row.hasAttribute('data-tauri-drag-region')).toBe(true)
    expect(Array.from(row.children)).toEqual([head('a')])
    fireEvent.doubleClick(row)
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()

    nameWidth = 8
    bar.rerender({ tabs: named('G') })
    expect(width()).toBe(45)
    // A long one is cut where a tab's name is, and in a narrow row at the row's end; wide again, it has its width back.
    nameWidth = 400
    bar.rerender({ tabs: named('A title longer than a tab') })
    expect(width()).toBe(160)
    expect(nameOf('a').style.textOverflow).toBe('ellipsis')
    rowWidth = 120
    bar.rerender({ compactIcon: null })
    bar.rerender({ compactIcon: Network })
    expect(width()).toBe(120)
    rowWidth = 700
    bar.rerender({ compactIcon: null })
    bar.rerender({ compactIcon: Network })
    expect(width()).toBe(160)
  })

  // The window that takes the tab is this one, restored: its title is as wide as here.
  it('compact — dragged out of a maximized window, the grabbed point stays on the title', async () => {
    nameWidth = 63
    invokeMock.mockImplementation(async (cmd: string) => (cmd === 'window_frame' ? { ...FRAME, maximized: true } : undefined))
    const bar = await mount('a', [ABCD[0]], 'slot-popup-1')
    bar.rerender({ compactIcon: Network })
    fireEvent.pointerDown(head('a'), { button: 0, pointerId: 1, clientX: 160, clientY: 50 })
    const dt = fakeDt()
    drag('dragStart', head('a'), dt)
    expect(valueOf(dt).grab).toEqual({ x: 160, y: 50 })
  })

  // ADR-0599: the graph's window has a row of 32 px, not 40; another tab's window has the full one.
  it('a reference graph dragged out of the full row is grabbed at the same share of the lower row it gets', async () => {
    const graph = { type: 'slot', id: 's', content: { type: 'reference_graph' } }
    useViewStore.setState({ layouts: { a: { layout: graph } } } as never)
    try {
      const bar = await mount('a')
      const grabY = (id: string, x: number) => {
        fireEvent.pointerDown(head(id), { button: 0, pointerId: 1, clientX: x, clientY: 50 })
        const dt = fakeDt()
        drag('dragStart', head(id), dt)
        drag('dragEnd', head(id), dt)
        return valueOf(dt).grab.y
      }
      expect(grabY('a', 180)).toBe(40)
      await nextTask()
      bar.rerender({ active: 'b' })
      expect(grabY('b', 340)).toBe(50)
    } finally {
      useViewStore.setState({ layouts: {} })
    }
  })

  it('compact — in a maximized window the title also takes the press in the 4 px above it', async () => {
    const bar = await mount('a', [ABCD[0]], 'slot-popup-1')
    bar.rerender({ compactIcon: Network })
    expect(screen.queryByTestId('tab-press-above')).toBeNull()
    emit('window:frame', { ...FRAME, maximized: true })
    const above = screen.getByTestId('tab-press-above').style
    expect([above.top, above.height]).toEqual(['-4px', '4px'])
  })

  // ADR-0580: hidden, the row measures as nothing at the window's top left; a tab dropped there goes beside the top slot.
  it('in full screen there is no tab bar zone', async () => {
    await mount('a')
    emit('window:frame', { ...FRAME, fullscreen: true })
    expect(localDrag.readStripGeometry()).toBeNull()
    emit('window:frame', FRAME)
    expect(localDrag.readStripGeometry()).not.toBeNull()
  })

  // ── draggable condition ──

  it('head = drag source (draggable) — not a head under name edit · not main\'s last tab (Q35) · a popout with only one tab turns it off (Q34)', async () => {
    const bar = await mount('a')
    expect(['a', 'b', 'c', 'd'].map(id => head(id).getAttribute('draggable'))).toEqual(['true', 'true', 'true', 'true'])
    fireEvent.doubleClick(nameOf('b'))
    expect(head('b').getAttribute('draggable')).toBe('false')
    expect(head('a').getAttribute('draggable')).toBe('true')
    fireEvent.keyDown(screen.getByTestId('tab-rename-input'), { key: 'Escape' })

    bar.rerender({ tabs: [ABCD[0]], active: 'a' })
    expect(head('a').getAttribute('draggable')).toBe('false')
    cleanup()
    await mount('p', [{ id: 'p', name: 'P', named: true, expanded: false }], 'slot-popup-2')
    expect(head('p').getAttribute('draggable')).toBe('true')
  })

  // ── dragstart ──

  it('dragstart = one of our formats (type string · value) · effectAllowed move · label image · does not reach window · head position · DOM as is', async () => {
    const bar = await mount('b')
    fireEvent.pointerDown(head('a'), { button: 0, pointerId: 1, clientX: 180, clientY: 50 })
    bar.rerender({ active: 'a' })
    const row = screen.getByTestId('tab-strip-row')
    const nodes = screen.getAllByTestId('tab')
    const before = nodes.map(n => n.style.transform)
    const mo = new MutationObserver(() => undefined)
    mo.observe(row, { subtree: true, childList: true })
    const seen = vi.fn()
    window.addEventListener('dragstart', seen)
    const dt = fakeDt()

    const notCancelled = drag('dragStart', head('a'), dt)
    const added = mo.takeRecords()
    mo.disconnect()
    window.removeEventListener('dragstart', seen)

    expect(notCancelled).toBe(true)
    expect(seen).not.toHaveBeenCalled()
    expect(dt.clearData).toHaveBeenCalled()
    expect(dt.setData).toHaveBeenCalledTimes(1)
    expect(dt.effectAllowed).toBe('move')
    // Type = lowercase · app · drag · original size (restore 1000×700 − chrome 0) · no shape field (no cache).
    const value = valueOf(dt)
    expect(typeOf(dt)).toBe(`application/x-engram-tab;app=com.engram.test;drag=${value.drag};w=1000;h=700`)
    expect(value).toEqual({
      v: 1,
      drag: value.drag,
      view: 'a',
      from: 'main',
      initial: 'b',
      size: { w: 1000, h: 700 },
      // Tab bar left 100 + grab ratio 0.5 × the width of one new-window tab 160 · the pressed y.
      grab: { x: 180, y: 50 },
    })
    // VS Code style label — cursor (−10, −10) · removed at the next task.
    const [label, ox, oy] = dt.setDragImage.mock.calls[0] as [HTMLElement, number, number]
    expect([label.textContent, ox, oy]).toEqual(['A', -10, -10])
    expect(label.isConnected).toBe(true)
    // ★If the dragged head leaves from under the pressed point inside dragstart, the engine folds the drag★ — same node · same place · no insert or remove of the head.
    expect(screen.getAllByTestId('tab')).toEqual(nodes)
    expect(nodes.map(n => n.style.transform)).toEqual(before)
    expect(added).toEqual([])
    expect(localDrag.getOutgoing()).toEqual({ drag: value.drag, window: 'main', view: 'a', grabOffset: 80 })
    expect(invokeMock.mock.calls.filter(c => c[0] !== 'window_frame')).toEqual([])

    await nextTask()
    expect(label.isConnected).toBe(false)
  })

  // The row starts 12 page px in: new window 100 − 12 − `+` 40 = 48 page px for its one head. ADR-0578: the restored size and the grab point are window px.
  it.each([1, 1.2, 0.5])('the grab point in a narrow new window counts the empty width before its first tab — zoom %f', async zoom => {
    invokeMock.mockImplementation(async (cmd: string) => (cmd === 'window_frame' ? { ...FRAME, restored: { w: 100 * zoom, h: 700 }, zoom } : undefined))
    const bar = await mount('b')
    const dt = await startA(bar)
    const { size, grab } = valueOf(dt)
    expect(size).toEqual({ w: 100 * zoom, h: 700 })
    expect(grab.x).toBeCloseTo((100 + 0.5 * 48) * zoom, 6)
    expect(grab.y).toBeCloseTo(50 * zoom, 6)
  })

  // The title row is as high maximized as it is in normal state, so nothing is added for the new window.
  it('a tab released from a maximized window — the new window\'s chrome · the grabbed y are the source\'s own', async () => {
    invokeMock.mockImplementation(async (cmd: string) => (cmd === 'window_frame' ? { ...FRAME, maximized: true } : undefined))
    const bar = await mount('b')
    const title = document.createElement('div')
    title.dataset.testid = 'title-row'
    const canvas = document.createElement('div')
    canvas.dataset.testid = 'tab-canvas'
    bar.rerender({ titleRow: { current: title }, canvas: () => canvas })
    fireEvent.pointerDown(head('a'), { button: 0, pointerId: 1, clientX: 180, clientY: 50 })
    bar.rerender({ active: 'a' })
    const dt = fakeDt()
    drag('dragStart', head('a'), dt)
    // Chrome = 768 − 728 = 40 · original size = restore 1000 × (700 − 40).
    const value = valueOf(dt)
    expect(typeOf(dt)).toBe(`application/x-engram-tab;app=com.engram.test;drag=${value.drag};w=1000;h=660`)
    expect(value).toMatchObject({ size: { w: 1000, h: 700 }, grab: { x: 180, y: 50 } })
  })

  // ADR-0578 — `restored`, the insets and `screen.avail*` are window px; the viewport, the canvas and the pointer are page px.
  it.each([-3, -1, 0, 1, 6])('a tab released from a window at zoom level %i — size, grabbed point and original size are window px', async level => {
    const zoom = 1.2 ** level
    for (const restored of [FRAME.restored, null]) {
      cleanup()
      const facts = { ...FRAME, restored, zoom }
      invokeMock.mockImplementation(async (cmd: string) => (cmd === 'window_frame' ? facts : undefined))
      const bar = await mount('b')
      const canvas = document.createElement('div')
      canvas.dataset.testid = 'tab-canvas'
      bar.rerender({ canvas: () => canvas })
      fireEvent.pointerDown(head('a'), { button: 0, pointerId: 1, clientX: 180, clientY: 50 })
      bar.rerender({ active: 'a' })
      const dt = fakeDt()
      drag('dragStart', head('a'), dt)

      const { size, grab } = valueOf(dt)
      // jsdom's viewport is 1024 × 768; more than the work area 1920 × 1080 less the insets is cut to it.
      const { MAXIMIZED_INSET_DIP } = DOCK_CONSTANTS
      const page = (px: number, area: number) => (px * zoom > area ? area - 2 * MAXIMIZED_INSET_DIP : px * zoom)
      const want = restored ?? { w: page(1024, 1920 - 16), h: page(768, 1080 - 39) }
      expect(size!.w).toBeCloseTo(want.w, 6)
      expect(size!.h).toBeCloseTo(want.h, 6)
      // Half of the head of 160 that begins at 100, in the new window as in this one.
      expect(grab.x).toBeCloseTo(180 * zoom, 6)
      expect(grab.y).toBeCloseTo(50 * zoom, 6)
      // Less the chrome of 40 page px.
      const original = [Math.round(want.w), Math.round(want.h - 40 * zoom)]
      expect(typeOf(dt)).toContain(`;w=${original[0]};h=${original[1]}`)
    }
  })

  it('a drag pressed on the close button (the engine fires it on the head) · a text drag started from the name input → cancelled · no data · reaches window', async () => {
    await mount('a')
    const seen = vi.fn()
    window.addEventListener('dragstart', seen)
    try {
      fireEvent.pointerDown(screen.getAllByTestId('tab-close')[1], { button: 0 })
      const blocked = fakeDt()
      expect(drag('dragStart', head('b'), blocked)).toBe(false)
      expect(blocked.setData).not.toHaveBeenCalled()

      const input = openEdit('a')
      const text = fakeDt()
      expect(drag('dragStart', input, text)).toBe(false)
      expect(text.setData).not.toHaveBeenCalled()
      expect(seen).toHaveBeenCalledTimes(2)
    } finally {
      window.removeEventListener('dragstart', seen)
    }
    expect(localDrag.getOutgoing()).toBeNull()

    // The next press drags again.
    fireEvent.keyDown(screen.getByTestId('tab-rename-input'), { key: 'Escape' })
    fireEvent.pointerDown(nameOf('c'), { button: 0, clientX: 450, clientY: 50 })
    const ok = fakeDt()
    expect(drag('dragStart', head('c'), ok)).toBe(true)
    expect(ok.setData).toHaveBeenCalledTimes(1)
  })

  it('a drag outside heads (tree row · file etc.) is not touched — neither blocked, cut nor carried', async () => {
    await mount('a')
    const seen = vi.fn()
    window.addEventListener('dragstart', seen)
    const dt = fakeDt()
    const notCancelled = drag('dragStart', screen.getByTestId('tab-bar'), dt)
    window.removeEventListener('dragstart', seen)
    expect(notCancelled).toBe(true)
    expect(seen).toHaveBeenCalledTimes(1)
    expect(dt.setData).not.toHaveBeenCalled()
    expect(localDrag.getOutgoing()).toBeNull()
  })

  // ── Source tab bar while dragging ──

  it('inside the zone — the dragged head follows the cursor directly (no switch · on top) and neighbours step aside in the confirmed order with 200 ms EASE_OUT · DOM · key as is', async () => {
    const bar = await mount('b')
    const row = screen.getByTestId('tab-strip-row')
    const nodes = screen.getAllByTestId('tab')
    await startA(bar)

    // The first decision that enters the zone = confirmed without a threshold (Chrome `justAttached`).
    strip(1, 120, 300)
    expect(xOf(head('a'))).toBe(120)
    expect(head('a').style.transition).toBe('none')
    expect(head('a').style.zIndex).toBe('1')
    expect([xOf(head('b')), xOf(head('c')), xOf(head('d'))]).toEqual([0, 320, 480])
    expect(head('b').style.transition).toBe(EASE)
    expect(screen.getAllByTestId('tab')).toEqual(nodes)
    expect(screen.getByTestId('tab-strip-row')).toBe(row)
    expect(localDrag.readStripGeometry()).toMatchObject({ left: 100, tabs: ['b', 'a', 'c', 'd'], available: 660 })
    expect(localDrag.readStripGeometry()!.zoneViewport).toEqual({ x0: 88, y0: 25, x1: 780, y1: 83 })

    // A move back within the threshold (tab width 160 → 16 px) does not change the position — only the dragged head follows.
    strip(0, 110, 290)
    expect(xOf(head('a'))).toBe(110)
    expect(xOf(head('b'))).toBe(0)
    // Past the threshold, to the position of that decision.
    strip(0, 60, 240)
    expect([xOf(head('a')), xOf(head('b'))]).toEqual([60, 160])
    expect(invokes('tab_drop')).toEqual([])
  })

  it('outside the zone = paints the remaining tab (the active before pressing) and the head returns to the model position in 200 ms · when it comes back the dragged tab', async () => {
    const bar = await mount('b')
    await startA(bar)
    strip(1, 120, 300)
    leaveZone()
    expect(head('b').getAttribute('data-active')).toBe('true')
    expect(head('a').getAttribute('data-active')).toBe('false')
    expect([0, 160, 320, 480]).toEqual(['a', 'b', 'c', 'd'].map(id => xOf(head(id))))
    expect(head('a').style.transition).toBe(EASE)

    strip(0, 30, 210)
    expect(head('a').getAttribute('data-active')).toBe('true')
    expect(xOf(head('a'))).toBe(30)
    expect(invokes('tab_drop')).toEqual([])
  })

  it('the dragged head is drawn even if the layout hides it — detaching the source node means dragend never comes', async () => {
    rowWidth = 140 // Usable width 100 — with active b only a · b are visible
    const bar = await mount('b', ABCD)
    fireEvent.pointerDown(head('b'), { button: 0, clientX: 140, clientY: 50 })
    bar.rerender({ tabs: [ABCD[1], ABCD[0], ABCD[2], ABCD[3]], active: 'b' })
    const b = head('b')
    drag('dragStart', b, fakeDt(), 145)
    await nextTask()
    // While dragging, the LLM inserted one tab in front and b was pushed past the visible end.
    bar.rerender({ tabs: [{ id: 'z', name: 'Z', named: true, expanded: false }, ABCD[0], ABCD[2], ABCD[1], ABCD[3]], active: 'b' })
    leaveZone()
    expect(head('b')).toBe(b)
  })

  // ── dragend ──

  it.each([
    ['none', 'none'],
    ['move', 'move'],
    ['copy', 'none'],
  ])('dragend(dropEffect=%s) → tab_drop{NewWindow{by: DragEnd{effect: %s}}} once', async (dropEffect, effect) => {
    const bar = await mount('b')
    const dt = await startA(bar)
    drag('dragEnd', head('a'), fakeDt(dropEffect))
    expect(drops()).toEqual([
      {
        drag: valueOf(dt).drag,
        view: 'a',
        from: 'main',
        initial: 'b',
        to: { type: 'new_window', by: { type: 'drag_end', effect }, size: { w: 1000, h: 700 }, grab: { x: 180, y: 50 } },
      },
    ])
    // Two dragends of the same drag = one.
    drag('dragEnd', head('a'), fakeDt(dropEffect))
    expect(drops()).toHaveLength(1)
  })

  it('after the drop — the dragged head slides to the confirmed position, and in the very frame the model order arrives model position = the same position · same node', async () => {
    const bar = await mount('b')
    const nodes = screen.getAllByTestId('tab')
    const dt = await startA(bar)
    strip(1, 120, 300)
    drag('dragEnd', head('a'), fakeDt('move'))
    expect(xOf(head('a'))).toBe(160)
    expect(head('a').style.transition).toBe(EASE)

    bar.rerender({ tabs: BACD })
    expect([xOf(head('b')), xOf(head('a')), xOf(head('c')), xOf(head('d'))]).toEqual([0, 160, 320, 480])
    expect(screen.getAllByTestId('tab')).toEqual(nodes)
    emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'applied' })
    expect(localDrag.getOutgoing()).toBeNull()
    expect(head('a').style.zIndex).toBe('1')
  })

  it('same-webview in-place drop (the root drop records it) → sends nothing · released at once to the model position · no revert', async () => {
    const bar = await mount('b')
    const dt = await startA(bar)
    strip(1, 120, 300)
    localDrag.markLocalDrop(valueOf(dt).drag)
    drag('dragEnd', head('a'), fakeDt('move'))
    expect(invokes('tab_drop')).toEqual([])
    expect(['a', 'b', 'c', 'd'].map(id => xOf(head(id)))).toEqual([0, 160, 320, 480])
    expect(head('a').getAttribute('data-active')).toBe('true')
    expect(localDrag.getOutgoing()).toBeNull()
    expect(localDrag.takeLocalDrop(valueOf(dt).drag)).toBe(false)
    await act(async () => {
      await ticks()
    })
    expect(invokes('switch_tab_if')).toEqual([])
  })

  it('dragend in the same task as dragstart (a drag the engine collapsed) → sends nothing · released · no revert', async () => {
    const bar = await mount('b')
    fireEvent.pointerDown(head('a'), { button: 0, clientX: 180, clientY: 50 })
    bar.rerender({ active: 'a' })
    const dt = fakeDt()
    drag('dragStart', head('a'), dt)
    drag('dragEnd', head('a'), fakeDt('none'))
    await nextTask()
    expect(invokes('tab_drop')).toEqual([])
    expect(localDrag.getOutgoing()).toBeNull()
    emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'canceled' })
    expect(invokes('switch_tab_if')).toEqual([])
  })

  it('tab_drop invoke error → releases the swapped drawing at once', async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'window_frame') return FRAME
      if (cmd === 'tab_drop') throw new Error('ipc down')
      return undefined
    })
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const bar = await mount('b')
    await startA(bar)
    leaveZone()
    drag('dragEnd', head('a'), fakeDt('none'))
    expect(head('b').getAttribute('data-active')).toBe('true')
    await act(async () => {
      await ticks()
    })
    expect(head('a').getAttribute('data-active')).toBe('true')
    expect(localDrag.getOutgoing()).toBeNull()
  })

  // ── Result notice · restoring the original selection (§4-6) ──

  it.each(['canceled', 'ignored'] as const)(
    'done{%s} (own dragend none) → switch_tab_if(initial, expect = dragged tab) once · initial is painted while reverting',
    async outcome => {
      const bar = await mount('b')
      const dt = await startA(bar)
      drag('dragEnd', head('a'), fakeDt('none'))
      emit('tab_drop:done', { drag: valueOf(dt).drag, outcome })
      emit('tab_drop:done', { drag: valueOf(dt).drag, outcome })
      expect(invokes('switch_tab_if')).toEqual([{ window: 'main', view: 'b', expect: 'a' }])
      expect(head('b').getAttribute('data-active')).toBe('true')
      // The restore arrives — release it with that notice.
      bar.rerender({ active: 'b' })
      expect(head('b').getAttribute('data-active')).toBe('true')
      expect(localDrag.getOutgoing()).toBeNull()
    },
  )

  it('branches that do not revert — the active changed in between · initial = dragged tab · Rejected · own dragend is move · someone else\'s drag', async () => {
    const cases: Array<{ name: string; run: (bar: ReturnType<typeof renderBar>) => Promise<void> }> = [
      {
        name: 'active changed',
        run: async bar => {
          const dt = await startA(bar)
          drag('dragEnd', head('a'), fakeDt('none'))
          bar.rerender({ active: 'c' })
          emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'canceled' })
        },
      },
      {
        name: 'initial = view',
        run: async bar => {
          bar.rerender({ active: 'a' })
          fireEvent.pointerDown(head('a'), { button: 0, clientX: 180, clientY: 50 })
          const dt = fakeDt()
          drag('dragStart', head('a'), dt)
          await nextTask()
          drag('dragEnd', head('a'), fakeDt('none'))
          emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'ignored' })
        },
      },
      {
        name: 'Rejected',
        run: async bar => {
          const dt = await startA(bar)
          drag('dragEnd', head('a'), fakeDt('none'))
          emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'rejected' })
        },
      },
      {
        name: 'move + Ignored',
        run: async bar => {
          const dt = await startA(bar)
          drag('dragEnd', head('a'), fakeDt('move'))
          emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'ignored' })
          emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'canceled' })
        },
      },
      {
        name: 'a drag of someone else',
        run: async bar => {
          await startA(bar)
          drag('dragEnd', head('a'), fakeDt('none'))
          emit('tab_drop:done', { drag: 'someone-else', outcome: 'canceled' })
        },
      },
    ]
    for (const c of cases) {
      cleanup()
      __resetDragSourceForTest()
      invokeMock.mockClear()
      const bar = await mount('b')
      await c.run(bar)
      await act(async () => {
        await ticks()
      })
      expect(invokes('switch_tab_if'), c.name).toEqual([])
    }
  })

  it('a revert error is caught, only a log is left and it falls back to the model active', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'window_frame') return FRAME
      if (cmd === 'tab_drop') return { type: 'canceled' }
      if (cmd === 'switch_tab_if') throw new Error('TabNotFound')
      return undefined
    })
    const bar = await mount('b')
    const dt = await startA(bar)
    drag('dragEnd', head('a'), fakeDt('none'))
    emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'canceled' })
    expect(head('b').getAttribute('data-active')).toBe('true')
    await act(async () => {
      await ticks()
    })
    expect(warn.mock.calls.some(c => String(c[0]).includes('switch_tab_if'))).toBe(true)
    expect(head('a').getAttribute('data-active')).toBe('true')
  })

  it('if the dragged tab is pressed before the revert lands, switch_tab is sent even if the model active is that tab — if the shell applies in order the final active = the pressed tab', async () => {
    // The shell — applies the commands it received in order (a restore changes only when `expect` matches). The apply is pushed by hand.
    let shellActive = 'a'
    const queue: Array<() => void> = []
    invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === 'window_frame') return FRAME
      if (cmd === 'tab_drop') return { type: 'canceled' }
      if (cmd === 'switch_tab_if') {
        const { view, expect: want } = args as { view: string; expect: string }
        return new Promise<boolean>(resolve =>
          queue.push(() => {
            const changed = shellActive === want
            if (changed) shellActive = view
            resolve(changed)
          }),
        )
      }
      return undefined
    })
    const bar = await mount('b')
    const dt = await startA(bar)
    drag('dragEnd', head('a'), fakeDt('none'))
    emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'canceled' })
    expect(invokes('switch_tab_if')).toEqual([{ window: 'main', view: 'b', expect: 'a' }])
    expect(head('b').getAttribute('data-active')).toBe('true')

    const onSwitch = vi.mocked(bar.onSwitch)
    onSwitch.mockClear()
    onSwitch.mockImplementation(view => void queue.push(() => (shellActive = view)))
    // Even if a canvas press releases the redraw first, the restore is still in the shell.
    fireEvent.pointerDown(document.body, { button: 0 })
    expect(head('a').getAttribute('data-active')).toBe('true')
    fireEvent.pointerDown(head('a'), { button: 0, pointerId: 1, clientX: 180, clientY: 50 })
    expect(onSwitch.mock.calls).toEqual([['a']])

    for (const apply of queue.splice(0)) {
      await act(async () => {
        apply()
        await ticks()
      })
      bar.rerender({ active: shellActive })
    }
    expect(shellActive).toBe('a')
    expect(head('a').getAttribute('data-active')).toBe('true')

    // A press on the active tab after the restore arrives is an ordinary press.
    onSwitch.mockClear()
    fireEvent.pointerDown(head('a'), { button: 0, pointerId: 1, clientX: 180, clientY: 50 })
    expect(onSwitch).not.toHaveBeenCalled()
  })

  it('if that tab leaves that window during the drag (LLM close) it is released — remaining heads as the model says', async () => {
    const bar = await mount('b')
    await startA(bar)
    leaveZone()
    bar.rerender({ tabs: [ABCD[1], ABCD[2], ABCD[3]], active: 'b' })
    expect(headIds()).toEqual(['b', 'c', 'd'])
    expect([xOf(head('b')), xOf(head('c')), xOf(head('d'))]).toEqual([0, 160, 320])
    expect(localDrag.getOutgoing()).toBeNull()
  })

  // ── The vertical line of another window's drag (the root dragover writes it) ──

  it('vertical line = 2 px · centered on that x (1 px at each head end) · not drawn if absent', async () => {
    await mount('a')
    expect(screen.queryByTestId('tab-drop-marker')).toBeNull()
    act(() => localDrag.setTargetMarker(160))
    const line = screen.getByTestId('tab-drop-marker')
    expect([xOf(line), line.style.width]).toEqual([159, '2px'])
    act(() => localDrag.setTargetMarker(null))
    expect(screen.queryByTestId('tab-drop-marker')).toBeNull()
  })

  // ── Head DOM order = tab key · screen reader order ──

  /** Until a is moved behind b (model echo b · a · c · d) and that drag is released — after the drop a position transition is in progress. */
  async function reorderAThenRelease(bar: ReturnType<typeof renderBar>): Promise<() => Promise<void>> {
    const dt = await startA(bar)
    strip(1, 120, 300)
    const settle = holdTransition()
    drag('dragEnd', head('a'), fakeDt('move'))
    bar.rerender({ tabs: BACD })
    emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'applied' })
    return settle
  }

  it('once the drag is released and the position transition ends, head DOM order is aligned to the visible order — same node · same position · row as is', async () => {
    const bar = await mount('b')
    const row = screen.getByTestId('tab-strip-row')
    const [a, b, c, d] = screen.getAllByTestId('tab')
    const settle = await reorderAThenRelease(bar)
    await flush()
    expect(screen.getAllByTestId('tab')).toEqual([a, b, c, d])

    await settle()
    expect(screen.getAllByTestId('tab')).toEqual([b, a, c, d])
    expect([xOf(b), xOf(a), xOf(c), xOf(d)]).toEqual([0, 160, 320, 480])
    expect(screen.getByTestId('tab-strip-row')).toBe(row)
  })

  it('after dropping but before the drag is released (waiting for done) it does not align even when the transition ends', async () => {
    const bar = await mount('b')
    const [a, b, c, d] = screen.getAllByTestId('tab')
    const dt = await startA(bar)
    strip(1, 120, 300)
    drag('dragEnd', head('a'), fakeDt('move'))
    bar.rerender({ tabs: BACD })
    await flush()
    expect(screen.getAllByTestId('tab')).toEqual([a, b, c, d])
    emit('tab_drop:done', { drag: valueOf(dt).drag, outcome: 'applied' })
    await flush()
    expect(screen.getAllByTestId('tab')).toEqual([b, a, c, d])
  })

  it('a press arriving before aligning blocks aligning even if the transition ends meanwhile, and on release it aligns after the event following that release', async () => {
    const bar = await mount('b')
    const [a, b, c, d] = screen.getAllByTestId('tab')
    const settle = await reorderAThenRelease(bar)

    fireEvent.pointerDown(c, { button: 0, pointerId: 1, clientX: 450, clientY: 50 })
    await settle()
    expect(screen.getAllByTestId('tab')).toEqual([a, b, c, d])

    pointer('pointerup', 450)
    expect(screen.getAllByTestId('tab')).toEqual([a, b, c, d])
    await flush()
    expect(screen.getAllByTestId('tab')).toEqual([b, a, c, d])
  })

  it('an animation left as fill after finishing is not waited for', async () => {
    const bar = await mount('b')
    const [a, b, c, d] = screen.getAllByTestId('tab')
    await reorderAThenRelease(bar)
    running = [{ playState: 'finished', pending: false, finished: Promise.resolve() }]
    let polls = 0
    // If the wait spins in place, after the fifth give an empty list so the test fails instead of hanging.
    animatable.getAnimations = () => (++polls > 5 ? [] : running)

    await flush()
    expect(screen.getAllByTestId('tab')).toEqual([b, a, c, d])
    expect(polls).toBe(1)
  })

  it('an order changed by another path at rest becomes the DOM order at once, and during name edit it is deferred until the edit ends', async () => {
    const bar = await mount('a')
    const [a, b, c, d] = screen.getAllByTestId('tab')
    bar.rerender({ tabs: BACD })
    expect(screen.getAllByTestId('tab')).toEqual([b, a, c, d])

    fireEvent.doubleClick(nameOf('c'))
    bar.rerender({ tabs: [ABCD[3], ABCD[1], ABCD[0], ABCD[2]] })
    expect(screen.getAllByTestId('tab')).toEqual([b, a, c, d])

    fireEvent.keyDown(screen.getByTestId('tab-rename-input'), { key: 'Escape' })
    expect(screen.getAllByTestId('tab')).toEqual([d, b, a, c])
  })

  // ── Name edit · narrow tab bar ──
  it('narrow tab bar — even if the second click of an inactive head double-click lands on a just-appeared close button it does not close and opens edit · a close pressed separately after that closes', () => {
    rowWidth = 140 // Usable width 100 → a 45 · b 32 (no close button) · visible = the first two · b is at screen x 145..177
    const bar = renderBar('a', ABCD)
    expect(head('b').querySelector('[data-testid="tab-close"]')).toBeNull()
    fireEvent.pointerDown(nameOf('b'), { button: 0, pointerId: 1, clientX: 160, clientY: 50 })
    expect(bar.onSwitch).toHaveBeenCalledWith('b')
    bar.rerender({ active: 'b' })
    pointer('pointerup', 160)
    fireEvent.click(head('b'), { detail: 1 })

    const close = head('b').querySelector<HTMLElement>('[data-testid="tab-close"]')!
    fireEvent.pointerDown(close, { button: 0, pointerId: 1, clientX: 160, clientY: 50 })
    fireEvent.click(close, { detail: 2 })
    fireEvent.doubleClick(close, { detail: 2 })
    expect(bar.onClose).not.toHaveBeenCalled()
    const input = screen.getByTestId('tab-rename-input')
    expect(input.getAttribute('data-view-id')).toBe('b')

    fireEvent.keyDown(input, { key: 'Escape' })
    fireEvent.click(head('b').querySelector<HTMLElement>('[data-testid="tab-close"]')!, { detail: 1 })
    expect(bar.onClose).toHaveBeenCalledWith('b')
  })

  it('narrow tab bar — even an active head whose name field width is 0 opens edit by a head double-click, and the head under edit is pulled to the standard width · on top · to the row\'s left end and covers beyond the usable width (the + spot)', () => {
    rowWidth = 140 // Active b → a 32 (x 0) · b 45 (x 32) · + x 77 · usable width 100 — while editing b is 0..160
    renderBar('b', ABCD)
    expect(xOf(head('b'))).toBe(32)
    fireEvent.doubleClick(head('b'))
    expect(screen.getByTestId('tab-rename-input').getAttribute('data-view-id')).toBe('b')
    expect(head('b').style.width).toBe('160px')
    expect(head('b').style.zIndex).toBe('2')
    expect(xOf(head('b'))).toBe(0)

    fireEvent.keyDown(screen.getByTestId('tab-rename-input'), { key: 'Escape' })
    expect(head('b').style.width).toBe(`${TAB_MIN_ACTIVE_W}px`)
    expect(xOf(head('b'))).toBe(32)
  })

  it('a head under edit widens in place if there is room on the right', () => {
    rowWidth = 500 // Usable width 460 → heads 115 · x 0 · 115 · 230 · 345
    renderBar('a', ABCD)
    fireEvent.doubleClick(nameOf('c'))
    expect([xOf(head('c')), head('c').style.width]).toEqual([230, '160px'])
  })

  it('a press on a neighbour spot covered by the widened edit head commits the edit and only switches to that neighbour · presses on the pre-widening spot · on the input field are as is', () => {
    rowWidth = 500 // Heads 115 · x 0 · 115 · 230 · 345 → while editing, c 230..390 covers the left of d (345..460)
    const bar = renderBar('c', ABCD)
    fireEvent.doubleClick(nameOf('c'))
    const input = screen.getByTestId('tab-rename-input')
    fireEvent.change(input, { target: { value: 'Renamed' } })

    fireEvent.pointerDown(input, { button: 0, pointerId: 1, clientX: 450, clientY: 50 })
    fireEvent.pointerDown(head('c'), { button: 0, pointerId: 1, clientX: 400, clientY: 50 })
    expect(bar.onSwitch).not.toHaveBeenCalled()
    expect(screen.getByTestId('tab-rename-input')).toBe(input)

    fireEvent.pointerDown(head('c'), { button: 0, pointerId: 1, clientX: 450, clientY: 50 })
    expect(bar.onRename).toHaveBeenCalledWith('c', 'Renamed')
    expect(bar.onSwitch).toHaveBeenCalledWith('d')
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('auto-named tab — pressing a covered neighbour spot without changing the text does not call onRename and only switches to that neighbour', () => {
    rowWidth = 500 // The same place as the test above — while editing, c 230..390 covers the left of d (345..460)
    const bar = renderBar('c', ABCD.map(tab => ({ ...tab, named: false, expanded: false })))
    fireEvent.doubleClick(nameOf('c'))
    fireEvent.pointerDown(head('c'), { button: 0, pointerId: 1, clientX: 450, clientY: 50 })
    expect(bar.onRename).not.toHaveBeenCalled()
    expect(bar.onSwitch).toHaveBeenCalledWith('d')
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('narrow tab bar — a press on a neighbour spot covered by the edit head pulled left also switches to that neighbour, and a press on the + spot with no head underneath is left as now', () => {
    rowWidth = 140 // Active b → a 32 (x 0) · b 45 (x 32) · + x 77 — while editing b is 0..160
    const bar = renderBar('b', ABCD)
    fireEvent.doubleClick(head('b'))
    fireEvent.pointerDown(head('b'), { button: 0, pointerId: 1, clientX: 190, clientY: 50 })
    expect(screen.getByTestId('tab-rename-input').getAttribute('data-view-id')).toBe('b')
    expect(bar.onCreate).not.toHaveBeenCalled()

    fireEvent.pointerDown(head('b'), { button: 0, pointerId: 1, clientX: 110, clientY: 50 })
    expect(bar.onSwitch).toHaveBeenCalledWith('a')
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it('the × of a tab under name edit does not steal input field focus on press and closes on the first click · when that tab leaves the model the edit also ends and head DOM order is aligned again', () => {
    const bar = renderBar('a', ABCD)
    const [a, b, , d] = screen.getAllByTestId('tab')
    fireEvent.doubleClick(nameOf('c'))
    const input = screen.getByTestId('tab-rename-input')
    const close = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-close"]')!

    expect(fireEvent.mouseDown(close('b'))).toBe(true)
    expect(fireEvent.mouseDown(close('c'))).toBe(false)
    expect(document.activeElement).toBe(input)
    fireEvent.click(close('c'), { detail: 1 })
    expect(bar.onClose).toHaveBeenCalledWith('c')
    expect(bar.onRename).not.toHaveBeenCalled()

    bar.rerender({ tabs: [ABCD[0], ABCD[1], ABCD[3]] })
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
    bar.rerender({ tabs: [ABCD[3], ABCD[0], ABCD[1]] })
    expect(screen.getAllByTestId('tab')).toEqual([d, a, b])
  })
})

// ADR-0505: Enter/Esc in the name field are the keymap's `tabbar > textInput` rows, resolved by the window listener installed above.
describe('TabBar — rename keys through the keymap', () => {
  const AUTO: ViewMeta[] = [
    { id: 'v1', name: 'Agent tree', named: false, expanded: false },
    { id: 'v2', name: 'View 2', named: true, expanded: false },
  ]

  it.each([
    ['enter', {}],
    ['shift+enter', { shiftKey: true }],
    ['ctrl+enter', { ctrlKey: true }],
    ['alt+enter', { altKey: true }],
  ])('%s commits as a deliberate Enter (an untouched auto name is sent) and is consumed', (_key, mods) => {
    const { onRename } = renderBar('v1', AUTO)
    const input = openEditForV1()
    expect(fireEvent.keyDown(input, { key: 'Enter', ...mods })).toBe(false)
    expect(onRename).toHaveBeenCalledTimes(1)
    expect(onRename).toHaveBeenCalledWith('v1', 'Agent tree')
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it.each([
    ['escape', {}],
    ['shift+escape', { shiftKey: true }],
  ])('%s cancels (no rename, the field closes) and is consumed', (_key, mods) => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: 'Whatever' } })
    expect(fireEvent.keyDown(input, { key: 'Escape', ...mods })).toBe(false)
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
  })

  it.each([
    ['alt+shift+enter', { key: 'Enter', altKey: true, shiftKey: true }],
    ['meta+enter', { key: 'Enter', metaKey: true }],
    ['ctrl+escape', { key: 'Escape', ctrlKey: true }],
  ])('%s, a combination outside the default rows, neither commits nor cancels', (_key, init) => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: 'Renamed' } })
    expect(fireEvent.keyDown(input, init)).toBe(true)
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.getByTestId('tab-rename-input')).toBe(input)
  })

  it('a composing Enter (IME) stays with the field — no commit; a plain Enter then commits', () => {
    const { onRename } = renderBar('v1')
    const input = openEditForV1()
    fireEvent.change(input, { target: { value: 'Renamed' } })
    expect(fireEvent.keyDown(input, { key: 'Enter', isComposing: true })).toBe(true)
    expect(onRename).not.toHaveBeenCalled()
    expect(screen.getByTestId('tab-rename-input')).toBe(input)
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(onRename).toHaveBeenCalledWith('v1', 'Renamed')
  })

  it('typed keys reach the field: a letter, Space, arrows, Home/End and Backspace are not consumed and the edit stays', () => {
    renderBar('v1')
    const input = openEditForV1()
    for (const key of ['a', ' ', 'ArrowLeft', 'ArrowRight', 'Home', 'End', 'Backspace']) {
      expect(fireEvent.keyDown(input, { key }), key).toBe(true)
    }
    expect(screen.getByTestId('tab-rename-input')).toBe(input)
    expect(document.activeElement).toBe(input)
  })
})

// T-282 — failure-reporting rule a: the refusal of a rename shows once, whatever committed it.
describe('TabBar — a refused rename', () => {
  beforeEach(() => {
    __resetKeyFailuresForTest()
    vi.spyOn(console, 'warn').mockImplementation(() => {})
  })
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it.each([
    ['Enter', { key: 'Enter', commandId: 'rename.commit' }, (field: HTMLElement): void => { fireEvent.keyDown(field, { key: 'Enter', code: 'Enter' }) }],
    ['a blur', { key: null, commandId: 'tab.rename' }, (field: HTMLElement): void => { fireEvent.blur(field) }],
  ])('committed by %s it shows exactly one failure band', async (_how, band, commit) => {
    const refusal = Promise.reject(new Error('refused (test)'))
    const onRename = vi.fn(() => refusal)
    renderBar('v1').rerender({ onRename })
    const field = openEditForV1()
    fireEvent.change(field, { target: { value: 'Renamed' } })
    commit(field)
    // Every reporter of this rejection has run once a later task runs.
    await act(() => new Promise(resolve => setTimeout(resolve, 0)))
    expect(onRename).toHaveBeenCalledTimes(1)
    expect(keyFailures()).toEqual([expect.objectContaining({ ...band, message: 'refused (test)' })])
  })
})

// R12: the close and + tooltips show the key that runs their command in the tab bar (`tabbar → global`), live.
describe('TabBar — key labels in tooltips', () => {
  const renderWith = (keybindings: KeybindingsClient, tabs = TABS) =>
    render(
      <TabBar label="main" tabs={tabs} active="v1" onSwitch={vi.fn()} onCreate={vi.fn()} onClose={vi.fn()} onRename={vi.fn()} onCollapse={vi.fn()} keybindings={keybindings} />,
    )
  /** Unbinds the default keys of the two commands. */
  const NO_DEFAULTS = [
    { key: 'ctrl+t', command: null },
    { key: 'ctrl+w', command: null },
  ]
  const closeOf = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-close"]')!

  it('the default keys show: Ctrl+T on +, Ctrl+W on the active tab only', () => {
    renderWith(fakeKeybindingsClient(null).client)
    expect(screen.getByTestId('tab-add').title).toBe(`${t('tab.create')} (Ctrl+T)`)
    expect(closeOf('v1').title).toBe(`${t('tab.close', { name: 'View 1' })} (Ctrl+W)`)
    expect(closeOf('v2').title).toBe(t('tab.close', { name: 'View 2' }))
  })

  it('the button of a tab that one slot fills: the key on the active tab only, none while its name is edited', () => {
    renderWith(fakeKeybindingsClient(null).client, TABS.map(tab => ({ ...tab, expanded: true })))
    const buttonOf = (id: string) => head(id).querySelector<HTMLElement>('[data-testid="tab-collapse"]')
    expect(buttonOf('v1')!.title).toBe(`${t('slot.collapse')} (Ctrl+Shift+Enter)`)
    expect(buttonOf('v2')!.title).toBe(t('slot.collapse'))
    openEdit('v1')
    expect(buttonOf('v1')).toBeNull()
  })

  it('with no key for their commands the tooltips are the titles alone', () => {
    renderWith(fakeKeybindingsClient(keybindingsSnapshot(1, NO_DEFAULTS)).client)
    expect(closeOf('v1').title).toBe(t('tab.close', { name: 'View 1' }))
    expect(screen.getByTestId('tab-add').title).toBe(t('tab.create'))
  })

  it('a bound key follows the title in the tooltip format "Title (Ctrl+T)"', () => {
    renderWith(
      fakeKeybindingsClient(
        keybindingsSnapshot(1, [
          { key: 'ctrl+w', area: 'tabbar', command: 'tab.close' },
          { key: 'ctrl+t', command: 'tab.create' },
        ]),
      ).client,
    )
    expect(closeOf('v1').title).toBe(`${t('tab.close', { name: 'View 1' })} (Ctrl+W)`)
    expect(screen.getByTestId('tab-add').title).toBe(`${t('tab.create')} (Ctrl+T)`)
  })

  it('the tab bar\'s own row is shown before a global one', () => {
    renderWith(
      fakeKeybindingsClient(
        keybindingsSnapshot(1, [
          { key: 'ctrl+n', area: 'tabbar', command: 'tab.create' },
          { key: 'ctrl+t', command: 'tab.create' },
        ]),
      ).client,
    )
    expect(screen.getByTestId('tab-add').title).toBe(`${t('tab.create')} (Ctrl+N)`)
  })

  it('a key a tabbar row takes for another command is not shown', () => {
    renderWith(
      fakeKeybindingsClient(
        keybindingsSnapshot(1, [
          ...NO_DEFAULTS,
          { key: 'ctrl+shift+s', command: 'tab.create' },
          { key: 'ctrl+shift+s', area: 'tabbar', command: 'tab.close' },
        ]),
      ).client,
    )
    expect(screen.getByTestId('tab-add').title).toBe(t('tab.create'))
    expect(closeOf('v1').title).toBe(`${t('tab.close', { name: 'View 1' })} (Ctrl+Shift+S)`)
  })

  it('follows a keybindings change without a remount: a rebind shows the new key, an unbind shows none', () => {
    const keys = fakeKeybindingsClient(keybindingsSnapshot(1, [{ key: 'ctrl+t', command: 'tab.create' }]))
    renderWith(keys.client)
    expect(screen.getByTestId('tab-add').title).toBe(`${t('tab.create')} (Ctrl+T)`)
    act(() => keys.set(keybindingsSnapshot(2, [{ key: 'ctrl+shift+n', command: 'tab.create' }])))
    expect(screen.getByTestId('tab-add').title).toBe(`${t('tab.create')} (Ctrl+Shift+N)`)
    act(() => keys.set(keybindingsSnapshot(3, [...NO_DEFAULTS, { key: 'ctrl+shift+n', command: 'tab.create' }, { key: 'ctrl+shift+n', command: null }])))
    expect(screen.getByTestId('tab-add').title).toBe(t('tab.create'))
  })

  it('a close key is shown only on the tab it closes: the active tab for a row without view, the named tab for one with it', () => {
    const { rerender } = render(
      <TabBar label="main" tabs={TABS} active="v1" onSwitch={vi.fn()} onCreate={vi.fn()} onClose={vi.fn()} onRename={vi.fn()} onCollapse={vi.fn()} keybindings={fakeKeybindingsClient(keybindingsSnapshot(1, [{ key: 'ctrl+w', command: 'tab.close' }])).client} />,
    )
    expect(closeOf('v1').title).toBe(`${t('tab.close', { name: 'View 1' })} (Ctrl+W)`)
    expect(closeOf('v2').title).toBe(t('tab.close', { name: 'View 2' }))
    rerender(
      <TabBar label="main" tabs={TABS} active="v1" onSwitch={vi.fn()} onCreate={vi.fn()} onClose={vi.fn()} onRename={vi.fn()} onCollapse={vi.fn()} keybindings={fakeKeybindingsClient(keybindingsSnapshot(1, [{ key: 'ctrl+w', command: 'tab.close', args: { view: 'v2' } }])).client} />,
    )
    expect(closeOf('v1').title).toBe(t('tab.close', { name: 'View 1' }))
    expect(closeOf('v2').title).toBe(`${t('tab.close', { name: 'View 2' })} (Ctrl+W)`)
  })

  it("a row whose window is another window's is not shown", () => {
    renderWith(fakeKeybindingsClient(keybindingsSnapshot(1, [{ key: 'ctrl+t', command: 'tab.create', args: { window: 'slot-popup-1' } }])).client)
    expect(screen.getByTestId('tab-add').title).toBe(t('tab.create'))
  })
})
