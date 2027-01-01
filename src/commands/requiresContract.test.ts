// Registry contract (ADR-0505, TRD C20): every window-only command whose run throws on a missing argument declares it in
//   `requires`, and the keymap never starts a command from a user row that lacks a required argument a key cannot supply.
// Probe: the argument bag is a Proxy that records every name the run looks at (read, `in`, `Object.hasOwn`). A name is missing when
//   leaving it out makes the run fail and supplying it removes that failure — whatever the error says. With every declared name
//   filled a run must succeed; any other failure fails the test unless listed with its reason. Tauri, the dialog plugin and the agent
//   client are mocked; stores stay real. The mocks refuse a launch without a harness as the daemon does (`MISSING_HARNESS`, ADR-0448),
//   so a create command that sends one on is found too.

import { beforeAll, describe, expect, it, vi } from 'vitest'

const { needHarness } = vi.hoisted(() => ({
  needHarness: (harness: unknown): void => {
    if (typeof harness !== 'string') throw new Error('harness is required')
  },
}))

// Shell answers the window and tab commands read fields of — an empty tab list, and an empty object for the rest.
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: { harness?: unknown }) => {
    if (cmd === 'spawn_into') needHarness(args?.harness)
    return cmd === 'list_tabs' ? { label: 'main', tabs: [], active: 'stand-in' } : {}
  }),
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }))
vi.mock('../api/clientFactory', () => {
  const answer = { id: 'stand-in-agent', agent: { id: 'stand-in-agent' }, notices: [] }
  /** The client calls that launch or register a harness → the place of their `harness` argument (`api/agentClient.ts`). */
  const harnessAt: Record<string, number> = { spawnAgent: 1, createHarnessProfile: 2 }
  const agentClient = new Proxy(
    {},
    {
      get: (_target, name) =>
        vi.fn(async (...args: unknown[]) => {
          if (typeof name === 'string' && name in harnessAt) needHarness(args[harnessAt[name]])
          // Stopped: any other answer is a stop left alone, which waits for a person (ADR-0576).
          if (name === 'killAgent') return undefined
          // A list: the create commands read the agent list back.
          return name === 'listProfiles' ? [] : answer
        }),
    },
  )
  const getDaemonControl = () => new Proxy({}, { get: () => vi.fn(async () => undefined) })
  return { agentClient, getDaemonControl, attachDaemonAtBoot: vi.fn(async () => {}) }
})

import { indexRows, judgeUserRows, defaultKeyRows } from '../keymap/rows'
import { resolveKey } from '../keymap/resolver'
import { areaChain } from '../keymap/areas'
import { getCommand, list, register, runAsHuman, type CommandArgs } from './registry'
import { registerFollow } from '../components/slot/scrollFollow/followRegistry'
import { useToolGroupStore } from '../store/toolGroupStore'

/**
 * Stand-ins a run accepts for a declared name; any other name gets `'stand-in'` — a value that does not contain the name, so an error
 * echoing it ("no view of slot 'stand-in'") is not read as being about that name.
 */
const STAND_INS: Record<string, unknown> = {
  content: { type: 'usage', show_claude: true, show_codex: true },
  expanded: true,
  groupKey: 'tool:stand-in',
  mode: 'terminal',
  enabled: true,
}
const standIn = (name: string): unknown => (Object.prototype.hasOwnProperty.call(STAND_INS, name) ? STAND_INS[name] : 'stand-in')

/** How one run ended — a run still pending after [`HANG_GUARD_MS`] is a timeout, which fails the test with the command id. */
type Outcome = { kind: 'ok' } | { kind: 'timeout' } | { kind: 'error'; message: string }

/** Real-time limit used only as a hang guard: every run here settles on mocked IPC within a few microtasks. */
const HANG_GUARD_MS = 1000

/** What a run did with an argument bag: the names it looked at and how it ended. */
async function probe(id: string, given: CommandArgs): Promise<{ read: Set<string>; outcome: Outcome }> {
  const read = new Set<string>()
  const note = (prop: string | symbol): void => {
    if (typeof prop === 'string') read.add(prop)
  }
  const bag = new Proxy(given, {
    get(target, prop, receiver) {
      note(prop)
      return Reflect.get(target, prop, receiver)
    },
    has(target, prop) {
      note(prop)
      return Reflect.has(target, prop)
    },
    // `Object.hasOwn`, `hasOwnProperty` and descriptor reads reach this trap.
    getOwnPropertyDescriptor(target, prop) {
      note(prop)
      return Reflect.getOwnPropertyDescriptor(target, prop)
    },
  })
  const text = (err: unknown) => (err instanceof Error ? err.message : String(err))
  let result: unknown
  try {
    result = runAsHuman(id, bag)
  } catch (err) {
    return { read, outcome: { kind: 'error', message: text(err) } }
  }
  let timer: ReturnType<typeof setTimeout> | undefined
  const outcome = await Promise.race<Outcome>([
    Promise.resolve(result).then(
      (): Outcome => ({ kind: 'ok' }),
      (err): Outcome => ({ kind: 'error', message: text(err) }),
    ),
    new Promise<Outcome>(resolve => {
      timer = setTimeout(() => resolve({ kind: 'timeout' }), HANG_GUARD_MS)
    }),
  ])
  clearTimeout(timer)
  return { read, outcome }
}

