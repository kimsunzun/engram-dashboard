// timeWords — the words of every time on the screen (ADR-0608): each type at the borders of its units, in both languages, and when the words change next.

import { afterEach, describe, expect, it, vi } from 'vitest'

import { setLanguage } from '../i18n'
import { timeWords, untilNextWords, type Time } from './timeWords'

const NOW = Date.UTC(2027, 0, 1)
const SECOND = 1000
const MINUTE = 60 * SECOND
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

afterEach(() => setLanguage('en'))

type Amount = { length: 'short' | 'long'; units?: 1 | 2 }
const ago = (ms: number, amount: Amount = { length: 'long' }) => timeWords({ type: 'elapsed', at: NOW - ms, ...amount }, NOW)
const until = (ms: number, amount: Amount = { length: 'short', units: 2 }) => timeWords({ type: 'remaining', at: NOW + ms, ...amount }, NOW)
const lasted = (ms: number, amount: Amount) => timeWords({ type: 'duration', at: NOW - ms, ...amount }, NOW)

describe('elapsed', () => {
  it('seconds from 0, then minutes, hours and days — cut, never rounded up', () => {
    // hangul-ok-begin: the Korean words themselves
    const cases: [ms: number, long: string, short: string, ko: string][] = [
      [0, '0 seconds ago', '0s ago', '0초 전'],
      [999, '0 seconds ago', '0s ago', '0초 전'],
      [SECOND, '1 second ago', '1s ago', '1초 전'],
      [31 * SECOND, '31 seconds ago', '31s ago', '31초 전'],
      [MINUTE - 1, '59 seconds ago', '59s ago', '59초 전'],
      [MINUTE, '1 minute ago', '1m ago', '1분 전'],
      [HOUR - 1, '59 minutes ago', '59m ago', '59분 전'],
      [HOUR, '1 hour ago', '1h ago', '1시간 전'],
      [DAY - 1, '23 hours ago', '23h ago', '23시간 전'],
      [DAY, '1 day ago', '1d ago', '1일 전'],
      [3 * DAY - 1, '2 days ago', '2d ago', '2일 전'],
    ]
    // hangul-ok-end
    expect(cases.map(([ms]) => ago(ms))).toEqual(cases.map(([, long]) => long))
    expect(cases.map(([ms]) => ago(ms, { length: 'short' }))).toEqual(cases.map(([, , short]) => short))
    setLanguage('ko')
    for (const length of ['long', 'short'] as const) expect(cases.map(([ms]) => ago(ms, { length }))).toEqual(cases.map(([, , , ko]) => ko))
  })

  it('a time ahead of this clock reads as 0 seconds ago', () => {
    expect([ago(-1), ago(-5 * SECOND), ago(-3 * DAY)]).toEqual(Array(3).fill('0 seconds ago'))
    setLanguage('ko')
    expect(ago(-5 * SECOND)).toBe('0초 전') // hangul-ok: the Korean words themselves
  })

  it('two units: the second one is left out when it is 0', () => {
    expect(ago(2 * HOUR + 13 * MINUTE + 59 * SECOND, { length: 'long', units: 2 })).toBe('2 hours 13 minutes ago')
    expect(ago(DAY + 59 * MINUTE, { length: 'long', units: 2 })).toBe('1 day ago')
  })
})

describe('remaining', () => {
  it('whole minutes, rounded up, and never under one', () => {
    // hangul-ok-begin: the Korean words themselves
    const cases: [ms: number, en: string, ko: string][] = [
      [-DAY, 'in 1m', '1분 뒤'],
      [0, 'in 1m', '1분 뒤'],
      [59 * SECOND, 'in 1m', '1분 뒤'],
      [MINUTE, 'in 1m', '1분 뒤'],
      [MINUTE + 1, 'in 2m', '2분 뒤'],
      [59 * MINUTE, 'in 59m', '59분 뒤'],
      [59 * MINUTE + 1, 'in 1h', '1시간 뒤'],
      [2 * HOUR + 13 * MINUTE, 'in 2h 13m', '2시간 13분 뒤'],
      [DAY - MINUTE, 'in 23h 59m', '23시간 59분 뒤'],
      [DAY, 'in 1d', '1일 뒤'],
      [3 * DAY + 2 * HOUR, 'in 3d 2h', '3일 2시간 뒤'],
    ]
    // hangul-ok-end
    expect(cases.map(([ms]) => until(ms))).toEqual(cases.map(([, en]) => en))
    setLanguage('ko')
    expect(cases.map(([ms]) => until(ms))).toEqual(cases.map(([, , ko]) => ko))
  })

  it('long, and one unit', () => {
    expect(until(2 * HOUR + MINUTE, { length: 'long', units: 2 })).toBe('in 2 hours 1 minute')
    expect(until(2 * HOUR + MINUTE, { length: 'long' })).toBe('in 2 hours')
  })
})

