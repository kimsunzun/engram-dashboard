import { installFakeDraftShell, removeFakeDraftShell } from '../../api/testing/fakeDraftShell'
// The preset editor's row card and row gestures, driven through the editor (`useDetailCard` is its wiring): which press opens,
//   swaps and closes the card, where the card sits, ↑ / ↓, Esc · × · an outside press, the row menu and the double-click.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))
const shell = vi.hoisted(() => ({
  run: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  focusLast: vi.fn(async (_agentId: string): Promise<boolean> => true),
}))
vi.mock('../../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (name: string, args: unknown) => shell.run(name, args),
  focusLast: (agentId: string) => shell.focusLast(agentId),
}))

import { BusCommandError } from '../../api/agentClient'
import type { LibraryReadOk, PresetGetOk, PresetPreviewFolderOk } from '../../api/busTypes'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest, register } from '../../commands/registry'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { READ_SETTLE_MS } from '../../slots/library/detail/useDetailRead'
import { refreshLibraryViewStates, resetLibraryViewStoreForTest } from '../../slots/library/libraryViewStore'
import type { ViewStates } from '../../../src-tauri/bindings/ViewStates'
import PresetEditor, { type PresetEditorProps } from './PresetEditor'
import { TabShownContext } from '../ui/tabShown'
import { untilDrawn } from './testing/untilDrawn'

const ROOT = 'team/p.yaml'

function preset(path: string, over: Partial<PresetGetOk> = {}): PresetGetOk {
  return {
    path,
    rev: 'r1',
    presets: [],
    instructions: [],
    skills: [],
    hooks: [],
    settings: [],
    folders: [],
    conflicts: [],
    problems: [],
    notices: [],
    agents: 0,
    ...over,
  }
}

const ROOT_VIEW = preset(ROOT, {
  presets: [{ path: 'team/inner.yaml', line: 2 }],
  instructions: [
    { path: 'team/rules.md', line: 3 },
    { path: 'team/style.md', line: 4 },
  ],
  skills: [
    { path: 'team/zeta', line: 5 },
    { path: 'team/alpha', line: 6 },
  ],
  settings: [{ path: 'team/s.yaml', line: 7 }],
  folders: [{ path: 'D:/docs', line: 8, status: 'ok' }],
})

function readOk(path: string): LibraryReadOk {
  return {
    row: { path, kind: 'Instruction', name: path.split('/').pop() ?? path, references: 0, description: '' },
    absolute: `C:/lib/${path}`,
    presets_direct: ['team/base.yaml'],
    presets_indirect: [],
    agents_direct: [],
    agents_indirect: [],
    new_agent_preset: false,
    excerpt: null,
    settings_fields: [],
    text: { size: 10, text: `Body of ${path}`, truncated: false, checked_to_cap: false, problem: null, problem_past_cut: false },
    open: null,
  }
}

const PREVIEW: PresetPreviewFolderOk = {
  path: 'D:/docs',
  refused: null,
  loads: [
    {
      harness: 'claude',
      mode: 'Terminal',
      predicted: true,
      set: {
        loads: [{ path: 'CLAUDE.md', kind: 'Instructions' }],
        omitted: [],
        carried: [],
        unsure: [],
        malformed: [],
        skill_names: [],
      },
    },
  ],
  truncated: false,
  skipped: [],
}

const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, a]) => a)
const graphShow = vi.fn(async (_args: unknown): Promise<unknown> => ({}))

/** Runs every timer and promise due within `ms` of virtual time, then lets the work they started settle at that instant. */
async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
  for (let i = 0; i < 4; i++) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
  }
}

async function mount(props: Partial<PresetEditorProps> = {}, wrap: (editor: ReactNode) => ReactNode = e => e) {
  const rendered = render(<LibraryQueryProvider>{wrap(<PresetEditor target={{ kind: 'preset', path: ROOT }} {...props} />)}</LibraryQueryProvider>)
  await untilDrawn(advance)
  return rendered
}

const row = (name: string) => screen.getByRole('listitem', { name })
const card = () => screen.queryByRole('dialog')
const cardName = () => card()?.getAttribute('aria-label') ?? null

