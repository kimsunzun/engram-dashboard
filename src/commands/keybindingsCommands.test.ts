// keybindings.list / set / reset (ADR-0528) against a fake shell store: canonical pairs, keep entries, shadows, deeper rows,
//   warnings, reset restoring defaults, the stale retry and the shell's refusals; then the bus exposure through the bridge.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined)
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) }))
const bridgeListeners = new Map<string, (e: { payload: unknown }) => void>()
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (event: string, handler: (e: { payload: unknown }) => void) => {
    bridgeListeners.set(event, handler)
    return vi.fn()
  }),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))

import type { KeybindingsEntry, KeybindingsSnapshot, KeybindingsWriteError, KeybindingsWritten } from '../api/keybindingsClient'
import { __resetDefaultKeybindingsForTest, defaultKeyRows, indexRows, judgeUserRows, registerDefaultKeybindings } from '../keymap/rows'
import { areaChain, type AreaValue } from '../keymap/areas'
import { resolveKey } from '../keymap/resolver'
import { createKeybindingsCommands, DEEPER, type KeybindingsStore } from './keybindingsCommands'
import { __resetRegistryForTest, CommandFailure, register } from './registry'

type Snap = KeybindingsSnapshot

/**
 * A shell twin of \`keybindings_write\`: a \`newer\`, \`oversized\` or \`unreadable\` file is refused first (the reply table), then
 * \`stale\` when \`expectedRev\` is not the shell's rev; keeps are the stored values; exactly keep 0..n-1 is a confirmation (no rev
 * bump). \`refuse\` queues refusals answered before those checks; \`handEdit\` changes the file underneath without publishing it:
 * the shell's next write check reloads it — publishing (rev + 1) only when the file state or the rows change, keeping the last good
 * rows for \`unreadable\` and no rows for the other refused states — and answers by the reply table, else stale.
 */
function fakeShell(bindings: unknown[], opts: { file?: Snap['file']; windowRev?: number } = {}) {
  let shell: Snap = { rev: 1, file: opts.file ?? 'ok', bindings }
  let window: Snap | null = { ...shell, rev: opts.windowRev ?? 1 }
  let pendingEdit: { rows: unknown[]; file: Snap['file'] } | null = null
  const refusals: KeybindingsWriteError[] = []
  const writes: Array<{ rev: number; rows: KeybindingsEntry[] }> = []
  let pulls = 0
  let recovery: KeybindingsWritten['recovery'] = null

  const store: KeybindingsStore = {
    snapshot: () => window,
    // Like `KeybindingsClient.pull`, which applies the pulled snapshot to the window.
    async pull() {
      pulls++
      window = shell
      return shell
    },
    async write(rev, rows) {
      writes.push({ rev, rows })
      const refusal = refusals.shift()
      if (refusal) throw refusal
      const reloaded = pendingEdit !== null
      if (pendingEdit !== null) {
        const { file } = pendingEdit
        const rows = file === 'unreadable' ? shell.bindings : file === 'ok' ? pendingEdit.rows : []
        if (file !== shell.file || JSON.stringify(rows) !== JSON.stringify(shell.bindings)) {
          shell = { rev: shell.rev + 1, file, bindings: rows }
        }
        pendingEdit = null
      }
      if (shell.file === 'newer' || shell.file === 'oversized' || shell.file === 'unreadable') {
        throw { kind: shell.file, message: '' } satisfies KeybindingsWriteError
      }
      if (reloaded) throw { kind: 'stale', message: 'the file changed on disk' } satisfies KeybindingsWriteError
      if (rev !== shell.rev) throw { kind: 'stale', message: 'rev moved' } satisfies KeybindingsWriteError
      const confirmation = rows.length === shell.bindings.length && rows.every((e, i) => 'keep' in e && e.keep === i)
      if (!confirmation) {
        const next = rows.map(e => ('keep' in e ? shell.bindings[e.keep] : e.row))
        shell = { rev: shell.rev + 1, file: 'ok', bindings: next }
      }
      window = shell
      return { snapshot: shell, recovery }
    },
  }
  return {
    store,
    commands: createKeybindingsCommands(store),
    writes,
    pulls: () => pulls,
    shell: () => shell,
    refuse: (...e: KeybindingsWriteError[]) => refusals.push(...e),
    handEdit: (rows: unknown[], file: Snap['file'] = 'ok') => {
      pendingEdit = { rows, file }
    },
    /** The shell moves on (another window's write, or a reload) without this window seeing it. */
    moveShellRev: (rows: unknown[], file: Snap['file'] = shell.file) => {
      shell = { ...shell, rev: shell.rev + 1, file, bindings: rows }
    },
    setRecovery: (r: KeybindingsWritten['recovery']) => {
      recovery = r
    },
    setWindow: (s: Snap | null) => {
      window = s
    },
  }
}

async function failure(p: Promise<unknown>): Promise<CommandFailure | Error> {
  try {
    await p
  } catch (e) {
    return e as Error
  }
  throw new Error('expected a failure')
}

async function failsWith(p: Promise<unknown>, code: string): Promise<CommandFailure> {
  const e = await failure(p)
  expect(e).toBeInstanceOf(CommandFailure)
  expect((e as CommandFailure).code, e.message).toBe(code)
  return e as CommandFailure
}

/** The `when` of `agent.interrupt` and `popup.close` — tests close it to see a row fall through. */
let gateOpen = true

beforeEach(() => {
  gateOpen = true
  __resetRegistryForTest()
  __resetDefaultKeybindingsForTest()
  const noop = () => {}
  register({ id: 'tab.next', title: () => 'next', run: noop })
  register({ id: 'tab.prev', title: () => 'prev', run: noop })
  register({ id: 'tab.switch', title: () => 'switch', requires: ['view'], run: noop })
  register({ id: 'slot.close', title: () => 'close', requires: ['viewId', 'slotId'], run: noop })
  // Both carry a `when` as in the app: a row of theirs may fall through (ADR-0527 decision 4).
  register({ id: 'agent.interrupt', title: () => 'interrupt', requires: ['agentId'], when: () => gateOpen, run: noop })
  register({ id: 'popup.close', title: () => 'close popup', when: () => gateOpen, run: noop })
  register({ id: 'keybindings.set', title: () => 'set', noKeyRows: 'keybindings.* commands take structured arguments', run: noop })
  register({ id: 'bus.cmd', title: () => 'bus', help: { summary: 's', effect: 'write', required: ['name'] }, run: noop })
  register({ id: 'peers.trust', title: () => 'trust', humanOnly: 'a person approves trust changes', run: noop })
  registerDefaultKeybindings([
    { key: 'ctrl+tab', area: 'global', command: 'tab.next' },
    { key: 'escape', area: 'global', command: 'popup.close' },
    { key: 'escape', area: 'popup', command: 'popup.close' },
    { key: 'ctrl+c', area: 'textInput', command: null },
  ])
})

