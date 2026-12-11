// The preset editor's folder section (ADR-0341 folder entries): the section header's "+" opens a path input with "Browse…" (the
//   OS folder picker, ADR-0496 — screen-only); a typed or picked path enters the draft only after `preset.previewFolder` answered
//   that `preset.add` would take it, in the normalized form that answer returns, and a path the draft already lists is skipped.
//   A refusal shows with the same wording as the row mark of the same code. The rows themselves are the editor's own rows
//   (marks, ×, selection) — this section only adds the add form around them. The check is `fetchPresetPreviewFolder`, the same
//   cached read a folder row's detail card draws (`usePresetPreviewFolder`).
// Closing the form (Esc, an add) with the focus inside it puts the focus back on the section's "+", never on <body>, so the
//   editor's keys (Ctrl+Z) keep working.

import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'

import type { PresetPreviewFolderOk } from '../../api/busTypes'
import { pickFolder } from '../../api/localOs'
import { t } from '../../i18n'
import { blockReasonText, escapeControls } from '../../lib/launchText'
import { fetchPresetPreviewFolder } from '../../slots/library/libraryQueries'
import EditorSection from './EditorSection'
import type { DraftEdit, DraftEntry } from './presetDraft'
import { folderItem } from './presetProblems'
import { failureText } from './presetWords'

type Refusal = NonNullable<PresetPreviewFolderOk['refused']>

/** Why `preset.add` would refuse a folder, worded like the row mark of the same code (`folder D:/x: folder not found …`). */
export function refusalText(refused: Refusal): string {
  // ADR-0387: the edit answers carry the same code + args as the launch rows, so the launch row wording serves both.
  return blockReasonText({
    kind: 'broken',
    item: folderItem(refused.path),
    code: refused.code,
    args: { path: refused.path, why: refused.why ?? null },
  })
}

type AddState =
  | { status: 'idle' }
  | { status: 'checking' }
  | { status: 'refused'; text: string }
  | { status: 'duplicate'; path: string }
  | { status: 'failed'; text: string }

export interface FolderSectionProps {
  title: string
  /** The conflict lines about the folder rows, already worded. */
  conflicts: readonly string[]
  /** The draft's folder list — a normalized path it already holds is skipped. */
  folders: readonly DraftEntry[]
  /** No "+" (a built-in preset). */
  readOnly: boolean
  /** The folder row pressed last — an added folder goes after it; `null` = at the end. */
  after: string | null
  dispatch: (edit: DraftEdit) => void
  /** The folder rows. */
  children: ReactNode
}

const BUTTON = 'shrink-0 rounded px-1 disabled:opacity-40 enabled:hover:bg-[var(--row-hover-bg)]'

