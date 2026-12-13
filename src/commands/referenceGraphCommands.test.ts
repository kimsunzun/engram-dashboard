import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { LayoutNode, ViewSnapshot } from '../api/layoutTypes'

// ── Fake shell (invoke) and fake daemon (busCommand) ──
const shell = vi.hoisted(() => ({
  invoke: vi.fn(),
  busCommand: vi.fn(),
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => shell.invoke(...args) }))
vi.mock('../api/clientFactory', () => ({
  agentClient: { busCommand: (...args: unknown[]) => shell.busCommand(...args) },
}))

import { BusCommandError } from '../api/agentClient'
import {
  chooseViewer,
  graphSlotsInOrder,
  graphFailureText,
  isGraphItemKind,
  parseShowArgs,
  runShowCommand,
  showInReferenceGraph,
  type WindowLayouts,
} from './referenceGraphCommands'
import { CommandFailure, getCommand, register, run } from './registry'

const leaf = (id: string, type: 'empty' | 'reference_graph' | 'agent_list' = 'reference_graph'): LayoutNode =>
  ({ type: 'slot', id, content: { type } }) as LayoutNode
const split = (a: LayoutNode, b: LayoutNode): LayoutNode =>
  ({ type: 'split', id: `split-${Math.random()}`, dir: 'left_right', ratio: 0.5, a, b }) as LayoutNode
const view = (id: string, layout: LayoutNode): ViewSnapshot => ({ view_id: id, layout }) as ViewSnapshot

interface FakeWindow {
  label: string
  number: number
  tabs: ViewSnapshot[]
}

/** The shell as the handler sees it: windows (list order is not number order), last touched, open and send. */
function fakeShell(
  windows: FakeWindow[],
  lastTouched: string | null,
  opts: { openFails?: unknown; openAnswers?: { window: string; slot: string; opened: boolean }; unreadable?: string[] } = {},
) {
  shell.invoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
    switch (cmd) {
      case 'list_windows':
        return windows.map(w => w.label)
      case 'list_tabs': {
        if (opts.unreadable?.includes(args!.window as string)) throw `window not found: ${args!.window as string}`
        const w = windows.find(x => x.label === args!.window)!
        return { label: w.label, number: w.number, tabs: w.tabs.map(v => ({ id: v.view_id })), active: w.tabs[0].view_id }
      }
      case 'get_view':
        return windows.flatMap(w => w.tabs).find(v => v.view_id === args!.viewId)
      case 'reference_graph_last_touched':
        return lastTouched
      case 'reference_graph_open':
        if (opts.openFails) throw opts.openFails
        return opts.openAnswers ?? { window: 'main', slot: 'opened-slot', opened: true }
      case 'library_screen_command':
        return focusAnswer
      case 'reference_graph_send': {
        const slot = args!.slotId as string
        return windows.find(w => w.tabs.some(v => JSON.stringify(v.layout).includes(slot)))?.label ?? 'main'
      }
      default:
        throw new Error(`unexpected invoke ${cmd}`)
    }
  })
}

/** The shell's `slot.focusLast` answer on the screen path. */
let focusAnswer: unknown = { found: true, slot_id: null }

function graphNamed(focus: string) {
  shell.busCommand.mockResolvedValue({ nodes: [], edges: [], focus })
}

const calls = (cmd: string) => shell.invoke.mock.calls.filter(([c]) => c === cmd)

beforeEach(() => {
  focusAnswer = { found: true, slot_id: null }
  shell.invoke.mockReset()
  shell.busCommand.mockReset()
})

