// ADR-0372 · ADR-0491: the words of a launch notice and of a launch-block reason (a broken library item's reason is the same one), made from the daemon's code + args through
//   `t()` (English source, ko translation) — never from the daemon's English `text`, except for a notice code this build does
//   not know (a newer daemon) or a known one whose args do not read: there that text is the only wording there is. A block
//   code this build does not know shows `launch.blockUnknown` with the code. Values from the daemon are control-escaped
//   before they are placed into a line.

import type { LaunchNoticeRow, ProblemRow } from '../api/busTypes'
import { getLanguage, t } from '../i18n'
import { displayOsPath } from './osPath'

/** Shown items before "and N more" in a long list — the daemon's own notice wording names three. */
const LISTED_AT_MOST = 3

/** Where a folder entry's listing stops — agent `launch.rs` `FOLDER_LISTING_CAP`, restated (a test reads it from there). */
// ADR-0364
export const FOLDER_LISTING_CAP = 10_000

/** The tag before a folder entry's path, and the kind tags of the two rows about no library item (agent `launch.rs`). */
const FOLDER_ITEM_PREFIX = 'folder:'
const WORKING_FOLDER_PREFIX = 'working-folder:'
const COMMAND_LINE_PREFIX = 'command-line:'

/** The two repair hints of a `tag-key-renamed` row — agent `library_commands/preset_verbs.rs` `tag_key_fix`, restated (a test reads them from there). */
export const TAG_KEY_FIX_RENAME = 'rename the key to harness'
export const TAG_KEY_FIX_REMOVE = 'remove the key — this list takes no tag'

/** `s` with every control character written as a hex escape — daemon text placed into a line that is shown or logged. */
export function escapeControls(s: string): string {
  // eslint-disable-next-line no-control-regex
  return s.replace(/[\x00-\x1f\x7f-\x9f]/g, (c) => '\\x' + c.charCodeAt(0).toString(16).padStart(2, '0'))
}

function record(args: unknown): Record<string, unknown> | null {
  return typeof args === 'object' && args !== null && !Array.isArray(args) ? (args as Record<string, unknown>) : null
}

/** The string at `key`, escaped; `null` when absent or not a string. */
function text(args: Record<string, unknown>, key: string): string | null {
  const v = args[key]
  return typeof v === 'string' ? escapeControls(v) : null
}

/** The OS path at `key` as shown (`displayOsPath`), escaped; `null` when absent or not a string. */
function osPath(args: Record<string, unknown>, key: string): string | null {
  const v = args[key]
  return typeof v === 'string' ? escapeControls(displayOsPath(v)) : null
}

/** The strings of the list at `key`, escaped — `[]` when absent, `null` when it is not a list of strings (`null` included). */
function texts(args: Record<string, unknown>, key: string): string[] | null {
  const v = args[key]
  if (v === undefined) return []
  if (!Array.isArray(v) || !v.every((item) => typeof item === 'string')) return null
  return v.map((item: string) => escapeControls(item))
}

function joined(items: readonly string[]): string {
  return items.join(', ')
}

/** At most [`LISTED_AT_MOST`] items, then "and N more". */
function shortList(items: readonly string[]): string {
  if (items.length <= LISTED_AT_MOST) return joined(items)
  return t('launch.andMore', {
    list: joined(items.slice(0, LISTED_AT_MOST)),
    count: String(items.length - LISTED_AT_MOST),
  })
}

/** The daemon's mount-state word (`not registered` · `missing` · `not a folder`) in the UI language; another word as sent. */
function mountState(message: string): string {
  switch (message) {
    case 'not registered':
      return t('launch.mountNotRegistered')
    case 'missing':
      return t('launch.mountMissing')
    case 'not a folder':
      return t('launch.mountNotAFolder')
    default:
      return message
  }
}

