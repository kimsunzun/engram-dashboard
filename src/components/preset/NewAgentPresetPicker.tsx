// The settings row "Preset attached to new agents" (PRD R44 · SD5): a button showing the chosen preset by label — "None",
//   "Default (built-in)" or a user preset's name, never a path — that opens a popup of None · Default (built-in) · a separator ·
//   a search of presets (`SearchList`, the default preset left out — it is pinned above; every other preset, a built-in one too,
//   comes only as a search result, at most 100 drawn — ADR-0490). A
//   click sets the value and closes. None and Default are buttons with their own tab stops (Shift+Tab from the search field). How it closes
//   otherwise and where the focus goes then is every popup's (`usePopup`).
// The value is the daemon's: read with `agent.newAgentPreset` (and again on `library-changed` — a relink, rename or delete can
//   re-point or reset it — and when the connection is back) and written with `agent.setNewAgentPreset`, the same commands the LLM calls, by the send rules of every settings
//   control (ADR-0548, `useSettingSend`): while a write is out the button stays usable — a newer choice goes next — with a spinner beside it
//   after a second (settings-ui-conventions rule 6). A write that did not land puts the button back to the daemon's value: a refusal
//   about the preset chosen is said in the row, every other one and no answer by the shared popup (ADR-0607). After no answer the value is read again first:
//   when it is the one asked for, nothing is said. Why a read failed is only logged.
// It carries its own `LibraryQueryProvider`: the Settings slot is not a library screen.

import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from 'react'

