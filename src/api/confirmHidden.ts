// The set of confirmations hidden by "Do not ask me again" — one shell settings key (`confirm.hidden`, `Kind::IdSet` in
//   `src-tauri/src/settings/registry.rs`) read and written through `settingsClient`, the same settings service as the LLM's bus
//   `settings.set` / `settings.reset confirm.hidden`. Its value is a comma-separated id list; "" = none hidden.
// ★A value not received yet hides nothing★ (`isConfirmHidden` false), and adding an id to it is refused rather than overwriting the
//   set with that id alone.
// ADR-0493

import { settingsClient, type SetOutcome, type SettingsClient } from './settingsClient'

// ADR-0493: the key and its "" = none hidden are the shell's.
export const CONFIRM_HIDDEN_KEY = 'confirm.hidden'

/** The ids the shell accepts in the set — the same list as the key's `Kind::IdSet` in `registry.rs` (pinned by `confirmHidden.test.ts`). */
export const CONFIRM_IDS = ['detach-default', 'mount-remove'] as const
export type ConfirmId = (typeof CONFIRM_IDS)[number]

function idsOf(value: string): string[] {
  return value
    .split(',')
    .map(id => id.trim())
    .filter(id => id !== '')
}

/** `true` when `id` is in the hidden set this window has received. */
export function isConfirmHidden(id: ConfirmId, client: SettingsClient = settingsClient): boolean {
  const value = client.get(CONFIRM_HIDDEN_KEY)
  return value !== undefined && idsOf(value).includes(id)
}

/** Adds `id` to the hidden set; rejects with the shell's error string, or when the set has not been received yet (head). */
export function hideConfirm(id: ConfirmId, client: SettingsClient = settingsClient): Promise<SetOutcome> {
  const value = client.get(CONFIRM_HIDDEN_KEY)
  if (value === undefined) return Promise.reject(new Error(`${CONFIRM_HIDDEN_KEY} not received yet`))
  const ids = idsOf(value)
  if (!ids.includes(id)) ids.push(id)
  // Known limit: the set is read here and written whole, so two windows hiding different ids at once can lose one — the shell
  //   normalises the value but does not merge it.
  return client.set(CONFIRM_HIDDEN_KEY, ids.join(','))
}
