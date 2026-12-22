import { afterEach, describe, expect, it } from 'vitest'

import { setLanguage } from '../../i18n'
import { ko } from '../../i18n/ko'
import { mountStateCue } from './mountState'

afterEach(() => {
  setLanguage('en')
})

describe('mountStateCue (PRD R8)', () => {
  it('a usable mount or a folder inside one shows nothing', () => {
    expect(mountStateCue('ok', null)).toBeNull()
    expect(mountStateCue(null, null)).toBeNull()
    expect(mountStateCue(undefined, 'ignored')).toBeNull()
  })

  it('missing shows (missing) with the reason as the tooltip', () => {
    expect(mountStateCue('missing', 'D:/team is not a folder')).toEqual({ label: '(missing)', tooltip: 'D:/team is not a folder' })
  })

  it('every other state shows (unreadable) — the wire folds not answering and overlap into it, the reason says which', () => {
    expect(mountStateCue('unreadable', 'overlaps the mount team')).toEqual({ label: '(unreadable)', tooltip: 'overlaps the mount team' })
    expect(mountStateCue('unreadable', '')).toEqual({ label: '(unreadable)', tooltip: null })
  })

  it('follows the UI language', () => {
    setLanguage('ko')
    expect(mountStateCue('missing', null)?.label).toBe(ko.library.mountMissing)
    expect(mountStateCue('unreadable', null)?.label).toBe(ko.library.mountUnreadable)
  })
})
