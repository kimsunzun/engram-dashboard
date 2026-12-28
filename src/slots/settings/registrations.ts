// ADR-0462: every settings tab registration — a feature adds its module + one line here (the `commands/contributions.ts`
//   pattern). The settings slot imports this file, so the tabs are registered wherever the slot can render.
// The coming-soon entries are frontend registrations only: no panel, and their ids are not ones the shell accepts.

import { t } from '../../i18n'
import './agents/register'
import './general/register'
import './pcLink/register'
import { registerSettingsTab } from './settingsTabs'

registerSettingsTab({ id: 'shortcuts', title: () => t('settings.tabShortcuts'), order: 20 })
registerSettingsTab({ id: 'context_menu', title: () => t('settings.tabContextMenu'), order: 30 })
