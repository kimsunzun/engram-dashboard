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
import { useAgentStore } from '../store/agentStore'
import { queueLaunchNotices } from './launchNoticeQueue'
import { escapeControls } from './launchText'
import { isNoAnswer } from './refusalCode'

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

// ADR-0550 decision 1: the daemon lists a created agent as running before it answers the create, so until then the trees show its row as a
//   launch in flight. Before the answer nothing names the agent: a new one in the folder of the create is taken for it.

/** A create in a folder, by which its agent is found while no answer names it. */
export interface Create {
  folder: string
  /** The agents listed before it. */
  before: ReadonlySet<string>
  /** The daemon it was sent to (`agentStore.daemon`): another one's lists say nothing about it. */
  daemon: number
}
/** The create each new agent belongs to: the one whose answer named it, before that the first it was taken for. ★One agent is one create's★, lost ones included. */
const makers = new Map<string, Create>()
let pendingCreates: readonly Create[] = []
let startingIds: ReadonlySet<string> = new Set()
const startingListeners = new Set<() => void>()
/** The watch on the agent lists — only while a create is pending. */
let unwatchLists: (() => void) | null = null

/** The daemon keeps a folder with "/" (`normalize_spelling`). */
const folderKey = (path: string) => path.replace(/\\/g, '/')

function listedAgents(): { id: string; cwd: string }[] {
  const { agents, profiles } = useAgentStore.getState()
  return [...agents, ...profiles]
}

/** A create in folder `cwd` about to be sent. `undefined` while the lists have not come: an agent of before could not be told from a new one. */
export function newCreate(cwd: string): Create | undefined {
  const { agentsLoaded, profilesLoaded, daemon } = useAgentStore.getState()
  for (const [id, create] of makers) if (create.daemon !== daemon) makers.delete(id)
  if (!agentsLoaded || !profilesLoaded) return undefined
  return { folder: folderKey(cwd), before: new Set(listedAgents().map(({ id }) => id)), daemon }
}

/** The agent of `create` as far as it can be known: a new one in its folder that is no other create's is taken for it. `null` = none yet. */
function agentOf(create: Create): string | null {
  if (create.daemon !== useAgentStore.getState().daemon) return null
  for (const [id, maker] of makers) if (maker === create) return id
  const id = listedAgents().find(({ id, cwd }) => !create.before.has(id) && !makers.has(id) && folderKey(cwd) === create.folder)?.id ?? null
  if (id !== null) makers.set(id, create)
  return id
}

/** Whether the agent of `create`, whose answer was lost, has appeared. A create still without an answer takes a new agent first. */
export function hasAppeared(create: Create): boolean {
  matchCreates()
  return agentOf(create) !== null
}

function setPendingCreates(next: readonly Create[]): void {
  pendingCreates = next
  if (next.length > 0) unwatchLists ??= useAgentStore.subscribe(matchCreates)
  else {
    unwatchLists?.()
    unwatchLists = null
  }
  matchCreates()
}

function matchCreates(): void {
  const ids = new Set(pendingCreates.flatMap(create => agentOf(create) ?? []))
  if (ids.size === startingIds.size && [...ids].every(id => startingIds.has(id))) return
  startingIds = ids
  for (const listener of [...startingListeners]) listener()
}

/**
 * Announces `create` (`undefined` = nothing to announce) until `start` settles, whose outcome it hands on unchanged. With several in one folder at
 * once the new agents are taken in the order they appear; an answer then ends the agent it names, a lost one the agent taken, and a failure
 * that names none gives that back.
 */
export async function announceCreate<T extends { agent: { id: string } }>(create: Create | undefined, start: Promise<T>): Promise<T> {
  if (create === undefined) return start
  setPendingCreates([...pendingCreates, create])
  /** The answer tells its agent; `null` = it made none. */
  const settled = (id: string | null) => {
    for (const [other, maker] of makers) if (maker === create) makers.delete(other)
    if (id !== null) makers.set(id, create)
  }
  try {
    const answer = await start
    settled(answer.agent.id)
    return answer
  } catch (e) {
    if (!isNoAnswer(e)) settled(e instanceof LaunchRefusedError ? e.createdAgentId : null)
    throw e
  } finally {
    setPendingCreates(pendingCreates.filter(other => other !== create))
  }
}

/** The agents of creates not answered yet — `useSyncExternalStore` pair, a new set only on a change. */
export function startingCreates(): ReadonlySet<string> {
  return startingIds
}

export function subscribeStartingCreates(listener: () => void): () => void {
  startingListeners.add(listener)
  return () => {
    startingListeners.delete(listener)
  }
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
