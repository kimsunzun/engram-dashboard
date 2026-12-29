// ADR-0528: the LLM's keybinding commands — `keybindings.list`, `keybindings.set`, `keybindings.reset` — are registry commands with
//   `help`, so the view-command bridge offers them on the bus and one host window answers each envelope — only while a window is loaded.
//   The frontend judges every row and computes shadows, deeper rows and warnings; the shell only stores the file
//   (`api/keybindingsClient.ts`, `keybindings_get` / `keybindings_write`).
// ADR-0527: a write sends a `keep` entry for every stored row it does not claim, so unknown fields, unusable rows and rows at other
//   (key, area) pairs are written back as stored, in order. Only a `set`'s canonical pair and a `reset`'s matches are removed.
// Every write goes through `keybindings_write`, a no-op as a confirmation. A refusal decided from the rows is answered only after a
//   confirmation write at that snapshot's `rev` succeeds, and a refusal for the file's state is the shell's answer to a write, so no
//   answer comes from a window copy that misses a hand edit: on `stale` the intent is recomputed once on a pull, and a second `stale`
//   is CONFLICT.

import {
  keybindingsClient,
  type KeybindingsClient,
  type KeybindingsEntry,
  type KeybindingsSnapshot,
  type KeybindingsWriteError,
  type KeybindingsWritten,
} from '../api/keybindingsClient'
import { t } from '../i18n'
import { AREA, AREA_VALUES, matchArea, type AreaValue } from '../keymap/areas'
import { canonicalKey, KEY_EXAMPLE, KEY_FORM, MAX_QUOTED } from '../keymap/keyString'
import {
  defaultKeyRows,
  indexRows,
  isPlainObject,
  judgeUserRows,
  missingArguments,
  quoteValue,
  readRowArea,
  readRowKey,
  rowPairId,
  type KeyRow,
  type RowIndex,
  type RowProblem,
  type UserRows,
} from '../keymap/rows'
import { CommandFailure, getCommand, list, register, type CommandArgs, type CommandArgSchema } from './registry'

/** The shell's keybindings file as these commands need it — the window's client, cut here so tests plug in a fake. */
export type KeybindingsStore = Pick<KeybindingsClient, 'snapshot' | 'write' | 'pull'>

const LIST = 'keybindings.list'
const SET = 'keybindings.set'
const RESET = 'keybindings.reset'

const MAX_CANDIDATES = 5

const NO_KEY_ROWS = 'keybindings.* commands take structured arguments from the LLM and cannot be bound to a key'

// ADR-0526: the areas that can sit deeper than each area in a chain (so their rows for a key come first there), as `areaChain`
//   derives them from the area table's markers and the text-input rule (`keymap/areas.ts`) — the test compares the two.
export const DEEPER: Readonly<Record<AreaValue, readonly AreaValue[]>> = {
  global: AREA_VALUES.filter(a => a !== AREA.global),
  slot: [
    AREA.agentlist,
    AREA.chat,
    AREA.terminal,
    AREA.referenceGraph,
    AREA.libraryScreen,
    AREA.presetEditor,
    AREA.popup,
    AREA.textInput,
    'chat > textInput',
    'agentlist > textInput',
  ],
  agentlist: [AREA.textInput, 'agentlist > textInput'],
  chat: [AREA.textInput, 'chat > textInput'],
  tabbar: [AREA.textInput, 'tabbar > textInput'],
  popup: [AREA.textInput],
  textInput: ['chat > textInput', 'tabbar > textInput', 'agentlist > textInput'],
  terminal: [],
  referenceGraph: [],
  libraryScreen: [AREA.presetEditor, AREA.textInput],
  presetEditor: [AREA.textInput],
  'chat > textInput': [],
  'tabbar > textInput': [],
  'agentlist > textInput': [],
}

/** Areas whose keys reach a terminal (its chain is `terminal → slot → global`). */
const TERMINAL_REACH: readonly AreaValue[] = [AREA.global, AREA.slot, AREA.terminal]
/** Areas that always give `agentId` (`chainTargetArgs`). */
const AGENT_AREAS: readonly AreaValue[] = [AREA.chat, AREA.terminal, 'chat > textInput']

