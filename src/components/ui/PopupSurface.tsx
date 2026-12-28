// The frame of every non-modal popup (ui-rules R30): background, border, shadow and radius — and, for a popup, how it closes (`usePopup`). A menu
//   has both through `ContextMenu`, a modal's are its own.

import { useRef, type HTMLAttributes, type Ref, type RefObject } from 'react'

import { cn } from '../../lib/utils'
import FloatingLayer, { type FloatingLayerProps } from './FloatingLayer'
import { usePopup, type PopupOptions } from './usePopup'
import './uiParts.css'

type SurfaceProps = Omit<FloatingLayerProps, 'onBack' | 'onTabHidden' | 'onPlaced' | 'ref'>
type PopupProps = SurfaceProps & { closing: PopupOptions; ref?: RefObject<HTMLDivElement | null> }

export type PopupSurfaceProps =
  | PopupProps
  | (SurfaceProps & {
      /**
       * `own` = no popup: it does not take the focus, and what drew it takes it away — a tooltip, which goes with the pointer, and the preset
       * detail card, which accompanies the list beside it and so stays open with the focus there.
       */
      closing: 'own'
      ref?: Ref<HTMLDivElement>
    })

/** A box placed by `FloatingLayer` (whose props it takes) in the shared frame. Padding and width are the caller's. */
export function PopupSurface(props: PopupSurfaceProps) {
  if (props.closing !== 'own') return <ClosingSurface {...props} />
  const { closing: _, className, ...rest } = props
  return <FloatingLayer {...rest} onBack="not-a-layer" className={cn('ui-popup-frame', className)} />
}

function ClosingSurface({ closing, ref, className, onKeyDown, ...rest }: PopupProps) {
  const own = useRef<HTMLDivElement>(null)
  const box = ref ?? own
  const popup = usePopup(box, closing)
  return (
    <FloatingLayer
      {...rest}
      {...popup.layer}
      ref={box}
      onKeyDown={e => {
        onKeyDown?.(e)
        if (!e.defaultPrevented) popup.onKeyDown(e)
      }}
      className={cn('ui-popup-frame', className)}
    />
  )
}

/** The same frame around something `FloatingLayer` does not place — a notice in the bottom-right column. */
export function PopupFrame({ className, ...rest }: HTMLAttributes<HTMLDivElement> & { ref?: Ref<HTMLDivElement> }) {
  return <div {...rest} className={cn('ui-popup-frame', className)} />
}
