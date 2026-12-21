// Attaches the shell's keybindings file (`shell\config\keybindings.json`) to this window — holds the last applied snapshot and passes
//   newer ones to subscribers (the keymap, the file band). The only write is the shell command `keybindings_write`.
// ★Apply rule = whole snapshot, only when its `rev` is newer★ — source of truth is the `KeybindingsSnapshot` doc
//   (`src-tauri/bindings/KeybindingsSnapshot.ts`); notices, the boot pull and write answers all go through the same `apply`. Twin of
//   `settingsClient.ts` (ADR-0265), cut at the same IPC seam so tests plug in a fake (ADR-0012).
// ADR-0529: no file watcher — a hand edit reaches this window only after the shell reloads it (next start, or a write's byte check).

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import type { KeybindingsEntry } from '../../src-tauri/bindings/KeybindingsEntry'
import type { KeybindingsFile } from '../../src-tauri/bindings/KeybindingsFile'
import type { KeybindingsSnapshot } from '../../src-tauri/bindings/KeybindingsSnapshot'
import type { KeybindingsWriteError } from '../../src-tauri/bindings/KeybindingsWriteError'
import type { KeybindingsWritten } from '../../src-tauri/bindings/KeybindingsWritten'
import { retryAsync, RetryCancelledError } from '../util/retryInvoke'
import type { SettingsIpc } from './settingsClient'

export type { KeybindingsEntry, KeybindingsFile, KeybindingsSnapshot, KeybindingsWriteError, KeybindingsWritten }

const EVT_KEYBINDINGS_CHANGED = 'keybindings:changed'
const CMD_GET = 'keybindings_get'
const CMD_WRITE = 'keybindings_write'

/** The contact point with Tauri — the same shape as the settings client's. */
export type KeybindingsIpc = SettingsIpc

export type KeybindingsListener = (snapshot: KeybindingsSnapshot) => void

export interface KeybindingsClient {
  /** The snapshot applied to this window — `null` until the first one arrives. */
  snapshot(): KeybindingsSnapshot | null
  /** Called with the current snapshot on subscribing (if any), then with each newer one. Returns = unsubscribe. */
  subscribe(listener: KeybindingsListener): () => void
  /**
   * `keybindings_write` — the answer's snapshot is applied by the same rule before it resolves. A refusal rejects with the shell's
   * typed error ([`KeybindingsWriteError`]) as is.
   */
  write(expectedRev: number, rows: KeybindingsEntry[]): Promise<KeybindingsWritten>
  /**
   * `keybindings_get` now, applied by the same rule — resolves the snapshot this window holds afterwards (a newer one a notice already
   * applied wins). A payload of another shape rejects.
   */
  pull(): Promise<KeybindingsSnapshot>
  /** Subscribe to notices → boot pull. Once per window. Returns = disposer. */
  install(): () => void
}

const FILE_STATES: readonly KeybindingsFile[] = ['ok', 'missing', 'newer', 'unusable', 'oversized', 'unreadable']

/** `null` if the payload shape differs from the contract — a safety net so a wrong shape never replaces the applied rows. */
function snapshotOf(raw: unknown): KeybindingsSnapshot | null {
  if (raw === null || typeof raw !== 'object') return null
  const { rev, file, bindings } = raw as { rev?: unknown; file?: unknown; bindings?: unknown }
  if (typeof rev !== 'number' || !FILE_STATES.includes(file as KeybindingsFile) || !Array.isArray(bindings)) return null
  return { rev, file: file as KeybindingsFile, bindings }
}

export function createKeybindingsClient(ipc: KeybindingsIpc): KeybindingsClient {
  let applied: KeybindingsSnapshot | null = null
  const listeners = new Set<KeybindingsListener>()

  function notify(listener: KeybindingsListener, snap: KeybindingsSnapshot): void {
    try {
      listener(snap)
    } catch (e) {
      console.error('[keybindings] a subscriber threw:', e)
    }
  }

  function apply(snap: KeybindingsSnapshot): void {
    if (applied !== null && snap.rev <= applied.rev) return
    applied = snap
    for (const listener of [...listeners]) notify(listener, snap)
  }

  function applyRaw(raw: unknown, where: string): void {
    const snap = snapshotOf(raw)
    if (!snap) {
      console.warn(`[keybindings] ${where}: the shape differs from the contract — dropped`, raw)
      return
    }
    apply(snap)
  }

  return {
    snapshot: () => applied,

    subscribe(listener) {
      listeners.add(listener)
      if (applied !== null) notify(listener, applied)
      return () => {
        listeners.delete(listener)
      }
    },

    // The answer is painted by the same rule — the shell only logs a notice emit failure, so a lost notice leaves the writing window
    //   correct; an answer older than a notice already applied changes nothing.
    async write(expectedRev, rows) {
      const written = await ipc.invoke<KeybindingsWritten>(CMD_WRITE, { expectedRev, rows })
      applyRaw(written.snapshot, CMD_WRITE)
      return written
    },

    async pull() {
      const snap = snapshotOf(await ipc.invoke<unknown>(CMD_GET))
      if (!snap) throw new Error(`[keybindings] ${CMD_GET}: the shape differs from the contract`)
      apply(snap)
      return applied ?? snap
    },

    install() {
      let disposed = false
      let unlisten: (() => void) | undefined

      void (async () => {
        // ★Pull **after** the subscription registration finishes★ (same clause as `settingsClient.ts`): reversed, a notice arriving
        //   before registration never reaches this window and a late answer may be older than it.
        try {
          const off = await retryAsync(
            () =>
              ipc.listen(EVT_KEYBINDINGS_CHANGED, payload => {
                if (disposed) return
                applyRaw(payload, EVT_KEYBINDINGS_CHANGED)
              }),
            {
              isCancelled: () => disposed,
              onRetry: (err, attempt) => {
                console.warn(`[keybindings] retrying the ${EVT_KEYBINDINGS_CHANGED} subscription #${attempt}:`, err)
              },
            },
          )
          if (disposed) {
            off()
            return
          }
          unlisten = off
        } catch (e) {
          if (e instanceof RetryCancelledError) return
          console.error(
            `[keybindings] subscribing to ${EVT_KEYBINDINGS_CHANGED} failed — this window will not receive later keybinding changes:`,
            e,
          )
        }

        try {
          const answer = await retryAsync(() => ipc.invoke<unknown>(CMD_GET), {
            isCancelled: () => disposed,
            onRetry: (err, attempt) => {
              console.warn(`[keybindings] retrying ${CMD_GET} #${attempt}:`, err)
            },
          })
          if (disposed) return
          applyRaw(answer, CMD_GET)
        } catch (e) {
          if (e instanceof RetryCancelledError) return
          // Until a snapshot arrives only the default rows apply.
          console.error(`[keybindings] ${CMD_GET} finally failed:`, e)
        }
      })()

      return () => {
        disposed = true
        unlisten?.()
        unlisten = undefined
      }
    },
  }
}

// ★Do not pass `target`★ — the shell sends this notice to every webview in one envelope.
const tauriIpc: KeybindingsIpc = {
  listen: (event, handler) => listen<unknown>(event, e => handler(e.payload)),
  invoke: <T>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args),
}

/** One per window — `main.tsx` installs it. */
export const keybindingsClient: KeybindingsClient = createKeybindingsClient(tauriIpc)