beforeEach(() => {
  installFakeDraftShell()
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  graphShow.mockReset()
  graphShow.mockImplementation(async () => ({}))
  register({ id: 'referenceGraph.show', title: () => 'show', category: 'referenceGraph', run: args => graphShow(args) })
  Element.prototype.scrollIntoView = vi.fn()
  resetLibraryViewStoreForTest()
  shell.run.mockReset()
  shell.run.mockImplementation(async () => ({}))
  shell.focusLast.mockReset()
  shell.focusLast.mockImplementation(async () => true)
  daemon.answers.clear()
  daemon.answers.set(`preset.get ${ROOT}`, ROOT_VIEW)
  daemon.answers.set('preset.get team/inner.yaml', preset('team/inner.yaml', { instructions: [{ path: 'team/x.md', line: 2 }] }))
  daemon.answers.set('library.status', { daemon_id: 'd', mounts: [], config: 'ok', suggested_new: '', root_generation: 1n })
  daemon.answers.set('preset.previewFolder', PREVIEW)
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const path = (args as { path?: string }).path
    if (name === 'library.read' && path !== undefined) return readOk(path)
    const value = daemon.answers.has(`${name} ${path}`) ? daemon.answers.get(`${name} ${path}`) : daemon.answers.get(name)
    // Reads another piece of the editor makes (and this test does not look at) stay pending.
    if (value === undefined) return new Promise(() => {})
    return value
  })
})

afterEach(() => {
  removeFakeDraftShell()
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('DetailFlyout — a row press opens, swaps and closes the card', () => {
  it("an item row's press opens its card in the top layer with that item's detail and ×, no Graph button", async () => {
    const { container } = await mount()
    fireEvent.click(row('rules.md'))
    await advance(READ_SETTLE_MS)
    const opened = card()!
    expect(cardName()).toBe('Details of rules.md')
    expect(container.contains(opened)).toBe(false)
    expect(opened.getAttribute('data-focus-scope')).toBe('preset-editor')
    expect(within(opened).getByText('Body of team/rules.md')).toBeTruthy()
    expect(calls('library.read').map(a => (a as { path: string }).path)).toEqual(['team/rules.md'])
    expect(within(opened).getByRole('button', { name: 'Close' })).toBeTruthy()
    expect(within(opened).queryByRole('button', { name: /graph/i })).toBeNull()
  })

  it('the same row again closes it; another item row swaps it; a preset row closes it and expands', async () => {
    await mount()
    fireEvent.click(row('rules.md'))
    fireEvent.click(row('rules.md'))
    expect(card()).toBeNull()
    expect(row('rules.md').hasAttribute('data-selected')).toBe(true)
    fireEvent.click(row('rules.md'))
    fireEvent.click(row('alpha'))
    expect(cardName()).toBe('Details of alpha')
    fireEvent.click(row('inner.yaml'))
    expect(card()).toBeNull()
    expect(row('inner.yaml').getAttribute('data-expanded')).toBe('true')
  })

  it('noCard opens no card', async () => {
    await mount({ noCard: true })
    fireEvent.click(row('rules.md'))
    expect(card()).toBeNull()
    expect(row('rules.md').hasAttribute('data-selected')).toBe(true)
  })

  it("a folder row's card is the folder scan preview (preset.previewFolder)", async () => {
    await mount()
    fireEvent.click(row('D:\\docs'))
    await advance()
    expect(cardName()).toBe('Details of D:\\docs')
    expect(calls('preset.previewFolder')).toEqual([{ folder: 'D:/docs' }])
    const opened = card()!
    expect(opened.querySelector('[data-detail-header]')?.textContent).toBe('D:\\docs')
    expect(within(opened).getByRole('region', { name: 'claude · Terminal' }).textContent).toContain('predicted')
    expect(within(opened).getByText('Instructions · CLAUDE.md')).toBeTruthy()
    expect(calls('library.read')).toEqual([])
  })

  // ADR-0602: the card is as high as its pane.
  it.each(['rules.md', 'D:\\docs'])('the body of the card of %s says that its bar hides', async name => {
    await mount()
    fireEvent.click(row(name))
    await advance(READ_SETTLE_MS)
    const body = card()!.querySelector('[data-detail-body]')!
    expect(body.className.split(' ')).toEqual(expect.arrayContaining(['engram-scrollbar-hides', 'overflow-auto']))
  })

  it('removing the open row closes its card', async () => {
    await mount()
    fireEvent.click(row('rules.md'))
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await advance()
    expect(card()).toBeNull()
  })
})

describe('DetailFlyout — where the card sits', () => {
  const origRect = HTMLElement.prototype.getBoundingClientRect
  const origInner = { w: window.innerWidth, h: window.innerHeight }
  afterEach(() => {
    HTMLElement.prototype.getBoundingClientRect = origRect
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: origInner.w })
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: origInner.h })
  })

  it("at the editor's left edge, from the editor's top at its full height, whatever row was pressed", async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1000 })
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 800 })
    HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
      const r = (left: number, top: number, width: number, height: number) =>
        ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON() {} }) as DOMRect
      if (this.getAttribute('data-focus-scope') === 'preset-editor' && this.getAttribute('role') === 'region') return r(500, 40, 400, 600)
      if (this.hasAttribute('data-detail-card')) return r(0, 0, 360, 120)
      return r(0, 0, 0, 0)
    }
    await mount()
    fireEvent.click(row('s.yaml'))
    await advance()
    const style = card()!.style
    expect([style.left, style.top, style.height]).toEqual(['140px', '40px', '600px'])
  })
})

