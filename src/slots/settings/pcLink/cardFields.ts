// The settings of the page in the daemon's field names (`NetworkPatch::fields` in its `trusted.rs`) and their labels, those of the Connection methods group
//   apart — a method's value goes by its method's name.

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
  port: () => t('pcLink.port'),
  lookup_on: () => t('pcLink.methodLookup'),
  address_lookup: () => t('pcLink.methodLookup'),
} satisfies Record<CardKey, () => string>

export function isCardKey(field: string): field is CardKey {
  return Object.prototype.hasOwnProperty.call(LABEL, field)
}

export function cardFieldLabel(key: CardKey): string {
  return LABEL[key]()
}

const OTHER_LABEL: ReadonlyMap<string, () => string> = new Map([
  ['enabled', () => t('pcLink.switch')],
  ['phone_access', () => t('phones.access')],
  ['lan_name', () => t('pcLink.name')],
])

/** What the page calls the daemon's setting `field`; one this build does not know as it came. */
export function settingLabel(field: string): string {
  return isCardKey(field) ? cardFieldLabel(field) : (OTHER_LABEL.get(field)?.() ?? field)
}
