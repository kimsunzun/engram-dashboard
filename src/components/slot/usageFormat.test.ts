// usageFormat — numbers and phrasing of the usage slot (the pure-computation share of the 「frontend display」 rows of TRD S21 usage-limit-slot §4).

import { describe, expect, it } from 'vitest'

import type { UsageWindow } from '../../../crates/engram-dashboard-protocol/bindings/UsageWindow'
import {
  STALE_AFTER_SECS,
  elapsedSecs,
  isExpired,
  isStale,
  leftFromUsed,
  oldestAgeSecs,
  readWindow,
  stateHead,
  statusLine,
  statusSentence,
  untilStatusWords,
  usageLevel,
  visibleLeft,
} from './usageFormat'
import { timeWords } from '../../lib/timeWords'

const NOW = 1_900_000_000

function win(over: Partial<UsageWindow> = {}): UsageWindow {
  return { used_pct: 38, resets_at: NOW + 3600, age_secs: 0, expired: false, ...over }
}

// ── Visible number · color boundaries (R10·D17 — based on the remaining amount) ──
describe('visible number and color band', () => {
  const cases: Array<[left: number, visible: number, level: string]> = [
    [19.6, 19, 'danger'],
    [20.4, 20, 'warn'],
    [50.9, 50, 'warn'],
    [51, 51, 'ok'],
    [50, 50, 'warn'],
    [20, 20, 'warn'],
    [0, 0, 'danger'],
    [100, 100, 'ok'],
    [-5, 0, 'danger'],
    [130, 100, 'ok'],
  ]
  for (const [left, visible, level] of cases) {
    it(`remaining ${left} → ${visible} · ${level}`, () => {
      expect(visibleLeft(left)).toBe(visible)
      expect(usageLevel(visibleLeft(left))).toBe(level)
    })
  }

  it('no value → none (not 0% — R21)', () => {
    expect(usageLevel(null)).toBe('none')
    expect(readWindow(win({ used_pct: null, resets_at: null }), 0, NOW)).toEqual({
      kind: 'none',
      resetsAt: null,
    })
    expect(readWindow(null, 0, NOW)).toEqual({ kind: 'none', resetsAt: null })
  })

  it('a window carrying only the reset time → none but it holds the reset time', () => {
    expect(readWindow(win({ used_pct: null, resets_at: NOW + 600 }), 0, NOW)).toEqual({
      kind: 'none',
      resetsAt: NOW + 600,
    })
    // If the reset has passed, it is expired even without a value.
    expect(readWindow(win({ used_pct: null, resets_at: NOW }), 0, NOW)).toEqual({ kind: 'expired' })
  })

  it('used amount → remaining amount (R1) — rounding down as is without correction (does not inflate the remaining amount)', () => {
    expect(leftFromUsed(80.4)).toBeCloseTo(19.6)
    expect(visibleLeft(leftFromUsed(80.4))).toBe(19)
    expect(visibleLeft(leftFromUsed(79.6))).toBe(20)
    // Just below the boundary — 19.9999999999 is not 20 (it is not raised to yellow).
    expect(visibleLeft(leftFromUsed(80.0000000001))).toBe(19)
    expect(usageLevel(visibleLeft(leftFromUsed(80.0000000001)))).toBe('danger')
    expect(visibleLeft(29.9)).toBe(29)
  })
})

