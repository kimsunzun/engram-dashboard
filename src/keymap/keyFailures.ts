// The command-failure bands of this window (failure-reporting rule a) — of key runs and of clicks (`commands/dispatch.ts`): one band per
//   key and command, or per command without a key — a later failure of the same pair, a repeat included, replaces its text instead of
//   adding a band.

import { getCommand } from '../commands/registry'
import { t } from '../i18n'
import { showFailures, type FailureBand } from '../store/failureBandStore'

export interface KeyFailure {
  /** Stable per key and command. */
  id: string
  /** Key label (`Ctrl+Tab`) — not translated; `null` = no key ran it (a click). */
  key: string | null
  commandId: string
  /** The error's text; `null` = no answer came, so the command may have been applied (`isNoAnswer`); with `done` what it left undone. */
  message: string | null
  /** The command went through for this (an item's name, or several); absent = it failed or its answer was lost. */
  done?: string
}

let failures: readonly KeyFailure[] = []

function sentence({ key, commandId, message, done }: KeyFailure): string {
  const command = getCommand(commandId)?.title() ?? commandId
  if (done !== undefined && message !== null) return t('commandFailure.left', { command, item: done, left: message })
  if (message === null) return key === null ? t('commandFailure.mayFinish', { command }) : t('keybindings.keyRunMayFinish', { key, command })
  return key === null
    ? t('commandFailure.failed', { command, error: message })
    : t('keybindings.keyRunFailed', { key, command, error: message })
}

const bandOf = (f: KeyFailure): FailureBand => ({
  id: f.id,
  severity: f.message === null || f.done !== undefined ? 'warning' : 'danger',
  role: 'alert',
  words: () => sentence(f),
  // What was left undone has a line per file.
  lines: true,
  dismissLabel: () => (f.key === null ? t('commandFailure.dismiss') : t('keybindings.dismissKeyRunFailed')),
  dismiss: () => set(failures.filter(x => x.id !== f.id)),
  mark: { 'data-key-failure': f.commandId },
})

function set(next: readonly KeyFailure[]): void {
  failures = next
  showFailures('command', next.map(bandOf))
}

/** Shows (or updates) the band for this key and command. Its callers are `commands/dispatch.ts`'s — they log the failure too. */
export function reportKeyFailure(f: Omit<KeyFailure, 'id'>): void {
  const id = `${f.key ?? ''}\n${f.commandId}`
  const entry: KeyFailure = { id, ...f }
  const i = failures.findIndex(x => x.id === id)
  set(i < 0 ? [...failures, entry] : failures.map((x, j) => (j === i ? entry : x)))
}

/** The link stands for another daemon: what these runs came to is about the one that was left. */
// ADR-0554
export function clearKeyFailures(): void {
  set([])
}

/** Test only. */
export function keyFailures(): readonly KeyFailure[] {
  return failures
}

/** Test only. */
export const __resetKeyFailuresForTest = clearKeyFailures
