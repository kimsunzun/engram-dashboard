// ADR-0462 · ADR-0493: the Agents tab of the settings slot (id `agents`). "Confirmation dialogs" brings back every confirmation
//   hidden by "Do not ask me again": the button resets the shell settings key `confirm.hidden` through `settingsClient`, the same
//   settings service write as the LLM's bus `settings.reset confirm.hidden`. "Preset attached to new agents" is the daemon's value,
//   shown and set by `NewAgentPresetPicker` (the bus `agent.newAgentPreset` / `agent.setNewAgentPreset`).

import { useEffect, useState } from 'react'

import { CONFIRM_HIDDEN_KEY as HIDDEN_KEY } from '../../../api/confirmHidden'
import { settingsClient } from '../../../api/settingsClient'
import NewAgentPresetPicker from '../../../components/preset/NewAgentPresetPicker'
import { Button } from '../../../components/ui/Button'
import { tagged, useDaemonWait } from '../../../components/ui/daemonWait'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'

export default function AgentsTab() {
  useLanguage()
  // `undefined` = not received yet: the button stays off and "None hidden" is not claimed.
  const [hidden, setHidden] = useState(() => settingsClient.get(HIDDEN_KEY))
  const wait = useDaemonWait()
  useEffect(
    () =>
      settingsClient.subscribe(changes => {
        for (const change of changes) if (change.key === HIDDEN_KEY) setHidden(change.value)
      }),
    [],
  )
  const noneHidden = hidden === ''
  const reset = async () => {
    try {
      await tagged('resetHidden', () => settingsClient.reset(HIDDEN_KEY))
    } catch (e) {
      // None hidden is what the reset asked for, whoever did it.
      if (settingsClient.get(HIDDEN_KEY) !== '') throw e
      console.warn('[AgentsTab] reset refused, and none is hidden:', e)
    }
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
          control={ids => (
            <Button
              testId="settings-reset-hidden"
              aria-describedby={ids.nameId}
              disabled={hidden === undefined || noneHidden || wait.waiting}
              onClick={() => void wait.run(reset)}
            >
              {t('settings.reset')}
            </Button>
          )}
        />
      </SettingsGroup>
    </SettingsPage>
  )
}