function hooksUntrusted(args: Record<string, unknown>): string | null {
  const list = texts(args, 'hooks')
  if (list === null) return null
  const hooks = joined(list)
  switch (args.why) {
    case 'not-listed':
      return t('launch.hooksNotListed', { hooks })
    case 'untrusted':
      return t('launch.hooksUntrusted', { hooks })
    case 'disabled':
      return t('launch.hooksDisabled', { hooks })
    case 'foreign':
      return t('launch.hooksForeign', { hooks })
    case 'unchecked': {
      const error = text(args, 'error')
      return error === null ? null : t('launch.hooksUnchecked', { error, hooks })
    }
    default:
      return null
  }
}

function hooksLeftOff(args: Record<string, unknown>, line: number | null | undefined): string | null {
  const event = text(args, 'event')
  if (event === null) return null
  // The subject is the key present — exactly one of the two, holding a string.
  const hasHook = 'hook' in args
  const hasSource = 'source' in args
  let from: string
  if (hasHook && !hasSource) {
    const hook = text(args, 'hook')
    if (hook === null) return null
    from = hook
  } else if (hasSource && !hasHook) {
    const source = text(args, 'source')
    if (source === null) return null
    from = typeof line === 'number' ? t('launch.sourceLine', { source, line: String(line) }) : source
  } else return null
  switch (args.why) {
    case 'event':
      return t('launch.hooksLeftOffEvent', { event, from })
    case 'type':
      return t('launch.hooksLeftOffType', { event, from })
    case 'field':
      return t('launch.hooksLeftOffField', { event, from })
    case 'matcher':
      return t('launch.hooksLeftOffMatcher', { event, from })
    default:
      return null
  }
}

/** `null` wherever agent `launch.rs` `own_wording` gives no wording of its own — args not an object, or not of the code's shape. */
function noticeOwnText(row: LaunchNoticeRow): string | null {
  const args = record(row.args)
  if (args === null) return null
  switch (row.code) {
    // ADR-0475
    case 'acp-no-system-prompt':
      return t('launch.acpNoSystemPrompt')
    case 'acp-instructions-deferred':
      return t('launch.acpInstructionsDeferred')
    case 'acp-resumed-without-history':
      return t('launch.acpResumedWithoutHistory')
    // harness-word-gate-begin notice-cases
    // ADR-0337
    case 'codex-terminal-omitted': {
      const instructions = texts(args, 'instructions')
      const skills = texts(args, 'skills')
      if (instructions === null || skills === null) return null
      const parts: string[] = []
      if (instructions.length > 0) parts.push(t('launch.instructionsList', { names: joined(instructions) }))
      if (skills.length > 0) parts.push(t('launch.skillsList', { names: joined(skills) }))
      return parts.length === 0
        ? t('launch.codexTerminalOmitted')
        : t('launch.codexTerminalOmittedNotApplied', { items: joined(parts) })
    }
    // ADR-0341
    case 'codex-terminal-folder-omitted': {
      const folder = osPath(args, 'folder')
      const items = texts(args, 'items')
      if (folder === null || items === null) return null
      return items.length === 0
        ? t('launch.codexTerminalFolderOmitted', { folder })
        : t('launch.codexTerminalFolderOmittedItems', { folder, items: joined(items) })
    }
    // ADR-0355
    case 'codex-same-name-skills': {
      const name = text(args, 'name')
      const paths = texts(args, 'paths')
      if (name === null || paths === null || paths.length === 0) return null
      return t('launch.codexSameNameSkills', { name, paths: joined(paths) })
    }
    // ADR-0420
    case 'codex-hooks-left-off':
      return hooksLeftOff(args, row.line)
    // ADR-0420
    case 'codex-raw-hooks-trusted': {
      const settings = args.settings
      if (!Array.isArray(settings)) return null
      const sources = settings.map((s) => {
        const setting = record(s)
        return setting === null ? null : text(setting, 'source')
      })
      if (sources.length === 0 || sources.some((s) => s === null)) return null
      return t('launch.codexRawHooksTrusted', { sources: joined(sources as string[]) })
    }
    // ADR-0420
    case 'codex-hooks-untrusted':
      // harness-word-gate-end notice-cases
      return hooksUntrusted(args)
    // ADR-0364
    case 'folder-listing-partial': {
      const folder = osPath(args, 'folder')
      return folder === null
        ? null
        : t('launch.folderListingPartial', { folder, cap: FOLDER_LISTING_CAP.toLocaleString('en-US') })
    }
    // ADR-0364
    case 'folder-listing-skipped': {
      const folder = osPath(args, 'folder')
      const paths = texts(args, 'paths')
      if (folder === null || paths === null || paths.length === 0) return null
      return t('launch.folderListingSkipped', { folder, paths: shortList(paths) })
    }
    // ADR-0361
    case 'builtin-unavailable': {
      const path = text(args, 'path')
      const why = text(args, 'why')
      return path === null || why === null ? null : t('launch.builtinUnavailable', { path, why })
    }
    // ADR-0374 · ADR-0387: `via` says where the item is listed, so a row without it is another shape.
    case 'missing-item-skipped': {
      const item = text(args, 'item')
      const via = texts(args, 'via')
      if (item === null || via === null || !('via' in args)) return null
      const preset = via.length > 0 ? via[via.length - 1] : undefined
      const place =
        preset === undefined
          ? t('launch.placeAttached')
          : typeof row.line === 'number'
            ? t('launch.placeListedLine', { preset, line: String(row.line) })
            : t('launch.placeListed', { preset })
      return item.startsWith(FOLDER_ITEM_PREFIX)
        ? t('launch.missingFolderSkipped', { folder: displayOsPath(item.slice(FOLDER_ITEM_PREFIX.length)), place })
        : t('launch.missingItemSkipped', { item, place })
    }
    // ADR-0387 · ADR-0400 decision 19
    case 'library-unavailable-skipped': {
      const mount = text(args, 'mount')
      const message = text(args, 'message')
      const items = texts(args, 'items')
      if (mount === null || message === null || items === null) return null
      const state = mountState(message)
      return items.length === 0
        ? t('launch.libraryUnavailableSkipped', { mount, state })
        : t('launch.libraryUnavailableSkippedItems', { mount, state, items: joined(items) })
    }
    default:
      return null
  }
}

