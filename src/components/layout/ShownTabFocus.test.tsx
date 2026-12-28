// Where the keyboard focus is after a tab or a slot went: the window as it is, over a shell that changes its layout and announces it.
// jsdom keeps the focus on an element that gets `display: none` (a browser drops it at the next frame); the component must not rely on either.
// Not provable here: jsdom moves no focus on a press. `mousePress` plays the browser's part — a prevented mousedown moves nothing, any other puts the
//   focus on what is focusable there, else on the body — as measured in Edge 159 (the same Chromium as WebView2), also for the order of the events.

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LayoutNode } from '../../api/layoutTypes'
import { rectsFor } from './testing/rects'

type Tab = { id: string; layout: LayoutNode; focused: string }
const shell = vi.hoisted(() => ({
  tabs: [] as unknown[],
  active: '',
  version: 1,
  listeners: new Map<string, Set<(e: { payload: unknown }) => void>>(),
  calls: [] as string[],
  /** The content generation of each slot written to (`ViewSnapshot::slot_generations`). */
  generations: new Map<string, number>(),
  /** How an assignment goes: waits for it before the layout changes; a rejection = the shell refuses it. Absent = at once. */
  assignment: undefined as Promise<void> | undefined,
}))
const tabs = () => shell.tabs as Tab[]
/** The keys each terminal's program got. */
const typed = vi.hoisted(() => new Map<string, string[]>())

vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void) => {
    const set = shell.listeners.get(event) ?? new Set()
    shell.listeners.set(event, set.add(handler))
    return () => set.delete(handler)
  },
}))
const emit = (event: string, payload: unknown) => shell.listeners.get(event)?.forEach(handler => handler({ payload }))
const tabsPayload = () => ({
  label: 'main',
  window_id: 'main',
  number: 1,
  title: '',
  tabs: tabs().map(({ id }) => ({ id, name: id, named: true })),
  active: shell.active,
  version: ++shell.version,
})
const viewPayload = ({ id, layout, focused }: Tab) => {
  const { slotRects, splitRects } = rectsFor(layout)
  return {
    view_id: id,
    layout,
    focused_slot_id: focused,
    foreign_slots: [],
    slot_spatial: [],
    slot_rects: slotRects,
    split_rects: splitRects,
    ratio_min: 0.1,
    ratio_max: 0.9,
    slot_generations: slots(layout).map(slot_id => ({ slot_id, generation: shell.generations.get(slot_id) ?? 0 })),
    version: ++shell.version,
  }
}
const without = (node: LayoutNode, slotId: string): LayoutNode => {
  if (node.type === 'slot') return node
  if (node.a.type === 'slot' && node.a.id === slotId) return node.b
  if (node.b.type === 'slot' && node.b.id === slotId) return node.a
  return { ...node, a: without(node.a, slotId), b: without(node.b, slotId) }
}
const showing = (node: LayoutNode, slotId: string, agentId: string): LayoutNode => {
  if (node.type === 'slot') return node.id === slotId ? { ...node, content: { type: 'agent', agent_id: agentId } } : node
  return { ...node, a: showing(node.a, slotId, agentId), b: showing(node.b, slotId, agentId) }
}
const firstSlot = (node: LayoutNode): string => (node.type === 'slot' ? node.id : firstSlot(node.a))
const slots = (node: LayoutNode): string[] => (node.type === 'slot' ? [node.id] : [...slots(node.a), ...slots(node.b)])

vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {
    onmessage: unknown = null
  },
  invoke: async (cmd: string, args?: Record<string, unknown>) => {
    shell.calls.push(cmd)
    const tab = tabs().find(({ id }) => id === (args?.viewId ?? args?.view))
    switch (cmd) {
      case 'window_role':
        return { role: 'model', generation: null }
      case 'list_windows':
        return ['main']
      case 'list_tabs':
        return tabsPayload()
      case 'get_view':
        if (tab === undefined) throw `view not found: ${String(args?.viewId)}`
        return viewPayload(tab)
      case 'switch_tab':
        shell.active = tab!.id
        emit('window:tabs-updated', tabsPayload())
        return undefined
      case 'create_tab':
        shell.tabs.push({ id: 'new', layout: { type: 'slot', id: 'new-s', content: { type: 'empty' } }, focused: 'new-s' })
        shell.active = 'new'
        emit('window:tabs-updated', tabsPayload())
        return 'new'
      case 'close_tab': {
        const at = tabs().indexOf(tab!)
        shell.tabs.splice(at, 1)
        if (shell.active === tab!.id) shell.active = (tabs()[at] ?? tabs()[at - 1]).id
        emit('window:tabs-updated', tabsPayload())
        return undefined
      }
      case 'close_slot':
        if (!slots(tab!.layout).includes(args!.slotId as string)) throw `slot not found: ${String(args!.slotId)}`
        tab!.layout = without(tab!.layout, args!.slotId as string)
        if (!slots(tab!.layout).includes(tab!.focused)) tab!.focused = firstSlot(tab!.layout)
        emit('layout:updated', viewPayload(tab!))
        return undefined
      case 'assign_agent':
        await shell.assignment
        tab!.layout = showing(tab!.layout, args!.slotId as string, args!.agentId as string)
        shell.generations.set(args!.slotId as string, ++shell.version)
        emit('layout:updated', viewPayload(tab!))
        return undefined
      case 'focus_slot':
        tab!.focused = args!.slotId as string
        emit('layout:updated', viewPayload(tab!))
        return undefined
      default:
        return undefined
    }
  },
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/api/app', () => ({ getIdentifier: async () => 'com.engram.test' }))
vi.mock('../../theme/firstPaint', () => ({ reportFirstPaint: vi.fn() }))
vi.mock('../../api/clientFactory', () => ({
  // A start is on its way until the roster has the agent.
  agentClient: new Proxy({}, { get: (_, name) => (name === 'spawnProfile' ? () => new Promise(() => {}) : () => () => {}) }),
  getDaemonControl: () => ({}),
}))
// xterm's own parts that matter here: its input, drawn after the mount, and the keymap's entry for the keys aimed at it. Over them the cover of a gone agent.
vi.mock('../slot/TerminalSlot', async () => {
  const { useEffect, useRef } = await import('react')
  const { handleKeydown } = await import('../../commands/keybindings')
  const { useAgentStore } = await import('../../store/agentStore')
  const { SlotAbsenceCover } = await import('../slot/RuntimePanels')
  return {
    default: function Terminal({ viewId, agentId }: { viewId: string; agentId: string }) {
      const gone = useAgentStore(s => s.agents.every(({ id }) => id !== agentId))
      const box = useRef<HTMLDivElement>(null)
      useEffect(() => {
        const xterm = document.createElement('div')
        xterm.className = 'xterm'
        const input = document.createElement('textarea')
        input.id = `term-${viewId}`
        input.addEventListener('keydown', e => {
          if (!handleKeydown(e)) typed.set(viewId, [...(typed.get(viewId) ?? []), `${e.ctrlKey ? 'ctrl+' : ''}${e.key}`])
        })
        xterm.append(input)
        box.current!.append(xterm)
        return () => xterm.remove()
      }, [viewId])
      return (
        <div>
          <div ref={box} />
          {gone && <SlotAbsenceCover agentId={agentId} connected phase={null} />}
        </div>
      )
    },
  }
})
vi.mock('../slot/RichSlot', () => ({
  default: ({ viewId }: { viewId: string }) => (
    <div data-rich-live="1" id={`chat-${viewId}`} tabIndex={-1}>
      <p id={`chat-text-${viewId}`}>text</p>
      <textarea id={`chat-input-${viewId}`} />
    </div>
  ),
}))

