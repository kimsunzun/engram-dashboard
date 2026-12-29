// The delete of items of the library list into the trash of their library folder (PRD R18): what it would do, read for the question, and the act.
//   The LLM's own path is `library.delete`, with `library.deletePlan` to see it first.
// ★Only what the question named is deleted★. `items` is fixed by the caller at the person's press and never read again. A path the plan answers
//   `fail` for leaves the call before the question: its file could be back by the time of the act. The plan is then read anew for the rest, since a
//   digest stands for exactly the list it was made of, and its referrers would count for something that stays.
// ADR-0581

import { BusCommandError } from '../../../api/agentClient'
import type { DeletePlanRow, LibraryDeleteArgs, LibraryDeleteOk, LibraryDeletePlanOk } from '../../../api/busTypes'
import { agentClient } from '../../../api/clientFactory'
import { deleteReplyMap, followReply } from '../../../components/preset/draftReplies'
import { readDraftList, unsavedPaths } from '../../../components/preset/draftSummary'
import { t } from '../../../i18n'
import { atOrUnder, samePath } from '../../../lib/libraryPath'
import { isNoAnswer } from '../../../lib/refusalCode'
import { reasonCode } from '../detail/detailWords'
import type { ListItem } from './listRows'
import { leftBehind, reasonWhy } from './newItem'
import { readReferrerPlan, type ReferrerPlan } from './ReferrerList'

/** What the person is asked about. */
export interface DeleteAsk {
  /** What goes, in the order given, each with who refers to it (`null` = nothing); a path inside another given one is left out. */
  goes: { item: ListItem; plan: ReferrerPlan | null }[]
  /** Who refers to any of it. */
  plan: ReferrerPlan
  /** The daemon deletes it only with a yes: something refers to it or keys on it. */
  referenced: boolean
  /** 'detach' can be answered: some reference can be removed. */
  detachable: boolean
  /** The presets whose unsaved edits go with it; `null` = that could not be read. */
  unsaved: string[] | null
  /** It replaces a question answered a moment ago: what refers to the items, or their unsaved edits, changed in between. */
  changed: boolean
}

/** 'delete' leaves the references as they are, 'detach' removes them; `null` = the person said no. */
export type DeleteAnswer = 'delete' | 'detach' | null

/** An item that was not deleted, and why, in words. */
export interface Stayed {
  item: ListItem
  why: string
}

export interface Deleted {
  /** The paths that went, each with everything in it. */
  gone: string[]
  stayed: Stayed[]
  /** What is known not to have followed: references that were to be removed, and the unsaved drafts; `null` = nothing. */
  left: string | null
}

/** A delete of which nothing was done. `why` = the reason in words; `message` = the cause's, for the log. */
class DeleteRefused extends Error {
  constructor(
    readonly why: string,
    cause: unknown,
  ) {
    super(String(cause))
    this.name = 'DeleteRefused'
  }
}

/** Why nothing was deleted, in words. */
export function deleteFailureWhy(e: unknown): string {
  if (e instanceof DeleteRefused) return e.why
  if (!(e instanceof BusCommandError)) return e instanceof Error ? e.message : String(e)
  return stayedWhy(typeof e.args?.code === 'string' ? e.args.code : null, e.args?.args)
}

function stayedWhy(code: string | null | undefined, args: unknown): string {
  return code === 'trash-unusable' ? t('libraryList.whyTrashUnusable') : reasonWhy(code, args)
}

/** What a delete would do now: the plan of the paths that would go, and the ones that would not. */
async function foresee(items: readonly ListItem[], generation: bigint): Promise<{ paths: string[]; answer: LibraryDeletePlanOk; stayed: Stayed[] }> {
  let rest = items
  const stayed: Stayed[] = []
  for (;;) {
    const paths = rest.map(item => item.path)
    let answer: LibraryDeletePlanOk
    try {
      answer = await agentClient.busCommand('library.deletePlan', { paths, root_generation: generation })
    } catch (e) {
      // It only reads: nothing of it can still happen.
      throw isNoAnswer(e) ? new DeleteRefused(t('libraryList.whyNoAnswer'), e) : e
    }
    const rows = new Map(answer.items.map(row => [row.path, row]))
    const goes = rest.filter(item => ['delete', 'skip'].includes(rows.get(item.path)?.would ?? ''))
    for (const item of rest) {
      const reason = rows.get(item.path)?.reason
      if (!goes.includes(item)) stayed.push({ item, why: stayedWhy(reason?.code, reason?.args) })
    }
    if (goes.length === rest.length || goes.length === 0) return { paths: goes.map(item => item.path), answer, stayed }
    rest = goes
  }
}