describe('DetailFlyout — the card and its tab (ADR-0539)', () => {
  const origRect = HTMLElement.prototype.getBoundingClientRect
  afterEach(() => {
    HTMLElement.prototype.getBoundingClientRect = origRect
    vi.unstubAllGlobals()
  })

  /** The editor in a tab as `WindowLayout` keeps one: mounted, its canvas `display: none` while hidden. The other tab has a button. */
  async function mountInTab() {
    const tree = (shown: boolean) => (
      <LibraryQueryProvider>
        <div data-testid="canvas" style={{ display: shown ? 'block' : 'none' }}>
          <TabShownContext value={shown}>
            <PresetEditor target={{ kind: 'preset', path: ROOT }} />
          </TabShownContext>
        </div>
        <button data-testid="other-tab" />
      </LibraryQueryProvider>
    )
    const view = render(tree(true))
    await untilDrawn(advance)
    return (shown: boolean) => view.rerender(tree(shown))
  }
  const drawnCard = () => document.querySelector<HTMLElement>('[data-detail-card]')

  it('a press in the other tab leaves the open card for the return; back in its tab, a press outside closes it', async () => {
    const showTab = await mountInTab()
    fireEvent.click(row('rules.md'))
    showTab(false)
    expect(drawnCard()!.style.display).toBe('none')
    fireEvent.mouseDown(screen.getByTestId('other-tab'))
    fireEvent.mouseDown(document.body)
    showTab(true)
    expect(card()).not.toBeNull()
    fireEvent.mouseDown(screen.getByTestId('other-tab'))
    expect(drawnCard()).toBeNull()
  })

  it("keeps its place while the tab is hidden, and takes the editor's new place in the same update that shows the tab", async () => {
    const observed: (() => void)[] = []
    vi.stubGlobal(
      'ResizeObserver',
      class {
        constructor(cb: () => void) {
          observed.push(cb)
        }
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    )
    let editorTop = 40
    HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
      if (this.closest('[data-testid="canvas"]') === null || screen.getByTestId('canvas').style.display === 'none') return new DOMRect(0, 0, 0, 0)
      return new DOMRect(500, editorTop, 400, 300)
    }
    const showTab = await mountInTab()
    fireEvent.click(row('rules.md'))
    const place = () => [drawnCard()!.style.top, drawnCard()!.style.height]
    expect(place()).toEqual(['40px', '300px'])
    showTab(false)
    // The hidden editor measures 0×0: its size observer and a window resize both report it.
    act(() => {
      for (const cb of observed) cb()
      window.dispatchEvent(new Event('resize'))
    })
    expect(place()).toEqual(['40px', '300px'])
    editorTop = 90
    showTab(true)
    expect(place()).toEqual(['90px', '300px'])
  })
})

