// One section of the preset editor: its header — the kind name only (G7) and, when a later piece supplies them, "+" then "⇐" —
//   its rows, then the conflict lines about them (red, one line per conflict; there are no warning lines under a section, R22).

import type { ReactNode } from 'react'
import { ArrowLeftToLine, Plus } from 'lucide-react'

import { t } from '../../i18n'
import type { DraftSection } from './presetDraft'

/** "⇐": add the selection of the library slot whose selection changed last (piece C · ADR-0524 d4). */
export interface AddSelected {
  enabled: boolean
  /**
   * "Add selected skill" …; when disabled, why — "Select a skill in a library slot first", or the reasons nothing selected can go in
   * (ui-rules R8: "Already added", "Would create a cycle", "Conflicts with <name>" …).
   */
  tooltip: string
  run: () => void
}

export interface EditorSectionProps {
  section: DraftSection
  title: string
  /** "+": search this kind (piece C) or type a folder (piece E); absent = no button. */
  onAdd?: () => void
  addSelected?: AddSelected
  /** The conflict lines about this section's rows, already worded. */
  conflicts: readonly string[]
  children: ReactNode
}

const HEADER_BUTTON = 'rounded px-0.5 disabled:opacity-40 enabled:hover:bg-[var(--row-hover-bg)]'

/** A section header's "+" and "⇐" — each drawn only when given. Also the agent target's Presets area header. */
export function SectionButtons({ title, onAdd, addSelected }: { title: string; onAdd?: () => void; addSelected?: AddSelected }) {
  return (
    <>
      {onAdd ? (
        <button type="button" className={HEADER_BUTTON} aria-label={t('presetEditor.add', { section: title })} onClick={onAdd}>
          <Plus size={12} aria-hidden="true" />
        </button>
      ) : null}
      {addSelected ? (
        <button
          type="button"
          className={HEADER_BUTTON}
          aria-label={addSelected.tooltip}
          title={addSelected.tooltip}
          disabled={!addSelected.enabled}
          onClick={addSelected.run}
        >
          <ArrowLeftToLine size={12} aria-hidden="true" />
        </button>
      ) : null}
    </>
  )
}

export default function EditorSection({ section, title, onAdd, addSelected, conflicts, children }: EditorSectionProps) {
  return (
    <section aria-label={title} data-editor-section={section} className="flex flex-col">
      <div className="flex items-center gap-1 px-1 pt-1">
        <h3 className="text-muted">{title}</h3>
        <SectionButtons title={title} onAdd={onAdd} addSelected={addSelected} />
      </div>
      <div role="list" aria-label={title}>
        {children}
      </div>
      {conflicts.map((line, i) => (
        <p key={i} role="note" className="px-1" style={{ color: 'var(--cue-blocking)' }}>
          {line}
        </p>
      ))}
    </section>
  )
}
