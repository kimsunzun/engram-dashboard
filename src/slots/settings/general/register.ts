// ADR-0462: the General tab of the settings slot (id `general` — the shell's openable list, `SettingsTabId::General`).

import { t } from '../../../i18n'
import { registerSettingsTab } from '../settingsTabs'
import GeneralTab from './GeneralTab'

registerSettingsTab({ id: 'general', title: () => t('settings.tabGeneral'), order: 5, panel: GeneralTab })