import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import { view } from '../../api/testing/fakeRestoreIpc'
import type { AgentInfo, AgentProfile } from '../../api/types'
import '../../commands/contributions'
import { installKeybindings } from '../../commands/keybindings'
import { run } from '../../commands/registry'
import { mainPointer } from '../../device/testing/finger'
import { t } from '../../i18n'
import { __resetKeyFailuresForTest, keyFailures } from '../../keymap/keyFailures'
import { registerOpenPopup } from '../../keymap/openPopups'
import { askedLeave, register as registerPanel } from '../../slots/settings/leaveCheck'
import { useAgentStore } from '../../store/agentStore'
import { useMonitoringPickerStore } from '../../store/monitoringPickerStore'
import { useSlotFocusRequest } from '../../store/slotFocusRequestStore'
import { subscribeViewEvents, useViewStore } from '../../store/viewStore'
import { giveUpClose } from '../preset/draftClose'
import DraftQuestionHost from '../preset/DraftQuestionHost'
import { entryArgs } from '../preset/presetDraft'
import { PresetDraftBinding } from '../preset/presetDraftBinding'
import { Modal, MODAL_GUARD_MS } from '../ui/Modal'
import { resetModalCloseForTest } from '../ui/modalStack'
import { useDialogReturn } from '../ui/useDialogReturn'
import NoticeBand from './NoticeBand'
import NoticeOverlay from './NoticeOverlay'
import RestoreModal from './RestoreModal'
import WindowLayout from './WindowLayout'

const agent = (id: string): LayoutNode => ({ type: 'slot', id, content: { type: 'agent', agent_id: `agent-${id}` } })
const empty = (id: string): LayoutNode => ({ type: 'slot', id, content: { type: 'empty' } })
const beside = (a: LayoutNode, b: LayoutNode): LayoutNode => ({ type: 'split', id: `${firstSlot(a)}|${firstSlot(b)}`, dir: 'left_right', ratio: 0.5, a, b })
const tab = (id: string, layout: LayoutNode, focused = firstSlot(layout)): Tab => ({ id, layout, focused })
/** The agent of slot `id` — a chat when the slot's name starts with "c", else a terminal. */
const info = (id: string) =>
  ({
    id: `agent-${id}`,
    name: id,
    cwd: '/tmp',
    status: { type: 'Running' },
    cols: 80,
    rows: 24,
    epoch: 1,
    capabilities: { output: { terminal_bytes: !id.startsWith('c'), structured: id.startsWith('c') } },
  }) as unknown as AgentInfo

let off: (() => void)[] = []
beforeEach(() => {
  shell.listeners.clear()
  shell.version = 1
  shell.calls = []
  shell.assignment = undefined
  shell.generations.clear()
  typed.clear()
  __resetKeyFailuresForTest()
  useViewStore.setState({ layouts: {}, windows: {}, renderModeOverride: {} })
  useAgentStore.setState({ agents: ['t1', 't2', 't3', 'c1', 'c2'].map(info), agentsLoaded: true, profiles: [], profilesLoaded: true })
  off = [installKeybindings(fakeKeybindingsClient().client), subscribeViewEvents().dispose]
})
afterEach(() => {
  askedLeave()?.settle(false)
  cleanup()
  useMonitoringPickerStore.setState({ target: null, opener: null })
  useSlotFocusRequest.setState({ request: null })
  for (const end of off) end()
  document.body.innerHTML = ''
  vi.unstubAllGlobals()
})

const at = (id: string) => document.getElementById(id)!
const focused = () => document.activeElement?.id || document.activeElement?.tagName
const canvas = (id: string) => screen.getAllByTestId('tab-canvas').find(el => el.getAttribute('data-view-id') === id)
const isShown = (id: string) => waitFor(() => expect(canvas(id)?.style.display).toBe('block'))
/** Everything a command started has run. */
const settled = () => act(() => new Promise(resolve => setTimeout(resolve, 0)))

/** The window with `given` tabs, the first one shown, and the focus on `on`. */
async function open(given: Tab[], on?: string, dialogs?: React.ReactNode, notices?: React.ReactNode): Promise<void> {
  shell.tabs = given
  shell.active = given[0].id
  render(
    <>
      <WindowLayout label="main" notices={notices} />
      {dialogs}
    </>,
  )
  await waitFor(() => expect(Object.keys(useViewStore.getState().layouts)).toHaveLength(given.length))
  await settled()
  if (on !== undefined) act(() => at(on).focus())
}

/** A press on `el` as a browser sends it, let go on `upOn` (absent = the same place); `select` = the text it selects on the way. */
async function mousePress(el: Element, { button = 0, upOn = el, select }: { button?: number; upOn?: Element; select?: Node } = {}): Promise<void> {
  fireEvent.pointerDown(el, { button, pointerId: 1 })
  if (fireEvent.mouseDown(el, { button })) {
    getSelection()!.removeAllRanges()
    const takes = el.closest<HTMLElement>('button, input, textarea, [tabindex]')
    act(() => (takes === null ? (document.activeElement as HTMLElement).blur() : takes.focus()))
  }
  if (select !== undefined) getSelection()!.selectAllChildren(select)
  fireEvent.pointerUp(upOn, { button, pointerId: 1 })
  fireEvent.mouseUp(upOn, { button })
  if (button === 0 && upOn === el) fireEvent.click(el)
  if (button === 2) fireEvent.contextMenu(upOn, { button })
  await settled()
}

/** Presses `key` where the focus is, as a keyboard does. */
async function press(key: string, repeat = false): Promise<void> {
  const parts = key.split('+')
  const base = parts.pop()!
  const shiftKey = parts.includes('shift')
  const code = base === 'tab' ? 'Tab' : /\d/.test(base) ? `Digit${base}` : `Key${base.toUpperCase()}`
  const produced = base === 'tab' ? 'Tab' : shiftKey ? base.toUpperCase() : base
  fireEvent.keyDown(document.activeElement!, { key: produced, code, ctrlKey: parts.includes('ctrl'), shiftKey, repeat })
  await settled()
}

describe('a slot leaves the shown tab', () => {
  it("Ctrl+Shift+W in a terminal beside another: the other terminal has the focus, and the next Ctrl+W is the shell's, not the tab's", async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    await press('ctrl+shift+w')
    expect(document.getElementById('term-t1')).toBeNull()
    expect(focused()).toBe('term-t2')
    await press('ctrl+w')
    expect(typed.get('t2')).toEqual(['ctrl+w'])
    expect(tabs().map(({ id }) => id)).toEqual(['v1'])
    expect(shell.calls).not.toContain('close_tab')
  })

  it('beside a chat the chat has it: its root, not its input', async () => {
    await open([tab('v1', beside(agent('t1'), agent('c1')))], 'term-t1')
    await press('ctrl+shift+w')
    expect(focused()).toBe('chat-c1')
  })

  it("an agent's slot.close moves the focus the same way, and leaves it in a slot that stays", async () => {
    await open([tab('v1', beside(agent('t1'), beside(agent('t2'), agent('t3'))))], 'term-t1')
    await act(async () => void (await run('slot.close', { viewId: 'v1', slotId: 't3' })))
    expect(focused()).toBe('term-t1')
    await act(async () => void (await run('slot.close', { viewId: 'v1', slotId: 't1' })))
    await settled()
    expect(focused()).toBe('term-t2')
  })

  it('only an empty slot is left: nothing takes the focus', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    await press('ctrl+shift+w')
    expect(focused()).toBe('BODY')
  })
})

