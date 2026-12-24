// ADR-0462: the Agents tab of the settings slot (id `agents` — the shell's openable list, `SettingsTabId::Agents`).

import { t } from '../../../i18n'
import { registerSettingsTab } from '../settingsTabs'
import AgentsTab from './AgentsTab'

registerSettingsTab({ id: 'agents', title: () => t('settings.tabAgents'), order: 15, panel: AgentsTab })
