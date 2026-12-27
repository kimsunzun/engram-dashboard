// What a window's connection band says (TRD S36 §3-2) — the shell's band plus a start attempt's cause, read by the
//   band (`ConnectionNotice`) and by the LLM's `connection.status`, so both say the same words.
// ADR-0373: `bandView` describes the cause without translating it; the text is made by `causeText` / `bandText` where it is
//   shown, so a band stays in step with a language switch and its identity (the ✕ memory) does not depend on the language.

import type { Band } from '../../src-tauri/bindings/Band'
import type { OlderSide } from '../../src-tauri/bindings/OlderSide'
import type { PhoneLinkState } from '../../src-tauri/bindings/PhoneLinkState'
import { t } from '../i18n'
import type { ConnectionState } from './agentClient'

/** What only a phone's page says: the shell's band does not tell these apart, `phoneBandView` does. */
export type PhoneBandKind = 'connecting' | 'reconnecting' | 'unreachable' | 'offline' | 'link_failed'
export type BandKind = Band['kind'] | PhoneBandKind

/** Why there is a band, untranslated: our own refusal, version, account or drive words, or the raw start error. */
export type BandCause =
  | { kind: 'refused' }
  | { kind: 'version' }
  | { kind: 'other_account' }
  | { kind: 'account_unverified' }
  | { kind: 'unprotected_volume' }
  | { kind: 'volume_unreadable' }
  | { kind: 'error'; message: string }

export interface BandView {
  kind: BandKind
  /** What follows the head, or null. */
  cause: BandCause | null
  /** The name of the PC the head is about. */
  pc?: string
  /** `not_added`: the PC let this phone in before. */
  removed?: boolean
  /** `not_added`, waiting: the ID to look for on the PC. */
  id?: string | null
  /** `other_version`: the side to update. */
  older?: OlderSide | null
}

/**
 * The band to show, or null for none. The shell decides whether there is a band (ADR-0350); `connectionError` is only
 * band ①'s cause, and only when ① carries no `refused` cause — never under another band. ②'s
 * `can_stop` is not read (ADR-0356). The account band (ADR-0395) = the daemon's listener runs under another OS account, or its
 * account could not be read; the app sent nothing. The volume band (ADR-0399) = the last start was refused before a spawn: the
 * data folder's drive does not keep file permissions (FAT / exFAT), or that could not be read. The bands of a phone's PC (no PC added · not
 * added · access off · other version) have a head of their own and no cause; a phone's page adds its own side in [`phoneBandView`].
 */
export function bandView(band: Band | null, connectionError: string | null): BandView | null {
  if (band === null) return null
  if (band.kind === 'version') return { kind: 'version', cause: { kind: 'version' } }
  if (band.kind === 'account') {
    return { kind: 'account', cause: { kind: band.unverified ? 'account_unverified' : 'other_account' } }
  }
  if (band.kind === 'volume') {
    return { kind: 'volume', cause: { kind: band.unreadable ? 'volume_unreadable' : 'unprotected_volume' } }
  }
  if (band.kind === 'no_pc_added') return { kind: 'no_pc_added', cause: null }
  if (band.kind === 'not_added') return { kind: 'not_added', cause: null, removed: band.removed }
  if (band.kind === 'access_off') return { kind: 'access_off', cause: null }
  if (band.kind === 'other_version') return { kind: 'other_version', cause: null, older: band.older }
  if (band.refused) return { kind: 'not_connected', cause: { kind: 'refused' } }
  return { kind: 'not_connected', cause: connectionError ? { kind: 'error', message: connectionError } : null }
}

/** Tries in a row that did not reach the PC before the phone says so; until then it is still connecting. */
const TRIES_BEFORE_UNREACHABLE = 3

/**
 * What a phone's page says about its connection, or null while it has nothing to say. The shell's band names what the PC answered; how the way
 * to the PC stands comes from the phone's own side (`link`, and `pcSilent` = the PC did not answer in time when Android said there is no network —
 * `store/networkCheck.ts`). No text of the PC's daemon is shown, and none of the words for a daemon on this device.
 */