/**
 * One launch notice as a line in the UI language. A code this build does not know, or a known code whose args do not
 * read, shows the daemon's own line (`text`) — the newer daemon's wording beats a blank.
 */
export function launchNoticeText(row: LaunchNoticeRow): string {
  return noticeOwnText(row) ?? escapeControls(row.text)
}

/** The path of a folder entry or of the working folder, as an OS path; `null` = the row is about something else. */
function itemPath(item: string): string | null {
  const prefix = [FOLDER_ITEM_PREFIX, WORKING_FOLDER_PREFIX].find((p) => item.startsWith(p))
  return prefix === undefined ? null : displayOsPath(item.slice(prefix.length))
}

/** What a row is about; a folder entry's and the working folder's path are shown as OS paths (`displayOsPath`). */
function itemSubject(item: string): string {
  if (item.startsWith(FOLDER_ITEM_PREFIX)) {
    return t('launch.subjectFolder', { path: displayOsPath(item.slice(FOLDER_ITEM_PREFIX.length)) })
  }
  if (item.startsWith(WORKING_FOLDER_PREFIX))
    return t('launch.subjectWorkingFolder', { path: displayOsPath(item.slice(WORKING_FOLDER_PREFIX.length)) })
  if (item.startsWith(COMMAND_LINE_PREFIX))
    return t('launch.subjectCommandLine', { harness: item.slice(COMMAND_LINE_PREFIX.length) })
  return item
}

function subjectOf(row: ProblemRow): string {
  if (row.kind === 'conflict') return joined((row.items ?? []).map((entry) => itemSubject(escapeControls(entry.item))))
  if (row.kind === 'library_unavailable') {
    const args = record(row.args)
    const mount = args === null ? null : text(args, 'mount')
    return mount === null ? t('launch.subjectLibrary') : t('launch.subjectMount', { mount })
  }
  const subject = itemSubject(escapeControls(row.item ?? ''))
  const via = (row.via ?? []).map(escapeControls)
  const line = typeof row.line === 'number' ? String(row.line) : null
  if (via.length === 0) return line === null ? subject : t('launch.subjectLine', { subject, line })
  const chain = via.join(' › ')
  return line === null
    ? t('launch.subjectVia', { subject, via: chain })
    : t('launch.subjectViaLine', { subject, via: chain, line })
}

