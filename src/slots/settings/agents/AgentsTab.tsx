// ADR-0462 · ADR-0493: the Agents tab of the settings slot (id `agents`). "Confirmation dialogs" brings back every confirmation
//   hidden by "Do not ask me again": the button resets the shell settings key `confirm.hidden` through `settingsClient`, the same
//   settings service write as the LLM's bus `settings.reset confirm.hidden`, sent as a settings control sends its value (`useSettingSend`, which also says a
//   reset that failed). "Preset attached to new agents" is the daemon's value, shown and set by `NewAgentPresetPicker` (the bus `agent.newAgentPreset` /
//   `agent.setNewAgentPreset`).

import { useEffect, useState } from 'react'

import { CONFIRM_HIDDEN_KEY as HIDDEN_KEY } from '../../../api/confirmHidden'
import { settingsClient } from '../../../api/settingsClient'
import NewAgentPresetPicker from '../../../components/preset/NewAgentPresetPicker'
import { Button } from '../../../components/ui/Button'
import { tagged, type Refusal } from '../../../components/ui/daemonWait'
import { SettingsGroup, SettingsPage, SettingsRow } from '../../../components/ui/SettingsParts'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { useSettingSend } from '../useSettingSend'

/** The line of a reset that was refused — in the band and in the leave prompt. */
const failureLine = (refusal: Refusal): string => t('settings.resetFailed', { error: refusal.detail })

export default function AgentsTab() {
  useLanguage()
  // `undefined` = not received yet: the button stays off and "None hidden" is not claimed. The object is new for every notice (`SettingSendOptions.source`).
  const [saved, setSaved] = useState(() => ({ hidden: settingsClient.get(HIDDEN_KEY) }))
  useEffect(
    () =>
      settingsClient.subscribe(changes => {
        for (const change of changes) if (change.key === HIDDEN_KEY) setSaved({ hidden: change.value })
      }),
    [],
  )
  const { hidden } = saved
  const setting = useSettingSend<{ hidden: string }>({
    setting: { id: HIDDEN_KEY, name: () => t('settings.resetHidden'), keptBy: 'shell' },
    saved: hidden === undefined ? null : { hidden },
    source: saved,
    send: async () => {
      await tagged('resetHidden', () => settingsClient.reset(HIDDEN_KEY))
    },
    failureLine,
  })
  // What is in force, not what was asked for: the row says "None hidden" only once it is so.
  const noneHidden = hidden === ''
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
              disabled={hidden === undefined || noneHidden || setting.waiting}
              onClick={() => setting.set({ hidden: '' })}
            >
              {t('settings.reset')}
            </Button>
          )}
        />
      </SettingsGroup>
    </SettingsPage>
  )
}