describe('DetailFlyout — ↑ / ↓ step the card through the rows that have one', () => {
  it('from the focused row: in screen order (skills by name), past the preset row, the focus and the card following', async () => {
    await mount()
    fireEvent.click(row('style.md'))
    row('style.md').focus()
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    expect(cardName()).toBe('Details of alpha')
    expect(row('alpha').hasAttribute('data-selected')).toBe(true)
    expect(document.activeElement).toBe(row('alpha'))
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowUp' })
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowUp' })
    expect(cardName()).toBe('Details of rules.md')
    // The first row with a card: ↑ stays (the preset row above it has none).
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowUp' })
    expect(cardName()).toBe('Details of rules.md')
  })

  it('from inside the card the focus stays in the card; a modified arrow does not step', async () => {
    await mount()
    fireEvent.click(row('zeta'))
    card()!.focus()
    fireEvent.keyDown(card()!, { key: 'ArrowDown' })
    expect(cardName()).toBe('Details of s.yaml')
    expect(document.activeElement).toBe(card())
    fireEvent.keyDown(card()!, { key: 'ArrowDown', shiftKey: true })
    expect(cardName()).toBe('Details of s.yaml')
  })

  it('the arrows do nothing while no card is open', async () => {
    await mount()
    fireEvent.click(row('rules.md'))
    fireEvent.click(row('rules.md'))
    row('rules.md').focus()
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    expect(row('rules.md').hasAttribute('data-selected')).toBe(true)
    expect(card()).toBeNull()
  })
})

describe('DetailFlyout — closing', () => {
  it('Esc (presetEditor.closeCard) closes the card from the card or the row; with none open it clears the selection', async () => {
    const dispose = installKeybindings()
    try {
      await mount()
      fireEvent.click(row('rules.md'))
      card()!.focus()
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      expect(card()).toBeNull()
      fireEvent.click(row('rules.md'))
      row('rules.md').focus()
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      expect(card()).toBeNull()
      expect(row('rules.md').hasAttribute('data-selected')).toBe(true)
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      expect(row('rules.md').hasAttribute('data-selected')).toBe(false)
    } finally {
      dispose()
    }
  })

  it('× closes it', async () => {
    await mount()
    fireEvent.click(row('rules.md'))
    fireEvent.click(within(card()!).getByRole('button', { name: 'Close' }))
    expect(card()).toBeNull()
  })

  it('a press outside the card and the rows closes it; a press inside the card or on a row does not', async () => {
    await mount()
    fireEvent.click(row('rules.md'))
    fireEvent.mouseDown(card()!)
    fireEvent.mouseDown(row('alpha'))
    expect(card()).not.toBeNull()
    fireEvent.mouseDown(screen.getByRole('heading', { level: 2, name: 'p' }))
    expect(card()).toBeNull()
  })
})

