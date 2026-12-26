// ADR-0462 · ADR-0493: the Agents tab of the settings slot (id `agents`). "Confirmation dialogs" brings back every confirmation
//   hidden by "Do not ask me again": the button resets the shell settings key `confirm.hidden` through `settingsClient`, the same
//   settings service write as the LLM's bus `settings.reset confirm.hidden`. "Preset attached to new agents" is the daemon's value,
//   shown and set by `NewAgentPresetPicker` (the bus `agent.newAgentPreset` / `agent.setNewAgentPreset`).
// ★A failed reset shows under the button★ — the person who clicked waits there (failure reporting rule a).
// ★The button turns off with `aria-disabled`, not `disabled`★ — a focused button that becomes `disabled` after its own reset drops
//   keyboard focus to the page (the same rule as `Btn` in `pcLink/peerUi.tsx`); while off a click does nothing.
// ★Style = variables only (theme-compliant)★ like the other slot contents.

import { useEffect, useId, useState, type CSSProperties } from 'react'

import { CONFIRM_HIDDEN_KEY as HIDDEN_KEY } from '../../../api/confirmHidden'
import { settingsClient } from '../../../api/settingsClient'
import NewAgentPresetPicker from '../../../components/preset/NewAgentPresetPicker'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'

export default function AgentsTab() {
  useLanguage()
  const presetHeading = useId()
  const confirmHeading = useId()
  // `undefined` = not received yet: the button stays off and "None hidden" is not claimed.
  const [hidden, setHidden] = useState(() => settingsClient.get(HIDDEN_KEY))
  const [resetting, setResetting] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)
  useEffect(
    () =>
      settingsClient.subscribe(changes => {
        for (const change of changes) if (change.key === HIDDEN_KEY) setHidden(change.value)
      }),
    [],
  )
  const noneHidden = hidden === ''
  const off = hidden === undefined || noneHidden || resetting
  const reset = () => {
    if (off) return
    setFailure(null)
    setResetting(true)
    settingsClient.reset(HIDDEN_KEY).then(
      () => setResetting(false),
      (error: unknown) => {
        setResetting(false)
        setFailure(String(error))
      },
    )
  }
  return (
    <div data-testid="settings-agents" style={ROOT}>
      <section aria-labelledby={presetHeading} style={SECTION}>
        <div id={presetHeading} style={HEADING}>
          {t('settings.newAgentPreset')}
        </div>
        <div data-testid="settings-new-agent-preset" style={MUTED}>
          {t('presetEditorC.pickerHint')}
        </div>
        <NewAgentPresetPicker />
      </section>
      <section aria-labelledby={confirmHeading} style={SECTION}>
        <div id={confirmHeading} style={HEADING}>
          {t('settings.confirmations')}
        </div>
        <div style={ROW}>
          <button
            type="button"
            data-testid="settings-reset-hidden"
            aria-disabled={off}
            onClick={reset}
            style={off ? BUTTON_OFF : BUTTON}
          >
            {t('settings.resetHidden')}
          </button>
          {noneHidden && (
            <span data-testid="settings-none-hidden" style={MUTED}>
              {t('settings.noneHidden')}
            </span>
          )}
        </div>
        {failure !== null && (
          <div role="alert" data-testid="settings-reset-failed" style={FAILURE}>
            {t('settings.resetFailed', { error: failure })}
          </div>
        )}
      </section>
    </div>
  )
}

const ROOT: CSSProperties = { display: 'flex', flexDirection: 'column', gap: '16px', overflowWrap: 'anywhere' }
const SECTION: CSSProperties = { display: 'flex', flexDirection: 'column', gap: '6px' }
const HEADING: CSSProperties = { fontWeight: 600 }
const MUTED: CSSProperties = { color: 'var(--text-muted)' }
const ROW: CSSProperties = { display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '8px' }
const FAILURE: CSSProperties = { color: 'var(--status-danger)' }

const BUTTON: CSSProperties = {
  padding: '4px 10px',
  border: '1px solid var(--button-border)',
  borderRadius: '4px',
  background: 'var(--button-bg)',
  color: 'var(--text)',
  font: 'inherit',
  cursor: 'pointer',
}

const BUTTON_OFF: CSSProperties = { ...BUTTON, color: 'var(--text-muted)', cursor: 'default' }
