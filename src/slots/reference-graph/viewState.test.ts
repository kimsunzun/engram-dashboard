import { describe, expect, it } from 'vitest'

import { chain, indexGraph } from './graphModel'
import { edge, node, sampleReply } from './testing/graphFixtures'
import {
  deriveVisuals,
  edgeClass,
  fromKept,
  INITIAL_VIEW,
  keptText,
  planShow,
  pruneHidden,
  searchClearPlan,
  viewReducer,
  type PreSearchView,
  type ViewState,
} from './viewState'

const g = indexGraph(sampleReply())
const P1 = 'lib/p1.preset.yaml'
const P2 = 'lib/p2.preset.yaml'
const edgeId = (from: string, to: string) => g.edges.find(e => e.row.from === from && e.row.to === to)!.id

/** A view from before a search: the whole graph fitted. */
const at = (x: number, y: number, zoom: number): PreSearchView => ({ viewport: { x, y, zoom }, fitted: true })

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

  it('an edge of a quiet kind is quiet while nothing is selected; lit it never is, and dimming wins over quiet', () => {
    const classOf = (state: ViewState, id: string, quiet: boolean) => edgeClass(deriveVisuals(g, state).edges.get(id)!, quiet)
    const touching = edgeId('agent:alpha', P1)
    const other = edgeId(P2, 'lib/hooks/h1')
    expect([classOf(INITIAL_VIEW, touching, true), classOf(INITIAL_VIEW, touching, false)]).toEqual(['rg-edge-quiet', undefined])
    const clicked = viewReducer(INITIAL_VIEW, { type: 'click', id: P1 })
    expect(classOf(clicked, touching, true)).toBeUndefined()
    expect(classOf(clicked, other, true)).toBe('rg-edge-dim')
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
    const s = viewReducer(INITIAL_VIEW, { type: 'search', query: 'HOOK', now: at(0, 0, 1) })
    // "h1" does not contain "hook"; the folder name is the node name.
    expect(lit(s)).toEqual([])
    const s2 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'H1', now: at(0, 0, 1) })
    expect(lit(s2)).toEqual(['lib/hooks/h1', P2].sort())
    expect(deriveVisuals(g, s2).nodes.get('lib/hooks/h1')!.matched).toBe(true)
    expect(deriveVisuals(g, s2).nodes.get(P2)!.matched).toBe(false)
  })

  it('search keeps the viewport from before the search and gives it back when cleared', () => {
    const before = { x: 5, y: 6, zoom: 0.7 }
    const s1 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'p', now: { viewport: before, fitted: true } })
    const s2 = viewReducer(s1, { type: 'search', query: 'p1', now: at(99, 99, 2) })
    expect(s2.preSearch).toEqual({ viewport: before, fitted: true })
    expect(searchClearPlan(s1, s2)).toBeNull()
    const cleared = viewReducer(s2, { type: 'search', query: '', now: at(1, 1, 1) })
    expect(searchClearPlan(s2, cleared)).toEqual(before)
    expect(cleared.preSearch).toBeNull()
  })

  // T-406
  it.each([
    ['a panned view', false],
    ['the fitted graph', true],
  ])('clearing a search says of %s shown again what was true of it, whatever was fitted or panned meanwhile', (_, fitted) => {
    const searching = viewReducer({ ...INITIAL_VIEW, fitted }, { type: 'search', query: 'p', now: { ...at(5, 6, 0.7), fitted } })
    const meanwhile = viewReducer(searching, { type: 'fitted', value: !fitted })
    const resized = viewReducer(meanwhile, { type: 'columnsResized', preSearch: { ...at(7, 6, 0.7), fitted } })
    for (const s of [meanwhile, resized]) expect(viewReducer(s, { type: 'search', query: ' ', now: at(1, 1, 1) }).fitted).toBe(fitted)
  })

  it('a query typed before the first graph is laid out keeps no viewport; clearing it fits the whole graph', () => {
    const s1 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'p', now: null })
    // A later keystroke, once the graph is there, does not take one either — the search began before it.
    const s2 = viewReducer(s1, { type: 'search', query: 'p1', now: at(3, 3, 1) })
    expect(s2.preSearch).toBeNull()
    const cleared = viewReducer(s2, { type: 'search', query: '', now: at(0, 0, 1) })
    expect(searchClearPlan(s2, cleared)).toBe('fit')
  })

  it('a structural re-layout during a search drops the pre-search viewport; clearing then fits the whole graph', () => {
    const s1 = viewReducer(INITIAL_VIEW, { type: 'search', query: 'p', now: at(5, 6, 0.7) })
    const relaid = viewReducer(s1, { type: 'graphChanged', selected: null, focus: null })
    expect(relaid.preSearch).toBeNull()
    const cleared = viewReducer(relaid, { type: 'search', query: '', now: at(0, 0, 1) })
    expect(searchClearPlan(relaid, cleared)).toBe('fit')
  })

  it('a search clears the click selection so its highlight shows', () => {
    const clicked = viewReducer(INITIAL_VIEW, { type: 'click', id: P1 })
    const s = viewReducer(clicked, { type: 'search', query: 'h1', now: at(0, 0, 1) })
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

  // T-406
  it('the whole graph is never said to be fitted in focus mode, nor after it ended without a fit', () => {
    const focused = viewReducer(INITIAL_VIEW, { type: 'focus', id: 'lib/old.md' })
    const fit = viewReducer(focused, { type: 'fitted', value: true })
    const typed = viewReducer(fit, { type: 'search', query: 'p', now: { ...at(5, 6, 0.7), fitted: fit.fitted } })
    const cleared = viewReducer(typed, { type: 'search', query: '', now: null })
    // An update during the search: clearing it fits the chain.
    const relaid = viewReducer(typed, { type: 'graphChanged', selected: null, focus: 'lib/old.md' })
    const clearedToFit = viewReducer(relaid, { type: 'search', query: '', now: null })
    // The focus began during a search that started on the fitted graph.
    const searching = viewReducer(INITIAL_VIEW, { type: 'search', query: 'p', now: at(5, 6, 0.7) })
    const clearedInFocus = viewReducer(viewReducer(searching, { type: 'focus', id: 'lib/old.md' }), { type: 'search', query: '', now: null })
    for (const s of [fit, cleared, clearedToFit, clearedInFocus]) {
      expect(s).toMatchObject({ focus: 'lib/old.md', fitted: false })
      const pruned = pruneHidden(g, viewReducer(s, { type: 'toggleUnused' }))
      expect(viewReducer(s, { type: 'prune', selected: pruned.selected, focus: pruned.focus })).toMatchObject({ focus: null, fitted: false })
      const outside = planShow(g, s, [{ kind: 'select', node: P1 }], null)!
      expect(outside.next).toMatchObject({ focus: null, fitted: false })
      const left = viewReducer(s, { type: 'exitFocus' })
      expect([left.fitted, viewReducer(left, { type: 'fitted', value: true }).fitted]).toEqual([false, true])
    }
  })

  it('graphChanged replaces selection and focus; fitted only changes on a different value', () => {
    const s = viewReducer({ ...INITIAL_VIEW, selected: 'x', focus: 'y' }, { type: 'graphChanged', selected: null, focus: 'z' })
    expect(s).toMatchObject({ selected: null, focus: 'z' })
    expect(viewReducer(INITIAL_VIEW, { type: 'fitted', value: true })).toBe(INITIAL_VIEW)
    expect(viewReducer(INITIAL_VIEW, { type: 'fitted', value: false }).fitted).toBe(false)
  })
})