// ADR-0554
export function phoneBandView(state: ConnectionState, band: Band | null, link: PhoneLinkState, pcSilent: boolean): BandView | null {
  if (link.pc === null || band?.kind === 'no_pc_added') return { kind: 'no_pc_added', cause: null }
  const standing = band !== null && ((band.kind === 'not_added' && band.removed) || band.kind === 'other_version')
  // What the PC said for good stays true without a network; everything else waits for one. A link that is up can work without what Android calls a
  //   network (the PC on this phone's own hotspot), and one that broke is noticed as lost only half a minute later — so the PC's silence decides.
  if (link.online === false && !standing && (state !== 'connected' || pcSilent)) return { kind: 'offline', cause: null }
  if (state === 'connected') return null
  if (band !== null && band.kind !== 'not_connected') {
    const view = bandView(band, null)
    return view?.kind === 'not_added' && !view.removed ? { ...view, id: link.id } : view
  }
  if (link.endpoint === 'failed') {
    return { kind: 'link_failed', cause: link.endpoint_error === null ? null : { kind: 'error', message: link.endpoint_error } }
  }
  const pc = link.pc.name
  if (band?.refused === true || link.failed_tries >= TRIES_BEFORE_UNREACHABLE) return { kind: 'unreachable', cause: null, pc }
  return state === 'reconnecting' ? { kind: 'reconnecting', cause: null } : { kind: 'connecting', cause: null, pc }
}

/** The band of this device: a phone's by its own side of the link, a PC's by the shell's band. */
export function shownBand(
  state: ConnectionState,
  band: Band | null,
  connectionError: string | null,
  { link, pcSilent }: { link: PhoneLinkState | null; pcSilent: boolean },
): BandView | null {
  return link === null ? bandView(band, connectionError) : phoneBandView(state, band, link, pcSilent)
}

/** The cause in the current UI language — a raw start error is shown as it came. */
export function causeText(cause: BandCause): string {
  switch (cause.kind) {
    case 'refused':
      return t('connection.refusedCause')
    case 'version':
      return t('connection.versionCause')
    case 'other_account':
      return t('connection.otherAccountCause')
    case 'account_unverified':
      return t('connection.accountUnverifiedCause')
    case 'unprotected_volume':
      return t('connection.unprotectedVolumeCause')
    case 'volume_unreadable':
      return t('connection.volumeUnreadableCause')
    case 'error':
      return cause.message
  }
}

/** The first sentence of the band. */
export function headText(view: BandView): string {
  switch (view.kind) {
    case 'no_pc_added':
      return t('phone.noPcAdded')
    case 'connecting':
      return t('phone.connecting', { pc: view.pc ?? '' })
    case 'reconnecting':
      return t('phone.reconnecting')
    case 'unreachable':
      return t('phone.unreachable', { pc: view.pc ?? '' })
    case 'offline':
      return t('phone.offline')
    case 'link_failed':
      return t('phone.linkFailed')
    case 'not_added':
      return view.removed ? t('phone.removed') : t('phone.waiting')
    case 'access_off':
      return t('phone.accessOff')
    case 'other_version':
      return view.older === 'app' ? t('phone.updateApp') : view.older === 'pc' ? t('phone.updatePc') : t('phone.updateEither')
    default:
      return t('connection.head')
  }
}

/** What to do while the PC has not added this phone; it stands before the ID. */
export function waitingText(view: BandView): string | null {
  return view.kind === 'not_added' && !view.removed ? t('phone.waitingHow') : null
}

/** The whole text the band shows — the head, then the cause, or how a waiting phone is added and its ID. */
// Used only by `connection.status` (`src/commands/connectionCommands.ts`); `ConnectionNotice.tsx` composes the same text in JSX from
//   `headText` + `causeText` + `waitingText` — change both so the band and the LLM say the same words (ADR-0373).
export function bandText(view: BandView): string {
  const parts = [headText(view), view.cause === null ? null : causeText(view.cause), waitingText(view), view.id ?? null]
  return parts.filter(part => part !== null).join(' ')
}