afterEach(() => {
  document.body.innerHTML = ''
})

describe('keybindings.list', () => {
  it('lists the rows in effect, a user row naming the default it hides (AC3), and leaves the hidden default out', async () => {
    const f = fakeShell([{ key: 'Control+Tab', command: null }])
    const answer = await f.commands.list({})
    expect(answer.rev).toBe(1)
    expect(answer.file).toBe('ok')
    const ctrlTab = answer.rows.filter(r => r.key === 'ctrl+tab')
    expect(ctrlTab).toEqual([{ key: 'ctrl+tab', area: 'global', command: null, user: true, shadows: 'tab.next' }])
    expect(answer.rows).toContainEqual({ key: 'ctrl+c', area: 'textInput', command: null, user: false })
  })

  it('reports file rows not applied as problems, a missing required argument included', async () => {
    const f = fakeShell([{ key: 'f2', command: 'tab.switch' }, { key: 'f3', command: 'gone.cmd' }, { key: 'f4', command: 'bus.cmd' }])
    const { problems, rows } = await f.commands.list({})
    expect(problems.map(p => [p.index, p.reason])).toEqual([
      [0, 'missing_arguments'],
      [1, 'unknown_command'],
      [2, 'missing_arguments'],
    ])
    expect(problems[0].message).toContain('view')
    expect(rows.some(r => r.user)).toBe(false)
  })

  it('filters by area in any letter case, by key in any spelling, by command id or prefix, and by changed', async () => {
    const f = fakeShell([
      { key: 'f1', command: 'tab.prev', area: 'GLOBAL' },
      { key: 'ctrl+r', command: null, area: 'Terminal' },
    ])
    const byArea = await f.commands.list({ area: 'Terminal' })
    expect(byArea.rows).toEqual([{ key: 'ctrl+r', area: 'terminal', command: null, user: true, shadows: null }])
    const byKey = await f.commands.list({ key: 'F1' })
    expect(byKey.rows.map(r => [r.key, r.area, r.command])).toEqual([['f1', 'global', 'tab.prev']])
    const byPrefix = await f.commands.list({ command: 'tab.' })
    expect(byPrefix.rows.map(r => r.command).sort()).toEqual(['tab.next', 'tab.prev'])
    const changed = await f.commands.list({ changed: true })
    expect(changed.rows.every(r => r.user)).toBe(true)
    expect(changed.rows).toHaveLength(2)
    const none = await f.commands.list({ key: 'f9' })
    expect(none.rows).toEqual([])
  })

  it('a command filter also finds the user row that hides that command', async () => {
    const f = fakeShell([{ key: 'ctrl+tab', command: null, area: 'global' }])
    const { rows } = await f.commands.list({ command: 'tab.next' })
    expect(rows).toEqual([{ key: 'ctrl+tab', area: 'global', command: null, user: true, shadows: 'tab.next' }])
  })

  it('refuses an unknown area with the area values and an unknown command id with close ids', async () => {
    const f = fakeShell([])
    const area = await failsWith(f.commands.list({ area: 'chat>textInput' }), 'INVALID_ARGUMENT')
    expect(area.args?.candidates).toContain('chat > textInput')
    const cmd = await failsWith(f.commands.list({ command: 'tab.nxt' }), 'NOT_FOUND')
    expect(cmd.args?.candidates).toContain('tab.next')
    expect((cmd.args?.candidates as string[]).length).toBeLessThanOrEqual(5)
    expect(cmd.args?.candidates).not.toContain('peers.trust')
  })

  it('pulls when the window has no snapshot yet', async () => {
    const f = fakeShell([{ key: 'f1', command: 'tab.prev' }])
    f.setWindow(null)
    const { rows } = await f.commands.list({ changed: true })
    expect(rows).toHaveLength(1)
    expect(f.pulls()).toBe(1)
  })
})

