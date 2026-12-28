// The band model (TRD S36 §3-2) — what each shell band says, and where a start's cause shows.

import { afterEach, describe, expect, it } from 'vitest'

import { setLanguage } from '../i18n'
import { ko } from '../i18n/ko'
import type { Band } from '../../src-tauri/bindings/Band'
import type { PhoneLinkState } from '../../src-tauri/bindings/PhoneLinkState'
import { PHONE_ID, phoneState } from '../slots/settings/phoneLink/testing/phoneLinkState'
import type { ConnectionState } from './agentClient'
import { bandText, bandView, phoneBandView, shownBand } from './connectionBand'

const HEAD = 'Could not connect to the daemon.'
const REFUSED = 'The daemon refused authentication from this app.'
const VERSION = 'The running daemon is a different version from this app. Stop the daemon, then reconnect.'
const OTHER_ACCOUNT = 'This daemon belongs to another Windows account — use a separate data folder for each account.'
const UNVERIFIED = "Could not verify the daemon's account — run the app and Engram the same way, both elevated or both not."

describe('bandView · bandText', () => {
  it('① plain with no cause = the head alone', () => {
    const view = bandView({ kind: 'not_connected', refused: false }, null)
    expect(view).toEqual({ kind: 'not_connected', cause: null })
    expect(bandText(view!)).toBe(HEAD)
  })

  it("① plain carries a failed start's cause", () => {
    const view = bandView({ kind: 'not_connected', refused: false }, 'cannot write to the folder')
    expect(view).toEqual({ kind: 'not_connected', cause: { kind: 'error', message: 'cannot write to the folder' } })
    expect(bandText(view!)).toBe(`${HEAD} cannot write to the folder`)
  })

  it('① refused shows the refusal, not the start cause', () => {
    const view = bandView({ kind: 'not_connected', refused: true }, 'cannot write to the folder')
    expect(view).toEqual({ kind: 'not_connected', cause: { kind: 'refused' } })
    expect(bandText(view!)).toBe(`${HEAD} ${REFUSED}`)
  })

  it.each([true, false])('② (can_stop %s) shows the version text and ignores the start cause', canStop => {
    const view = bandView({ kind: 'version', can_stop: canStop }, 'cannot write to the folder')
    expect(view).toEqual({ kind: 'version', cause: { kind: 'version' } })
    expect(bandText(view!)).toBe(`${HEAD} ${VERSION}`)
  })

  // ADR-0395: the shell refused the daemon listener's OS account itself — its own words, never the start cause.
  it.each([
    [false, 'other_account', OTHER_ACCOUNT],
    [true, 'account_unverified', UNVERIFIED],
  ] as const)('the account band (unverified %s) shows its own cause and ignores the start cause', (unverified, kind, text) => {
    const view = bandView({ kind: 'account', unverified }, 'cannot write to the folder')
    expect(view).toEqual({ kind: 'account', cause: { kind } })
    expect(bandText(view!)).toBe(`${HEAD} ${text}`)
  })

  it('no PC added = its own sentence without the failure head, and no start cause', () => {
    const view = bandView({ kind: 'no_pc_added' }, 'cannot write to the folder')
    expect(view).toEqual({ kind: 'no_pc_added', cause: null })
    expect(bandText(view!)).toBe('No PC added yet.')
  })

  it('no band = no view, even with a start cause', () => {
    expect(bandView(null, 'cannot write to the folder')).toBeNull()
  })
})

// ADR-0399: the start was refused before a spawn for the data folder's drive — the typed cause in the language of the moment, never
//   the start's English text.
describe('the volume band', () => {
  afterEach(() => {
    setLanguage('en')
  })

  it.each([
    [false, 'unprotected_volume', 'unprotectedVolumeCause', 'The Engram folder is on a drive that cannot keep file permissions (FAT or exFAT). Exit Engram, move the Engram folder (for a portable copy, the whole folder with the exe) to an NTFS drive, then start it again.'],
    [true, 'volume_unreadable', 'volumeUnreadableCause', 'Could not read the properties of the drive the Engram folder is on. Exit Engram, move the Engram folder (for a portable copy, the whole folder with the exe) to an NTFS drive, then start it again.'],
  ] as const)('(unreadable %s) shows its own cause in en and ko and ignores the start cause', (unreadable, kind, key, en) => {
    const view = bandView({ kind: 'volume', unreadable }, 'the data folder (E:/x) is on a drive that does not store file permissions (FAT or exFAT)')
    expect(view).toEqual({ kind: 'volume', cause: { kind } })
    expect(bandText(view!)).toBe(`${HEAD} ${en}`)
    setLanguage('ko')
    expect(bandText(view!)).toBe(`${ko.connection.head} ${ko.connection[key]}`)
  })
})

