// A place whose words change without moving what is under it: all its texts stand in one grid cell and only one is visible, so the cell is as tall as
//   the longest at every width and in both languages. A fixed height would cut a line that wraps.
// ★For texts the page knows★: a text from outside (a daemon's) can be longer than all of them, and then the place grows.
// ★No control goes in★: one that is hidden loses the focus.

import type { ReactNode } from 'react'

import { cn } from '../../lib/utils'

export interface OneCellTextProps<K extends string> {
  /** Every text the place can have; an empty one is a place with nothing to say. */
  texts: Readonly<Record<K, ReactNode>>
  /** The one that is visible. */
  shown: NoInfer<K>
  /** On the visible text, for a control's `aria-describedby`. */
  id?: string
  /** On the visible text: a test finds the hidden ones by their words too. */
  testId?: string
  className?: string
}

export function OneCellText<K extends string>({ texts, shown, id, testId, className }: OneCellTextProps<K>) {
  return (
    <div className={cn('grid', className)} style={{ gridTemplateColumns: 'minmax(0, 1fr)' }}>
      {(Object.keys(texts) as K[]).map(key => {
        const visible = key === shown
        return (
          // The height is a behaviour, not a look: inline, so no class changes it.
          <div
            key={key}
            id={visible ? id : undefined}
            data-testid={visible ? testId : undefined}
            style={{ gridArea: '1 / 1', visibility: visible ? undefined : 'hidden' }}
          >
            {texts[key]}
          </div>
        )
      })}
    </div>
  )
}
