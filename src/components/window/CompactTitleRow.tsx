// The title row of a light window: title and ×, no icon. A pop-out's compact row has the same × (`CloseWindowButton`) and, before its title, `CompactTitleIcon`, in nodes of
//   its own, because its title is a tab. The look = `compactTitle.ts`.
// ADR-0599, ADR-0610

import type { CSSProperties, MouseEvent } from 'react'
import type { LucideIcon } from 'lucide-react'

import { CloseWindowButton } from '../layout/titleRow/CaptionButtons'
import { dragProps } from '../layout/titleRow/dragRegion'
import { MODAL_LIVE } from '../ui/modalStack'
import { COMPACT_GLYPH, COMPACT_GLYPH_STROKE, COMPACT_ICON, COMPACT_INSET, COMPACT_ROW, COMPACT_TITLE_BOX, COMPACT_TITLE_TEXT, COMPACT_TOP_GAP } from './compactTitle'

export function CompactTitleIcon({ icon: Icon }: { icon: LucideIcon }) {
  return <Icon aria-hidden data-testid="compact-title-icon" size={COMPACT_GLYPH} strokeWidth={COMPACT_GLYPH_STROKE} style={COMPACT_ICON} />
}

export interface CompactTitleRowProps {
  title: string
  /** Whether the window has the focus; without it the row dims. */
  focused: boolean
  onClose: (e: MouseEvent<HTMLButtonElement>) => void
}

export default function CompactTitleRow({ title, focused, onClose }: CompactTitleRowProps) {
  return (
    <div {...dragProps()} data-window-active={focused ? 'true' : 'false'} data-testid="light-title-row" style={ROW}>
      <div {...dragProps()} style={BOX}>
        <h1 {...dragProps()} {...MODAL_LIVE} title={title} style={COMPACT_TITLE_TEXT}>
          {title}
        </h1>
      </div>
      <CloseWindowButton testId="light-window-close" compact onPress={onClose} />
    </div>
  )
}

const ROW: CSSProperties = { ...COMPACT_ROW, display: 'flex', alignItems: 'flex-start' }

const BOX: CSSProperties = {
  ...COMPACT_TITLE_BOX,
  flex: '1 1 0px',
  minWidth: 0,
  margin: `${COMPACT_TOP_GAP}px 0 0 ${COMPACT_INSET}px`,
}
