// Reference graph slot (ADR-0428) — draws the asset library's reference graph and keeps it current.
// ★Read-only★: the only daemon commands it sends are `library.referenceGraph` (the graph) and `library.refresh` (the Refresh
//   button, whose scan then raises the changed signal); it never calls a write command. A node's right-click "Go to location" moves
//   another screen only — the shell's `libraryView.reveal` or the agent-link rule (`nodeMenu.ts`); what it could not do shows in
//   the note line under the toolbar.
// ADR-0427: every fact (problems, unused, mount state) comes from the daemon; this folder computes only screen state —
//   coordinates and widths (layout.ts, from the texts of nodeText.ts measured by nodeWidth.ts), selection / focus / search / filters (viewState.ts), the anchor rule (anchor.ts) and what changed (diff.ts).
// Wiring: graphSource.ts re-fetches on the triggers of `../libraryTriggers.ts` and hands every reply to `applyReply` below.
// LLM path (`referenceGraph.show`): each mounted viewer registers a random instance id for its slot, reports pointer-down and
//   wheel touches, and takes the request the shell holds for its slot (showChannel.ts) — on the shell's event and right after
//   registering, so a viewer still mounting gets it too. A request taken before the first graph, or naming a node the graph does
//   not have yet, waits for the next graph (applyShow).
// ADR-0594: ★a graph that is moved keeps what it showed★ — its tab dragged to another window or into a slot mounts a new viewer, so what must
//   outlive the mount is in `keptText` (viewState.ts), which the shell holds between them; a request is the shell's until this viewer
//   reports it as applied. The next viewer fits the canvas anew.

import '@xyflow/react/dist/base.css'
import './referenceGraph.css'

import {
  useCallback,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
} from 'react'
import {
  Background,
  BackgroundVariant,
  MarkerType,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type AriaLabelConfig,
  type Viewport,
} from '@xyflow/react'
import { Maximize, RefreshCw, X } from 'lucide-react'

import type { LibraryReferenceGraphOk } from '../../api/busTypes'
import type { HeldGraphRequest } from '../../api/layoutTypes'
import { agentClient } from '../../api/clientFactory'
import { showAgentLink } from '../../commands/agentLinks'
import type { KeyContext } from '../../commands/registry'
import { Button, IconButton } from '../../components/ui/Button'
import { Chip } from '../../components/ui/Chip'
import ContextMenu, { type ContextMenuPlace } from '../../components/ui/ContextMenu'
import { SearchField } from '../../components/ui/Field'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'
import { isMenuKey } from '../../lib/contextMenuKey'
import { escapeControls } from '../../lib/launchText'
import { failureWhy } from '../library/detail/detailWords'
import { fitTargetIds, fitViewport, keepViewport, MAX_ZOOM, MIN_ZOOM, MINIMAP_SIZE, planViewport, sameViewport, survivor, type Size } from './anchor'
import { diffGraph } from './diff'
import GraphNodeView, { kindColour, nodeHandles, type GraphFlowNode } from './GraphNode'
import {
  holdsProblem,
  inUnusableMount,
  indexGraph,
  isUnused,
  matchingIds,
  severalMounts,
  TOGGLE_KINDS,
  type GraphIndex,
} from './graphModel'
import { startGraphSource } from './graphSource'
import { layoutGraph, lerpPositions, lerpRoutes, MIN_NODE_WIDTH, NODE_HEIGHT, sameWidths, type Layout, type NodeBox } from './layout'
import { nodeLocation, revealInLibrary, type NodeLocation } from './nodeMenu'
import { kindText, mountStateText, nodeText, sameTexts } from './nodeText'
import { canvasTextWidth, fullNodeWidth } from './nodeWidth'
import Popup from './Popup'
import RoutedEdgeView, { type RoutedFlowEdge } from './RoutedEdge'
import { createTouchReporter, createViewReporter, graphShowChannel, showSteps } from './showChannel'
import { libraryTriggers } from '../libraryTriggers'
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

/** The kept text of a view nobody has changed. */
const UNTOUCHED = keptText(INITIAL_VIEW)

const NODE_TYPES = { graphNode: GraphNodeView }
const EDGE_TYPES = { routed: RoutedEdgeView }

/** Node moves and the viewport move that goes with them take this long, on the same easing, so the anchor node holds still. */
const ANIMATE_MS = 300
const ease = (x: number) => (x < 0.5 ? 4 * x * x * x : 1 - (-2 * x + 2) ** 3 / 2)

/** A node of a new graph until the first frame of the move to its layout. */
const UNPLACED: NodeBox = { x: 0, y: 0, width: MIN_NODE_WIDTH }

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

/** `args.message` of a reason, when it carries one. */
function reasonMessage(args: unknown): string | null {
  if (typeof args === 'object' && args !== null && 'message' in args) {
    const m = (args as { message: unknown }).message
    if (typeof m === 'string') return m
  }
  return null
}

/** A tooltip takes no pointer, so it cannot scroll: past this many problem lines it says how many more there are. */
const TIP_PROBLEM_LINES = 8

function visibleIds(g: GraphIndex, state: ViewState): Set<string> {
  const ids = new Set<string>()
  for (const [id, v] of deriveVisuals(g, state).nodes) if (!v.hidden) ids.add(id)
  return ids
}

