// ADR-0512: the Connection methods card's fields, in card order and in `peers.setNetwork` field names — what the card drafts
//   (`PcConnectionTab.tsx`) and what the leave prompt names when two panels hold different values for one (`../LeavePrompt.tsx`).

import { t } from '../../../i18n'

/** The card's on/off values. */
export type Method = 'lan' | 'relay_on' | 'direct' | 'lookup_on'
/** The card's on/off values and its typed values. */
export type CardKey = Method | 'relay' | 'port' | 'address_lookup'
/** The card's fields in card order — a patch lists its fields in this order. */
export const CARD_KEYS: readonly CardKey[] = ['lan', 'relay_on', 'relay', 'direct', 'port', 'lookup_on', 'address_lookup']

export function isMethod(key: string): key is Method {
  return key === 'lan' || key === 'relay_on' || key === 'direct' || key === 'lookup_on'
}

/** The card's label of a field — a method's value field goes by its method's name, as the card shows it. */
export function cardFieldLabel(key: CardKey): string {
  switch (key) {
    case 'lan':
      return t('pcLink.methodLan')
    case 'relay_on':
    case 'relay':
      return t('pcLink.methodRelay')
    case 'direct':
      return t('pcLink.methodDirect')
    case 'port':
      return t('pcLink.port', { n: '' }).trim()
    case 'lookup_on':
    case 'address_lookup':
      return t('pcLink.methodLookup')
  }
}
