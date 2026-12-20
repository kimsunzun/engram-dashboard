// The library screen's one invoke onto the shell's command table (`library_screen_command`, `src-tauri/src/commands/library_view.rs`):
//   it runs the very handler the bus command of the same name reaches, so a click and an LLM call are one path (ADR-0081 decision 3) —
//   the LLM sends these names over the bus. The shell refuses any name outside its list (`SCREEN_COMMANDS` in
//   `src-tauri/src/layout/library_view.rs`), and a refusal is the bus command's `{code, message, retry, args?}`.
// ADR-0428

import { invoke } from '@tauri-apps/api/core'

import { BusCommandError } from './agentClient'

/** A list column the library sorts by; `null` in a write = the default order (folders first, then name). */
export type LibrarySortColumn = 'kind' | 'name' | 'location'

/** The shell table commands the library screen sends, with the arguments it gives and the answer fields it reads. */
export interface LibraryScreenCommands {
  'libraryView.navigate': { args: { number: number; folder: string | null }; ok: unknown }
  'libraryView.back': { args: { number: number }; ok: { moved: boolean } }
  'libraryView.forward': { args: { number: number }; ok: { moved: boolean } }
  'libraryView.select': { args: { number: number; paths: string[]; kinds: string[] }; ok: unknown }
  /**
   * The editor's lock (ADR-0524): `locked` takes the preset the editor shows (refused `INVALID_ARGUMENT` `nothing-to-lock` when it shows
   * none); an unlock with `path` holds only while the lock still names `path`.
   */
  'libraryView.setLock': { args: { number: number; locked: boolean; path?: string }; ok: unknown }
  'libraryView.setLayout': {
    args: {
      number: number
      widths?: number[]
      /** `'none'` clears the column — an absent or `null` field keeps it. */
      sort_column?: LibrarySortColumn | 'none'
      sort_descending?: boolean
      filter?: string[]
      expanded?: string[]
      show_builtin?: boolean
    }
    ok: unknown
  }
  'libraryView.setCollapse': { args: { id: string; open: boolean }; ok: unknown }
  'libraryView.open': { args: { number: number; view_id: string; slot_id: string }; ok: { reused: boolean } }
  /** `number` omitted = the shell's find-and-focus: the library slot focused or touched last, else the first number not open, opened. */
  'libraryView.reveal': { args: { number?: number; path: string }; ok: { number: number } }
  /**
   * `agent` = an agent id — the shell takes no agent name on this path (no daemon resolves it). `ReferenceGraph` = bring the graph
   * viewer forward (`showInReferenceGraph`), `slot_id` given = exactly that viewer (ADR-0503 d8). `Library` with `prefer_unlocked` = a
   * library area whose editor is not locked first (ADR-0524 — the "N unsaved" list). Answer `slot_id` = the area shown, null when none
   * was found; `layout` = that tab's rows (a library row names its `library` number).
   */
  'slot.focusLast': {
    args:
      | { kind: 'AgentPresets'; agent: string }
      | { kind: 'ReferenceGraph'; slot_id?: string }
      | { kind: 'Library'; prefer_unlocked: true }
    ok: { found: boolean; slot_id?: string | null; layout?: { slot_id: string | null; library: number | null }[] }
  }
  /**
   * One more agent preset slot for `agent` (an agent id, as `slot.focusLast`) in the first empty area of main's visible tab — the
   * agent tree's "Presets…". Refused `CONFLICT` when no area is empty or no UI is open.
   */
  'agentPresets.open': {
    args: { agent: string }
    ok: { window: string; window_id: string; view_id: string; slot_id: string; pending: boolean; layout: unknown }
  }
  /** Folds (`collapsed` = true) or opens one agent preset area — one set shared by every agent preset slot. */
  'agentPresets.setCollapse': {
    args: { area: 'WorkingFolder' | 'Presets'; collapsed: boolean }
    ok: { working_folder: boolean; presets: boolean }
  }
}

/**
 * Shows the agent preset slot of `agentId` (an agent id, not a name) focused or touched last, in any window — the agent links of
 * the library screens. Resolves whether one was open (`false` = none; nothing changed).
 */
export async function focusLast(agentId: string): Promise<boolean> {
  return (await runLibraryScreenCommand('slot.focusLast', { kind: 'AgentPresets', agent: agentId })).found
}

/** Runs one of the library screen's shell commands. A shell refusal rejects as a `BusCommandError`; an invoke that never reached the table, as an `Error`. */
export async function runLibraryScreenCommand<N extends keyof LibraryScreenCommands>(
  name: N,
  args: LibraryScreenCommands[N]['args'],
): Promise<LibraryScreenCommands[N]['ok']> {
  try {
    return await invoke<LibraryScreenCommands[N]['ok']>('library_screen_command', { name, args })
  } catch (e) {
    if (e !== null && typeof e === 'object' && 'code' in e) throw new BusCommandError(e as Record<string, unknown>)
    throw e instanceof Error ? e : new Error(`library_screen_command ${name}: ${String(e)}`)
  }
}
