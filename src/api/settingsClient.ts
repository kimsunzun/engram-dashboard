// Attaches the shell settings (`shell\config\settings.json`) to the screen — holds the last applied value and `rev` per key and passes changed values to subscribers (e.g. the chat style applier). The only writes are the shell commands `settings_set`/`settings_reset`/`settings_hide_confirm`.
// ★Apply rule = `rev` per key★ — source of truth is the `SettingsSnapshot` doc (`src-tauri/src/settings/mod.rs`); notices · the boot pull · write answers all go through the same `apply`.
// ★`set`/`reset` before the shell `setup` opens writes are rejected with an error string★ — this module does not write during boot; the rejection comes back through the caller's promise.
// ADR-0265

import type { ResetOutcome } from '../../src-tauri/bindings/ResetOutcome'
import type { SetOutcome } from '../../src-tauri/bindings/SetOutcome'
import { listenThen, readRetried, shellIpc, type ShellIpc } from './shellMirror'

export type { ResetOutcome, SetOutcome }

const EVT_SETTINGS_CHANGED = 'settings:changed'
const CMD_GET = 'settings_get'
const CMD_SET = 'settings_set'
const CMD_RESET = 'settings_reset'
const CMD_HIDE_CONFIRM = 'settings_hide_confirm'

export type SettingsIpc = ShellIpc

export interface SettingChange {
  key: string
  /** The value the shell normalized — the default value arrives as the default string (an empty value meaning delete never comes). */
  value: string
}

export type SettingsListener = (changes: readonly SettingChange[]) => void

export interface SettingsClient {
  /** The value applied to this window — `undefined` for a key not yet received. */
  get(key: string): string | undefined
  /**
   * On subscribing, receives all values applied so far once (not called if none), then only keys whose value changed. Returns = unsubscribe.
   */
  subscribe(listener: SettingsListener): () => void
  /** A rejection (unknown key · format · writes not open · disk failure) rejects with the shell's error string. */
  set(key: string, value: string): Promise<SetOutcome>
  /** `key` = an exact key or a prefix ending in `.`. A rejection is the same as `set`. */
  reset(key: string): Promise<ResetOutcome>
  /** Adds one id to `confirm.hidden` in the shell (`confirmHidden.ts`). A rejection is the same as `set`. */
  hideConfirm(id: string): Promise<SetOutcome>
  /** Subscribe to notices → boot pull. Once per window. Returns = disposer. */
  install(): () => void
}

/** `null` if the payload shape differs from the contract — the shell exports it as a type so it should not break, and this is a safety net so the screen is not painted with a wrong value if it does. */
function snapshotOf(raw: unknown): { rev: number; items: SettingChange[] } | null {
  if (raw === null || typeof raw !== 'object') return null
  const { rev, items } = raw as { rev?: unknown; items?: unknown }
  if (typeof rev !== 'number' || !Array.isArray(items)) return null
  const clean: SettingChange[] = []
  for (const item of items as unknown[]) {
    const { key, value } = (item ?? {}) as { key?: unknown; value?: unknown }
    if (typeof key === 'string' && typeof value === 'string') clean.push({ key, value })
  }
  return { rev, items: clean }
}

export function createSettingsClient(ipc: SettingsIpc): SettingsClient {
  const applied = new Map<string, { value: string; rev: number }>()
  const listeners = new Set<SettingsListener>()

  function notify(listener: SettingsListener, changes: readonly SettingChange[]): void {
    try {
      listener(changes)
    } catch (e) {
      console.error('[settings] a subscriber threw:', e)
    }
  }

  function apply(rev: number, items: readonly SettingChange[]): void {
    const changes: SettingChange[] = []
    for (const { key, value } of items) {
      const prev = applied.get(key)
      if (prev !== undefined && rev <= prev.rev) continue
      applied.set(key, { value, rev })
      if (prev?.value !== value) changes.push({ key, value })
    }
    if (changes.length === 0) return
    for (const listener of [...listeners]) notify(listener, changes)
  }

  function applyRaw(raw: unknown, where: string): void {
    const snap = snapshotOf(raw)
    if (!snap) {
      console.warn(`[settings] ${where}: the shape differs from the contract — dropped`, raw)
      return
    }
    apply(snap.rev, snap.items)
  }

  return {
    get: key => applied.get(key)?.value,

    subscribe(listener) {
      listeners.add(listener)
      const current = [...applied].map(([key, { value }]) => ({ key, value }))
      if (current.length > 0) notify(listener, current)
      return () => {
        listeners.delete(listener)
      }
    },

    // Paint the answer by the same rule — the shell only logs a notice emit failure, so a lost notice leaves the writing window correct. ★Paint `changed:false` too★: its value is the shell's current value and its `rev` the current number, so it corrects a window that missed an earlier notice; it cannot overwrite a newer notice (`rev` per key).
    async set(key, value) {
      const outcome = await ipc.invoke<SetOutcome>(CMD_SET, { key, value })
      apply(outcome.rev, [{ key: outcome.key, value: outcome.value }])
      return outcome
    },

    // Painted like `set`'s answer.
    async hideConfirm(id) {
      const outcome = await ipc.invoke<SetOutcome>(CMD_HIDE_CONFIRM, { id })
      apply(outcome.rev, [{ key: outcome.key, value: outcome.value }])
      return outcome
    },

    // Only keys that actually changed (`changed`) carry a value in the answer — a key already default (a key only in `reset`) has none and cannot be painted.
    async reset(key) {
      const outcome = await ipc.invoke<ResetOutcome>(CMD_RESET, { key })
      apply(outcome.rev, outcome.changed)
      return outcome
    },

    install: () =>
      listenThen(
        {
          tag: 'settings',
          event: EVT_SETTINGS_CHANGED,
          listen: ipc.listen,
          onEvent: payload => applyRaw(payload, EVT_SETTINGS_CHANGED),
          deaf: 'this window will not receive later settings changes',
        },
        (_listening, isCancelled) =>
          readRetried({
            tag: 'settings',
            cmd: CMD_GET,
            read: () => ipc.invoke<unknown>(CMD_GET),
            onAnswer: answer => applyRaw(answer, CMD_GET),
            // A notice carries only changed keys, so the others stay at the screen's fallback (e.g. `--chat-*` in `theme.css`) until they change.
            unread: 'each key stays unknown until it changes',
            isCancelled,
          }),
      ),
  }
}

/** One per window — `main.tsx` installs it. */
export const settingsClient: SettingsClient = createSettingsClient(shellIpc)
