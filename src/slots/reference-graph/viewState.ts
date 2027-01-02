// What the user has done to the graph view — selection, focus, search, type filters, the Unused toggle and whether the
//   whole graph is fitted — and what that makes of each node and edge (hidden / dimmed / lit). Pure: the slot keeps the state
//   in a reducer and draws `deriveVisuals`.

import type { Viewport } from '@xyflow/react'

import {
  chain,
  isToggleKind,
  isUnused,
  matchingIds,
  neighbours,
  type GraphIndex,
  type ToggleKind,
} from './graphModel'

export interface ViewState {
  /** The clicked node: it and its direct neighbours stay lit. */
  selected: string | null
  /** Focus mode: only this node's whole chain is drawn. */
  focus: string | null
  query: string
  /** Kinds toggled off in the toolbar — drawn dimmed, not hidden. */
  dimmedKinds: ReadonlySet<ToggleKind>
  showUnused: boolean
  /**
   * The whole graph was fitted to the view and the user has not panned or zoomed since — an update with other nodes or edges fits again. Not
   * true of a fit of search matches. ★Never true in focus mode★: a fit there is the chain's (an update fits that by the focus alone), and the focus can end
   * with the canvas still on it.
   */
  fitted: boolean
  /**
   * The view when the search began, taken only once a graph was laid out; clearing the search goes back to it, `fitted` included: what was fitted or panned
   * meanwhile is not the view shown again. Its viewport follows its nodes when only the widths of the columns change. Null while searching = none was
   * taken, or an update with other nodes or edges came since — clearing then fits the whole graph.
   */
  preSearch: PreSearchView | null
}

/** Where the canvas stood when a search began, and whether that was the whole graph fitted (`ViewState.fitted`). */
export interface PreSearchView {
  viewport: Viewport
  fitted: boolean
}

export const INITIAL_VIEW: ViewState = {
  selected: null,
  focus: null,
  query: '',
  dimmedKinds: new Set(),
  showUnused: true,
  fitted: true,
  preSearch: null,
}

/** The part of the view that goes on to the next viewer of the same slot: not where the canvas stands, which that viewer fits anew. */
type KeptView = Pick<ViewState, 'selected' | 'focus' | 'query' | 'showUnused'> & { dimmedKinds: ToggleKind[] }

/** What the shell keeps of `state` for the slot (`report` in showChannel.ts). Only [`fromKept`] of the same app run reads it. */
export function keptText({ selected, focus, query, showUnused, dimmedKinds }: ViewState): string {
  return JSON.stringify({ selected, focus, query, showUnused, dimmedKinds: [...dimmedKinds] } satisfies KeptView)
}

/** The view a new viewer starts from, before its first fit. Nodes the graph no longer has are for `pruneHidden`. */
export function fromKept(text: string): ViewState {
  const { dimmedKinds, ...kept } = JSON.parse(text) as KeptView
  return { ...INITIAL_VIEW, ...kept, dimmedKinds: new Set(dimmedKinds), fitted: kept.focus === null }
}

export type ViewAction =
  | { type: 'click'; id: string }
  | { type: 'paneClick' }
  | { type: 'focus'; id: string }
  | { type: 'exitFocus' }
  /** `now` = the view now (null before the first graph is laid out, and while a fit is still due); it is kept when the query stops being empty. */
  | { type: 'search'; query: string; now: PreSearchView | null }
  | { type: 'toggleKind'; kind: ToggleKind }
  | { type: 'toggleUnused' }
  /** Of a fit (`fitIn` in ReferenceGraphSlot.tsx): `true` = all that is drawn was fitted, which in focus mode is the chain (see `ViewState.fitted`). `false` also when the user pans or zooms. */
  | { type: 'fitted'; value: boolean }
  /**
   * An update with other nodes or edges: the selection and focus that survive it (see `survivor` in anchor.ts). What the view before the
   * search showed may be gone, so it is dropped.
   */
  | { type: 'graphChanged'; selected: string | null; focus: string | null }
  /** The same nodes and edges in columns of other widths: the view before the search over the new layout. */
  | { type: 'columnsResized'; preSearch: PreSearchView | null }
  /** The selection or focus went hidden (see `pruneHidden`). */
  | { type: 'prune'; selected: string | null; focus: string | null }
  | { type: 'restore'; view: ViewState }