describe('DetailFlyout — the row menu and the double-click', () => {
  it('right-click on an item row: "Show in reference graph" runs referenceGraph.show for that item — in noCard mode too', async () => {
    await mount({ noCard: true })
    const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 10, clientY: 20 })
    const outer = vi.fn()
    document.addEventListener('contextmenu', outer)
    act(() => {
      row('alpha').dispatchEvent(event)
    })
    document.removeEventListener('contextmenu', outer)
    expect(event.defaultPrevented).toBe(true)
    // The slot's own menu above does not open.
    expect(outer).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('menuitem', { name: 'Show in reference graph' }))
    await advance()
    expect(graphShow.mock.calls).toEqual([[{ item: 'team/alpha' }]])
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('a preset row and a folder row have no row menu', async () => {
    await mount()
    fireEvent.contextMenu(row('inner.yaml'))
    fireEvent.contextMenu(row('D:\\docs'))
    fireEvent.keyDown(row('inner.yaml'), { key: 'ContextMenu' })
    fireEvent.keyDown(row('D:\\docs'), { key: 'F10', shiftKey: true })
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('the Menu key or Shift+F10 on an item row opens its menu; with no room below, above the row, clear of it, at its left edge', async () => {
    await mount()
    const el = row('rules.md')
    el.focus()
    const bottom = window.innerHeight
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return this === el ? new DOMRect(30, bottom - 30, 200, 20) : new DOMRect(0, 0, 300, bottom)
    })
    try {
      fireEvent.keyDown(el, { key: 'F10', shiftKey: true })
      expect(screen.getByRole('menuitem', { name: 'Show in reference graph' })).toBeTruthy()
      const box = document.querySelector<HTMLElement>('[role="menu"]')!
      expect(parseFloat(box.style.top) + 100).toBeLessThanOrEqual(bottom - 30)
      expect(box.style.left).toBe('30px')
    } finally {
      rects.mockRestore()
    }
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
    fireEvent.keyDown(el, { key: 'ContextMenu' })
    expect(screen.getByRole('menuitem', { name: 'Show in reference graph' })).toBeTruthy()
  })

  it('a refused graph call shows its reason in the editor', async () => {
    graphShow.mockImplementation(async () => {
      throw new BusCommandError({ code: 'NOT_FOUND', message: 'no such item', retry: false })
    })
    await mount()
    fireEvent.contextMenu(row('rules.md'))
    fireEvent.click(screen.getByRole('menuitem', { name: 'Show in reference graph' }))
    await advance()
    expect(screen.getByText(/^rules\.md could not be shown in the reference graph: /)).toBeTruthy()
  })

  it('a double-click goes to the item in the library slot around the editor (libraryView.reveal with its number)', async () => {
    await mount({}, editor => <div data-library-slot="3">{editor}</div>)
    fireEvent.doubleClick(row('s.yaml'))
    await advance()
    expect(shell.run.mock.calls).toEqual([['libraryView.reveal', { number: 3, path: 'team/s.yaml' }]])
  })

  it('outside a library slot the double-click says why it went nowhere; a refused reveal shows its reason', async () => {
    const { unmount } = await mount()
    fireEvent.doubleClick(row('s.yaml'))
    await advance()
    expect(screen.getByText('s.yaml could not be shown in the library: this editor is not in a library slot')).toBeTruthy()
    expect(shell.run).not.toHaveBeenCalled()
    unmount()
    shell.run.mockImplementation(async () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'too many open folders', retry: false })
    })
    await mount({}, editor => <div data-library-slot="1">{editor}</div>)
    fireEvent.doubleClick(row('s.yaml'))
    await advance()
    expect(screen.getByText(/^s\.yaml could not be shown in the library: /)).toBeTruthy()
  })

  it("the card's agent link follows the agent-link rule: no open preset slot → the agent tree row (agentTree.select)", async () => {
    const answer = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation(async (name, args) =>
      name === 'library.read' ? { ...readOk('team/rules.md'), agents_direct: [{ id: 'a-7', name: 'reviewer' }] } : answer(name, args),
    )
    shell.focusLast.mockImplementation(async () => false)
    const select = vi.fn(async (_args: unknown) => ({ selected: true }))
    register({ id: 'agentTree.select', title: () => 'select', category: 'agent', run: args => select(args) })
    await mount({}, editor => <div data-library-slot="2">{editor}</div>)
    fireEvent.click(row('rules.md'))
    await advance(READ_SETTLE_MS)
    const states: ViewStates = {
      revision: 1,
      libraries: [],
      library_collapse: { 'detail.agents': true },
      agent_presets: { working_folder: false, presets: false },
      selection: { revision: 1, libraries: [] },
    }
    await act(async () => {
      await refreshLibraryViewStates({ listen: async () => () => {}, invoke: async <T,>() => states as T })
    })
    fireEvent.click(within(card()!).getByRole('button', { name: 'reviewer' }))
    await advance()
    expect(shell.focusLast.mock.calls).toEqual([['a-7']])
    expect(select.mock.calls).toEqual([[{ agent: 'a-7' }]])
    expect(within(card()!).queryByText(/no open preset slot/i)).toBeNull()
  })

  it("the card's toggle writes the shared collapse; its preset link goes to that preset in the library slot around the editor", async () => {
    await mount({}, editor => <div data-library-slot="2">{editor}</div>)
    fireEvent.click(row('rules.md'))
    await advance(READ_SETTLE_MS)
    fireEvent.click(within(card()!).getByRole('button', { name: /^Presets 1/ }))
    expect(shell.run.mock.calls).toEqual([['libraryView.setCollapse', { id: 'detail.presets', open: true }]])
    const states: ViewStates = {
      revision: 1,
      libraries: [],
      library_collapse: { 'detail.presets': true },
      agent_presets: { working_folder: false, presets: false },
      selection: { revision: 1, libraries: [] },
    }
    const logged = vi.spyOn(console, 'error')
    await act(async () => {
      await refreshLibraryViewStates({ listen: async () => () => {}, invoke: async <T,>() => states as T })
    })
    // The refresh applied the whole read — a failed one would log and keep its error.
    expect(logged).not.toHaveBeenCalled()
    logged.mockRestore()
    fireEvent.click(within(card()!).getByRole('button', { name: 'team/base.yaml' }))
    await advance()
    expect(shell.run.mock.calls[1]).toEqual(['libraryView.reveal', { number: 2, path: 'team/base.yaml' }])
  })
})

