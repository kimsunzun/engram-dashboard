import { describe, expect, it } from 'vitest'

import type { LibraryReferenceGraphOk } from '../../api/busTypes'
import { indexGraph } from './graphModel'
import { sameTexts } from './nodeText'
import { node } from './testing/graphFixtures'

// ADR-0609: a text that changed asks for a new layout, and nothing else does.
describe('sameTexts', () => {
  const down = { problem: { code: 'library-unavailable', args: {} } }
  const reply = (more: Partial<LibraryReferenceGraphOk> = {}, first = node('lib/a.md', 'Instruction')) =>
    indexGraph({ nodes: [first, node('lib/b.md', 'Skill')], edges: [], ...more })
  const state = (word: string) => [{ mount: 'lib', state: word, why: '' }] as LibraryReferenceGraphOk['unavailable']

  it('is true for the same texts whatever else changed', () => {
    expect(sameTexts(reply(), reply({}, node('lib/a.md', 'Instruction', { rev: 'r2', used: null, problem: { code: 'not-found', args: {} } })))).toBe(true)
  })

  it('sees another name and another kind', () => {
    expect(sameTexts(reply(), reply({}, node('lib/a.md', 'Instruction', { name: 'b' })))).toBe(false)
    expect(sameTexts(reply(), reply({}, node('lib/a.md', 'Unknown')))).toBe(false)
  })

  it('sees a mount state that came and one that changed', () => {
    const a = node('lib/a.md', 'Instruction', down)
    expect(sameTexts(reply(), reply({ unavailable: state('missing') }, a))).toBe(false)
    expect(sameTexts(reply({ unavailable: state('missing') }, a), reply({ unavailable: state('unreadable') }, a))).toBe(false)
  })

  it('sees the mount names that come with a second mount', () => {
    expect(sameTexts(reply(), reply({}, node('lib/a.md', 'Instruction', { mount: 'other' })))).toBe(false)
  })
})
