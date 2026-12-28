// The quit held for drafts (ADR-0338 decisions 2 · 10 · ADR-0525): tray Quit writes every dirty draft before the daemon stops; a draft
//   that could not be written, or whose save is still out, holds the quit and main asks about it — the close question for each held
//   draft still dirty: [Save] asks the shell to save, [Don't save] reverts it; one that does not go through (a save of an earlier
//   snapshot included) keeps the question up with why, and the quit stays held. [Cancel] ends this hold (`draft_quit_cancel` with its
//   id — tray Quit asks again next time); the question goes only once the shell answered it, and a cancel that did not reach the
//   shell keeps the question with why. A draft whose save is still out — not one asked for here — shows "still saving" with [Cancel] only — nothing acts on a
//   save in flight; its question comes if it settles still dirty. There is no "go on": once every held draft is clean or gone the
//   shell quits by itself (ADR-0451 — no page starts a quit).
// ★It comes up by itself★ (`appearedByItself`, ADR-0547): the hold arrives after the shell's last writes, whatever the person does by then — so
//   its first second is held and the focus is on the dialog box, where Enter answers nothing.
// The hold comes as `drafts:quit-held` and is also read on mount (a window the hold brought up missed the event). It is asked from its
//   own payload at once; whether a held draft is still dirty, and still saving, then follows the shell's `draft_list` kept by
//   `drafts:changed` (`draftSummary`), read again every HOLD_LIST_RETRY_MS until it reads, and what this question saw through.
// ADR-0525 · ADR-0338 decision 10

import { useEffect, useRef, useState } from 'react'

import { DRAFT_GONE, EVT_DRAFTS_QUIT_HELD, draftFailureText, draftRefusalCode, presetDrafts, type QuitHeld } from '../../api/presetDrafts'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { pathKey, presetName } from '../../lib/libraryPath'
import { Button } from '../ui/Button'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { Dialog } from '../ui/Dialog'
import { useDialogReturn } from '../ui/useDialogReturn'
import { deliverEntry } from './draftViews'
import { readDraftList, useAllUnsaved, useDraftsRead } from './draftSummary'
import { closeSaveText, draftRefusalText } from './presetWords'

/** How long a failed `draft_list` read of a held daemon waits before it is tried again. */
export const HOLD_LIST_RETRY_MS = 2000

type HeldDraft = QuitHeld['drafts'][number]

// The shell exports the shape as a type, so a mismatch means a broken build — dropped with a log rather than asked.
function isHeld(raw: unknown): raw is QuitHeld {
  const n = raw as Partial<QuitHeld> | null
  return typeof n?.hold === 'number' && Array.isArray(n.drafts)
}

const draftKey = (draft: HeldDraft) => `${draft.daemon_id}\n${pathKey(draft.path)}`

