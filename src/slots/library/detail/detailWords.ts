// The detail pane's words built from codes and numbers: why a read or an open was refused, and a file size.

import { BusCommandError } from '../../../api/agentClient'
import { t } from '../../../i18n'

/**
 * The reason code of a failed read or open: a daemon refusal carries it in `args.code` (`BusCommandError`), a shell local-OS
 * refusal is `{code, args}` itself (`LocalOsRefusal`); `null` = no code (a transport failure).
 */
export function reasonCode(e: unknown): string | null {
  if (e instanceof BusCommandError) {
    const code = e.args?.code
    return typeof code === 'string' ? code : e.code
  }
  if (e !== null && typeof e === 'object' && 'code' in e && typeof e.code === 'string') return e.code
  return null
}

/** Why it failed, as a clause for the `…Failed` lines. */
export function failureWhy(e: unknown): string {
  const code = reasonCode(e)
  switch (code) {
    case null:
      return e instanceof Error ? e.message : String(e)
    case 'not-found':
      return t('libraryDetail.whyNotFound')
    case 'outside-skill-folder':
      return t('libraryDetail.whyOutsideSkillFolder')
    case 'outside-mount':
      return t('libraryDetail.whyOutsideMount')
    case 'path-alias':
      return t('libraryDetail.whyPathAlias')
    case 'cursor-invalid':
      return t('libraryDetail.whyCursorInvalid')
    case 'path-through-link':
      return t('libraryDetail.whyPathThroughLink')
    case 'library-unavailable':
      return t('libraryDetail.whyLibraryUnavailable')
    default:
      return t('libraryDetail.whyOther', { code })
  }
}

/** A byte count as a short size — bytes below 1 KB, then KB and MB with at most one decimal. */
export function formatSize(bytes: number): string {
  if (bytes < 1024) return t('libraryDetail.sizeBytes', { n: String(bytes) })
  const oneDecimal = (n: number) => String(Math.round(n * 10) / 10)
  if (bytes < 1024 * 1024) return t('libraryDetail.sizeKb', { n: oneDecimal(bytes / 1024) })
  return t('libraryDetail.sizeMb', { n: oneDecimal(bytes / (1024 * 1024)) })
}