describe('parseShowArgs', () => {
  it('takes one target word, a mode, a search and a fit', () => {
    expect(parseShowArgs({ agent: ' alpha ' })).toEqual({ target: { agent: 'alpha' }, mode: 'select', search: null, fit: false })
    expect(parseShowArgs({ item: 'lib/a.md', mode: 'FOCUS', fit: true })).toEqual({
      target: { item: 'lib/a.md' },
      mode: 'focus',
      search: null,
      fit: true,
    })
    expect(parseShowArgs({ search: '' })).toEqual({ target: null, mode: 'select', search: '', fit: false })
  })

  it('refuses a wrong shape before anything is asked', () => {
    for (const args of [
      {},
      { agent: 'a', item: 'b' },
      { agent: '  ' },
      { item: 3 },
      { mode: 'focus' },
      { agent: 'a', mode: 'zoom' },
      { search: 1 },
      { fit: 'yes' },
    ]) {
      expect(() => parseShowArgs(args), JSON.stringify(args)).toThrow(/referenceGraph\.show/)
    }
  })
})

describe('graphSlotsInOrder · chooseViewer', () => {
  const windows: WindowLayouts[] = [
    { label: 'popup-1', number: 2, views: [view('t3', leaf('p1'))] },
    { label: 'main', number: 1, views: [view('t1', split(leaf('e', 'empty'), split(leaf('m1'), leaf('m2')))), view('t2', leaf('m3'))] },
  ]

  it('orders by window number, then tab row, then tree preorder', () => {
    expect(graphSlotsInOrder(windows).map(p => `${p.window}/${p.slot}`)).toEqual(['main/m1', 'main/m2', 'main/m3', 'popup-1/p1'])
  })

  it('takes the last-touched slot while it holds a graph, else the first; none = null', () => {
    const places = graphSlotsInOrder(windows)
    expect(chooseViewer(places, 'p1')).toEqual({ window: 'popup-1', slot: 'p1' })
    expect(chooseViewer(places, 'gone')).toEqual({ window: 'main', slot: 'm1' })
    expect(chooseViewer(places, null)).toEqual({ window: 'main', slot: 'm1' })
    expect(chooseViewer([], 'p1')).toBeNull()
  })
})