describe('keybindings.set', () => {
  it('binds with area global by default and names the default it shadows (AC3)', async () => {
    const f = fakeShell([])
    const answer = await f.commands.set({ key: 'Ctrl+Tab', command: 'tab.prev' })
    expect(answer.row).toEqual({ key: 'ctrl+tab', command: 'tab.prev', area: 'global' })
    expect(answer.shadows).toBe('tab.next')
    expect(answer.changed).toBe(true)
    expect(answer.rev).toBe(2)
    expect(f.writes[0]).toEqual({ rev: 1, rows: [{ row: { key: 'ctrl+tab', command: 'tab.prev', area: 'global' } }] })
  })

  it('names deeper rows that win where focus is in them (textInput keeps ctrl+c)', async () => {
    const f = fakeShell([{ key: 'ctrl+c', command: null, area: 'terminal' }])
    const answer = await f.commands.set({ key: 'ctrl+c', command: 'tab.next' })
    expect(answer.shadows).toBeNull()
    expect(answer.deeper).toEqual(
      expect.arrayContaining([
        { key: 'ctrl+c', area: 'textInput', command: null, user: false },
        { key: 'ctrl+c', area: 'terminal', command: null, user: true },
      ]),
    )
    const chatRow = await f.commands.set({ key: 'f6', command: 'tab.next', area: 'chat' })
    expect(chatRow.deeper).toEqual([])
  })

  it('warns that terminals lose a TUI key, unless a terminal row already decides it', async () => {
    const f = fakeShell([])
    const plain = await f.commands.set({ key: 'ctrl+r', command: 'tab.next' })
    expect(plain.warnings.join('\n')).toMatch(/terminals no longer receive ctrl\+r.*--unbind true --area terminal/)
    const claimed = fakeShell([{ key: 'ctrl+r', command: null, area: 'terminal' }])
    const answer = await claimed.commands.set({ key: 'ctrl+r', command: 'tab.next' })
    expect(answer.warnings).toEqual([])
    const chord = await f.commands.set({ key: 'ctrl+shift+y', command: 'tab.next' })
    expect(chord.warnings).toEqual([])
  })

  it.each(['agentlist', 'global', 'textInput', 'terminal', 'chat > textInput'])(
    'warns that a character key stops typing, in area %s',
    async area => {
      const f = fakeShell([])
      const answer = await f.commands.set({ key: 'shift+1', command: 'tab.next', area })
      expect(answer.warnings.join('\n')).toMatch(/no longer type the character of shift\+1/)
    },
  )

  it('warns when agentId comes only from focus, and not where the area gives it or args do', async () => {
    const f = fakeShell([])
    const global = await f.commands.set({ key: 'f5', command: 'agent.interrupt' })
    expect(global.warnings.join('\n')).toMatch(/needs agentId, which only focus in a chat or a terminal gives/)
    const chat = await f.commands.set({ key: 'f6', command: 'agent.interrupt', area: 'chat' })
    expect(chat.warnings).toEqual([])
    const given = await f.commands.set({ key: 'f7', command: 'agent.interrupt', args: { agentId: 'a1' } })
    expect(given.warnings.some(w => w.includes('agentId'))).toBe(false)
  })

  it('refuses missing required arguments from Command.requires and from help.required, naming them', async () => {
    const f = fakeShell([])
    const requires = await failsWith(f.commands.set({ key: 'f2', command: 'tab.switch' }), 'INVALID_ARGUMENT')
    expect(requires.message).toMatch(/'tab\.switch' needs view.*--args '\{"view":"<view>"\}'/)
    const help = await failsWith(f.commands.set({ key: 'f2', command: 'bus.cmd' }), 'INVALID_ARGUMENT')
    expect(help.args?.missing).toEqual(['name'])
    const ok = await f.commands.set({ key: 'f2', command: 'tab.switch', args: { view: 'V' } })
    expect(ok.row.args).toEqual({ view: 'V' })
    // Target names are filled by the key press.
    await f.commands.set({ key: 'f3', command: 'slot.close' })
    expect(f.writes).toHaveLength(2)
  })

  it('refuses a human-only command with CONFLICT naming the reason', async () => {
    const f = fakeShell([])
    const e = await failsWith(f.commands.set({ key: 'enter', command: 'peers.trust' }), 'CONFLICT')
    expect(e.message).toContain('a person approves trust changes')
    expect(f.writes).toEqual([])
  })

  it('null = not given: no filter, no area, and never an unbind', async () => {
    const f = fakeShell([])
    const all = await f.commands.list()
    expect(await f.commands.list({ area: null, key: null, changed: null })).toEqual(all)
    const refused = await failsWith(f.commands.set({ key: 'f1', command: null }), 'INVALID_ARGUMENT')
    expect(refused.message).toMatch(/give exactly one of command/)
    await failsWith(f.commands.reset({ key: null, area: null, all: null }), 'INVALID_ARGUMENT')
    expect(f.writes).toEqual([])
    const set = await f.commands.set({ key: 'f1', command: 'tab.next', unbind: null, area: null, args: null })
    expect(set.row).toEqual({ key: 'f1', command: 'tab.next', area: 'global' })
  })

  it('command null, as a row says unbound, is no filter: list and reset refuse it, saying what to do, and nothing is written', async () => {
    const f = fakeShell([
      { key: 'ctrl+tab', command: null, area: 'terminal' },
      { key: 'f1', command: 'tab.next', area: 'terminal' },
    ])
    const reset = await failsWith(f.commands.reset({ area: 'terminal', command: null }), 'INVALID_ARGUMENT')
    expect(reset.message).toMatch(/\[keybindings\.reset\] command null .* name each by its key and area; leave command out/)
    await failsWith(f.commands.reset({ all: true, command: null }), 'INVALID_ARGUMENT')
    const list = await failsWith(f.commands.list({ command: null }), 'INVALID_ARGUMENT')
    expect(list.message).toMatch(/leave command out and read the rows whose command is null/)
    expect(f.writes).toEqual([])
    expect(f.shell().bindings).toHaveLength(2)
  })

  it('refuses malformed arguments with the expected form', async () => {
    const f = fakeShell([])
    expect((await failsWith(f.commands.set({ key: 'ctrl+k ctrl+s', command: 'tab.next' }), 'INVALID_ARGUMENT')).message).toMatch(
      /sequences .* not supported yet/,
    )
    expect((await failsWith(f.commands.set({ key: 'ctrl+banana', command: 'tab.next' }), 'INVALID_ARGUMENT')).message).toMatch(/e\.g\./)
    await failsWith(f.commands.set({ key: 'f1' }), 'INVALID_ARGUMENT')
    await failsWith(f.commands.set({ key: 'f1', command: 'tab.next', unbind: true }), 'INVALID_ARGUMENT')
    await failsWith(f.commands.set({ command: 'tab.next' }), 'INVALID_ARGUMENT')
    await failsWith(f.commands.set({ key: 'f1', command: 'tab.next', area: 'nowhere' }), 'INVALID_ARGUMENT')
    await failsWith(f.commands.set({ key: 'f1', command: 'tab.next', args: [1] }), 'INVALID_ARGUMENT')
    const unknown = await failsWith(f.commands.set({ key: 'f1', command: 'tab.nxt' }), 'NOT_FOUND')
    expect(unknown.args?.candidates).toContain('tab.next')
    expect(f.writes).toEqual([])
  })

  it('an unbind without area takes the one area where the key is bound; several → CONFLICT with them; none → NOT_FOUND', async () => {
    const f = fakeShell([])
    const one = await f.commands.set({ key: 'ctrl+tab', unbind: true })
    expect(one.row).toEqual({ key: 'ctrl+tab', command: null, area: 'global' })
    expect(one.shadows).toBe('tab.next')
    const several = await failsWith(f.commands.set({ key: 'escape', unbind: true }), 'CONFLICT')
    expect(several.args?.candidates).toEqual(['global', 'popup'])
    const none = await failsWith(f.commands.set({ key: 'f9', unbind: true }), 'NOT_FOUND')
    expect(none.message).toContain('--area terminal')
  })

  it('a no-op set is a confirmation of keep entries: changed false, rev unchanged', async () => {
    const f = fakeShell([{ key: 'ctrl+tab', command: 'tab.prev', area: 'global' }])
    const answer = await f.commands.set({ key: 'ctrl+tab', command: 'tab.prev' })
    expect(f.writes[0].rows).toEqual([{ keep: 0 }])
    expect(answer.changed).toBe(false)
    expect(answer.rev).toBe(1)
  })

  it('an unchanged set against a hand-edited file recomputes on the pulled rows instead of reporting success on the old view', async () => {
    const f = fakeShell([{ key: 'ctrl+tab', command: 'tab.prev', area: 'global' }])
    f.handEdit([{ key: 'f1', command: 'tab.next', note: 'hand' }])
    const answer = await f.commands.set({ key: 'ctrl+tab', command: 'tab.prev' })
    expect(f.pulls()).toBe(1)
    expect(f.writes[1]).toEqual({ rev: 2, rows: [{ keep: 0 }, { row: { key: 'ctrl+tab', command: 'tab.prev', area: 'global' } }] })
    expect(answer.changed).toBe(true)
    expect(f.shell().bindings).toEqual([
      { key: 'f1', command: 'tab.next', note: 'hand' },
      { key: 'ctrl+tab', command: 'tab.prev', area: 'global' },
    ])
  })

  it('collapses only its canonical pair (area spelling, omitted area, unknown command) and keeps other rows as stored, in order', async () => {
    const other1 = { key: 'f1', command: 'tab.next' }
    const other2 = { key: 'F1', command: 'tab.prev', area: 'global', extra: { kept: true } }
    const skipped = { key: 'ctrl+tab', command: 'tab.next', area: 'nowhere' }
    const f = fakeShell([
      { key: 'Control+Tab', command: 'tab.next', area: 'GLOBAL' },
      other1,
      { key: 'ctrl+tab', command: 'gone.cmd' },
      other2,
      { key: 'ctrl+tab', command: null, area: 'global' },
      skipped,
      'not a row',
    ])
    const answer = await f.commands.set({ key: 'ctrl+tab', command: 'tab.switch', args: { view: 'V' } })
    expect(f.writes[0].rows).toEqual([
      { keep: 1 },
      { keep: 3 },
      { keep: 5 },
      { keep: 6 },
      { row: { key: 'ctrl+tab', command: 'tab.switch', area: 'global', args: { view: 'V' } } },
    ])
    expect(answer.changed).toBe(true)
    expect(f.shell().bindings.slice(0, 4)).toEqual([other1, other2, skipped, 'not a row'])
  })

  it('an already-effective set still collapses duplicates at its pair (changed true), keeping the stored row', async () => {
    const f = fakeShell([
      { key: 'ctrl+tab', command: null },
      { key: 'f1', command: 'tab.next' },
      { key: 'CTRL+TAB', command: null, area: 'Global', note: 'mine' },
    ])
    const answer = await f.commands.set({ key: 'ctrl+tab', unbind: true, area: 'global' })
    expect(f.writes[0].rows).toEqual([{ keep: 1 }, { keep: 2 }])
    expect(answer.changed).toBe(true)
  })

  it('setting a conditional winner removes the older row that applied while its when was false', async () => {
    const f = fakeShell([
      { key: 'ctrl+shift+y', command: 'tab.next', area: 'chat' },
      { key: 'ctrl+shift+y', command: 'agent.interrupt', area: 'chat' },
    ])
    document.body.innerHTML =
      '<div data-view-id="V"><div class="engram-slot-frame" data-slot-id="S"><div data-rich-live data-agent-id="a"><button id="t">x</button></div></div></div>'
    const chain = areaChain(document.getElementById('t'))
    const decides = (): string => {
      const index = indexRows([...defaultKeyRows(), ...judgeUserRows(f.shell().bindings).rows])
      const d = resolveKey({ chain, candidates: ['ctrl+shift+y'], target: null, repeat: false }, index, () => null)
      return d.kind === 'run' ? d.command.id : d.kind
    }
    expect(decides()).toBe('agent.interrupt')
    gateOpen = false
    expect(decides()).toBe('tab.next')

    const answer = await f.commands.set({ key: 'ctrl+shift+y', command: 'agent.interrupt', area: 'chat' })
    expect(f.writes[0].rows).toEqual([{ keep: 1 }])
    expect(answer.changed).toBe(true)
    expect(decides()).toBe('none')
    gateOpen = true
    expect(decides()).toBe('agent.interrupt')
  })

  it('on Stale pulls once and recomputes; a second Stale is CONFLICT with the retry text', async () => {
    const f = fakeShell([], { windowRev: 0 })
    f.moveShellRev([{ key: 'ctrl+tab', command: null }])
    const answer = await f.commands.set({ key: 'ctrl+tab', command: 'tab.prev' })
    expect(f.pulls()).toBe(1)
    expect(f.writes.map(w => w.rev)).toEqual([0, 2])
    expect(f.writes[1].rows).toEqual([{ row: { key: 'ctrl+tab', command: 'tab.prev', area: 'global' } }])
    expect(answer.rev).toBe(3)

    const g = fakeShell([])
    g.refuse({ kind: 'stale', message: 'rev moved' }, { kind: 'stale', message: 'rev moved' })
    const e = await failsWith(g.commands.set({ key: 'f1', command: 'tab.next' }), 'CONFLICT')
    expect(e.message).toMatch(/twice in a row; nothing was written — call again/)
    expect(g.pulls()).toBe(1)
    expect(g.writes).toHaveLength(2)
  })

  it.each([
    ['newer', 'CONFLICT', /newer version of the app \(file state newer\); not overwritten/],
    ['unreadable', 'CONFLICT', /could not read keybindings\.json right now \(file state unreadable\).*try again shortly: io/],
    ['oversized', 'CONFLICT', /over the size cap \(file state oversized\).*shrink or remove the file by hand/],
    ['oversized_proposal', 'CONFLICT', /rows would exceed the keybindings\.json size cap; nothing was written/],
  ] as const)('a %s refusal is %s with its own text', async (kind, code, text) => {
    const f = fakeShell([])
    f.refuse({ kind, message: 'io' })
    const e = await failsWith(f.commands.set({ key: 'f1', command: 'tab.next' }), code)
    expect(e.message).toMatch(text)
    expect(e.message).not.toMatch(/call again/)
    expect(f.pulls()).toBe(0)
  })

  it.each(['invalid', 'internal'] as const)('a shell %s refusal is an untyped Error (the bridge reports it as INTERNAL)', async kind => {
    const f = fakeShell([])
    f.refuse({ kind, message: 'boom' })
    const e = await failure(f.commands.set({ key: 'f1', command: 'tab.next' }))
    expect(e).not.toBeInstanceOf(CommandFailure)
    expect(e.message).toContain('boom')
  })

  it('reports the recovery copy from the write answer', async () => {
    const f = fakeShell([], { file: 'unusable' })
    f.setRecovery({ path: 'C:/data/shell/config/keybindings.json.corrupt.staged', promoted: false })
    const answer = await f.commands.set({ key: 'f1', command: 'tab.next' })
    expect(answer.recovery).toEqual({ path: 'C:/data/shell/config/keybindings.json.corrupt.staged', promoted: false })
    const g = fakeShell([])
    expect('recovery' in (await g.commands.set({ key: 'f1', command: 'tab.next' }))).toBe(false)
  })
})

