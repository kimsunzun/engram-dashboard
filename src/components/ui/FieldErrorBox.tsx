// The refusal of a field that has no line under it (a name edited in a list row): a box right under the field, over what is below it, as wide as the
//   field and wrapping — VS Code's rename in the explorer (`inputBox.ts` `_showMessage`). Drawn by `Field.tsx` for `errorOver`.
// ★It goes with the field and takes nothing from it★: it follows a scroll, is not drawn while the field is out of sight, and a press on it leaves the
//   focus in the field and does not reach the row around it (React bubbles a portal's events there).

import { useLayoutEffect, useState, type ReactNode } from 'react'

import type { Rect } from './floatingPlacement'
import { PopupSurface } from './PopupSurface'
import './uiParts.css'

/** Marks the box: a press in it is one in its field. */
export const FIELD_ERROR_BOX_ATTR = 'data-field-error-box'

/** VS Code's narrowest side bar (`sidebarPart.ts`): a field cut shorter than this keeps a message that can be read. */
const MIN_WIDTH_PX = 170

export interface FieldErrorBoxProps {
  field: () => HTMLElement | null
  /** Where the field can be seen, in window coordinates; outside it the box is not drawn. */
  seenIn: () => Rect
  children: ReactNode
}

export function FieldErrorBox({ field, seenIn, children }: FieldErrorBoxProps) {
  const [rect, setRect] = useState<Rect | null>(null)
  const measure = () => {
    const el = field()
    if (el === null) return
    const { left, top, right, bottom } = el.getBoundingClientRect()
    setRect(was => (was !== null && was.left === left && was.top === top && was.right === right && was.bottom === bottom ? was : { left, top, right, bottom }))
  }
  // Every render: what is around the field can move it.
  useLayoutEffect(measure)
  useLayoutEffect(() => {
    // Down the tree: a scroll does not bubble.
    window.addEventListener('scroll', measure, true)
    window.addEventListener('resize', measure)
    // jsdom has no ResizeObserver — same handling as `FloatingLayer`.
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure)
    const el = field()
    if (el !== null) observer?.observe(el)
    return () => {
      window.removeEventListener('scroll', measure, true)
      window.removeEventListener('resize', measure)
      observer?.disconnect()
    }
    // Both functions read the page when called.
  }, [])
  if (rect === null) return null
  const area = seenIn()
  // An area without a size is not laid out.
  const laidOut = area.right > area.left
  if (laidOut && (rect.bottom <= area.top || rect.top >= area.bottom || rect.right <= area.left || rect.left >= area.right)) return null
  return (
    <PopupSurface
      closing="own"
      anchor={{ kind: 'side', side: 'bottom', rect: { ...rect, left: laidOut ? Math.max(rect.left, area.left) : rect.left } }}
      gap={2}
      {...{ [FIELD_ERROR_BOX_ATTR]: '' }}
      className="ui-field-error-box"
      style={{ width: Math.max(rect.right - rect.left, MIN_WIDTH_PX) }}
      onMouseDown={e => e.preventDefault()}
      onClick={e => e.stopPropagation()}
      onDoubleClick={e => e.stopPropagation()}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation()
      }}
    >
      {children}
    </PopupSurface>
  )
}