type Verdict =
  | { kind: 'ok' }
  | { kind: 'timeout' }
  /** Supplying each of `names` removes this failure. */
  | { kind: 'missing'; names: string[]; message: string }
  /** A failure no unsupplied name explains. */
  | { kind: 'failure'; message: string }

const mentions = (message: string, name: string): boolean => new RegExp(`\\b${name}\\b`).test(message)

/**
 * Runs `id` with `given`; on a failure, probes again with each name the run looked at but was not given filled in. That name is
 * missing when the second run succeeds, or fails differently for a reason that is not about that name's value (a stand-in an
 * optional argument rejects, as "vendor must be one of …", says the name was optional, not missing).
 */
async function diagnose(id: string, given: CommandArgs): Promise<Verdict> {
  const first = await probe(id, given)
  if (first.outcome.kind !== 'error') return first.outcome
  const { message } = first.outcome
  const names: string[] = []
  for (const name of first.read) {
    if (Object.prototype.hasOwnProperty.call(given, name)) continue
    const again = (await probe(id, { ...given, [name]: standIn(name) })).outcome
    const removed = again.kind === 'ok' || (again.kind === 'error' && again.message !== message && !mentions(again.message, name))
    if (removed) names.push(name)
  }
  return names.length > 0 ? { kind: 'missing', names, message } : { kind: 'failure', message }
}

/** Failures of a fully supplied run that come from the test's fixtures, not from arguments — each with its reason. */
const FIXTURE_FAILURES: Record<string, RegExp> = {
  // A widget command acts on the widget a key was pressed in; the probe runs it without a key context.
  'popup.close': /runs only from a key/,
  'chat.send': /runs only from a key/,
  'rename.commit': /runs only from a key/,
  'rename.cancel': /runs only from a key/,
  'referenceGraph.activateNode': /runs only from a key/,
  'referenceGraph.focusNode': /runs only from a key/,
  // Likewise the terminal a key was pressed in.
  'terminal.copy': /runs only from a key/,
  'terminal.paste': /runs only from a key/,
  'terminal.pasteByShell': /runs only from a key/,
}

let windowOnly: string[] = []

beforeAll(async () => {
  await import('./contributions')
  // The slot views `slot.scrollToBottom` and `chat.toolGroup.setExpanded` act on, as a mounted slot registers them.
  registerFollow('stand-in', { pin: () => {} } as unknown as Parameters<typeof registerFollow>[1])
  useToolGroupStore.getState().bind('stand-in', 'stand-in')
  windowOnly = list()
    .filter(c => c.help === undefined)
    .map(c => c.id)
})

