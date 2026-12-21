// ADR-0527: the keymap's rows — default rows (code, contributed by owner modules through [`registerDefaultKeybindings`]) and user
//   rows (the shell's keybindings file, read through `api/keybindingsClient.ts`). The frontend alone judges a row (ADR-0528): a file
//   row it cannot use is skipped and reported as a problem, never dropped from the file.

import type { KeybindingsSnapshot } from '../../src-tauri/bindings/KeybindingsSnapshot'
import { getCommand, type CommandArgs } from '../commands/registry'
import { AREA, matchArea, TARGET_ARG_NAMES, type AreaValue } from './areas'
import { canonicalKey, quoteInput, type KeyParse } from './keyString'

export interface KeyRow {
  /** Canonical key string. */
  key: string
  /** Table spelling of the area (an omitted file area = `global`). */
  area: AreaValue
  /** `null` = unbind: the key stops here and reaches the focused element. */
  command: string | null
  args?: CommandArgs
  /** A file row (user) or a default row (code). */
  user: boolean
  /** Precedence: a larger value is later, so it is tried first (user rows after defaults, file order within). */
  order: number
}

export interface DefaultRowInput {
  key: string
  area: AreaValue
  command: string | null
  args?: CommandArgs
}

const defaults: KeyRow[] = []
let defaultsVersion = 0

/** User rows order above every default row. */
const USER_ORDER_BASE = 1_000_000_000

/**
 * The one entry through which owner modules contribute default rows (R2 — the entry a plugin would later use). A row with a
 * malformed key or an unknown area is a code defect: it is logged and skipped (a throw here would blank the window at import).
 */
export function registerDefaultKeybindings(rows: readonly DefaultRowInput[]): void {
  for (const row of rows) {
    const parsed = canonicalKey(row.key)
    if (!parsed.ok || matchArea(row.area) !== row.area) {
      console.error(`[keymap] default row skipped — key '${row.key}', area '${row.area}' is not in the grammar or the area table`)
      continue
    }
    defaults.push({
      key: parsed.key,
      area: row.area,
      command: row.command,
      ...(row.args ? { args: row.args } : {}),
      user: false,
      order: defaults.length,
    })
  }
  defaultsVersion++
}

/** The default rows in declaration order. */
export function defaultKeyRows(): readonly KeyRow[] {
  return defaults
}

/** Test only — clears the default rows. */
export function __resetDefaultKeybindingsForTest(): void {
  defaults.length = 0
  defaultsVersion++
}

export type RowProblemReason =
  | 'not_an_object'
  | 'malformed_key'
  | 'unknown_area'
  | 'bad_command'
  | 'unknown_command'
  | 'human_only'
  | 'not_bindable'
  | 'bad_args'
  | 'missing_arguments'

/** A file row the keymap does not apply — `index` into the file's `bindings`. */
export interface RowProblem {
  index: number
  row: unknown
  reason: RowProblemReason
  message: string
}

export interface UserRows {
  rows: KeyRow[]
  problems: RowProblem[]
}

export function isPlainObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v)
}

/**
 * A value from outside as it goes into a message: a string by [`quoteInput`], an array or object by its type and size, a number,
 * boolean or null as written.
 */
export function quoteValue(raw: unknown): string {
  if (typeof raw === 'string') return quoteInput(raw)
  if (Array.isArray(raw)) return `an array of ${raw.length}`
  if (isPlainObject(raw)) return `an object with ${Object.keys(raw).length} keys`
  return typeof raw === 'number' || typeof raw === 'boolean' || raw === null ? String(raw) : typeof raw
}

/**
 * Argument names `command` cannot run without that neither the row's `args` nor a key press can give — empty for a command that
 * declares none. `agentId` counts as given: it comes from a `chat` or `terminal` focus.
 */
export function missingArguments(commandId: string, args: CommandArgs | undefined): string[] {
  const cmd = getCommand(commandId)
  const required = cmd?.help?.required ?? cmd?.requires ?? []
  // Own keys only: `'constructor' in args` is true for every object.
  return required.filter(
    name => !(TARGET_ARG_NAMES as readonly string[]).includes(name) && !(args && Object.prototype.hasOwnProperty.call(args, name)),
  )
}

/** A file row's key, canonicalized — `null` when it is not a string. */
export function readRowKey(raw: Record<string, unknown>): KeyParse | null {
  return typeof raw.key === 'string' ? canonicalKey(raw.key) : null
}