export default function FolderSection({ title, conflicts, folders, readOnly, after, dispatch, children }: FolderSectionProps) {
  const [open, setOpen] = useState(false)
  const [text, setText] = useState('')
  const [state, setState] = useState<AddState>({ status: 'idle' })
  /** Numbers each check; only the answer of the last one sent is applied, and none after unmount. */
  const sent = useRef(0)
  useEffect(
    () => () => {
      sent.current = -1
    },
    [],
  )
  const latest = useRef({ folders, after, dispatch })
  latest.current = { folders, after, dispatch }
  const rootRef = useRef<HTMLDivElement>(null)
  const formRef = useRef<HTMLFormElement>(null)

  /** Closes the form; the focus, when it was in the form (or already dropped to <body>), goes back to the "+" it came from. */
  const closeForm = useCallback(() => {
    sent.current += 1
    const active = document.activeElement
    if (active === null || active === document.body || formRef.current?.contains(active)) {
      const label = t('presetEditor.add', { section: title })
      rootRef.current?.querySelector<HTMLButtonElement>(`[data-editor-section="folders"] button[aria-label="${label}"]`)?.focus()
    }
    setOpen(false)
    setState({ status: 'idle' })
  }, [title])
  const latestClose = useRef(closeForm)
  latestClose.current = closeForm

  const tryAdd = useCallback((folder: string) => {
    const number = ++sent.current
    setState({ status: 'checking' })
    fetchPresetPreviewFolder(folder).then(
      answer => {
        if (number !== sent.current) return
        if (answer.refused) {
          setState({ status: 'refused', text: refusalText(answer.refused) })
          return
        }
        const path = answer.path
        if (path == null) {
          // Unreachable by the command's contract (no refusal = an absolute path); shown rather than added blind.
          console.warn('[FolderSection] preset.previewFolder answered neither a path nor a refusal')
          setState({ status: 'failed', text: t('presetEditorE.checkFailed', { why: t('presetEditorE.whyNoPath') }) })
          return
        }
        const { folders: current, after: anchor, dispatch: send } = latest.current
        if (current.some(f => f.path === path)) {
          setState({ status: 'duplicate', path })
          return
        }
        send({ type: 'add', section: 'folders', entries: [{ path, backend: null }], after: anchor })
        setText('')
        latestClose.current()
      },
      (e: unknown) => {
        if (number !== sent.current) return
        const why = failureText(e)
        console.warn(`[FolderSection] preset.previewFolder failed: ${why}`)
        setState({ status: 'failed', text: t('presetEditorE.checkFailed', { why }) })
      },
    )
  }, [])

  const submit = (e: FormEvent) => {
    e.preventDefault()
    const folder = text.trim()
    if (folder !== '') tryAdd(folder)
  }
  const browse = () => {
    pickFolder(t('presetEditorE.pickTitle')).then(
      picked => {
        if (picked === null) return
        setText(picked)
        tryAdd(picked)
      },
      (e: unknown) => {
        const why = failureText(e)
        console.warn(`[FolderSection] os_pick_folder failed: ${why}`)
        setState({ status: 'failed', text: t('presetEditorE.pickFailed', { why }) })
      },
    )
  }
  const checking = state.status === 'checking'
  return (
    <div ref={rootRef} className="flex flex-col">
      <EditorSection
        section="folders"
        title={title}
        conflicts={conflicts}
        onAdd={readOnly ? undefined : () => (open ? closeForm() : setOpen(true))}
      >
        {children}
      </EditorSection>
      {open ? (
        <form ref={formRef} className="flex flex-col gap-0.5 px-1" aria-label={t('presetEditorE.formLabel')} onSubmit={submit}>
          <div className="flex min-w-0 items-center gap-1">
            <input
              type="text"
              // The form opens on "+": the person came to type a path.
              autoFocus
              className="min-w-0 flex-1 rounded px-1"
              style={{ border: '1px solid var(--border)', background: 'transparent' }}
              aria-label={t('presetEditorE.pathLabel')}
              placeholder={t('presetEditorE.pathPlaceholder')}
              value={text}
              onChange={e => setText(e.target.value)}
              onKeyDown={e => {
                if (e.key !== 'Escape') return
                e.preventDefault()
                e.stopPropagation()
                closeForm()
              }}
            />
            <button type="button" className={BUTTON} style={{ border: '1px solid var(--border)' }} onClick={browse}>
              {t('presetEditorE.browse')}
            </button>
            <button
              type="submit"
              className={BUTTON}
              style={{ border: '1px solid var(--border)' }}
              disabled={checking || text.trim() === ''}
            >
              {t('presetEditorE.add')}
            </button>
          </div>
          {checking ? (
            <p role="status" className="text-muted">
              {t('presetEditorE.checking')}
            </p>
          ) : null}
          {state.status === 'refused' ? (
            <p role="alert" style={{ color: 'var(--cue-blocking)' }}>
              {t('presetEditorE.refused', { reason: state.text })}
            </p>
          ) : null}
          {state.status === 'duplicate' ? (
            <p role="status" className="text-muted">
              {t('presetEditorE.duplicate', { path: escapeControls(state.path) })}
            </p>
          ) : null}
          {state.status === 'failed' ? (
            <p role="alert" style={{ color: 'var(--cue-warning)' }}>
              {state.text}
            </p>
          ) : null}
        </form>
      ) : null}
    </div>
  )
}