// ADR-0505 decision 4: TUI key families (the S68 focus report §3 table) — a warning, never a refusal.
const TUI_KEY = /^(?:(?:ctrl|alt)\+[a-z]|escape|tab|shift\+tab|enter|f[234]|f[789])$/
/** One key that types a character: no ctrl/alt/meta, then a letter, digit, punctuation or space. */
const CHARACTER_KEY = /^(?:shift\+)?(?:[a-z0-9=\-[\]\\;',./\x60]|space)$/

// ── Arguments ────────────────────────────────────────────────────────────────────────────────────────────────────────────

function invalid(id: string, message: string, args: Record<string, unknown> | null = null): CommandFailure {
  return new CommandFailure('INVALID_ARGUMENT', `[${id}] ${message}`, args)
}

function parseKey(id: string, raw: unknown): string | undefined {
  if (raw === undefined || raw === null) return undefined
  if (typeof raw !== 'string') throw invalid(id, `key must be a string — ${KEY_EXAMPLE}`)
  const parsed = canonicalKey(raw)
  if (!parsed.ok) throw invalid(id, parsed.message)
  return parsed.key
}

function parseArea(id: string, raw: unknown): AreaValue | undefined {
  if (raw === undefined || raw === null) return undefined
  const area = matchArea(raw)
  if (area === undefined) {
    throw invalid(
      id,
      `unknown area ${quoteValue(raw)} — one of ${AREA_VALUES.join(', ')} (letter case ignored), e.g. "terminal" or "chat > textInput"`,
      { candidates: [...AREA_VALUES] },
    )
  }
  return area
}

function parseFlag(id: string, name: string, raw: unknown): boolean {
  if (raw === undefined || raw === null) return false
  if (typeof raw !== 'boolean') throw invalid(id, `${name} must be true or false (got: ${quoteValue(raw)})`)
  return raw
}

function parseCommandId(id: string, raw: unknown, example: string): string | undefined {
  if (raw === undefined || raw === null) return undefined
  if (typeof raw !== 'string' || raw.length === 0) throw invalid(id, `command must be a command id, ${example}`)
  return raw
}

/** `command` as a filter: `null` is how a row says unbound, so it is neither "not given" nor a filter (`args.ts`). */
function parseCommandFilter(id: string, raw: unknown, example: string, instead: string): string | undefined {
  if (raw === null) throw invalid(id, `command null marks an unbound key in a row, it is no filter — ${instead}`)
  return parseCommandId(id, raw, example)
}

function editDistance(a: string, b: string): number {
  let prev = Array.from({ length: b.length + 1 }, (_, j) => j)
  for (let i = 1; i <= a.length; i++) {
    const cur = [i]
    for (let j = 1; j <= b.length; j++) {
      cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1))
    }
    prev = cur
  }
  return prev[b.length]
}

/**
 * Up to five registered ids closest to `wanted` first (llm-command-conventions §1-3). `keyRowsOnly` (`set`) leaves out the ids a
 * key row cannot name; `list` and `reset` take those as filters.
 */
function closeCommandIds(wanted: string, keyRowsOnly: boolean): string[] {
  // Compared only as far as it is quoted, which bounds the edit distance work.
  const probe = wanted.slice(0, MAX_QUOTED).toLowerCase()
  return list()
    .filter(cmd => !cmd.humanOnly && !(keyRowsOnly && getCommand(cmd.id)?.noKeyRows))
    .map(cmd => ({ id: cmd.id, d: editDistance(probe, cmd.id.toLowerCase()) }))
    .sort((x, y) => x.d - y.d || x.id.localeCompare(y.id))
    .slice(0, MAX_CANDIDATES)
    .map(c => c.id)
}

function unknownCommand(id: string, command: string): CommandFailure {
  const candidates = closeCommandIds(command, id === SET)
  return new CommandFailure('NOT_FOUND', `[${id}] unknown command ${quoteValue(command)} — close ids: ${candidates.join(', ')}`, {
    candidates,
  })
}

// ── Rows ─────────────────────────────────────────────────────────────────────────────────────────────────────────────────

/** The parts of a stored row each read on its own — a part that cannot be read is `undefined`. */
interface RowParts {
  key?: string
  area?: AreaValue
  command?: unknown
  /** `rowPairId` when both key and area can be read. */
  pair?: string
}