describe('the kept view', () => {
  it('comes back whole but for the canvas, which the next viewer fits anew', () => {
    const shown: ViewState = {
      selected: P2,
      focus: P1,
      query: 'p',
      dimmedKinds: new Set(['Hook', 'Skill']),
      showUnused: false,
      fitted: false,
      preSearch: at(1, 2, 3),
    }
    expect(fromKept(keptText({ ...shown, focus: null }))).toEqual({ ...shown, focus: null, fitted: true, preSearch: null })
    // T-406: in focus mode that viewer fits the chain.
    expect(fromKept(keptText(shown))).toEqual({ ...shown, fitted: false, preSearch: null })
    expect(fromKept(keptText(INITIAL_VIEW))).toEqual(INITIAL_VIEW)
  })
})

describe('planShow (referenceGraph.show)', () => {
  it('a focus or selection that is not in the graph is cleared first', () => {
    const plan = planShow(g, { ...INITIAL_VIEW, focus: 'lib/gone.md', selected: 'lib/gone.md' }, [{ kind: 'fit' }], null)!
    expect([plan.next.focus, plan.next.selected]).toEqual([null, null])
    expect(plan.move).toMatchObject({ kind: 'fit', ids: { size: g.nodes.size } })
    expect(plan.actions.reduce(viewReducer, { ...INITIAL_VIEW, focus: 'lib/gone.md', selected: 'lib/gone.md' })).toEqual(plan.next)
  })

  const OLD = 'lib/old.md' // unused and unlinked
  const shown = (s: ViewState, id: string) => !deriveVisuals(g, s).nodes.get(id)!.hidden

  it('select on a node outside the focus chain leaves focus mode so the node is shown and stays selected', () => {
    const focused = viewReducer(INITIAL_VIEW, { type: 'focus', id: 'lib/hooks/h1' })
    expect(shown(focused, 'lib/CLAUDE.md')).toBe(false)
    const plan = planShow(g, focused, [{ kind: 'select', node: 'lib/CLAUDE.md' }], null)!
    expect(plan.next.focus).toBeNull()
    expect(plan.next.selected).toBe('lib/CLAUDE.md')
    expect(shown(plan.next, 'lib/CLAUDE.md')).toBe(true)
    expect(pruneHidden(g, plan.next)).toBe(plan.next)
    // Inside the chain the focus stays.
    const inside = planShow(g, focused, [{ kind: 'select', node: P2 }], null)!
    expect(inside.next.focus).toBe('lib/hooks/h1')
    expect(inside.next.selected).toBe(P2)
  })

  it('an unused item hidden by the Unused toggle turns the toggle on — for select and for focus', () => {
    const off = viewReducer(INITIAL_VIEW, { type: 'toggleUnused' })
    for (const kind of ['select', 'focus'] as const) {
      const plan = planShow(g, off, [{ kind, node: OLD }], null)!
      expect(plan.next.showUnused, kind).toBe(true)
      expect(shown(plan.next, OLD), kind).toBe(true)
      expect(pruneHidden(g, plan.next), kind).toBe(plan.next)
    }
  })

  it('dimming is not hiding: a type filter or a search is left as it is', () => {
    const dimmed = viewReducer(INITIAL_VIEW, { type: 'toggleKind', kind: 'Instruction' })
    const plan = planShow(g, dimmed, [{ kind: 'select', node: 'lib/CLAUDE.md' }], null)!
    expect(plan.next.dimmedKinds.has('Instruction')).toBe(true)
    expect(plan.actions.map(a => a.type)).toEqual(['click'])
  })

  it('focus then fit frames the new chain, not the view before the focus', () => {
    const plan = planShow(g, INITIAL_VIEW, [{ kind: 'focus', node: 'lib/skills/s1' }, { kind: 'fit' }], null)!
    expect(plan.move?.kind).toBe('fit')
    const ids = plan.move?.kind === 'fit' ? plan.move.ids : new Set<string>()
    expect([...ids].sort()).toEqual([...chain(g, 'lib/skills/s1')].sort())
    expect(ids.size).toBeLessThan(g.nodes.size)
    expect(plan.next.fitted).toBe(false)
  })

  it('search clears the selection before the node is selected, and frames the matches when nothing follows', () => {
    const plan = planShow(g, INITIAL_VIEW, [{ kind: 'search', query: 'p1' }, { kind: 'select', node: P1 }], null)!
    expect(plan.next.query).toBe('p1')
    expect(plan.next.selected).toBe(P1)
    const searchOnly = planShow(g, INITIAL_VIEW, [{ kind: 'search', query: 'nested' }], null)!
    expect(searchOnly.move).toEqual({ kind: 'fit', ids: new Set(['lib/nested.preset.yaml']) })
  })

  it('a node not in the graph gives no plan (the caller holds the request)', () => {
    expect(planShow(g, INITIAL_VIEW, [{ kind: 'select', node: 'lib/new.md' }], null)).toBeNull()
  })
})
