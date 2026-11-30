// The reference graph as the viewer holds it: the daemon's reply indexed for lookups, plus the graph walks the screen needs.
// ADR-0427: the daemon judges every fact (problems, unused, mount state); this file only reads them — it never re-judges.

import type {
  GraphEdgeRow,
  GraphNodeKind,
  GraphNodeRow,
  LibraryReferenceGraphOk,
} from '../../api/busTypes'

/** A node's `problem` code when its mount cannot be read — the node is then marked with the mount's state, not as broken. */
export const LIBRARY_UNAVAILABLE = 'library-unavailable'

/** The kinds the toolbar toggles (and its legend), in toolbar order. `Missing` and `Unknown` are always drawn. */
export const TOGGLE_KINDS = ['Agent', 'Preset', 'Instruction', 'Skill', 'Hook', 'Settings', 'Folder'] as const
export type ToggleKind = (typeof TOGGLE_KINDS)[number]

export function isToggleKind(kind: GraphNodeKind): kind is ToggleKind {
  return (TOGGLE_KINDS as readonly string[]).includes(kind)
}

export interface GraphEdge {
  /** Built from the row (the reply has no edge id); a repeated identical row gets an occurrence suffix. */
  id: string
  row: GraphEdgeRow
}

export interface GraphIndex {
  /** In reply order. */
  nodes: ReadonlyMap<string, GraphNodeRow>
  edges: readonly GraphEdge[]
  out: ReadonlyMap<string, readonly GraphEdge[]>
  in: ReadonlyMap<string, readonly GraphEdge[]>
  /** Mount name → its state word (`missing` · `unreadable`) for the mounts the reply names as unavailable. */
  mountState: ReadonlyMap<string, string>
}

export function indexGraph(reply: LibraryReferenceGraphOk): GraphIndex {
  const nodes = new Map<string, GraphNodeRow>()
  for (const node of reply.nodes) nodes.set(node.id, node)
  const seen = new Map<string, number>()
  const edges: GraphEdge[] = []
  const out = new Map<string, GraphEdge[]>()
  const inn = new Map<string, GraphEdge[]>()
  for (const row of reply.edges) {
    const base = JSON.stringify([row.from, row.to, row.via, row.backend ?? null])
    const n = seen.get(base) ?? 0
    seen.set(base, n + 1)
    const edge = { id: n === 0 ? base : `${base}#${n}`, row }
    edges.push(edge)
    push(out, row.from, edge)
    push(inn, row.to, edge)
  }
  const mountState = new Map<string, string>()
  for (const m of reply.unavailable ?? []) mountState.set(m.mount, m.state)
  return { nodes, edges, out, in: inn, mountState }
}

function push<K, V>(map: Map<K, V[]>, key: K, value: V): void {
  const list = map.get(key)
  if (list) list.push(value)
  else map.set(key, [value])
}

/** The node and every node one edge away, either direction. */
export function neighbours(g: GraphIndex, id: string): Set<string> {
  const set = new Set([id])
  for (const e of g.out.get(id) ?? []) set.add(e.row.to)
  for (const e of g.in.get(id) ?? []) set.add(e.row.from)
  return set
}

/** The node's whole chain: everything it reaches and everything that reaches it, with no depth limit (siblings are not walked). */
export function chain(g: GraphIndex, id: string): Set<string> {
  const set = new Set([id])
  walk(g.out, id, e => e.row.to, set)
  walk(g.in, id, e => e.row.from, set)
  return set
}

function walk(
  adj: ReadonlyMap<string, readonly GraphEdge[]>,
  start: string,
  next: (e: GraphEdge) => string,
  into: Set<string>,
): void {
  const seen = new Set([start])
  const queue = [start]
  while (queue.length > 0) {
    const cur = queue.shift()!
    for (const e of adj.get(cur) ?? []) {
      const n = next(e)
      if (seen.has(n)) continue
      seen.add(n)
      into.add(n)
      queue.push(n)
    }
  }
}

/** An agent is never `used` (nothing refers to it), so it never counts as unused. */
export function isUnused(node: GraphNodeRow): boolean {
  return node.kind !== 'Agent' && !node.used
}

export function inUnusableMount(node: GraphNodeRow): boolean {
  return node.problem?.code === LIBRARY_UNAVAILABLE
}

/** The node's own error (not its mount's state), or a reference of its own that carries one. */
export function holdsProblem(g: GraphIndex, id: string): boolean {
  const node = g.nodes.get(id)
  if (node?.problem && !inUnusableMount(node)) return true
  return (g.out.get(id) ?? []).some(e => e.row.problem != null)
}

/** Case-insensitive name match; an empty (or blank) query matches nothing. */
export function matchingIds(g: GraphIndex, query: string): Set<string> {
  const q = query.trim().toLowerCase()
  const set = new Set<string>()
  if (q === '') return set
  for (const node of g.nodes.values()) if (node.name.toLowerCase().includes(q)) set.add(node.id)
  return set
}

/** More than one mount among the items that are not built in — then each node shows its mount name. */
export function severalMounts(g: GraphIndex): boolean {
  const mounts = new Set<string>()
  for (const node of g.nodes.values()) if (node.mount && !node.builtin) mounts.add(node.mount)
  return mounts.size > 1
}
