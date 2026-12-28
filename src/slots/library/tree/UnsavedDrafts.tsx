// "N unsaved ▾" in the library tree head (ADR-0338 decision 10 · ui-rules R7 · SD9): the presets of the connected daemon whose shared
//   draft is unsaved (`draft_list`, kept by `drafts:changed`), with the ⚠ "Drafts could not be written to disk" while a draft's last
//   write failed (failure-reporting rule c). Its popover lists them by path — a press shows that preset in a library slot — with
//   [Save All] (no confirm: the shell saves each in path order, a failed one keeps its draft and its row says why, rule a) and
//   [Discard All] (asks, without "Do not ask me again", then the shell reverts every draft dirty at that moment). It closes on Esc, on a
//   press outside and when the focus goes elsewhere (`useNonModalPopup`), but stays under its question.
// A row opens with one shell step, `libraryView.reveal {path, preset: true}` (ADR-0524): the shell picks a library slot whose editor
//   is not locked first (none open = it opens one), reveals the row there selected as a preset so its editor shows it, and unlocks the
//   picked editor only when every other open one is locked — under one lock, so a refused reveal keeps the lock.
// Screen only: the LLM cannot reach a person's draft (G52).
// ADR-0525 · ADR-0338 decision 10

import { useEffect, useRef, useState } from 'react'
import { ChevronDown, TriangleAlert } from 'lucide-react'

import { runLibraryScreenCommand } from '../../../api/libraryScreenCommand'
import { draftFailureText, presetDrafts } from '../../../api/presetDrafts'
import { isKeymapInstalled } from '../../../commands/keybindings'
import { useUnsavedDrafts, watchDrafts } from '../../../components/preset/draftSummary'
import { draftRefusalText, saveOutcomeText } from '../../../components/preset/presetWords'
import { Button } from '../../../components/ui/Button'
import { useConfirm } from '../../../components/ui/ConfirmDialog'
import type { Rect } from '../../../components/ui/floatingPlacement'
import { useNonModalPopup } from '../../../components/ui/nonModalPopup'
import { PopupSurface } from '../../../components/ui/PopupSurface'
import { SoftDisabledButton } from '../../../components/ui/SoftDisabledButton'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { pathKey } from '../../../lib/libraryPath'

/** Shows `path` as a preset in the library slot the shell picks, an unlocked one first (ADR-0524). */
async function showPreset(path: string): Promise<void> {
  await runLibraryScreenCommand('libraryView.reveal', { path, preset: true })
}

