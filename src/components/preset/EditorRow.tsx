// One row of the preset editor: ⋮⋮ handle slot · kind icon · name · tag slot · its ⚠ / ⛔ mark (and a collapsed preset row's
//   worst mark of what it contains) · × remove. A missing item is drawn dotted with "Not found" — a missing folder entry reads
//   "Folder not found — <path>" and an unreadable one says "Cannot be read" (PRD R22). The row is focusable; when the editor asks
//   for it (a problem line was pressed) it scrolls into view, takes the focus and flashes its border.

import { useEffect, useRef, type MouseEvent, type ReactNode } from 'react'
import { ChevronDown, ChevronRight, X, type LucideIcon } from 'lucide-react'

import type { ProblemRow } from '../../api/busTypes'
import { t } from '../../i18n'
import { problemLine, ProblemMark } from './ProblemList'
import { worst, type Severity } from './presetProblems'

export interface EditorRowProps {
  /** The row's key (`rowKey`) — what a problem line, the selection and the focus request name it by. */
  rowKey: string
  icon: LucideIcon
  name: string
  /** The tooltip — the full path. */
  title: string
  /** A folder entry (`name` = its path): folder wording for not found and unreadable, and no [Relink] (R22). */
  folder?: boolean
  /** Nesting level: 0 = the editor's own lists, 1 = inside an expanded preset row, … */
  depth: number
  /** The ⋮⋮ reorder handle — piece D supplies it; absent = none drawn. */
  handle?: ReactNode
  /** The backend tag — piece D supplies the chip that changes it; absent = none drawn. */
  tag?: ReactNode
  /** Drawn right after "Not found" on a missing row — piece C's [Relink]; absent or a row that is not missing = none. */
  afterMissing?: ReactNode
  /** The problem rows about this row itself. */
  marks: readonly ProblemRow[]
  /** A collapsed preset row: the worst mark of the rows inside it (uncounted, SD37); `null` = none or expanded. */
  inside?: Severity | null
  /** A preset row: whether it is expanded; absent = the row does not expand. */
  expanded?: boolean
  selected: boolean
  /** The border flashes for about a second after a problem line took the person here. */
  flashing: boolean
  /** The editor asks this row to scroll into view and take the focus; it calls `onFocused` once it has. */
  focusRequested: boolean
  onFocused: () => void
  /** A press (click, Enter, Space): select the row as the insertion point; a preset row also toggles its expansion. */
  onPress: () => void
  /** Right-click — piece B opens the row menu ("Show in reference graph"); absent = the browser's own. */
  onContextMenu?: (e: MouseEvent<HTMLDivElement>) => void
  /** Double-click — piece B goes to the item in the library; absent = nothing. */
  onDoubleClick?: () => void
  /** × — absent in read-only mode. */
  onRemove?: () => void
}

const INDENT_PX = 14

export default function EditorRow(props: EditorRowProps) {
  const { marks, inside, expanded, focusRequested, onFocused } = props
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!focusRequested) return
    ref.current?.scrollIntoView({ block: 'nearest' })
    ref.current?.focus()
    onFocused()
  }, [focusRequested, onFocused])

  const own = worst(marks)
  const missing = marks.some(m => m.kind === 'missing')
  const missingFolder = missing && props.folder === true
  const unreadableFolder = props.folder === true && marks.some(m => m.code === 'folder-unreadable')
  const Icon = props.icon
  const Chevron = expanded ? ChevronDown : ChevronRight
  return (
    <div
      ref={ref}
      role="listitem"
      tabIndex={0}
      aria-label={props.name}
      data-row-key={props.rowKey}
      data-expanded={expanded === undefined ? undefined : String(expanded)}
      data-selected={props.selected ? '' : undefined}
      data-flashing={props.flashing ? '' : undefined}
      title={props.title}
      className="group flex min-w-0 cursor-default items-center gap-1 rounded px-1 hover:bg-[var(--row-hover-bg)] focus:outline-none focus-visible:[outline:var(--row-focus-outline)]"
      style={{
        paddingLeft: 4 + props.depth * INDENT_PX,
        border: props.flashing ? '1px solid var(--accent)' : missing ? '1px dotted var(--border)' : '1px solid transparent',
        ...(props.selected ? { background: 'var(--row-selected-bg)' } : {}),
      }}
      onClick={props.onPress}
      onKeyDown={e => {
        if (e.target !== e.currentTarget || (e.key !== 'Enter' && e.key !== ' ')) return
        e.preventDefault()
        props.onPress()
      }}
      onContextMenu={props.onContextMenu}
      onDoubleClick={props.onDoubleClick}
    >
      {props.handle}
      {expanded !== undefined ? <Chevron size={12} aria-hidden="true" className="shrink-0" /> : null}
      <Icon size={14} aria-hidden="true" className="shrink-0" />
      <span className="truncate">{missingFolder ? t('presetEditor.folderNotFound', { path: props.name }) : props.name}</span>
      {props.tag}
      {missing && !missingFolder ? <span className="shrink-0 text-muted">{t('presetEditor.notFound')}</span> : null}
      {missing && !missingFolder ? props.afterMissing : null}
      {unreadableFolder ? <span className="shrink-0 text-muted">{t('presetEditor.cannotBeRead')}</span> : null}
      {own ? (
        <span className="shrink-0" data-row-mark={own} title={marks.map(problemLine).join('\n')}>
          <ProblemMark blocking={own === 'blocking'} />
        </span>
      ) : null}
      {inside ? (
        <span
          className="shrink-0"
          data-row-inside={inside}
          title={inside === 'blocking' ? t('presetEditor.containsBlocking') : t('presetEditor.containsSkipped')}
        >
          <ProblemMark blocking={inside === 'blocking'} />
        </span>
      ) : null}
      {props.onRemove ? (
        <button
          type="button"
          aria-label={t('presetEditor.remove', { name: props.name })}
          title={t('presetEditor.remove', { name: props.name })}
          className="ml-auto shrink-0 rounded px-0.5 opacity-60 hover:bg-[var(--row-hover-bg)] hover:opacity-100"
          onClick={e => {
            e.stopPropagation()
            props.onRemove?.()
          }}
        >
          <X size={12} aria-hidden="true" />
        </button>
      ) : null}
    </div>
  )
}