export function viewReducer(state: ViewState, action: ViewAction): ViewState {
  switch (action.type) {
    case 'click':
      return { ...state, selected: action.id }
    case 'paneClick':
      return state.selected === null ? state : { ...state, selected: null }
    case 'focus':
      return { ...state, focus: action.id, selected: action.id, fitted: false }
    case 'exitFocus':
      return { ...state, focus: null }
    case 'search': {
      const was = state.query.trim() !== ''
      const is = action.query.trim() !== ''
      const preSearch = !is ? null : was ? state.preSearch : action.now
      const fitted = was && !is ? state.focus === null && (state.preSearch?.fitted ?? true) : state.fitted
      return { ...state, query: action.query, selected: null, fitted, preSearch }
    }
    case 'toggleKind': {
      const dimmedKinds = new Set(state.dimmedKinds)
      if (dimmedKinds.has(action.kind)) dimmedKinds.delete(action.kind)
      else dimmedKinds.add(action.kind)
      return { ...state, dimmedKinds }
    }
    case 'toggleUnused':
      return { ...state, showUnused: !state.showUnused }
    case 'fitted': {
      const fitted = action.value && state.focus === null
      return state.fitted === fitted ? state : { ...state, fitted }
    }
    case 'graphChanged':
      return { ...state, selected: action.selected, focus: action.focus, preSearch: null }
    case 'columnsResized':
      return { ...state, preSearch: action.preSearch }
    case 'prune':
      return { ...state, selected: action.selected, focus: action.focus }
    case 'restore':
      return action.view
  }
}

/**
 * The state with a selection or focus that is gone or hidden cleared (the same object when nothing is). Only the Unused toggle and
 * focus mode hide nodes: a focus node hides when it is unused and unused items are hidden; a selection hides outside the focus
 * chain or the same way.
 */
export function pruneHidden(g: GraphIndex, state: ViewState): ViewState {
  const hiddenUnused = (id: string) => !state.showUnused && isUnused(g.nodes.get(id)!)
  const focus = state.focus !== null && g.nodes.has(state.focus) && !hiddenUnused(state.focus) ? state.focus : null
  const shown = focus !== null ? chain(g, focus) : null
  const selected =
    state.selected !== null &&
    g.nodes.has(state.selected) &&
    !hiddenUnused(state.selected) &&
    (shown === null || shown.has(state.selected))
      ? state.selected
      : null
  return focus === state.focus && selected === state.selected ? state : { ...state, focus, selected }
}

/**
 * Where clearing a search goes (`prev` searching, `next` not): back to the viewport before it, or `'fit'` the whole graph when
 * none is held (see `ViewState.preSearch`); null when the search was not cleared.
 */
export function searchClearPlan(prev: ViewState, next: ViewState): Viewport | 'fit' | null {
  if (prev.query.trim() === '' || next.query.trim() !== '') return null
  return prev.preSearch?.viewport ?? 'fit'
}

/** One step of a show request (`showSteps` in showChannel.ts gives them in order: search, then the node, then the fit). */
export type ShowStep =
  | { kind: 'search'; query: string }
  | { kind: 'select'; node: string }
  | { kind: 'focus'; node: string }
  | { kind: 'fit' }

/** Where the viewport goes after a show request or an update (`planViewport` in anchor.ts): fit these nodes, to a viewport, or stay. */
export type ShowMove = { kind: 'fit'; ids: Set<string> } | { kind: 'viewport'; viewport: Viewport } | null

export interface ShowPlan {
  /** The actions to dispatch, in order; `next` is the state they lead to. */
  actions: ViewAction[]
  next: ViewState
  /** Computed on the state each step leads to, so a fit after a focus frames the new chain, not the old view. */
  move: ShowMove
}

/**
 * What a `referenceGraph.show` request does to the view: `null` when its node is not in `g` (the caller holds it for the next
 * graph). A selection or focus that is gone or hidden in `g` is cleared first: a restored view may name one. The target is revealed first — out of a focus chain it is not in (for `select`; `focus` replaces the chain), and the
 * Unused toggle on when it is an unused item hidden by it; dimming (type filters, search) is not hiding and is left alone.
 * `now` = the view now, null as for the `search` action (kept as the view before the search, as a typed search does).
 */
