// The agent target's Working folder area (PRD R31 · TRD §1-10 `WorkspaceField`): the folder shown in a field, changed by typing it
//   (Enter or [Apply]) or with "Browse…" (the shell's folder picker — `os_pick_folder`, screen-only, ADR-0496); a change is one
//   `agent.setWorkspace` (the LLM's command), then the agent's reads go again. Locked (`agent.presets` `workspace_lock`) = read-only
//   with the reason in one line; while a change is out, Apply and Browse… do nothing and a line says so (a pick that lands then
//   waits in the field). A refusal shows at the field from its code + args (`workspace-locked {reason}` — `changing` is known only
//   from such a refusal — and `workspace-not-found {cwd, why}`, a timeout included); it stays until the next try.
// ADR-0386

import { useEffect, useRef, useState } from 'react'

import { BusCommandError } from '../../api/agentClient'
import { agentClient } from '../../api/clientFactory'
import { pickFolder } from '../../api/localOs'
import { t } from '../../i18n'
import { escapeControls } from '../../lib/launchText'
import { displayOsPath } from '../../lib/osPath'
import { isNoAnswer, reasonCode } from '../../lib/refusalCode'
import { refreshAgentPresets } from '../../slots/library/libraryQueries'
import { failureText } from './presetWords'

/** `workspace-not-found`'s `why` when the folder did not answer in time (agent `launch.rs` `STAT_TIMED_OUT`). */
const STAT_TIMED_OUT = 'timeout'

/** The short reason of a lock word (`workspace_lock`, or a `workspace-locked` refusal's `reason`). */
export function lockText(reason: string): string {
  switch (reason) {
    case 'running':
      return t('agentPresets.lockRunning')
    case 'conversed':
      return t('agentPresets.lockConversed')
    case 'preparing':
      return t('agentPresets.lockPreparing')
    case 'changing':
      return t('agentPresets.lockChanging')
    default:
      return t('agentPresets.lockOther', { reason: escapeControls(reason) })
  }
}

/** `workspace-not-found`'s `why` words (agent `roster_edit.rs` · `launch.rs` `stat_folder`); any other is the OS's own text, as sent. */
const WHY_WORDS = {
  'not absolute': 'agentPresets.whyNotAbsolute',
  missing: 'agentPresets.whyMissing',
  'not a folder': 'agentPresets.whyNotAFolder',
  'share not reachable': 'agentPresets.whyShareNotReachable',
} as const

function whyText(why: unknown): string {
  return typeof why === 'string' && Object.prototype.hasOwnProperty.call(WHY_WORDS, why)
    ? t(WHY_WORDS[why as keyof typeof WHY_WORDS])
    : escapeControls(String(why ?? ''))
}

/** Why `agent.setWorkspace` did not change the folder, worded from the refusal's code + args — or, with no answer, that it may have. */
export function refusalText(e: unknown): string {
  const code = reasonCode(e)
  const args = (e instanceof BusCommandError ? e.args?.args : null) as Record<string, unknown> | null | undefined
  if (code === 'workspace-locked' && typeof args?.reason === 'string') return lockText(args.reason)
  if (code === 'workspace-not-found') {
    const path = escapeControls(String(args?.cwd ?? ''))
    const why = args?.why
    return why === STAT_TIMED_OUT
      ? t('agentPresets.folderTimedOut', { path })
      : t('agentPresets.folderNotFound', { path, why: whyText(why) })
  }
  if (isNoAnswer(e)) return t('pcLink.noAnswerSwitch')
  return t('agentPresets.setFailed', { why: failureText(e) })
}

const BUTTON =
  'shrink-0 rounded px-1 enabled:hover:bg-[var(--row-hover-bg)] disabled:opacity-40 aria-disabled:opacity-40 aria-disabled:hover:bg-transparent'

export interface WorkspaceFieldProps {
  agentId: string
  /** The folder as the agent stores it. */
  cwd: string
  /** `workspace_lock` — `null` = it can be changed. */
  lock: string | null
  /** A problem line about the working folder was pressed: the field takes the focus, then calls `onFocused`. */
  focusRequested: boolean
  onFocused: () => void
}