describe('keybindings.reset', () => {
  it('by command after an unbind removes the hand-edited row (canonical pair, area omitted) and restores the default', async () => {
    const f = fakeShell([{ key: 'Control+Tab', command: null }, { key: 'f1', command: 'tab.prev' }])
    const answer = await f.commands.reset({ command: 'tab.next' })
    expect(answer.removed).toEqual([{ key: 'Control+Tab', command: null }])
    expect(answer.restored).toEqual([{ key: 'ctrl+tab', area: 'global', command: 'tab.next', user: false }])
    expect(answer.stillBlocked).toEqual([])
    expect(f.writes[0].rows).toEqual([{ keep: 1 }])
  })

  it('by command after a rebind to another command restores the default', async () => {
    const f = fakeShell([{ key: 'ctrl+tab', command: 'tab.switch', area: 'global', args: { view: 'V' } }])
    const answer = await f.commands.reset({ command: 'tab.next' })
    expect(answer.removed).toHaveLength(1)
    expect(answer.restored.map(r => r.command)).toEqual(['tab.next'])
  })

  it('names a deeper claim as stillBlocked and keeps it, also when nothing was removed', async () => {
    const f = fakeShell([
      { key: 'ctrl+tab', command: null, area: 'global' },
      { key: 'ctrl+tab', command: null, area: 'terminal' },
    ])
    const answer = await f.commands.reset({ command: 'tab.next' })
    expect(answer.removed).toEqual([{ key: 'ctrl+tab', command: null, area: 'global' }])
    expect(answer.stillBlocked).toEqual([{ key: 'ctrl+tab', area: 'terminal', command: null, user: true }])
    expect(f.writes[0].rows).toEqual([{ keep: 1 }])

    const again = await f.commands.reset({ command: 'tab.next' })
    expect(again.removed).toEqual([])
    expect(again.restored).toEqual([])
    expect(again.stillBlocked).toEqual([{ key: 'ctrl+tab', area: 'terminal', command: null, user: true }])
    expect(f.writes[1].rows).toEqual([{ keep: 0 }])
  })

  it('filters by key and area in canonical spelling (GLOBAL, global, omitted are one area)', async () => {
    const f = fakeShell([
      { key: 'F1', command: 'tab.next', area: 'GLOBAL' },
      { key: 'f1', command: 'tab.prev' },
      { key: 'f1', command: 'tab.prev', area: 'terminal' },
    ])
    const answer = await f.commands.reset({ key: 'f1', area: 'Global' })
    expect(answer.removed).toHaveLength(2)
    expect(f.shell().bindings).toEqual([{ key: 'f1', command: 'tab.prev', area: 'terminal' }])
  })

  it('all true removes every user row, unusable ones included', async () => {
    const f = fakeShell([{ key: 'f1', command: 'tab.next' }, 'junk', { key: 'ctrl+tab', command: null }])
    const answer = await f.commands.reset({ all: true })
    expect(answer.removed).toHaveLength(3)
    expect(answer.restored.map(r => r.key)).toEqual(['ctrl+tab'])
    expect(f.writes[0].rows).toEqual([])
  })

  it('refuses no filter, all with filters, and a command id that is neither registered nor in a user row', async () => {
    const f = fakeShell([{ key: 'f1', command: 'gone.cmd' }])
    await failsWith(f.commands.reset({}), 'INVALID_ARGUMENT')
    await failsWith(f.commands.reset({ all: true, key: 'f1' }), 'INVALID_ARGUMENT')
    const e = await failsWith(f.commands.reset({ command: 'tab.nxt' }), 'NOT_FOUND')
    expect(e.args?.candidates).toContain('tab.next')
    const gone = await f.commands.reset({ command: 'gone.cmd' })
    expect(gone.removed).toEqual([{ key: 'f1', command: 'gone.cmd' }])
  })

  it('nothing to remove is a confirmation that still meets a hand edit: Stale → pull → recompute', async () => {
    const f = fakeShell([])
    f.handEdit([{ key: 'ctrl+tab', command: null }])
    const answer = await f.commands.reset({ key: 'ctrl+tab' })
    expect(f.writes.map(w => w.rows)).toEqual([[], []])
    expect(answer.removed).toEqual([{ key: 'ctrl+tab', command: null }])
    expect(answer.restored.map(r => r.command)).toEqual(['tab.next'])
  })
})

