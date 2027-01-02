import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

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
  graphFailureText,
  isGraphItemKind,
  parseShowArgs,
  runShowCommand,
  showInReferenceGraph,
} from './referenceGraphCommands'
import { CommandFailure, getCommand, register, run } from './registry'

/** The shell's answer to `reference_graph_show`; `fails` = what the invoke rejects with instead. */
function shellAnswers(shown: { window: string; slot: string; opened: boolean }, fails?: unknown) {
  shell.invoke.mockImplementation(async (cmd: string) => {
    if (cmd === 'library_screen_command') return focusAnswer
    if (cmd !== 'reference_graph_show') throw new Error(`unexpected invoke ${cmd}`)
    if (fails !== undefined) throw fails
    return shown
  })
}
const NEW_WINDOW = { window: 'slot-popup-1-1', slot: 'g1', opened: true }
const IN_SLOT = { window: 'main', slot: 'm1', opened: false }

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
      expect(() => parseShowArgs(args), JSON.stringify(args)).toThrow(expect.objectContaining({ code: 'INVALID_ARGUMENT' }))
    }
  })
})

describe('runShowCommand', () => {
  it('resolves the target first: CONFLICT reaches the caller typed, with its candidates, and nothing is read or opened', async () => {
    shellAnswers(NEW_WINDOW)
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
    shellAnswers(NEW_WINDOW)
    shell.busCommand.mockRejectedValue(new BusCommandError({ code: 'NOT_FOUND', message: 'no such agent' }))
    const err = await runShowCommand({ agent: 'ghost', mode: 'focus' }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect((err as CommandFailure).code).toBe('NOT_FOUND')
    expect(shell.busCommand).toHaveBeenCalledWith('library.referenceGraph', { target: 'ghost' })
    expect(shell.invoke).not.toHaveBeenCalled()
  })

  it('an item that is no library path: the INVALID_ARGUMENT of the daemon reaches the caller typed', async () => {
    shellAnswers(NEW_WINDOW)
    shell.busCommand.mockRejectedValue(new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'item-path-invalid' }))
    const err = await runShowCommand({ item: 'a//b' }, undefined).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(CommandFailure)
    expect(err).toMatchObject({ code: 'INVALID_ARGUMENT', message: expect.stringContaining('item-path-invalid') })
    expect(shell.invoke).not.toHaveBeenCalled()
  })

  it('another daemon refusal stays a plain error (INTERNAL at the bridge)', async () => {
    shellAnswers(NEW_WINDOW)
    shell.busCommand.mockRejectedValue(new BusCommandError({ code: 'INTERNAL', message: 'the graph could not be made' }))
    const err = await runShowCommand({ item: 'a//b' }, undefined).catch((e: unknown) => e)
    expect(err).not.toBeInstanceOf(CommandFailure)
    expect(err).toBeInstanceOf(Error)
  })

  it('hands the request to the shell in one call, with the request id, and answers where it went', async () => {
    shellAnswers(IN_SLOT)
    graphNamed('agent:alpha-id')
    const reply = await runShowCommand({ agent: 'alpha', mode: 'focus' }, { requestId: 'r1' })
    expect(reply).toEqual({ window: 'main', slot: 'm1', opened: false, node: 'agent:alpha-id' })
    const request = { target: { node: 'agent:alpha-id', mode: 'focus' }, search: null, fit: false }
    expect(shell.invoke.mock.calls).toEqual([['reference_graph_show', { requestId: 'r1', request, human: false }]])

    shellAnswers(NEW_WINDOW)
    const inWindow = await runShowCommand({ fit: true }, { requestId: 'r2' })
    expect(inWindow).toEqual({ ...NEW_WINDOW, node: null })
    expect(shell.invoke.mock.calls[1]).toEqual([
      'reference_graph_show',
      { requestId: 'r2', request: { target: null, search: null, fit: true }, human: false },
    ])
  })

  it('a call with no request id is no person for that: only the human mark is', async () => {
    shellAnswers(NEW_WINDOW)
    await runShowCommand({ search: 'x' }, undefined)
    await runShowCommand({ search: 'x' }, { human: true })
    expect(calls('reference_graph_show').map(([, args]) => args)).toMatchObject([
      { requestId: null, human: false },
      { requestId: null, human: true },
    ])
  })

  it('no empty area on a phone (ADR-0503 d7): the typed refusal reaches the caller as CONFLICT with its reason and the same text', async () => {
    const text = 'no empty slot in this tab — or put the viewer into an occupied area with layout.setSlotContent <area> --content ReferenceGraph'
    shellAnswers(IN_SLOT, { code: 'CONFLICT', message: text, retry: 'never', args: { reason: 'no-empty-slot' } })
    const err = await runShowCommand({ fit: true }, { requestId: 'r1' }).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(CommandFailure)
    expect((err as CommandFailure).code).toBe('CONFLICT')
    expect((err as CommandFailure).message).toBe(text)
    expect((err as CommandFailure).args).toEqual({ reason: 'no-empty-slot' })
  })

  it('any other shell refusal stays a plain error carrying its text (INTERNAL at the bridge)', async () => {
    for (const fails of [{ code: 'INTERNAL', message: "past this call's deadline", retry: 'never' }, "past this call's deadline"]) {
      shellAnswers(NEW_WINDOW, fails)
      const err = await runShowCommand({ fit: true }, { requestId: 'r1' }).catch((e: unknown) => e)
      expect(err).not.toBeInstanceOf(CommandFailure)
      expect(String(err)).toContain("[referenceGraph.show] past this call's deadline")
    }
  })

  it('is offered on the bus with help', () => {
    const cmd = getCommand('referenceGraph.show')
    expect(cmd?.help?.effect).toBe('write')
    expect(Object.keys(cmd?.help?.args ?? {}).sort()).toEqual(['agent', 'fit', 'item', 'mode', 'search'])
  })
})

