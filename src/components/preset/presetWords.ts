// The preset editor's words built from a daemon refusal — why a read or a save did not go through — and the section titles.

import { BusCommandError } from '../../api/agentClient'
import { DRAFT_GONE, draftFailureText, draftRefusalCode, type SaveOutcome } from '../../api/presetDrafts'
import { t, type StringKey } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { reasonCode } from '../../lib/refusalCode'
import type { DraftSection } from './presetDraft'

/** The title of each section — also the list name in a refused save's line. */
export const SECTION_TITLES = {
  presets: 'presetEditor.sectionPresets',
  instructions: 'presetEditor.sectionInstructions',
  skills: 'presetEditor.sectionSkills',
  hooks: 'presetEditor.sectionHooks',
  settings: 'presetEditor.sectionSettings',
  folders: 'presetEditor.sectionFolders',
} as const satisfies Record<DraftSection, StringKey>

/** The daemon's list word in the UI language; another word as sent, escaped. */
export function listTitle(list: unknown): string {
  return typeof list === 'string' && Object.prototype.hasOwnProperty.call(SECTION_TITLES, list)
    ? t(SECTION_TITLES[list as DraftSection])
    : escapeControls(String(list))
}

/** `preset-save-refused` lists each mismatch as `{list, path, code}`. */
function refusedItems(e: BusCommandError): string {
  const items = Array.isArray(e.args?.items) ? (e.args.items as unknown[]) : []
  return items
    .map(item => {
      const { list, path, code } = (item ?? {}) as Record<string, unknown>
      return t('presetEditor.refusedItem', {
        list: listTitle(list),
        path: escapeControls(String(path)),
        code: escapeControls(String(code)),
      })
    })
    .join('; ')
}

/** Why a preset read or save did not go through, as the clause of the `…Failed` lines. */
export function failureText(e: unknown): string {
  const code = reasonCode(e)
  switch (code) {
    case null:
      return escapeControls(e instanceof Error ? e.message : String(e))
    case 'preset-save-refused':
      return t('presetEditor.whyRefusedItems', { items: refusedItems(e as BusCommandError) })
    case 'not-found':
      return t('presetEditor.whyNotFound')
    case 'library-unavailable':
      return t('presetEditor.whyLibraryUnavailable')
    case 'root-generation-stale':
      return t('presetEditor.whyGenerationStale')
    // Only a save meets it here: the shell sends no `base_rev`, so the file moved while the daemon was saving, and a new save goes through.
    case 'rev-mismatch':
      return t('presetEditor.whyRevMismatch')
    default:
      return t('presetEditor.whyOther', { code: escapeControls(code) })
  }
}

/** Why a save the shell performed did not go through, as the clause of the `saveFailed` line; `null` = it did (or there was nothing to save). */
export function saveOutcomeText(outcome: SaveOutcome): string | null {
  switch (outcome.outcome) {
    case 'saved':
    case 'clean':
      return null
    case 'busy':
      return t('presetDrafts.whyBusy')
    case 'refused':
      return failureText(new BusCommandError({ code: outcome.code, message: outcome.message, args: outcome.args ?? undefined }))
    case 'no-answer':
      return t('presetDrafts.whyNoAnswer')
    case 'daemon-changed':
      return t('presetDrafts.whyDaemonChanged', { connected: escapeControls(outcome.connected) })
    case 'daemon-unknown':
      return t('presetDrafts.whyDaemonUnknown', { why: escapeControls(outcome.message) })
    case 'link-changed':
      return t('presetDrafts.whyLinkChanged')
    case 'changed-meanwhile':
      return t('presetDrafts.whyChangedMeanwhile')
    case 'read-failed':
      return t('presetDrafts.whyReadFailed', { why: escapeControls(outcome.message) })
    case 'gone':
      return t('presetDrafts.whyGone')
  }
}

/**
 * The line a close question shows after its [Save] when the close does not go on; `null` = it goes on — the shell saved what was
 * shown, or there was nothing to save (ADR-0338 decision 7).
 */
export function closeSaveText(outcome: SaveOutcome): string | null {
  if (outcome.outcome === 'saved') return outcome.same ? null : t('presetDrafts.savedOlder')
  const why = saveOutcomeText(outcome)
  return why === null ? null : t('presetEditor.saveFailed', { why })
}

/** Why a draft command was refused (`DraftRefusal`) or did not reach the shell. */
export function draftRefusalText(e: unknown): string {
  const code = draftRefusalCode(e)
  if (code === DRAFT_GONE) return t('presetDrafts.whyGone')
  if (code === 'quitting') return t('presetDrafts.whyQuitting')
  return escapeControls(draftFailureText(e))
}
