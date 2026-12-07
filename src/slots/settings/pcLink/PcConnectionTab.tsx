// The PC connection tab of the settings slot — for now only the tab's name; the PC list still lives in
//   `components/slot/PeersSlot.tsx`.

import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import type { SettingsPanelProps } from '../settingsTabs'

export default function PcConnectionTab(_props: SettingsPanelProps) {
  useLanguage()
  return (
    <h2 data-testid="settings-pc-connection" style={{ margin: 0, fontSize: '14px', fontWeight: 600 }}>
      {t('settings.tabPcConnection')}
    </h2>
  )
}