export default function UnsavedDrafts({ daemonId }: { daemonId: string | null }) {
  useEffect(() => {
    if (daemonId !== null) watchDrafts(daemonId)
  }, [daemonId])
  const { rows, unwritten } = useUnsavedDrafts(daemonId)
  const { ask, dialog } = useConfirm()
  const [open, setOpen] = useState<Rect | null>(null)
  /** Why a row did not save in the last Save All, by path identity. */
  const [failed, setFailed] = useState<ReadonlyMap<string, string>>(new Map())
  const [line, setLine] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const popRef = useRef<HTMLDivElement>(null)

  const nothingListed = daemonId === null || (rows.length === 0 && !unwritten)
  // ADR-0530 decision 1: a list that went with its last draft does not come back by itself — it would not open from its button.
  if (nothingListed && open !== null) setOpen(null)

  // The [Discard All] question is part of this list: a press on it or its backdrop is no press outside, nor is the focus in it.
  const asking = dialog !== null
  useEffect(() => {
    if (open === null || asking) return
    // Capture phase, as `ContextMenu`: a press on the window-drag area never reaches the bubble phase.
    const onPress = (e: MouseEvent) => {
      const target = e.target as Node
      if (!popRef.current?.contains(target) && !buttonRef.current?.contains(target)) setOpen(null)
    }
    document.addEventListener('mousedown', onPress, true)
    return () => document.removeEventListener('mousedown', onPress, true)
  }, [open, asking])

  const closeList = () => {
    setOpen(null)
    buttonRef.current?.focus()
  }
  useNonModalPopup({ popup: popRef, owner: buttonRef, open: open !== null && !asking, onEscape: closeList, onFocusLeft: () => setOpen(null) })

  if (nothingListed) return dialog

  const toggle = () => {
    if (open !== null) {
      setOpen(null)
      return
    }
    const r = buttonRef.current!.getBoundingClientRect()
    setLine(null)
    setOpen({ left: r.left, top: r.top, right: r.right, bottom: r.bottom })
  }

  const saveAll = () => {
    setBusy(true)
    setLine(null)
    presetDrafts
      .saveAll(daemonId)
      .then(
        answers => {
          const next = new Map<string, string>()
          for (const answer of answers) {
            const why = saveOutcomeText(answer.outcome)
            if (why !== null) next.set(pathKey(answer.path), why)
          }
          setFailed(next)
        },
        (e: unknown) => {
          console.error(`[UnsavedDrafts] draft_save_all failed: ${escapeControls(draftFailureText(e))}`)
          setLine(t('presetDrafts.saveAllFailed', { why: draftRefusalText(e) }))
        },
      )
      .finally(() => setBusy(false))
  }

  const discardAll = async () => {
    const n = rows.length
    const answer = await ask({
      testId: 'drafts-discard-all',
      title: n === 1 ? t('presetDrafts.discardAllOne') : t('presetDrafts.discardAllTitle', { n: String(n) }),
      body: t('presetDrafts.discardAllBody'),
      confirmLabel: t('presetDrafts.discardAll'),
      danger: true,
    })
    if (answer !== 'confirm') return
    setBusy(true)
    setLine(null)
    try {
      await presetDrafts.discardAll(daemonId)
      setFailed(new Map())
    } catch (e) {
      console.error(`[UnsavedDrafts] draft_discard_all failed: ${escapeControls(draftFailureText(e))}`)
      setLine(t('presetDrafts.discardAllFailed', { why: draftRefusalText(e) }))
    } finally {
      setBusy(false)
    }
  }

  const openRow = (path: string) => {
    setLine(null)
    showPreset(path).then(
      () => setOpen(null),
      (e: unknown) => {
        console.error(`[UnsavedDrafts] showing ${escapeControls(path)} failed: ${escapeControls(draftFailureText(e))}`)
        setLine(t('presetDrafts.openFailed', { path, why: escapeControls(draftFailureText(e)) }))
      },
    )
  }

  return (
    <>
      {/* A line of its own under the head's name and buttons: beside them it left no room for the name. */}
      <div className="flex basis-full px-1">
        <Button
          small
          ref={buttonRef}
          testId="drafts-unsaved"
          aria-haspopup="dialog"
          aria-expanded={open !== null}
          title={unwritten ? t('presetDrafts.unwritten') : t('presetDrafts.unsavedList')}
          onClick={toggle}
        >
          {unwritten ? <TriangleAlert aria-label={t('presetDrafts.unwritten')} style={{ color: 'var(--cue-warning)' }} /> : null}
          {rows.length > 0 ? <span>{t('presetDrafts.unsavedCount', { n: String(rows.length) })}</span> : null}
          <ChevronDown aria-hidden="true" />
        </Button>
      </div>
      {open !== null ? (
        <PopupSurface
          ref={popRef}
          anchor={{ kind: 'side', rect: open, side: 'bottom' }}
          role="dialog"
          aria-label={t('presetDrafts.unsavedList')}
          data-engram-overlay="1"
          className="p-1.5"
          style={{ minWidth: 240, maxWidth: 420, zIndex: 1000, fontSize: '13px' }}
          onTabHidden={() => setOpen(null)}
          onBack={closeList}
          onContextMenu={e => e.stopPropagation()}
          onKeyDown={e => {
            if (e.key !== 'Escape') return
            e.stopPropagation()
            // ADR-0539 decision 4: where the keymap runs, Esc is its `popup` row.
            if (!isKeymapInstalled()) closeList()
          }}
        >
          {unwritten ? (
            <p role="alert" className="m-0 flex items-center gap-1.5 px-2 py-1" style={{ color: 'var(--cue-warning)' }}>
              <TriangleAlert size={14} aria-hidden="true" className="shrink-0" />
              {t('presetDrafts.unwritten')}
            </p>
          ) : null}
          <ul role="list" aria-label={t('presetDrafts.unsavedList')} className="m-0 flex max-h-64 list-none flex-col overflow-y-auto p-0">
            {rows.map(row => {
              const why = failed.get(pathKey(row.path))
              return (
                <li key={row.path} className="flex flex-col">
                  <SoftDisabledButton
                    data-autofocus
                    className="truncate rounded-[var(--radius-control)] px-2 py-1.5 text-left leading-5 hover:bg-[var(--row-hover-bg)] focus-visible:-outline-offset-2"
                    title={row.path}
                    onClick={() => openRow(row.path)}
                  >
                    {row.path}
                    {row.saving ? <span className="text-muted"> · {t('presetDrafts.rowSaving')}</span> : null}
                  </SoftDisabledButton>
                  {why !== undefined ? (
                    <span role="alert" className="px-2 pb-1 wrap-anywhere" style={{ color: 'var(--cue-warning)' }}>
                      {why}
                    </span>
                  ) : null}
                </li>
              )
            })}
          </ul>
          {line !== null ? (
            <p role="alert" className="m-0 px-2 py-1 wrap-anywhere" style={{ color: 'var(--cue-warning)' }}>
              {line}
            </p>
          ) : null}
          <div className="mt-1.5 flex flex-wrap justify-end gap-2 border-t border-border px-1 pt-2 pb-1">
            <Button small danger disabled={busy || rows.length === 0} onClick={() => void discardAll()}>
              {t('presetDrafts.discardAll')}
            </Button>
            <Button small kind="main" disabled={busy || rows.length === 0} onClick={saveAll}>
              {t('presetDrafts.saveAll')}
            </Button>
          </div>
        </PopupSurface>
      ) : null}
      {dialog}
    </>
  )
}
