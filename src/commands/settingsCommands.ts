// ADR-0462: `settings.open` — the frontend twin of the shell bus command of the same name, landing on the same shell apply function
//   (`open_settings` → `layout::apply::open_settings`). The ⚙ button of the title row runs it.
// ★No `help`★: an LLM opens settings through the bus `settings.open`; advertising this one too would give one action two entries on
//   the daemon registry (ADR-0055 · ADR-0307).

import { invoke } from '@tauri-apps/api/core'

import type { SettingsShown } from '../api/layoutTypes'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { badArgument, quoteArg } from './args'
import { register } from './registry'

register({
  id: 'settings.open',
  title: () => t('settings.open'),
  category: 'settings',
  // `tab` omitted = a reused settings slot keeps its tab, a new one opens on the shell's default tab.
  run: args => {
    const tab = args?.tab
    if (tab !== undefined && tab !== null && typeof tab !== 'string') {
      throw badArgument(`[settings.open] tab must be a string (got: ${quoteArg(tab)})`)
    }
    return invoke<SettingsShown>('open_settings', { tab: tab ?? null })
  },
})

registerDefaultKeybindings([{ key: 'ctrl+,', area: AREA.global, command: 'settings.open' }])