/** The daemon's repair hint of a `tag-key-renamed` row (agent `library_commands/preset_verbs.rs` `tag_key_fix`) in the UI language; another hint as sent. */
function tagKeyFix(fix: string | null): string | null {
  switch (fix) {
    case TAG_KEY_FIX_RENAME:
      return t('launch.tagKeyFixRename')
    case TAG_KEY_FIX_REMOVE:
      return t('launch.tagKeyFixRemove')
    default:
      return fix
  }
}

/** `reason` with the daemon's detail (`message` · `why` — the parser's or the OS's own words) when it carries one. */
function withDetail(reason: string, detail: string | null): string {
  return detail === null ? reason : t('launch.withDetail', { reason, detail })
}

/** Why a library item or a launch material has a problem, in the UI language — the reason alone, without what it is about. */
export function problemReason(row: Pick<ProblemRow, 'code' | 'args'>): string {
  const args = record(row.args) ?? {}
  const message = text(args, 'message')
  const why = text(args, 'why')
  switch (row.code) {
    case 'not-found':
      return t('launch.notFound')
    case 'folder-not-found':
      return t('launch.folderNotFound')
    // ADR-0387: the wording names no cause — `why` is for the log and an LLM caller.
    case 'folder-unreadable':
      return t('launch.folderUnreadable')
    case 'yaml-syntax':
      return withDetail(t('launch.yamlSyntax'), message)
    case 'kind-unknown':
      return withDetail(t('launch.kindUnknown'), message)
    case 'wrong-kind':
      return withDetail(t('launch.wrongKind'), message)
    case 'field-invalid':
      return withDetail(t('launch.fieldInvalid'), message)
    case 'item-shape-invalid':
      return withDetail(t('launch.itemShapeInvalid'), message)
    case 'item-path-invalid':
      return withDetail(t('launch.itemPathInvalid'), why)
    case 'preset-multi-document':
      return t('launch.presetMultiDocument')
    case 'preset-cycle':
      return t('launch.presetCycle')
    case 'harness-tag-unknown': {
      const harness = text(args, 'harness')
      return harness === null ? t('launch.harnessTagUnknownBare') : t('launch.harnessTagUnknown', { harness })
    }
    case 'harness-tag-not-allowed': {
      const harness = text(args, 'harness')
      return harness === null ? t('launch.harnessTagNotAllowedBare') : t('launch.harnessTagNotAllowed', { harness })
    }
    // ADR-0448
    case 'tag-key-renamed': {
      const key = text(args, 'key')
      const reason = key === null ? t('launch.tagKeyRenamedBare') : t('launch.tagKeyRenamed', { key })
      return withDetail(reason, tagKeyFix(text(args, 'fix')))
    }
    // ADR-0441
    case 'agent-harness-unavailable': {
      const harness = text(args, 'harness')
      const reason =
        harness === null ? t('launch.agentHarnessUnavailableBare') : t('launch.agentHarnessUnavailable', { harness })
      return withDetail(reason, why)
    }
    case 'folder-path-relative':
      return t('launch.folderPathRelative')
    case 'folder-path-cli-unsafe':
      return t('launch.folderPathCliUnsafe')
    case 'skill-name-invalid': {
      const name = text(args, 'name')
      return name === null ? t('launch.skillNameInvalidBare') : t('launch.skillNameInvalid', { name })
    }
    case 'skill-name-conflict': {
      const name = text(args, 'name')
      return name === null ? t('launch.skillNameConflictBare') : t('launch.skillNameConflict', { name })
    }
    // ADR-0400 decision 19
    case 'library-unavailable':
      return withDetail(t('launch.libraryUnavailable'), message === null ? null : mountState(message))
    // ADR-0365
    case 'path-through-link':
      return t('launch.pathThroughLink')
    case 'library-read-failed':
      return withDetail(t('launch.libraryReadFailed'), why)
    // ADR-0420
    case 'hook-shape-invalid':
      return withDetail(t('launch.hookShapeInvalid'), why)
    // ADR-0420
    case 'hook-path-unsafe':
      return t('launch.hookPathUnsafe')
    // ADR-0420
    case 'hooks-not-loaded':
      return t('launch.hooksNotLoaded')
    // ADR-0583: the subject names the folder, so the reason does not repeat it.
    case 'working-folder-not-found':
      switch (args.why) {
        case 'missing':
          return t('launch.workingFolderMissing')
        case 'not a folder':
          return t('launch.workingFolderNotAFolder')
        default:
          return t('launch.folderNotFound')
      }
    // harness-word-gate-begin refusal-cases
    // ADR-0420
    case 'codex-passthrough-hooks': {
      const arg = text(args, 'arg')
      return arg === null ? t('launch.codexPassthroughHooksBare') : t('launch.codexPassthroughHooks', { arg })
    }
    // ADR-0420
    case 'codex-hooks-unreadable':
      return t('launch.codexHooksUnreadable')
    // ADR-0420
    case 'codex-hook-line-refused':
      return t('launch.codexHookLineRefused')
    case 'codex-config-not-a-list':
      return t('launch.codexConfigNotAList')
    case 'codex-config-line-invalid':
      return t('launch.codexConfigLineInvalid')
    case 'codex-config-unsafe-char':
      return t('launch.codexConfigUnsafeChar')
    case 'codex-priming-unsafe-char': {
      const char = text(args, 'char')
      return char === null ? t('launch.codexPrimingUnsafeCharBare') : t('launch.codexPrimingUnsafeChar', { char })
    }
    case 'command-line-too-long': {
      const { needed, limit } = args
      return typeof needed === 'number' && typeof limit === 'number'
        ? t('launch.commandLineTooLong', { needed: String(needed), limit: String(limit) })
        : t('launch.commandLineTooLongBare')
    }
    case 'codex-skill-file-name':
      return t('launch.codexSkillFileName')
    case 'codex-skill-no-front-matter':
      return t('launch.codexSkillNoFrontMatter')
    case 'codex-skill-front-matter':
      return withDetail(t('launch.codexSkillFrontMatter'), message)
    case 'codex-skill-name-too-long':
      return t('launch.codexSkillNameTooLong')
    case 'codex-skill-description-empty':
      return t('launch.codexSkillDescriptionEmpty')
    case 'codex-working-folder-unsafe':
      return t('launch.codexWorkingFolderUnsafe')
    // harness-word-gate-end refusal-cases
    default:
      return t('launch.blockUnknown', { code: escapeControls(row.code) })
  }
}

/** A launch-block reason's two parts in the UI language: what it is about (and the presets it came through), and why. */
export function blockReasonParts(row: ProblemRow): { subject: string; reason: string } {
  return { subject: subjectOf(row), reason: problemReason(row) }
}

/** One reason of a launch block as a line in the UI language: what it is about, then why. */
export function blockReasonText(row: ProblemRow): string {
  return t('launch.blockLine', blockReasonParts(row))
}

/**
 * One reason of a launch block as the agent tree's tooltip says it (ui-rules R50): why, and on the next line what it is about — of a folder
 * entry and the working folder the bare path.
 */
export function blockReasonTooltip(row: ProblemRow): string {
  const { subject, reason } = blockReasonParts(row)
  return `${standingAlone(reason)}\n${itemPath(escapeControls(row.item ?? '')) ?? subject}`
}

/** A `launch.*` reason, written to follow what it is about, as the start of a line: a capital in English, but not on a file name (hooks.json). */
function standingAlone(reason: string): string {
  return getLanguage() === 'en' ? reason.replace(/^[a-z]+(?= |$)/, (word) => word[0].toUpperCase() + word.slice(1)) : reason
}
