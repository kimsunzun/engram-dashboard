// The agent target's rows from its daemon reads (`agent.presets` · `agent.launchBlocks`), as pure functions: which launch-check
//   rows are about the agent itself, which rows a codex terminal agent leaves out (SD19), which rows the agent does not load on
//   purpose (SD24), and a folder entry's mark from its stat in `folders`. Nothing here judges a file — every verdict is the
//   daemon's; the dim compares a row's harness tag with the agent's harness as spelled, and a settings row's field names
//   (`preset.get` `fields`) with it ignoring ASCII case, as the daemon's `settings_check_for` does (no daemon field says which
//   rows an agent leaves out — step 7 hand-over).

import type { AgentPresetsOk, LaunchNoticeRow, ProblemRow } from '../../api/busTypes'
import { t } from '../../i18n'
import { launchNoticeText } from '../../lib/launchText'
import { type DraftEntry, type DraftLists, type DraftSection } from './presetDraft'
import { folderItem, rowKey } from './presetProblems'

type AgentFolderRow = AgentPresetsOk['folders'][number]

/**
 * The Default slot's preset — the plain first row of the Presets area when `default_preset` is on (PRD SD36): the daemon's
 * `DEFAULT_PRESET_PATH`, the shipped file's path in the built-in mount (ADR-0520 decision 2).
 */
export const BUILT_IN_DEFAULT = 'built-in/presets/default.yaml'

/**
 * The root an agent target names its rows under: none. A problem row's `via` starts at an attached preset, which is a row of the
 * Presets area — unlike a preset target, where `via` starts at the editor's own preset (`presetProblems` `targetsOf`).
 */
export const AGENT_ROOT = ''

/** The kind tags of the two launch-check rows about the agent, not a library file (agent `launch.rs`). */
const WORKING_FOLDER_PREFIX = 'working-folder:'
const COMMAND_LINE_PREFIX = 'command-line:'

/** A working-folder row of the launch check — it points at the Working folder area. */
export function isWorkingFolderRow(row: ProblemRow): boolean {
  return row.item?.startsWith(WORKING_FOLDER_PREFIX) === true
}

/** A launch-check row about the agent itself (its working folder or its command line) — names no row of the Presets area. */
export function isAgentLevelRow(row: ProblemRow): boolean {
  return isWorkingFolderRow(row) || row.item?.startsWith(COMMAND_LINE_PREFIX) === true
}

/**
 * The agent-level rows of `agent.launchBlocks` — the problem list's lines `agent.presets` does not carry (its rows are the
 * resolution's; the working-folder and command-line checks run only in the launch check).
 */
export function agentLevelRows(reasons: readonly ProblemRow[]): ProblemRow[] {
  return reasons.filter(isAgentLevelRow)
}

/** The notice codes of what a codex terminal agent leaves out (agent `launch.rs` — ADR-0337 · ADR-0341). */
const CODEX_TERMINAL_OMITTED = 'codex-terminal-omitted'
const CODEX_TERMINAL_FOLDER_OMITTED = 'codex-terminal-folder-omitted'

/** The codex terminal omission notices of `agent.presets` `notices` — one ⚠ problem line each (SD19). */
export function omissionNotices(notices: readonly LaunchNoticeRow[]): LaunchNoticeRow[] {
  return notices.filter(n => n.code === CODEX_TERMINAL_OMITTED || n.code === CODEX_TERMINAL_FOLDER_OMITTED)
}

function strings(args: unknown, key: string): string[] {
  const v = (args as Record<string, unknown> | null)?.[key]
  return Array.isArray(v) ? v.filter((s): s is string => typeof s === 'string') : []
}

/**
 * The omission notice about an entry, worded (SD19). `codex-terminal-omitted` names instructions by library path and skills by
 * library path too (`skill_paths`, beside their names — ADR-0503 d4); `codex-terminal-folder-omitted` names one folder entry by
 * path.
 */
export function omissionOf(notices: readonly LaunchNoticeRow[]): (section: DraftSection, entry: DraftEntry) => string | null {
  const instructions = new Map<string, string>()
  const skills = new Map<string, string>()
  const folders = new Map<string, string>()
  for (const notice of omissionNotices(notices)) {
    const text = launchNoticeText(notice)
    // harness-word-gate-begin omission-branch
    if (notice.code === CODEX_TERMINAL_OMITTED) {
      // harness-word-gate-end omission-branch
      for (const path of strings(notice.args, 'instructions')) instructions.set(path, text)
      for (const path of strings(notice.args, 'skill_paths')) skills.set(path, text)
    } else {
      const folder = (notice.args as Record<string, unknown> | null)?.folder
      if (typeof folder === 'string') folders.set(folder, text)
    }
  }
  return (section, entry) => {
    switch (section) {
      case 'instructions':
        return instructions.get(entry.path) ?? null
      case 'skills':
        return skills.get(entry.path) ?? null
      case 'folders':
        return folders.get(entry.path) ?? null
      default:
        return null
    }
  }
}

