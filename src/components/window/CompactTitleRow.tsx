// The title row of a light window: icon, title and ×. A pop-out's compact row has the same icon and × (`CompactTitleIcon`, `CloseWindowButton`) in nodes of its own,
//   because its title is a tab. The look = `compactTitle.ts`.
// ADR-0599

import type { CSSProperties, MouseEvent } from 'react'
import type { LucideIcon } from 'lucide-react'

import { CloseWindowButton } from '../layout/titleRow/CaptionButtons'
import { dragProps } from '../layout/titleRow/dragRegion'
import { MODAL_LIVE } from '../ui/modalStack'
import { COMPACT_GLYPH, COMPACT_GLYPH_STROKE, COMPACT_INSET, COMPACT_ROW, COMPACT_TITLE_BOX, COMPACT_TITLE_TEXT, COMPACT_TOP_GAP } from './compactTitle'

export function CompactTitleIcon({ icon: Icon }: { icon: LucideIcon }) {
  return <Icon aria-hidden data-testid="compact-title-icon" size={COMPACT_GLYPH} strokeWidth={COMPACT_GLYPH_STROKE} style={ICON} />
}

export interface CompactTitleRowProps {
  /** `null` = what the window shows is not known; the title stands in the icon's place. */
  icon: LucideIcon | null
  title: string
  /** Whether the window has the focus; without it the row dims. */
  focused: boolean
  onClose: (e: MouseEvent<HTMLButtonElement>) => void
}

export default function CompactTitleRow({ icon, title, focused, onClose }: CompactTitleRowProps) {
  return (
    <div {...dragProps()} data-window-active={focused ? 'true' : 'false'} data-testid="light-title-row" style={ROW}>
      <div {...dragProps()} style={BOX}>
        {icon !== null && <CompactTitleIcon icon={icon} />}
        <h1 {...dragProps()} {...MODAL_LIVE} title={title} style={COMPACT_TITLE_TEXT}>
          {title}
        </h1>
      </div>
      <CloseWindowButton testId="light-window-close" compact onPress={onClose} />
    </div>
  )
}

// A press on the icon goes to the box or the tab it stands in: a drag area counts only when it is itself what is pressed (`dragRegion.ts`).
const ICON: CSSProperties = { flexShrink: 0, color: 'var(--tab-text-inactive)', pointerEvents: 'none' }

const ROW: CSSProperties = { ...COMPACT_ROW, display: 'flex', alignItems: 'flex-start' }

const BOX: CSSProperties = {
  ...COMPACT_TITLE_BOX,
  flex: '1 1 0px',
  minWidth: 0,
  margin: `${COMPACT_TOP_GAP}px 0 0 ${COMPACT_INSET}px`,
  color: 'var(--tab-text)',
}
