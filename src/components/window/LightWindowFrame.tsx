// The frame of every light window: a title row to move it by, with an icon, the title and × (`CompactTitleRow.tsx`), and the content under it. A kind gives the icon, the
//   title and the content; it draws no title, close button or Esc of its own.
// - Esc closes the window unless a control inside used it (it stops the key: a menu, a search popover, a typed folder, a dialog). A press elsewhere or a lost
//   focus closes nothing.
// - A right-click brings up WebView2's own menu (with Reload) only on text to type in or to copy; a menu of the content opens as elsewhere.
// - The keys never start on <body>: the content's root holds the focus until something in it takes it.
// - The page runs outside the app root, so nothing above sets the text colour, and no keymap is installed.
// ADR-0591

import { useContext, useEffect, useLayoutEffect, type CSSProperties, type ReactNode, type RefObject } from 'react'
import type { LucideIcon } from 'lucide-react'

import { TITLE_ROW_HEIGHT_VAR } from '../ui/modalStack'
import { COMPACT_ROW_H } from './compactTitle'
import CompactTitleRow from './CompactTitleRow'
import { LightWindowContext } from './lightWindow'
import { WindowFocusedContext } from './useWindowFocused'

export interface LightWindowFrameProps {
  /** The kind's icon; `null` = the kind is not known. */
  icon: LucideIcon | null
  title: string
  /** The content's root: a column as high as the window leaves it. */
  contentRef: RefObject<HTMLDivElement | null>
  /** Classes of the content's root. */
  className?: string
  children?: ReactNode
}

export default function LightWindowFrame({ icon, title, contentRef, className, children }: LightWindowFrameProps) {
  const { close } = useContext(LightWindowContext)
  const focused = useContext(WindowFocusedContext)

  // A layout effect: a content that takes the focus as it appears has done so by now, and no focus-entry trigger is registered yet.
  useLayoutEffect(() => {
    const active = document.activeElement
    if (active === null || active === document.body) contentRef.current?.focus()
  }, [contentRef])

  // ADR-0540: a modal's overlay starts below the row, which still moves the window.
  useLayoutEffect(() => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, `${COMPACT_ROW_H}px`)
    return () => {
      document.documentElement.style.removeProperty(TITLE_ROW_HEIGHT_VAR)
    }
  }, [])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // A held key repeats, and a second request closes without waiting for the edits. An Esc that ends an IME composition is the IME's.
      if (e.key === 'Escape' && !e.repeat && !e.isComposing && !e.defaultPrevented) close()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [close])

  // Of the window and in the capture phase: a popover is a portal outside the root, and what is in it can stop the event on its way.
  useEffect(() => {
    const onContextMenu = (e: MouseEvent) => {
      if (!isOnText(e)) e.preventDefault()
    }
    window.addEventListener('contextmenu', onContextMenu, true)
    return () => window.removeEventListener('contextmenu', onContextMenu, true)
  }, [])

  return (
    <div data-light-window="" style={FRAME}>
      <CompactTitleRow
        icon={icon}
        title={title}
        focused={focused}
        // The second click of a double click would be a second request (as a held Esc above).
        onClose={e => {
          if (e.detail < 2) close()
        }}
      />
      <div ref={contentRef} tabIndex={-1} className={className} style={CONTENT}>
        {children}
      </div>
    </div>
  )
}

const TEXT_FIELD = 'input:not([type="checkbox"], [type="radio"]), textarea'

/** On a text field or on the selected text, where the browser's menu cuts, copies and pastes. */
function isOnText({ target, clientX, clientY }: MouseEvent): boolean {
  if (target instanceof HTMLElement && (target.matches(TEXT_FIELD) || target.isContentEditable)) return true
  const selection = document.getSelection()
  if (selection === null || selection.isCollapsed || selection.rangeCount === 0) return false
  return selectedTextRects(selection.getRangeAt(0)).some(
    r => clientX >= r.left && clientX <= r.right && clientY >= r.top && clientY <= r.bottom,
  )
}

/**
 * The boxes of the text in `range`, text node by text node: `getClientRects` of the whole range also answers the boxes of the elements it
 * holds, blank space included. Text that cannot be selected (`user-select: none`) can still lie in the range.
 */
function selectedTextRects(range: Range): DOMRect[] {
  const texts = document.createTreeWalker(range.commonAncestorContainer, NodeFilter.SHOW_TEXT)
  const rects: DOMRect[] = []
  // The walker's `nextNode` leaves its root out, which is the text itself when the range lies in one text node.
  for (let node = texts.root instanceof Text ? texts.root : texts.nextNode(); node !== null; node = texts.nextNode()) {
    if (!range.intersectsNode(node)) continue
    if (node.parentElement !== null && getComputedStyle(node.parentElement).userSelect === 'none') continue
    const part = document.createRange()
    part.selectNodeContents(node)
    if (node === range.startContainer) part.setStart(node, range.startOffset)
    if (node === range.endContainer) part.setEnd(node, range.endOffset)
    rects.push(...part.getClientRects())
  }
  return rects
}

const FRAME: CSSProperties = {
  display: 'flex',
  flexDirection: 'column',
  height: '100vh',
  color: 'var(--text)',
  fontFamily: 'var(--font-ui)',
  fontSize: 12,
}

const CONTENT: CSSProperties = { flex: 1, minHeight: 0, outline: 'none', display: 'flex', flexDirection: 'column' }