describe('every window-only command that throws on a missing argument declares it (requires)', () => {
  it('the registry has window-only commands to probe', () => {
    expect(windowOnly.length).toBeGreaterThan(10)
    expect(windowOnly).toContain('tab.switch')
  })

  it('with every declared name filled, no run throws for a missing argument (an undeclared required name fails) or hangs', async () => {
    const wrong: string[] = []
    for (const id of windowOnly) {
      const declared = getCommand(id)?.requires ?? []
      const given = Object.fromEntries(declared.map(n => [n, standIn(n)]))
      const v = await diagnose(id, given)
      if (v.kind === 'missing') wrong.push(`${id}: undeclared ${v.names.join(', ')} (${v.message})`)
      if (v.kind === 'timeout') wrong.push(`${id}: still pending after ${HANG_GUARD_MS} ms`)
      if (v.kind === 'failure' && !FIXTURE_FAILURES[id]?.test(v.message)) wrong.push(`${id}: unexpected failure (${v.message})`)
    }
    expect(wrong).toEqual([])
  }, 60_000)

  it('leaving out each declared name in turn, the run throws naming that name', async () => {
    const silent: string[] = []
    for (const id of windowOnly) {
      const declared = getCommand(id)?.requires ?? []
      for (const left of declared) {
        const given = Object.fromEntries(declared.filter(n => n !== left).map(n => [n, standIn(n)]))
        const v = await diagnose(id, given)
        const named = v.kind === 'missing' && v.names.includes(left) && mentions(v.message, left)
        if (!named) silent.push(`${id}: without ${left} → ${JSON.stringify(v)}`)
      }
    }
    expect(silent).toEqual([])
  }, 60_000)

  it('the probe tells a missing argument, another failure, success and a hang apart', async () => {
    register({
      id: 'probe.missing',
      title: () => 'p',
      run: async args => {
        if (!args?.projectId) throw new Error('Missing projectId')
      },
    })
    register({ id: 'probe.other', title: () => 'p', run: () => Promise.reject(new Error('disk full')) })
    register({ id: 'probe.ok', title: () => 'p', run: async () => 1 })
    register({ id: 'probe.hang', title: () => 'p', run: () => new Promise(() => {}) })
    // A guard by own-key check whose error does not name the argument.
    register({
      id: 'probe.hasOwn',
      title: () => 'p',
      run: args => {
        if (!args || !Object.prototype.hasOwnProperty.call(args, 'token')) throw new Error('Missing required argument')
      },
    })
    // An optional argument named in an unrelated failure, whose stand-in it rejects.
    register({
      id: 'probe.optional',
      title: () => 'p',
      run: args => {
        if (args?.vendor !== undefined) throw new Error(`vendor must be one of claude·codex (got: ${String(args.vendor)})`)
        throw new Error('no vendor to refresh — no vendor is on')
      },
    })
    const kind = async (id: string) => (await diagnose(id, {})).kind
    expect(await diagnose('probe.missing', {})).toMatchObject({ kind: 'missing', names: ['projectId'] })
    expect(await kind('probe.other')).toBe('failure')
    expect(await kind('probe.ok')).toBe('ok')
    expect(await kind('probe.hang')).toBe('timeout')
    expect(await diagnose('probe.hasOwn', {})).toMatchObject({ kind: 'missing', names: ['token'] })
    expect(await kind('probe.optional')).toBe('failure')
  }, 15_000)

  it('the TRD §5 commands declare their names', () => {
    const declared = (id: string) => getCommand(id)?.requires
    expect(declared('tab.switch')).toEqual(['view'])
    expect(declared('tab.rename')).toEqual(['view', 'name'])
    for (const id of ['slot.split.topBottom', 'slot.split.leftRight', 'slot.focus', 'slot.popout', 'slot.close']) {
      expect(declared(id), id).toEqual(['viewId', 'slotId'])
    }
    expect(declared('slot.scrollToBottom')).toEqual(['slotId'])
    expect(declared('agent.interrupt')).toEqual(['agentId'])
    expect(declared('agent.cancelQueuedInput')).toEqual(['agentId', 'inputId'])
    expect(declared('agent.rename')).toEqual(['id'])
    expect(declared('agent.spawn')).toEqual(['cwd', 'harness'])
    expect(declared('agent.spawnInto')).toEqual(['cwd', 'harness'])
    expect(declared('agent.kill')).toEqual(['agentId'])
    expect(declared('chat.toolGroup.setExpanded')).toEqual(['slotId', 'groupKey', 'expanded'])
  })

  it('only the commands that place content carry placesContent (ADR-0066)', () => {
    const places = list()
      .map(c => c.id)
      .filter(id => getCommand(id)?.placesContent)
      .sort()
    expect(places).toEqual(
      [
        'slot.assignRunningAgent',
        'slot.createAgentHere',
        'slot.fill.agentList',
        'slot.fill.commandPrompt',
        'slot.fill.library1',
        'slot.fill.library2',
        'slot.fill.library3',
        'slot.fill.library4',
        'slot.fill.openTerminal',
        'slot.fill.powerShell',
        'slot.fill.referenceGraph',
        'slot.fill.usage',
      ].sort(),
    )
  })
})

describe('missing required arguments of file rows (help.required and requires)', () => {
  it('a user row lacking a required name a key cannot supply is reported and never runs', () => {
    // No bus command requires a non-target name today; a synthetic one stands for help.required.
    register({
      id: 'contract.bus',
      title: () => 'bus',
      help: { summary: 's', effect: 'write', required: ['name', 'slotId'] },
      run: () => {},
    })
    const rows = [
      { key: 'f9', command: 'tab.switch' },
      { key: 'f10', command: 'contract.bus' },
      { key: 'f11', command: 'tab.switch', args: { view: 'V1' } },
      { key: 'f12', command: 'slot.close' },
      { key: 'f8', command: 'slot.empty' },
      { key: 'f7', command: 'agent.spawnInto', args: { cwd: 'C:/w' } },
    ]
    const { rows: applied, problems } = judgeUserRows(rows)
    expect(problems.map(p => [p.index, p.reason])).toEqual([
      [0, 'missing_arguments'],
      [1, 'missing_arguments'],
      [5, 'missing_arguments'],
    ])
    expect(problems[0].message).toContain('view')
    expect(problems[2].message).toContain('harness')
    expect(applied.map(r => r.key)).toEqual(['f11', 'f12', 'f8'])

    const index = indexRows([...defaultKeyRows(), ...applied])
    for (const key of ['f9', 'f10', 'f7']) {
      const d = resolveKey({ chain: areaChain(null), candidates: [key], target: null, repeat: false }, index, () => null)
      expect(d.kind, key).toBe('none')
    }
  })
})
