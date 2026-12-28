// The list "Move under…" of an agent's row menu opens, where a finger does not drag the row: the agents it can go under and the top level, the
//   place it has now marked. One press moves it. In the form of the agent monitoring picker (`components/slot/AgentMonitoringPicker.tsx`).
// What may be a parent is the caller's: the same rule as the drag's drop.
// ADR-0072

import { useId, useRef, useState } from 'react'
import { Check } from 'lucide-react'

import { SearchField } from '../components/ui/Field'
import { Modal } from '../components/ui/Modal'
import { ScrollArea } from '../components/ui/scroll-area'
import { SoftDisabledButton } from '../components/ui/SoftDisabledButton'
import { t } from '../i18n'

export interface MoveTarget {
  id: string
  name: string
  cwd: string
}

export interface MoveUnderPickerProps {
  /** The agent that moves. */
  name: string
  /** The agent it is under now; `null` = the top level. */
  current: string | null
  targets: readonly MoveTarget[]
  onPick: (parent: string | null) => void
  onClose: () => void
}

export default function MoveUnderPicker({ name, current, targets, onPick, onClose }: MoveUnderPickerProps) {
  const [query, setQuery] = useState('')
  const titleId = useId()
  const list = useRef<HTMLDivElement>(null)
  const q = query.trim().toLowerCase()
  const shown = targets.filter(target => target.name.toLowerCase().includes(q) || target.cwd.toLowerCase().includes(q))
  const row = (id: string | null, label: string, detail: string) => (
    <SoftDisabledButton
      key={id ?? ''}
      data-move-target={id ?? ''}
      aria-current={id === current || undefined}
      className="mt-1 flex w-full items-center justify-between gap-4 rounded-[var(--radius-control)] px-2.5 py-2 text-left hover:bg-[var(--row-hover-bg)] focus-visible:-outline-offset-2"
      onClick={() => {
        onClose()
        if (id !== current) onPick(id)
      }}
    >
      <span className="min-w-0">
        <span className="block truncate font-semibold">{label}</span>
        <span className="block truncate text-muted">{detail}</span>
      </span>
      {id === current && <Check size={16} aria-hidden="true" className="shrink-0" />}
    </SoftDisabledButton>
  )
  return (
    <Modal
      testId="move-under-picker"
      labelledBy={titleId}
      maxWidth={480}
      fill
      padding={12}
      onEscape={onClose}
      onBack={onClose}
      lightDismiss={onClose}
      // Not the search field: the phone's keyboard would cover the list.
      initialFocus={list}
    >
      <div ref={list} tabIndex={-1} style={{ maxHeight: '60vh', display: 'flex', flexDirection: 'column', fontSize: '13px', outline: 'none' }}>
        <h2 id={titleId} className="ui-dialog-title mb-2">
          {t('touch.moveUnderTitle', { name })}
        </h2>
        <SearchField label={t('agent.monitoringSearch')} value={query} onChange={setQuery} />
        {/* `flex flex-col` is what makes it scroll — why is told at the same line of `AgentMonitoringPicker.tsx`. */}
        <ScrollArea className="flex flex-col" style={{ flex: 1, minHeight: 0, marginTop: '4px' }}>
          {q === '' && row(null, t('touch.topLevel'), t('touch.topLevelHint'))}
          {shown.map(target => row(target.id, target.name, target.cwd))}
          {q !== '' && shown.length === 0 && <p className="m-0 p-3 text-muted">{t('agent.noCandidates')}</p>}
        </ScrollArea>
      </div>
    </Modal>
  )
}
