import type { BlockAnchor } from '../../src-tauri/bindings/BlockAnchor'
import { windowZoom } from '../components/layout/dock/windowFrame'

export type { BlockAnchor }

/** A rectangle in page px (`getBoundingClientRect`) in window px, as the shell places a light window beside it; `null` = not anchored. */
// ADR-0578
export function inWindowPx(anchor: BlockAnchor | null): BlockAnchor | null {
  const zoom = windowZoom()
  return anchor && { x: anchor.x * zoom, y: anchor.y * zoom, w: anchor.w * zoom, h: anchor.h * zoom }
}
