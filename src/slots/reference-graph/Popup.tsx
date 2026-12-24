// ADR-0429: a popup opened from the slot renders in the window's top layer through `FloatingLayer`, not inside the slot — React Flow moves
//   the graph with CSS transforms, which would break a `position: fixed` popup placed inside it. The look is `.rg-popup`.

import type { ReactNode } from 'react'

import FloatingLayer from '../../components/ui/FloatingLayer'

interface PopupProps {
  /** The point it opens from, in window coordinates. */
  x: number
  y: number
  role: 'tooltip' | 'menu' | 'dialog'
  children: ReactNode
}

export default function Popup({ x, y, role, children }: PopupProps) {
  return (
    <FloatingLayer
      anchor={{ kind: 'point', x, y }}
      tooltip={role === 'tooltip'}
      role={role}
      className="rg-popup"
      data-reference-graph-popup=""
    >
      {children}
    </FloatingLayer>
  )
}
