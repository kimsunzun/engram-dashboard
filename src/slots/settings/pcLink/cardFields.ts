// The fields of the Connection methods group, in `peers.setNetwork` field names, and their labels — a method's value goes by its method's name.

import { t } from '../../../i18n'

/** The on/off values. */
export type Method = 'lan' | 'relay_on' | 'direct' | 'lookup_on'
/** The on/off values and the typed ones. */
export type CardKey = Method | 'relay' | 'port' | 'address_lookup'

const LABEL = {
  lan: () => t('pcLink.methodLan'),
  relay_on: () => t('pcLink.methodRelay'),
  relay: () => t('pcLink.methodRelay'),
  direct: () => t('pcLink.methodDirect'),
  port: () => t('pcLink.port', { n: '' }).trim(),
  lookup_on: () => t('pcLink.methodLookup'),
  address_lookup: () => t('pcLink.methodLookup'),
} satisfies Record<CardKey, () => string>

export function isCardKey(field: string): field is CardKey {
  return Object.prototype.hasOwnProperty.call(LABEL, field)
}

export function cardFieldLabel(key: CardKey): string {
  return LABEL[key]()
}
