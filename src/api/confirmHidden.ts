// The set of confirmations hidden by "Do not ask me again" — one shell settings key (`confirm.hidden`, `Kind::IdSet` in
//   `src-tauri/src/settings/registry.rs`) read and written through `settingsClient`, the same settings service as the LLM's bus
//   `settings.set` / `settings.reset confirm.hidden`. Its value is a comma-separated id list; "" = none hidden.
// ★A value not received yet hides nothing★ (`isConfirmHidden` false).
// ★An add sends only the id★ (`settings_hide_confirm`): the shell adds it to the set it holds, so this window's copy — possibly
//   behind a tray Quit or another window that added an id — is never written back whole.
// ADR-0493 · T-234, ADR-0513

import { settingsClient, type SetOutcome, type SettingsClient } from './settingsClient'

// ADR-0493: the key and its "" = none hidden are the shell's.
export const CONFIRM_HIDDEN_KEY = 'confirm.hidden'

/** The ids the shell accepts in the set — the same list as the key's `Kind::IdSet` in `registry.rs` (pinned by `confirmHidden.test.ts`).
 *  `app.quit` is the shell's own tray Quit confirmation (`src-tauri/src/pc/tray/quit.rs`). */
export const CONFIRM_IDS = ['agent-stop', 'app.quit', 'detach-default', 'mount-remove', 'terminal-paste'] as const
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

/** Adds `id` to the hidden set in the shell; rejects with the shell's error string. */
export function hideConfirm(id: ConfirmId, client: SettingsClient = settingsClient): Promise<SetOutcome> {
  return client.hideConfirm(id)
}