function partsOf(raw: unknown): RowParts {
  if (!isPlainObject(raw)) return {}
  const parsed = readRowKey(raw)
  const key = parsed?.ok ? parsed.key : undefined
  const area = readRowArea(raw)
  return { key, area, command: raw.command, ...(key !== undefined && area !== undefined ? { pair: rowPairId(area, key) } : {}) }
}

function jsonEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true
  if (Array.isArray(a) || Array.isArray(b)) {
    return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((v, i) => jsonEqual(v, b[i]))
  }
  if (!isPlainObject(a) || !isPlainObject(b)) return false
  const ka = Object.keys(a)
  return ka.length === Object.keys(b).length && ka.every(k => Object.prototype.hasOwnProperty.call(b, k) && jsonEqual(a[k], b[k]))
}

/** The rows the keymap applies for one snapshot, with lookups by (area, key). */
interface Keymap {
  user: UserRows
  index: RowIndex
  defaults: RowIndex
}

function keymapOf(bindings: readonly unknown[]): Keymap {
  const user = judgeUserRows(bindings)
  return { user, index: indexRows([...defaultKeyRows(), ...user.rows]), defaults: indexRows(defaultKeyRows()) }
}

/** The latest row at (area, key) — the one a list shows; older rows there are shadowed. */
function topRow(map: Keymap, area: AreaValue, key: string): KeyRow | undefined {
  return map.index.rowsFor(area, key)[0]
}

/** The default command a user row at (area, key) hides; `null` when no default row there names one. */
function shadowedDefault(map: Keymap, area: AreaValue, key: string): string | null {
  return map.defaults.rowsFor(area, key)[0]?.command ?? null
}

interface Decider {
  row: KeyRow
  /** Its command has a `when`, so the key can fall through it to older rows and outer areas. */
  conditional: boolean
}

// ADR-0527 decision 4: an unknown command is skipped and a false `when` falls through — so in one area only an unbind row or a
//   command without `when` is sure to decide; the rows that may decide are the latest ones down to the first such row.
function deciders(map: Keymap, area: AreaValue, key: string): Decider[] {
  const out: Decider[] = []
  for (const row of map.index.rowsFor(area, key)) {
    if (row.command === null) {
      out.push({ row, conditional: false })
      break
    }
    const cmd = getCommand(row.command)
    if (cmd === undefined) continue
    out.push({ row, conditional: cmd.when !== undefined })
    if (cmd.when === undefined) break
  }
  return out
}

/** The row that always decides `key` in `area` when reached, if any. */
function sureDecider(map: Keymap, area: AreaValue, key: string): KeyRow | undefined {
  return deciders(map, area, key).find(d => !d.conditional)?.row
}

export interface RowView {
  key: string
  area: AreaValue
  command: string | null
  args?: CommandArgs
  user: boolean
}

function viewOf(row: KeyRow): RowView {
  return { key: row.key, area: row.area, command: row.command, ...(row.args ? { args: row.args } : {}), user: row.user }
}

export interface DeeperRow extends RowView {
  /** Present when the row's command has a `when` — it wins only while that holds. */
  conditional?: true
}

function deeperView(d: Decider): DeeperRow {
  return { ...viewOf(d.row), ...(d.conditional ? { conditional: true as const } : {}) }
}

/** The rows for `key` in areas that come before `area` where focus is in them. */
function deeperRows(map: Keymap, area: AreaValue, key: string): DeeperRow[] {
  return DEEPER[area].flatMap(a => deciders(map, a, key).map(deeperView))
}

// ── Writing ──────────────────────────────────────────────────────────────────────────────────────────────────────────────

interface WritePlan<T> {
  entries: KeybindingsEntry[]
  answer: T
}

/** A refusal decided from the rows — answered only after the shell confirms the snapshot it was decided on. */
class RowRefusal extends Error {
  readonly failure: CommandFailure

  constructor(failure: CommandFailure) {
    super(failure.message)
    this.failure = failure
  }
}

function isWriteError(e: unknown): e is KeybindingsWriteError {
  return isPlainObject(e) && typeof e.kind === 'string' && typeof e.message === 'string'
}