describe('runShowCommand', () => {
  const twoWindows = (): FakeWindow[] => [
    { label: 'popup-1', number: 2, tabs: [view('t2', leaf('p1'))] },
    { label: 'main', number: 1, tabs: [view('t1', split(leaf('m1'), leaf('m2')))] },
  ]

  it('resolves the target first: CONFLICT reaches the caller typed, with its candidates, and nothing is read or opened', async () => {
    fakeShell([], null)
    const args = { name: 'x.md', candidates: ['a/x.md', 'b/x.md'] }
    shell.busCommand.mockRejectedValue(new BusCommandError({ code: 'CONFLICT', message: 'item-ambiguous', args }))
    const err = await runShowCommand({ item: 'x.md' }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(CommandFailure)
    expect((err as CommandFailure).code).toBe('CONFLICT')
    expect((err as CommandFailure).args).toEqual(args)
    expect(shell.busCommand).toHaveBeenCalledWith('library.referenceGraph', { item: 'x.md' })
    expect(shell.invoke).not.toHaveBeenCalled()
  })

  it('NOT_FOUND for an agent reaches the caller typed and no viewer opens', async () => {
    fakeShell([], null)
    shell.busCommand.mockRejectedValue(new BusCommandError({ code: 'NOT_FOUND', message: 'no such agent' }))
    const err = await runShowCommand({ agent: 'ghost', mode: 'focus' }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect((err as CommandFailure).code).toBe('NOT_FOUND')
    expect(shell.busCommand).toHaveBeenCalledWith('library.referenceGraph', { target: 'ghost' })
    expect(shell.invoke).not.toHaveBeenCalled()
  })

  it('another daemon refusal stays a plain error (INTERNAL at the bridge)', async () => {
    fakeShell([], null)
    shell.busCommand.mockRejectedValue(new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'item-path-invalid' }))
    const err = await runShowCommand({ item: 'a//b' }, undefined).catch((e: unknown) => e)
    expect(err).not.toBeInstanceOf(CommandFailure)
    expect(err).toBeInstanceOf(Error)
  })

  it('sends to the last-touched viewer only and answers where it was sent', async () => {
    fakeShell(twoWindows(), 'p1')
    graphNamed('agent:alpha-id')
    const reply = await runShowCommand({ agent: 'alpha', mode: 'focus' }, { requestId: 'r1' })
    expect(reply).toEqual({ window: 'popup-1', slot: 'p1', opened: false, node: 'agent:alpha-id' })
    expect(calls('reference_graph_send')).toEqual([
      [
        'reference_graph_send',
        { requestId: 'r1', slotId: 'p1', request: { target: { node: 'agent:alpha-id', mode: 'focus' }, search: null, fit: false } },
      ],
    ])
    expect(calls('reference_graph_open')).toEqual([])
  })

  it('a last-touched slot that no longer holds a graph falls to the first in the fixed order', async () => {
    fakeShell(twoWindows(), 'closed-slot')
    const reply = await runShowCommand({ fit: true }, { requestId: 'r1' })
    expect(reply).toEqual({ window: 'main', slot: 'm1', opened: false, node: null })
    expect(shell.busCommand).not.toHaveBeenCalled()
  })

  it('no viewer open: opens one in main with the request id, then sends to it', async () => {
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('e', 'empty'))] }], null)
    graphNamed('lib/a.md')
    const reply = await runShowCommand({ item: 'a.md' }, { requestId: 'r9' })
    expect(reply).toEqual({ window: 'main', slot: 'opened-slot', opened: true, node: 'lib/a.md' })
    expect(calls('reference_graph_open')).toEqual([['reference_graph_open', { requestId: 'r9' }]])
    expect(calls('reference_graph_send')[0][1]).toMatchObject({ requestId: 'r9', slotId: 'opened-slot' })
  })

  it('two first calls: when the shell finds a viewer under its lock it answers that one, and the reply says not opened', async () => {
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('e', 'empty'))] }], null, {
      openAnswers: { window: 'main', slot: 'other-calls-viewer', opened: false },
    })
    const reply = await runShowCommand({ fit: true }, { requestId: 'r1' })
    expect(reply).toEqual({ window: 'main', slot: 'other-calls-viewer', opened: false, node: null })
    expect(calls('reference_graph_send')[0][1]).toMatchObject({ slotId: 'other-calls-viewer' })
  })

  it('a window that closes during the reads is skipped; the call fails only when no window could be read', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    fakeShell(twoWindows(), 'p1', { unreadable: ['popup-1'] })
    const reply = await runShowCommand({ fit: true }, { requestId: 'r1' })
    expect(reply).toMatchObject({ window: 'main', slot: 'm1', opened: false })

    shell.invoke.mockReset()
    fakeShell(twoWindows(), null, { unreadable: ['popup-1', 'main'] })
    const err = await runShowCommand({ fit: true }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect(String(err)).toContain('window not found')
    expect(calls('reference_graph_open')).toEqual([])
    expect(calls('reference_graph_send')).toEqual([])
  })

  it('an open the shell refuses (past the deadline, no empty slot) queues nothing', async () => {
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('a', 'agent_list'))] }], null, {
      openFails: 'no empty slot in this tab — or put the viewer into an occupied area with layout.setSlotContent <area> --content ReferenceGraph',
    })
    const err = await runShowCommand({ fit: true }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect(String(err)).toContain('layout.setSlotContent')
    expect(calls('reference_graph_send')).toEqual([])
  })

  it('no empty area (ADR-0503 d7): the shell\'s typed refusal reaches the caller as CONFLICT with its reason and the same text', async () => {
    const text = 'no empty slot in this tab — or put the viewer into an occupied area with layout.setSlotContent <area> --content ReferenceGraph'
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('a', 'agent_list'))] }], null, {
      openFails: { code: 'CONFLICT', message: text, retry: 'never', args: { reason: 'no-empty-slot' } },
    })
    const err = await runShowCommand({ fit: true }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(CommandFailure)
    expect((err as CommandFailure).code).toBe('CONFLICT')
    expect((err as CommandFailure).message).toBe(text)
    expect((err as CommandFailure).args).toEqual({ reason: 'no-empty-slot' })
    expect(calls('reference_graph_send')).toEqual([])
  })

  it('any other shell refusal object stays a plain error carrying its text (INTERNAL at the bridge)', async () => {
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('e', 'empty'))] }], null, {
      openFails: { code: 'INTERNAL', message: 'past this call\'s deadline', retry: 'never' },
    })
    const err = await runShowCommand({ fit: true }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect(err).not.toBeInstanceOf(CommandFailure)
    expect(String(err)).toContain("[referenceGraph.show] past this call's deadline")
  })

  it('an in-window call carries no request id (no bridge deadline to check)', async () => {
    fakeShell(twoWindows(), null)
    await runShowCommand({ search: 'x' }, undefined)
    expect(calls('reference_graph_send')[0][1]).toMatchObject({ requestId: null, slotId: 'm1' })
  })

  it('is offered on the bus with help', () => {
    const cmd = getCommand('referenceGraph.show')
    expect(cmd?.help?.effect).toBe('write')
    expect(Object.keys(cmd?.help?.args ?? {}).sort()).toEqual(['agent', 'fit', 'item', 'mode', 'search'])
  })
})