describe("refusals decided from the rows or the file state wait for the shell's disk check (review M1)", () => {
  it('an unbind without area that the stale window would refuse as bound nowhere resolves on the pulled rows', async () => {
    const f = fakeShell([])
    f.moveShellRev([{ key: 'f9', command: 'tab.next' }])
    const answer = await f.commands.set({ key: 'f9', unbind: true })
    expect(f.pulls()).toBe(1)
    expect(answer.row).toEqual({ key: 'f9', command: null, area: 'global' })
    expect(f.writes).toEqual([
      { rev: 1, rows: [] },
      { rev: 2, rows: [{ row: { key: 'f9', command: null, area: 'global' } }] },
    ])
  })

  it('an unbind the stale window finds ambiguous resolves on the pulled rows', async () => {
    const f = fakeShell([
      { key: 'f8', command: 'tab.next', area: 'chat' },
      { key: 'f8', command: 'tab.next' },
    ])
    f.moveShellRev([{ key: 'f8', command: 'tab.next' }])
    const answer = await f.commands.set({ key: 'f8', unbind: true })
    expect(answer.row.area).toBe('global')
    expect(f.pulls()).toBe(1)
  })

  it('reset of an unregistered id the stale window has no row for finds the row on the pull', async () => {
    const f = fakeShell([])
    f.moveShellRev([{ key: 'f1', command: 'gone.cmd' }])
    const answer = await f.commands.reset({ command: 'gone.cmd' })
    expect(answer.removed).toEqual([{ key: 'f1', command: 'gone.cmd' }])
  })

  it('an unbind without area meets an unpublished hand edit that binds the key for the first time: success', async () => {
    const f = fakeShell([])
    f.handEdit([{ key: 'f9', command: 'tab.next' }])
    const answer = await f.commands.set({ key: 'f9', unbind: true })
    expect(answer.row).toEqual({ key: 'f9', command: null, area: 'global' })
    expect(f.writes.map(w => w.rows)).toEqual([[], [{ row: { key: 'f9', command: null, area: 'global' } }]])
    expect(f.pulls()).toBe(1)
    expect(f.shell().bindings).toEqual([{ key: 'f9', command: null, area: 'global' }])
  })

  it('an unbind without area meets an unpublished hand edit that leaves one of several bindings: success, not CONFLICT', async () => {
    const f = fakeShell([
      { key: 'f8', command: 'tab.next', area: 'chat' },
      { key: 'f8', command: 'tab.next' },
    ])
    f.handEdit([{ key: 'f8', command: 'tab.next', area: 'chat' }])
    const answer = await f.commands.set({ key: 'f8', unbind: true })
    expect(answer.row.area).toBe('chat')
    expect(f.writes[0]).toEqual({ rev: 1, rows: [{ keep: 0 }, { keep: 1 }] })
    expect(f.shell().bindings).toEqual([{ key: 'f8', command: null, area: 'chat' }])
  })

  it('reset of an id named nowhere meets an unpublished hand edit that adds the first row naming it: removed', async () => {
    const f = fakeShell([{ key: 'f2', command: 'tab.prev' }])
    f.handEdit([{ key: 'f2', command: 'tab.prev' }, { key: 'f1', command: 'gone.cmd' }])
    const answer = await f.commands.reset({ command: 'gone.cmd' })
    expect(answer.removed).toEqual([{ key: 'f1', command: 'gone.cmd' }])
    expect(f.writes).toEqual([
      { rev: 1, rows: [{ keep: 0 }] },
      { rev: 2, rows: [{ keep: 0 }] },
    ])
    expect(f.shell().bindings).toEqual([{ key: 'f2', command: 'tab.prev' }])
  })

  it.each(['newer', 'oversized', 'unreadable'] as const)('a %s file a hand edit repaired is no longer refused', async file => {
    const f = fakeShell([], { file })
    f.handEdit([{ key: 'f9', command: 'tab.next' }])
    const set = await f.commands.set({ key: 'f9', unbind: true })
    expect(set.row.area).toBe('global')

    const g = fakeShell([], { file })
    g.handEdit([{ key: 'f1', command: 'gone.cmd' }])
    const reset = await g.commands.reset({ command: 'gone.cmd' })
    expect(reset.removed).toEqual([{ key: 'f1', command: 'gone.cmd' }])
  })

  it('a refusal the shell confirms is answered after one confirmation write, without a pull', async () => {
    const f = fakeShell([{ key: 'f1', command: 'tab.next' }])
    const none = await failsWith(f.commands.set({ key: 'f9', unbind: true }), 'NOT_FOUND')
    expect(none.message).toContain('--area terminal')
    await failsWith(f.commands.set({ key: 'escape', unbind: true }), 'CONFLICT')
    await failsWith(f.commands.reset({ command: 'tab.nxt' }), 'NOT_FOUND')
    expect(f.writes).toEqual([1, 2, 3].map(() => ({ rev: 1, rows: [{ keep: 0 }] })))
    expect(f.pulls()).toBe(0)
    expect(f.shell().rev).toBe(1)
  })

  it('a confirmation that meets Stale twice is CONFLICT with the retry text', async () => {
    const f = fakeShell([])
    f.refuse({ kind: 'stale', message: 'rev moved' }, { kind: 'stale', message: 'rev moved' })
    const e = await failsWith(f.commands.set({ key: 'f9', unbind: true }), 'CONFLICT')
    expect(e.message).toMatch(/twice in a row/)
    expect(f.writes.map(w => w.rows)).toEqual([[], []])
    expect(f.pulls()).toBe(1)
  })

  it('a recompute after Stale that refuses answers the refusal of the fresh rows', async () => {
    const f = fakeShell([{ key: 'f9', command: 'tab.next' }])
    f.handEdit([])
    await failsWith(f.commands.set({ key: 'f9', unbind: true }), 'NOT_FOUND')
    expect(f.writes).toEqual([
      { rev: 1, rows: [{ row: { key: 'f9', command: null, area: 'global' } }] },
      { rev: 2, rows: [] },
    ])
    expect(f.pulls()).toBe(1)
  })

  it.each([
    ['newer', /file state newer/],
    ['unreadable', /file state unreadable/],
    ['oversized', /file state oversized/],
  ] as const)('a %s file answers its CONFLICT instead of the row refusal', async (file, text) => {
    // The window holds that state; the shell published it without this window seeing it; a hand edit made it so, unpublished.
    const held = fakeShell([], { file })
    const published = fakeShell([])
    published.moveShellRev([], file)
    const edited = fakeShell([{ key: 'f9', command: 'tab.next' }])
    edited.handEdit([], file)
    for (const f of [held, published, edited]) {
      const set = await failsWith(f.commands.set({ key: 'f9', unbind: true }), 'CONFLICT')
      expect(set.message).toMatch(text)
      const reset = await failsWith(f.commands.reset({ command: 'gone.cmd' }), 'CONFLICT')
      expect(reset.message).toMatch(text)
      expect(f.pulls()).toBe(0)
    }
    // The shell keeps the last good rows applied when the file cannot be read; the other states apply none.
    const kept = file === 'unreadable' ? [{ key: 'f9', command: 'tab.next' }] : []
    expect(edited.shell()).toEqual({ rev: 2, file, bindings: kept })
  })

  it('a hand edit that changes only the bytes answers Stale at the same rev, and the retry proceeds', async () => {
    const f = fakeShell([{ key: 'f1', command: 'tab.next' }])
    f.handEdit([{ key: 'f1', command: 'tab.next' }])
    const answer = await f.commands.set({ key: 'f2', command: 'tab.prev' })
    expect(f.writes.map(w => w.rev)).toEqual([1, 1])
    expect(f.pulls()).toBe(1)
    expect(answer.rev).toBe(2)
    expect(f.shell().bindings).toEqual([{ key: 'f1', command: 'tab.next' }, { key: 'f2', command: 'tab.prev', area: 'global' }])
  })
})

