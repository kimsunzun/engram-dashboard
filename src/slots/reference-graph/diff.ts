// Compares a new graph with the one on screen: a different node or edge id set is a structural change (re-layout and animate);
//   the same sets flash the nodes whose data changed, and keep every position unless a text needs another column width.

import type { GraphIndex } from './graphModel'

export interface GraphDiff {
  structural: boolean
  /** Nodes in both graphs whose `rev`, `problem` or `name` changed. */
  changed: string[]
}

export function diffGraph(prev: GraphIndex | null, next: GraphIndex): GraphDiff {
  if (prev === null) return { structural: true, changed: [] }
  const structural =
    !sameSet(new Set(prev.nodes.keys()), new Set(next.nodes.keys())) ||
    !sameSet(new Set(prev.edges.map(e => e.id)), new Set(next.edges.map(e => e.id)))
  const changed: string[] = []
  for (const [id, node] of next.nodes) {
    const old = prev.nodes.get(id)
    if (!old) continue
    if (
      (old.rev ?? null) !== (node.rev ?? null) ||
      old.name !== node.name ||
      JSON.stringify(old.problem ?? null) !== JSON.stringify(node.problem ?? null)
    ) {
      changed.push(id)
    }
  }
  return { structural, changed }
}

function sameSet(a: ReadonlySet<string>, b: ReadonlySet<string>): boolean {
  if (a.size !== b.size) return false
  for (const k of a) if (!b.has(k)) return false
  return true
}
