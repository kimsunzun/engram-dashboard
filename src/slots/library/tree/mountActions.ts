// The tree pane's mount commands — each is the daemon bus command the LLM sends (`library.addMount` · `renameMount` ·
//   `relocateMount` · `removeMount` · `refresh`), and the wording of their refusals. A mount change raises the library's
//   `root_generation` and changes what every read answers, and a refresh re-reads the disk, so each marks the library reads stale
//   on success.
// ADR-0400 · ADR-0405 · ADR-0407

import { BusCommandError } from '../../../api/agentClient'
import type { LibraryRefreshOk, LibraryRestoreDeletedDefaultsOk } from '../../../api/busTypes'
import { agentClient } from '../../../api/clientFactory'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { isNoAnswer } from '../../../lib/refusalCode'
import { invalidateLibrary } from '../libraryQueries'

/** The library refusal word (`args.code` of the bus refusal — `mount-name-taken` …); `null` for any other failure. */
export function refusalWord(e: unknown): string | null {
  if (!(e instanceof BusCommandError)) return null
  const word = e.args?.code
  return typeof word === 'string' ? word : null
}

/** The refusal's own arguments (`args.args`) — daemon output, read as untrusted. */
function refusalArgs(e: unknown): Record<string, unknown> {
  const inner = e instanceof BusCommandError ? e.args?.args : null
  return typeof inner === 'object' && inner !== null && !Array.isArray(inner) ? (inner as Record<string, unknown>) : {}
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

/** One line for a failed mount command or refresh: the refusal's wording when it is one of theirs, else the error as it came. */
export function mountFailureText(e: unknown): string {
  const args = refusalArgs(e)
  switch (refusalWord(e)) {
    case 'mount-name-invalid':
      return t('libraryMount.nameInvalid')
    case 'mount-name-taken':
      return t('libraryMount.nameTaken', { name: text(args.name) })
    case 'mount-overlaps':
      return t('libraryMount.overlaps', { mount: text(args.mount) })
    case 'library-config-read-only':
      return t('libraryMount.configReadOnly')
    case 'library-root-unusable':
      return t('libraryMount.rootUnusable')
    case 'library-unavailable':
      return t('libraryMount.unavailable')
    case 'library-config-write-failed':
      return t('libraryMount.configWriteFailed')
    case 'mount-not-found':
      return t('libraryMount.notFound', { mount: text(args.mount) })
    case 'mount-unusable':
      return t('libraryMount.unusable', { mount: text(args.mount) })
    case 'item-path-invalid':
      return t('libraryMount.pathInvalid')
    default:
      return t('libraryTree.failed', { err: failureOf(e) })
  }
}

/** [`mountFailureText`] of a command that changes the library: one that got no answer may have been carried out. */
export function mountChangeFailureText(e: unknown): string {
  return isNoAnswer(e) ? t('pcLink.noAnswerChange') : mountFailureText(e)
}

// The shell's local OS refusal (the folder picker) is a plain `{code, args}` object, not an Error.
function failureOf(e: unknown): string {
  if (e instanceof Error) return e.message
  const code = typeof e === 'object' && e !== null ? (e as { code?: unknown }).code : undefined
  return typeof code === 'string' ? code : String(e)
}

async function thenStale<T>(done: Promise<T>): Promise<T> {
  const answer = await done
  void invalidateLibrary()
  return answer
}

export function addMount(name: string, path: string): Promise<unknown> {
  return thenStale(agentClient.busCommand('library.addMount', { name, path }))
}

export function relocateMount(mount: string, path: string): Promise<unknown> {
  return thenStale(agentClient.busCommand('library.relocateMount', { mount, path }))
}

export function removeMount(mount: string): Promise<unknown> {
  return thenStale(agentClient.busCommand('library.removeMount', { mount }))
}

/** `folder` = a mount or a folder in one; `null` = the whole library. */
export function refreshLibrary(folder: string | null): Promise<LibraryRefreshOk> {
  return thenStale(agentClient.busCommand('library.refresh', { folder }))
}

/** "Restore deleted defaults" (ADR-0515 decision 4): every file Engram ships that is missing from `built-in` copied back. */
export function restoreDeletedDefaults(): Promise<LibraryRestoreDeletedDefaultsOk> {
  return thenStale(agentClient.busCommand('library.restoreDeletedDefaults', {}))
}

/** A notice for the person who clicked: a line and, one per row, the path and why (daemon output, escaped). */
export interface MenuNotice {
  text: string
  detail: string
}

/**
 * What a "Restore deleted defaults" reply leaves to tell the person who clicked (failure reporting rule a): the files it did not
 * copy back (`skipped`), also when others were — `null` = nothing skipped. Both menus that offer it show this.
 */
export function restoreDeletedNotice(answer: LibraryRestoreDeletedDefaultsOk): MenuNotice | null {
  if (answer.skipped.length === 0) return null
  return {
    text: t('libraryTree.restoreDeletedSkipped', { count: String(answer.skipped.length), restored: String(answer.restored.length) }),
    detail: answer.skipped
      .map(row => {
        const why = (row.args as Record<string, unknown> | null)?.why
        return escapeControls(`${row.path}: ${typeof why === 'string' ? `${row.code} — ${why}` : row.code}`)
      })
      .join('\n'),
  }
}

/** What a mount rename would do, as the daemon's plan names it (`library.renameMount` summary). */
export interface RenamePlan {
  /** Per mount, the preset files to rewrite; `git` = the mount is in a git working tree (`null` = could not be told). */
  files: { mount: string; git: boolean | null; paths: string[] }[]
  /** Mounts that cannot be read and the files in them left as they are; `paths: null` = never walked, unknown. */
  unread: { mount: string; state: string; why: string | null; paths: string[] | null }[]
  /** The names of the agents re-pointed. */
  agents: string[]
  alreadyPointing: { presets: number; agents: number }
}

/** A plan to confirm; `changed` = it replaces one confirmed a moment ago (the library changed in between). */
export interface RenameAsk {
  from: string
  to: string
  plan: RenamePlan
  changed: boolean
}

export type RenameOutcome = { kind: 'renamed' } | { kind: 'cancelled' } | { kind: 'stopped'; why: string }

interface PlanTokens {
  rootGeneration: number
  digest: string
}

function records(value: unknown): Record<string, unknown>[] {
  return Array.isArray(value) ? value.filter((v): v is Record<string, unknown> => typeof v === 'object' && v !== null) : []
}

function strings(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : []
}

function count(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : 0
}

/**
 * The plan of a rename the daemon wants confirmed: `mount-rename-unconfirmed` `{plan, root_generation, plan_digest}`, or a stale
 * confirmation `root-generation-stale` `{current, plan, plan_digest}` (a fresh plan). `null` for any other failure.
 */
export function renamePlanOf(e: unknown): { plan: RenamePlan; tokens: PlanTokens } | null {
  const word = refusalWord(e)
  if (word !== 'mount-rename-unconfirmed' && word !== 'root-generation-stale') return null
  const args = refusalArgs(e)
  const generation = word === 'mount-rename-unconfirmed' ? args.root_generation : args.current
  const raw = args.plan
  if (typeof generation !== 'number' || typeof args.plan_digest !== 'string' || typeof raw !== 'object' || raw === null) return null
  const plan = raw as Record<string, unknown>
  const pointing = typeof plan.already_pointing === 'object' && plan.already_pointing !== null ? (plan.already_pointing as Record<string, unknown>) : {}
  return {
    plan: {
      files: records(plan.files).map(f => ({ mount: text(f.mount), git: typeof f.git === 'boolean' ? f.git : null, paths: strings(f.paths) })),
      unread: records(plan.unread).map(u => ({
        mount: text(u.mount),
        state: text(u.state),
        why: typeof u.why === 'string' ? u.why : null,
        paths: Array.isArray(u.paths) ? strings(u.paths) : null,
      })),
      agents: records(plan.agents).map(a => text(a.name)),
      alreadyPointing: { presets: count(pointing.presets), agents: count(pointing.agents) },
    },
    tokens: { rootGeneration: generation, digest: args.plan_digest },
  }
}

/**
 * Renames `mount` to `to`. When the daemon answers with a plan to confirm, `confirm` shows it; a confirmed plan is sent back with
 * its tokens, and a plan the library outran comes back fresh to be confirmed again. Rejects with the refusal otherwise.
 */
// ADR-0400 decision 12
export async function renameMount(mount: string, to: string, confirm: (ask: RenameAsk) => Promise<boolean>): Promise<RenameOutcome> {
  let tokens: PlanTokens | null = null
  for (;;) {
    const confirmed: PlanTokens | null = tokens
    try {
      const answer = await thenStale(
        agentClient.busCommand('library.renameMount', {
          mount,
          to,
          ...(confirmed === null
            ? {}
            : // The generated type says bigint (u64); the wire carries it as the JSON number the plan answered.
              { yes: true, root_generation: confirmed.rootGeneration as unknown as bigint, plan_digest: confirmed.digest }),
        }),
      )
      return answer.stopped ? { kind: 'stopped', why: answer.stopped.message } : { kind: 'renamed' }
    } catch (e) {
      const asked = renamePlanOf(e)
      if (asked === null) throw e
      if (!(await confirm({ from: mount, to, plan: asked.plan, changed: confirmed !== null }))) return { kind: 'cancelled' }
      tokens = asked.tokens
    }
  }
}