describe('reset filters read each part of a row on its own (review M2)', () => {
  it('a command filter removes a row whose key cannot be read', async () => {
    const f = fakeShell([{ key: 'ctrl+k ctrl+s', command: 'gone.cmd' }, { key: 'f1', command: 'tab.next' }])
    const answer = await f.commands.reset({ command: 'gone.cmd' })
    expect(answer.removed).toEqual([{ key: 'ctrl+k ctrl+s', command: 'gone.cmd' }])
  })

  it('a key filter removes a row whose area cannot be read', async () => {
    const f = fakeShell([{ key: 'F1', command: 'tab.next', area: 'nowhere' }, { key: 'ctrl+banana', command: 'tab.next' }])
    const answer = await f.commands.reset({ key: 'f1' })
    expect(answer.removed).toEqual([{ key: 'F1', command: 'tab.next', area: 'nowhere' }])
  })

  it('an area filter removes a row whose key cannot be read', async () => {
    const f = fakeShell([{ key: 'ctrl+banana', command: null, area: 'Terminal' }, { key: 'ctrl+banana', command: null }])
    const answer = await f.commands.reset({ area: 'terminal' })
    expect(answer.removed).toEqual([{ key: 'ctrl+banana', command: null, area: 'Terminal' }])
  })

  it("the command filter's default-pair expansion needs the whole pair", async () => {
    const kept = { key: 'ctrl+tab', command: null, area: 'nowhere' }
    const f = fakeShell([kept, { key: 'ctrl+tab', command: null }])
    const answer = await f.commands.reset({ command: 'tab.next' })
    expect(answer.removed).toEqual([{ key: 'ctrl+tab', command: null }])
    expect(f.shell().bindings).toEqual([kept])
  })
})

