// The agent target's Working folder area (PRD R31 · TRD §1-10 `WorkspaceField`): the folder shown in a field, changed by typing it
//   (Enter or [Apply]) or with "Browse…" (the shell's folder picker — `os_pick_folder`, screen-only, ADR-0496); a change is one
//   `agent.setWorkspace` (the LLM's command), then the agent's reads go again. Locked (`agent.presets` `workspace_lock`) = read-only
//   with the reason in one line; while a change is out, Apply and Browse… do nothing and a line says so (a pick that lands then
//   waits in the field). A refusal is worded from its code + args (`workspace-locked {reason}` — `changing` is known only from such a
//   refusal — and `workspace-not-found {cwd, why}`, a timeout included). One that refuses the folder still in the field is the field's error
//   and goes when that text is edited or given up (Esc); any other failure, a timeout too, is a line of its own under the field, until
//   the next try.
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
import { Button } from '../ui/Button'
import { useCloseHold } from '../window/lightWindow'
import { TextField } from '../ui/Field'
import { FIELD_ROW_BUTTONS, FIELD_ROW_FAILURE } from './EditorSection'
import { mayTakeRequestedFocus } from './lateFocus'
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

/** The daemon looked at the folder and will not take it — a folder that did not answer in time may be fine. */
function refusesFolder(e: unknown): boolean {
  const args = (e instanceof BusCommandError ? e.args?.args : null) as Record<string, unknown> | null | undefined
  return reasonCode(e) === 'workspace-not-found' && args?.why !== STAT_TIMED_OUT
}

export interface WorkspaceFieldProps {
  agentId: string
  /** The folder as the agent stores it. */
  cwd: string
  /** `workspace_lock` — `null` = it can be changed. */
  lock: string | null
  /** A problem line about the working folder was pressed: the field takes the focus, unless the person went on meanwhile, then calls `onFocused`. */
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
    setFailure(was => (was?.ofText ? null : was))
  }
  const [busy, setBusy] = useState(false)
  /** Why the last try did not go through; `ofText` = it is about the text in the field. */
  const [failure, setFailure] = useState<{ text: string; ofText: boolean } | null>(null)
  const locked = lock !== null

  useEffect(() => {
    if (!focusRequested) return
    // A folded area opens first, by the shell's answer.
    const field = inputRef.current
    if (field !== null && mayTakeRequestedFocus(field)) field.focus()
    onFocused()
  }, [focusRequested, onFocused])

  // Read when a reply or a pick lands — the render's `busy` would be the one of the moment the request went out.
  const busyRef = useRef(false)
  const setBusyNow = (now: boolean) => {
    busyRef.current = now
    setBusy(now)
  }
  const hold = useCloseHold()
  const apply = (next: string) => {
    if (busyRef.current || locked) return
    setBusyNow(true)
    setFailure(null)
    const applied = agentClient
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
          return true
        },
        (e: unknown) => {
          setFailure({ text: refusalText(e), ofText: refusesFolder(e) && typedRef.current?.trim() === next })
          return false
        },
      )
      .finally(() => setBusyNow(false))
    // ADR-0591: a light window waits for the change, and stays open to say why it failed.
    hold(applied)
  }
  const browse = () => {
    if (busyRef.current || locked) return
    setFailure(null)
    pickFolder(t('agentPresets.pickTitle')).then(
      picked => {
        if (picked === null) return
        // The pick replaces a folder typed but not sent. A change went out meanwhile: it waits in the field for [Apply] rather than
        //   being dropped; else it goes out, and the field clears once it is done unless edited since.
        setTypedNow(picked)
        if (!busyRef.current) apply(picked)
      },
      (e: unknown) =>
        setFailure({ text: t('agentPresets.pickFailed', { why: escapeControls(e instanceof Error ? e.message : String(e)) }), ofText: false }),
    )
  }
  // The field shows the stored folder with the OS's separators; what is typed goes out as typed.
  const shown = displayOsPath(cwd)
  const changed = typed !== null && typed.trim() !== '' && typed !== cwd && typed !== shown

  return (
    <div data-workspace-field="">
      <div className="flex min-w-0 items-start gap-1.5 px-1 pb-1">
        <TextField
          ref={inputRef}
          aria-label={t('agentPresets.folderPath')}
          value={typed ?? shown}
          disabled={locked}
          readOnly={busy}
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
          error={failure?.ofText ? failure.text : undefined}
          help={
            busy || locked ? (
              <>
                {busy ? (
                  <p role="status" data-workspace-busy="">
                    {t('agentPresets.lockChanging')}
                  </p>
                ) : null}
                {locked ? (
                  <p role="status" data-workspace-lock={lock}>
                    {lockText(lock)}
                  </p>
                ) : null}
              </>
            ) : undefined
          }
        />
        <div className={FIELD_ROW_BUTTONS}>
          {changed && !locked ? (
            <Button small ref={applyRef} disabled={busy} onClick={() => apply(typed.trim())}>
              {t('agentPresets.apply')}
            </Button>
          ) : null}
          <Button small disabled={locked || busy} onClick={browse}>
            {t('agentPresets.browse')}
          </Button>
        </div>
      </div>
      {failure !== null && !failure.ofText ? (
        <p role="alert" className={FIELD_ROW_FAILURE}>
          {failure.text}
        </p>
      ) : null}
    </div>
  )
}