describe('another tab is shown', () => {
  const three = () => [tab('v1', agent('t1')), tab('v2', beside(agent('c1'), agent('t2')), 't2'), tab('v3', agent('t3'))]

  it.each([
    ['ctrl+tab', 'v2', 'term-t2'],
    ['ctrl+shift+tab', 'v3', 'term-t3'],
    ['ctrl+2', 'v2', 'term-t2'],
    ['ctrl+9', 'v3', 'term-t3'],
  ])('%s: the terminal of its focused slot has the focus, and Ctrl+W then is the shell\'s', async (key, view, target) => {
    await open(three(), 'term-t1')
    await press(key)
    await isShown(view)
    expect(focused()).toBe(target)
    await press('ctrl+w')
    expect(tabs()).toHaveLength(3)
  })

  it('back in a tab, what had the focus last there has it, not its focused slot', async () => {
    await open(three(), 'term-t1')
    await press('ctrl+2')
    act(() => at('chat-input-c1').focus())
    await press('ctrl+1')
    expect(focused()).toBe('term-t1')
    await press('ctrl+2')
    expect(focused()).toBe('chat-input-c1')
  })

  it('what had it last is gone: the focused slot has it', async () => {
    await open(three(), 'term-t1')
    await press('ctrl+2')
    act(() => at('chat-input-c1').focus())
    await press('ctrl+1')
    await act(async () => void (await run('slot.close', { viewId: 'v2', slotId: 'c1' })))
    expect(focused()).toBe('term-t1')
    await press('ctrl+2')
    expect(focused()).toBe('term-t2')
  })

  it('by a click on it, and a click on the tab shown already gives the focus back', async () => {
    await open(three(), 'term-t1')
    const click = (index: number) => mousePress(screen.getAllByTestId('tab')[index])
    await click(2)
    await isShown('v3')
    expect(focused()).toBe('term-t3')
    await click(2)
    expect(focused()).toBe('term-t3')
  })

  it("by an agent's command", async () => {
    await open(three(), 'term-t1')
    await act(async () => void (await run('tab.switch', { view: 'v3' })))
    await settled()
    expect(focused()).toBe('term-t3')
  })

  it.each([
    ['Ctrl+Shift+W in its only slot', 'term-t1', 'ctrl+shift+w'],
    ['Ctrl+W in a chat', 'chat-input-c1', 'ctrl+w'],
  ])('the shown tab is closed (%s): the terminal of the next one has the focus', async (_how, on, key) => {
    await open([tab('v1', agent(on === 'term-t1' ? 't1' : 'c1')), tab('v2', agent('t2')), tab('v3', agent('t3'))], on)
    await press(key)
    await isShown('v2')
    expect(focused()).toBe('term-t2')
    await press('ctrl+w')
    expect(tabs().map(({ id }) => id)).toEqual(['v2', 'v3'])
  })

  it('a held Ctrl+W closes one tab: its repeats neither close the next nor reach its terminal', async () => {
    await open([tab('v1', agent('c1')), tab('v2', agent('t2')), tab('v3', agent('t3'))], 'chat-input-c1')
    await press('ctrl+w')
    await press('ctrl+w', true)
    await press('ctrl+w', true)
    expect(tabs().map(({ id }) => id)).toEqual(['v2', 'v3'])
    expect(typed.get('t2')).toBeUndefined()
    await press('ctrl+w')
    expect(typed.get('t2')).toEqual(['ctrl+w'])
  })

  it('Ctrl+Shift+T opens an empty tab: closed again, the terminal before it has the focus', async () => {
    await open([tab('v1', agent('t1'))], 'term-t1')
    await press('ctrl+shift+t')
    await isShown('new')
    expect(canvas('new')!.contains(document.activeElement)).toBe(false)
    // The browser's part: what is hidden loses the focus.
    act(() => at('term-t1').blur())
    expect(focused()).toBe('BODY')
    await press('ctrl+w')
    await isShown('v1')
    expect(focused()).toBe('term-t1')
  })

  it('its terminal is drawn later: the focus arrives then', async () => {
    await open(three(), 'term-t1')
    act(() => useAgentStore.setState({ agents: ['t1', 't2', 'c1'].map(info), agentsLoaded: false }))
    await waitFor(() => expect(document.getElementById('term-t3')).toBeNull())
    await press('ctrl+9')
    await isShown('v3')
    expect(canvas('v3')!.contains(document.activeElement)).toBe(false)
    act(() => (document.activeElement as HTMLElement).blur())
    act(() => useAgentStore.setState({ agents: ['t1', 't2', 't3', 'c1'].map(info), agentsLoaded: true }))
    await settled()
    expect(focused()).toBe('term-t3')
  })

  it('its terminal is drawn later, but the person went elsewhere: the focus stays there', async () => {
    await open(three(), 'term-t1')
    act(() => useAgentStore.setState({ agents: ['t1', 't2', 'c1'].map(info), agentsLoaded: false }))
    await waitFor(() => expect(document.getElementById('term-t3')).toBeNull())
    await press('ctrl+9')
    act(() => screen.getByTestId('tab-add').focus())
    await settled()
    act(() => screen.getByTestId('tab-add').blur())
    act(() => useAgentStore.setState({ agents: ['t1', 't2', 't3', 'c1'].map(info), agentsLoaded: true }))
    await settled()
    expect(focused()).toBe('BODY')
  })
})

describe('the first tab a window shows', () => {
  it("the terminal of its focused slot has the focus, and Ctrl+W is the shell's", async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')), 't2'), tab('v2', agent('t3'))])
    expect(focused()).toBe('term-t2')
    await press('ctrl+w')
    expect(typed.get('t2')).toEqual(['ctrl+w'])
    expect(tabs()).toHaveLength(2)
  })

  it('the agents are known later: the focus arrives with the terminal', async () => {
    useAgentStore.setState({ agents: [], agentsLoaded: false })
    await open([tab('v1', agent('t1'))])
    expect(focused()).toBe('BODY')
    act(() => useAgentStore.setState({ agents: ['t1'].map(info), agentsLoaded: true }))
    await settled()
    expect(focused()).toBe('term-t1')
  })

  it('the restore question is there first: it keeps the focus, and the terminal has it after the answer', async () => {
    let answered: () => void = () => {}
    function Question() {
      const [on, setOn] = useState(true)
      answered = () => setOn(false)
      return on ? <RestoreModal status={view('awaiting')} onAnswer={async () => {}} /> : null
    }
    await open([tab('v1', agent('t1'))], undefined, <Question />)
    expect(document.activeElement).toBe(screen.getByRole('alertdialog'))
    act(() => answered())
    await settled()
    expect(focused()).toBe('term-t1')
  })

  it('a finger opens no keyboard, and what has the focus already keeps it', async () => {
    mainPointer('finger')
    await open([tab('v1', agent('t1'))])
    expect(focused()).toBe('BODY')
    cleanup()
    vi.unstubAllGlobals()
    const field = document.createElement('input')
    document.body.append(field)
    field.focus()
    await open([tab('v1', agent('t1'))])
    expect(document.activeElement).toBe(field)
  })
})

