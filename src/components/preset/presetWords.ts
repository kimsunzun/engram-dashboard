// The preset editor's words built from a daemon refusal — why a read or a save did not go through — and the section titles.

import { BusCommandError } from '../../api/agentClient'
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
    case 'mount-read-only':
      return t('presetEditor.whyReadOnly')
    case 'root-generation-stale':
      return t('presetEditor.whyGenerationStale')
    default:
      return t('presetEditor.whyOther', { code: escapeControls(code) })
  }
}