// The file states are CONFLICT (the caller can act on them); a malformed write list is a defect here and disk failures are INTERNAL.
function writeFailure(id: string, kind: KeybindingsWriteError['kind'], detail: string): Error {
  switch (kind) {
    case 'stale':
      return new CommandFailure(
        'CONFLICT',
        `[${id}] keybindings.json changed while this call ran (another window or a hand edit), twice in a row; nothing was written — call again`,
      )
    case 'newer':
      return new CommandFailure(
        'CONFLICT',
        `[${id}] keybindings.json was written by a newer version of the app (file state newer); not overwritten — retrying gives the same result until that file changes`,
      )
    case 'unreadable':
      return new CommandFailure(
        'CONFLICT',
        `[${id}] could not read keybindings.json right now (file state unreadable), so nothing was written. It is usually a brief lock; try again shortly${detail ? `: ${detail}` : ''}`,
      )
    case 'oversized':
      return new CommandFailure(
        'CONFLICT',
        `[${id}] keybindings.json is over the size cap (file state oversized); it is never overwritten — shrink or remove the file by hand`,
      )
    case 'oversized_proposal':
      return new CommandFailure(
        'CONFLICT',
        `[${id}] the rows would exceed the keybindings.json size cap; nothing was written — remove rows with keybindings.reset first`,
      )
    default:
      return new Error(`[${id}] keybindings.json was not written (${kind}): ${detail}`)
  }
}

/** Every row of `snap` kept in order (none for `missing` and `unusable`) — the shell writes nothing after its disk check. */
function confirmation(snap: KeybindingsSnapshot): KeybindingsEntry[] {
  return snap.bindings.map((_, keep) => ({ keep }))
}

// ADR-0529: `keybindings_get` never re-reads the file, so only a write — a confirmation for a refusal — lets the shell find a hand
//   edit; the stale retry then recomputes on it instead of overwriting it.
/**
 * Computes `plan` and writes it. A `RowRefusal` from `plan` is answered only after a confirmation write at that snapshot's `rev`
 * succeeds; the shell's refusal of the file wins over it. On `stale`, pulls once and recomputes the same intent on the new rows — a
 * success or another refusal; a second `stale` is CONFLICT.
 */
async function writePlanned<T>(
  store: KeybindingsStore,
  id: string,
  plan: (snap: KeybindingsSnapshot) => WritePlan<T>,
): Promise<{ answer: T; written: KeybindingsWritten }> {
  let snap = store.snapshot() ?? (await store.pull())
  for (let stales = 0; ; stales++) {
    let planned: WritePlan<T> | RowRefusal
    try {
      planned = plan(snap)
    } catch (e) {
      if (!(e instanceof RowRefusal)) throw e
      planned = e
    }
    let written: KeybindingsWritten
    try {
      written = await store.write(snap.rev, planned instanceof RowRefusal ? confirmation(snap) : planned.entries)
    } catch (e) {
      if (!isWriteError(e)) throw e
      if (e.kind !== 'stale' || stales > 0) throw writeFailure(id, e.kind, e.message)
      snap = await store.pull()
      continue
    }
    if (planned instanceof RowRefusal) throw planned.failure
    return { answer: planned.answer, written }
  }
}

function recoveryOf(written: KeybindingsWritten): { recovery?: KeybindingsWritten['recovery'] } {
  return written.recovery ? { recovery: written.recovery } : {}
}

// ── keybindings.list ─────────────────────────────────────────────────────────────────────────────────────────────────────

export interface ListedRow extends RowView {
  /** User rows only: the default command this row hides at its (key, area), `null` when it hides none. */
  shadows?: string | null
}

export interface ListAnswer {
  rev: number
  file: KeybindingsSnapshot['file']
  rows: ListedRow[]
  problems: RowProblem[]
}

/** A list `command` filter: an exact id, or a prefix ending with a dot (the `settings.get` key rule). */
function namesCommand(filter: string, id: string | null | undefined): boolean {
  return typeof id === 'string' && (filter.endsWith('.') ? id.startsWith(filter) : id === filter)
}