describe('showInReferenceGraph — the screens\' one entry (OD6)', () => {
  const order = () => shell.invoke.mock.calls.map(([c]) => c as string)

  it('runs referenceGraph.show with the item, then brings exactly the viewer sent to forward (slot.focusLast ReferenceGraph slot_id)', async () => {
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('m1'))] }], null)
    focusAnswer = { found: true, slot_id: 'm1' }
    graphNamed('lib/a.md')
    await expect(showInReferenceGraph({ item: 'lib/a.md' })).resolves.toBeUndefined()
    expect(shell.busCommand).toHaveBeenCalledWith('library.referenceGraph', { item: 'lib/a.md' })
    expect(calls('reference_graph_send')[0][1]).toMatchObject({
      requestId: null,
      slotId: 'm1',
      request: { target: { node: 'lib/a.md', mode: 'select' } },
    })
    expect(calls('library_screen_command')).toEqual([
      ['library_screen_command', { name: 'slot.focusLast', args: { kind: 'ReferenceGraph', slot_id: 'm1' } }],
    ])
    expect(order().indexOf('library_screen_command')).toBeGreaterThan(order().indexOf('reference_graph_send'))
  })

  it('an agent goes as the agent target; no viewer open = one opens (the fallback), and it is brought forward', async () => {
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('e', 'empty'))] }], null)
    focusAnswer = { found: true, slot_id: 'opened-slot' }
    graphNamed('agent:alpha-id')
    await showInReferenceGraph({ agent: 'alpha-id' })
    expect(shell.busCommand).toHaveBeenCalledWith('library.referenceGraph', { target: 'alpha-id' })
    expect(calls('reference_graph_open')).toEqual([['reference_graph_open', { requestId: null }]])
    expect(calls('library_screen_command')).toEqual([
      ['library_screen_command', { name: 'slot.focusLast', args: { kind: 'ReferenceGraph', slot_id: 'opened-slot' } }],
    ])
  })

  it('the registered handler gets the human mark — the command the LLM calls, on the human path', async () => {
    const original = getCommand('referenceGraph.show')!
    const handler = vi.fn(async () => ({ window: 'main', slot: 'm1', opened: false, node: 'lib/a.md' }))
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ ...original, run: handler })
    try {
      fakeShell([], null)
      await showInReferenceGraph({ item: 'lib/a.md' })
      expect(handler).toHaveBeenCalledWith({ item: 'lib/a.md' }, { human: true })
    } finally {
      register(original)
    }
  })

  it('the LLM path (registry run) chooses and sends but never moves the focus', async () => {
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('m1'))] }], null)
    graphNamed('lib/a.md')
    await run('referenceGraph.show', { item: 'lib/a.md' }, { requestId: 'r1' })
    expect(calls('reference_graph_send')).toHaveLength(1)
    expect(calls('library_screen_command')).toEqual([])
  })

  it('a viewer the shell cannot find to bring forward rejects as viewer-closed (failure-reporting rule a) and is logged', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    fakeShell([{ label: 'main', number: 1, tabs: [view('t1', leaf('m1'))] }], null)
    focusAnswer = { found: false, slot_id: null }
    graphNamed('lib/a.md')
    const err = await showInReferenceGraph({ item: 'lib/a.md' }).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(CommandFailure)
    expect((err as CommandFailure).code).toBe('NOT_FOUND')
    expect((err as CommandFailure).args).toEqual({ reason: 'viewer-closed' })
    expect(warn).toHaveBeenCalled()
  })

  it("rejects with the command's failure for the caller's status line, and brings nothing forward", async () => {
    fakeShell([], null)
    shell.busCommand.mockRejectedValue(new BusCommandError({ code: 'NOT_FOUND', message: 'gone' }))
    const err = await showInReferenceGraph({ item: 'lib/gone.md' }).catch((e: unknown) => e)
    expect((err as CommandFailure).code).toBe('NOT_FOUND')
    expect(shell.invoke).not.toHaveBeenCalled()
  })
})