export function planShow(g: GraphIndex, state: ViewState, steps: readonly ShowStep[], now: PreSearchView | null): ShowPlan | null {
  for (const step of steps) if ((step.kind === 'select' || step.kind === 'focus') && !g.nodes.has(step.node)) return null
  const actions: ViewAction[] = []
  let next = state
  const act = (action: ViewAction) => {
    actions.push(action)
    next = viewReducer(next, action)
  }
  const pruned = pruneHidden(g, state)
  if (pruned !== state) act({ type: 'prune', selected: pruned.selected, focus: pruned.focus })
  const visible = (s: ViewState) => {
    const ids = new Set<string>()
    for (const [id, v] of deriveVisuals(g, s).nodes) if (!v.hidden) ids.add(id)
    return ids
  }
  let move: ShowMove = null
  for (const step of steps) {
    if (step.kind === 'search') {
      const before = next
      act({ type: 'search', query: step.query, now })
      const cleared = searchClearPlan(before, next)
      if (cleared === 'fit') {
        move = { kind: 'fit', ids: visible(next) }
      } else if (cleared !== null) {
        move = { kind: 'viewport', viewport: cleared }
      } else if (step.query.trim() !== '') {
        const shown = visible(next)
        const ids = new Set([...matchingIds(g, step.query)].filter(id => shown.has(id)))
        if (ids.size > 0) move = { kind: 'fit', ids }
      }
    } else if (step.kind === 'fit') {
      move = { kind: 'fit', ids: visible(next) }
    } else {
      if (!next.showUnused && isUnused(g.nodes.get(step.node)!)) act({ type: 'toggleUnused' })
      if (step.kind === 'select') {
        if (next.focus !== null && !chain(g, next.focus).has(step.node)) act({ type: 'exitFocus' })
        act({ type: 'click', id: step.node })
      } else {
        act({ type: 'focus', id: step.node })
        move = { kind: 'fit', ids: visible(next) }
      }
    }
  }
  return { actions, next, move }
}

export interface NodeVisual {
  hidden: boolean
  dimmed: boolean
  selected: boolean
  matched: boolean
}

export interface EdgeVisual {
  hidden: boolean
  dimmed: boolean
  /** Touches the selected node. */
  lit: boolean
}

/**
 * The class an edge is drawn with (`referenceGraph.css`); `quiet` = it is of a kind drawn quieter. Dimming wins, and a lit edge is never
 * quiet: the selection shows what it touches whatever its kind.
 */
export function edgeClass(v: EdgeVisual, quiet: boolean): 'rg-edge-dim' | 'rg-edge-quiet' | undefined {
  if (v.dimmed) return 'rg-edge-dim'
  return quiet && !v.lit ? 'rg-edge-quiet' : undefined
}

export interface Visuals {
  nodes: Map<string, NodeVisual>
  edges: Map<string, EdgeVisual>
}

export function deriveVisuals(g: GraphIndex, given: ViewState): Visuals {
  const state = pruneHidden(g, given)
  const { focus, selected } = state
  const shown = focus !== null ? chain(g, focus) : null
  const matches = matchingIds(g, state.query)
  let lit: Set<string> | null = null
  if (selected !== null) lit = neighbours(g, selected)
  else if (state.query.trim() !== '') {
    lit = new Set()
    for (const id of matches) for (const n of neighbours(g, id)) lit.add(n)
  }

  const nodes = new Map<string, NodeVisual>()
  for (const node of g.nodes.values()) {
    const hidden = (shown !== null && !shown.has(node.id)) || (!state.showUnused && isUnused(node))
    const kindDimmed = isToggleKind(node.kind) && state.dimmedKinds.has(node.kind)
    nodes.set(node.id, {
      hidden,
      dimmed: (lit !== null && !lit.has(node.id)) || kindDimmed,
      selected: node.id === selected,
      matched: matches.has(node.id),
    })
  }
  const edges = new Map<string, EdgeVisual>()
  for (const e of g.edges) {
    const from = nodes.get(e.row.from)
    const to = nodes.get(e.row.to)
    const touches = selected !== null && (e.row.from === selected || e.row.to === selected)
    edges.set(e.id, {
      hidden: !from || !to || from.hidden || to.hidden,
      dimmed: !from || !to || from.dimmed || to.dimmed || (selected !== null && !touches),
      lit: touches,
    })
  }
  return { nodes, edges }
}
