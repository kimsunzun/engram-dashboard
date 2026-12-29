// The webview's client of the shell's preset draft store (`src-tauri/src/commands/preset_drafts.rs`; its rules are the module head of
//   `src-tauri/src/preset_drafts/mod.rs`): the invokes and the events, behind one seam (`DraftIpc`) a test replaces.
// Screen only — these are not bus commands, so the LLM cannot see, save or discard a person's draft (G52). Every invoke rejects with
//   the shell's `DraftRefusal {code, message}`; `draftRefusalCode` reads its code.
// `preset-draft:updated` and `drafts:quit-held` are sent to one window (`emit_to`): they are heard with this window's label as the
//   target, since a listener without one also hears what is sent to other windows. `drafts:changed` and `drafts:unwritten` go to
//   every window.
// ADR-0525 · ADR-0522

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import type { ApplyMapAnswer } from '../../src-tauri/bindings/ApplyMapAnswer'
import type { DraftList } from '../../src-tauri/bindings/DraftList'
import type { DraftNotice } from '../../src-tauri/bindings/DraftNotice'
import type { DraftsChanged } from '../../src-tauri/bindings/DraftsChanged'
import type { DraftSnapshot } from '../../src-tauri/bindings/DraftSnapshot'
import type { DraftsUnwritten } from '../../src-tauri/bindings/DraftsUnwritten'
import type { ForgetAnswer } from '../../src-tauri/bindings/ForgetAnswer'
import type { MapNotice } from '../../src-tauri/bindings/MapNotice'
import type { MapRow } from '../../src-tauri/bindings/MapRow'
import type { QuitHeld } from '../../src-tauri/bindings/QuitHeld'
import type { RefreshAnswer } from '../../src-tauri/bindings/RefreshAnswer'
import type { RevertAnswer } from '../../src-tauri/bindings/RevertAnswer'
import type { SaveAnswer } from '../../src-tauri/bindings/SaveAnswer'
import type { SaveOutcome } from '../../src-tauri/bindings/SaveOutcome'

export type {
  ApplyMapAnswer,
  DraftList,
  DraftNotice,
  DraftsChanged,
  DraftSnapshot,
  DraftsUnwritten,
  MapNotice,
  MapRow,
  QuitHeld,
  RefreshAnswer,
  RevertAnswer,
  SaveAnswer,
  SaveOutcome,
}

export const EVT_DRAFT_UPDATED = 'preset-draft:updated'
export const EVT_DRAFTS_CHANGED = 'drafts:changed'
export const EVT_DRAFTS_UNWRITTEN = 'drafts:unwritten'
export const EVT_DRAFTS_QUIT_HELD = 'drafts:quit-held'

/** The shell no longer holds the key (forgotten or moved meanwhile) — open it again and re-read. */
export const DRAFT_GONE = 'draft-gone'

/** A draft's lists as the store keeps them — the `preset.save` wire shape `presetDraft.entryArgs` builds. */
export type WireLists = Record<string, unknown>

/** A structural reply's rows for `draft_apply_map`. */
export interface DraftMap {
  mapping: MapRow[]
  /** The reply's `detached` paths. */
  removed: string[]
  /** The preset files the reply rewrote. */
  written: string[]
  /** What the reply's `done` items put into the trash: a deleted item, an overwrite's old destination. */
  trashed: string[]
}

/** The contact point with Tauri — tests plug in a fake. `listen` resolves to the registration's release. */
export interface DraftIpc {
  invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T>
  listen(event: string, handler: (payload: unknown) => void): Promise<() => void>
}

const ADDRESSED = new Set([EVT_DRAFT_UPDATED, EVT_DRAFTS_QUIT_HELD])

// Async, so a failure outside Tauri (no window to name) rejects rather than throws into the caller.
const tauriIpc: DraftIpc = {
  invoke: async <T>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args),
  listen: async (event, handler) =>
    ADDRESSED.has(event)
      ? listen<unknown>(event, e => handler(e.payload), { target: getCurrentWindow().label })
      : listen<unknown>(event, e => handler(e.payload)),
}

let ipc: DraftIpc = tauriIpc

/** Tests only: route every call through `fake`; `null` = Tauri again. */
export function setDraftIpcForTest(fake: DraftIpc | null): void {
  ipc = fake ?? tauriIpc
}

/** The refusal's code (`DraftRefusal.code`); `null` = not a draft refusal (a transport failure). */
export function draftRefusalCode(e: unknown): string | null {
  return e !== null && typeof e === 'object' && typeof (e as { code?: unknown }).code === 'string' ? (e as { code: string }).code : null
}

/** A refusal or failure as one line of text. */
export function draftFailureText(e: unknown): string {
  if (e !== null && typeof e === 'object' && typeof (e as { message?: unknown }).message === 'string') return (e as { message: string }).message
  return String(e)
}

/** The draft commands. Tauri maps the camelCase argument names to the shell's snake_case parameters. */
export const presetDrafts = {
  /** Registers one view of this window and answers the entry; an absent key is created not loaded (`current: null`). */
  open: (daemonId: string, path: string) => ipc.invoke<DraftSnapshot>('draft_open', { daemonId, path }),
  /** What the view read: `seenRev` = the entry `rev` it held when the read started. */
  refresh: (daemonId: string, path: string, seenRev: number, file: { lists: WireLists; rev: string }) =>
    ipc.invoke<RefreshAnswer>('draft_refresh', { daemonId, path, seenRev, file }),
  /** Answers the entry `rev` of the write. */
  write: (daemonId: string, path: string, current: WireLists) => ipc.invoke<number>('draft_write', { daemonId, path, current }),
  /** One view of this window goes. */
  close: (daemonId: string, path: string) => ipc.invoke<void>('draft_close', { daemonId, path }),
  save: (daemonId: string, path: string) => ipc.invoke<SaveAnswer>('draft_save', { daemonId, path }),
  revert: (daemonId: string, path: string) => ipc.invoke<RevertAnswer>('draft_revert', { daemonId, path }),
  saveAll: (daemonId: string) => ipc.invoke<SaveAnswer[]>('draft_save_all', { daemonId }),
  discardAll: (daemonId: string) => ipc.invoke<RevertAnswer[]>('draft_discard_all', { daemonId }),
  applyMap: (daemonId: string, map: DraftMap) => ipc.invoke<ApplyMapAnswer>('draft_apply_map', { daemonId, ...map }),
  forget: (daemonId: string, paths: string[]) => ipc.invoke<ForgetAnswer>('draft_forget', { daemonId, paths }),
  /** The dirty drafts of the daemon, by path. */
  list: (daemonId: string) => ipc.invoke<DraftList>('draft_list', { daemonId }),
  /** The quit hold in force — read when main mounts, since a window built by the hold misses its event. */
  quitHeld: () => ipc.invoke<QuitHeld | null>('draft_quit_held'),
  /** [Cancel] of hold `hold`; `true` only for the hold in force. */
  quitCancel: (hold: number) => ipc.invoke<boolean>('draft_quit_cancel', { hold }),
  listen: (event: string, handler: (payload: unknown) => void) => ipc.listen(event, handler),
}
