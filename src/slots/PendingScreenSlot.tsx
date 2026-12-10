// ADR-0428: the stand-in for the Library and Agent Presets screens until they are built — the slot's name and one line saying so,
//   so such a slot never falls through to the empty-slot "+" (which invites replacing it). It reports focus for find-and-focus.

import { useId } from 'react'

import { useViewStore } from '../store/viewStore'
import { t } from '../i18n'
import { reportSlotFocus } from './focusReport'

export default function PendingScreenSlot({ slotId, title }: { slotId: string; title: string }) {
  const generation = useViewStore(s => s.slotGenerations[slotId] ?? 0)
  const report = () => reportSlotFocus(slotId, generation)
  const textId = useId()
  return (
    <div
      data-slot-pending=""
      data-focus-report={slotId}
      role="region"
      aria-label={title}
      aria-describedby={textId}
      // Focusable, so a click gives it the focus the report follows (and Tab reaches it).
      tabIndex={0}
      onPointerDownCapture={report}
      onFocusCapture={report}
      // No outline-none: in Tailwind 4 it sets the outline style variable the focus-visible ring draws with to none.
      className="flex size-full flex-col items-center justify-center gap-1 focus-visible:outline focus-visible:outline-1 focus-visible:outline-accent focus-visible:-outline-offset-2"
      style={{ fontFamily: 'var(--font-ui)', fontSize: '12px' }}
    >
      <span className="text-foreground">{title}</span>
      <span id={textId} className="text-muted">
        {t('slot.screenPending')}
      </span>
    </div>
  )
}