describe('conditional rows are not sure winners (review M3)', () => {
  it('a conditional terminal row does not silence the terminal warning; a sure one does', async () => {
    const f = fakeShell([{ key: 'ctrl+r', command: 'popup.close', area: 'terminal' }])
    const conditional = await f.commands.set({ key: 'ctrl+r', command: 'tab.next' })
    expect(conditional.warnings.join('\n')).toMatch(/terminals no longer receive ctrl\+r/)
    const g = fakeShell([{ key: 'ctrl+r', command: 'tab.prev', area: 'terminal' }])
    expect((await g.commands.set({ key: 'ctrl+r', command: 'tab.next' })).warnings).toEqual([])
  })

  it('deeper marks a conditional row and goes on to the row beneath it', async () => {
    const f = fakeShell([
      { key: 'ctrl+e', command: 'tab.prev', area: 'terminal' },
      { key: 'ctrl+e', command: 'popup.close', area: 'terminal' },
    ])
    const answer = await f.commands.set({ key: 'ctrl+e', command: 'tab.next' })
    expect(answer.deeper).toEqual([
      { key: 'ctrl+e', area: 'terminal', command: 'popup.close', user: true, conditional: true },
      { key: 'ctrl+e', area: 'terminal', command: 'tab.prev', user: true },
    ])
  })

  it('stillBlocked marks a conditional blocker and goes on to the row beneath it; a sure blocker has no mark', async () => {
    const f = fakeShell([
      { key: 'ctrl+tab', command: null, area: 'global' },
      { key: 'ctrl+tab', command: 'popup.close', area: 'terminal' },
    ])
    const answer = await f.commands.reset({ command: 'tab.next' })
    expect(answer.restored.map(r => r.command)).toEqual(['tab.next'])
    expect(answer.stillBlocked).toEqual([{ key: 'ctrl+tab', area: 'terminal', command: 'popup.close', user: true, conditional: true }])

    const g = fakeShell([
      { key: 'ctrl+tab', command: null, area: 'terminal' },
      { key: 'ctrl+tab', command: 'popup.close', area: 'terminal' },
    ])
    expect((await g.commands.reset({ command: 'tab.next' })).stillBlocked).toEqual([
      { key: 'ctrl+tab', area: 'terminal', command: 'popup.close', user: true, conditional: true },
      { key: 'ctrl+tab', area: 'terminal', command: null, user: true },
    ])
  })
})

describe('other review fixes', () => {
  it('a command that takes no key rows is refused with INVALID_ARGUMENT (review M4)', async () => {
    const f = fakeShell([])
    const e = await failsWith(f.commands.set({ key: 'f1', command: 'keybindings.set' }), 'INVALID_ARGUMENT')
    expect(e.message).toContain('keybindings.* commands take structured arguments')
    expect(f.writes).toEqual([])
  })

  it('list refuses an unregistered command id even when a stored row names it (review M5)', async () => {
    const f = fakeShell([{ key: 'f1', command: 'gone.cmd' }])
    const e = await failsWith(f.commands.list({ command: 'gone.cmd' }), 'NOT_FOUND')
    expect(e.args?.candidates).toBeDefined()
  })

  it('an unknown id is echoed JSON-quoted and cut, and its candidates stay bounded (review R3, R5)', async () => {
    const f = fakeShell([])
    const short = await failsWith(f.commands.set({ key: 'f1', command: 'tab.nxt' }), 'NOT_FOUND')
    expect(short.message).toContain('"tab.nxt"')
    const long = await failsWith(f.commands.set({ key: 'f1', command: 'x'.repeat(100_000) }), 'NOT_FOUND')
    expect(long.message.length).toBeLessThan(300)
    expect((long.args?.candidates as string[]).length).toBe(5)
    expect(long.args?.candidates).not.toContain('keybindings.set')
  })

  it('list and reset suggest keybindings.* ids; set does not', async () => {
    const noop = () => {}
    register({ id: 'keybindings.list', title: () => 'list', noKeyRows: 'structured', run: noop })
    register({ id: 'keybindings.reset', title: () => 'reset', noKeyRows: 'structured', run: noop })
    const f = fakeShell([])
    expect((await failsWith(f.commands.list({ command: 'keybindings.lsit' }), 'NOT_FOUND')).args?.candidates).toContain('keybindings.list')
    expect((await failsWith(f.commands.reset({ command: 'keybindings.rset' }), 'NOT_FOUND')).args?.candidates).toContain(
      'keybindings.reset',
    )
    const set = await failsWith(f.commands.set({ key: 'f1', command: 'keybindings.st' }), 'NOT_FOUND')
    expect((set.args?.candidates as string[]).some(id => id.startsWith('keybindings.'))).toBe(false)
  })

  it('caller strings are cut before they are quoted; arrays and objects are named by type and size (review R3)', async () => {
    const f = fakeShell([])
    const area = await failsWith(f.commands.list({ area: 'x'.repeat(100_000) }), 'INVALID_ARGUMENT')
    expect(area.message).toContain(`unknown area "${'x'.repeat(64)}"… (100000 characters)`)
    const objectArea = await failsWith(f.commands.list({ area: { a: 1, b: 'x'.repeat(1000) } }), 'INVALID_ARGUMENT')
    expect(objectArea.message).toContain('unknown area an object with 2 keys')
    const flag = await failsWith(f.commands.list({ changed: Array.from({ length: 1000 }, () => 'x') }), 'INVALID_ARGUMENT')
    expect(flag.message).toContain('(got: an array of 1000)')
    expect((await failsWith(f.commands.set({ key: 'f1', unbind: 'yes' }), 'INVALID_ARGUMENT')).message).toContain('(got: "yes")')
    // Escapes are whole: 64 newlines quote as 64 escape pairs and then the closing quote.
    const escaped = await failsWith(f.commands.set({ key: 'f1', command: '\n'.repeat(1000) }), 'NOT_FOUND')
    expect(escaped.message).toContain(`${JSON.stringify('\n'.repeat(64))}… (1000 characters)`)
    // A cut never splits a surrogate pair.
    const emoji = await failsWith(
      f.commands.reset({ command: `${'a'.repeat(63)}${String.fromCodePoint(0x1f600)}${'b'.repeat(10)}` }),
      'NOT_FOUND',
    )
    expect(emoji.message).toContain(`"${'a'.repeat(63)}"…`)
    for (const e of [area, objectArea, flag, escaped, emoji]) expect(e.message.length).toBeLessThan(500)
  })

  it('a malformed key is echoed cut and escaped (review R3)', async () => {
    const f = fakeShell([])
    const long = await failsWith(f.commands.set({ key: `ctrl+${'x'.repeat(100_000)}`, command: 'tab.next' }), 'INVALID_ARGUMENT')
    expect(long.message).toContain(`malformed key "ctrl+${'x'.repeat(59)}"… (100005 characters)`)
    expect(long.message.length).toBeLessThan(500)
    const controlKey = `ctrl+${String.fromCharCode(1)}`
    const control = await failsWith(f.commands.list({ key: controlKey }), 'INVALID_ARGUMENT')
    expect(control.message).toContain(`malformed key ${JSON.stringify(controlKey)}`)
    expect(control.message).not.toContain(String.fromCharCode(1))
    expect(control.message).toMatch(/e\.g\./)
  })

  it('problems are not narrowed by the list filters', async () => {
    const f = fakeShell([{ key: 'f3', command: 'gone.cmd' }, { key: 'f4', command: 'tab.next' }])
    const answer = await f.commands.list({ key: 'f4', area: 'global' })
    expect(answer.rows).toHaveLength(1)
    expect(answer.problems.map(p => p.index)).toEqual([0])
  })

  it('args with unbind is refused', async () => {
    const f = fakeShell([])
    const e = await failsWith(f.commands.set({ key: 'ctrl+tab', unbind: true, args: { view: 'V' } }), 'INVALID_ARGUMENT')
    expect(e.message).toContain('args goes with command')
  })
})

