// One node of the reference graph: type tag, name, and — when it matters — its mount name or its mount's state; a badge when it
//   holds a problem; a short ring flash when an update changed its data. Its texts are those of nodeText.ts, which the layout measures: another one goes there too. Its accessible name is set on the React Flow node (ariaLabel).

import { memo, type CSSProperties } from 'react'
import { Handle, Position, type Node, type NodeHandle, type NodeProps } from '@xyflow/react'

import type { GraphNodeRow } from '../../api/busTypes'
import { NODE_HEIGHT } from './layout'
import type { NodeText } from './nodeText'

export interface GraphNodeData extends Record<string, unknown>, Omit<NodeText, 'name'> {
  row: GraphNodeRow
  badge: boolean
  dimmed: boolean
  selected: boolean
  matched: boolean
  /** Non-zero = flash; a new value restarts the flash. */
  flash: number
}

export type GraphFlowNode = Node<GraphNodeData, 'graphNode'>

/** The side of a handle's box (`min-width` of `.react-flow__handle` in base.css), and how far the box stands out of the node. A line ends on its outer edge. */
const HANDLE_SIZE = 5
const HANDLE_OUT = 1.7
const HANDLE_TOP = (NODE_HEIGHT - HANDLE_SIZE) / 2

/**
 * Where a node `width` wide has its handles. ★Every node drawn carries them★: for nodes without them it drops the places it measured on every
 * new `nodes` and measures again one frame later, and when the next `nodes` come in between it never does — the lines are gone then (T-407).
 * `GraphNodeView` draws the handles in the same places, for React Flow measures a node it sees for the first time or in another size.
 */
export function nodeHandles(width: number): NodeHandle[] {
  const box = { y: HANDLE_TOP, width: HANDLE_SIZE, height: HANDLE_SIZE }
  return [
    { ...box, type: 'target', position: Position.Left, x: -HANDLE_OUT },
    { ...box, type: 'source', position: Position.Right, x: width + HANDLE_OUT - HANDLE_SIZE },
  ]
}

const TARGET_PLACE: CSSProperties = { top: HANDLE_TOP, left: -HANDLE_OUT, transform: 'none' }
const SOURCE_PLACE: CSSProperties = { top: HANDLE_TOP, right: -HANDLE_OUT, transform: 'none' }

/** The kind's colour token, also used by the toolbar legend and the minimap. */
export function kindColour(kind: string): string {
  return `var(--graph-kind-${kind.toLowerCase()})`
}

function GraphNodeView({ id, data }: NodeProps<GraphFlowNode>) {
  return (
    <>
      {/* Beside the node's box, not in it: its border, which grows with a match, would move them. */}
      <Handle type="target" position={Position.Left} isConnectable={false} className="rg-handle" style={TARGET_PLACE} />
      <Handle type="source" position={Position.Right} isConnectable={false} className="rg-handle" style={SOURCE_PLACE} />
      <div
        className="rg-node"
        data-graph-node={id}
        data-kind={data.row.kind}
        data-dimmed={data.dimmed}
        data-selected={data.selected}
        data-matched={data.matched}
        data-mount-down={data.mountDown}
        style={{ '--rg-kind': kindColour(data.row.kind) } as CSSProperties}
      >
        <div className="rg-head">
          <span>{data.kindLabel}</span>
          {data.extra !== null && (
            <span className="rg-head-extra" data-mount-state={data.mountDown ? '' : undefined}>
              {data.extra}
            </span>
          )}
        </div>
        <div className="rg-name">{data.row.name}</div>
        {data.badge && (
          <span className="rg-badge" data-problem-badge="" aria-hidden="true">
            !
          </span>
        )}
        {data.flash > 0 && <span key={data.flash} className="rg-flash" data-flash="" aria-hidden="true" />}
      </div>
    </>
  )
}

export default memo(GraphNodeView)
