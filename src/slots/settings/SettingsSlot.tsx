// ADR-0462 · ADR-0546: the settings slot — the registered tabs listed on the left by `order` (`settingsTabs.ts`), the shown tab's panel on
//   the right, on the shared settings parts (`components/ui/SettingsParts.tsx`): a panel is a `SettingsPage`, which owns its spacing.
// ★The shown tab = the slot's saved tab when it is a registered openable tab, else the first openable tab★ — that fallback is never
//   written back, so a tab id a newer version saved stays in the file.
// ★Choosing a tab writes it into the slot through the registry's `layout.setSlotContent`★ (one surface with the LLM — ADR-0055);
//   the screen follows the shell's `layout:updated`, with no optimistic update (ADR-0035).
// ★A leave waits for what the shown panel sends★ — every panel stands in a `SettingsPanelHost`.
// ★A coming-soon entry is listed but cannot be chosen★ — disabled, dimmed, with the coming-soon word under the name.
// ★Style = variables only (theme-compliant)★ like the other slot contents. The list and the panel scroll natively; their scrollbars
//   follow the theme through `color-scheme`, which theme.css sets once on :root (without it WebView2 draws them light in the dark
//   theme). The slot's own `colorScheme` repeats that token — redundant, kept because SettingsSlot.test.tsx checks it.

import { useId, type CSSProperties } from 'react'

import { fireAndForget } from '../../commands/dispatch'
import { SettingsTabs } from '../../components/ui/SettingsParts'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import './registrations'
import { SettingsPanelHost } from './SettingsPanelHost'
import { isOpenable, settingsTabs, shownSettingsTab } from './settingsTabs'

interface SettingsSlotProps {
  /** The tab this slot is in — `null` until this window knows it; choosing a tab then writes nothing. */
  viewId: string | null
  slotId: string
  /** The tab id the slot holds (`SlotContent` `settings.tab`) — possibly one this version does not know. */
  tab: string
}

export default function SettingsSlot({ viewId, slotId, tab }: SettingsSlotProps) {
  useLanguage()
  // Per-instance ids — a second settings slot (a saved file, `layout.setSlotContent`) must not repeat them.
  const baseId = useId()
  const tabId = (id: string) => `${baseId}-tab-${id}`
  const panelId = `${baseId}-panel`
  const shown = shownSettingsTab(tab)
  const choose = (id: string) => {
    // ADR-0462: compared with the shown tab, not the saved id — clicking the fallback tab must not overwrite a newer version's id.
    if (viewId === null || id === shown?.id) return
    fireAndForget('layout.setSlotContent', { viewId, slotId, content: { type: 'settings', tab: id } })
  }
  const Panel = shown?.panel
  return (
    <div data-testid="settings-slot" style={ROOT}>
      <SettingsTabs
        label={t('settings.title')}
        tabs={settingsTabs().map(entry => ({
          id: entry.id,
          title: entry.title(),
          disabled: !isOpenable(entry),
          note: !isOpenable(entry) && t('settings.comingSoon'),
        }))}
        selected={shown?.id}
        onSelect={choose}
        tabId={tabId}
        panelId={panelId}
      />
      <div
        role="tabpanel"
        id={panelId}
        aria-labelledby={shown ? tabId(shown.id) : undefined}
        data-testid="settings-panel"
        style={PANEL}
      >
        {shown && Panel ? (
          <SettingsPanelHost key={shown.id} slotId={slotId}>
            <Panel />
          </SettingsPanelHost>
        ) : null}
      </div>
    </div>
  )
}

const ROOT: CSSProperties = {
  display: 'flex',
  width: '100%',
  height: '100%',
  colorScheme: 'var(--color-scheme)',
  background: 'var(--bg)',
  color: 'var(--text)',
  fontFamily: 'var(--font-ui)',
  fontSize: '13px',
}

const PANEL: CSSProperties = {
  flex: '1 1 0',
  minWidth: 0,
  overflow: 'auto',
  // A scroll bar that comes or goes does not wrap the lines anew.
  scrollbarGutter: 'stable',
}
