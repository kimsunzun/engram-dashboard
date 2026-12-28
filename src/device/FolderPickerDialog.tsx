// The phone's folder picker: the folders of the PC, one level at a time, where the PC app opens the system's dialog (`api/localOs.ts` `pickFolder`).
// A press on a row opens that folder; [Select] takes the folder that is open. A path can be typed; it is opened first, so only a folder the PC could list is picked.
// ★The last request counts★: the daemon gives an older listing up for a newer one, and an answer that comes late is dropped here. While one is out, and when it was refused, the
//   level shown before stays.
// ADR-0553

import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowUp, Folder } from 'lucide-react'

import { folderRefusal, listFolders, type HostFoldersOk } from '../api/hostFolders'
import { Button } from '../components/ui/Button'
import { SHOW_AFTER_MS } from '../components/ui/daemonWait'
import { Dialog } from '../components/ui/Dialog'
import { Checkbox, TextField } from '../components/ui/Field'
import { ScrollArea } from '../components/ui/scroll-area'
import { SoftDisabledButton } from '../components/ui/SoftDisabledButton'
import { Spinner } from '../components/ui/Spinner'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { escapeControls } from '../lib/launchText'
import { displayOsPath } from '../lib/osPath'
import type { FolderQuestion } from './folderPicker'

const ROW = 'flex w-full items-center gap-2 rounded-[var(--radius-control)] px-2.5 py-2.5 text-left text-foreground hover:bg-[var(--row-hover-bg)] focus-visible:-outline-offset-2'

function refusalLine(e: unknown): string {
  switch (folderRefusal(e)) {
    case 'not_found':
      return t('folders.notFound')
    case 'timed_out':
      return t('folders.timedOut')
    // Superseded: this page's older request is dropped before it gets here, so another picker on the same link asked.
    case 'still_waiting':
    case 'superseded':
      return t('folders.stillWaiting')
    case 'unreadable':
      return t('folders.unreadable')
    case 'bad_path':
      return t('folders.badPath')
    case 'other':
      return t('folders.failed', { why: escapeControls(e instanceof Error ? e.message : String(e)) })
  }
}

export function FolderPickerDialog({ question }: { question: FolderQuestion }) {
  useLanguage()
  const [level, setLevel] = useState<HostFoldersOk | null>(null)
  const [typed, setTyped] = useState<string | null>(null)
  const [refused, setRefused] = useState<{ error: unknown; path: string | null } | null>(null)
  const [waiting, setWaiting] = useState(false)
  const [slow, setSlow] = useState(false)
  const [withHidden, setWithHidden] = useState(false)
  const latest = useRef(0)
  /** Goes up with every change of the path field. */
  const edits = useRef(0)
  const list = useRef<HTMLDivElement>(null)

  const open = useCallback((path: string | null) => {
    const mine = ++latest.current
    const editsThen = edits.current
    setWaiting(true)
    setRefused(null)
    listFolders(path).then(
      next => {
        if (mine !== latest.current) return
        setWaiting(false)
        // A path typed while this one was out stays.
        if (edits.current === editsThen) setTyped(null)
        setLevel(next)
        list.current?.scrollIntoView?.({ block: 'start' })
      },
      (error: unknown) => {
        if (mine !== latest.current) return
        setWaiting(false)
        setRefused({ error, path })
      },
    )
  }, [])
  useEffect(() => {
    open(null)
    return () => {
      latest.current++
    }
  }, [open])
  useEffect(() => {
    if (!waiting) return
    const timer = setTimeout(() => setSlow(true), SHOW_AFTER_MS)
    return () => {
      clearTimeout(timer)
      setSlow(false)
    }
  }, [waiting])

  const here = level?.path ?? ''
  const shown = displayOsPath(here)
  const changed = typed !== null && typed.trim() !== '' && typed.trim() !== here && typed.trim() !== shown
  const hidden = level?.entries.filter(folder => folder.hidden).length ?? 0
  const rows = level?.entries.filter(folder => withHidden || !folder.hidden) ?? []
  const cancel = () => question.answer(null)

  return (
    <Dialog
      testId="folder-picker"
      title={question.title}
      maxWidth={480}
      onEscape={cancel}
      onBack={cancel}
      // Not the field: the phone's keyboard would cover the list.
      initialFocus={list}
      actions={
        <>
          <Button testId="folder-picker-cancel" onClick={cancel}>
            {t('peers.cancel')}
          </Button>
          <Button kind="main" testId="folder-picker-select" disabled={here === '' || changed || waiting} onClick={() => question.answer(here)}>
            {t('folders.select')}
          </Button>
        </>
      }
    >
      <div className="flex items-end gap-1.5">
        <TextField
          testId="folder-picker-path"
          label={t('folders.path')}
          value={typed ?? shown}
          spellCheck={false}
          autoCapitalize="none"
          autoCorrect="off"
          onChange={e => {
            edits.current++
            setTyped(e.target.value)
          }}
          onKeyDown={e => {
            if (e.key !== 'Enter' || !changed) return
            e.preventDefault()
            open(typed.trim())
          }}
        />
        {changed && (
          <Button testId="folder-picker-open" onClick={() => open(typed.trim())}>
            {t('folders.open')}
          </Button>
        )}
      </div>
      {refused !== null && (
        <div role="alert" data-testid="folder-picker-refused" className="flex items-center justify-between gap-2">
          <span className="ui-field-error min-w-0 wrap-anywhere">{refusalLine(refused.error)}</span>
          <Button small testId="folder-picker-again" onClick={() => open(refused.path)}>
            {t('folders.tryAgain')}
          </Button>
        </div>
      )}
      <ScrollArea style={{ height: 'min(320px, 40vh)' }}>
        <div ref={list} tabIndex={-1} aria-busy={waiting || undefined} data-testid="folder-picker-list" className="outline-none">
          {here !== '' && (
            <SoftDisabledButton data-folder-up="" className={ROW} onClick={() => open(level?.parent ?? null)}>
              <ArrowUp size={16} aria-hidden className="shrink-0" />
              <span className="truncate">{t('folders.up')}</span>
            </SoftDisabledButton>
          )}
          {rows.map(folder => (
            <SoftDisabledButton key={folder.path} data-folder={folder.path} className={ROW} onClick={() => open(folder.path)}>
              <Folder size={16} aria-hidden className="shrink-0" />
              <span className="truncate">{folder.name}</span>
            </SoftDisabledButton>
          ))}
          {level !== null && rows.length === 0 && <p className="m-0 p-3 text-muted">{t('folders.none')}</p>}
        </div>
      </ScrollArea>
      {slow && (
        <p role="status" className="flex items-center gap-1.5">
          <Spinner />
          {t('folders.waiting')}
        </p>
      )}
      {hidden > 0 && (
        <Checkbox testId="folder-picker-hidden" checked={withHidden} onChange={setWithHidden}>
          {t('folders.showHidden')}
        </Checkbox>
      )}
      {level?.truncated && <p>{t('folders.truncated', { count: String(level.entries.length) })}</p>}
      {level !== null && level.unspellable > 0 && <p>{t('folders.unspellable', { count: String(level.unspellable) })}</p>}
    </Dialog>
  )
}
