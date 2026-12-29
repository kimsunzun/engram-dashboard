// Names in one line of a question or a notice of the library list: the first ones, and how many more there are.

import { t } from '../../../i18n'

/** How many names are listed before the rest is counted. */
export const NAMES_SHOWN = 10

export function namesInLine(names: readonly string[]): string {
  const more = names.length - NAMES_SHOWN
  return [...names.slice(0, NAMES_SHOWN), ...(more > 0 ? [t('pcLink.andMore', { count: String(more) })] : [])].join(', ')
}
