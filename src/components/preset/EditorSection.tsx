// One section of the preset editor: its header — the kind name only (G7) and, at its right end when given, "+" then "⇐" —
//   its rows, then the conflict lines about them (red, one line per conflict; there are no warning lines under a section, R22).

import type { ReactNode } from 'react'
import { ArrowLeftToLine, Plus } from 'lucide-react'

import { t } from '../../i18n'
import { IconButton } from '../ui/Button'
import { useOpenerPress } from '../ui/openerPress'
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

/** The buttons of a section's head. */
export interface SectionActions {
  /** "+": search this kind (piece C) or type a folder (piece E); absent = no button. */
  onAdd?: () => void
  /** "+" opens a popover, and whether it is open; absent = it opens none (the folder form opens in place). */
  addOpen?: boolean
  addSelected?: AddSelected
}

export interface EditorSectionProps extends SectionActions {
  section: DraftSection
  title: string
  /** The conflict lines about this section's rows, already worded. */
  conflicts: readonly string[]
  children: ReactNode
}

/** The name at the head of an editor. */
export const EDITOR_TITLE = 'truncate text-[14px] leading-5 font-semibold'
/** What went wrong around a field and says nothing about the value in it — that is the field's own `error`. */
export const FIELD_ROW_FAILURE = 'px-1 pb-1 [overflow-wrap:anywhere] text-[var(--cue-warning)]'
/** The small buttons beside a field, level with its box and not with the lines under it. */
export const FIELD_ROW_BUTTONS = 'flex h-[30px] shrink-0 items-center gap-1.5'
/** A section's head and its title, with the section's buttons at the right end — both editor targets (sizes: Chrome's side panel heading). */
export const SECTION_HEAD = 'flex h-9 min-w-0 items-center gap-1 px-1'
export const SECTION_TITLE = 'min-w-0 flex-1 truncate text-[14px] leading-5 font-medium'

/** A section header's "+" and "⇐" — each drawn only when given. Also the agent target's Presets area header. */
export function SectionButtons({ title, onAdd, addOpen, addSelected }: SectionActions & { title: string }) {
  const opener = useOpenerPress(addOpen === true)
  return (
    <>
      {onAdd ? (
        <IconButton
          small
          label={t('presetEditor.add', { section: title })}
          aria-haspopup={addOpen === undefined ? undefined : 'dialog'}
          aria-expanded={addOpen}
          onPointerDown={opener.onPointerDown}
          onClick={e => {
            if (!opener.closes(e)) onAdd()
          }}
        >
          <Plus aria-hidden="true" />
        </IconButton>
      ) : null}
      {addSelected ? (
        <IconButton small label={addSelected.tooltip} disabled={!addSelected.enabled} onClick={addSelected.run}>
          <ArrowLeftToLine aria-hidden="true" />
        </IconButton>
      ) : null}
    </>
  )
}

export default function EditorSection({ section, title, conflicts, children, ...actions }: EditorSectionProps) {
  return (
    <section aria-label={title} data-editor-section={section} className="flex flex-col">
      <div className={SECTION_HEAD}>
        <h3 className={SECTION_TITLE}>{title}</h3>
        <SectionButtons title={title} {...actions} />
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