describe('DEEPER matches the chain areaChain derives (review R4)', () => {
  const FRAME = (inner: string) => '<div data-view-id="V"><div class="engram-slot-frame" data-slot-id="S">' + inner + '</div></div>'
  // One fixture per place an area can sit, each targeting its innermost element (#t).
  const FIXTURES = [
    FRAME('<div data-rich-live data-agent-id="a"><textarea id="t"></textarea></div>'),
    FRAME('<div data-agent-id="a"><div class="xterm"><textarea id="t"></textarea></div></div>'),
    FRAME('<div data-agent-list><input id="t" /></div>'),
    // The tree's row menu and S25's popups sit in the window's top layer, outside their slot.
    '<div data-engram-overlay="1"><button id="t">x</button></div>',
    FRAME('<div data-engram-overlay="1"><input id="t" type="checkbox" /></div>'),
    FRAME('<div data-reference-graph><div id="t" tabindex="0"></div></div>'),
    FRAME('<div data-library-slot="1"><input id="t" /></div>'),
    FRAME('<div data-library-slot="1"><div data-focus-scope="preset-editor"><input id="t" /></div></div>'),
    // The editor's detail card, in the window's top layer.
    '<div data-focus-scope="preset-editor"><button id="t">x</button></div>',
    FRAME('<input id="t" />'),
    '<div data-window-label="main"><input id="t" /></div>',
  ]

  it('every area listed deeper appears before it in some chain, and no other', () => {
    const derived = new Map<AreaValue, Set<AreaValue>>()
    for (const markup of FIXTURES) {
      document.body.innerHTML = markup
      const chain = areaChain(document.getElementById('t')).map(l => l.area)
      chain.forEach((outer, j) => {
        const set = derived.get(outer) ?? new Set<AreaValue>()
        chain.slice(0, j).forEach(inner => set.add(inner))
        derived.set(outer, set)
      })
    }
    document.body.innerHTML = ''
    for (const [area, deeper] of Object.entries(DEEPER) as [AreaValue, readonly AreaValue[]][]) {
      expect([...(derived.get(area) ?? [])].sort(), area).toEqual([...deeper].sort())
    }
  })
})

describe('bus exposure', () => {
  it('the bridge offers the three commands and answers a keybindings.list envelope from the shell snapshot', async () => {
    vi.resetModules()
    const registry = await import('./registry')
    registry.__resetRegistryForTest()
    await import('./keybindingsCommands')
    const { installViewCommandBridge, offeredCommands } = await import('./viewCommandBridge')
    const offered = offeredCommands()
    expect(offered.map(c => c.name).sort()).toEqual(['keybindings.list', 'keybindings.reset', 'keybindings.set'])
    expect(offered.find(c => c.name === 'keybindings.list')?.help.effect).toBe('read')
    expect(offered.find(c => c.name === 'keybindings.set')?.help.required).toEqual(['key'])
    for (const name of ['keybindings.list', 'keybindings.set', 'keybindings.reset']) {
      expect(registry.getCommand(name)?.noKeyRows, name).toMatch(/cannot be bound to a key/)
    }

    const snap: Snap = {
      rev: 4,
      file: 'ok',
      bindings: [{ key: 'f1', command: 'keybindings.list' }, { key: 'ctrl+r', command: null, area: 'terminal' }],
    }
    invokeMock.mockImplementation(async cmd => (cmd === 'keybindings_get' ? snap : undefined))
    installViewCommandBridge()
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('report_view_commands', expect.anything()))
    bridgeListeners.get('command:request')?.({ payload: { request_id: 'r1', name: 'keybindings.list', args: { changed: true } } })
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('report_command_outcome', expect.anything()))
    const outcome = invokeMock.mock.calls.find(([cmd]) => cmd === 'report_command_outcome')?.[1] as Record<string, unknown>
    expect(outcome.error).toBeNull()
    expect(outcome.ok).toMatchObject({
      rev: 4,
      rows: [{ key: 'ctrl+r', area: 'terminal', command: null, user: true }],
      // review M4: a file row naming a keybindings.* command is a problem, not a key.
      problems: [{ index: 0, reason: 'not_bindable' }],
    })
  })
})
