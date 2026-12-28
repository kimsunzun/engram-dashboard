// ADR-0462 · ADR-0493: the Agents tab of the settings slot (id `agents`). "Confirmation dialogs" brings back every confirmation
//   hidden by "Do not ask me again": the button resets the shell settings key `confirm.hidden` through `settingsClient`, the same
//   settings service write as the LLM's bus `settings.reset confirm.hidden`. "Preset attached to new agents" is the daemon's value,
//   shown and set by `NewAgentPresetPicker` (the bus `agent.newAgentPreset` / `agent.setNewAgentPreset`).
// ★A failed reset shows in its row★ — the person who clicked waits there (failure reporting rule a).

import { useEffect, useState } from 'react'

import { CONFIRM_HIDDEN_KEY as HIDDEN_KEY } from '../../../api/confirmHidden'
import { settingsClient } from '../../../api/settingsClient'
import NewAgentPresetPicker from '../../../components/preset/NewAgentPresetPicker'
import { Button } from '../../../components/ui/Button'
import { tagged, useDaemonWait, type Refusal } from '../../../components/ui/daemonWait'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'

/** The line of a reset that was refused — in the row and in the leave prompt. */
const failureLine = (refusal: Refusal): string => t('settings.resetFailed', { error: refusal.detail })

export default function AgentsTab() {
  useLanguage()
  // `undefined` = not received yet: the button stays off and "None hidden" is not claimed.
  const [hidden, setHidden] = useState(() => settingsClient.get(HIDDEN_KEY))
  const wait = useDaemonWait()
  // Kept as data and worded at render (ADR-0373).
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  useEffect(
    () =>
      settingsClient.subscribe(changes => {
        for (const change of changes) {
          if (change.key !== HIDDEN_KEY) continue
          setHidden(change.value)
          // None hidden is what the reset asked for.
          if (change.value === '') setRefusal(null)
        }
      }),
    [],
  )
  const noneHidden = hidden === ''
  const reset = () => {
    setRefusal(null)
    // No line for no answer: a shell call has no deadline, and its rejection is a refusal (`isNoAnswer`).
    void wait.run(() => tagged('resetHidden', () => settingsClient.reset(HIDDEN_KEY)), undefined, { failureLine }).then(result => {
      if ('failed' in result && settingsClient.get(HIDDEN_KEY) !== '') setRefusal(result.failed.refusal)
    })
  }
  return (
    <SettingsPage testId="settings-agents">
      <SettingsGroup title={t('settings.newAgents')}>
        <NewAgentPresetPicker />
      </SettingsGroup>
      <SettingsGroup title={t('settings.confirmations')}>
        <SettingsRow
          testId="settings-reset"
          name={t('settings.resetHidden')}
          description={
            noneHidden ? <span data-testid="settings-none-hidden">{t('settings.noneHidden')}</span> : t('settings.resetHiddenLine')
          }
          error={refusal && failureLine(refusal)}
          control={ids => (
            <Button
              testId="settings-reset-hidden"
              aria-describedby={ids.nameId}
              disabled={hidden === undefined || noneHidden || wait.waiting}
              onClick={reset}
            >
              {t('settings.reset')}
            </Button>
          )}
        />
      </SettingsGroup>
    </SettingsPage>
  )
}
