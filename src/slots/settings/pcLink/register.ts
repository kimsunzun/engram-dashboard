// ADR-0462: the PC connection tab of the settings slot (id `pc_connection` — the shell's openable list).

import { t } from '../../../i18n'
import { isPhone } from '../../../device/phone'
import PhoneConnectionTab from '../phoneLink/PhoneConnectionTab'
import { registerSettingsTab } from '../settingsTabs'
import PcConnectionTab from './PcConnectionTab'

registerSettingsTab({
  id: 'pc_connection',
  title: () => t('settings.tabPcConnection'),
  order: 10,
  // ADR-0552: a phone has one PC and an identity of its own; the PC's page is about the other side.
  panel: isPhone() ? PhoneConnectionTab : PcConnectionTab,
})
