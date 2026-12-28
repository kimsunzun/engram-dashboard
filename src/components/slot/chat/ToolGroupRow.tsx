// ADR-0239: tool bundle one line — summary head and expand · collapse. This component alone reads and changes the expansion state in the conversation view; `StructuredTextView` stays a pure render with no state · effect · store subscription (ADR-0050) other than the UI language (ADR-0373).
// ★No `ChatRow` rail inside★ (ADR-0051): the bundle is one rail row and rail positions are computed from the row list — a rail drawn per member would diverge the calculation and the DOM. Members come via `renderMember` — the row component lives inside `StructuredTextView`, and importing that file here would be circular.

import { Fragment, memo, type ReactNode } from 'react'
import { Layers } from 'lucide-react'

import { DisclosureButton } from '@/components/ui/DisclosureButton'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { chosenOpen, useToolGroupStore } from '../../../store/toolGroupStore'
import type { StructuredItem } from '../structuredAccumulator'
import { ChatRow } from './ChatRow'
import type { RailRunPosition } from './railPositions'
import {
  DECLINED_MARK,
  summarizeGroup,
  summaryParts,
  type DisplayRow,
  type SummaryTone,
} from './toolRuns'

export type ToolGroupDisplayRow = Extract<DisplayRow, { kind: 'toolGroup' }>

/** ★A prop added here also goes into `sameGroup`★ — left out, a change of it alone does not reach the screen. */
export interface ToolGroupRowProps {
  row: ToolGroupDisplayRow
  runPos: RailRunPosition | undefined
  /** Is this bundle the last bundle of the list — carried as is in `onGroupToggle`. */
  isLast: boolean
  /** One member line under the head (when expanded · the last call while running) — returns a row component without a rail. */
  renderMember: (item: StructuredItem) => ReactNode
  /** The slot of expansion state — without it the bundle is drawn as one with no chosen value and pressing the head changes nothing. */
  slotId?: string
  /** A human pressed the head to expand — not called on collapse or when changed by a command. */
  onGroupToggle?: (isLast: boolean) => void
}

/** Counts take the quiet colour of the line; only a failure stands out here (a decline's colour is inline). */
function toneClass(tone: SummaryTone): string | undefined {
  return tone === 'error' ? 'text-danger' : undefined
}

/**
 * `groupToolRuns` builds a new `row` on every render, so it is compared by content — members by identity (`StructuredEventAccumulator` replaces a changed
 * item, never mutates it); `calls` is derived from `members`.
 */
function sameGroup(prev: ToolGroupRowProps, next: ToolGroupRowProps): boolean {
  return (
    prev.row.key === next.row.key &&
    prev.row.live === next.row.live &&
    prev.row.members.length === next.row.members.length &&
    prev.row.members.every((member, i) => member === next.row.members[i]) &&
    prev.runPos === next.runPos &&
    prev.isLast === next.isLast &&
    prev.renderMember === next.renderMember &&
    prev.slotId === next.slotId &&
    prev.onGroupToggle === next.onGroupToggle
  )
}

export const ToolGroupRow = memo(function ToolGroupRow({
  row,
  runPos,
  isLast,
  renderMember,
  slotId,
  onGroupToggle,
}: ToolGroupRowProps) {
  // ADR-0373: memo boundary over `t()` text, the member lines included — re-render on a language change.
  useLanguage()
  const chosen = useToolGroupStore((s) => chosenOpen(s, slotId, row.key))
  const open = chosen ?? false
  // ADR-0263 decision 1: with no chosen value, while running the last call is put as one line under the head, and when done only the head remains; the chosen value wins both ways (collapsed while running → that line is gone too).
  const shown = open ? row.members : chosen === undefined && row.live ? row.calls.slice(-1) : []
  // ADR-0241: the summary count is the same decision as the expanded row badge (`toolCallVerdict`) — a decline does not count toward the error number.
  const parts = summaryParts(summarizeGroup(row.calls, DECLINED_MARK))
  const toggle = () => {
    if (slotId === undefined) return
    const next = !open
    // ★The only way to change expansion is the store `setOpen`★ — the human toggle and the LLM command take the same path (CLAUDE.md 「LLM-우선 제어」). // hangul-ok
    if (!useToolGroupStore.getState().setOpen(slotId, row.key, next)) {
      console.warn(`[ToolGroupRow] slot '${slotId}' is not bound, so the group expansion could not be recorded — the conversation view's bind is missing`)
      return
    }
    if (next) onGroupToggle?.(isLast)
  }
  return (
    <ChatRow rail tone="tool" runPos={runPos}>
      <div
        data-tool-group={row.key}
        data-tool-group-open={open ? '1' : '0'}
        data-tool-group-count={row.calls.length}
        data-tool-group-live={row.live ? '1' : '0'}
      >
        <DisclosureButton open={open} onClick={toggle} disabled={slotId === undefined}>
          <Layers aria-hidden className="size-3 flex-none" />
          <span className="truncate">
            {parts.map((part, i) => (
              <Fragment key={part.key}>
                {i > 0 && ' · '}
                <span
                  className={toneClass(part.tone)}
                  style={part.tone === 'declined' ? { color: 'var(--status-blocked)' } : undefined}
                >
                  {t(part.key, { count: String(part.count) })}
                </span>
              </Fragment>
            ))}
          </span>
          {/* ADR-0263: the progressive indicator is decided by `live`. It is put outside the summary area, so what gets cut at narrow width is the summary. */}
          {row.live && (
            <span className="flex-none animate-pulse">{t('chat.toolGroupRunning')}</span>
          )}
        </DisclosureButton>
        {shown.length > 0 && (
          <div className="mt-1 border-l border-border pl-3">
            {shown.map((item) => (
              <div key={item.itemId} style={{ paddingTop: 'var(--chat-rail-row-pt)' }}>
                {renderMember(item)}
              </div>
            ))}
          </div>
        )}
      </div>
    </ChatRow>
  )
}, sameGroup)
