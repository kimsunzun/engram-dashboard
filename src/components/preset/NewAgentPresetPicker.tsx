// The Settings picker "Preset attached to new agents" (PRD R44 · SD5): a button showing the chosen preset by label — "None",
//   "Default (built-in)" or a user preset's name, never a path — that opens a popup of None · Default (built-in) · a separator ·
//   a search of presets (`SearchList`, the default preset left out — it is pinned above; every other preset, a built-in one too,
//   comes only as a search result, at most 100 drawn — ADR-0490). A
//   click sets the value and closes. None and Default are buttons with their own tab stops (Shift+Tab from the search field). Closing
//   it from inside (a choice, Esc) puts the focus back on the button; a press outside on nothing focusable does too. It also closes when
//   its tab stops being shown, and then moves no focus.
// The value is the daemon's: read with `agent.newAgentPreset` (and again on `library-changed` — a relink, rename or delete can
//   re-point or reset it) and written with `agent.setNewAgentPreset`, the same commands the LLM calls. A failed write shows under
//   the button (failure reporting rule a); one with no answer says the setting may have changed, and the value is read again. While a
//   write is out the button is off, with a spinner after a second (settings-ui-conventions rule 6), so no second choice overlaps it.
// It carries its own `LibraryQueryProvider`: the Settings slot is not a library screen.

import { useCallback, useEffect, useRef, useState, type CSSProperties, type RefObject } from 'react'

import type { AgentNewAgentPresetOk } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { escapeControls } from '../../lib/launchText'
import { lastPart, samePath } from '../../lib/libraryPath'
import { isNoAnswer } from '../../lib/refusalCode'
import { LibraryQueryProvider } from '../../slots/library/libraryQueries'
import FloatingLayer from '../ui/FloatingLayer'
import { tagged, useDaemonWait, WaitSpinner } from '../ui/daemonWait'
import type { Rect } from '../ui/floatingPlacement'
import { BUILT_IN_DEFAULT } from './agentTarget'
import { failureText } from './presetWords'
import SearchList from './SearchList'

/** Search results drawn at most (PRD R44). */
export const PICKER_RESULT_CAP = 100

/** The preset new agents get: a path, or `null` = none. Not set = the default preset (`BUILT_IN_DEFAULT`). */
function chosen(answer: AgentNewAgentPresetOk): string | null {
  return answer.set ? (answer.preset ?? null) : BUILT_IN_DEFAULT
}

/** The default preset by the daemon's path identity — a case-only rename of it is still it (`samePath`). */
function isDefault(preset: string | null | undefined): boolean {
  return typeof preset === 'string' && samePath(preset, BUILT_IN_DEFAULT)
}

function label(preset: string | null): string {
  if (preset === null) return t('presetEditorC.pickerNone')
  if (isDefault(preset)) return t('presetEditorC.pickerDefault')
  return escapeControls(lastPart(preset).replace(/\.ya?ml$/i, ''))
}

type Value = { status: 'loading' } | { status: 'ready'; preset: string | null } | { status: 'failed'; why: string }

export default function NewAgentPresetPicker() {
  return (
    <LibraryQueryProvider>
      <Picker />
    </LibraryQueryProvider>
  )
}

