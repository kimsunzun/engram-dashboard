// The quit held for drafts (ADR-0338 decisions 2 · 10 · ADR-0525): tray Quit writes every dirty draft before the daemon stops; a draft
//   that could not be written, or whose save is still out, holds the quit and main asks about it — the close question for each held
//   draft still dirty: [Save] asks the shell to save (a failure shows in this question, and the quit stays held), [Don't save] reverts
//   it, [Cancel] ends this hold (`draft_quit_cancel` with its id — tray Quit asks again next time). A draft whose save is still out
//   shows "still saving" with [Cancel] only — nothing acts on a save in flight; its question comes if it settles still dirty. There is
//   no "go on": once every held draft is clean or gone the shell quits by itself (ADR-0451 — no page starts a quit).
// The hold comes as `drafts:quit-held` and is also read on mount (a window the hold brought up missed the event); whether a held
//   draft is still dirty, and still saving, is the shell's `draft_list` kept by `drafts:changed` (`draftSummary`).
// ADR-0525 · ADR-0338 decision 10

import { useEffect, useId, useState } from 'react'

import { EVT_DRAFTS_QUIT_HELD, draftFailureText, presetDrafts, type QuitHeld } from '../../api/presetDrafts'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { pathKey, presetName } from '../../lib/libraryPath'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { Modal } from '../ui/Modal'
import { useAllUnsaved, useDraftsRead, watchDrafts } from './draftSummary'
import { draftRefusalText, saveOutcomeText } from './presetWords'

// The shell exports the shape as a type, so a mismatch means a broken build — dropped with a log rather than asked.
function isHeld(raw: unknown): raw is QuitHeld {
  const n = raw as Partial<QuitHeld> | null
  return typeof n?.hold === 'number' && Array.isArray(n.drafts)
}

export default function QuitHeldQuestion() {
  const [held, setHeld] = useState<QuitHeld | null>(null)
  const [failure, setFailure] = useState<{ path: string; text: string } | null>(null)
  const [busy, setBusy] = useState(false)
  const unsaved = useAllUnsaved()
  const read = useDraftsRead()
  const titleId = useId()

  useEffect(() => {
    let live = true
    let release: (() => void) | null = null
    const take = (hold: QuitHeld) => {
      if (!live) return
      setHeld(hold)
      setFailure(null)
    }
    presetDrafts
      .listen(EVT_DRAFTS_QUIT_HELD, raw => {
        if (isHeld(raw)) take(raw)
        else console.warn(`[QuitHeldQuestion] ${EVT_DRAFTS_QUIT_HELD}: not the notice shape — dropped`, raw)
      })
      .then(
        off => {
          if (live) release = off
          else off()
        },
        (e: unknown) => console.error(`[QuitHeldQuestion] listening failed: ${escapeControls(String(e))}`),
      )
      .then(() => presetDrafts.quitHeld())
      .then(
        hold => {
          if (hold !== null && hold !== undefined) take(hold)
        },
        (e: unknown) => console.error(`[QuitHeldQuestion] draft_quit_held failed: ${escapeControls(draftFailureText(e))}`),
      )
    return () => {
      live = false
      release?.()
    }
  }, [])

  useEffect(() => {
    for (const draft of held?.drafts ?? []) watchDrafts(draft.daemon_id)
  }, [held])

  if (held === null || busy) return null
  // The first held draft not yet known to be clean.
  const draft = held.drafts.find(d => read[d.daemon_id] !== true || unsaved[d.daemon_id]?.[pathKey(d.path)] !== undefined)
  if (draft === undefined || read[draft.daemon_id] !== true) return null
  const row = unsaved[draft.daemon_id]?.[pathKey(draft.path)]
  if (row === undefined) return null
  const name = presetName(draft.path)

  const cancel = () => {
    const hold = held.hold
    setHeld(null)
    presetDrafts.quitCancel(hold).then(
      cancelled => {
        if (!cancelled) console.warn(`[QuitHeldQuestion] draft_quit_cancel: hold ${hold} not in force`)
      },
      (e: unknown) => console.error(`[QuitHeldQuestion] draft_quit_cancel failed: ${escapeControls(draftFailureText(e))}`),
    )
  }

  const act = async (work: () => Promise<string | null>) => {
    setBusy(true)
    setFailure(null)
    try {
      const why = await work()
      if (why !== null) setFailure({ path: draft.path, text: why })
    } catch (e) {
      console.error(`[QuitHeldQuestion] draft command failed: ${escapeControls(draftFailureText(e))}`)
      setFailure({ path: draft.path, text: draftRefusalText(e) })
    } finally {
      setBusy(false)
    }
  }

  if (row.saving) {
    return (
      <Modal testId="quit-held-saving-overlay" role="alertdialog" labelledBy={titleId} onEscape={cancel}>
        <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
          {t('presetDrafts.stillSavingTitle', { name })}
        </h2>
        <p style={{ margin: '0 0 12px' }}>{t('presetDrafts.stillSavingBody')}</p>
        <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
          <button
            type="button"
            data-testid="quit-held-saving-cancel"
            onClick={cancel}
            style={{ background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderRadius: 4, padding: '1px 8px', fontSize: 12 }}
          >
            {t('confirm.cancel')}
          </button>
        </div>
      </Modal>
    )
  }

  const why = failure !== null && failure.path === draft.path ? failure.text : null
  return (
    <ConfirmDialog
      key={`${held.hold}:${draft.path}:${why ?? ''}`}
      testId="quit-held"
      title={t('presetDrafts.closeTitle', { name })}
      body={why === null ? undefined : <span role="alert">{t('presetEditor.saveFailed', { why })}</span>}
      confirmLabel={t('presetDrafts.closeSave')}
      alternativeLabel={t('presetDrafts.closeDontSave')}
      defaultAnswer="confirm"
      onAnswer={answer => {
        if (answer === 'cancel') cancel()
        else if (answer === 'confirm') {
          void act(async () => {
            const saved = await presetDrafts.save(draft.daemon_id, draft.path)
            return saveOutcomeText(saved.outcome)
          })
        } else {
          void act(async () => {
            await presetDrafts.revert(draft.daemon_id, draft.path)
            return null
          })
        }
      }}
    />
  )
}
