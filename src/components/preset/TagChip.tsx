// A row's backend tag chip (PRD R54: none = common · claude · codex). Hold 13 default: the single backend word until S52 brings the
//   harness list. A press opens the words `preset.backendTags` reads (the daemon's selectable list, not hard-coded) in the shared
//   ContextMenu; a pick is the caller's `setTag` draft edit, saved by [Save]. The LLM changes a preset file's tag with the bus
//   `preset.setBackend`.

import { useState, type MouseEvent } from 'react'

import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { usePresetBackendTags, type LibraryQuery } from '../../slots/library/libraryQueries'
import type { PresetBackendTagsOk } from '../../api/busTypes'
import ContextMenu, { type ContextMenuItem } from '../ui/ContextMenu'
import type { Rect } from '../ui/floatingPlacement'
import { failureText } from './presetWords'

export interface TagChipProps {
  /** `null` = common (every backend). */
  backend: string | null
  /** The row's name, for the chip's label. */
  name: string
  /** The row's entry. The rows are keyed by place, so after a move this chip may show another entry — its open menu then closes. */
  path: string
  /** A pick; absent = a read-only row — the chip only shows a set tag and does not open. */
  onChange?: (backend: string | null) => void
}

const CHIP_CLASS = 'shrink-0 rounded px-1 text-muted'
const CHIP_STYLE = { border: '1px solid var(--border)' }

/** The menu rows: common, then each selectable word — the row's own word too when the daemon no longer offers it. */
export function tagMenuItems(
  backend: string | null,
  read: Pick<LibraryQuery<PresetBackendTagsOk>, 'data' | 'error'>,
  pick: (backend: string | null) => void,
): ContextMenuItem[] {
  if (read.error) return [{ id: 'failed', label: t('presetEditorD.tagsFailed', { why: failureText(read.error) }), disabled: true }]
  if (!read.data) return [{ id: 'loading', label: t('presetEditor.loading'), disabled: true }]
  const words = backend === null || read.data.tags.includes(backend) ? read.data.tags : [...read.data.tags, backend]
  return [
    { id: 'common', label: t('presetEditorD.tagCommon'), checked: backend === null, onSelect: () => pick(null) },
    ...words.map(word => ({
      id: `tag:${word}`,
      label: escapeControls(word),
      checked: backend === word,
      onSelect: () => pick(word),
    })),
  ]
}

function TagMenu({ rect, backend, pick, onClose }: { rect: Rect; backend: string | null; pick: (b: string | null) => void; onClose: () => void }) {
  const read = usePresetBackendTags()
  return <ContextMenu rect={rect} items={tagMenuItems(backend, read, pick)} onClose={onClose} markerPrefix="tag-menu" />
}

export default function TagChip({ backend, name, path, onChange }: TagChipProps) {
  const [menuAt, setMenuAt] = useState<{ rect: Rect; path: string } | null>(null)
  // A menu opened for another entry (the row moved away from this place) would set that place's tag, so it closes.
  if (menuAt !== null && menuAt.path !== path) setMenuAt(null)
  const word = backend === null ? null : escapeControls(backend)
  if (!onChange) {
    return word === null ? null : (
      <span className={CHIP_CLASS} style={CHIP_STYLE}>
        {word}
      </span>
    )
  }
  const label = word ?? t('presetEditorD.tagCommon')
  const open = (e: MouseEvent<HTMLButtonElement>) => {
    // The press is the chip's, not the row's (no select, no expand).
    e.stopPropagation()
    const { left, top, right, bottom } = e.currentTarget.getBoundingClientRect()
    // The chip's rectangle, not a point: a point with no room below flips to just above itself, over the chip.
    setMenuAt({ rect: { left, top, right, bottom }, path })
  }
  return (
    <>
      <button
        type="button"
        aria-label={t('presetEditorD.tagLabel', { name, tag: label })}
        aria-haspopup="menu"
        aria-expanded={menuAt !== null}
        title={t('presetEditorD.tagLabel', { name, tag: label })}
        className={`${CHIP_CLASS} hover:bg-[var(--row-hover-bg)]${
          // A common row shows its chip only on hover or focus — the mark is for rows kept to one backend (SD10).
          backend === null && menuAt === null ? ' opacity-0 group-hover:opacity-100 focus:opacity-100' : ''
        }`}
        style={CHIP_STYLE}
        onClick={open}
      >
        {label}
      </button>
      {menuAt ? (
        <TagMenu rect={menuAt.rect} backend={backend} pick={b => onChange(b)} onClose={() => setMenuAt(null)} />
      ) : null}
    </>
  )
}