export default function QuitHeldQuestion() {
  const [held, setHeld] = useState<QuitHeld | null>(null)
  /** The line under the question: why the last answer, or the last [Cancel], did not go through; `draft` = its `draftKey`. */
  const [failure, setFailure] = useState<{ draft: string; text: string } | null>(null)
  const [busy, setBusy] = useState(false)
  const [cancelling, setCancelling] = useState(false)
  /** The held drafts this question saw through (saved, nothing to save, reverted or gone), by `draftKey`. */
  const [settled, setSettled] = useState<ReadonlySet<string>>(new Set())
  /** The draft (its `draftKey`) this question's own [Save] is about, until the list no longer says it is saving. */
  const ownSave = useRef<string | null>(null)
  const unsaved = useAllUnsaved()
  const read = useDraftsRead()

  useEffect(() => {
    let live = true
    let release: (() => void) | null = null
    const take = (hold: QuitHeld) => {
      if (!live) return
      setHeld(hold)
      setFailure(null)
      setSettled(new Set())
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

  // The held daemons' lists, read until each reads.
  useEffect(() => {
    if (held === null) return
    let live = true
    let timer: ReturnType<typeof setTimeout> | null = null
    const readAll = async (daemons: string[]) => {
      const results = await Promise.all(daemons.map(readDraftList))
      const failed = daemons.filter((_, i) => !results[i])
      if (live && failed.length > 0) timer = setTimeout(() => void readAll(failed), HOLD_LIST_RETRY_MS)
    }
    void readAll([...new Set(held.drafts.map(d => d.daemon_id))])
    return () => {
      live = false
      if (timer !== null) clearTimeout(timer)
    }
  }, [held])

  /** A held draft as known now: from the shell's list once it read, else from what this question saw through or the hold said. */
  const known = (draft: HeldDraft): { dirty: boolean; saving: boolean } => {
    const row = unsaved[draft.daemon_id]?.[pathKey(draft.path)]
    if (row !== undefined) return { dirty: true, saving: row.saving }
    if (read[draft.daemon_id] === true || settled.has(draftKey(draft))) return { dirty: false, saving: false }
    return { dirty: true, saving: draft.saving }
  }
  const draft = held?.drafts.find(d => known(d).dirty)
  useDialogReturn(draft !== undefined)
  if (held === null || draft === undefined) return null
  const name = presetName(draft.path)
  const { saving } = known(draft)
  if (!busy && !saving) ownSave.current = null

  const cancel = () => {
    if (cancelling) return
    const hold = held.hold
    setCancelling(true)
    setFailure(null)
    presetDrafts
      .quitCancel(hold)
      .then(
        cancelled => {
          // Either way the hold is over: cancelled now, or no longer the one in force.
          if (!cancelled) console.warn(`[QuitHeldQuestion] draft_quit_cancel: hold ${hold} not in force`)
          setHeld(now => (now?.hold === hold ? null : now))
        },
        (e: unknown) => {
          console.error(`[QuitHeldQuestion] draft_quit_cancel failed: ${escapeControls(draftFailureText(e))}`)
          setFailure({ draft: draftKey(draft), text: t('presetDrafts.cancelFailed', { why: draftRefusalText(e) }) })
        },
      )
      .finally(() => setCancelling(false))
  }

  /** Runs [Save] or [Don't save] for `draft`: `work` answers `null` once it went through, else the line saying why not. */
  const act = async (work: () => Promise<string | null>) => {
    if (busy) return
    setBusy(true)
    setFailure(null)
    try {
      const why = await work()
      if (why !== null) setFailure({ draft: draftKey(draft), text: why })
      else setSettled(now => new Set(now).add(draftKey(draft)))
    } finally {
      setBusy(false)
    }
  }

  const save = () =>
    act(async () => {
      ownSave.current = draftKey(draft)
      try {
        const saved = await presetDrafts.save(draft.daemon_id, draft.path)
        if (saved.entry !== null) deliverEntry(saved.entry)
        return closeSaveText(saved.outcome)
      } catch (e) {
        console.error(`[QuitHeldQuestion] draft_save failed: ${escapeControls(draftFailureText(e))}`)
        return t('presetEditor.saveFailed', { why: draftRefusalText(e) })
      }
    })

  const discard = () =>
    act(async () => {
      try {
        deliverEntry((await presetDrafts.revert(draft.daemon_id, draft.path)).entry)
        return null
      } catch (e) {
        console.error(`[QuitHeldQuestion] draft_revert failed: ${escapeControls(draftFailureText(e))}`)
        // A draft the shell no longer holds has nothing to discard.
        return draftRefusalCode(e) === DRAFT_GONE ? null : t('presetDrafts.revertFailed', { why: draftRefusalText(e) })
      }
    })

  const why = failure !== null && failure.draft === draftKey(draft) ? failure.text : null
  const line = why === null ? null : <span role="alert">{why}</span>

  // One question per draft of one hold: another draft is a new dialog, a new line under the same question is not.
  const question = `${held.hold}:${draftKey(draft)}`

  // Its own [Save] keeps the question up: the same question if it does not go through, and the other dialog has [Cancel] where [Save] was.
  const own = ownSave.current === draftKey(draft)

  if (saving && !own) {
    return (
      <Dialog
        key={question}
        testId="quit-held-saving-overlay"
        role="alertdialog"
        appearedByItself
        title={t('presetDrafts.stillSavingTitle', { name })}
        onEscape={cancel}
        onBack={cancel}
        actions={
          <Button testId="quit-held-saving-cancel" onClick={cancel}>
            {t('confirm.cancel')}
          </Button>
        }
      >
        <p>{t('presetDrafts.stillSavingBody')}</p>
        {line !== null ? <p>{line}</p> : null}
      </Dialog>
    )
  }

  return (
    <ConfirmDialog
      key={question}
      testId="quit-held"
      appearedByItself
      title={t('presetDrafts.closeTitle', { name })}
      body={line ?? (saving ? <span role="status">{t('presetDrafts.stillSavingBody')}</span> : undefined)}
      confirmLabel={t('presetDrafts.closeSave')}
      alternativeLabel={t('presetDrafts.closeDontSave')}
      // [Cancel] stays open while a save or revert is out, this question's own or another window's save; the others wait for it.
      actingOff={busy || saving}
      onAnswer={answer => (answer === 'cancel' ? cancel() : answer === 'confirm' ? void save() : void discard())}
    />
  )
}
