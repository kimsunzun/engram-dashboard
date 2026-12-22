// The per-kind disposition table (ADR-0172 decision 5) — guards that this table is the only place the screen gets wording.
//
// ★Do not write literals here★: if written, it passes even when the table and i18n diverge. Instead we measure "did the table come from i18n" and
//   "does an answer come out even when kinds grow".

import { describe, expect, it } from 'vitest'

import { failureLine, failureSpec } from './failureKinds'
import { setLanguage, t } from '../../i18n'
import type { AgentFailureKind } from '../../api/types'

const KINDS: AgentFailureKind[] = [
  'NoConversationToResume',
  'SpawnFailed',
  'EarlyExitAfterResume',
  'Other',
  'RuntimeFailed',
]

describe('failureKinds — disposition table', () => {
  it('every kind has non-empty text and action', () => {
    for (const k of KINDS) {
      const spec = failureSpec(k)
      expect(spec.reason.length).toBeGreaterThan(0)
      expect(spec.action.length).toBeGreaterThan(0)
    }
  })

  // ★This table is the single copy of this decision (there is no Rust pair table — failureKinds.ts header)★.
  it('the only locking kind is 「no conversation to take over」 and the rest are retryable (fail-open)', () => {
    expect(failureSpec('NoConversationToResume').retryable).toBe(false)
    expect(failureSpec('SpawnFailed').retryable).toBe(true)
    expect(failureSpec('EarlyExitAfterResume').retryable).toBe(true)
    expect(failureSpec('Other').retryable).toBe(true)
    expect(failureSpec('RuntimeFailed').retryable).toBe(true)
  })

  // ADR-0432: checked in both languages — in English alone, wording hard-coded in English would equal t() and pass.
  it('the text comes from i18n (no Korean is hard-coded in components or the table)', () => {
    try {
      for (const lang of ['en', 'ko'] as const) {
        setLanguage(lang)
        expect(failureSpec('NoConversationToResume').reason, lang).toBe(t('agent.failureNoConversation'))
        expect(failureSpec('SpawnFailed').reason, lang).toBe(t('agent.failureSpawn'))
        expect(failureSpec('EarlyExitAfterResume').reason, lang).toBe(t('agent.failureEarlyExit'))
        expect(failureSpec('Other').reason, lang).toBe(t('agent.failureOther'))
        expect(failureSpec('RuntimeFailed').reason, lang).toBe(t('agent.failureRuntime'))
      }
    } finally {
      setLanguage('en')
    }
  })

  it('one line carries the text and the recommended action together', () => {
    const spec = failureSpec('NoConversationToResume')
    expect(failureLine('NoConversationToResume')).toBe(
      t('agent.failureLine', { reason: spec.reason, action: spec.action }),
    )
  })

  // ADR-0475: the record's reason text rides inside the line, folded to one line (the daemon's text may hold newlines).
  it('a reason text is carried in the line in place of the action, newlines and control characters folded to spaces', () => {
    const spec = failureSpec('RuntimeFailed')
    const line = failureLine('RuntimeFailed', 'p/a: download failed\r\n\t— start the agent again to retry')
    expect(line).toBe(
      t('agent.failureLineDetail', { reason: spec.reason, detail: 'p/a: download failed — start the agent again to retry' }),
    )
    // The daemon's reason already says what to do — the kind's action is not repeated.
    expect(line).not.toContain(spec.action)
    // No reason (or one that folds to nothing) = the plain line.
    expect(failureLine('RuntimeFailed', null)).toBe(t('agent.failureLine', { reason: spec.reason, action: spec.action }))
    expect(failureLine('RuntimeFailed', ' \n ')).toBe(failureLine('RuntimeFailed'))
  })

  it('a missing value has nothing to show (null/undefined)', () => {
    expect(failureLine(null)).toBeNull()
    expect(failureLine(undefined)).toBeNull()
  })

  it('★an unknown kind is not blocked (fail-open)★ — even if the backend widens its vocabulary the screen gives an answer', () => {
    const unknown = 'SomethingNewFromTheDaemon' as AgentFailureKind
    const spec = failureSpec(unknown)
    expect(spec.retryable).toBe(true)
    expect(spec.reason).toBe(failureSpec('Other').reason)
    expect(failureLine(unknown)).toBe(failureLine('Other'))
  })
})