export default function WorkspaceField({ agentId, cwd, lock, focusRequested, onFocused }: WorkspaceFieldProps) {
  const inputRef = useRef<HTMLInputElement>(null)
  const applyRef = useRef<HTMLButtonElement>(null)
  // `null` = not editing: the field shows the stored folder. `typedRef` is read when a reply lands, like `busyRef`.
  const [typed, setTyped] = useState<string | null>(null)
  const typedRef = useRef<string | null>(null)
  const setTypedNow = (now: string | null) => {
    typedRef.current = now
    setTyped(now)
  }
  const [busy, setBusy] = useState(false)
  const [refusal, setRefusal] = useState<string | null>(null)
  const locked = lock !== null

  useEffect(() => {
    if (!focusRequested) return
    inputRef.current?.focus()
    onFocused()
  }, [focusRequested, onFocused])

  // Read when a reply or a pick lands — the render's `busy` would be the one of the moment the request went out.
  const busyRef = useRef(false)
  const setBusyNow = (now: boolean) => {
    busyRef.current = now
    setBusy(now)
  }
  const apply = (next: string) => {
    if (busyRef.current || locked) return
    setBusyNow(true)
    setRefusal(null)
    agentClient
      .busCommand('agent.setWorkspace', { target: agentId, cwd: next })
      .then(
        () => {
          // A folder typed or picked meanwhile stays in the field; only the one sent is done.
          if (typedRef.current === null || typedRef.current.trim() === next) {
            // [Apply] goes with the edit: the focus it holds moves to the field, not to <body>.
            if (applyRef.current !== null && applyRef.current === document.activeElement) inputRef.current?.focus()
            setTypedNow(null)
          }
          void refreshAgentPresets(agentId)
        },
        (e: unknown) => setRefusal(refusalText(e)),
      )
      .finally(() => setBusyNow(false))
  }
  const browse = () => {
    if (busyRef.current || locked) return
    setRefusal(null)
    pickFolder(t('agentPresets.pickTitle')).then(
      picked => {
        if (picked === null) return
        // The pick replaces a folder typed but not sent. A change went out meanwhile: it waits in the field for [Apply] rather than
        //   being dropped; else it goes out, and the field clears once it is done unless edited since.
        setTypedNow(picked)
        if (!busyRef.current) apply(picked)
      },
      (e: unknown) => setRefusal(t('agentPresets.pickFailed', { why: escapeControls(e instanceof Error ? e.message : String(e)) })),
    )
  }
  // The field shows the stored folder with the OS's separators; what is typed goes out as typed.
  const shown = displayOsPath(cwd)
  const changed = typed !== null && typed.trim() !== '' && typed !== cwd && typed !== shown

  return (
    <div className="flex flex-col gap-0.5 px-1 py-0.5" data-workspace-field="">
      <div className="flex min-w-0 items-center gap-1">
        <input
          ref={inputRef}
          type="text"
          aria-label={t('agentPresets.folderPath')}
          className="min-w-0 flex-1 rounded px-1"
          style={{ background: 'var(--bg)', border: '1px solid var(--border)', color: 'var(--text)' }}
          value={typed ?? shown}
          // Read-only, not disabled, while the change is out — a disabled field would drop the focus to <body>.
          readOnly={locked || busy}
          spellCheck={false}
          onChange={e => setTypedNow(e.target.value)}
          onKeyDown={e => {
            if (e.key === 'Enter' && changed && !busy) {
              e.preventDefault()
              apply(typed.trim())
            } else if (e.key === 'Escape' && typed !== null) {
              // Esc in the field reverts it and goes no further (the editor's Esc would clear its selection).
              e.preventDefault()
              e.stopPropagation()
              setTypedNow(null)
            }
          }}
        />
        {changed && !locked ? (
          // aria-disabled, not disabled, while a change is out: a disabled button would drop its focus to <body>.
          <button
            ref={applyRef}
            type="button"
            aria-disabled={busy}
            className={BUTTON}
            style={{ border: '1px solid var(--border)' }}
            onClick={() => apply(typed.trim())}
          >
            {t('agentPresets.apply')}
          </button>
        ) : null}
        <button
          type="button"
          className={BUTTON}
          style={{ border: '1px solid var(--border)' }}
          disabled={locked}
          aria-disabled={busy}
          onClick={browse}
        >
          {t('agentPresets.browse')}
        </button>
      </div>
      {busy ? (
        <p role="status" className="text-muted" data-workspace-busy="">
          {t('agentPresets.lockChanging')}
        </p>
      ) : null}
      {locked ? (
        <p role="status" className="text-muted" data-workspace-lock={lock}>
          {lockText(lock)}
        </p>
      ) : null}
      {refusal !== null ? (
        <p role="alert" style={{ color: 'var(--cue-warning)' }}>
          {refusal}
        </p>
      ) : null}
    </div>
  )
}