describe('DetailFlyout — review round 1: the focus after a close, empty space, right-clicks in the card', () => {
  it('× and Esc in the card put the focus back on its row — Ctrl+Z right after acts on the editor', async () => {
    const dispose = installKeybindings()
    try {
      await mount()
      fireEvent.click(screen.getByRole('button', { name: 'Remove style.md' }))
      fireEvent.click(row('rules.md'))
      const close = within(card()!).getByRole('button', { name: 'Close' })
      close.focus()
      fireEvent.click(close)
      expect(card()).toBeNull()
      expect(document.activeElement).toBe(row('rules.md'))
      fireEvent.keyDown(document.activeElement!, { key: 'z', ctrlKey: true })
      await advance()
      expect(row('style.md')).toBeTruthy()

      fireEvent.click(screen.getByRole('button', { name: 'Remove style.md' }))
      fireEvent.click(row('alpha'))
      card()!.focus()
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      expect(card()).toBeNull()
      expect(document.activeElement).toBe(row('alpha'))
      fireEvent.keyDown(document.activeElement!, { key: 'z', ctrlKey: true })
      await advance()
      expect(row('style.md')).toBeTruthy()
    } finally {
      dispose()
    }
  })

  it('a menu row press that left the focus on <body> puts it back on the row the menu came from', async () => {
    const dispose = installKeybindings()
    try {
      await mount()
      fireEvent.click(screen.getByRole('button', { name: 'Remove style.md' }))
      row('alpha').focus()
      fireEvent.contextMenu(row('alpha'))
      // A press on a menu row (not focusable) moves the browser's focus to <body>; jsdom does not, so the test does.
      ;(document.activeElement as HTMLElement).blur()
      expect(document.activeElement).toBe(document.body)
      fireEvent.click(screen.getByRole('menuitem', { name: 'Show in reference graph' }))
      expect(document.activeElement).toBe(row('alpha'))
      fireEvent.keyDown(document.activeElement!, { key: 'z', ctrlKey: true })
      await advance()
      expect(row('style.md')).toBeTruthy()
    } finally {
      dispose()
    }
  })

  it('a press on empty space in the editor clears the selected row; a row, a control or a press outside the editor keeps it', async () => {
    await mount()
    fireEvent.click(row('rules.md'))
    fireEvent.click(row('rules.md'))
    fireEvent.mouseDown(document.body)
    fireEvent.mouseDown(screen.getAllByRole('button', { name: 'Add to Skills' })[0])
    fireEvent.mouseDown(row('alpha'))
    expect(row('rules.md').hasAttribute('data-selected')).toBe(true)
    fireEvent.mouseDown(within(screen.getByRole('region', { name: 'Skills' })).getByRole('heading', { level: 3 }))
    expect(row('rules.md').hasAttribute('data-selected')).toBe(false)
  })

  it("a right-click in the card or the row menu does not reach the slot's own menu", async () => {
    const slotMenu = vi.fn()
    await mount({}, editor => <div onContextMenu={slotMenu}>{editor}</div>)
    fireEvent.click(row('rules.md'))
    expect(fireEvent.contextMenu(card()!)).toBe(false)
    fireEvent.contextMenu(row('alpha'))
    expect(fireEvent.contextMenu(screen.getByRole('menu'))).toBe(false)
    expect(slotMenu).not.toHaveBeenCalled()
  })
})
