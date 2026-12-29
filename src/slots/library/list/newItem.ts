// "New ▸" and the rename of an item (PRD R17). New makes the item under its English default name — numbered past the names the folder
//   already shows, and again past a `name-exists` refusal (a filtered list does not show every name); its name field, as F2's and the
//   menu's, renames it. The LLM makes the same with `library.newFolder` / `library.newFile` and renames with `library.rename`.

import { BusCommandError } from '../../../api/agentClient'
import type { LibraryRenameArgs, LibraryRenameOk } from '../../../api/busTypes'
import { agentClient } from '../../../api/clientFactory'
import { followReply, moveReplyMap } from '../../../components/preset/draftReplies'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { failureWhy, reasonCode } from '../detail/detailWords'
import { namesInLine } from './namesInLine'
import { readReferrerPlan, type ReferrerPlan } from './ReferrerList'
import { firstFreeNumber, numberedName, parentFolder, type ListItem, type NewItemKind } from './listRows'

/** How many numbered names past the first free one a create tries when the daemon keeps answering `name-exists`. */
const NAME_ATTEMPTS = 20

/**
 * Makes `kind` in `folder` and resolves its library path. `taken` = the names the folder shows now; `generation` = the mounts'
 * `root_generation` the screen read (`library.status`) — a mount changed since refuses (`root-generation-stale`) instead of writing
 * into another folder.
 */
export async function createNewItem(
  folder: string,
  kind: NewItemKind,
  taken: Iterable<string>,
  generation: bigint,
): Promise<string> {
  const isFolder = kind.file === null
  // hooks.json is the marker name itself — it never takes a number.
  const first = kind.file === 'Hook' ? 1 : firstFreeNumber(kind.defaultName, isFolder, taken)
  const last = kind.file === 'Hook' ? 1 : first + NAME_ATTEMPTS - 1
  for (let n = first; ; n += 1) {
    const name = numberedName(kind.defaultName, n, isFolder)
    try {
      const made =
        kind.file === null
          ? await agentClient.busCommand('library.newFolder', { parent: folder, name, root_generation: generation })
          : await agentClient.busCommand('library.newFile', { folder, name, kind: kind.file, root_generation: generation })
      return made.path
    } catch (e) {
      if (!(e instanceof BusCommandError && isNameExists(e)) || n >= last) throw e
    }
  }
}

// A library refusal carries its word in `args.code` (`{code, args}` — the `library.*` summaries in `commands.schema.json`).
function isNameExists(e: BusCommandError): boolean {
  return e.args?.code === 'name-exists'
}

type RenameRow = LibraryRenameOk['items'][number]

/**
 * A rename the daemon answered with a row that was not done. `why` = the reason for the person; `message` = the daemon's code and
 * arguments, for the log.
 */
export class RenameRefused extends Error {
  readonly why: string

  constructor(row: RenameRow, name: string) {
    super(`${row.status} ${JSON.stringify({ code: row.code, args: row.args })}`)
    this.name = 'RenameRefused'
    this.why = refusedWhy(row, name)
  }
}

/** Why `row` was not renamed to `name`. */
function refusedWhy(row: RenameRow, name: string): string {
  return row.code === 'name-exists' ? t('libraryList.nameTaken', { name }) : reasonWhy(row.code, row.args)
}

/** A daemon reason in words — never its code: one without words of its own gives the system's (`why`). */
export function reasonWhy(code: string | null | undefined, args: unknown): string {
  switch (code) {
    case 'not-found':
    case 'path-through-link':
    case 'library-unavailable':
      return failureWhy({ code })
    case 'root-generation-stale':
      return t('agentPresetsEdit.whyStale')
    default: {
      const why = (args as Record<string, unknown> | null | undefined)?.why
      return typeof why === 'string' && why !== '' ? escapeControls(why) : t('libraryList.whyUnexpected')
    }
  }
}

/** Why a rename to `name` failed, in words, whatever way it was refused. */
export function renameFailureWhy(e: unknown, name: string): string {
  if (e instanceof RenameRefused) return e.why
  if (!(e instanceof BusCommandError)) return e instanceof Error ? e.message : String(e)
  const code = typeof e.args?.code === 'string' ? e.args.code : null
  // For a rename the one path the command judges as a whole is the new name; its `why` is the daemon's English.
  return code === 'item-path-invalid' ? t('libraryList.nameInvalid', { name }) : reasonWhy(code, e.args?.args)
}

/** The mounts changed since the generation the rename was pinned to: the same call can never go through. */
export function isStaleGeneration(e: unknown): boolean {
  return reasonCode(e) === 'root-generation-stale'
}

/** What the daemon wants answered before it renames an item others refer to. */
export interface ReferencesAsk {
  /** The skill or hook that is none any more without this file; `null` = a built-in file features look up by its path. */
  marker: 'skill' | 'hook' | null
  plan: ReferrerPlan
  /** Goes back with 'detach'; `null` = no reference can be removed. */
  digest: string | null
  /** It replaces a question answered a moment ago: what refers to the item changed in between. */
  changed: boolean
}

const ASKS: ReadonlyMap<string, ReferencesAsk['marker']> = new Map([
  ['skill-unconfirmed', 'skill'],
  ['hook-unconfirmed', 'hook'],
  ['well-known-unconfirmed', null],
])

/** The question `e` carries (`{plan, plan_digest, forms}` — `library.rename`'s summary); `null` = it is no question. */
function referencesAskOf(e: unknown): Omit<ReferencesAsk, 'changed'> | null {
  const code = e instanceof BusCommandError ? reasonCode(e) : null
  const marker = code === null ? undefined : ASKS.get(code)
  if (marker === undefined) return null
  const args = record(record((e as BusCommandError).args)?.args)
  const plan = record(args?.plan)
  if (args === null || plan === null) return null
  const detach = record(args.forms)?.detach !== undefined && typeof args.plan_digest === 'string'
  return { marker, plan: readReferrerPlan(plan), digest: detach ? (args.plan_digest as string) : null }
}

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : null
}

