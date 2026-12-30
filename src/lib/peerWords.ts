// The words of the daemon's link vocabulary, shared by the PC connection page and the agent tree — one table, so a PC's state reads the same
//   on both. A word this build does not know shows as it came (the wire carries words, not enums).
// ADR-0394 · ADR-0550

import { t, type PlainKey, type StringKey } from '../i18n'

/** The table's key for an outside word, or `undefined` for a word this build does not know. */
export function lookup<T extends Record<string, StringKey>>(table: T, word: string): T[keyof T] | undefined {
  return Object.prototype.hasOwnProperty.call(table, word) ? table[word as keyof T] : undefined
}

/** `PeerStatePc.online` → its short word. */
const ONLINE_KEY = {
  online: 'pcLink.stateConnected',
  offline: 'pcLink.stateDisconnected',
  refused: 'peers.onlineRefused',
  version_mismatch: 'peers.onlineVersionMismatch',
  duplicate_identity: 'peers.onlineDuplicateIdentity',
  endpoint_error: 'peers.onlineEndpointError',
} as const satisfies Record<string, PlainKey>

/** Every word of `PeerStatePc.online` this build knows. */
export const ONLINE_WORDS: readonly string[] = Object.keys(ONLINE_KEY)

export function onlineKey(word: string): PlainKey | undefined {
  return lookup(ONLINE_KEY, word)
}

/** The word as plain text. */
export function onlineText(word: string): string {
  const key = onlineKey(word)
  return key === undefined ? t('peers.onlineUnknown', { word }) : t(key)
}