async function listKeybindings(store: KeybindingsStore, args: CommandArgs | undefined): Promise<ListAnswer> {
  const area = parseArea(LIST, args?.area)
  const key = parseKey(LIST, args?.key)
  const command = parseCommandFilter(
    LIST,
    args?.command,
    'or a prefix ending with a dot, e.g. "tab.next" or "tab."',
    'leave command out and read the rows whose command is null',
  )
  const changedOnly = parseFlag(LIST, 'changed', args?.changed)

  // Only `reset` accepts an id that is not registered (to remove rows naming it); a list filter names a registered command.
  if (command !== undefined && !command.endsWith('.') && getCommand(command) === undefined) throw unknownCommand(LIST, command)

  const snap = store.snapshot() ?? (await store.pull())
  const map = keymapOf(snap.bindings)

  const rows: ListedRow[] = []
  const seen = new Set<string>()
  for (const candidate of [...defaultKeyRows(), ...map.user.rows]) {
    const pair = rowPairId(candidate.area, candidate.key)
    if (seen.has(pair)) continue
    seen.add(pair)
    const row = topRow(map, candidate.area, candidate.key)
    if (row === undefined) continue
    const shadows = row.user ? shadowedDefault(map, row.area, row.key) : undefined
    if (area !== undefined && row.area !== area) continue
    if (key !== undefined && row.key !== key) continue
    if (changedOnly && !row.user) continue
    if (command !== undefined && !namesCommand(command, row.command) && !namesCommand(command, shadows)) continue
    rows.push({ ...viewOf(row), ...(row.user ? { shadows } : {}) })
  }
  return { rev: snap.rev, file: snap.file, rows, problems: map.user.problems }
}

// ── keybindings.set ──────────────────────────────────────────────────────────────────────────────────────────────────────

interface SetIntent {
  key: string
  /** `null` = unbind. */
  command: string | null
  area?: AreaValue
  args?: CommandArgs
}

export interface SetAnswer {
  rev: number
  changed: boolean
  row: { key: string; command: string | null; area: AreaValue; args?: CommandArgs }
  shadows: string | null
  deeper: DeeperRow[]
  warnings: string[]
  recovery?: KeybindingsWritten['recovery']
}

const SET_EXAMPLE = 'e.g. --key ctrl+shift+y --command tab.next, or --key ctrl+r --unbind true --area terminal'

function parseSetIntent(args: CommandArgs | undefined): SetIntent {
  const key = parseKey(SET, args?.key)
  if (key === undefined) throw invalid(SET, `key is required — ${KEY_EXAMPLE}`)
  const command = parseCommandId(SET, args?.command, SET_EXAMPLE)
  const unbind = parseFlag(SET, 'unbind', args?.unbind)
  if ((command !== undefined) === unbind) {
    throw invalid(SET, `give exactly one of command (a command id) or unbind true — ${SET_EXAMPLE}`)
  }
  const area = parseArea(SET, args?.area)
  const rowArgs = args?.args ?? undefined
  if (rowArgs !== undefined && !isPlainObject(rowArgs)) {
    throw invalid(SET, `args must be a JSON object of the command's arguments, e.g. {"view":"<tab id>"}`)
  }
  if (rowArgs !== undefined && unbind) throw invalid(SET, 'args goes with command, not with unbind')

  if (command !== undefined) {
    const cmd = getCommand(command)
    if (cmd === undefined) throw unknownCommand(SET, command)
    // ADR-0528 decision 4 · ADR-0394: a key row never runs a human-only command.
    if (cmd.humanOnly) {
      throw new CommandFailure('CONFLICT', `[${SET}] '${command}' cannot be bound to a key — it runs only from a person's own action: ${cmd.humanOnly}`)
    }
    if (cmd.noKeyRows) throw invalid(SET, `${cmd.noKeyRows} (got '${command}')`)
    const missing = missingArguments(command, rowArgs)
    if (missing.length > 0) {
      const example = JSON.stringify(Object.fromEntries(missing.map(name => [name, `<${name}>`])))
      throw invalid(
        SET,
        `'${command}' needs ${missing.join(', ')}, which a key press cannot supply — give ${missing.length > 1 ? 'them' : 'it'} in args, e.g. --args '${example}'`,
        { missing },
      )
    }
  }
  return { key, command: command ?? null, ...(area ? { area } : {}), ...(rowArgs ? { args: rowArgs } : {}) }
}

