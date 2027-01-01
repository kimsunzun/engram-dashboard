// Number · phrasing computation for the usage slot (TRD S21 usage-limit-slot §1-8 · PRD R10·R21·R31·R32); all clocks are arguments.
// ★Do not mix the two clocks★: the snapshot's relative fields (`age_secs`·`next_attempt_in_secs`·`retry_in_secs`) are relative to the moment of receipt (`performance.now()`) — only the time elapsed since then is added/subtracted, so they do not wobble if the wall clock is rewound. The wall clock is only for the server's absolute time (`resets_at`) (R29).
// ★Sentence word order and joining marks live in the `t()` templates (R28)★ — here only the template choice is decided.

import type { UsageStateDetail } from '../../../crates/engram-dashboard-protocol/bindings/UsageStateDetail'
import type { UsageVendorState } from '../../../crates/engram-dashboard-protocol/bindings/UsageVendorState'
import type { UsageWindow } from '../../../crates/engram-dashboard-protocol/bindings/UsageWindow'
import { t } from '../../i18n'
import { timeWords, untilNextWords, type Time } from '../../lib/timeWords'

/** If a value's age **exceeds** this many seconds it is shown as an old value (R32) — exactly 1800 seconds is still a new value. */
export const STALE_AFTER_SECS = 1800

export type UsageLevel = 'ok' | 'warn' | 'danger' | 'none'

/** How a window looks right now. `none` = no value held (not 0% — R21); a window carrying only a reset time holds that time. */
export type WindowReading =
  | {
      kind: 'none'
      /** Not expired, so always ahead. */
      resetsAt: number | null
    }
  | { kind: 'expired' }
  | {
      kind: 'value'
      visible: number
      level: Exclude<UsageLevel, 'none'>
      /** Age of the value (seconds) as of now. */
      ageSecs: number
      stale: boolean
      /** Not expired, so always ahead. */
      resetsAt: number | null
    }

/** Convert the used amount (the value Claude gives) to the remaining amount — so every company looks the same direction (it decreases as it is used) (R1). */
export function leftFromUsed(usedPct: number): number {
  return 100 - usedPct
}

/** Visible number = remaining clamped to 0–100 then floored (R10·D17) — never inflate (19.9999… is 19). Color is decided by this number too. */
export function visibleLeft(left: number): number {
  return Math.floor(Math.min(100, Math.max(0, left)))
}

/** `> 50` ok · `20–50` warn (both ends included) · `< 20` danger · no value = none (D17). */
export function usageLevel(visible: number | null): UsageLevel {
  if (visible === null) return 'none'
  if (visible > 50) return 'ok'
  if (visible >= 20) return 'warn'
  return 'danger'
}

/** Seconds elapsed since the moment of receipt — never goes negative. */
export function elapsedSecs(receivedAt: number, nowPerf: number): number {
  return Math.max(0, (nowPerf - receivedAt) / 1000)
}

/** Seconds remaining now of a relative seconds value as of the moment of receipt (`next_attempt_in_secs` etc.) — never goes below 0. */
export function remainingSecs(relativeSecs: number, elapsed: number): number {
  return Math.max(0, relativeSecs - elapsed)
}

export function isStale(ageSecs: number): boolean {
  return ageSecs > STALE_AFTER_SECS
}

/** Oldest age (seconds) among windows that have a value — null if there is no such window. Expired windows hold no value so they are not counted. */
export function oldestAgeSecs(readings: WindowReading[]): number | null {
  let oldest: number | null = null
  for (const r of readings) {
    if (r.kind === 'value' && (oldest === null || r.ageSecs > oldest)) oldest = r.ageSecs
  }
  return oldest
}

/** Daemon latch (`expired`) or the reset time has passed (R32). */
export function isExpired(win: UsageWindow, nowWallSecs: number): boolean {
  return win.expired || (win.resets_at !== null && win.resets_at <= nowWallSecs)
}

export function readWindow(win: UsageWindow | null, elapsed: number, nowWallSecs: number): WindowReading {
  if (win === null) return { kind: 'none', resetsAt: null }
  if (isExpired(win, nowWallSecs)) return { kind: 'expired' }
  if (win.used_pct === null) return { kind: 'none', resetsAt: win.resets_at }
  const visible = visibleLeft(leftFromUsed(win.used_pct))
  const ageSecs = win.age_secs + elapsed
  return {
    kind: 'value',
    visible,
    level: usageLevel(visible) as Exclude<UsageLevel, 'none'>,
    ageSecs,
    stale: isStale(ageSecs),
    resetsAt: win.resets_at,
  }
}

