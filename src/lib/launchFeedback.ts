// ADR-0491: the screen's entry points for what an activation reply carries — the launch notices of a start and the block reasons
//   of a refused one. The launch-notice popup and the block window fill them in later steps; until then they only log, and the
//   senders keep notice delivery withheld, so the daemon records no set as shown and the popup will still get it.
// Every webview activation path hands its reply here: the double-click (`spawnProfile`), the direct spawn (`spawnAgent`) and the
//   shell's `spawn_into`. A hand-over never changes the caller's outcome: a failure inside one is logged and the reply stands.
// Logs carry codes and counts only — a row's args are outside text, and a pass-through override can hold a credential.

import { LaunchRefusedError, type SpawnAnswer } from '../api/agentClient'
import type { LaunchNoticeRow } from '../api/busTypes'
import type { AgentInfo } from '../api/types'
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

/** The launch notices of `agentId`'s start, as the daemon sent them (empty = nothing to show). */
export function receiveLaunchNotices(agentId: string, notices: readonly LaunchNoticeRow[]): void {
  if (notices.length === 0) return
  handOver('launchNotices', () => {
    console.info(`[launchNotices] agent=${agentId} count=${notices.length} codes=${codesOf(notices)}`)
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
 * Hands an activation's reply to the entry points above: resolves the started agent after handing its notices over; a structured
 * refusal is handed over and every refusal rejects unchanged. `agentId` = the agent activated, `null` for a create.
 */
export function handOverLaunch(agentId: string | null, reply: Promise<SpawnAnswer>): Promise<AgentInfo> {
  return reply.then(
    (answer) => {
      receiveLaunchNotices(answer.agent.id, answer.notices)
      return answer.agent
    },
    (e: unknown) => {
      if (e instanceof LaunchRefusedError) receiveLaunchRefusal(agentId, e)
      throw e
    },
  )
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
