// One node of the reference graph: type tag, name, and — when it matters — its mount name or its mount's state; a badge when it
//   holds a problem; a short ring flash when an update changed its data. Its accessible name is set on the React Flow node (ariaLabel).

import { memo, type CSSProperties } from 'react'
import { Handle, Position, type Node, type NodeProps } from '@xyflow/react'

import type { GraphNodeRow } from '../../api/busTypes'

export interface GraphNodeData extends Record<string, unknown> {
  row: GraphNodeRow
  kindLabel: string
  /** The mount's state when the mount cannot be read, else the mount name when several mounts are shown, else null. */
  extra: string | null
  mountDown: boolean
  badge: boolean
  dimmed: boolean
  selected: boolean
  matched: boolean
  /** Non-zero = flash; a new value restarts the flash. */
  flash: number
}

export type GraphFlowNode = Node<GraphNodeData, 'graphNode'>

/** The kind's colour token, also used by the toolbar legend and the minimap. */
export function kindColour(kind: string): string {
  return `var(--graph-kind-${kind.toLowerCase()})`
}

function GraphNodeView({ id, data }: NodeProps<GraphFlowNode>) {
  return (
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
      <Handle type="target" position={Position.Left} isConnectable={false} className="rg-handle" />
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
      <Handle type="source" position={Position.Right} isConnectable={false} className="rg-handle" />
    </div>
  )
}

export default memo(GraphNodeView)