describe('duration', () => {
  it('a length of time at the borders of its units', () => {
    const at = [0, 59 * SECOND, MINUTE, 75 * SECOND, 59 * MINUTE, DAY]
    expect(at.map(ms => lasted(ms, { length: 'short', units: 2 }))).toEqual(['0s', '59s', '1m', '1m 15s', '59m', '1d'])
    expect(at.map(ms => lasted(ms, { length: 'long' }))).toEqual(['0 seconds', '59 seconds', '1 minute', '1 minute', '59 minutes', '1 day'])
    setLanguage('ko')
    expect(at.map(ms => lasted(ms, { length: 'short', units: 2 }))).toEqual(['0초', '59초', '1분', '1분 15초', '59분', '1일']) // hangul-ok: the Korean words themselves
  })

  it('`secondsOnly` stays a count of seconds, the same in both languages', () => {
    const count = (ms: number) => timeWords({ type: 'duration', at: NOW - ms, secondsOnly: true }, NOW)
    for (const lang of ['en', 'ko'] as const) {
      setLanguage(lang)
      expect([-SECOND, 0, 12 * SECOND, 59_999, MINUTE, 75 * SECOND, HOUR].map(count)).toEqual(['0s', '0s', '12s', '59s', '60s', '75s', '3600s'])
    }
  })
})

// Local times, so the text is the same in every time zone.
describe('clock', () => {
  const at = (month: number, day: number, hour: number, minute: number, year = 2026) => new Date(year, month - 1, day, hour, minute).getTime()
  const clock = (time: number, now: number) => timeWords({ type: 'clock', at: time }, now)

  it('same day: the time alone; another day: month/day before it, no weekday', () => {
    expect(clock(at(9, 30, 21, 5), at(9, 30, 9, 0))).toBe('21:05')
    expect(clock(at(10, 1, 1, 48), at(9, 30, 9, 0))).toBe('10/1 01:48')
    expect(clock(at(10, 3, 1, 48), at(9, 30, 9, 0))).toBe('10/3 01:48')
    setLanguage('ko')
    expect([clock(at(9, 30, 21, 5), at(9, 30, 9, 0)), clock(at(10, 1, 1, 48), at(9, 30, 9, 0))]).toEqual(['21:05', '10/1 01:48'])
  })

  it('around midnight the date of the day decides, not the time between', () => {
    const now = at(9, 30, 23, 50)
    expect(clock(at(9, 30, 23, 59), now)).toBe('23:59')
    expect(clock(at(10, 1, 0, 0), now)).toBe('10/1 00:00')
    expect(clock(at(10, 1, 0, 58), now)).toBe('10/1 00:58')
    expect(clock(at(10, 1, 0, 58), at(10, 1, 0, 0))).toBe('00:58')
    expect(clock(at(10, 1, 23, 59), at(10, 1, 0, 0))).toBe('23:59')
  })

  it('across a month and a year; the same day of another year is another day', () => {
    expect(clock(at(11, 1, 9, 5), at(10, 31, 22, 0))).toBe('11/1 09:05')
    expect(clock(at(1, 1, 0, 5, 2027), at(12, 31, 23, 0))).toBe('1/1 00:05')
    expect(clock(at(9, 30, 10, 0, 2027), at(9, 30, 9, 0))).toBe('9/30 10:00')
  })

  it('`none` never has the date; `full` always has it, in the form of the language', () => {
    const time = at(10, 1, 0, 3)
    expect(timeWords({ type: 'clock', at: time, date: 'none' }, at(9, 30, 23, 50))).toBe('00:03')
    const full = () => timeWords({ type: 'clock', at: time, date: 'full' }, time)
    expect(full()).toBe('10/1/2026, 00:03')
    setLanguage('ko')
    expect(full()).toBe('2026. 10. 1. 00:03')
  })

  // ADR-0373: the 24-hour text is the same in both languages, so this reads the locale each formatter is made with.
  it('builds its formatter in the current language, after a switch too, never at module load', async () => {
    vi.resetModules()
    const Real = Intl.DateTimeFormat
    const made = vi.spyOn(Intl, 'DateTimeFormat').mockImplementation(function (...args: ConstructorParameters<typeof Intl.DateTimeFormat>) {
      return new Real(...args)
    } as typeof Intl.DateTimeFormat)
    try {
      const i18n = await import('../i18n')
      const fresh = await import('./timeWords')
      i18n.setLanguage('ko')
      expect(made).not.toHaveBeenCalled()
      fresh.timeWords({ type: 'clock', at: NOW }, NOW)
      expect(made.mock.calls.map(c => c[0])).toEqual(['ko-KR'])
      i18n.setLanguage('en')
      fresh.timeWords({ type: 'clock', at: NOW }, NOW)
      fresh.timeWords({ type: 'clock', at: NOW }, NOW)
      expect(made.mock.calls.map(c => c[0])).toEqual(['ko-KR', 'en-US'])
    } finally {
      made.mockRestore()
      vi.resetModules()
    }
  })
})

