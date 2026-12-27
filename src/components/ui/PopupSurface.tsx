// The frame of every non-modal popup (ui-rules R30): background, border, shadow and radius. A menu has it through `ContextMenu`, a modal's is its own.

import type { HTMLAttributes, Ref } from 'react'

import { cn } from '../../lib/utils'
import FloatingLayer, { type FloatingLayerProps } from './FloatingLayer'
import './uiParts.css'

/** A popup placed by `FloatingLayer` (whose props it takes) in the shared frame. Padding, width and z-index are the caller's. */
export function PopupSurface({ className, ...rest }: FloatingLayerProps) {
  return <FloatingLayer {...rest} className={cn('ui-popup-frame', className)} />
}

/** The same frame around something `FloatingLayer` does not place — a notice in the bottom-right column, the usage popup. */
export function PopupFrame({ className, ...rest }: HTMLAttributes<HTMLDivElement> & { ref?: Ref<HTMLDivElement> }) {
  return <div {...rest} className={cn('ui-popup-frame', className)} />
}