/**
 * Append detail to the status phrase. `afterWait` = the phrase head already carries the wait time with "—" (refused — in N min), so the upstream raw text joins with a different template to avoid a doubled "—".
 */
function withDetail(status: string, detail: UsageStateDetail | null, source: string, afterWait: boolean): string {
  if (detail === null) return status
  if (detail.upstream !== null) {
    const upstream = detail.upstream
    if (detail.code !== null) {
      const code = String(detail.code)
      return afterWait
        ? t('usage.withUpstreamCodeAfterWait', { status, source, code, upstream })
        : t('usage.withUpstreamCode', { status, source, code, upstream })
    }
    return afterWait
      ? t('usage.withUpstreamAfterWait', { status, source, upstream })
      : t('usage.withUpstream', { status, source, upstream })
  }
  return detail.code !== null
    ? t('usage.withKindCode', { status, kind: detail.kind, code: String(detail.code) })
    : t('usage.withKind', { status, kind: detail.kind })
}

/** When a refusal ends, on `performance.now()` like `receivedAt`. */
function retryTime(retryInSecs: number, receivedAt: number): Time {
  return { type: 'remaining', at: receivedAt + retryInSecs * 1000, length: 'short', units: 2 }
}

/** Refusal wait — human-language time. */
function rejectedHead(retryInSecs: number, receivedAt: number, nowPerf: number): string {
  return t('usage.stateRejected', { remaining: timeWords(retryTime(retryInSecs, receivedAt), nowPerf) })
}

/** How long after `nowPerf` (milliseconds) the words of time in `stateHead` and `statusSentence` change; `Infinity` = they hold none that does (the next attempt is a fixed time of day). */
export function untilStatusWords(state: UsageVendorState, receivedAt: number, nowPerf: number): number {
  return state.kind === 'Rejected' ? untilNextWords(retryTime(state.retry_in_secs, receivedAt), nowPerf) : Infinity
}

/** Short name of an abnormal state (no detail · next attempt) for places that must speak briefly, like the summary button's accessibility name. null for `Ready`. */
export function stateHead(state: UsageVendorState, receivedAt: number, nowPerf: number): string | null {
  switch (state.kind) {
    case 'Ready':
      return null
    case 'NotInstalled':
      return t('usage.stateNotInstalled')
    case 'NeedsLogin':
      return t('usage.stateNeedsLogin')
    case 'Unavailable':
      return t('usage.stateUnavailable')
    case 'Failed':
      return t('usage.stateFailed')
    case 'Rejected':
      return rejectedHead(state.retry_in_secs, receivedAt, nowPerf)
  }
}

/**
 * Sentence of an abnormal state (R31), without the company name: status phrase + detail (upstream raw text "response[ (code)]: <raw text>", else "(kind[ · code])") + number. The upstream raw text is inserted as is, untranslated. null for `Ready`.
 * ★Source word★: `NotInstalled`'s raw text may be the OS's execution error, not the company's response, so it is called "error". `receivedAt` = when the snapshot was received, on `performance.now()` like `nowPerf`.
 */
export function statusSentence(state: UsageVendorState, receivedAt: number, nowPerf: number, nowWallSecs: number): string | null {
  const response = t('usage.sourceResponse')
  switch (state.kind) {
    case 'Ready':
      return null
    case 'NotInstalled':
      return withDetail(t('usage.stateNotInstalled'), state.detail, t('usage.sourceError'), false)
    case 'NeedsLogin':
      return withDetail(t('usage.stateNeedsLogin'), state.detail, response, false)
    case 'Unavailable':
      return withDetail(t('usage.stateUnavailable'), state.detail, response, false)
    case 'Failed': {
      const now = nowWallSecs * 1000
      const at = now + remainingSecs(state.next_attempt_in_secs, elapsedSecs(receivedAt, nowPerf)) * 1000
      const sentence = withDetail(t('usage.stateFailed'), state.detail, response, false)
      return t('usage.withNextAttempt', { sentence, time: timeWords({ type: 'clock', at, date: 'none' }, now) })
    }
    case 'Rejected':
      return withDetail(rejectedHead(state.retry_in_secs, receivedAt, nowPerf), state.detail, response, true)
  }
}

/** One line with the company name in front — the badge's `aria-label`·`title` and the popup's top line use this string (R31); the name is not repeated within a sentence. */
export function statusLine(vendorName: string, sentence: string): string {
  return t('usage.statusLine', { vendor: vendorName, sentence })
}