function Picker() {
  useLanguage()
  const [value, setValue] = useState<Value>({ status: 'loading' })
  /** What came of the last write: why it was refused, or `noAnswer`; `null` = it went through. */
  const [failure, setFailure] = useState<{ why: string } | 'noAnswer' | null>(null)
  const [anchor, setAnchor] = useState<Rect | null>(null)
  const wait = useDaemonWait()
  const buttonRef = useRef<HTMLButtonElement>(null)
  // The commands that answer the value (reads and writes), numbered as they are sent, and the latest whose answer was taken: an
  //   earlier one's answer that comes after it is out of date and dropped.
  const sent = useRef(0)
  const taken = useRef(0)
  const take = useCallback((n: number, next: Value) => {
    if (n < taken.current) return
    taken.current = n
    setValue(next)
  }, [])

  /** A write is out. A read asked for meanwhile could answer the value from before it, so it goes once the write has settled. */
  const writing = useRef(false)
  /** A read waits for that. */
  const waiting = useRef(false)
  /** `keep` = when the read fails the value shown stays — a read around a write, whose own outcome is already on screen. */
  const read = useCallback(
    (keep: boolean) => {
      if (writing.current) {
        waiting.current = true
        return
      }
      const n = ++sent.current
      agentClient
        .busCommand('agent.newAgentPreset', {})
        .then(answer => take(n, { status: 'ready', preset: chosen(answer) }))
        // A malformed answer lands here too, as a read that did not go through.
        .catch((e: unknown) => {
          if (keep) console.warn(`[NewAgentPresetPicker] agent.newAgentPreset after a write failed: ${escapeControls(String(e))}`)
          else take(n, { status: 'failed', why: failureText(e) })
        })
    },
    [take],
  )

  useEffect(() => {
    read(false)
    return agentClient.onLibraryChanged(() => read(false))
  }, [read])

  const close = useCallback((how: 'outside' | 'inside' | 'tabHidden') => {
    setAnchor(null)
    if (how === 'inside') buttonRef.current?.focus()
    // A press outside moves the focus itself once its event is done; only a press on nothing focusable leaves it on <body>.
    else if (how === 'outside')
      setTimeout(() => {
        if (document.activeElement === null || document.activeElement === document.body) buttonRef.current?.focus()
      }, 0)
  }, [])
  const choose = (preset: string | null) => {
    close('inside')
    setFailure(null)
    void wait.run(async () => {
      const n = ++sent.current
      writing.current = true
      try {
        const answer = await tagged('newAgentPreset', () => agentClient.busCommand('agent.setNewAgentPreset', { preset }))
        take(n, { status: 'ready', preset: chosen(answer) })
      } catch (e) {
        if (isNoAnswer(e)) {
          setFailure('noAnswer')
          // A failed read keeps the value shown: the line above already says it may be out of date.
          waiting.current = true
        } else {
          setFailure({ why: failureText(e) })
        }
        throw e
      } finally {
        writing.current = false
        if (waiting.current) {
          waiting.current = false
          read(true)
        }
      }
    })
  }
  const current = value.status === 'ready' ? value.preset : undefined

  return (
    <div className="flex flex-col gap-1">
      <button
        ref={buttonRef}
        type="button"
        data-testid="new-agent-preset-button"
        aria-haspopup="dialog"
        aria-expanded={anchor !== null}
        aria-disabled={wait.waiting || undefined}
        aria-busy={wait.waiting || undefined}
        title={current ?? undefined}
        style={wait.waiting ? { ...BUTTON, cursor: 'default', opacity: 0.45 } : BUTTON}
        onClick={() => {
          if (!wait.waiting) setAnchor(anchor === null && buttonRef.current ? buttonRef.current.getBoundingClientRect() : null)
        }}
      >
        {current !== undefined ? label(current) : value.status === 'loading' ? t('presetEditorC.pickerLoading') : '—'}
        <span aria-hidden="true"> ▾</span>
        {wait.showing ? (
          <span style={{ display: 'inline-flex', marginLeft: 6, verticalAlign: 'middle' }}>
            <WaitSpinner />
          </span>
        ) : null}
      </button>
      {value.status === 'failed' ? (
        <div role="alert" style={FAILURE}>
          {t('presetEditorC.pickerReadFailed', { why: value.why })}
        </div>
      ) : null}
      {failure !== null ? (
        <div role="alert" style={FAILURE}>
          {failure === 'noAnswer' ? t('pcLink.noAnswerSwitch') : t('presetEditorC.pickerSetFailed', { why: failure.why })}
        </div>
      ) : null}
      {anchor !== null ? <Popup anchor={anchor} current={current} buttonRef={buttonRef} onChoose={choose} onClose={close} /> : null}
    </div>
  )
}

function Popup({
  anchor,
  current,
  buttonRef,
  onChoose,
  onClose,
}: {
  anchor: Rect
  current: string | null | undefined
  buttonRef: RefObject<HTMLButtonElement | null>
  onChoose: (preset: string | null) => void
  onClose: (how: 'outside' | 'inside' | 'tabHidden') => void
}) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    // Capture phase, as `ContextMenu`. A press on the button itself is its own toggle.
    const onPress = (e: MouseEvent) => {
      const target = e.target as Node
      if (ref.current && !ref.current.contains(target) && !buttonRef.current?.contains(target)) onClose('outside')
    }
    document.addEventListener('mousedown', onPress, true)
    return () => document.removeEventListener('mousedown', onPress, true)
  }, [onClose, buttonRef])
  const pinned = (preset: string | null) => (
    <button
      type="button"
      aria-pressed={preset === null ? current === null : isDefault(current)}
      className="w-full rounded px-1 text-left hover:bg-[var(--row-hover-bg)]"
      onClick={() => onChoose(preset)}
    >
      {label(preset)}
    </button>
  )
  return (
    <FloatingLayer
      ref={ref}
      anchor={{ kind: 'side', rect: anchor, side: 'bottom' }}
      role="dialog"
      aria-label={t('settings.newAgentPreset')}
      // ADR-0237: while open, the chat area's Esc does not interrupt the turn.
      data-engram-overlay="1"
      style={POPUP}
      onTabHidden={() => onClose('tabHidden')}
      // A portal still bubbles React events to the slot: its own right-click menu must not open from here.
      onContextMenu={e => e.stopPropagation()}
      onKeyDown={e => {
        if (e.key !== 'Escape') return
        e.stopPropagation()
        onClose('inside')
      }}
    >
      <div role="group" aria-label={t('settings.newAgentPreset')}>
        {pinned(null)}
        {pinned(BUILT_IN_DEFAULT)}
      </div>
      <div role="separator" style={{ height: 1, background: 'var(--border)', margin: '4px 0' }} />
      <SearchList
        kinds={['Preset']}
        label={t('presetEditorC.searchPresets')}
        hide={row => isDefault(row.path)}
        cap={PICKER_RESULT_CAP}
        onPick={row => onChoose(row.path)}
        onEscape={() => onClose('inside')}
      />
    </FloatingLayer>
  )
}

const BUTTON: CSSProperties = {
  alignSelf: 'flex-start',
  padding: '4px 10px',
  border: '1px solid var(--border)',
  borderRadius: '4px',
  background: 'var(--bg-secondary)',
  color: 'var(--text)',
  font: 'inherit',
  cursor: 'pointer',
}
const FAILURE: CSSProperties = { color: 'var(--status-danger)' }
const POPUP: CSSProperties = {
  width: 320,
  padding: 6,
  background: 'var(--bg-secondary)',
  border: '1px solid var(--border)',
  borderRadius: 4,
  boxShadow: '0 2px 8px rgba(0,0,0,0.3)',
  boxSizing: 'border-box',
  zIndex: 1000,
}
