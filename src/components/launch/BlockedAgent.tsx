// A blocked agent's preset editor with the refused start's reasons over it — the content of the PC's launch-block window (`pages/LaunchBlockedPage.tsx`) and of a phone's
//   dialog (`device/BlockedLaunchDialog.tsx`). It needs a `LibraryQueryProvider` above it and the link tried.
// The reasons (`launch.*` lines from code + args — `blockReasonText`) show until both of the editor's reads have answered after they arrived, and stay beside its read
//   error when one fails: a slow or absent daemon never leaves only a heading or the reads of an earlier request.
// ADR-0497

import { useEffect, useLayoutEffect, useState, type RefObject } from 'react'

import type { BlockView } from '../../../src-tauri/bindings/BlockView'
import type { ProblemRow } from '../../api/busTypes'
import { blockReasonText } from '../../lib/launchText'
import { useAgentLaunchBlocks, useAgentPresetsView, type DatedQuery } from '../../slots/library/libraryQueries'
import { useLibraryTriggers } from '../../slots/library/useLibraryTriggers'
import PresetEditor from '../preset/PresetEditor'
import { PROBLEM_LIST_MAX_HEIGHT } from '../preset/ProblemList'

// The editor's problem list cuts a line at the window's width, and in this narrow place that hides the reason, which stands last.
/** Lets the lines of `ProblemList` below it wrap (its `p` / `button` under `data-problem-list`). */
export const WHOLE_REASONS = '[&_[data-problem-list]_:is(p,button)]:whitespace-normal [&_[data-problem-list]_:is(p,button)]:wrap-anywhere'

/** A row `blockReasonText` can read — the daemon's rows are outside data; anything else shows as the unknown-code line. */
function rowOf(value: unknown): ProblemRow {
  const code = (value as { code?: unknown } | null)?.code
  return typeof code === 'string' ? (value as ProblemRow) : ({ kind: 'broken', code: '?' } as ProblemRow)
}

/**
 * The agent's editor with the library re-fetch causes the agent preset slot also holds (window focus, link back, changes). Of the
 * Presets area's edits only the block window's fixes are on (PRD G13): × detaches, [Relink] replaces a preset that is not found —
 * no "+", "⇐" or ⋮⋮. The working folder stays editable, as in the agent preset slot.
 */
export function BlockedAgent({
  agentId,
  since,
  reasons,
  rootRef,
  onShownElsewhere,
}: {
  agentId: string
  /** When the shown view arrived (`Date.now()` ms). */
  since: number
  reasons: BlockView['reasons']
  rootRef: RefObject<HTMLDivElement | null>
  /** `PresetEditorProps.onShownElsewhere` — a phone's dialog lies over what was shown; the PC's window stays open beside it. */
  onShownElsewhere?: () => void
}) {
  // The editor's root takes the focus when nothing in the window holds it — the page's root only stands in until the editor shows.
  //   A layout effect, so it runs before `useLibraryTriggers` registers its focus-entry trigger (a passive effect) — this first
  //   focus is no person's focus entry and re-reads nothing.
  useLayoutEffect(() => {
    const active = document.activeElement
    if (active === null || active === document.body || active === rootRef.current)
      rootRef.current?.querySelector<HTMLElement>('[data-agent-target]')?.focus()
  }, [rootRef])
  useLibraryTriggers(rootRef)
  const answered = useAnsweredSince(agentId, since)
  return (
    <div style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
      {answered ? null : <ShellReasons reasons={reasons} />}
      {/* The window is the host: a press on its empty space clears the selected row (PRD L186). */}
      <div style={{ flex: 1, minHeight: 0 }}>
        <PresetEditor
          target={{ kind: 'agent', agentId }}
          noCard
          hostRef={rootRef}
          agentEdits={{ detach: true, relink: true }}
          onShownElsewhere={onShownElsewhere}
        />
      </div>
    </div>
  )
}

/**
 * Whether both of the editor's reads (`agent.presets` · `agent.launchBlocks`, the same cache entries it draws from) have answered
 * at `since` or later with no read of them running — an answer of an earlier view does not count. Once true it stays true for that
 * `since` (a later re-fetch does not bring the shell's rows back).
 * A reuse invalidates the cache before the newer view is drawn, so a read in flight then runs on, and gets one more read after it
 * (`invalidateLibrary`): no read is idle until one sent for the newer view has answered.
 */
function useAnsweredSince(agentId: string, since: number): boolean {
  const view = useAgentPresetsView(agentId)
  const blocks = useAgentLaunchBlocks(agentId)
  const fresh = (read: DatedQuery<unknown>) =>
    !read.isFetching && read.error === null && read.data !== undefined && read.dataUpdatedAt >= since
  const answered = fresh(view) && fresh(blocks)
  const [confirmed, setConfirmed] = useState<number | null>(null)
  useEffect(() => {
    if (answered) setConfirmed(since)
  }, [answered, since])
  return answered || confirmed === since
}

/** The refused launch's reasons as the shell kept them — each a `launch.*` line made from its code + args, never the daemon's text. */
export function ShellReasons({ reasons }: { reasons: BlockView['reasons'] }) {
  if (reasons.length === 0) return null
  return (
    // The problem list's cap: past it the lines scroll, so the editor below keeps its room in the fixed-size window.
    <ul
      data-launch-blocked-reasons=""
      style={{ margin: 0, paddingLeft: 18, flexShrink: 0, maxHeight: PROBLEM_LIST_MAX_HEIGHT, overflowY: 'auto' }}
    >
      {reasons.map((reason, i) => (
        <li key={i}>{blockReasonText(rowOf(reason))}</li>
      ))}
    </ul>
  )
}