/** The one area where `key` is bound now — the area an unbind without area takes. */
function unbindArea(map: Keymap, key: string): AreaValue {
  const bound = AREA_VALUES.filter(area => {
    const row = map.index.rowsFor(area, key).find(r => r.command === null || getCommand(r.command) !== undefined)
    return row !== undefined && row.command !== null
  })
  if (bound.length === 1) return bound[0]
  if (bound.length === 0) {
    throw new RowRefusal(
      new CommandFailure(
        'NOT_FOUND',
        `[${SET}] ${key} is bound in no area, so there is nothing to unbind — to keep it for terminals, name the area: --area terminal`,
      ),
    )
  }
  throw new RowRefusal(
    new CommandFailure('CONFLICT', `[${SET}] ${key} is bound in several areas (${bound.join(', ')}) — name one with --area`, {
      candidates: bound,
    }),
  )
}

function setWarnings(map: Keymap, row: SetAnswer['row']): string[] {
  if (row.command === null) return []
  const warnings: string[] = []
  const terminalDecides = row.area !== AREA.terminal && sureDecider(map, AREA.terminal, row.key) !== undefined
  if (TERMINAL_REACH.includes(row.area) && TUI_KEY.test(row.key) && !terminalDecides) {
    warnings.push(
      `terminals no longer receive ${row.key} where this row applies (terminal programs use it) — to give it back to terminals: keybindings.set --key ${row.key} --unbind true --area terminal`,
    )
  }
  if (CHARACTER_KEY.test(row.key)) {
    warnings.push(`text inputs and terminals where this row applies no longer type the character of ${row.key} — it runs ${row.command} instead`)
  }
  const cmd = getCommand(row.command)
  const required = cmd?.help?.required ?? cmd?.requires ?? []
  const givesAgent = row.args !== undefined && Object.prototype.hasOwnProperty.call(row.args, 'agentId')
  if (required.includes('agentId') && !givesAgent && !AGENT_AREAS.includes(row.area)) {
    warnings.push(`${row.command} needs agentId, which only focus in a chat or a terminal gives — the key works only with focus there (or give agentId in args)`)
  }
  return warnings
}

function planSet(intent: SetIntent, snap: KeybindingsSnapshot): WritePlan<Omit<SetAnswer, 'rev' | 'recovery'>> {
  const map = keymapOf(snap.bindings)
  const area = intent.area ?? (intent.command === null ? unbindArea(map, intent.key) : AREA.global)
  const row: SetAnswer['row'] = { key: intent.key, command: intent.command, area, ...(intent.args ? { args: intent.args } : {}) }
  const pair = rowPairId(area, row.key)

  // ADR-0527 decision 5: one row stays at the canonical pair — a stored row already equal to it is kept as stored (a no-op is a
  //   confirmation); every other row at the pair goes, an unknown-command row included. Other pairs keep their rows and order.
  let kept = -1
  snap.bindings.forEach((raw, i) => {
    if (partsOf(raw).pair === pair && isPlainObject(raw) && raw.command === row.command && jsonEqual(raw.args, row.args)) kept = i
  })
  const entries: KeybindingsEntry[] = []
  snap.bindings.forEach((raw, i) => {
    if (i === kept || partsOf(raw).pair !== pair) entries.push({ keep: i })
  })
  if (kept < 0) entries.push({ row })
  const changed = !(entries.length === snap.bindings.length && entries.every((e, i) => 'keep' in e && e.keep === i))

  return {
    entries,
    answer: {
      changed,
      row,
      shadows: shadowedDefault(map, area, row.key),
      deeper: deeperRows(map, area, row.key),
      warnings: setWarnings(map, row),
    },
  }
}

async function setKeybinding(store: KeybindingsStore, args: CommandArgs | undefined): Promise<SetAnswer> {
  const intent = parseSetIntent(args)
  const { answer, written } = await writePlanned(store, SET, snap => planSet(intent, snap))
  return { rev: written.snapshot.rev, ...answer, ...recoveryOf(written) }
}

// ── keybindings.reset ────────────────────────────────────────────────────────────────────────────────────────────────────

interface ResetFilters {
  key?: string
  area?: AreaValue
  command?: string
  all: boolean
}