// ── Age · 30-minute boundary · expiry (R32) ──
describe('age · stale · expired', () => {
  it('age = age_secs + seconds elapsed since receipt', () => {
    expect(elapsedSecs(1_000, 61_000)).toBe(60)
    expect(elapsedSecs(5_000, 1_000)).toBe(0)
    const r = readWindow(win({ age_secs: 100 }), 60, NOW)
    expect(r.kind === 'value' && r.ageSecs).toBe(160)
  })

  it('30-minute boundary — exactly 1800 seconds is still a fresh value, beyond it stale', () => {
    const at = (age: number) => readWindow(win({ age_secs: age }), 0, NOW)
    expect(at(STALE_AFTER_SECS)).toMatchObject({ kind: 'value', stale: false })
    expect(at(STALE_AFTER_SECS + 1)).toMatchObject({ kind: 'value', stale: true })
    // Time that elapsed locally after receipt also counts toward the age.
    expect(readWindow(win({ age_secs: STALE_AFTER_SECS - 10 }), 11, NOW)).toMatchObject({ stale: true })
  })

  it('isStale — amber (popup head) and dimming (small display) use the same boundary: 1800 seconds is usual · 1801 seconds is stale', () => {
    expect(isStale(STALE_AFTER_SECS)).toBe(false)
    expect(isStale(STALE_AFTER_SECS + 1)).toBe(true)
    expect(STALE_AFTER_SECS).toBe(1800)
  })

  it('oldest age — the maximum among windows with a value · windows with no value or expired are not counted · null if there is no such window', () => {
    const at = (age: number) => readWindow(win({ age_secs: age }), 0, NOW)
    expect(oldestAgeSecs([at(60), at(125)])).toBe(125)
    expect(oldestAgeSecs([at(125), at(60)])).toBe(125)
    // Even if one window drops out (no value), it is the age of the remaining window.
    expect(oldestAgeSecs([at(60), readWindow(null, 0, NOW)])).toBe(60)
    expect(oldestAgeSecs([readWindow(win({ used_pct: null, age_secs: 9_999 }), 0, NOW), at(30)])).toBe(30)
    // An expired window holds no value.
    expect(oldestAgeSecs([readWindow(win({ age_secs: 9_999, expired: true }), 0, NOW), at(30)])).toBe(30)
    expect(oldestAgeSecs([readWindow(null, 0, NOW), readWindow(win({ used_pct: null }), 0, NOW)])).toBeNull()
    expect(oldestAgeSecs([])).toBeNull()
    // It is the age that includes the seconds elapsed since receipt.
    expect(oldestAgeSecs([readWindow(win({ age_secs: 100 }), 60, NOW)])).toBe(160)
  })

  it('expired = daemon latch or the reset time has passed (including the same instant)', () => {
    expect(isExpired(win({ expired: true, resets_at: NOW + 999 }), NOW)).toBe(true)
    expect(isExpired(win({ resets_at: NOW }), NOW)).toBe(true)
    expect(isExpired(win({ resets_at: NOW + 1 }), NOW)).toBe(false)
    expect(isExpired(win({ resets_at: null }), NOW)).toBe(false)
    expect(readWindow(win({ resets_at: NOW - 1 }), 0, NOW)).toEqual({ kind: 'expired' })
  })
})

