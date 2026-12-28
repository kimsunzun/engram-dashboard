// The page's copy of what a phone may not do equals the daemon's table, and a phone's call of one is answered here with the page's words.

import { afterEach, expect, it } from 'vitest'

import rights from '../../crates/engram-dashboard-daemon/src/phone/rights.rs?raw'
import { setLanguage } from '../i18n'
import { PC_ONLY_COMMANDS, pcOnlyRefusal } from './pcOnly'

afterEach(() => {
  delete document.documentElement.dataset.device
  setLanguage('en')
})

it('is the list of names the daemon refuses a phone', () => {
  const table = rights.slice(rights.indexOf('fn command(name: &str)'), rights.indexOf('_ => return None'))
  const refused = table.slice(table.indexOf('=> CommandRight::Allowed,'), table.indexOf('CommandRight::Refused'))
  const names = [...refused.replace(/\/\/.*$/gm, '').matchAll(/"([a-z]+\.[A-Za-z]+)"/g)].map(m => m[1])
  expect(names.length).toBeGreaterThan(5)
  expect([...PC_ONLY_COMMANDS].sort()).toEqual(names.sort())
})

it('refuses them on a phone only', () => {
  expect(pcOnlyRefusal('peer.add')).toBeNull()
  document.documentElement.dataset.device = 'phone'
  expect(pcOnlyRefusal('peer.remove')).toBeNull()
  const refusal = pcOnlyRefusal('peer.add')
  expect(refusal?.code).toBe('UNSUPPORTED')
  expect(refusal?.message).toContain('This can only be done on the PC.')
})
