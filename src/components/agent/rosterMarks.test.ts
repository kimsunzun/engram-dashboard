import { describe, expect, it } from 'vitest'

import type { RosterSummaryRow } from '../../../crates/engram-dashboard-agent/bindings/RosterSummaryRow'
import { t } from '../../i18n'
import { blockReasonText, blockReasonTooltip, launchNoticeText } from '../../lib/launchText'
import { failureLine } from './failureKinds'
import { rowMark } from './rosterMarks'

const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
const refusal = { kind: 'broken', item: 'working-folder:C:/gone', via: [], code: 'working-folder-missing', args: {} }
const skipped = { kind: 'missing', item: 'team/gone.md', via: ['team/p.yaml'], code: 'not-found', args: {} }
const omission = { code: 'codex-terminal-omitted', args: { items: ['team/a.md'] }, line: null, text: 'Notice: left out' }

function summary(over: Partial<RosterSummaryRow>): RosterSummaryRow {
  return {
    agent_id: 'a1',
    name: 'a1',
    harness: 'claude',
    mode: 'Terminal',
    takes_presets: true,
    severity: 'none',
    reasons: [],
    skipped: [],
    omissions: [],
    last_refusal: [],
    ...over,
  }
}

describe('rowMark (main default Q7)', () => {
  it('summary blocked → ⛔ with the reasons and the last refusal as the hover lines (block reasons)', () => {
    const mark = rowMark(summary({ severity: 'blocked', reasons: [reason], last_refusal: [refusal] }), 'Reserved', null)
    expect(mark).toEqual({ kind: 'blocked', lines: [blockReasonTooltip(reason), blockReasonTooltip(refusal)], blockReasons: true })
  })

  it('the ADR-0173 rule alone → ⛔ with the last-failure line', () => {
    expect(rowMark(undefined, 'Exited', 'SpawnFailed')).toEqual({
      kind: 'blocked',
      lines: [failureLine('SpawnFailed')],
      blockReasons: false,
    })
  })

  it('both fire → one ⛔ whose hover is the summary reasons, not the last-failure line', () => {
    expect(rowMark(summary({ severity: 'blocked', reasons: [reason] }), 'Reserved', 'SpawnFailed')).toEqual({
      kind: 'blocked',
      lines: [blockReasonTooltip(reason)],
      blockReasons: true,
    })
  })

  it('summary warning → ⚠ with the skipped rows and the omissions as the hover', () => {
    expect(rowMark(summary({ severity: 'warning', skipped: [skipped], omissions: [omission] }), 'Reserved', null)).toEqual({
      kind: 'warning',
      lines: [t('presetEditor.skippedLine', { reason: blockReasonText(skipped) }), launchNoticeText(omission)],
      blockReasons: false,
    })
  })

  it('⚠ never shows when a ⛔ case fires (the last failure beats a warning summary)', () => {
    expect(rowMark(summary({ severity: 'warning', skipped: [skipped] }), 'Reserved', 'Other')?.kind).toBe('blocked')
  })

  it('no mark for a summary none (an agent with no user preset — PRD R61) or no summary row', () => {
    expect(rowMark(summary({ severity: 'none' }), 'Reserved', null)).toBeNull()
    expect(rowMark(undefined, 'Reserved', null)).toBeNull()
  })

  it('running wins (ADR-0173): a running row keeps its symbol — the mark gives only the hover lines', () => {
    expect(rowMark(summary({ severity: 'blocked', reasons: [reason] }), 'Running', null)).toEqual({
      kind: null,
      lines: [blockReasonTooltip(reason)],
      blockReasons: true,
    })
    expect(rowMark(summary({ severity: 'warning', omissions: [omission] }), 'Exiting', null)?.kind).toBeNull()
  })

  it("ADR-0503 d1: a running row's omissions also come as `beside` (its ⚠ next to the status symbol), whatever the severity", () => {
    expect(rowMark(summary({ severity: 'warning', skipped: [skipped], omissions: [omission] }), 'Running', null)).toEqual({
      kind: null,
      lines: [t('presetEditor.skippedLine', { reason: blockReasonText(skipped) }), launchNoticeText(omission)],
      blockReasons: false,
      beside: [launchNoticeText(omission)],
    })
    expect(rowMark(summary({ severity: 'blocked', reasons: [reason], omissions: [omission] }), 'Running', null)?.beside).toEqual([
      launchNoticeText(omission),
    ])
    expect(rowMark(summary({ severity: 'none', omissions: [omission] }), 'Running', null)).toEqual({
      kind: null,
      lines: [launchNoticeText(omission)],
      blockReasons: false,
      beside: [launchNoticeText(omission)],
    })
  })

  it('no `beside` for skipped rows alone on a running row, nor for a row that is not up (its own mark speaks there)', () => {
    expect(rowMark(summary({ severity: 'warning', skipped: [skipped] }), 'Running', null)?.beside).toBeUndefined()
    expect(rowMark(summary({ severity: 'warning', omissions: [omission] }), 'Reserved', null)?.beside).toBeUndefined()
    expect(rowMark(summary({ severity: 'warning', omissions: [omission] }), 'Exited', null)?.beside).toBeUndefined()
  })
})