// ── Status sentence (R31 · §6 #20) ──
describe('status sentence', () => {
  const at = (secs: number) => timeWords({ type: 'clock', at: (NOW + secs) * 1000, date: 'none' }, NOW * 1000)

  it('five state phrases — Ready has no sentence', () => {
    expect(statusSentence({ kind: 'Ready' }, 0, 0, NOW)).toBeNull()
    expect(statusSentence({ kind: 'NotInstalled', detail: null }, 0, 0, NOW)).toBe('Not installed')
    expect(statusSentence({ kind: 'NeedsLogin', detail: null }, 0, 0, NOW)).toBe('Sign-in required')
    expect(statusSentence({ kind: 'Unavailable', detail: null }, 0, 0, NOW)).toBe('Limit information is unavailable for this account')
    expect(statusSentence({ kind: 'Failed', next_attempt_in_secs: 300, detail: null }, 0, 0, NOW)).toBe(
      `Could not fetch · next try at ${at(300)}`,
    )
    expect(statusSentence({ kind: 'Rejected', retry_in_secs: 720, detail: null }, 0, 0, NOW)).toBe('Rejected — retry in 12m')
  })

  it('the Unavailable phrase does not assert a cause (§6 #20)', () => {
    const s = statusSentence({ kind: 'Unavailable', detail: null }, 0, 0, NOW)!
    expect(s).not.toMatch(/log(ged)?[ -]?out|sign(ed)?[ -]?out|API key|no limit/i)
  })

  it('upstream raw text as is without translation · company name not repeated · code in parentheses after the source', () => {
    const upstream = 'rate_limits_available: true, rate_limits: null {status} $&'
    expect(
      statusSentence(
        { kind: 'Failed', next_attempt_in_secs: 60, detail: { kind: 'rate_limits_null', code: null, upstream } },
        0,
        0,
        NOW,
      ),
    ).toBe(`Could not fetch — Response: ${upstream} · next try at ${at(60)}`)
    expect(
      statusSentence(
        { kind: 'NeedsLogin', detail: { kind: 'rpc_error', code: -32600, upstream: 'Unauthorized' } },
        0,
        0,
        NOW,
      ),
    ).toBe('Sign-in required — Response (-32600): Unauthorized')
    // The raw text of not-installed may be an execution error, not the company's response.
    expect(
      statusSentence({ kind: 'NotInstalled', detail: { kind: 'spawn', code: null, upstream: 'program not found' } }, 0, 0, NOW),
    ).toBe('Not installed — Error: program not found')
  })

  it('without raw text (kind) · with only code (kind · code)', () => {
    expect(
      statusSentence(
        { kind: 'Failed', next_attempt_in_secs: 60, detail: { kind: 'timeout', code: null, upstream: null } },
        0,
        0,
        NOW,
      ),
    ).toBe(`Could not fetch (timeout) · next try at ${at(60)}`)
    expect(
      statusSentence({ kind: 'NeedsLogin', detail: { kind: 'rpc_error', code: -32001, upstream: null } }, 0, 0, NOW),
    ).toBe('Sign-in required (rpc_error · -32001)')
  })

  it('refusal — detail after the head\'s wait time · raw text joined with 「·」 (so 「—」 does not overlap)', () => {
    expect(
      statusSentence(
        { kind: 'Rejected', retry_in_secs: 120, detail: { kind: 'rate_limited', code: null, upstream: null } },
        0,
        0,
        NOW,
      ),
    ).toBe('Rejected — retry in 2m (rate_limited)')
    expect(
      statusSentence(
        { kind: 'Rejected', retry_in_secs: 120, detail: { kind: 'rate_limited', code: 429, upstream: 'Too Many' } },
        0,
        0,
        NOW,
      ),
    ).toBe('Rejected — retry in 2m · Response (429): Too Many')
    expect(
      statusSentence(
        { kind: 'Rejected', retry_in_secs: 120, detail: { kind: 'rate_limited', code: null, upstream: 'slow down' } },
        0,
        0,
        NOW,
      ),
    ).toBe('Rejected — retry in 2m · Response: slow down')
  })

  it('refusal wait is human-language time — there is no 「in 1440 min」·「in 0 min」', () => {
    const rejected = (secs: number, elapsed = 0) =>
      statusSentence({ kind: 'Rejected', retry_in_secs: secs, detail: null }, 0, elapsed * 1000, NOW)
    expect(rejected(4_800)).toBe('Rejected — retry in 1h 20m')
    expect(rejected(86_400)).toBe('Rejected — retry in 1d')
    expect(rejected(720, 300)).toBe('Rejected — retry in 7m')
    expect(rejected(60, 600)).toBe('Rejected — retry in 1m')
  })

  it('the next attempt points to the same moment reduced by the time elapsed since receipt', () => {
    expect(statusSentence({ kind: 'Failed', next_attempt_in_secs: 600, detail: null }, 0, 240_000, NOW)).toBe(
      `Could not fetch · next try at ${at(360)}`,
    )
  })

  it('its words of time hold until the minute border of the refusal wait; the other states hold none that change', () => {
    const state = { kind: 'Rejected' as const, retry_in_secs: 720, detail: null }
    const receivedAt = 1_000.25
    const border = receivedAt + 60_000
    const now = receivedAt + 20_000
    expect(untilStatusWords(state, receivedAt, now)).toBe(border - now)
    expect([border - 1, border].map(at => stateHead(state, receivedAt, at))).toEqual(['Rejected — retry in 12m', 'Rejected — retry in 11m'])
    expect(untilStatusWords({ kind: 'Ready' }, receivedAt, now)).toBe(Infinity)
    expect(untilStatusWords({ kind: 'Failed', next_attempt_in_secs: 300, detail: null }, receivedAt, now)).toBe(Infinity)
  })

  it('the next attempt is a time without a date, also past midnight', () => {
    const lateEvening = new Date(2026, 8, 30, 23, 58).getTime() / 1000
    expect(statusSentence({ kind: 'Failed', next_attempt_in_secs: 300, detail: null }, 0, 0, lateEvening)).toBe('Could not fetch · next try at 00:03')
  })

  it('one line = company name + sentence · short name = without detail·number', () => {
    expect(statusLine('Claude', 'Sign-in required')).toBe('Claude: Sign-in required')
    expect(stateHead({ kind: 'Ready' }, 0, 0)).toBeNull()
    expect(stateHead({ kind: 'Failed', next_attempt_in_secs: 60, detail: { kind: 'x', code: 1, upstream: 'y' } }, 0, 0)).toBe(
      'Could not fetch',
    )
    expect(stateHead({ kind: 'Rejected', retry_in_secs: 600, detail: null }, 0, 0)).toBe('Rejected — retry in 10m')
  })
})