describe('what is left alone', () => {
  it('an element outside the tabs that has the focus keeps it', async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2'))), tab('v2', agent('t3'))], 'term-t1')
    act(() => screen.getByTestId('tab-add').focus())
    await act(async () => void (await run('slot.close', { viewId: 'v1', slotId: 't1' })))
    await act(async () => void (await run('tab.switch', { view: 'v2' })))
    await settled()
    expect(document.activeElement).toBe(screen.getByTestId('tab-add'))
  })

  it('a finger: no terminal and no text field takes the focus, a chat root does', async () => {
    mainPointer('finger')
    await open([tab('v1', agent('t1')), tab('v2', agent('t2')), tab('v3', agent('c1'))], 'term-t1')
    await act(async () => void (await run('tab.switch', { view: 'v2' })))
    await settled()
    expect(canvas('v2')!.contains(document.activeElement)).toBe(false)
    await act(async () => void (await run('tab.switch', { view: 'v3' })))
    await settled()
    expect(focused()).toBe('chat-c1')
    act(() => at('chat-input-c1').focus())
    await act(async () => void (await run('tab.switch', { view: 'v2' })))
    // The browser's part: what is hidden loses the focus.
    act(() => at('chat-input-c1').blur())
    await act(async () => void (await run('tab.switch', { view: 'v3' })))
    await settled()
    expect(focused()).toBe('chat-c1')
  })
})

