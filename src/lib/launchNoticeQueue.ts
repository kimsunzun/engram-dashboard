// ADR-0491: the launch-notice popup's queue, one per window (each window runs its own module graph). A set arrives `pending`;
//   it moves to `entries` (rendered) only while a popup host is mounted and the window is visible. It is acknowledged to the
//   daemon (`agent.noticesShown`) by its popup when the popup is first displayed to the person (`LaunchNoticePopup.tsx`) — not
//   when it renders, not when it closes. A set never displayed is not acknowledged, and the agent's next launch shows it again.
// ADR-0503 d2: a changed empty set (X → none) has nothing to show — the daemon records it itself and hands out no token, also
//   when it comes with run-notice rows (ADR-0420, e.g. `codex-hooks-untrusted`), which are outside the set. It makes the agent's
//   set not displayed yet out of date — waiting, or rendered but never displayed — and that set is dropped; a displayed one stays.
//   The daemon reports a change, and the same drop follows, also when a launch drops the agent's set handed out for
//   acknowledgement and not acknowledged yet (its own set unchanged, so the reply lists none of its notices).
// One popup per agent: a later reply for an agent already queued or shown replaces its rows in place (a new revision).
// Logs carry the agent id and counts only — a row's args are outside text.
// The popup itself is `src/components/launch/LaunchNoticePopup.tsx`; this module holds no UI.

import { create } from 'zustand'

import { BusCommandError } from '../api/agentClient'
import type { LaunchNoticeRow } from '../api/busTypes'
import { agentClient } from '../api/clientFactory'

/** One popup. `token` = what acknowledges its rows (`null` = nothing to acknowledge); `revision` rises with every new set. */
export interface LaunchNoticeEntry {
  agentId: string
  notices: readonly LaunchNoticeRow[]
  token: string | null
  revision: number
}

interface LaunchNoticeQueueState {
  /** Received, not shown yet — the window is hidden or no popup host is mounted. */
  pending: readonly LaunchNoticeEntry[]
  /** Rendered as popups — not yet necessarily displayed: a popup counts as displayed (acknowledged, timer running) only while its window is visible and focused and it is in the column's view; one past the window's limit is not even drawn (`PassingNotice.tsx`). */
  entries: readonly LaunchNoticeEntry[]
  /** Mounted popup stacks in this window. */
  hosts: number
}

export const useLaunchNoticeQueue = create<LaunchNoticeQueueState>(() => ({ pending: [], entries: [], hosts: 0 }))

let revisions = 0
/** The revisions of rendered entries their popup has displayed (`acknowledgeShown`). */
const displayedRevisions = new Set<number>()

function forgetGone(entries: readonly LaunchNoticeEntry[]): void {
  const kept = new Set(entries.map((entry) => entry.revision))
  for (const revision of displayedRevisions) if (!kept.has(revision)) displayedRevisions.delete(revision)
}

function errorName(e: unknown): string {
  if (e instanceof BusCommandError) return e.code
  return e instanceof Error ? e.name : typeof e
}

/** `target` = the agent id of the reply (`Spawned.agent.id` · the `spawn_into` answer's `agent_id`), never a name. */
function acknowledge(agentId: string, token: string): void {
  // A failed acknowledgement is only logged (no user-facing error): the daemon keeps the set unrecorded, so the agent's next
  //   launch shows it again. `recorded: false` (a repeat, or a token a later launch replaced) and `NOT_FOUND` (the agent is
  //   gone) are benign.
  agentClient.busCommand('agent.noticesShown', { target: agentId, token }).then(
    (ok) => {
      if (!ok.recorded) console.info(`[launchNotices] agent.noticesShown not recorded agent=${agentId}`)
    },
    (e: unknown) => {
      const line = `[launchNotices] agent.noticesShown failed agent=${agentId} error=${errorName(e)}`
      if (e instanceof BusCommandError && e.code === 'NOT_FOUND') console.info(line)
      else console.warn(line)
    },
  )
}

function replaced(list: readonly LaunchNoticeEntry[], entry: LaunchNoticeEntry): LaunchNoticeEntry[] {
  const at = list.findIndex((queued) => queued.agentId === entry.agentId)
  return at === -1 ? [...list, entry] : list.map((queued, i) => (i === at ? entry : queued))
}

/**
 * Takes the launch notices of `agentId`'s start. Rows wait in `pending` until they can be shown; empty `notices` show nothing,
 * acknowledge nothing and drop the agent's set not displayed yet. `token` = `null` = nothing to acknowledge.
 */
export function queueLaunchNotices(agentId: string, notices: readonly LaunchNoticeRow[], token: string | null): void {
  if (notices.length === 0) {
    // ADR-0503 d2: the agent's latest set is empty — a set of it the person has not seen yet is out of date.
    const outdated = (entry: LaunchNoticeEntry) => entry.agentId === agentId && !displayedRevisions.has(entry.revision)
    useLaunchNoticeQueue.setState((state) => ({
      pending: state.pending.filter((entry) => entry.agentId !== agentId),
      entries: state.entries.filter((entry) => !outdated(entry)),
    }))
    return
  }
  const entry: LaunchNoticeEntry = { agentId, notices, token: typeof token === 'string' ? token : null, revision: ++revisions }
  useLaunchNoticeQueue.setState((state) => ({ pending: replaced(state.pending, entry) }))
  showPendingLaunchNotices()
}

/** Renders the waiting sets when the window is visible and hosts their popups; acknowledging is still up to each popup. */
export function showPendingLaunchNotices(): void {
  const { pending, entries, hosts } = useLaunchNoticeQueue.getState()
  if (pending.length === 0 || hosts === 0 || document.visibilityState !== 'visible') return
  const shown = pending.reduce(replaced, [...entries])
  forgetGone(shown)
  useLaunchNoticeQueue.setState({ pending: [], entries: shown })
}

/** Called by a popup the first time `entry` is displayed (its caller keeps it to once per entry): marks it displayed and acknowledges its token. */
export function acknowledgeShown(entry: LaunchNoticeEntry): void {
  displayedRevisions.add(entry.revision)
  if (entry.token !== null) acknowledge(entry.agentId, entry.token)
}

/** Takes `agentId`'s popup off the screen (closed by ×, Esc or its timer). */
export function dismissLaunchNotice(agentId: string): void {
  const entries = useLaunchNoticeQueue.getState().entries.filter((entry) => entry.agentId !== agentId)
  forgetGone(entries)
  useLaunchNoticeQueue.setState({ entries })
}

/** Takes every set, shown or waiting, off: they are about agents of a daemon this window no longer talks to. */
// ADR-0554
export function dropLaunchNotices(): void {
  forgetGone([])
  useLaunchNoticeQueue.setState({ pending: [], entries: [] })
}

/** Counts a mounted popup stack and shows what waited for one; the returned function uncounts it. */
export function mountLaunchNoticeHost(): () => void {
  useLaunchNoticeQueue.setState((state) => ({ hosts: state.hosts + 1 }))
  showPendingLaunchNotices()
  return () => useLaunchNoticeQueue.setState((state) => ({ hosts: state.hosts - 1 }))
}
