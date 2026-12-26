// ADR-0462: the settings slot — the registered tabs listed on the left by `order` (`settingsTabs.ts`), the shown tab's panel on
//   the right.
// ★The shown tab = the slot's saved tab when it is a registered openable tab, else the first openable tab★ — that fallback is never
//   written back, so a tab id a newer version saved stays in the file.
// ★Choosing a tab writes it into the slot through the registry's `layout.setSlotContent`★ (one surface with the LLM — ADR-0055);
//   the screen follows the shell's `layout:updated`, with no optimistic update (ADR-0035).
// ★A coming-soon entry is listed but cannot be chosen★ — disabled, dimmed, with the coming-soon word on a line of its own under the
//   name, so a long name ("Right-click menu") does not wrap around it in the narrow list.
// ★Style = variables only (theme-compliant)★ like the other slot contents. The list and the panel scroll natively; their scrollbars
//   follow the theme through `color-scheme`, which theme.css sets once on :root (without it WebView2 draws them light in the dark
//   theme). The slot's own `colorScheme` repeats that token — redundant, kept because SettingsSlot.test.tsx checks it.

import { useId, type CSSProperties } from 'react'

import { fireAndForget } from '../../commands/dispatch'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import './registrations'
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
      <div role="tablist" aria-orientation="vertical" aria-label={t('settings.title')} style={TAB_LIST}>
        {settingsTabs().map(entry => {
          const openable = isOpenable(entry)
          const selected = openable && entry.id === shown?.id
          return (
            <button
              key={entry.id}
              type="button"
              role="tab"
              id={tabId(entry.id)}
              data-settings-tab={entry.id}
              aria-selected={selected}
              // Only the selected tab's panel is in the DOM, so only that tab points at it.
              aria-controls={selected ? panelId : undefined}
              disabled={!openable}
              onClick={() => choose(entry.id)}
              className={selected ? 'row-selected' : undefined}
              style={tabStyle(openable, selected)}
            >
              <span>{entry.title()}</span>
              {!openable && (
                <span data-testid="settings-coming-soon" style={COMING_SOON}>
                  {t('settings.comingSoon')}
                </span>
              )}
            </button>
          )
        })}
      </div>
      <div
        role="tabpanel"
        id={panelId}
        aria-labelledby={shown ? tabId(shown.id) : undefined}
        data-testid="settings-panel"
        style={PANEL}
      >
        {Panel ? <Panel viewId={viewId} slotId={slotId} /> : null}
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
  fontSize: '12px',
}

const TAB_LIST: CSSProperties = {
  display: 'flex',
  flexDirection: 'column',
  gap: '2px',
  flexShrink: 0,
  width: '180px',
  padding: '8px',
  boxSizing: 'border-box',
  borderRight: '1px solid var(--border)',
  overflowY: 'auto',
}

const PANEL: CSSProperties = {
  flex: '1 1 0',
  minWidth: 0,
  overflow: 'auto',
  padding: '16px',
  boxSizing: 'border-box',
}

const COMING_SOON: CSSProperties = {
  fontSize: '11px',
  color: 'var(--text-muted)',
}

function tabStyle(openable: boolean, selected: boolean): CSSProperties {
  return {
    display: 'flex',
    ...(openable
      ? { alignItems: 'baseline', justifyContent: 'space-between', gap: '8px' }
      : { flexDirection: 'column', alignItems: 'flex-start', gap: '2px' }),
    padding: '6px 10px',
    border: 'none',
    borderRadius: '6px',
    textAlign: 'left',
    font: 'inherit',
    // The selected tab's fill and text come from `.row-selected` (rowStates.css).
    ...(selected ? {} : { background: 'transparent', color: openable ? 'var(--text)' : 'var(--text-muted)' }),
    cursor: openable ? 'pointer' : 'default',
  }
}
