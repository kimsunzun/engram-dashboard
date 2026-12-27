// The ⋮ button at the end of a list row and its menu (ui-rules R34): a row has no text buttons for edit and remove.
// ★What happens in the open menu stays there★: React bubbles the events of a portal to the row and the list around the button, where an arrow
//   opens a folder, a letter moves the focus, the Menu key opens a second menu and a focus counts as the list's own. `ContextMenu` keeps its
//   presses, the wrapper here its keys and focus changes.

import { useRef, useState, type SyntheticEvent } from 'react'
import { EllipsisVertical } from 'lucide-react'

import { t } from '../../i18n'
import { IconButton } from './Button'
import ContextMenu, { type ContextMenuItem } from './ContextMenu'
import type { Rect } from './floatingPlacement'

export interface RowMenuProps {
  items: ContextMenuItem[]
  /** Names the row it belongs to ("More actions for laptop"); absent = "More actions". */
  label?: string
  small?: boolean
  disabled?: boolean
  testId?: string
  /** `ContextMenuProps.markerPrefix`. */
  markerPrefix?: string
  /** -1 in a list that moves through its rows by itself, so the rows add no tab stops. Default: a tab stop. */
  tabIndex?: number
  /**
   * What holds the keyboard focus for the row — a list that keeps it on itself. It gets the focus on a press of the button and back when the
   * menu closes. Absent = the button.
   */
  returnFocusTo?: () => HTMLElement | null
  /** The button was pressed and its menu opens next — before `returnFocusTo` takes the focus. For a list that selects the row first. */
  onOpen?: () => void
}

export function RowMenu({ items, label, small, disabled, testId, markerPrefix, tabIndex, returnFocusTo, onOpen }: RowMenuProps) {
  const button = useRef<HTMLButtonElement>(null)
  const [rect, setRect] = useState<Rect | null>(null)
  // A press on the button while the menu is open closes the menu first (a press outside it), so the click that follows must not open it again.
  const openAtPress = useRef(false)
  // The press is the button's, not the row's (select, open). The menu keeps its own presses (`ContextMenu`).
  const stop = (e: SyntheticEvent) => e.stopPropagation()
  return (
    <>
      <IconButton
        ref={button}
        small={small}
        disabled={disabled}
        label={label ?? t('ui.moreActions')}
        testId={testId}
        tabIndex={tabIndex}
        aria-haspopup="menu"
        aria-expanded={rect !== null}
        onPointerDown={() => {
          openAtPress.current = rect !== null
        }}
        onMouseDown={e => {
          // Disabled, no click follows here to hand the focus on, and the press itself would leave it on the button.
          if (!disabled || !returnFocusTo) return
          e.preventDefault()
          returnFocusTo()?.focus()
        }}
        onClick={e => {
          stop(e)
          // `detail` 0 = Enter or Space, which no pointer press came before.
          const closes = e.detail !== 0 && openAtPress.current
          if (!closes) onOpen?.()
          // Before the menu opens: it gives the focus back to what holds it then.
          returnFocusTo?.()?.focus()
          if (closes) return
          const { left, top, right, bottom } = e.currentTarget.getBoundingClientRect()
          setRect({ left, top, right, bottom })
        }}
        onDoubleClick={stop}
        onKeyDown={e => {
          // Its own keys: a row or list around it would open the row on them.
          if (e.key === 'Enter' || e.key === ' ') stop(e)
        }}
      >
        <EllipsisVertical aria-hidden />
      </IconButton>
      {rect !== null && (
        <span style={{ display: 'contents' }} onKeyDown={stop} onKeyUp={stop} onFocus={stop} onBlur={stop}>
          <ContextMenu
            rect={rect}
            items={items}
            onClose={() => setRect(null)}
            markerPrefix={markerPrefix}
            // A webview that does not focus a pressed button (WebKit) leaves no opener to go back to.
            focusFallback={() => returnFocusTo?.() ?? button.current}
          />
        </span>
      )}
    </>
  )
}
