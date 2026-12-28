// The preset editor's folder section (ADR-0341 folder entries): the section header's "+" opens a path input with "Browse…" (the
//   OS folder picker, ADR-0496 — screen-only); a typed or picked path enters the draft only after `preset.previewFolder` answered
//   that `preset.add` would take it, in the normalized form that answer returns, and a path the draft already lists is skipped.
//   A refusal shows with the same wording as the row mark of the same code. The rows themselves are the editor's own rows
//   (marks, ×, selection) — this section only adds the add form around them. The check is `fetchPresetPreviewFolder`, the same
//   cached read a folder row's detail card draws (`usePresetPreviewFolder`).
// Closing the form (Esc anywhere in it, an add) with the focus inside it puts the focus back on the section's "+", never on <body>,
//   so the editor's keys (Ctrl+Z) keep working; a reopened form starts empty. Add puts the focus on the path input, and a check that
//   ends without adding puts it back there; closing drops a check still pending.

import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'

import type { PresetPreviewFolderOk } from '../../api/busTypes'
import { pickFolder } from '../../api/localOs'
import { OWN_ESCAPE_ATTR } from '../../commands/focusScope'
import { useBackLayer } from '../../device/backLayers'
import { t } from '../../i18n'
import { blockReasonText, escapeControls } from '../../lib/launchText'
import { fetchPresetPreviewFolder } from '../../slots/library/libraryQueries'
import { Button } from '../ui/Button'
import { TextField } from '../ui/Field'
import { useTabShown } from '../ui/tabShown'
import EditorSection, { FIELD_ROW_BUTTONS, FIELD_ROW_FAILURE } from './EditorSection'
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
  /** The text in the field cannot be added — the field's error, gone when it is edited. */
  | { status: 'refused'; text: string }
  | { status: 'duplicate'; path: string }
  /** Anything else that went wrong, on a line of its own. */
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

/** The focus is in `form` or already dropped to <body> — the form may move it. */
function focusIsOurs(form: HTMLFormElement | null): boolean {
  const active = document.activeElement
  return active === null || active === document.body || (form?.contains(active) ?? false)
}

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
  const latest = useRef({ folders, after, dispatch, text })
  latest.current = { folders, after, dispatch, text }
  const rootRef = useRef<HTMLDivElement>(null)
  const formRef = useRef<HTMLFormElement>(null)
  const inputRef = useRef<HTMLInputElement>(null)

  /** Closes the form and clears its text; the focus, when it is ours, goes back to the "+" it came from. */
  const closeForm = useCallback(() => {
    sent.current += 1
    if (focusIsOurs(formRef.current)) {
      const label = t('presetEditor.add', { section: title })
      rootRef.current?.querySelector<HTMLButtonElement>(`[data-editor-section="folders"] button[aria-label="${label}"]`)?.focus()
    }
    setOpen(false)
    setText('')
    setState({ status: 'idle' })
  }, [title])
  const tabShown = useTabShown()
  useBackLayer(open && tabShown ? closeForm : null)

  useEffect(() => {
    if (state.status === 'refused' || state.status === 'duplicate' || state.status === 'failed') {
      if (focusIsOurs(formRef.current)) inputRef.current?.focus()
    }
  }, [state])

  const latestClose = useRef(closeForm)
  latestClose.current = closeForm

  const tryAdd = useCallback((folder: string) => {
    const number = ++sent.current
    setState({ status: 'checking' })
    fetchPresetPreviewFolder(folder).then(
      answer => {
        if (number !== sent.current) return
        if (answer.refused) {
          const why = t('presetEditorE.refused', { reason: refusalText(answer.refused) })
          // Edited since it was sent: the refusal, which names its folder, is not about the text in the field.
          setState({ status: latest.current.text.trim() === folder.trim() ? 'refused' : 'failed', text: why })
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
    if (folder !== '') {
      // The person goes on in the field — to correct the path, or to leave with Esc.
      if (focusIsOurs(formRef.current)) inputRef.current?.focus()
      tryAdd(folder)
    }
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
  const progress = checking
    ? t('presetEditorE.checking')
    : state.status === 'duplicate'
      ? t('presetEditorE.duplicate', { path: escapeControls(state.path) })
      : null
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
        <form
          ref={formRef}
          className="flex min-w-0 flex-col"
          aria-label={t('presetEditorE.formLabel')}
          onSubmit={submit}
          {...{ [OWN_ESCAPE_ATTR]: '' }}
          // On the form, not the input: after Browse… the focus is on a button.
          onKeyDown={e => {
            if (e.key !== 'Escape') return
            e.preventDefault()
            e.stopPropagation()
            closeForm()
          }}
        >
          <div className="flex min-w-0 items-start gap-1.5 px-1 pb-1">
            <TextField
              ref={inputRef}
              // The form opens on "+": the person came to type a path.
              autoFocus
              aria-label={t('presetEditorE.pathLabel')}
              placeholder={t('presetEditorE.pathPlaceholder')}
              value={text}
              onChange={e => {
                setText(e.target.value)
                if (state.status === 'refused' || state.status === 'duplicate') setState({ status: 'idle' })
              }}
              error={state.status === 'refused' ? state.text : undefined}
              help={progress === null ? undefined : <span role="status">{progress}</span>}
            />
            <div className={FIELD_ROW_BUTTONS}>
              <Button small onClick={browse}>
                {t('presetEditorE.browse')}
              </Button>
              <Button small kind="main" type="submit" disabled={checking || text.trim() === ''}>
                {t('presetEditorE.add')}
              </Button>
            </div>
          </div>
          {state.status === 'failed' ? (
            <p role="alert" className={FIELD_ROW_FAILURE}>
              {state.text}
            </p>
          ) : null}
        </form>
      ) : null}
    </div>
  )
}
