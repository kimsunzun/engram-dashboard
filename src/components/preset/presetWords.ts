// The preset editor's words built from a daemon refusal: why a read or a save did not go through.

import { BusCommandError } from '../../api/agentClient'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'

/** A daemon refusal's reason code — in `args.code` when it carries one, else the error code; `null` = no refusal (transport). */
function reasonCode(e: unknown): string | null {
  if (!(e instanceof BusCommandError)) return null
  const code = e.args?.code
  return typeof code === 'string' ? code : e.code
}

/** `preset-save-refused` lists each mismatch as `{list, path, code}`. */
function refusedItems(e: BusCommandError): string {
  const items = Array.isArray(e.args?.items) ? (e.args.items as unknown[]) : []
  return items
    .map(item => {
      const { list, path, code } = (item ?? {}) as Record<string, unknown>
      return t('presetEditor.refusedItem', {
        list: escapeControls(String(list)),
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
    default:
      return t('presetEditor.whyOther', { code: escapeControls(code) })
  }
}