export interface ResetAnswer {
  rev: number
  /** The removed rows as they were stored. */
  removed: unknown[]
  /** Default rows in effect again. */
  restored: RowView[]
  /**
   * User rows in deeper areas that can keep a default the filters cover from firing there — kept; reset them by name if meant. A row whose
   * command has a `when` blocks only while that holds and is marked `conditional`.
   */
  stillBlocked: DeeperRow[]
  recovery?: KeybindingsWritten['recovery']
}

function parseResetFilters(args: CommandArgs | undefined): ResetFilters {
  const key = parseKey(RESET, args?.key)
  const area = parseArea(RESET, args?.area)
  const command = parseCommandFilter(
    RESET,
    args?.command,
    'e.g. --command tab.next',
    'to remove unbind rows, name each by its key and area; leave command out for every row the other filters match',
  )
  const all = parseFlag(RESET, 'all', args?.all)
  const filtered = key !== undefined || area !== undefined || command !== undefined
  if (!filtered && !all) {
    throw invalid(RESET, 'give key, area or command to choose rows, or all true for every row — there is no implicit full reset; e.g. --command tab.next')
  }
  if (filtered && all) throw invalid(RESET, 'all true removes every row — give it without key, area or command')
  return { ...(key ? { key } : {}), ...(area ? { area } : {}), ...(command ? { command } : {}), all }
}

function coversDefault(f: ResetFilters, d: KeyRow): boolean {
  if (f.all) return true
  return (f.key === undefined || d.key === f.key) && (f.area === undefined || d.area === f.area) && (f.command === undefined || d.command === f.command)
}

function planReset(f: ResetFilters, snap: KeybindingsSnapshot): WritePlan<Omit<ResetAnswer, 'rev' | 'recovery'>> {
  const before = keymapOf(snap.bindings)
  // A stored row may name an id no longer registered — it is still a reset target; only an id named nowhere is NOT_FOUND.
  if (f.command !== undefined && getCommand(f.command) === undefined) {
    if (!snap.bindings.some(raw => partsOf(raw).command === f.command)) throw new RowRefusal(unknownCommand(RESET, f.command))
  }
  // A command filter also takes the user rows at each of that command's default (key, area) pairs, so unbinding or rebinding its key
  //   is undone too — that needs the row's whole pair.
  const commandPairs = new Set(
    f.command === undefined ? [] : defaultKeyRows().filter(d => d.command === f.command).map(d => rowPairId(d.area, d.key)),
  )
  // Each filter reads its own part of the row: a part that cannot be read fails only the filter given on it.
  const matches = (raw: unknown): boolean => {
    if (f.all) return true
    const parts = partsOf(raw)
    if (f.key !== undefined && parts.key !== f.key) return false
    if (f.area !== undefined && parts.area !== f.area) return false
    if (f.command !== undefined && parts.command !== f.command && !(parts.pair !== undefined && commandPairs.has(parts.pair))) return false
    return true
  }

  const entries: KeybindingsEntry[] = []
  const removed: unknown[] = []
  const left: unknown[] = []
  snap.bindings.forEach((raw, i) => {
    if (matches(raw)) {
      removed.push(raw)
    } else {
      entries.push({ keep: i })
      left.push(raw)
    }
  })

  const after = keymapOf(left)
  const restored: RowView[] = []
  const stillBlocked: DeeperRow[] = []
  const seen = new Set<string>()
  for (const d of defaultKeyRows()) {
    const inEffect = topRow(after, d.area, d.key) === d
    if (inEffect && topRow(before, d.area, d.key) !== d) restored.push(viewOf(d))
    if (!inEffect || !coversDefault(f, d)) continue
    for (const area of DEEPER[d.area]) {
      const pair = rowPairId(area, d.key)
      if (seen.has(pair)) continue
      seen.add(pair)
      stillBlocked.push(...deciders(after, area, d.key).filter(blocker => blocker.row.user).map(deeperView))
    }
  }
  return { entries, answer: { removed, restored, stillBlocked } }
}

async function resetKeybindings(store: KeybindingsStore, args: CommandArgs | undefined): Promise<ResetAnswer> {
  const filters = parseResetFilters(args)
  const { answer, written } = await writePlanned(store, RESET, snap => planReset(filters, snap))
  return { rev: written.snapshot.rev, ...answer, ...recoveryOf(written) }
}