// ADR-0527: an omitted area is `global` (a VS Code rule without `when`).
/** A file row's area by its table spelling — `undefined` when it is not an area value. */
export function readRowArea(raw: Record<string, unknown>): AreaValue | undefined {
  return raw.area === undefined ? AREA.global : matchArea(raw.area)
}

// ADR-0527 decision 5: rows compare by their canonical (area, key) pair.
/** The lookup id of an (area, key) pair. */
export function rowPairId(area: AreaValue, key: string): string {
  return `${area}\n${key}`
}

function judge(raw: unknown, index: number): KeyRow | RowProblem {
  const problem = (reason: RowProblemReason, message: string): RowProblem => ({ index, row: raw, reason, message })
  if (!isPlainObject(raw)) return problem('not_an_object', 'a row must be an object { key, command, area }')
  const key = readRowKey(raw)
  if (key === null || !key.ok) return problem('malformed_key', key?.message ?? 'key must be a string')
  const area = readRowArea(raw)
  if (area === undefined) return problem('unknown_area', `unknown area ${quoteValue(raw.area)}`)
  const command = raw.command
  if (command !== null && typeof command !== 'string') return problem('bad_command', 'command must be a command id or null')
  if (raw.args !== undefined && !isPlainObject(raw.args)) return problem('bad_args', 'args must be an object')
  const args = raw.args as CommandArgs | undefined
  if (command !== null) {
    const cmd = getCommand(command)
    if (cmd === undefined) return problem('unknown_command', `unknown command ${quoteInput(command)}`)
    // ADR-0528 decision 4 · ADR-0394: a user row never runs a human-only command.
    if (cmd.humanOnly) return problem('human_only', `'${command}' runs only from a person's own action — ${cmd.humanOnly}`)
    if (cmd.noKeyRows) return problem('not_bindable', `'${command}' cannot be bound to a key — ${cmd.noKeyRows}`)
    const missing = missingArguments(command, args)
    if (missing.length > 0) return problem('missing_arguments', `'${command}' needs ${missing.join(', ')} in args`)
  }
  return { key: key.key, area, command, ...(args ? { args } : {}), user: true, order: USER_ORDER_BASE + index }
}

/** Splits the file's rows into the rows the keymap applies and the problems it reports (in file order). */
export function judgeUserRows(bindings: readonly unknown[]): UserRows {
  const rows: KeyRow[] = []
  const problems: RowProblem[] = []
  bindings.forEach((raw, index) => {
    const verdict = judge(raw, index)
    if ('reason' in verdict) problems.push(verdict)
    else rows.push(verdict)
  })
  return { rows, problems }
}

const EMPTY_USER_ROWS: UserRows = { rows: [], problems: [] }
const judged = new WeakMap<KeybindingsSnapshot, UserRows>()

/** The user rows of `snap` as the keymap applies them — judged once per snapshot (the registry is complete by the first one). */
export function userRowsOf(snap: KeybindingsSnapshot | null): UserRows {
  if (snap === null) return EMPTY_USER_ROWS
  let rows = judged.get(snap)
  if (rows === undefined) {
    rows = judgeUserRows(snap.bindings)
    judged.set(snap, rows)
  }
  return rows
}

/** Rows looked up by area and key, latest first. */
export interface RowIndex {
  rowsFor(area: AreaValue, key: string): readonly KeyRow[]
}

export function indexRows(rows: readonly KeyRow[]): RowIndex {
  const map = new Map<string, KeyRow[]>()
  for (const row of rows) {
    const id = rowPairId(row.area, row.key)
    const list = map.get(id)
    if (list) list.push(row)
    else map.set(id, [row])
  }
  for (const list of map.values()) list.sort((a, b) => b.order - a.order)
  return { rowsFor: (area, key) => map.get(rowPairId(area, key)) ?? [] }
}

let cache: { version: number; user: readonly KeyRow[]; index: RowIndex } | null = null

/** The index of the default rows plus `userRows`, rebuilt only when either changed. */
export function keymapIndex(userRows: readonly KeyRow[]): RowIndex {
  if (cache === null || cache.version !== defaultsVersion || cache.user !== userRows) {
    cache = { version: defaultsVersion, user: userRows, index: indexRows([...defaults, ...userRows]) }
  }
  return cache.index
}