describe('dialogs and popups come first', () => {
  let openDialog: (on: boolean) => void = () => {}
  function Host() {
    const [on, setOn] = useState(false)
    openDialog = setOn
    useDialogReturn(on)
    return on ? (
      <Modal testId="dialog" onEscape={() => setOn(false)} onBack={() => setOn(false)} labelledBy="dialog-title">
        <h1 id="dialog-title">Dialog</h1>
        <button id="in-dialog" data-autofocus="">
          OK
        </button>
      </Modal>
    ) : null
  }

  it('a tab switched under a dialog: the dialog keeps the focus; when it is gone the shown tab has it', async () => {
    await open([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1', <Host />)
    act(() => openDialog(true))
    act(() => at('in-dialog').focus())
    await act(async () => void (await run('tab.switch', { view: 'v2' })))
    await settled()
    expect(focused()).toBe('in-dialog')
    act(() => openDialog(false))
    await settled()
    expect(focused()).toBe('term-t2')
  })

  it("the dialog's own return wins: the button that opened it has the focus again", async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1', <Host />)
    act(() => screen.getByTestId('tab-add').focus())
    act(() => openDialog(true))
    act(() => at('in-dialog').focus())
    await act(async () => void (await run('slot.close', { viewId: 'v1', slotId: 't1' })))
    act(() => openDialog(false))
    await settled()
    expect(document.activeElement).toBe(screen.getByTestId('tab-add'))
  })

  it('a close that asked a question first: the terminal that is left has the focus after the answer', async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    const unregister = registerPanel('t1', { commit: () => {}, hasPendingEdits: () => true, inFlight: () => [] })
    try {
      await press('ctrl+shift+w')
      expect(askedLeave()).not.toBeNull()
      expect(document.getElementById('term-t1')).not.toBeNull()
      act(() => askedLeave()!.settle(true))
      await settled()
      expect(document.getElementById('term-t1')).toBeNull()
      expect(focused()).toBe('term-t2')
    } finally {
      unregister()
    }
  })

  it('a popup that stays open keeps the focus; when it goes without a return the shown tab has it', async () => {
    await open([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1')
    const popup = document.createElement('div')
    popup.tabIndex = -1
    popup.id = 'popup'
    popup.setAttribute('data-engram-overlay', '1')
    document.body.append(popup)
    act(() => popup.focus())
    const unregister = registerOpenPopup(popup, () => {})
    await act(async () => void (await run('tab.switch', { view: 'v2' })))
    await settled()
    expect(focused()).toBe('popup')
    unregister()
    popup.remove()
    await settled()
    expect(focused()).toBe('term-t2')
  })
})

describe('what had the focus in the title row goes', () => {
  it('a rename ends: the terminal has the focus again', async () => {
    await open([tab('v1', agent('t1'))], 'term-t1')
    fireEvent.doubleClick(screen.getByTestId('tab'))
    const field = screen.getByTestId('tab-rename-input')
    expect(document.activeElement).toBe(field)
    fireEvent.keyDown(field, { key: 'Escape', code: 'Escape' })
    await settled()
    expect(screen.queryByTestId('tab-rename-input')).toBeNull()
    expect(focused()).toBe('term-t1')
  })

  it('the ✕ of a tab that is not shown closes it: the shown terminal has the focus again', async () => {
    await open([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1')
    const close = screen.getAllByTestId('tab-close')[1]
    act(() => close.focus())
    fireEvent.click(close)
    await settled()
    expect(tabs().map(({ id }) => id)).toEqual(['v1'])
    expect(focused()).toBe('term-t1')
  })
})

describe('a button of the title row or a notice whose click opens a question', () => {
  let drafts: FakeDraftShell
  let binding: PresetDraftBinding | null = null
  beforeEach(() => {
    // Only the clock a dialog's hold reads.
    vi.useFakeTimers({ toFake: ['performance'] })
    resetModalCloseForTest()
    drafts = installFakeDraftShell()
  })
  afterEach(() => {
    binding?.stop()
    binding = null
    giveUpClose()
    removeFakeDraftShell()
    vi.useRealTimers()
  })

  const question = () => screen.queryByRole('alertdialog')
  const closeOf = (id: string) => screen.getAllByTestId('tab').find(el => el.getAttribute('data-view-id') === id)!.querySelector<HTMLElement>('[data-testid="tab-close"]')!

  /** The window with an unsaved preset in tab `dirty`. */
  async function openUnsaved(given: Tab[], on: string | undefined, dirty: string): Promise<void> {
    const skills = (paths: string[]) => ({ presets: [], instructions: [], skills: paths.map(path => ({ path, backend: null })), hooks: [], settings: [], folders: [] })
    drafts.put('d', 'team/p.yaml', entryArgs(skills(['team/a', 'team/b'])))
    await open(given, on, <DraftQuestionHost />)
    const editor = document.createElement('div')
    canvas(dirty)!.append(editor)
    const bound = new PresetDraftBinding('d', 'team/p.yaml', { reread: () => {}, element: () => editor })
    binding = bound
    await act(async () => bound.start())
    await waitFor(() => expect(bound.getState().open).toBe(true))
    await act(async () => bound.edit({ type: 'remove', section: 'skills', index: 0 }))
    await waitFor(() => expect(drafts.callsOf('draft_write')).toHaveLength(1))
  }

  type How = 'mouse' | 'keyboard'
  async function push(button: HTMLElement, how: How): Promise<void> {
    if (how === 'mouse') return mousePress(button)
    act(() => button.focus())
    fireEvent.click(button)
    await settled()
  }
  const ends = {
    Cancel: () => mousePress(screen.getByTestId('draft-close-cancel')),
    Esc: async () => {
      fireEvent.keyDown(document.activeElement!, { key: 'Escape', code: 'Escape' })
      await settled()
    },
    "Don't save": () => mousePress(screen.getByTestId('draft-close-alternative')),
  }

  it.each(['Cancel', 'Esc'] as const)('the ✕ of the shown tab by the mouse, given up with %s: the terminal has the focus, and Ctrl+W asks nothing', async end => {
    await openUnsaved([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1', 'v1')
    await mousePress(closeOf('v1'))
    expect(question()!.contains(document.activeElement)).toBe(true)
    await ends[end]()
    expect(question()).toBeNull()
    expect(focused()).toBe('term-t1')
    await press('ctrl+w')
    expect(typed.get('t1')).toEqual(['ctrl+w'])
    expect(question()).toBeNull()
  })

  it.each(['Cancel', 'Esc'] as const)('by the keyboard, given up with %s: the ✕ has the focus again', async end => {
    await openUnsaved([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1', 'v1')
    await push(closeOf('v1'), 'keyboard')
    expect(question()).not.toBeNull()
    await ends[end]()
    expect(question()).toBeNull()
    expect(document.activeElement).toBe(closeOf('v1'))
  })

  it.each([
    ['mouse', 'the shown tab', 'v1', 'term-t2'],
    ['keyboard', 'the shown tab', 'v1', 'term-t2'],
    ['mouse', 'another tab', 'v2', 'term-t1'],
    ['keyboard', 'another tab', 'v2', 'term-t1'],
  ] as const)('by the %s, going on: %s is closed and the terminal shown then has the focus', async (how, _which, closed, target) => {
    await openUnsaved([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1', closed)
    await push(closeOf(closed), how)
    await ends["Don't save"]()
    await waitFor(() => expect(question()).toBeNull())
    await settled()
    expect(tabs().map(({ id }) => id)).not.toContain(closed)
    expect(focused()).toBe(target)
  })

  it('in a tab without a terminal: what had the focus there has it again', async () => {
    await openUnsaved([tab('v1', agent('c1'))], 'chat-input-c1', 'v1')
    await mousePress(closeOf('v1'))
    await ends.Cancel()
    expect(focused()).toBe('chat-input-c1')
  })

  it('a second question after the first: the terminal has the focus after both', async () => {
    await openUnsaved([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1', 'v1')
    const unregister = registerPanel('t1', { commit: () => {}, hasPendingEdits: () => true, inFlight: () => [] })
    try {
      await mousePress(closeOf('v1'))
      await mousePress(screen.getByTestId('leave-prompt-leave'))
      await waitFor(() => expect(screen.getByTestId('draft-close-cancel')).toBeTruthy())
      // Its first second is held (ADR-0547); the window focus has it look at the clock halfway, as a longer gap than half a second counts as half a second.
      vi.advanceTimersByTime(MODAL_GUARD_MS / 2)
      act(() => void window.dispatchEvent(new Event('focus')))
      vi.advanceTimersByTime(MODAL_GUARD_MS / 2)
      await ends.Cancel()
      expect(question()).toBeNull()
      expect(focused()).toBe('term-t1')
    } finally {
      unregister()
    }
  })

  it.each([
    ['mouse', 'term-t1'],
    ['keyboard', 'again'],
  ] as const)("a notice's button by the %s", async (how, target) => {
    function Asking() {
      const [on, setOn] = useState(false)
      useDialogReturn(on)
      return (
        <NoticeOverlay>
          <NoticeBand severity="danger" role="alert" dismissLabel="close" onDismiss={() => {}} action={{ label: 'again', busy: false, onClick: () => setOn(true) }}>
            what went wrong
          </NoticeBand>
          {on && (
            <Modal testId="dialog" onEscape={() => setOn(false)} onBack={() => setOn(false)} labelledBy="dialog-title">
              <h1 id="dialog-title">Dialog</h1>
            </Modal>
          )}
        </NoticeOverlay>
      )
    }
    await open([tab('v1', agent('t1'))], 'term-t1', undefined, <Asking />)
    await push(screen.getByRole('button', { name: 'again' }), how)
    expect(screen.getByTestId('dialog').contains(document.activeElement)).toBe(true)
    await ends.Esc()
    expect(screen.queryByTestId('dialog')).toBeNull()
    expect(document.activeElement!.id || document.activeElement!.textContent).toBe(target)
  })

  it('with a finger as the main pointer the ✕ keeps the focus: no terminal gets it', async () => {
    mainPointer('finger')
    await openUnsaved([tab('v1', agent('t1')), tab('v2', agent('t2'))], undefined, 'v1')
    await mousePress(closeOf('v1'))
    await ends.Cancel()
    expect(question()).toBeNull()
    expect(document.activeElement).toBe(closeOf('v1'))
  })

  it('a tab drag begun on its ✕ and given up: the terminal has the focus again', async () => {
    await open([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1')
    fireEvent.mouseDown(closeOf('v1'))
    act(() => closeOf('v1').focus())
    fireEvent.dragEnd(closeOf('v1'))
    await settled()
    expect(focused()).toBe('term-t1')
  })
})

describe('a press in a slot beside its terminal', () => {
  const frame = (id: string) => document.querySelector(`[data-slot-id="${id}"]`)!
  /** The border element: what is not the terminal's own is its margin. */
  const margin = (id: string) => frame(id).querySelector('[data-slot-border]')!

  it.each([0, 1, 2])('on its margin, button %i: that terminal has the focus at once, not the body', async button => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    expect(fireEvent.mouseDown(margin('t2'), { button })).toBe(false)
    expect(focused()).toBe('term-t2')
  })

  it('the menu a right press on the margin opens gives the focus back to that terminal', async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    await mousePress(margin('t2'), { button: 2 })
    const menu = screen.getByRole('menu')
    expect(menu.contains(document.activeElement)).toBe(true)
    // A press in the menu, which is drawn in the slot, is its own.
    expect(fireEvent.mouseDown(menu)).toBe(true)
    expect(menu.contains(document.activeElement)).toBe(true)
    fireEvent.keyDown(document.activeElement!, { key: 'Escape', code: 'Escape' })
    await settled()
    expect(screen.queryByRole('menu')).toBeNull()
    expect(focused()).toBe('term-t2')
  })

  it("the terminal's own press, a button and a chat are left to themselves", async () => {
    await open([tab('v1', beside(agent('t1'), agent('c1')))], 'term-t1')
    expect(fireEvent.mouseDown(at('term-t1').closest('.xterm')!)).toBe(true)
    const button = document.createElement('button')
    margin('t1').append(button)
    await mousePress(button)
    expect(document.activeElement).toBe(button)
    expect(fireEvent.mouseDown(at('chat-text-c1'))).toBe(true)
    expect(fireEvent.mouseDown(margin('c1'))).toBe(true)
  })

  it("a press on its scroll bar, which makes no mousedown: the focus comes with the ring", async () => {
    await open([tab('v1', beside(agent('c1'), agent('t2')))], 'chat-input-c1')
    fireEvent.click(at('term-t2').closest('.xterm')!)
    expect(focused()).toBe('term-t2')
  })

  it('the reason of a failed start over it: a click gives the terminal the focus, selecting the text does not', async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    const reason = document.createElement('div')
    reason.setAttribute('data-runtime-failure-reason', '')
    reason.textContent = 'reason'
    margin('t2').append(reason)
    await mousePress(reason, { select: reason })
    expect(focused()).toBe('BODY')
    expect(getSelection()!.toString()).toBe('reason')
    await mousePress(reason)
    expect(focused()).toBe('term-t2')
  })

  it('a finger: the press keeps its default and the terminal gets no focus', async () => {
    mainPointer('finger')
    await open([tab('v1', agent('t1'))])
    expect(fireEvent.mouseDown(margin('t1'))).toBe(true)
    fireEvent.click(margin('t1'))
    expect(focused()).toBe('BODY')
  })
})

describe("[Start] on a failed start's panel, which goes once the agent runs", () => {
  const start = () => document.querySelector<HTMLElement>('[data-runtime-start]')!
  const running = (...ids: string[]) => act(() => useAgentStore.setState({ agents: ids.map(info) }))
  const failedStart = (id: string) =>
    useAgentStore.setState({ profiles: [{ id: `agent-${id}`, name: id, last_failure: 'RuntimeFailed', last_failure_reason: 'reason' }] as unknown as AgentProfile[] })

  it.each(['mouse', 'keyboard'])('over a terminal, by the %s: the terminal has the focus at once and keeps it', async how => {
    failedStart('t1')
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t2')
    running('t2')
    if (how === 'mouse') await mousePress(start())
    else {
      act(() => start().focus())
      fireEvent.click(start())
    }
    expect(start().getAttribute('aria-disabled')).toBe('true')
    expect(focused()).toBe('term-t1')
    running('t1', 't2')
    await settled()
    expect(start()).toBeNull()
    expect(focused()).toBe('term-t1')
  })

  it('pressed again while it starts, which reaches no slot: the terminal has the focus when the panel goes', async () => {
    failedStart('t1')
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    running('t2')
    await mousePress(start())
    await mousePress(start())
    expect(document.activeElement).toBe(start())
    running('t1', 't2')
    await settled()
    expect(focused()).toBe('term-t1')
  })

  it.each([
    ['t1', 'term-t1'],
    ['c1', 'chat-c1'],
  ])('in a slot that drew no agent yet (%s): what it draws then has the focus', async (id, target) => {
    failedStart(id)
    useAgentStore.setState({ agents: [info('t2')] })
    await open([tab('v1', beside(agent(id), agent('t2')))])
    await mousePress(start())
    expect(document.activeElement).toBe(start())
    running(id, 't2')
    await settled()
    expect(start()).toBeNull()
    expect(focused()).toBe(target)
  })
})

describe('a press on the divider', () => {
  const divider = () => document.querySelector('[data-split-id]')!

  it('leaves the focus in the terminal', async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    for (const button of [0, 1, 2]) await mousePress(divider(), { button })
    expect(focused()).toBe('term-t1')
  })

  it('still closes an open menu, and the terminal has the focus', async () => {
    await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
    fireEvent.contextMenu(at('term-t1').closest('.xterm')!)
    expect(screen.getByRole('menu').contains(document.activeElement)).toBe(true)
    await mousePress(divider())
    expect(screen.queryByRole('menu')).toBeNull()
    expect(focused()).toBe('term-t1')
  })
})

describe('a press on the title row or a notice', () => {
  function Notice() {
    const [on, setOn] = useState(true)
    return on ? (
      <NoticeBand severity="danger" role="alert" dismissLabel="close" onDismiss={() => setOn(false)} action={{ label: 'again', busy: false, onClick: () => {} }}>
        what went wrong
      </NoticeBand>
    ) : null
  }
  const notices = (
    <NoticeOverlay>
      <Notice />
    </NoticeOverlay>
  )
  const one = () => [tab('v1', agent('t1'))]

  it.each([
    ['right button on the empty part', 'title-grab-gap', 2],
    ['middle button on the empty part', 'title-grab-gap', 1],
    ['right button on the shown tab', 'tab', 2],
    ['a window button', 'caption-maximize', 0],
  ])('%s: the terminal has the focus again', async (_what, on, button) => {
    await open(one(), 'term-t1')
    await mousePress(screen.getByTestId(on), { button })
    expect(focused()).toBe('term-t1')
  })

  it('begun on the shown tab and let go over the canvas', async () => {
    await open(one(), 'term-t1')
    await mousePress(screen.getByTestId('tab'), { upOn: canvas('v1')! })
    expect(focused()).toBe('term-t1')
  })

  it('a button reached by the keyboard keeps the focus', async () => {
    await open(one(), 'term-t1')
    const maximize = screen.getByTestId('caption-maximize')
    act(() => maximize.focus())
    fireEvent.click(maximize)
    await settled()
    expect(document.activeElement).toBe(maximize)
  })

  it("a notice's text and its button: the terminal has the focus again", async () => {
    await open(one(), 'term-t1', undefined, notices)
    await mousePress(screen.getByText('what went wrong'))
    expect(focused()).toBe('term-t1')
    await mousePress(screen.getByRole('button', { name: 'again' }))
    expect(focused()).toBe('term-t1')
  })

  it.each(['mouse', 'keyboard'])('a notice closed by the %s', async how => {
    await open(one(), 'term-t1', undefined, notices)
    const close = screen.getByRole('button', { name: 'close' })
    if (how === 'mouse') await mousePress(close)
    else {
      act(() => close.focus())
      fireEvent.click(close)
      await settled()
    }
    expect(screen.queryByRole('alert')).toBeNull()
    expect(focused()).toBe('term-t1')
  })

  it('the text of a notice stays selected, to be copied', async () => {
    await open(one(), 'term-t1', undefined, notices)
    const text = screen.getByText('what went wrong')
    await mousePress(text, { select: text })
    expect(getSelection()!.toString()).toBe('what went wrong')
    expect(focused()).toBe('BODY')
  })

  it('under a dialog it is no wish for the focus: afterwards it is where the host of the dialog left it', async () => {
    await open(one(), 'term-t1')
    const { unmount } = render(
      <Modal testId="dialog" onBack={() => {}} labelledBy="dialog-title">
        <h1 id="dialog-title">Dialog</h1>
      </Modal>,
    )
    await mousePress(screen.getByTestId('caption-maximize'))
    unmount()
    await settled()
    expect(focused()).toBe('BODY')
  })
})

describe('what a closed tab leaves', () => {
  it('its last focused element is not kept', async () => {
    const set = vi.spyOn(Map.prototype, 'set')
    try {
      await open([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1')
      await press('ctrl+2')
      const mine = set.mock.calls.findIndex(([key, value]) => key === 'v2' && value === at('term-t2'))
      const kept = set.mock.contexts[mine] as Map<string, Element>
      await press('ctrl+1')
      expect([...kept.keys()]).toEqual(['v1', 'v2'])
      await act(async () => void (await run('tab.close', { view: 'v2' })))
      await settled()
      expect([...kept.keys()]).toEqual(['v1'])
    } finally {
      set.mockRestore()
    }
  })
})

describe('a close that happened already', () => {
  it('a second Ctrl+Shift+W before the first is drawn shows no failure and closes nothing more', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      await open([tab('v1', beside(agent('t1'), agent('t2')))], 'term-t1')
      const init = { key: 'W', code: 'KeyW', ctrlKey: true, shiftKey: true }
      fireEvent.keyDown(at('term-t1'), init)
      fireEvent.keyDown(at('term-t1'), init)
      await settled()
      expect(slots(tabs()[0].layout)).toEqual(['t2'])
      expect(keyFailures()).toEqual([])
    } finally {
      warn.mockRestore()
    }
  })
})

// ADR-0577
describe('an agent chosen in the monitoring picker', () => {
  /** Opens the picker for `slotId` and clicks `agentId` there. */
  async function pick(slotId: string, agentId: string): Promise<void> {
    // Else a second picker is held for its first second (ADR-0547).
    resetModalCloseForTest()
    act(() => useMonitoringPickerStore.getState().open('v1', slotId))
    await mousePress(document.querySelector(`[data-monitoring-candidate="${agentId}"]`)!)
    expect(screen.queryByTestId('agent-monitoring-picker')).toBeNull()
  }
  /** Keeps the next assignment on its way until `end` is called; with an error the shell refuses it. */
  function holdAssignment(): (error?: string) => Promise<void> {
    let resolve!: () => void
    let reject!: (error: string) => void
    shell.assignment = new Promise((ok, no) => ([resolve, reject] = [ok, no]))
    return async error => {
      if (error === undefined) resolve()
      else reject(error)
      await settled()
    }
  }
  const asked = () => useSlotFocusRequest.getState().request

  it.each([
    ['a terminal, its input', 'agent-t2', 'term-e1'],
    ['a chat, its root', 'agent-c1', 'chat-e1'],
  ])('%s has the focus, and the ring is on that slot', async (_kind, agentId, target) => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    await pick('e1', agentId)
    expect(focused()).toBe(target)
    expect(tabs()[0].focused).toBe('e1')
    expect(asked()).toBeNull()
  })

  it('in the place of another agent, also of the one the focus was in', async () => {
    await open([tab('v1', beside(agent('t1'), agent('c1')))], 'term-t1')
    await pick('c1', 'agent-t2')
    expect([focused(), tabs()[0].focused]).toEqual(['term-c1', 'c1'])
    await pick('c1', 'agent-c2')
    expect([focused(), tabs()[0].focused]).toEqual(['chat-c1', 'c1'])
  })

  it.each([
    ['a click into another terminal', () => mousePress(at('term-t1'))],
    ['the focus going into another terminal by itself', async () => act(() => at('term-t1').focus())],
  ])('%s before the slot shows the agent: the filled slot gets neither focus nor ring', async (_how, go) => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    const end = holdAssignment()
    await pick('e1', 'agent-t2')
    expect(asked()).not.toBeNull()
    await go()
    expect(focused()).toBe('term-t1')
    // Even when that element loses the focus again.
    act(() => at('term-t1').blur())
    await end()
    expect(document.getElementById('term-e1')).not.toBeNull()
    expect([focused(), tabs()[0].focused]).toEqual(['BODY', 't1'])
  })

  it('a press on a slot that takes no focus counts as going elsewhere, one on the title row or in the slot itself does not', async () => {
    await open([tab('v1', beside(agent('t1'), beside(empty('e1'), empty('e2'))))], 'term-t1')
    const frame = (id: string) => document.querySelector(`[data-slot-id="${id}"]`)!
    let end = holdAssignment()
    await pick('e1', 'agent-t2')
    await mousePress(frame('e2'))
    await end()
    expect([focused(), tabs()[0].focused]).toEqual(['BODY', 'e2'])
    end = holdAssignment()
    await pick('e2', 'agent-t3')
    await mousePress(frame('e2'))
    await mousePress(screen.getAllByTestId('tab')[0])
    await end()
    expect([focused(), tabs()[0].focused]).toEqual(['term-e2', 'e2'])
  })

  it('a button of the title row reached by the keyboard meanwhile keeps the focus', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    const end = holdAssignment()
    await pick('e1', 'agent-t2')
    act(() => screen.getByTestId('tab-add').focus())
    await end()
    expect(document.activeElement).toBe(screen.getByTestId('tab-add'))
    expect([tabs()[0].focused, asked()]).toEqual(['t1', null])
  })

  it('a click into the chat box of that slot meanwhile: the focus stays in it, and the ring is there', async () => {
    await open([tab('v1', beside(agent('t1'), agent('c1')))], 'term-t1')
    const end = holdAssignment()
    await pick('c1', 'agent-c2')
    act(() => at('chat-input-c1').focus())
    await end()
    expect([focused(), tabs()[0].focused]).toEqual(['chat-input-c1', 'c1'])
  })

  it('another tab shown meanwhile: the focus is that tab\'s, and back again the slot has no claim to it', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1'))), tab('v2', agent('t3'))], 'term-t1')
    const end = holdAssignment()
    await pick('e1', 'agent-t2')
    await act(async () => void (await run('tab.switch', { view: 'v2' })))
    await settled()
    await end()
    expect(focused()).toBe('term-t3')
    await act(async () => void (await run('tab.switch', { view: 'v1' })))
    await settled()
    expect([focused(), tabs()[0].focused]).toEqual(['term-t1', 't1'])
  })

  it('a newer choice wins, also when the older one is refused after it', async () => {
    await open([tab('v1', beside(agent('t1'), beside(empty('e1'), empty('e2'))))], 'term-t1')
    const endFirst = holdAssignment()
    await pick('e1', 'agent-t2')
    const endSecond = holdAssignment()
    await pick('e2', 'agent-t3')
    await endFirst('refused (test)')
    expect(asked()).toMatchObject({ slotId: 'e2', agentId: 'agent-t3' })
    await endSecond()
    expect([focused(), tabs()[0].focused]).toEqual(['term-e2', 'e2'])
  })

  // ADR-0577 decision 3
  it('an assignment by a command moves nothing, though nothing has the focus', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    act(() => at('term-t1').blur())
    await act(() => useViewStore.getState().assignAgent('v1', 'e1', 'agent-t2'))
    await settled()
    expect(document.getElementById('term-e1')).not.toBeNull()
    expect([focused(), tabs()[0].focused, asked()]).toEqual(['BODY', 't1', null])
  })

  it('a command puts another agent there first: the choice is over, and the same agent put there later by a command gets no focus', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    // The assignment never answers.
    holdAssignment()
    await pick('e1', 'agent-t2')
    shell.assignment = undefined
    await act(() => useViewStore.getState().assignAgent('v1', 'e1', 'agent-c1'))
    await settled()
    expect(asked()).toBeNull()
    await act(() => useViewStore.getState().assignAgent('v1', 'e1', 'agent-t2'))
    await settled()
    expect([focused(), tabs()[0].focused]).toEqual(['BODY', 't1'])
  })

  it('a write to another slot meanwhile does not end it', async () => {
    await open([tab('v1', beside(agent('t1'), beside(empty('e1'), empty('e2'))))], 'term-t1')
    const end = holdAssignment()
    await pick('e1', 'agent-t2')
    const held = shell.assignment
    shell.assignment = undefined
    await act(() => useViewStore.getState().assignAgent('v1', 'e2', 'agent-c1'))
    shell.assignment = held
    await end()
    expect([focused(), tabs()[0].focused]).toEqual(['term-e1', 'e1'])
  })

  it('the agent ends before it is drawn: the choice is over, and a closed slot gives its focus on as ever', async () => {
    await open([tab('v1', beside(agent('t1'), beside(empty('e1'), agent('t3'))))], 'term-t1')
    const end = holdAssignment()
    await pick('e1', 'agent-t2')
    act(() => useAgentStore.setState({ agents: ['t1', 't3'].map(info), profiles: [{ id: 'agent-t2' } as AgentProfile] }))
    await end()
    expect(asked()).toBeNull()
    expect(focused()).toBe('BODY')
    await act(async () => void (await run('slot.close', { viewId: 'v1', slotId: 't3' })))
    await settled()
    expect(focused()).toBe('term-t1')
    act(() => at('term-t1').blur())
    act(() => useAgentStore.setState({ agents: ['t1', 't2', 't3'].map(info) }))
    await settled()
    expect(document.getElementById('term-e1')).not.toBeNull()
    expect(focused()).toBe('BODY')
  })

  it('a refused assignment leaves nothing behind: an agent put there later by a command gets no focus', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    const end = holdAssignment()
    await pick('e1', 'agent-t2')
    await end('refused (test)')
    expect(asked()).toBeNull()
    shell.assignment = undefined
    expect(focused()).toBe('BODY')
    await act(() => useViewStore.getState().assignAgent('v1', 'e1', 'agent-t2'))
    await settled()
    expect(document.getElementById('term-e1')).not.toBeNull()
    expect([focused(), tabs()[0].focused]).toEqual(['BODY', 't1'])
  })

  it('the slot closed meanwhile: what is left has the focus', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    // The assignment never answers.
    holdAssignment()
    await pick('e1', 'agent-t2')
    await act(async () => void (await run('slot.close', { viewId: 'v1', slotId: 'e1' })))
    await settled()
    expect(asked()).toBeNull()
    expect(focused()).toBe('term-t1')
  })

  it('a dialog that comes up meanwhile keeps the focus until it closes', async () => {
    const dialog = (
      <Modal testId="dialog" onBack="must-answer" labelledBy="dialog-title">
        <h1 id="dialog-title">Dialog</h1>
        <button id="in-dialog">OK</button>
      </Modal>
    )
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    const end = holdAssignment()
    await pick('e1', 'agent-t2')
    const up = render(dialog)
    act(() => at('in-dialog').focus())
    await end()
    expect(focused()).toBe('in-dialog')
    up.unmount()
    await settled()
    expect([focused(), tabs()[0].focused]).toEqual(['term-e1', 'e1'])
  })

  it('a finger: the terminal gets no focus, a chat root does; the ring comes along', async () => {
    mainPointer('finger')
    await open([tab('v1', beside(agent('t1'), beside(empty('e1'), empty('e2'))))])
    await pick('e1', 'agent-t2')
    expect([focused(), tabs()[0].focused]).toEqual(['BODY', 'e1'])
    await pick('e2', 'agent-c1')
    expect([focused(), tabs()[0].focused]).toEqual(['chat-e2', 'e2'])
  })
})

// Enter that is still down when the focus arrives would answer whatever the agent asks.
describe('Enter held on what gives the focus to a terminal', () => {
  const ENTER = { key: 'Enter', code: 'Enter' }
  /** Enter goes down on what has the focus — a button is clicked by it — and stays down. */
  async function holdEnter(): Promise<void> {
    const on = document.activeElement!
    if (fireEvent.keyDown(on, ENTER) && on.tagName === 'BUTTON') fireEvent.click(on)
    await settled()
  }
  /** What the program in the terminal of slot `id` got from three repeats, then from Enter pressed anew. */
  async function repeatsAndPress(id: string): Promise<(string[] | undefined)[]> {
    expect(focused()).toBe(`term-${id}`)
    for (let i = 0; i < 3; i++) fireEvent.keyDown(document.activeElement!, { ...ENTER, repeat: true })
    const held = typed.get(id)
    fireEvent.keyUp(document.activeElement!, ENTER)
    fireEvent.keyDown(document.activeElement!, ENTER)
    return [held, typed.get(id)]
  }
  const none = [undefined, ['Enter']]
  beforeEach(() => resetModalCloseForTest())

  it('a pick in the monitoring picker', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    act(() => useMonitoringPickerStore.getState().open('v1', 'e1'))
    await holdEnter()
    expect(await repeatsAndPress('e1')).toEqual(none)
  })

  it('[Leave] after a pick', async () => {
    await open([tab('v1', beside(agent('t1'), empty('e1')))], 'term-t1')
    const unregister = registerPanel('e1', { commit: () => {}, hasPendingEdits: () => true, inFlight: () => [] })
    try {
      act(() => useMonitoringPickerStore.getState().open('v1', 'e1'))
      vi.useFakeTimers()
      await act(async () => void fireEvent.keyDown(document.activeElement!, ENTER))
      await act(async () => void vi.advanceTimersByTime(MODAL_GUARD_MS))
      vi.useRealTimers()
      act(() => screen.getByTestId('leave-prompt-leave').focus())
      await holdEnter()
      expect(await repeatsAndPress('e1')).toEqual(none)
    } finally {
      vi.useRealTimers()
      unregister()
    }
  })

  it('a tab name', async () => {
    await open([tab('v1', agent('t1'))], 'term-t1')
    fireEvent.doubleClick(screen.getByTestId('tab'))
    expect(document.activeElement).toBe(screen.getByTestId('tab-rename-input'))
    await holdEnter()
    expect(await repeatsAndPress('t1')).toEqual(none)
  })

  it('the ✕ of a tab', async () => {
    await open([tab('v1', agent('t1')), tab('v2', agent('t2'))], 'term-t1')
    act(() => screen.getAllByTestId('tab-close')[0].focus())
    await holdEnter()
    await isShown('v2')
    expect(await repeatsAndPress('t2')).toEqual(none)
  })

  it('an item of the slot menu', async () => {
    await open([tab('v1', agent('t1'))], 'term-t1')
    fireEvent.contextMenu(at('term-t1'))
    await settled()
    const item = screen.getByText(t('slot.splitTopBottom'))
    act(() => item.closest<HTMLElement>('[role="menuitem"]')!.focus())
    await holdEnter()
    expect(screen.queryByRole('menu')).toBeNull()
    expect(await repeatsAndPress('t1')).toEqual(none)
  })

  it('[Start] of a failed start', async () => {
    useAgentStore.setState({ agents: [], profiles: [{ id: 'agent-t1', last_failure: 'RuntimeFailed', last_failure_reason: 'why' } as AgentProfile] })
    useAgentStore.setState({ agents: ['t1'].map(info) })
    await open([tab('v1', agent('t1'))])
    act(() => useAgentStore.setState({ agents: [] }))
    act(() => document.querySelector<HTMLElement>('[data-runtime-failed] button')!.focus())
    await holdEnter()
    expect(await repeatsAndPress('t1')).toEqual(none)
  })
})
