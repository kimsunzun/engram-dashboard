import { describe, expect, it } from 'vitest'

import { chain, holdsProblem, indexGraph, isUnused, matchingIds, neighbours, severalMounts } from './graphModel'
import { edge, node, sampleReply } from './testing/graphFixtures'

describe('graphModel', () => {
  it('gives two identical edge rows distinct ids', () => {
    const g = indexGraph({
      nodes: [node('a', 'Preset'), node('b', 'Instruction')],
      edges: [edge('a', 'b'), edge('a', 'b')],
    })
    expect(new Set(g.edges.map(e => e.id)).size).toBe(2)
  })

  it('neighbours are one edge away in either direction', () => {
    const g = indexGraph(sampleReply())
    expect(neighbours(g, 'lib/p1.preset.yaml')).toEqual(
      new Set(['lib/p1.preset.yaml', 'agent:alpha', 'lib/nested.preset.yaml', 'lib/CLAUDE.md']),
    )
  })

  it('chain walks up and down with no depth limit and skips siblings', () => {
    const g = indexGraph(sampleReply())
    expect(chain(g, 'lib/p1.preset.yaml')).toEqual(
      new Set(['lib/p1.preset.yaml', 'agent:alpha', 'lib/nested.preset.yaml', 'lib/skills/s1', 'lib/CLAUDE.md']),
    )
    expect(chain(g, 'lib/skills/s1')).toEqual(
      new Set(['lib/skills/s1', 'lib/nested.preset.yaml', 'lib/p1.preset.yaml', 'agent:alpha']),
    )
  })

  it('an agent is never unused; an item without used is', () => {
    expect(isUnused(node('agent:x', 'Agent'))).toBe(false)
    expect(isUnused(node('lib/x.md', 'Instruction', { used: null }))).toBe(true)
    expect(isUnused(node('lib/y.md', 'Instruction'))).toBe(false)
  })

  it('holdsProblem: own error or an own reference with a problem, not a mount state', () => {
    const g = indexGraph({
      nodes: [
        node('p', 'Preset'),
        node('gone', 'Missing'),
        node('bad', 'Settings', { problem: { code: 'settings-invalid', args: {} } }),
        node('down', 'Instruction', { problem: { code: 'library-unavailable', args: { mount: 'm' } } }),
      ],
      edges: [edge('p', 'gone', 'item', { problem: { code: 'not-found', args: {} } })],
    })
    expect(holdsProblem(g, 'p')).toBe(true)
    expect(holdsProblem(g, 'bad')).toBe(true)
    expect(holdsProblem(g, 'down')).toBe(false)
    expect(holdsProblem(g, 'gone')).toBe(false)
  })

  it('matchingIds is a case-insensitive name match; blank matches nothing', () => {
    const g = indexGraph(sampleReply())
    expect(matchingIds(g, 'CLAUDE')).toEqual(new Set(['lib/CLAUDE.md']))
    expect(matchingIds(g, 'claude')).toEqual(new Set(['lib/CLAUDE.md']))
    expect(matchingIds(g, '  ').size).toBe(0)
  })

  it('severalMounts counts mounts of items that are not built in', () => {
    const one = indexGraph({
      nodes: [node('lib/a', 'Instruction'), node('built-in/presets/default.yaml', 'Preset', { mount: 'built-in', builtin: true })],
      edges: [],
    })
    expect(severalMounts(one)).toBe(false)
    const two = indexGraph({
      nodes: [node('lib/a', 'Instruction'), node('work/b', 'Instruction', { mount: 'work' })],
      edges: [],
    })
    expect(severalMounts(two)).toBe(true)
  })
})
