// One word table for a PC's state, read by the PC connection page and the agent tree (ADR-0550).

import { afterEach, describe, expect, it } from 'vitest'

import { setLanguage, t } from '../i18n'
import { onlineKey, onlineText } from './peerWords'

afterEach(() => setLanguage('en'))

describe('onlineText', () => {
  it('has a word of its own for every state the daemon sends', () => {
    const words = ['online', 'offline', 'refused', 'version_mismatch', 'duplicate_identity', 'endpoint_error'].map(onlineText)
    expect(new Set(words).size).toBe(6)
    // The other PC has not added this one: something it still has to do, not a refusal of a person's.
    expect(onlineText('refused')).toBe('Waiting to be added')
  })

  it('shows a word this build does not know as it came, a prototype name included', () => {
    for (const word of ['someday', 'constructor']) {
      expect(onlineKey(word)).toBeUndefined()
      expect(onlineText(word)).toBe(t('peers.onlineUnknown', { word }))
    }
  })
})
