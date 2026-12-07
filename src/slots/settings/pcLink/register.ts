// ADR-0462: the PC connection tab of the settings slot (id `pc_connection` — the shell's openable list).

import { t } from '../../../i18n'
import { registerSettingsTab } from '../settingsTabs'
import PcConnectionTab from './PcConnectionTab'

registerSettingsTab({ id: 'pc_connection', title: () => t('settings.tabPcConnection'), order: 10, panel: PcConnectionTab })