// ── Registration ─────────────────────────────────────────────────────────────────────────────────────────────────────────

export function createKeybindingsCommands(store: KeybindingsStore) {
  return {
    list: (args?: CommandArgs) => listKeybindings(store, args),
    set: (args?: CommandArgs) => setKeybinding(store, args),
    reset: (args?: CommandArgs) => resetKeybindings(store, args),
  }
}

const commands = createKeybindingsCommands(keybindingsClient)

const AREA_DESCRIPTION =
  'Where the key applies (letter case ignored). global = everywhere; a deeper area wins where focus is in it: a text input over its owner (chat > textInput over textInput over chat), content areas over slot, every area over global.'

function areaArg(more = ''): CommandArgSchema {
  return { type: 'string', enum: [...AREA_VALUES], description: more ? `${AREA_DESCRIPTION} ${more}` : AREA_DESCRIPTION }
}

register({
  id: LIST,
  title: () => t('keybindings.listCommand'),
  category: 'keybindings',
  noKeyRows: NO_KEY_ROWS,
  help: {
    summary:
      'Lists the keyboard shortcuts in effect (default rows and the user rows of keybindings.json; a row hidden by a later one at the same key and area is left out) and the file rows not applied. Reply = rev · file (ok, missing, newer, unusable, oversized, unreadable) · rows [{key, area, command (null = unbound), args?, user, shadows? (the default command a user row hides)}] · problems [{index, row, reason, message}].',
    effect: 'read',
    args: {
      area: areaArg(),
      key: { type: 'string', description: 'One key, e.g. ctrl+tab (any case and modifier order).' },
      command: { type: 'string', description: 'A command id (tab.next) or a prefix ending with a dot (tab.). Also matches user rows that hide it.' },
      changed: { type: 'boolean', description: 'true = only the user rows.' },
    },
  },
  run: args => commands.list(args),
})

register({
  id: SET,
  title: () => t('keybindings.setCommand'),
  category: 'keybindings',
  noKeyRows: NO_KEY_ROWS,
  help: {
    summary:
      "Binds a key to a command, or unbinds it (the key then reaches the focused element and outer areas' rows for it do not fire), in one area; saved to keybindings.json and applied in every window at once. Replaces the user rows at that key and area. Reply = rev · changed · row · shadows (the default command it hides there, or null) · deeper (rows for the key in deeper areas, which come first where focus is in them; within an area the first row that applies wins: a row with conditional: true applies only where its command's when holds — otherwise the remaining rows in that area are tried in order, and if none applies the key goes on to the outer areas) · warnings.",
    effect: 'write',
    args: {
      key: { type: 'string', description: `One key: ${KEY_FORM}; ${KEY_EXAMPLE}.` },
      command: { type: 'string', description: 'The command id to run. Not with unbind.' },
      unbind: { type: 'boolean', description: 'true = unbind the key in that area. Not with command.' },
      area: areaArg('Omitted: global for a command; for unbind, the one area where the key is bound now.'),
      args: { type: 'object', description: 'Arguments the command runs with, as a JSON object, e.g. {"view":"<tab id>"}.' },
    },
    required: ['key'],
  },
  run: args => commands.set(args),
})

register({
  id: RESET,
  title: () => t('keybindings.resetCommand'),
  category: 'keybindings',
  noKeyRows: NO_KEY_ROWS,
  help: {
    summary:
      "Removes the user rows matching every given filter so the defaults apply again; all true removes every user row. A command filter also removes the user rows at that command's default keys and areas. Reply = rev · removed (rows as stored) · restored (defaults in effect again) · stillBlocked (user rows in deeper areas that can keep a covered default from firing there — kept; conditional: true = only while that row's command's when holds).",
    effect: 'write',
    args: {
      key: { type: 'string', description: 'One key, e.g. ctrl+tab.' },
      area: areaArg(),
      command: { type: 'string', description: 'A command id, e.g. tab.next.' },
      all: { type: 'boolean', description: 'true = remove every user row. Not with the other filters.' },
    },
  },
  run: args => commands.reset(args),
})
