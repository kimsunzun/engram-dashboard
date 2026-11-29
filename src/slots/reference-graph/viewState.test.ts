import { describe, expect, it } from 'vitest'

import { indexGraph } from './graphModel'
import { edge, node, sampleReply } from './testing/graphFixtures'
import { deriveVisuals, INITIAL_VIEW, pruneHidden, searchClearPlan, viewReducer, type ViewState } from './viewState'

const g = indexGraph(sampleReply())
const P1 = 'lib/p1.preset.yaml'
const P2 = 'lib/p2.preset.yaml'
const edgeId = (from: string, to: string) => g.edges.find(e => e.row.from === from && e.row.to === to)!.id

function lit(state: ViewState): string[] {
  return [...deriveVisuals(g, state).nodes].filter(([, v]) => !v.dimmed && !v.hidden).map(([id]) => id).sort()
}
function hidden(state: ViewState): string[] {
  return [...deriveVisuals(g, state).nodes].filter(([, v]) => v.hidden).map(([id]) => id).sort()
}

describe('viewReducer + deriveVisuals', () => {
  it('nothing done: every node lit, none hidden', () => {
    expect(lit(INITIAL_VIEW)).toHaveLength(g.nodes.size)
    expect(hidden(INITIAL_VIEW)).toEqual([])
  })

  it('click highlights the node and its direct neighbours and dims the rest; empty click clears', () => {
    const clicked = viewReducer(INITIAL_VIEW, { type: 'click', id: P1 })
    expect(lit(clicked)).toEqual(['agent:alpha', 'lib/CLAUDE.md', 'lib/nested.preset.yaml', P1].sort())
    const v = deriveVisuals(g, clicked)
    expect(v.nodes.get(P1)!.selected).toBe(true)
    expect(v.edges.get(edgeId('agent:alpha', P1))).toEqual({ hidden: false, dimmed: false, lit: true })
    // Two neighbours of the selected node joined by an edge of their own: that edge is not a direct one, so it dims.
    expect(v.edges.get(edgeId('agent:alpha', P2))!.dimmed).toBe(true)
    expect(v.edges.get(edgeId(P2, 'lib/hooks/h1'))!.dimmed).toBe(true)
    const cleared = viewReducer(clicked, { type: 'paneClick' })
    expect(cleared.selected).toBeNull()
    expect(lit(cleared)).toHaveLength(g.nodes.size)
  })

  it('focus shows only the whole chain, both directions, and exitFocus shows all again', () => {
    const focused = viewReducer(INITIAL_VIEW, { type: 'focus', id: 'lib/nested.preset.yaml' })
    expect(focused.fitted).toBe(false)
    const shown = [...g.nodes.keys()].filter(id => !hidden(focused).includes(id)).sort()
    expect(shown).toEqual(['agent:alpha', P1, 'lib/nested.preset.yaml', 'lib/skills/s1'].sort())
    const v = deriveVisuals(g, focused)
    expect(v.edges.get(edgeId(P1, 'lib/CLAUDE.md'))!.hidden).toBe(true)
    expect(v.edges.get(edgeId(P1, 'lib/nested.preset.yaml'))!.hidden).toBe(false)
    expect(hidden(viewReducer(focused, { type: 'exitFocus' }))).toEqual([])
  })

  it('search highlights the case-insensitive matches and their neighbours and marks matches', () => {
    const s = viewReducer(INITIAL_VIEW, { type: 'search', query: 'HOOK', viewport: { x: 0, y: 0, zoom: 1 } })
    // "h1" does not contain "hook"; the folder name is the node name.
    expect(lit(s)).toEqual([])
    const s2 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'H1', viewport: { x: 0, y: 0, zoom: 1 } })
    expect(lit(s2)).toEqual(['lib/hooks/h1', P2].sort())
    expect(deriveVisuals(g, s2).nodes.get('lib/hooks/h1')!.matched).toBe(true)
    expect(deriveVisuals(g, s2).nodes.get(P2)!.matched).toBe(false)
  })

  it('search keeps the viewport from before the search and gives it back when cleared', () => {
    const before = { x: 5, y: 6, zoom: 0.7 }
    const s1 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'p', viewport: before })
    const s2 = viewReducer(s1, { type: 'search', query: 'p1', viewport: { x: 99, y: 99, zoom: 2 } })
    expect(s2.preSearchViewport).toEqual(before)
    expect(searchClearPlan(s1, s2)).toBeNull()
    const cleared = viewReducer(s2, { type: 'search', query: '', viewport: { x: 1, y: 1, zoom: 1 } })
    expect(searchClearPlan(s2, cleared)).toEqual(before)
    expect(cleared.preSearchViewport).toBeNull()
  })

  it('a query typed before the first graph is laid out keeps no viewport; clearing it fits the whole graph', () => {
    const s1 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'p', viewport: null })
    // A later keystroke, once the graph is there, does not take one either — the search began before it.
    const s2 = viewReducer(s1, { type: 'search', query: 'p1', viewport: { x: 3, y: 3, zoom: 1 } })
    expect(s2.preSearchViewport).toBeNull()
    const cleared = viewReducer(s2, { type: 'search', query: '', viewport: { x: 0, y: 0, zoom: 1 } })
    expect(searchClearPlan(s2, cleared)).toBe('fit')
  })

  it('a structural re-layout during a search drops the pre-search viewport; clearing then fits the whole graph', () => {
    const s1 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'p', viewport: { x: 5, y: 6, zoom: 0.7 } })
    const relaid = viewReducer(s1, { type: 'graphChanged', selected: null, focus: null })
    expect(relaid.preSearchViewport).toBeNull()
    const cleared = viewReducer(relaid, { type: 'search', query: '', viewport: { x: 0, y: 0, zoom: 1 } })
    expect(searchClearPlan(relaid, cleared)).toBe('fit')
  })

  it('a search clears the click selection so its highlight shows', () => {
    const clicked = viewReducer(INITIAL_VIEW, { type: 'click', id: P1 })
    const s = viewReducer(clicked, { type: 'search', query: 'h1', viewport: { x: 0, y: 0, zoom: 1 } })
    expect(s.selected).toBeNull()
  })

  it('a type toggle dims that kind without hiding it; toggling again restores', () => {
    const off = viewReducer(INITIAL_VIEW, { type: 'toggleKind', kind: 'Preset' })
    const v = deriveVisuals(g, off)
    for (const id of [P1, P2, 'lib/nested.preset.yaml']) expect(v.nodes.get(id)).toMatchObject({ dimmed: true, hidden: false })
    expect(v.nodes.get('agent:alpha')!.dimmed).toBe(false)
    expect(v.edges.get(edgeId('agent:alpha', P1))!.dimmed).toBe(true)
    const on = viewReducer(off, { type: 'toggleKind', kind: 'Preset' })
    expect(deriveVisuals(g, on).nodes.get(P1)!.dimmed).toBe(false)
  })

  it('the Unused toggle hides unused items only', () => {
    const off = viewReducer(INITIAL_VIEW, { type: 'toggleUnused' })
    expect(off.showUnused).toBe(false)
    expect(hidden(off)).toEqual(['lib/old.md'])
    const g2 = indexGraph({
      nodes: [node('agent:solo', 'Agent'), node('lib/u.preset.yaml', 'Preset', { used: null }), node('lib/x.md', 'Instruction')],
      edges: [edge('lib/u.preset.yaml', 'lib/x.md')],
    })
    const v = deriveVisuals(g2, off)
    expect(v.nodes.get('agent:solo')!.hidden).toBe(false)
    expect(v.nodes.get('lib/u.preset.yaml')!.hidden).toBe(true)
  })

  it('a selected node hidden by the Unused toggle is cleared and lights nothing', () => {
    const s = viewReducer(viewReducer(INITIAL_VIEW, { type: 'click', id: 'lib/old.md' }), { type: 'toggleUnused' })
    const pruned = pruneHidden(g, s)
    expect(pruned.selected).toBeNull()
    expect(lit(s)).toHaveLength(g.nodes.size - 1)
    expect(deriveVisuals(g, s).nodes.get('lib/old.md')!.selected).toBe(false)
  })

  it('a focus node hidden by the Unused toggle is cleared and the graph shows again', () => {
    const s = viewReducer(viewReducer(INITIAL_VIEW, { type: 'focus', id: 'lib/old.md' }), { type: 'toggleUnused' })
    expect(pruneHidden(g, s)).toMatchObject({ focus: null, selected: null })
    expect(hidden(s)).toEqual(['lib/old.md'])
  })

  it('a selection outside the focus chain is cleared; a visible one is kept as the same state', () => {
    const s = { ...INITIAL_VIEW, focus: 'lib/nested.preset.yaml', selected: 'lib/hooks/h1' }
    expect(pruneHidden(g, s)).toMatchObject({ focus: 'lib/nested.preset.yaml', selected: null })
    const ok = viewReducer(INITIAL_VIEW, { type: 'click', id: P1 })
    expect(pruneHidden(g, ok)).toBe(ok)
    expect(viewReducer(s, { type: 'prune', selected: null, focus: 'lib/nested.preset.yaml' }).selected).toBeNull()
  })

  it('graphChanged replaces selection and focus; fitted only changes on a different value', () => {
    const s = viewReducer({ ...INITIAL_VIEW, selected: 'x', focus: 'y' }, { type: 'graphChanged', selected: null, focus: 'z' })
    expect(s).toMatchObject({ selected: null, focus: 'z' })
    expect(viewReducer(INITIAL_VIEW, { type: 'fitted', value: true })).toBe(INITIAL_VIEW)
    expect(viewReducer(INITIAL_VIEW, { type: 'fitted', value: false }).fitted).toBe(false)
  })
})
