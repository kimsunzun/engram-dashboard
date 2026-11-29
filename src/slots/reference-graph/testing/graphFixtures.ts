// Test rows for the reference graph viewer tests.

import type {
  GraphEdgeRow,
  GraphNodeKind,
  GraphNodeRow,
  LibraryReferenceGraphOk,
} from '../../../api/busTypes'

export function node(id: string, kind: GraphNodeKind, more: Partial<GraphNodeRow> = {}): GraphNodeRow {
  const name = id.startsWith('agent:') ? id.slice('agent:'.length) : id.slice(id.lastIndexOf('/') + 1)
  return { id, kind, name, ...(kind === 'Agent' ? {} : { mount: 'lib', used: true }), ...more }
}

export function edge(from: string, to: string, via = 'item', more: Partial<GraphEdgeRow> = {}): GraphEdgeRow {
  return { from, to, via, ...more }
}

/**
 * agent:alpha → p1, p2 · agent:beta → p2 · p1 → nested → s1 · p1 → CLAUDE.md · p2 → h1, settings.json ·
 * old.md unused and unlinked.
 */
export function sampleReply(): LibraryReferenceGraphOk {
  return {
    nodes: [
      node('agent:alpha', 'Agent'),
      node('agent:beta', 'Agent'),
      node('lib/p1.preset.yaml', 'Preset', { name: 'p1' }),
      node('lib/p2.preset.yaml', 'Preset', { name: 'p2' }),
      node('lib/nested.preset.yaml', 'Preset', { name: 'nested' }),
      node('lib/CLAUDE.md', 'Instruction', { rev: 'r1' }),
      node('lib/skills/s1', 'Skill'),
      node('lib/hooks/h1', 'Hook'),
      node('lib/settings.json', 'Settings'),
      node('lib/old.md', 'Instruction', { used: null }),
    ],
    edges: [
      edge('agent:alpha', 'lib/p1.preset.yaml', 'attach'),
      edge('agent:alpha', 'lib/p2.preset.yaml', 'attach'),
      edge('agent:beta', 'lib/p2.preset.yaml', 'attach'),
      edge('lib/p1.preset.yaml', 'lib/nested.preset.yaml', 'nest'),
      edge('lib/nested.preset.yaml', 'lib/skills/s1'),
      edge('lib/p1.preset.yaml', 'lib/CLAUDE.md'),
      edge('lib/p2.preset.yaml', 'lib/hooks/h1'),
      edge('lib/p2.preset.yaml', 'lib/settings.json'),
    ],
  }
}