describe('showInReferenceGraph — the screens\' one entry (OD6)', () => {
  afterEach(() => {
    delete document.documentElement.dataset.device
  })

  it.each([
    [{ item: 'lib/a.md' }, { item: 'lib/a.md' }, 'lib/a.md'],
    [{ agent: 'alpha-id' }, { target: 'alpha-id' }, 'agent:alpha-id'],
  ])('%o goes to the shell as a person’s request; it brings the graph forward itself, so nothing more is asked', async (target, asked, node) => {
    shellAnswers(NEW_WINDOW)
    graphNamed(node)
    await expect(showInReferenceGraph(target)).resolves.toBeUndefined()
    expect(shell.busCommand).toHaveBeenCalledWith('library.referenceGraph', asked)
    expect(shell.invoke.mock.calls).toEqual([
      [
        'reference_graph_show',
        { requestId: null, request: { target: { node, mode: 'select' }, search: null, fit: false }, human: true },
      ],
    ])
  })

  it('a phone: exactly that viewer is brought forward after the request (slot.focusLast ReferenceGraph slot_id)', async () => {
    document.documentElement.dataset.device = 'phone'
    shellAnswers(IN_SLOT)
    graphNamed('lib/a.md')
    await showInReferenceGraph({ item: 'lib/a.md' })
    expect(shell.invoke.mock.calls.map(([c]) => c)).toEqual(['reference_graph_show', 'library_screen_command'])
    expect(shell.invoke.mock.calls[1][1]).toEqual({ name: 'slot.focusLast', args: { kind: 'ReferenceGraph', slot_id: 'm1' } })
  })

  it('the registered handler gets the human mark — the command the LLM calls, on the human path', async () => {
    const original = getCommand('referenceGraph.show')!
    const handler = vi.fn(async () => ({ window: 'main', slot: 'm1', opened: false, node: 'lib/a.md' }))
    register({ ...original, run: handler })
    try {
      shellAnswers(NEW_WINDOW)
      await showInReferenceGraph({ item: 'lib/a.md' })
      expect(handler).toHaveBeenCalledWith({ item: 'lib/a.md' }, { human: true })
    } finally {
      register(original)
    }
  })

  it('the LLM path (registry run) sends no human mark and never moves the focus', async () => {
    shellAnswers(IN_SLOT)
    graphNamed('lib/a.md')
    await run('referenceGraph.show', { item: 'lib/a.md' }, { requestId: 'r1', human: true })
    expect(calls('reference_graph_show')).toMatchObject([['reference_graph_show', { requestId: 'r1', human: false }]])
    expect(calls('library_screen_command')).toEqual([])
  })

  it('a phone: a viewer the shell cannot find to bring forward rejects as viewer-closed (failure-reporting rule a) and is logged', async () => {
    document.documentElement.dataset.device = 'phone'
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    shellAnswers(IN_SLOT)
    focusAnswer = { found: false, slot_id: null }
    graphNamed('lib/a.md')
    const err = await showInReferenceGraph({ item: 'lib/a.md' }).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(CommandFailure)
    expect((err as CommandFailure).code).toBe('NOT_FOUND')
    expect((err as CommandFailure).args).toEqual({ reason: 'viewer-closed' })
    expect(warn).toHaveBeenCalled()
  })

  it("rejects with the command's failure for the caller's status line, and brings nothing forward", async () => {
    shellAnswers(NEW_WINDOW)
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