function readPlan(row: DeletePlanRow): ReferrerPlan {
  return readReferrerPlan({ ...row })
}

/** The unsaved preset edits at or under `paths`; `null` = not known. */
async function unsavedAt(daemonId: string | null, paths: readonly string[]): Promise<string[] | null> {
  if (daemonId === null || !(await readDraftList(daemonId))) return null
  return unsavedPaths(daemonId).filter(draft => paths.some(path => atOrUnder(draft, path)))
}

/** Whether `now` holds unsaved edits that a question which named `told` did not tell of (`null` = not known). */
function losesMore(told: readonly string[] | null, now: readonly string[] | null): boolean {
  if (now === null) return told !== null
  return now.some(draft => told?.some(at => samePath(at, draft)) !== true)
}

/**
 * Deletes `items` once `confirm` said yes to what goes; `null` = it said no. `generation` = the mounts' `root_generation` at the press; `reading`
 * is told while the plan is read. Asks again, over the same items and generation, when the daemon refuses because something refers to them that the
 * question did not name, and when a preset that goes got unsaved edits while the question was open. With nothing that could go it resolves without asking. The drafts of daemon `daemonId` (`null` = not known) follow the
 * reply before it resolves (ADR-0525 decision 3).
 */
export async function deleteItems(
  items: readonly ListItem[],
  generation: bigint,
  daemonId: string | null,
  reading: (on: boolean) => void,
  confirm: (ask: DeleteAsk) => Promise<DeleteAnswer>,
): Promise<Deleted | null> {
  for (let changed = false; ; changed = true) {
    reading(true)
    let paths: string[], answer: LibraryDeletePlanOk, stayed: Stayed[], unsaved: string[] | null
    try {
      ;({ paths, answer, stayed } = await foresee(items, generation))
      unsaved = paths.length === 0 ? [] : await unsavedAt(daemonId, paths)
    } finally {
      reading(false)
    }
    if (paths.length === 0) return { gone: [], stayed, left: null }
    const { plan, plan_digest } = answer
    const read = readPlan(plan)
    const detachable = plan.presets.length > 0 || plan.agents.length > 0 || read.newAgentPresetResetsTo !== null
    const referenced = detachable || read.newAgentPreset !== null || plan.default_slot.length > 0 || plan.roles.length > 0
    const rows = new Map(answer.items.map(row => [row.path, row]))
    const said = await confirm({
      goes: items.flatMap(item => {
        const row = rows.get(item.path)
        return row?.would === 'delete' ? [{ item, plan: row.plan ? readPlan(row.plan) : null }] : []
      }),
      plan: read,
      referenced,
      detachable,
      unsaved,
      changed,
    })
    if (said === null) return null
    // The edits are in no file: the daemon knows none of them, and the drafts go with the reply.
    if (losesMore(unsaved, await unsavedAt(daemonId, paths))) continue
    const detach = said === 'detach' && detachable
    // ADR-0581 decision 4: without a referrer in the question there is no `yes`, so one that came meanwhile is refused and asked about.
    const consent: Pick<LibraryDeleteArgs, 'yes' | 'detach_refs' | 'plan_digest'> = detach ? { yes: true, detach_refs: true, plan_digest } : referenced ? { yes: true } : {}
    let done: LibraryDeleteOk
    try {
      done = await agentClient.busCommand('library.delete', { paths, root_generation: generation, ...consent })
    } catch (e) {
      if (reasonCode(e) === 'delete-unconfirmed') continue
      // The agents' store refuses without a reason code, and only what changes the agents asks it.
      if (detach && e instanceof BusCommandError && typeof e.args?.code !== 'string' && !isNoAnswer(e)) throw new DeleteRefused(t('libraryList.whyAgentsNotChanged'), e)
      throw e
    }
    const drafts = await followReply(daemonId, () => deleteReplyMap(done))
    const given = new Map(items.map(item => [item.path, item]))
    for (const row of done.items) {
      const item = given.get(row.path)
      if (item !== undefined && row.status !== 'done' && row.status !== 'skipped') stayed.push({ item, why: stayedWhy(row.code, row.args) })
    }
    return { gone: done.items.filter(row => row.status === 'done').map(row => row.path), stayed, left: leftBehind('delete', done, drafts) }
  }
}
