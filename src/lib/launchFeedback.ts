// ADR-0491: the screen's entry points for what an activation reply carries — the launch notices of a start and the block reasons
//   of a refused one. The notices go to this window's launch-notice popup, which acknowledges the set to the daemon once it is
//   on screen (`./launchNoticeQueue.ts`); the block reasons are only logged here — the agent tree opens the block window for its
//   own refused launch and for one the create menu reports ([`reportRefusedCreate`], `src/api/launchBlocked.ts`).
// Every webview activation path hands its reply here: the double-click (`spawnProfile`), the direct spawn (`spawnAgent`) and the
//   shell's `spawn_into`. A hand-over never changes the caller's outcome: a failure inside one is logged and the reply stands.
// Logs carry codes and counts only — a row's args are outside text, and a pass-through override can hold a credential.

import { LaunchRefusedError, type SpawnAnswer } from '../api/agentClient'
import type { LaunchNoticeRow } from '../api/busTypes'
import type { AgentInfo } from '../api/types'
import { queueLaunchNotices } from './launchNoticeQueue'
import { escapeControls } from './launchText'

/** Runs `hand`; a failure is logged by its name and goes no further. */
function handOver(tag: string, hand: () => void): void {
  try {
    hand()
  } catch (e) {
    console.warn(`[${tag}] hand-over failed: ${e instanceof Error ? e.name : typeof e}`)
  }
}

function codesOf(rows: readonly { code: string }[]): string {
  return rows.map((row) => escapeControls(row.code)).join(',')
}

/**
 * The launch notices of `agentId`'s start, as the daemon sent them (empty = nothing to show), the token that acknowledges them
 * (`null` = nothing to acknowledge) and whether the daemon reports a change (`changed`): the set differs from the one recorded
 * as shown, or this launch dropped the agent's set handed out for acknowledgement and not acknowledged yet. An empty set with no
 * change is no news; with one it still goes to the queue — it has no token (ADR-0503 d2), and it makes a set waiting for that
 * agent out of date.
 */
export function receiveLaunchNotices(
  agentId: string,
  notices: readonly LaunchNoticeRow[],
  noticeToken: string | null,
  changed: boolean,
): void {
  if (notices.length === 0 && !changed && typeof noticeToken !== 'string') return
  handOver('launchNotices', () => {
    if (notices.length > 0) {
      console.info(`[launchNotices] agent=${agentId} count=${notices.length} codes=${codesOf(notices)}`)
    }
    queueLaunchNotices(agentId, notices, noticeToken)
  })
}

/** A refused activation — `agentId` = the agent activated, `null` for a create (whose created-asleep agent the refusal may name). */
export function receiveLaunchRefusal(agentId: string | null, refusal: LaunchRefusedError): void {
  handOver('launchBlocked', () => {
    const reasons = refusal.blocked?.reasons ?? []
    console.info(
      `[launchBlocked] agent=${agentId ?? 'new'} created=${refusal.createdAgentId ?? 'none'} reasons=${reasons.length} codes=${codesOf(reasons)}`,
    )
  })
}

/**
 * Hands an activation's reply to the entry points above: resolves the whole answer after handing its notices over; a structured
 * refusal is handed over and every refusal rejects unchanged. `agentId` = the agent activated, `null` for a create.
 */
export function handOverLaunchAnswer(agentId: string | null, reply: Promise<SpawnAnswer>): Promise<SpawnAnswer> {
  return reply.then(
    (answer) => {
      receiveLaunchNotices(answer.agent.id, answer.notices, answer.noticeToken, answer.noticesChanged)
      return answer
    },
    (e: unknown) => {
      if (e instanceof LaunchRefusedError) receiveLaunchRefusal(agentId, e)
      throw e
    },
  )
}

/** [`handOverLaunchAnswer`] resolving the started agent alone. */
export function handOverLaunch(agentId: string | null, reply: Promise<SpawnAnswer>): Promise<AgentInfo> {
  return handOverLaunchAnswer(agentId, reply).then((answer) => answer.agent)
}

// ADR-0550 decision 1: "Create agent" starts what it made, so its refusal is about a row no tree has acted on yet. The mounted agent
//   trees listen here, mark that row and say whether the person can see it.
type RefusedCreate = (agentId: string, refusal: LaunchRefusedError) => boolean
const refusedCreateListeners = new Set<RefusedCreate>()

/** Called for every agent the create menu made whose start was refused; returns the withdrawal (on unmount). */
export function onRefusedCreate(listener: RefusedCreate): () => void {
  refusedCreateListeners.add(listener)
  return () => {
    refusedCreateListeners.delete(listener)
  }
}

/** The start of the created agent `agentId` was refused. `false` = no tree on screen shows its row, so it must be shown elsewhere. */
export function reportRefusedCreate(agentId: string, refusal: LaunchRefusedError): boolean {
  let seen = false
  for (const listener of refusedCreateListeners) {
    handOver('refusedCreate', () => {
      if (listener(agentId, refusal)) seen = true
    })
  }
  return seen
}

/** Shown block codes of a refusal in its log line — the rest are counted. */
const LOGGED_CODES = 3

/**
 * `e` as a log argument: a launch refusal as its name, reason count, first block codes and created agent — never its message
 * (the daemon's text names item paths and a created agent's spawn error) nor the object that carries its rows.
 */
export function loggable(e: unknown): unknown {
  if (!(e instanceof LaunchRefusedError)) return e
  const reasons = e.blocked?.reasons ?? []
  const codes = reasons
    .slice(0, LOGGED_CODES)
    .map((row) => (typeof row.code === 'string' ? escapeControls(row.code) : '?'))
    .join(',')
  return `${e.name} reasons=${reasons.length} codes=${codes} created=${e.createdAgentId ?? 'none'}`
}