/**
 * Why a row is not loaded for an agent of `backend` on purpose (SD24) — it is tagged for another backend, or it is a settings file
 * with fields only for other backends (ADR-0503 d5); `null` = it is loaded.
 */
export function exclusionReason(entry: DraftEntry, backend: string): string | null {
  if (entry.backend != null && entry.backend !== backend) {
    return t('agentPresets.dimOtherBackend', { backend: entry.backend, agent: backend })
  }
  // The daemon matches a field to a backend word ignoring ASCII case only (agent `settings_check_for`).
  const asciiLower = (s: string) => s.replace(/[A-Z]/g, c => c.toLowerCase())
  const word = asciiLower(backend)
  if (entry.fields != null && entry.fields.length > 0 && !entry.fields.some(field => asciiLower(field) === word)) {
    return t('agentPresets.dimSettingsOtherBackend', { backends: entry.fields.join(', '), agent: backend })
  }
  return null
}

/**
 * A mark for each folder entry whose stat in `folders` failed and that no problem row names — keyed as its row (`via` starts at
 * the attached preset). A missing folder is skipped by a launch (⚠), one it cannot read blocks it (⛔ — ADR-0387).
 */
export function folderStatusMarks(folders: readonly AgentFolderRow[], named: ReadonlyMap<string, unknown>): Map<string, ProblemRow[]> {
  const marks = new Map<string, ProblemRow[]>()
  for (const folder of folders) {
    const item = folderItem(folder.path)
    const key = rowKey(folder.via, item)
    if (named.has(key) || marks.has(key)) continue
    const base = { item, via: [...folder.via], line: folder.line }
    if (folder.status === 'missing' || folder.status === 'not_a_directory') {
      marks.set(key, [{ ...base, kind: 'missing', code: 'folder-not-found', args: { why: folder.status } }])
    } else if (folder.status === 'unreadable') {
      marks.set(key, [{ ...base, kind: 'broken', code: 'folder-unreadable', args: { why: folder.status_why ?? null } }])
    }
  }
  return marks
}

/** A row key of the Presets area: the preset rows it sits under, then its own path (`EditorRows` `keyOf`). */
function entryKey(section: DraftSection, chain: readonly string[], path: string): string {
  return rowKey(chain, section === 'folders' ? folderItem(path) : path)
}

/** A preset's own lists in the order the daemon's expansion takes them after its nested presets (resolve.rs `own_lists`). */
const OWN_SECTIONS = ['instructions', 'settings', 'skills', 'hooks', 'folders'] as const satisfies readonly DraftSection[]

/**
 * The rows the omission notices name, by row key, with the notice line — walked from the Presets area's rows (`top`) through each
 * preset's lists (`lists` — `undefined` = not read yet, its rows not walked), so a collapsed preset row can carry their ⚠ (SD37) and
 * a same-named skill no preset of this agent reaches is never marked. An intended exclusion (`exclusionReason`) is skipped: it is
 * dimmed only (SD24). `reached` = every preset the walk reached, in walk order — the ones to read.
 * The walk is the daemon's expansion (asset-library `resolve.rs` `Walk::expand`): nested presets first, depth first, then the
 * preset's own lists; a preset or an item reached again stays at its first place, so each preset is walked once (a diamond of
 * shared presets costs one visit each, not one per path) and only the row at an item's first place is marked.
 */
export function omissionKeys(
  top: readonly string[],
  lists: (path: string) => DraftLists | undefined,
  omission: (section: DraftSection, entry: DraftEntry) => string | null,
  backend: string,
): { keys: Map<string, string>; reached: string[] } {
  const keys = new Map<string, string>()
  const reached: string[] = []
  const seenPresets = new Set<string>()
  const seenItems = new Set<string>()
  const enter = (preset: string, chain: string[]) => {
    // Also the cycle stop: a preset in its own chain was entered before (a cycle is the daemon's problem row).
    if (seenPresets.has(preset)) return null
    seenPresets.add(preset)
    reached.push(preset)
    return { chain, read: lists(preset), next: 0 }
  }
  for (const root of top) {
    const first = enter(root, [root])
    // An explicit stack, as the daemon's: a long chain of nested presets would overflow the call stack.
    const stack = first === null ? [] : [first]
    while (stack.length > 0) {
      const frame = stack[stack.length - 1]
      const nested = frame.read?.presets[frame.next]
      if (nested !== undefined) {
        frame.next += 1
        const inner = enter(nested.path, [...frame.chain, nested.path])
        if (inner !== null) stack.push(inner)
        continue
      }
      stack.pop()
      if (frame.read === undefined) continue
      for (const section of OWN_SECTIONS) {
        for (const entry of frame.read[section]) {
          // Not loaded for this backend: the daemon skips it without taking its place.
          if (exclusionReason(entry, backend) !== null) continue
          const item = `${section}\n${entryKey(section, [], entry.path)}`
          if (seenItems.has(item)) continue
          seenItems.add(item)
          const text = omission(section, entry)
          if (text !== null) keys.set(entryKey(section, frame.chain, entry.path), text)
        }
      }
    }
  }
  return { keys, reached }
}