/** A skipped file that refers to nothing any more: gone, or no preset now. */
const REFERS_TO_NOTHING: ReadonlySet<string> = new Set(['not-found', 'wrong-kind'])

/**
 * The references a done rename did not bring along, or a delete was to remove and did not, each file with why; `null` = none is known.
 * ★A skipped row whose path is a mount's top is none of them★: every such answer has one for each mount that was never read, whether or
 * not anything there refers to the item (`walk_refs`, asset-library crate). A known referrer in such a mount has a row of its own.
 */
function referencesLeft(answer: Pick<LibraryRenameOk, 'skipped' | 'stopped' | 'unfixed'>, title: string): string | null {
  const line = (path: string | null | undefined, code: string, args: unknown) => {
    const why = reasonWhy(code, args)
    // A stop without a path is the agents' own file: its reason names it.
    return path ? `${escapeControls(path)}: ${why}` : why
  }
  const files = answer.skipped.filter(row => parentFolder(row.path) !== null && !REFERS_TO_NOTHING.has(row.code))
  const lines = files.map(row => line(row.path, row.code, row.args))
  if (answer.stopped) lines.push(line(answer.stopped.path, answer.stopped.code, answer.stopped.args))
  // ADR-0384 decision 8: the daemon goes no further than that file.
  const { presets = [], agents = [], new_agent_preset = false } = answer.unfixed ?? {}
  if (presets.length > 0) lines.push(t('libraryList.presetsNotChanged', { names: namesInLine(presets.map(escapeControls)) }))
  if (agents.length > 0) lines.push(t('libraryList.agentsNotChanged', { names: namesInLine(agents.map(agent => escapeControls(agent.name))) }))
  if (new_agent_preset) lines.push(t('libraryList.settingNotChanged', { setting: t('settings.newAgentPreset') }))
  return lines.length === 0 ? null : [title, ...lines].join('\n')
}

/** What did not follow the done `act`, for the person who did it; `drafts` = why the unsaved drafts did not (`followReply`). */
export function leftBehind(act: 'rename' | 'delete', answer: Pick<LibraryRenameOk, 'skipped' | 'stopped' | 'unfixed'>, drafts: string | null): string | null {
  const references = referencesLeft(answer, t(act === 'rename' ? 'libraryList.referencesLeft' : 'libraryList.referencesNotRemoved'))
  const unsaved = drafts === null ? null : t(act === 'rename' ? 'presetDrafts.notFollowed' : 'presetDrafts.notFollowedDelete', { why: drafts })
  const left = [references, unsaved].filter(line => line !== null)
  return left.length === 0 ? null : left.join('\n')
}

export interface Renamed {
  /** The new path. */
  path: string
  /** The file is there but no library item any more (a `.txt`, a settings file without its `kind`): no list has it, and no read finds it. */
  outside: boolean
  /** What is known not to have followed it, for the person who renamed: references, and the unsaved drafts; `null` = nothing. */
  left: string | null
}

/**
 * Whether the library knows no item at the `path` a file got; a read that failed another way does not say so. ★Not for a folder★: a plain one is
 * no item, so every read of it answers not-found, and no name takes a folder out of the library.
 */
async function isOutside(path: string): Promise<boolean> {
  try {
    await agentClient.busCommand('library.read', { path, text: false })
    return false
  } catch (e) {
    return reasonCode(e) === 'not-found'
  }
}

/**
 * Renames `item` to `name`; `generation` = the mounts' `root_generation` as its name field opened. `null` = the person
 * said no to a question of the daemon, which `confirm` shows: 'keep' leaves the references as they are, 'detach' removes them — and is
 * asked again when what refers to the item changed meanwhile. The drafts of daemon `daemonId` (`null` = not known yet) follow the
 * reply before it resolves (ADR-0525 decision 3).
 * A taken name or a failed rename is no error of the command but the `status` of its answer's row: it rejects with `RenameRefused`, the
 * drafts untouched. `skipped` is no refusal: the item has that name already (`in-place`).
 */
// ADR-0581
export async function renameItem(
  { path, folderish }: Pick<ListItem, 'path' | 'folderish'>,
  name: string,
  generation: bigint,
  daemonId: string | null,
  confirm: (ask: ReferencesAsk) => Promise<'keep' | 'detach' | null>,
): Promise<Renamed | null> {
  let consent: Pick<LibraryRenameArgs, 'yes' | 'detach_refs' | 'plan_digest'> | null = null
  for (;;) {
    let answer: LibraryRenameOk
    try {
      answer = await agentClient.busCommand('library.rename', { path, name, root_generation: generation, ...consent })
    } catch (e) {
      const ask = referencesAskOf(e)
      if (ask === null) throw e
      const said = await confirm({ ...ask, changed: consent !== null })
      if (said === null) return null
      consent = said === 'detach' && ask.digest !== null ? { yes: true, detach_refs: true, plan_digest: ask.digest } : { yes: true }
      continue
    }
    const refused = answer.items.find(row => row.status === 'conflict' || row.status === 'failed')
    if (refused !== undefined) throw new RenameRefused(refused, name)
    const drafts = await followReply(daemonId, () => moveReplyMap(answer))
    const parent = parentFolder(path)
    const to = parent === null ? name : `${parent}/${name}`
    return { path: to, outside: !folderish && (await isOutside(to)), left: leftBehind('rename', answer, drafts) }
  }
}