// ADR-0554: a phone's page words its own link, never the daemon's; what each answer of the PC means there = table 5.1 of the phone link's design.
describe('phoneBandView', () => {
  const PLAIN: Band = { kind: 'not_connected', refused: false }
  const says = (state: ConnectionState, band: Band | null, link: Partial<PhoneLinkState> = {}, pcSilent = false) => {
    const view = phoneBandView(state, band, phoneState(link), pcSilent)
    return view === null ? null : [view.kind, bandText(view)]
  }

  it.each<[string, ConnectionState, Band | null, Partial<PhoneLinkState>, [string, string] | null, boolean?]>([
    ['connected', 'connected', null, {}, null],
    ['no PC', 'down', { kind: 'no_pc_added' }, { pc: null }, ['no_pc_added', 'No PC added yet.']],
    ['the first try', 'down', null, {}, ['connecting', 'Connecting to desk…']],
    ['two tries failed', 'down', PLAIN, { failed_tries: 2 }, ['connecting', 'Connecting to desk…']],
    ['a lost link', 'reconnecting', null, {}, ['reconnecting', 'Reconnecting…']],
    ['a lost link, two tries failed', 'reconnecting', PLAIN, { failed_tries: 2 }, ['reconnecting', 'Reconnecting…']],
    ['three tries failed', 'reconnecting', PLAIN, { failed_tries: 3 }, ['unreachable', 'Could not connect to desk. Check that the PC is on and Engram is running.']],
    ['refused without a word about this phone', 'down', { kind: 'not_connected', refused: true }, {}, ['unreachable', 'Could not connect to desk. Check that the PC is on and Engram is running.']],
    ['no network', 'reconnecting', PLAIN, { online: false, failed_tries: 9 }, ['offline', 'No internet connection.'], true],
    ['Android sees no network and the link is up', 'connected', null, { online: false }, null],
    ['Android has not said yet', 'down', null, { online: null }, ['connecting', 'Connecting to desk…']],
    ['removed', 'down', { kind: 'not_added', removed: true }, {}, ['not_added', 'This phone was removed on the PC.']],
    ['access off', 'down', { kind: 'access_off' }, {}, ['access_off', 'Phone access is turned off on the PC.']],
    ['access off without a network', 'down', { kind: 'access_off' }, { online: false }, ['offline', 'No internet connection.'], true],
    ['access off, said after Android saw no network', 'down', { kind: 'access_off' }, { online: false }, ['access_off', 'Phone access is turned off on the PC.'], false],
    ['removed without a network', 'down', { kind: 'not_added', removed: true }, { online: false }, ['not_added', 'This phone was removed on the PC.'], true],
    ['the phone is older', 'down', { kind: 'other_version', older: 'app' }, {}, ['other_version', 'Update Engram on this phone to connect.']],
    ['the PC is older', 'down', { kind: 'other_version', older: 'pc' }, {}, ['other_version', 'Update Engram on the PC to connect.']],
  ])('%s', (_name, state, band, link, expected, pcSilent) => {
    expect(says(state, band, link, pcSilent)).toEqual(expected)
  })

  it('no network while the link still reads as up is said once the PC is silent too, and never with a network', () => {
    expect(says('connected', null, { online: false }, true)).toEqual(['offline', 'No internet connection.'])
    expect(says('connected', null, { online: true }, true)).toBeNull()
  })

  it.each<[string, Partial<PhoneLinkState>]>([
    ['', {}],
    [', also when Android sees no network but the PC answered since', { online: false }],
  ])('waiting to be added says how, with the ID to look for%s', (_when, link) => {
    const [kind, text] = says('down', { kind: 'not_added', removed: false }, link)!
    expect(kind).toBe('not_added')
    expect(text).toMatch(/^Waiting for the PC to add this phone\. On the PC, open Settings › PC connection, turn on “Allow phones to connect”/)
    expect(text.endsWith(PHONE_ID)).toBe(true)
  })

  it('an endpoint that failed is the phone\'s own trouble, with its reason', () => {
    expect(says('down', PLAIN, { endpoint: 'failed', endpoint_error: 'no key', failed_tries: 5 })).toEqual([
      'link_failed',
      'The connection could not be started on this phone. no key',
    ])
  })

  it('never speaks of a daemon', () => {
    const bands: (Band | null)[] = [null, PLAIN, { kind: 'not_connected', refused: true }, { kind: 'not_added', removed: false }, { kind: 'access_off' }, { kind: 'other_version', older: null }]
    for (const band of bands) expect(says('down', band)![1]).not.toMatch(/daemon/i)
  })

  it('a PC has no such side and keeps its own words', () => {
    expect(shownBand('down', PLAIN, 'why', { link: null, pcSilent: false })).toEqual(bandView(PLAIN, 'why'))
    expect(shownBand('down', PLAIN, 'why', { link: phoneState(), pcSilent: false })?.kind).toBe('connecting')
  })
})
