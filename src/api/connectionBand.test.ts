// The band model (TRD S36 §3-2) — what each shell band says, and where a start's cause shows.

import { afterEach, describe, expect, it } from 'vitest'

import { setLanguage } from '../i18n'
import { ko } from '../i18n/ko'
import { bandText, bandView } from './connectionBand'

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
