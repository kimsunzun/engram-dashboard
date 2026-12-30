// The frame of every light window: a title row to move it by, with the title and ×, and the content under it. A kind gives the title and the content; it draws no title,
//   close button or Esc of its own.
// - Esc closes the window unless a control inside used it (it stops the key: a menu, a search popover, a typed folder, a dialog). A press elsewhere or a lost
//   focus closes nothing.
// - The keys never start on <body>: the content's root holds the focus until something in it takes it.
// - The page runs outside the app root, so nothing above sets the text colour, and no keymap is installed.
// ADR-0591

import { useContext, useEffect, useLayoutEffect, type CSSProperties, type ReactNode, type RefObject } from 'react'
import { X } from 'lucide-react'

import { t } from '../../i18n'
import { CaptionButton, GLYPH, GLYPH_STROKE } from '../layout/titleRow/CaptionButtons'
import { dragProps } from '../layout/titleRow/dragRegion'
import { MODAL_LIVE, TITLE_ROW_HEIGHT_VAR } from '../ui/modalStack'
import { LightWindowContext } from './lightWindow'

/** Page px. */
const TITLE_H = 32

export interface LightWindowFrameProps {
  title: string
  /** The content's root: a column as high as the window leaves it. */
  contentRef: RefObject<HTMLDivElement | null>
  /** Classes of the content's root. */
  className?: string
  children?: ReactNode
}

export default function LightWindowFrame({ title, contentRef, className, children }: LightWindowFrameProps) {
  const { close } = useContext(LightWindowContext)

  // A layout effect: a content that takes the focus as it appears has done so by now, and no focus-entry trigger is registered yet.
  useLayoutEffect(() => {
    const active = document.activeElement
    if (active === null || active === document.body) contentRef.current?.focus()
  }, [contentRef])

  // ADR-0540: a modal's overlay starts below the row, which still moves the window.
  useLayoutEffect(() => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, `${TITLE_H}px`)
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

  return (
    <div data-light-window="" style={FRAME}>
      <div
        {...dragProps()}
        data-window-active="true"
        data-testid="light-title-row"
        // A held Enter presses the focused × again with every repeat (as a held Esc above).
        onKeyDown={e => {
          if (e.repeat && e.key === 'Enter') e.preventDefault()
        }}
        style={TITLE_ROW}
      >
        <h1 {...dragProps()} {...MODAL_LIVE} title={title} style={TITLE}>
          {title}
        </h1>
        <CaptionButton
          testId="light-window-close"
          name={t('window.captionClose')}
          closesWindow
          // The second click of a double click would be a second request (as a held Esc above).
          onPress={e => {
            if (e.detail < 2) close()
          }}
        >
          <X aria-hidden size={GLYPH} strokeWidth={GLYPH_STROKE} />
        </CaptionButton>
      </div>
      <div ref={contentRef} tabIndex={-1} className={className} style={CONTENT}>
        {children}
      </div>
    </div>
  )
}

const FRAME: CSSProperties = {
  display: 'flex',
  flexDirection: 'column',
  height: '100vh',
  color: 'var(--text)',
  fontFamily: 'var(--font-ui)',
  fontSize: 12,
}

const TITLE_ROW: CSSProperties = {
  display: 'flex',
  alignItems: 'stretch',
  flexShrink: 0,
  height: TITLE_H,
  background: 'var(--tab-bar-bg)',
  userSelect: 'none',
}

const TITLE: CSSProperties = {
  flex: 1,
  minWidth: 0,
  margin: 0,
  paddingLeft: 12,
  fontSize: 12,
  fontWeight: 400,
  lineHeight: `${TITLE_H}px`,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
}

const CONTENT: CSSProperties = { flex: 1, minHeight: 0, outline: 'none', display: 'flex', flexDirection: 'column' }