interface Banner {
  kind: 'load' | 'refresh'
  err: string
}

/** An open node menu: where it opens, and the node's name and location. */
interface NodeMenu {
  at: ContextMenuPlace
  name: string
  location: NodeLocation
}

function stopContextMenu(e: ReactMouseEvent) {
  e.preventDefault()
  e.stopPropagation()
}

export default function ReferenceGraphSlot({ slotId }: { slotId: string }) {
  return (
    <ReactFlowProvider>
      <GraphView slotId={slotId} />
    </ReactFlowProvider>
  )
}

function GraphView({ slotId }: { slotId: string }) {
  const lang = useLanguage()
  const rf = useReactFlow<GraphFlowNode>()
  const rootRef = useRef<HTMLDivElement>(null)
  const canvasRef = useRef<HTMLDivElement>(null)
  const [view, dispatch] = useReducer(viewReducer, INITIAL_VIEW)
  const viewRef = useRef(view)
  viewRef.current = view
  const [graph, setGraph] = useState<GraphIndex | null>(null)
  const graphRef = useRef<GraphIndex | null>(null)
  const [layout, setLayout] = useState<Layout>(() => ({ positions: new Map(), routes: new Map() }))
  const layoutRef = useRef<Layout>(layout)
  const [flash, setFlash] = useState<ReadonlyMap<string, number>>(() => new Map())
  const flashSeq = useRef(0)
  const [banner, setBanner] = useState<Banner | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  const [hover, setHover] = useState<{ id: string; x: number; y: number } | null>(null)
  const [menu, setMenu] = useState<NodeMenu | null>(null)
  /** The node element the menu came from — the focus goes back there when the menu leaves it nowhere. */
  const menuFrom = useRef<HTMLElement | null>(null)
  /** What the last "Go to location" could not do. */
  const [note, setNote] = useState<string | null>(null)
  const animRef = useRef<number | null>(null)
  /** The nodes of the last move when it was a fit, else null; see `fittedIds`. */
  const fitRef = useRef<ReadonlySet<string> | null>(null)
  /** That fit was due while the canvas had no size (a hidden tab) — done when it gets one. */
  const pendingFitRef = useRef(false)
  /** This mounted viewer's id with the shell — drawn anew by every registration, so a reload, a remount or a StrictMode
   *  re-run is a new instance and the previous one's late unregister or touch cannot hit it. */
  const instanceRef = useRef<string>('')
  /**
   * A show request waiting for a graph: taken before the first one arrived, or naming a node the graph did not have yet (the
   * daemon resolved a file or agent the viewer's re-fetch had not brought) — `retried` = it already missed once, so the next
   * graph that still lacks the node drops it.
   */
  const heldShowRef = useRef<{ show: HeldGraphRequest; retried: boolean } | null>(null)
  /** The layout being animated to — fits aim at where nodes end up, not at a frame of the move. */
  const targetLayoutRef = useRef<Layout>(layout)

  /** The last size above zero the canvas had. */
  const drawnSizeRef = useRef<Size>({ width: 0, height: 0 })
  /** The canvas's size now; null while it is not drawn (another tab, behind an expanded slot). */
  const canvasSize = (): Size | null => {
    const box = canvasRef.current?.getBoundingClientRect()
    if (box === undefined || box.width === 0 || box.height === 0) return null
    return (drawnSizeRef.current = { width: box.width, height: box.height })
  }
  /** The size to plan a view for: while the canvas is not drawn, the last one it had. */
  const drawnSize = (): Size => canvasSize() ?? drawnSizeRef.current
  /** The canvas had a size when the browser last reported one; React Flow reads its own extent from the same reports. */
  const reportedRef = useRef(false)

  const showLayout = (l: Layout) => {
    layoutRef.current = l
    setLayout(l)
  }

  /** The viewport this component last asked for — a move that ends anywhere else was the user's (minimap included). */
  const expectedViewportRef = useRef<Viewport | null>(null)
  /** The same while its animation runs; React Flow's promise also resolves when something cuts it short. */
  const flightRef = useRef<Viewport | null>(null)
  const moveTo = (vp: Viewport | null, animate: boolean) => {
    if (vp === null) return
    expectedViewportRef.current = vp
    // ★No animation over a canvas without a size★: d3's zoom interpolation divides by its extent, and a move cut short leaves its NaN as the viewport.
    const animated = animate && reportedRef.current
    flightRef.current = animated ? vp : null
    void rf.setViewport(vp, animated ? { duration: ANIMATE_MS, ease } : undefined).then(() => {
      if (flightRef.current === vp) flightRef.current = null
    })
  }

  const fitIds = (ids: Iterable<string>, animate: boolean) => {
    fitRef.current = new Set(ids)
    const size = canvasSize()
    pendingFitRef.current = size === null
    if (size !== null) moveTo(fitViewport(fitRef.current, targetLayoutRef.current.positions, size), animate)
  }

  /** To a viewport that is no fit. */
  const goToViewport = (vp: Viewport | null) => {
    fitRef.current = null
    pendingFitRef.current = false
    moveTo(vp, true)
  }

  /** The user has not panned or zoomed since the last move of ours (looked up, not awaited from `onMoveEnd`, which comes late). */
  const untouched = () => pendingFitRef.current || flightRef.current !== null || sameViewport(rf.getViewport(), expectedViewportRef.current)

  /** The nodes the view is a fit of; null when it is none, or the user has panned or zoomed since. */
  const fittedIds = (): ReadonlySet<string> | null => (untouched() ? fitRef.current : null)

  /**
   * Fits `ids` of what `state` draws and says in `ViewState.fitted` whether that was the whole graph. ★Every new fit goes through here★, after the
   * actions that lead to `state`; `fitIds` alone only does the last one again, in another size or over other columns.
   */
  const fitIn = (state: ViewState, ids: Iterable<string>, animate: boolean) => {
    const g = graphRef.current
    if (g === null) return
    const fit = new Set(ids)
    fitIds(fit, animate)
    dispatch({ type: 'fitted', value: fit.size === visibleIds(g, state).size })
  }

  const fitVisible = (state: ViewState, animate: boolean) => {
    const g = graphRef.current
    if (g !== null) fitIn(state, visibleIds(g, state), animate)
  }

  /** A fit with nothing more specific: the search matches while a search has any, else everything visible. */
  const fitDefault = (state: ViewState, animate: boolean) => {
    const g = graphRef.current
    if (g !== null) fitIn(state, fitTargetIds(g, state.query, visibleIds(g, state)), animate)
  }

  /** The first fit of a view this viewer did not make itself. Its focus may name a node that has gone since: then the whole graph is fitted. */
  const fitFirst = (state: ViewState) => {
    const g = graphRef.current
    if (g === null) return
    const pruned = pruneHidden(g, state)
    if (pruned !== state) dispatch({ type: 'prune', selected: pruned.selected, focus: pruned.focus })
    fitDefault(pruned, false)
  }

  /** Routes move with the nodes, so every edge stays on its handles and lands on its new route with them. */
  const animate = (from: Layout, to: Layout) => {
    if (animRef.current !== null) cancelAnimationFrame(animRef.current)
    const start = performance.now()
    const step = (now: number) => {
      const x = Math.min(1, (now - start) / ANIMATE_MS)
      const k = ease(x)
      showLayout(
        x < 1
          ? { positions: lerpPositions(from.positions, to.positions, k), routes: lerpRoutes(from.routes, to.routes, k) }
          : to,
      )
      animRef.current = x < 1 ? requestAnimationFrame(step) : null
    }
    animRef.current = requestAnimationFrame(step)
  }

  const placeNodes = (to: Layout) => {
    const from = layoutRef.current
    targetLayoutRef.current = to
    if (canvasSize() !== null) {
      animate(from, to)
      return
    }
    // Nobody sees it, and the next update while hidden needs nodes and viewport of the same layout.
    if (animRef.current !== null) cancelAnimationFrame(animRef.current)
    animRef.current = null
    showLayout(to)
  }

  /** The view to keep and the positions it stands over: where a running move ends, else what is on the screen. */
  const currentView = () =>
    flightRef.current !== null
      ? { viewport: flightRef.current, oldPositions: targetLayoutRef.current.positions }
      : { viewport: rf.getViewport(), oldPositions: layoutRef.current.positions }

  /** Measures the texts as they are now: in the current UI language and font. */
  const layOut = (g: GraphIndex): Layout => {
    const several = severalMounts(g)
    const textWidth = canvasTextWidth(rootRef.current!)
    return layoutGraph(g, row => fullNodeWidth(nodeText(g, row, several), textWidth))
  }

  const applyReply = (reply: LibraryReferenceGraphOk) => {
    const next = indexGraph(reply)
    const prev = graphRef.current
    const diff = diffGraph(prev, next)
    setBanner(null)
    if (prev === null) {
      graphRef.current = next
      setGraph(next)
      const first = layOut(next)
      targetLayoutRef.current = first
      showLayout(first)
      // A query typed while loading frames its matches, and a kept focus its chain, as an update does.
      const state = viewRef.current
      if (state.fitted || state.focus !== null || state.query.trim() !== '') fitFirst(state)
      return
    }
    if (!diff.structural) {
      graphRef.current = next
      setGraph(next)
      if (diff.changed.length > 0) {
        const seq = ++flashSeq.current
        setFlash(new Map(diff.changed.map(id => [id, seq])))
      }
      // A renamed node or another mount state can need another width while the nodes and edges stay.
      if (!sameTexts(prev, next)) resizeColumns(next)
      return
    }
    const state = viewRef.current
    const newLayout = layOut(next)
    const { viewport, oldPositions } = currentView()
    const newPositions = newLayout.positions
    const focus = state.focus === null ? null : survivor(state.focus, prev, next, oldPositions)
    const selected = state.selected !== null && next.nodes.has(state.selected) ? state.selected : null
    const after = { ...state, focus, selected }
    const matches = matchingIds(prev, state.query)
    const fit = fittedIds()
    const framesMatches = state.query.trim() !== '' && fit !== null && [...fit].every(id => matches.has(id))
    const move = planViewport({
      focus,
      query: state.query,
      // None to keep either: a view nobody has seen yet, one of a focus that went (then no node of the graph before is left, `survivor`), and one of
      //   search matches, when they are gone.
      fitted: state.fitted || pendingFitRef.current || (state.focus !== null && focus === null) || framesMatches,
      selected: state.selected,
      oldGraph: prev,
      newGraph: next,
      oldPositions,
      newPositions,
      oldVisible: visibleIds(prev, state),
      newVisible: visibleIds(next, after),
      viewport,
      size: drawnSize(),
    })
    dispatch({ type: 'graphChanged', selected, focus })
    graphRef.current = next
    setGraph(next)
    placeNodes(newLayout)
    if (move?.kind === 'fit') fitIn(after, move.ids, true)
    else if (move?.kind === 'viewport') goToViewport(move.viewport)
  }

  /**
   * Lays the graph out again when its texts need other column widths. ★The user keeps the view they have★: nothing came or went, so it is fitted again only
   * while it is still a fit, whatever the focus and the search.
   */
  // ADR-0609
  const resizeColumns = (g: GraphIndex) => {
    const newLayout = layOut(g)
    const target = targetLayoutRef.current.positions
    if (sameWidths(newLayout.positions, target)) return
    const state = viewRef.current
    const fit = fittedIds()
    const { viewport, oldPositions } = currentView()
    const same = { oldGraph: g, newGraph: g, newPositions: newLayout.positions, oldVisible: visibleIds(g, state), size: drawnSize() }
    if (state.preSearch !== null) {
      const { viewport, fitted } = state.preSearch
      const kept = keepViewport({ ...same, selected: null, viewport, oldPositions: target })
      dispatch({ type: 'columnsResized', preSearch: kept === null ? null : { viewport: kept, fitted } })
    }
    placeNodes(newLayout)
    if (fit !== null) fitIds(fit, true)
    else goToViewport(keepViewport({ ...same, selected: state.selected, viewport, oldPositions }))
  }
  const applyRef = useRef(applyReply)
  applyRef.current = applyReply

  const resizeRef = useRef(resizeColumns)
  resizeRef.current = resizeColumns
  // ADR-0609: the kinds and the mount states are words of the UI language, so a switch changes the widths.
  useEffect(() => {
    if (graphRef.current !== null) resizeRef.current(graphRef.current)
  }, [lang])

  useEffect(() => {
    const stop = startGraphSource({
      fetch: () => agentClient.busCommand('library.referenceGraph', {}),
      triggers: libraryTriggers(agentClient, rootRef.current!),
      onReply: reply => applyRef.current(reply),
      onError: err => setBanner({ kind: 'load', err: errorText(err) }),
    })
    return () => {
      stop()
      if (animRef.current !== null) cancelAnimationFrame(animRef.current)
    }
  }, [])

  const views = useMemo(
    () =>
      createViewReporter(applied => {
        graphShowChannel
          .report(slotId, instanceRef.current, keptText(viewRef.current), applied)
          .catch((e: unknown) => console.warn('[referenceGraph] reporting the view failed:', e))
      }),
    [slotId],
  )
  /** The last kept text that changed the view, or that the view came from. */
  const keptRef = useRef(UNTOUCHED)
  useEffect(() => {
    const text = keptText(view)
    if (text === keptRef.current) return
    keptRef.current = text
    views.changed()
  }, [view, views])

  /** Registered: start from the view the slot's last viewer reported, unless this one was already used — its reports did not count until now. */
  const startFrom = (kept: string | null) => {
    const was = viewRef.current
    if (keptText(was) !== UNTOUCHED) {
      views.changed()
      return
    }
    if (kept === null) return
    const restored = fromKept(kept)
    const next = { ...restored, fitted: restored.fitted && was.fitted }
    keptRef.current = kept
    // Now, not at the next render: the first graph may come before that, and fits this view.
    viewRef.current = next
    dispatch({ type: 'restore', view: next })
    if (was.fitted) fitFirst(next)
  }
  const startFromRef = useRef(startFrom)
  startFromRef.current = startFrom

  useEffect(() => {
    const instance = crypto.randomUUID()
    instanceRef.current = instance
    let alive = true
    const take = () => {
      graphShowChannel
        .take(slotId, instance)
        .then(show => {
          if (alive && show !== null) applyShowRef.current(show)
        })
        .catch((e: unknown) => console.warn('[referenceGraph] taking the show request failed:', e))
    }
    // The first take waits for both: registered (the shell hands a request only to the registered instance) and listening
    //   (a notice emitted before the listener is attached is lost — the same rule as viewStore's pull after listen).
    const sub = graphShowChannel.onRequest(slotId, take)
    const registered = graphShowChannel.register(slotId, instance).then(kept => {
      if (alive) startFromRef.current(kept)
    })
    Promise.all([sub.ready, registered])
      .then(take)
      .catch((e: unknown) => console.warn('[referenceGraph] registering the viewer or listening for its requests failed:', e))
    return () => {
      alive = false
      sub.off()
      // Before the unregister: from then on the shell takes no report of this instance.
      views.flush()
      graphShowChannel
        .unregister(slotId, instance)
        .catch((e: unknown) => console.warn('[referenceGraph] unregistering the viewer failed:', e))
    }
  }, [slotId, views])

  const touches = useMemo(
    () =>
      createTouchReporter(atMs => {
        graphShowChannel
          .touch(slotId, instanceRef.current, atMs)
          .catch((e: unknown) => console.warn('[referenceGraph] reporting a touch failed:', e))
      }),
    [slotId],
  )
  useEffect(() => () => touches.dispose(), [touches])

  const onCanvasResize = () => {
    reportedRef.current = canvasSize() !== null
    if (pendingFitRef.current) fitIds(fitRef.current!, false)
  }
  const onCanvasResizeRef = useRef(onCanvasResize)
  onCanvasResizeRef.current = onCanvasResize
  useEffect(() => {
    const ro = new ResizeObserver(() => onCanvasResizeRef.current())
    ro.observe(canvasRef.current!)
    return () => ro.disconnect()
  }, [])

  // A selection or focus that went hidden (Unused off) is cleared; deriveVisuals already draws as if it were.
  useEffect(() => {
    if (graph === null) return
    const pruned = pruneHidden(graph, view)
    if (pruned !== view) dispatch({ type: 'prune', selected: pruned.selected, focus: pruned.focus })
  }, [graph, view])

  const visuals = useMemo(() => (graph === null ? null : deriveVisuals(graph, view)), [graph, view])
  const several = useMemo(() => (graph === null ? false : severalMounts(graph)), [graph])
  // Only the texts React Flow renders here: with keyboard a11y on it shows the `keyboardDisabled` node description (its own
  //   naming). The aria-live message needs a draggable node, and the minimap takes `ariaLabel` below.
  const ariaLabels = useMemo<Partial<AriaLabelConfig>>(
    () => ({
      'node.a11yDescription.keyboardDisabled': t('referenceGraph.nodeDescription'),
      'edge.a11yDescription.default': t('referenceGraph.edgeDescription'),
    }),
    [lang],
  )

  const nodes = useMemo<GraphFlowNode[]>(() => {
    if (graph === null || visuals === null) return []
    return [...graph.nodes.values()].map(row => {
      const v = visuals.nodes.get(row.id)!
      const { kindLabel, extra, mountDown } = nodeText(graph, row, several)
      const badge = holdsProblem(graph, row.id)
      const box = layout.positions.get(row.id) ?? UNPLACED
      return {
        id: row.id,
        type: 'graphNode' as const,
        position: { x: box.x, y: box.y },
        width: box.width,
        height: NODE_HEIGHT,
        // React Flow drops the places of a node that leaves the page, and warns for each of its lines when the node still says it has handles.
        handles: v.hidden ? undefined : nodeHandles(box.width),
        hidden: v.hidden,
        ariaRole: 'button',
        ariaLabel: t(badge ? 'referenceGraph.nodeLabelProblem' : 'referenceGraph.nodeLabel', {
          kind: kindLabel,
          name: row.name,
        }),
        data: {
          row,
          kindLabel,
          extra,
          mountDown,
          badge,
          dimmed: v.dimmed,
          selected: v.selected,
          matched: v.matched,
          flash: flash.get(row.id) ?? 0,
        },
      }
    })
  }, [graph, visuals, layout.positions, flash, several, lang])

  const edges = useMemo<RoutedFlowEdge[]>(() => {
    if (graph === null || visuals === null) return []
    return graph.edges.map(e => {
      const v = visuals.edges.get(e.id)!
      const from = graph.nodes.get(e.row.from)
      const to = graph.nodes.get(e.row.to)
      const problem = e.row.problem != null
      const quiet =
        e.row.via === 'default' || (from !== undefined && inUnusableMount(from)) || (to !== undefined && inUnusableMount(to))
      const stroke = problem ? 'var(--graph-problem)' : v.lit ? 'var(--graph-edge-lit)' : 'var(--graph-edge)'
      const label = [problem ? '⚠' : '', e.row.harness ?? ''].filter(s => s !== '').join(' ')
      return {
        id: e.id,
        type: 'routed' as const,
        source: e.row.from,
        target: e.row.to,
        data: { route: layout.routes.get(e.id) ?? [] },
        hidden: v.hidden,
        selectable: false,
        focusable: false,
        className: edgeClass(v, quiet),
        zIndex: v.lit ? 1 : 0,
        label: label === '' ? undefined : label,
        labelStyle: { fill: problem ? 'var(--graph-problem)' : 'var(--text-muted)', fontSize: 10 },
        labelBgStyle: { fill: 'var(--bg)' },
        style: {
          stroke,
          strokeWidth: e.row.via === 'default' ? 1 : v.lit ? 2 : 1.4,
          strokeDasharray: problem ? '6 4' : undefined,
        },
        markerEnd: { type: MarkerType.ArrowClosed, color: stroke, width: 14, height: 14 },
      }
    })
  }, [graph, visuals, layout.routes])

  /** The view a search goes back to. Before the first graph is laid out, or while a fit is still due, the canvas stands nowhere: none is kept. */
  const viewToKeep = (): PreSearchView | null =>
    graphRef.current === null || pendingFitRef.current
      ? null
      : { viewport: currentView().viewport, fitted: viewRef.current.fitted && untouched() }

  const onSearch = (query: string) => {
    const prev = viewRef.current
    const action = { type: 'search' as const, query, now: viewToKeep() }
    const next = viewReducer(prev, action)
    dispatch(action)
    const cleared = searchClearPlan(prev, next)
    if (cleared === 'fit') {
      fitVisible(next, true)
      return
    }
    if (cleared !== null) {
      goToViewport(cleared)
      return
    }
    const g = graphRef.current
    if (g === null || query.trim() === '') return
    const shown = visibleIds(g, next)
    const ids = [...matchingIds(g, query)].filter(id => shown.has(id))
    if (ids.length > 0) fitIn(next, ids, true)
  }

  const onFocus = (id: string) => {
    dispatch({ type: 'focus', id })
    fitVisible({ ...viewRef.current, focus: id, selected: id }, true)
  }

  const onExitFocus = () => {
    dispatch({ type: 'exitFocus' })
    fitVisible({ ...viewRef.current, focus: null }, true)
  }

  const onFit = () => fitVisible(viewRef.current, true)

  /**
   * A `referenceGraph.show` request (`planShow`: reveal the target, then search · select or focus · fit, the viewport move
   * computed on the state those lead to). Held when there is no graph yet, or when its node is not in this graph — applied with
   * the next graph, and dropped with a warning if that one lacks the node too. A newer request replaces a held one. Applied or dropped, it
   * is reported as done: a request the shell keeps is taken again by the slot's next viewer.
   */
  const applyShow = (show: HeldGraphRequest, retried = false) => {
    const g = graphRef.current
    if (g === null) {
      heldShowRef.current = { show, retried: false }
      return
    }
    const plan = planShow(g, viewRef.current, showSteps(show.request), viewToKeep())
    if (plan === null) {
      if (retried) {
        heldShowRef.current = null
        views.applied(show.id)
        console.warn('[referenceGraph] show: its node is still not in the graph after a re-fetch — dropped')
      } else heldShowRef.current = { show, retried: true }
      return
    }
    heldShowRef.current = null
    views.applied(show.id)
    for (const action of plan.actions) dispatch(action)
    if (plan.move?.kind === 'fit') fitIn(plan.next, plan.move.ids, true)
    else if (plan.move?.kind === 'viewport') goToViewport(plan.move.viewport)
    // What the request revealed belongs to a fit that is still due.
    else if (pendingFitRef.current) fitDefault(plan.next, false)
  }
  const applyShowRef = useRef(applyShow)
  applyShowRef.current = applyShow

  // A held request is tried against each graph after it is committed — the view state then already holds the update's survivors.
  useEffect(() => {
    if (graph === null) return
    const held = heldShowRef.current
    if (held === null) return
    applyShowRef.current(held.show, held.retried)
  }, [graph])

  const onFocusRef = useRef(onFocus)
  onFocusRef.current = onFocus
  // ADR-0505: keys on a focused node are the keymap's `referenceGraph` rows — `referenceGraph.activateNode` = a click,
  //   `referenceGraph.focusNode` = a double-click (focus mode) (`commands/referenceGraphCommands.ts`). React Flow's own selection
  //   stays off. The handlers sit on React Flow's node container, which holds the node wrappers (the focusable element, `data-id` =
  //   node id) and nothing else, so a key on the pane, the minimap or the focus chip finds no handler and goes on.
  useEffect(() => {
    const container = canvasRef.current?.querySelector('.react-flow__nodes')
    if (!container) {
      console.error('[referenceGraph] node keys not wired: .react-flow__nodes not found in the canvas')
      return
    }
    /** The focused node; null for a node the latest graph dropped while React Flow still shows it. */
    const nodeOf = (ctx: KeyContext): string | null => {
      const id = ctx.target?.closest<HTMLElement>('.react-flow__node')?.dataset.id
      return id !== undefined && graphRef.current?.nodes.has(id) ? id : null
    }
    const releaseActivate = provideWidgetHandler(container, 'referenceGraph.activateNode', ctx => {
      const id = nodeOf(ctx)
      if (id !== null) dispatch({ type: 'click', id })
    })
    const releaseFocus = provideWidgetHandler(container, 'referenceGraph.focusNode', ctx => {
      const id = nodeOf(ctx)
      if (id !== null) onFocusRef.current(id)
    })
    return () => {
      releaseActivate()
      releaseFocus()
    }
  }, [])

  /** The Menu key or Shift+F10 on a focused node opens its menu; its other keys are keymap rows (above). */
  const onCanvasKeyDown = (event: ReactKeyboardEvent) => {
    if (!isMenuKey(event.key, event.shiftKey)) return
    const el = (event.target as HTMLElement).closest<HTMLElement>('.react-flow__node')
    const id = el?.dataset.id
    if (el == null || id === undefined) return
    // The node's rectangle, not a point: a point with no room below flips to just above itself, over the node.
    const box = el.getBoundingClientRect()
    if (openNodeMenu(id, { rect: { left: box.left, top: box.top, right: box.right, bottom: box.bottom } }, el)) {
      event.preventDefault()
      event.stopPropagation()
    }
  }

  /**
   * Opens node `id`'s menu at `at` (a right-click's point, or the node's rectangle from the keyboard) when it has a location;
   * `false` = it has none (a Missing or Unknown node, a folder entry), so the right-click goes on to the slot's own menu. The node
   * takes the focus first, so closing the menu puts it back there.
   */
  const openNodeMenu = (id: string, at: ContextMenuPlace, from: HTMLElement | null): boolean => {
    const row = graphRef.current?.nodes.get(id)
    const location = row === undefined ? null : nodeLocation(row)
    if (row === undefined || location === null) return false
    from?.focus()
    menuFrom.current = from
    setHover(null)
    setMenu({ at, name: row.name, location })
    return true
  }

  const closeMenu = useCallback(() => {
    setMenu(null)
    // This runs while the focus is still in the menu (a row press, Esc): the menu's own cleanup puts it back on its opener, the
    //   node. A graph update that removed the node leaves no opener — the canvas takes the focus then, never <body>. A press outside
    //   moved the focus where it landed, so it is left alone.
    const active = document.activeElement
    const inMenu = active === null || active === document.body || active.closest('[role="menu"]') !== null
    if (inMenu && !menuFrom.current?.isConnected) canvasRef.current?.focus()
    menuFrom.current = null
  }, [])

  const goTo = ({ name, location }: NodeMenu) => {
    setNote(null)
    const why = (e: unknown) => escapeControls(failureWhy(e))
    if (location.kind === 'library') {
      revealInLibrary(location.path).catch((e: unknown) => setNote(t('graphLinks.revealFailed', { name, why: why(e) })))
      return
    }
    showAgentLink(location.agentId).then(
      outcome => setNote(outcome === 'none' ? t('libraryDetail.agentNotFound') : null),
      (e: unknown) => setNote(t('graphLinks.agentFailed', { name, why: why(e) })),
    )
  }

  const onRefresh = () => {
    setRefreshing(true)
    agentClient
      .busCommand('library.refresh', {})
      .catch((err: unknown) => setBanner({ kind: 'refresh', err: errorText(err) }))
      .finally(() => setRefreshing(false))
  }

  const focusRow = view.focus !== null ? graph?.nodes.get(view.focus) : undefined
  const status =
    graph === null
      ? banner === null
        ? t('referenceGraph.loading')
        : null
      : graph.nodes.size === 0
        ? t('referenceGraph.empty')
        : null

  return (
    <div
      ref={rootRef}
      className="rg-root"
      data-reference-graph-slot=""
      role="region"
      aria-label={t('referenceGraph.title')}
      // Capture phase: React Flow stops some events on the canvas, and every touch inside the viewer counts.
      onPointerDownCapture={touches.pointerDown}
      onWheelCapture={touches.wheel}
    >
      <div className="rg-toolbar" role="toolbar" aria-label={t('referenceGraph.toolbar')}>
        <div className="rg-search">
          <SearchField
            small
            label={t('referenceGraph.search')}
            placeholder={t('referenceGraph.searchPlaceholder')}
            value={view.query}
            onChange={onSearch}
          />
        </div>
        {TOGGLE_KINDS.map(kind => (
          <Chip
            key={kind}
            small
            className="rg-chip row-own-fill"
            data-kind-toggle={kind}
            selected={!view.dimmedKinds.has(kind)}
            style={{ '--rg-kind': kindColour(kind) } as CSSProperties}
            onClick={() => dispatch({ type: 'toggleKind', kind })}
          >
            <span className="rg-swatch" aria-hidden="true" />
            {kindText(kind)}
          </Chip>
        ))}
        <span className="rg-sep" aria-hidden="true" />
        <Chip small className="rg-chip row-own-fill" data-unused-toggle="" selected={view.showUnused} onClick={() => dispatch({ type: 'toggleUnused' })}>
          {t('referenceGraph.unused')}
        </Chip>
        <div className="rg-push">
          <IconButton small label={t('referenceGraph.refresh')} disabled={refreshing} onClick={onRefresh}>
            <RefreshCw aria-hidden="true" />
          </IconButton>
          <IconButton small label={t('referenceGraph.fit')} onClick={onFit}>
            <Maximize aria-hidden="true" />
          </IconButton>
        </div>
      </div>
      {banner !== null && (
        <div className="rg-banner" role="alert">
          {banner.kind === 'load'
            ? t('referenceGraph.loadFailed', { err: banner.err })
            : t('referenceGraph.refreshFailed', { err: banner.err })}
        </div>
      )}
      {note !== null && (
        <div className="rg-note" role="status">
          <span className="rg-note-text">{note}</span>
          <IconButton small label={t('graphLinks.dismiss')} onClick={() => setNote(null)}>
            <X aria-hidden="true" />
          </IconButton>
        </div>
      )}
      <div
        ref={canvasRef}
        className="rg-canvas"
        tabIndex={-1}
        // ADR-0526: the keymap's `referenceGraph` area marker — the area chain reads it (`src/keymap/areas.ts`), and so does the slot
        //   menu's key-label place (`SlotContextMenu.tsx`).
        data-reference-graph=""
        onKeyDown={onCanvasKeyDown}
      >
        <ReactFlow<GraphFlowNode, RoutedFlowEdge>
          nodes={nodes}
          edges={edges}
          nodeTypes={NODE_TYPES}
          edgeTypes={EDGE_TYPES}
          onNodeClick={(_, node) => dispatch({ type: 'click', id: node.id })}
          onNodeDoubleClick={(_, node) => onFocus(node.id)}
          onNodeContextMenu={(event, node) => {
            const from = (event.target as HTMLElement).closest<HTMLElement>('.react-flow__node')
            if (!openNodeMenu(node.id, { x: event.clientX, y: event.clientY }, from)) return
            event.preventDefault()
            // The node menu replaces the slot's own (`LayoutLeaf`) here.
            event.stopPropagation()
          }}
          onPaneClick={() => dispatch({ type: 'paneClick' })}
          onMoveEnd={(event, viewport) => {
            // The end of a move of ours that the running one cut short.
            if (event === null && flightRef.current !== null) return
            // A minimap pan carries no input event, so the end point decides: anywhere but where we asked = the user moved it.
            if (!sameViewport(viewport, expectedViewportRef.current)) dispatch({ type: 'fitted', value: false })
          }}
          onNodeMouseEnter={(event: ReactMouseEvent, node) => setHover({ id: node.id, x: event.clientX, y: event.clientY })}
          onNodeMouseLeave={() => setHover(null)}
          nodesDraggable={false}
          nodesConnectable={false}
          elementsSelectable={false}
          edgesFocusable={false}
          zoomOnDoubleClick={false}
          // Every key of React Flow's own is off: it listens on the whole window, so with a modifier held it would take keys typed in
          //   any input (T-281). Dragging pans and the wheel zooms without them.
          deleteKeyCode={null}
          selectionKeyCode={null}
          multiSelectionKeyCode={null}
          panActivationKeyCode={null}
          zoomActivationKeyCode={null}
          minZoom={MIN_ZOOM}
          maxZoom={MAX_ZOOM}
          ariaLabelConfig={ariaLabels}
          // The attribution is a link; inside the app window a click would navigate the webview away from the app.
          proOptions={{ hideAttribution: true }}
        >
          <Background variant={BackgroundVariant.Dots} gap={22} />
          {/* Its size is the corner every fit keeps clear (`MINIMAP_SIZE` in anchor.ts). */}
          <MiniMap<GraphFlowNode>
            style={{ width: MINIMAP_SIZE.width, height: MINIMAP_SIZE.height }}
            pannable
            zoomable
            ariaLabel={t('referenceGraph.minimap')}
            nodeColor={node => kindColour(node.data.row.kind)}
          />
        </ReactFlow>
        {focusRow !== undefined && (
          <Button
            small
            className="rg-focus-chip"
            data-focus-chip=""
            aria-label={`${t('referenceGraph.focusChip', { name: focusRow.name })}, ${t('referenceGraph.exitFocus')}`}
            onClick={onExitFocus}
          >
            <span>{t('referenceGraph.focusChip', { name: focusRow.name })}</span>
            <X aria-hidden="true" />
          </Button>
        )}
        {status !== null && <div className="rg-status engram-status-text">{status}</div>}
      </div>
      {hover !== null && graph !== null && graph.nodes.has(hover.id) && (
        <Popup x={hover.x} y={hover.y} role="tooltip">
          <NodeTip g={graph} id={hover.id} />
        </Popup>
      )}
      {menu !== null && (
        // The menu renders through a portal, but its events still bubble up the React tree: a right-click in it must not reach
        //   the slot's own menu.
        <div style={{ display: 'contents' }} onContextMenu={stopContextMenu}>
          <ContextMenu
            {...menu.at}
            markerPrefix="graph-node-menu"
            onClose={closeMenu}
            items={[{ id: 'go-to-location', label: t('graphLinks.goToLocation'), onSelect: () => goTo(menu) }]}
          />
        </div>
      )}
    </div>
  )
}

