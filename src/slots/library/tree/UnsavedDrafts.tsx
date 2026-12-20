// "N unsaved ▾" in the library tree head (ADR-0338 decision 10 · ui-rules R7 · SD9): the presets of the connected daemon whose shared
//   draft is unsaved (`draft_list`, kept by `drafts:changed`), with the ⚠ "Drafts could not be written to disk" while a draft's last
//   write failed (failure-reporting rule c). Its popover lists them by path — a press shows that preset in a library slot — with
//   [Save All] (no confirm: the shell saves each in path order, a failed one keeps its draft and its row says why, rule a) and
//   [Discard All] (asks, without "Do not ask me again", then the shell reverts every draft dirty at that moment).
// A row opens in the library slot the shell's find-and-focus picks, preferring one whose editor is not locked (`slot.focusLast`
//   `prefer_unlocked` — ADR-0524); with every one locked the chosen slot is unlocked, so its editor follows the selection. With none
//   open, `libraryView.reveal` without a number opens one. Then the row is revealed and selected there as a preset (`libraryView.select`)
//   so its editor shows.
// Screen only: the LLM cannot reach a person's draft (G52).
// ADR-0525 · ADR-0338 decision 10

import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { ChevronDown, TriangleAlert } from 'lucide-react'

import { runLibraryScreenCommand } from '../../../api/libraryScreenCommand'
import { draftFailureText, presetDrafts } from '../../../api/presetDrafts'
import { useUnsavedDrafts, watchDrafts } from '../../../components/preset/draftSummary'
import { draftRefusalText, saveOutcomeText } from '../../../components/preset/presetWords'
import { useConfirm } from '../../../components/ui/ConfirmDialog'
import FloatingLayer from '../../../components/ui/FloatingLayer'
import type { Rect } from '../../../components/ui/floatingPlacement'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { pathKey } from '../../../lib/libraryPath'

const POPOVER_STYLE: CSSProperties = {
  minWidth: 240,
  maxWidth: 420,
  padding: 6,
  background: 'var(--bg-secondary)',
  border: '1px solid var(--border)',
  borderRadius: 4,
  boxShadow: '0 2px 8px rgba(0,0,0,0.3)',
  boxSizing: 'border-box',
  zIndex: 1000,
}

const BUTTON = 'rounded px-1 disabled:opacity-40 enabled:hover:bg-[var(--row-hover-bg)]'

/** Shows `path` as a preset in the library slot the shell's find-and-focus picks, an unlocked one first (ADR-0524). */
async function showPreset(path: string): Promise<void> {
  const shown = await runLibraryScreenCommand('slot.focusLast', { kind: 'Library', prefer_unlocked: true })
  const open = shown.found ? (shown.layout?.find(row => row.slot_id === shown.slot_id)?.library ?? null) : null
  let number: number
  if (open === null) {
    number = (await runLibraryScreenCommand('libraryView.reveal', { path })).number
  } else {
    number = open
    // Every slot locked: the chosen one follows the selection again (an unlocked one is left as it is).
    await runLibraryScreenCommand('libraryView.setLock', { number, locked: false })
    await runLibraryScreenCommand('libraryView.reveal', { number, path })
  }
  await runLibraryScreenCommand('libraryView.select', { number, paths: [path], kinds: ['preset'] })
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

  useEffect(() => {
    if (open === null) return
    // Capture phase, as `ContextMenu`: a press on the window-drag area never reaches the bubble phase.
    const onPress = (e: MouseEvent) => {
      const target = e.target as Node
      if (!popRef.current?.contains(target) && !buttonRef.current?.contains(target)) setOpen(null)
    }
    document.addEventListener('mousedown', onPress, true)
    return () => document.removeEventListener('mousedown', onPress, true)
  }, [open])

  if (daemonId === null || (rows.length === 0 && !unwritten)) return dialog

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
      <button
        ref={buttonRef}
        type="button"
        data-testid="drafts-unsaved"
        className="flex shrink-0 items-center gap-0.5 rounded px-0.5 hover:bg-[var(--row-hover-bg)]"
        aria-haspopup="dialog"
        aria-expanded={open !== null}
        title={unwritten ? t('presetDrafts.unwritten') : t('presetDrafts.unsavedList')}
        style={{ color: unwritten ? 'var(--cue-warning)' : 'var(--cue-unsaved)' }}
        onClick={toggle}
      >
        {unwritten ? <TriangleAlert size={12} aria-label={t('presetDrafts.unwritten')} /> : null}
        {rows.length > 0 ? <span>{t('presetDrafts.unsavedCount', { n: String(rows.length) })}</span> : null}
        <ChevronDown size={12} aria-hidden="true" />
      </button>
      {open !== null ? (
        <FloatingLayer
          ref={popRef}
          anchor={{ kind: 'side', rect: open, side: 'bottom' }}
          role="dialog"
          aria-label={t('presetDrafts.unsavedList')}
          data-engram-overlay="1"
          style={POPOVER_STYLE}
          onContextMenu={e => e.stopPropagation()}
          onKeyDown={e => {
            if (e.key !== 'Escape') return
            e.stopPropagation()
            setOpen(null)
            buttonRef.current?.focus()
          }}
        >
          {unwritten ? (
            <p role="alert" className="m-0 flex items-center gap-1 pb-1" style={{ color: 'var(--cue-warning)' }}>
              <TriangleAlert size={12} aria-hidden="true" className="shrink-0" />
              {t('presetDrafts.unwritten')}
            </p>
          ) : null}
          <ul role="list" aria-label={t('presetDrafts.unsavedList')} className="m-0 flex max-h-64 list-none flex-col overflow-y-auto p-0">
            {rows.map(row => {
              const why = failed.get(pathKey(row.path))
              return (
                <li key={row.path} className="flex flex-col">
                  <button type="button" data-autofocus className={`${BUTTON} truncate text-left`} title={row.path} onClick={() => openRow(row.path)}>
                    {row.path}
                    {row.saving ? <span className="text-muted"> · {t('presetDrafts.rowSaving')}</span> : null}
                  </button>
                  {why !== undefined ? (
                    <span role="alert" className="px-1 wrap-anywhere" style={{ color: 'var(--cue-warning)' }}>
                      {why}
                    </span>
                  ) : null}
                </li>
              )
            })}
          </ul>
          {line !== null ? (
            <p role="alert" className="m-0 py-1 wrap-anywhere" style={{ color: 'var(--cue-warning)' }}>
              {line}
            </p>
          ) : null}
          <div className="flex justify-end gap-1 pt-1">
            <button type="button" className={BUTTON} style={{ border: '1px solid var(--border)' }} disabled={busy || rows.length === 0} onClick={() => void discardAll()}>
              {t('presetDrafts.discardAll')}
            </button>
            <button type="button" className={BUTTON} style={{ border: '1px solid var(--accent)', color: 'var(--accent)' }} disabled={busy || rows.length === 0} onClick={saveAll}>
              {t('presetDrafts.saveAll')}
            </button>
          </div>
        </FloatingLayer>
      ) : null}
      {dialog}
    </>
  )
}
