// ADR-0429: a popup opened from the slot renders in the window's top layer through `PopupSurface`, not inside the slot — React Flow moves
//   the graph with CSS transforms, which would break a `position: fixed` popup placed inside it. The frame is the shared one; `.rg-popup` sets what is inside it.

import type { ReactNode } from 'react'

import { PopupSurface } from '../../components/ui/PopupSurface'

interface PopupProps {
  /** The point it opens from, in window coordinates. */
  x: number
  y: number
  role: 'tooltip' | 'menu' | 'dialog'
  children: ReactNode
}

export default function Popup({ x, y, role, children }: PopupProps) {
  return (
    <PopupSurface
      anchor={{ kind: 'point', x, y }}
      tooltip={role === 'tooltip'}
      onBack="not-a-layer"
      role={role}
      className="rg-popup"
      data-reference-graph-popup=""
    >
      {children}
    </PopupSurface>
  )
}