function NodeTip({ g, id }: { g: GraphIndex; id: string }) {
  const row = g.nodes.get(id)!
  const ownProblem = row.problem && !inUnusableMount(row) ? row.problem : null
  const problems = (g.out.get(id) ?? []).filter(e => e.row.problem != null)
  return (
    <>
      <div className="rg-popup-title">{t('referenceGraph.nodeLabel', { kind: kindText(row.kind), name: row.name })}</div>
      <div>{t('referenceGraph.tipPath', { path: row.id })}</div>
      {row.builtin && <div>{t('referenceGraph.tipBuiltin')}</div>}
      {isUnused(row) && <div>{t('referenceGraph.tipUnused')}</div>}
      {inUnusableMount(row) && (
        <div className="rg-popup-problem">
          {mountStateText(row.mount ? g.mountState.get(row.mount) : undefined)}
          {reasonMessage(row.problem?.args) !== null && ` — ${reasonMessage(row.problem?.args)}`}
        </div>
      )}
      {ownProblem && (
        <div className="rg-popup-problem">
          {t('referenceGraph.tipProblem', { code: ownProblem.code })}
          {reasonMessage(ownProblem.args) !== null && ` — ${reasonMessage(ownProblem.args)}`}
        </div>
      )}
      {problems.slice(0, TIP_PROBLEM_LINES).map(e => (
        <div key={e.id} className="rg-popup-problem">
          {t('referenceGraph.tipEdgeProblem', {
            code: e.row.problem!.code,
            target: g.nodes.get(e.row.to)?.name ?? e.row.to,
          })}
        </div>
      ))}
      {problems.length > TIP_PROBLEM_LINES && (
        <div>{t('referenceGraph.tipMore', { count: String(problems.length - TIP_PROBLEM_LINES) })}</div>
      )}
    </>
  )
}
