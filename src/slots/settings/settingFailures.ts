// The bands of this window about settings that could not be saved, or got no answer (failure-reporting rule a): one per setting, a later failure of the
//   same one in its place. `useSettingSend` reports every control's here and says what stays at the control.
// ★A band is a notice only★: its ✕ and its time never touch the control's own record of the failure (`SettingSender.problem`), which the switch "Connect
//   with other PCs" reads to hold itself back.
// ADR-0598

import type { ReactNode } from 'react'

import { t } from '../../i18n'
import { showFailures, type FailureBand } from '../../store/failureBandStore'

/** VS Code's time for an error notice (`notificationsToasts.ts`). */
export const SETTING_FAILURE_HIDE_MS = 15_000

/** A setting as its band names it. */
export interface BandSetting {
  /** The same wherever the setting is shown in this window. */
  id: string
  /** The words of its row. */
  name(): string
  /** Who keeps it: a phone that is given another PC drops what the old one could not save. */
  keptBy: 'daemon' | 'shell'
}

export interface SettingFailure {
  setting: BandSetting
  /** No answer came: it may have been saved. */
  noAnswer: boolean
  /** The band's text, asked at each draw (ADR-0373). */
  words(): ReactNode
}

let failures: readonly (SettingFailure & { key: number })[] = []
let lastKey = 0

function set(next: typeof failures): void {
  failures = next
  showFailures('setting', next.map(bandOf))
}

const bandOf = ({ key, setting, noAnswer, words }: (typeof failures)[number]): FailureBand => ({
  // A new one for each failure, so that its time starts anew and it is announced.
  id: String(key),
  ...(noAnswer ? { severity: 'warning', role: 'status' } : { severity: 'danger', role: 'alert' }),
  words,
  dismissLabel: () => t('settings.dismissFailed'),
  hideAfter: SETTING_FAILURE_HIDE_MS,
  dismiss: () => drop(key),
  mark: { 'data-setting-failure': setting.id },
})

function drop(key: number): void {
  if (failures.some(failure => failure.key === key)) set(failures.filter(failure => failure.key !== key))
}

/** Shows the band of `failure`; the returned function takes this one away, not a later one of the same setting. */
export function reportSettingFailure(failure: SettingFailure): () => void {
  const entry = { ...failure, key: ++lastKey }
  const at = failures.findIndex(({ setting }) => setting.id === failure.setting.id)
  set(at < 0 ? [...failures, entry] : failures.map((shown, i) => (i === at ? entry : shown)))
  return () => drop(entry.key)
}

/** A newer value of the setting is on its way, from whichever page. */
export function clearSettingFailure(id: string): void {
  if (failures.some(({ setting }) => setting.id === id)) set(failures.filter(({ setting }) => setting.id !== id))
}

/** The link stands for another daemon: what the one that was left could not save is no news any more. */
// ADR-0554
export function clearDaemonSettingFailures(): void {
  if (failures.some(({ setting }) => setting.keptBy === 'daemon')) set(failures.filter(({ setting }) => setting.keptBy !== 'daemon'))
}

/** Test only. */
export function settingFailures(): readonly SettingFailure[] {
  return failures
}

/** Test only. */
export function __resetSettingFailuresForTest(): void {
  set([])
}
