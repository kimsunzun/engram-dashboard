// "N unsaved ▾" in the library tree head (ADR-0338 decision 10 · ui-rules R7 · SD9): the presets of the connected daemon whose shared
//   draft is unsaved (`draft_list`, kept by `drafts:changed`), with the ⚠ "Drafts could not be written to disk" while a draft's last
//   write failed (failure-reporting rule c). Its popover lists them by path — a press shows that preset in a library slot — with
//   [Save All] (no confirm: the shell saves each in path order, a failed one keeps its draft and its row says why, rule a) and
//   [Discard All] (asks, without "Do not ask me again", then the shell reverts every draft dirty at that moment).
// A row opens with one shell step, `libraryView.reveal {path, preset: true}` (ADR-0524): the shell picks a library slot whose editor
//   is not locked first (none open = it opens one), reveals the row there selected as a preset so its editor shows it, and unlocks the
//   picked editor only when every other open one is locked — under one lock, so a refused reveal keeps the lock.
// Screen only: the LLM cannot reach a person's draft (G52).
// ADR-0525 · ADR-0338 decision 10

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { ChevronDown, TriangleAlert } from 'lucide-react'

import { runLibraryScreenCommand } from '../../../api/libraryScreenCommand'
import { draftFailureText, presetDrafts } from '../../../api/presetDrafts'
import { useUnsavedDrafts, watchDrafts } from '../../../components/preset/draftSummary'
import { draftRefusalText, saveOutcomeText } from '../../../components/preset/presetWords'
import { Button } from '../../../components/ui/Button'
import { useConfirm } from '../../../components/ui/ConfirmDialog'
import type { Rect } from '../../../components/ui/floatingPlacement'
import { PopupSurface } from '../../../components/ui/PopupSurface'
import { focusOnBody, returnFocus } from '../../../components/ui/returnFocus'
import { SoftDisabledButton } from '../../../components/ui/SoftDisabledButton'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { pathKey } from '../../../lib/libraryPath'

/** Shows `path` as a preset in the library slot the shell picks, an unlocked one first (ADR-0524). */
async function showPreset(path: string): Promise<void> {
  await runLibraryScreenCommand('libraryView.reveal', { path, preset: true })
}

/** `focusFallback` = what gets the focus when the list goes with its last draft, its button too. */
export default function UnsavedDrafts({ daemonId, focusFallback }: { daemonId: string | null; focusFallback?: () => HTMLElement | null }) {
  useEffect(() => {
    if (daemonId !== null) watchDrafts(daemonId)
  }, [daemonId])
  const { rows, unwritten } = useUnsavedDrafts(daemonId)
  const [open, setOpen] = useState<Rect | null>(null)
  /** Why a row did not save in the last Save All, by path identity. */
  const [failed, setFailed] = useState<ReadonlyMap<string, string>>(new Map())
  const [line, setLine] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const { ask, dialog } = useConfirm({ fallback: () => buttonRef.current ?? focusFallback?.() ?? null })
  const nothing = daemonId === null || (rows.length === 0 && !unwritten)
  // The button and the list go one render after their last draft, before a paint: the focus is handed on while they are still there. Taken away with it in
  //   them, the popup gives it to the slot's root (`usePopup`), in a commit, where React hears no focus and the tree would not draw it.
  const [gone, setGone] = useState(nothing)
  useLayoutEffect(() => {
    if (nothing && !gone) {
      const focused = document.activeElement
      if (listRef.current?.contains(focused) || buttonRef.current === focused || (open !== null && focusOnBody())) returnFocus(null, null, focusFallback)
      // The next draft shows the button again, not the list.
      setOpen(null)
    }
    setGone(nothing)
  }, [nothing]) // eslint-disable-line react-hooks/exhaustive-deps

  if (daemonId === null || (nothing && gone)) return dialog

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
      // Not a list closed and opened again meanwhile.
      () => setOpen(now => (now === open ? null : now)),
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
          ref={listRef}
          closing={{
            onClose: () => setOpen(null),
            opener: () => buttonRef.current,
            owner: () => buttonRef.current,
          }}
          anchor={{ kind: 'side', rect: open, side: 'bottom' }}
          role="dialog"
          aria-label={t('presetDrafts.unsavedList')}
          className="p-1.5"
          style={{ minWidth: 240, maxWidth: 420, fontSize: '13px' }}
          onContextMenu={e => e.stopPropagation()}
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