import type { AgentNewAgentPresetOk } from '../../api/busTypes'
import { BusCommandError } from '../../api/agentClient'
import { agentClient } from '../../api/clientFactory'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { escapeControls } from '../../lib/launchText'
import { lastPart, samePath } from '../../lib/libraryPath'
import { isNoAnswer } from '../../lib/refusalCode'
import { LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { connectedTrigger, type Trigger } from '../../slots/libraryTriggers'
import { useSettingSend } from '../../slots/settings/useSettingSend'
import { tagged, type Refusal } from '../ui/daemonWait'
import { SelectButton } from '../ui/Field'
import type { Rect } from '../ui/floatingPlacement'
import { PopupSurface } from '../ui/PopupSurface'
import { SettingsRow } from '../ui/SettingsParts'
import { SoftDisabledButton } from '../ui/SoftDisabledButton'
import { Spinner } from '../ui/Spinner'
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

/** The daemon's reason codes about the preset a write names — another one can be chosen. */
const ABOUT_THE_PRESET: ReadonlySet<unknown> = new Set(['not-found', 'wrong-kind', 'item-path-invalid', 'library-unavailable'])

function isAboutThePreset(refusal: Refusal | undefined): refusal is Refusal {
  return ABOUT_THE_PRESET.has(refusal?.args?.code)
}

/** The line of a write that was refused. `failureText` reads a rejection, so the refusal is made one again; it has no words for the last two reasons. */
function failureLine({ code, detail, args }: Refusal): string {
  if (args?.code === 'wrong-kind' || args?.code === 'item-path-invalid') return t('presetEditorC.pickerNotAPreset')
  return t('presetEditorC.pickerSetFailed', { why: failureText(code === undefined ? detail : new BusCommandError({ code, message: detail, args })) })
}

type Value = { status: 'loading' } | { status: 'ready'; preset: string | null } | { status: 'failed' }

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
  const [anchor, setAnchor] = useState<Rect | null>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  // The commands that answer the value (reads and writes), numbered as they are sent, and the latest whose answer was taken: an
  //   earlier one's answer that comes after it is out of date and dropped.
  const sent = useRef(0)
  const taken = useRef(0)
  const latest = useRef<Value>(value)
  /** Takes the answer of `n` unless a later command's is in, and gives the preset that is in then; `null` = none is. */
  const take = useCallback((n: number, next: Value): { preset: string | null } | null => {
    if (n >= taken.current) {
      taken.current = n
      latest.current = next
      setValue(next)
    }
    return latest.current.status === 'ready' ? { preset: latest.current.preset } : null
  }, [])

  /** A write is out. A read asked for meanwhile could answer the value from before it, so it goes once that has settled. */
  const writing = useRef(false)
  /** A read waits for that. */
  const waiting = useRef(false)
  /** `keep` = when the read fails the value shown stays — a read around a write, whose own outcome is on screen. */
  const read = useCallback(
    async (keep: boolean): Promise<{ preset: string | null } | null> => {
      const n = ++sent.current
      try {
        return take(n, { status: 'ready', preset: chosen(await agentClient.busCommand('agent.newAgentPreset', {})) })
      } catch (e) {
        // A malformed answer lands here too, as a read that did not go through.
        console.warn(`[NewAgentPresetPicker] agent.newAgentPreset${keep ? ' after a write' : ''} failed: ${escapeControls(String(e))}`)
        if (!keep) take(n, { status: 'failed' })
        return null
      }
    },
    [take],
  )
  const setting = useSettingSend<{ preset: string | null }>({
    saved: useMemo(() => (value.status === 'ready' ? { preset: value.preset } : null), [value]),
    source: value,
    send: async patch => {
      const n = ++sent.current
      writing.current = true
      try {
        const answer = await tagged('newAgentPreset', () => agentClient.busCommand('agent.setNewAgentPreset', { preset: patch.preset ?? null }))
        return take(n, { status: 'ready', preset: chosen(answer) }) ?? undefined
      } catch (e) {
        // The read after no answer stands in for the one asked for meanwhile.
        if (isNoAnswer(e)) waiting.current = false
        throw e
      } finally {
        writing.current = false
        if (waiting.current) {
          waiting.current = false
          void read(true)
        }
      }
    },
    reread: () => read(true),
    // ADR-0607 decision 6: the row says what is wrong with the preset chosen.
    saidBy: ({ refusal, there }) => there && isAboutThePreset(refusal),
  })

  useEffect(() => {
    void read(false)
    const again = () => {
      if (writing.current) waiting.current = true
      else void read(false)
    }
    const releases = [agentClient.onLibraryChanged(again), connectedTrigger(agentClient)(again)]
    return () => releases.forEach(release => release())
  }, [read])

  const choose = (preset: string | null) => {
    setAnchor(null)
    setting.set({ preset })
  }
  const current = setting.shown('preset')
  const { problem } = setting

  return (
    <>
      <SettingsRow
        testId="settings-new-agent-preset"
        name={t('settings.newAgentPreset')}
        description={t('presetEditorC.pickerHint')}
        error={
          isAboutThePreset(problem?.refusal)
            ? failureLine(problem.refusal)
            : value.status === 'failed' && t('presetEditorC.pickerReadFailed')
        }
        control={ids => (
          <>
            {setting.showing && <Spinner />}
            <SelectButton
              ref={buttonRef}
              testId="new-agent-preset-button"
              aria-haspopup="dialog"
              aria-labelledby={ids.nameId}
              aria-describedby={ids.descriptionId}
              aria-busy={setting.waiting || undefined}
              open={anchor !== null}
              title={current ?? undefined}
              onClick={() => setAnchor(anchor === null && buttonRef.current ? buttonRef.current.getBoundingClientRect() : null)}
            >
              {current !== undefined ? label(current) : value.status === 'loading' ? t('presetEditorC.pickerLoading') : '—'}
            </SelectButton>
          </>
        )}
      />
      {anchor !== null ? <Popup anchor={anchor} current={current} buttonRef={buttonRef} onChoose={choose} onClose={() => setAnchor(null)} /> : null}
    </>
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
  onClose: () => void
}) {
  const pinned = (preset: string | null) => (
    <SoftDisabledButton
      aria-pressed={preset === null ? current === null : isDefault(current)}
      className={`block w-full rounded-[var(--radius-control)] px-2.5 py-1.5 text-left focus-visible:-outline-offset-2 hover:bg-[var(--row-hover-bg)] hover:[outline:var(--row-hover-outline)]${
        (preset === null ? current === null : isDefault(current)) ? ' row-selected' : ''
      }`}
      onClick={() => onChoose(preset)}
    >
      {label(preset)}
    </SoftDisabledButton>
  )
  return (
    <PopupSurface
      closing={{ onClose, opener: () => buttonRef.current, owner: () => buttonRef.current }}
      anchor={{ kind: 'side', rect: anchor, side: 'bottom' }}
      role="dialog"
      aria-label={t('settings.newAgentPreset')}
      style={POPUP}
      // A portal still bubbles React events to the slot: its own right-click menu must not open from here.
      onContextMenu={e => e.stopPropagation()}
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
        // A search that failed without the daemon.
        rereadOn={backConnected}
        onPick={row => onChoose(row.path)}
      />
    </PopupSurface>
  )
}

const backConnected: Trigger = fire => connectedTrigger(agentClient)(fire)

const POPUP: CSSProperties = { width: 320, padding: 8 }
