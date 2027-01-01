// ADR-0608: every time on the screen is worded here, in the UI language, by type and options as Chromium's `TimeFormat` (`ui/base/l10n/time_format.h`; the
//   clock is ours). Pure: a time and the time now in, text out. A screen shows it with `TimeText` (`src/components/ui/TimeText.tsx`), which draws it anew
//   when its words change.

import { t } from '../i18n'
import { perLanguage } from '../i18n/intlLocale'

interface Amount {
  /** `short`: "5m". `long`: "5 minutes". */
  length: 'short' | 'long'
  /** How many units at most, the largest first; the rest is cut. One if not given. */
  units?: 1 | 2
}

/** What a time is, `at` in milliseconds on the same clock as the time now it is worded for. */
export type Time =
  /** How long ago: "5 minutes ago". A time still to come reads as 0 seconds ago. */
  | ({ type: 'elapsed'; at: number } & Amount)
  /** How long until: "in 2h 13m". Minutes, rounded up, and never under one. */
  | ({ type: 'remaining'; at: number } & Amount)
  /** How long since `at`, as a length: "1m 15s"; with `secondsOnly` a plain count, "75s". */
  | ({ type: 'duration'; at: number } & (Amount | { secondsOnly: true }))
  /**
   * The time of day, "14:30". Its date: `otherDay` (if not given) = "10/1 14:30" when it is not today; `full` = always, with the year, in the form of the
   * language; `none` = never. `at` is Unix milliseconds, within what a `Date` can hold.
   */
  | { type: 'clock'; at: number; date?: 'otherDay' | 'full' | 'none' }

const UNITS = [
  { name: 'day', secs: 86_400 },
  { name: 'hour', secs: 3_600 },
  { name: 'minute', secs: 60 },
  { name: 'second', secs: 1 },
] as const

/** The units `secs` is shown in, the largest first. */
function unitsOf(secs: number, count: number) {
  const largest = UNITS.findIndex(unit => secs >= unit.secs)
  const from = largest === -1 ? UNITS.length - 1 : largest
  return UNITS.slice(from, from + count)
}

function unitText(n: number, unit: (typeof UNITS)[number]['name'], length: Amount['length']): string {
  if (length === 'short') return t(`time.${unit}Short`, { n: String(n) })
  return n === 1 ? t(`time.${unit}One`) : t(`time.${unit}Many`, { n: String(n) })
}

function amountText(secs: number, { length, units = 1 }: Amount): string {
  const parts: string[] = []
  let rest = secs
  for (const unit of unitsOf(secs, units)) {
    const n = Math.floor(rest / unit.secs)
    rest -= n * unit.secs
    if (n > 0 || parts.length === 0) parts.push(unitText(n, unit.name, length))
  }
  return parts.length === 2 ? t('time.two', { first: parts[0], second: parts[1] }) : parts[0]
}

/** The smallest unit `secs` is shown in: the words stay until a whole one of it has passed. */
function stepOf(secs: number, { units = 1 }: Amount): number {
  const shown = unitsOf(secs, units)
  return shown[shown.length - 1].secs
}

const secsSince = (at: number, now: number) => Math.max(0, Math.floor((now - at) / 1000))
const wholeMinutesUntil = (at: number, now: number) => Math.max(1, Math.ceil((at - now) / 60_000)) * 60

// ADR-0373: in the locale of the UI language.
const timeOfDay = perLanguage(locale => new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }))
const fullDate = perLanguage(
  locale =>
    new Intl.DateTimeFormat(locale, {
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      hourCycle: 'h23',
    }),
)

// By `Date`'s local getters — in the same time zone as the formatters, so the two do not disagree.
function sameLocalDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate()
}

/** The text of `time` as of `now`. */
export function timeWords(time: Time, now: number): string {
  switch (time.type) {
    case 'elapsed':
      return t('time.elapsed', { time: amountText(secsSince(time.at, now), time) })
    case 'remaining':
      return t('time.remaining', { time: amountText(wholeMinutesUntil(time.at, now), time) })
    case 'duration': {
      const secs = secsSince(time.at, now)
      return 'secondsOnly' in time ? t('time.secondsOnly', { n: String(secs) }) : amountText(secs, time)
    }
    case 'clock': {
      const at = new Date(time.at)
      if (time.date === 'full') return fullDate().format(at)
      const clock = timeOfDay().format(at)
      // ADR-0258: another day is told by its date, not by a weekday.
      if (time.date === 'none' || sameLocalDay(at, new Date(now))) return clock
      return t('time.dateClock', { month: String(at.getMonth() + 1), day: String(at.getDate()), time: clock })
    }
  }
}

/** How long after `now` (milliseconds) `timeWords` may say something else for `time`; `Infinity` = never. */
export function untilNextWords(time: Time, now: number): number {
  switch (time.type) {
    case 'elapsed':
    case 'duration': {
      const secs = secsSince(time.at, now)
      const step = 'secondsOnly' in time ? 1 : stepOf(secs, time)
      return time.at + (Math.floor(secs / step) + 1) * step * 1000 - now
    }
    case 'remaining': {
      const secs = wholeMinutesUntil(time.at, now)
      if (secs === 60) return Infinity
      const step = Math.max(60, stepOf(secs, time))
      return time.at - (Math.floor(secs / step) * step - 60) * 1000 - now
    }
    case 'clock': {
      if (time.date === 'full' || time.date === 'none') return Infinity
      const today = new Date(now)
      return new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1).getTime() - now
    }
  }
}