describe('graphFailureText', () => {
  const why = (e: unknown) => (e instanceof Error ? e.message : String(e))
  it('an item with no node (NOT_FOUND) is "not in the reference graph"; other failures carry their reason', () => {
    const notFound = new CommandFailure('NOT_FOUND', 'item not in graph')
    expect(graphFailureText({ item: 'built-in/x.md' }, 'x.md', notFound, why)).toBe('Not in the reference graph')
    expect(graphFailureText({ agent: 'ghost' }, 'ghost', notFound, why)).toBe('ghost could not be shown in the reference graph: item not in graph')
    expect(graphFailureText({ item: 'a.md' }, 'a.md', new CommandFailure('CONFLICT', 'ambiguous'), why)).toBe(
      'a.md could not be shown in the reference graph: ambiguous',
    )
    expect(graphFailureText({ item: 'a.md' }, 'a.md', new Error('no UI'), why)).toBe('a.md could not be shown in the reference graph: no UI')
  })

  it('no empty area (CONFLICT, reason no-empty-slot) is the translated line for either target, never the LLM text', () => {
    const full = new CommandFailure('CONFLICT', 'no empty slot in this tab — layout.setSlotContent', { reason: 'no-empty-slot' })
    const line = 'No empty area for the reference graph — clear or split an area first.'
    expect(graphFailureText({ item: 'a.md' }, 'a.md', full, why)).toBe(line)
    expect(graphFailureText({ agent: 'alpha' }, 'alpha', full, why)).toBe(line)
  })

  it('a viewer closed before it was brought forward (NOT_FOUND, reason viewer-closed) is its own line for either target — not "not in the graph"', () => {
    const closed = new CommandFailure('NOT_FOUND', 'viewer gone', { reason: 'viewer-closed' })
    const line = 'The reference graph viewer closed before it could be shown — press again.'
    expect(graphFailureText({ item: 'a.md' }, 'a.md', closed, why)).toBe(line)
    expect(graphFailureText({ agent: 'alpha' }, 'alpha', closed, why)).toBe(line)
  })
})

describe('isGraphItemKind (Q10)', () => {
  it('items and skill / hook files are nodes; a folder, a mount and a file of no kind are not', () => {
    for (const kind of ['Instruction', 'Skill', 'SkillFile', 'Hook', 'HookFile', 'Settings', 'Preset']) expect(isGraphItemKind(kind), kind).toBe(true)
    for (const kind of ['Folder', null, undefined, '']) expect(isGraphItemKind(kind), String(kind)).toBe(false)
  })
})