describe('untilNextWords', () => {
  const AMOUNTS: Amount[] = [{ length: 'short' }, { length: 'short', units: 2 }]
  const OFFSETS = [0, 1, 500, 999, 30 * SECOND, MINUTE - 1, MINUTE, 61 * SECOND, 90_500, HOUR - 1, HOUR, HOUR + 90 * SECOND, DAY - 1, DAY, DAY + 90 * MINUTE, 3 * DAY + 5]
  const times: Time[] = OFFSETS.flatMap(ms => [
    ...AMOUNTS.flatMap((amount): Time[] => [
      { type: 'elapsed', at: NOW - ms, ...amount },
      { type: 'elapsed', at: NOW + ms, ...amount },
      { type: 'duration', at: NOW - ms, ...amount },
      { type: 'remaining', at: NOW + ms, ...amount },
    ]),
    { type: 'duration', at: NOW - ms, secondsOnly: true },
    { type: 'clock', at: NOW + ms },
  ])

  it('the words hold until then', () => {
    for (const time of times) {
      const wait = untilNextWords(time, NOW)
      expect(wait).toBeGreaterThan(0)
      const last = wait === Infinity ? NOW + 10 * DAY : NOW + wait - 1
      expect([time, timeWords(time, last)]).toEqual([time, timeWords(time, NOW)])
    }
  })

  it('and are others then — but for a clock, whose date may stay as it is', () => {
    for (const time of times) {
      const wait = untilNextWords(time, NOW)
      if (time.type === 'clock' || wait === Infinity) continue
      expect([time, timeWords(time, NOW + wait)]).not.toEqual([time, timeWords(time, NOW)])
    }
  })

  it('a clock with its date on another day is looked at again at midnight; one with a fixed form never', () => {
    const now = new Date(2026, 8, 30, 23, 50).getTime()
    const tomorrow = new Date(2026, 9, 1, 9, 0).getTime()
    expect(untilNextWords({ type: 'clock', at: tomorrow }, now)).toBe(10 * MINUTE)
    expect(timeWords({ type: 'clock', at: tomorrow }, now + 10 * MINUTE)).toBe('09:00')
    for (const date of ['full', 'none'] as const) expect(untilNextWords({ type: 'clock', at: tomorrow, date }, now)).toBe(Infinity)
  })

  it('remaining: never again once it says its last minute', () => {
    for (const ms of [MINUTE, 1, 0, -DAY]) expect(untilNextWords({ type: 'remaining', at: NOW + ms, length: 'short' }, NOW)).toBe(Infinity)
  })
})
