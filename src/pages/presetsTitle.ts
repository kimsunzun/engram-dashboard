import { t } from '../i18n'

/** The title of both small windows with an agent's preset editor (`AgentPresetsPage.tsx`, `LaunchBlockedPage.tsx`), and of its slot; `agent` blank = the name is not known. */
export function presetsTitle(agent: string): string {
  return t('slot.presetsTitle', { agent: agent.trim() === '' ? t('slot.presetsAgentUnknown') : agent })
}
