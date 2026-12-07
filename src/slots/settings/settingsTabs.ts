// ADR-0462: the settings slot's tab list — a DOM-free registry each feature fills with one registration (the `registerSlotMenu`
//   pattern of `commands/slotMenu.ts`), shown by `order`. The registrations live with their feature and load through
//   `registrations.ts`.
// ★An entry with a panel is openable, and its id must be one the shell accepts★ (`SettingsTabId`, the shell's list in
//   `src-tauri/src/layout/types.rs`) — the entry type enforces it. Adding a tab = a registration here + its id there.
// ★An entry without a panel is a coming-soon entry★: listed dimmed, never selected, and its id is not one the shell accepts.

import type { ComponentType } from 'react'

import type { SettingsTabId } from '../../api/layoutTypes'

/** What a tab panel is given — the slot it is drawn in (`viewId` is `null` until this window knows its tab). */
export interface SettingsPanelProps {
  viewId: string | null
  slotId: string
}

interface EntryCommon {
  /** Display name, called at render time so it follows the UI language (ADR-0373). */
  title: () => string
  order: number
}

export interface OpenableSettingsTab extends EntryCommon {
  id: SettingsTabId
  panel: ComponentType<SettingsPanelProps>
}

export interface ComingSoonSettingsTab extends EntryCommon {
  id: string
  panel?: undefined
}

export type SettingsTabEntry = OpenableSettingsTab | ComingSoonSettingsTab

const entries = new Map<string, SettingsTabEntry>()

/** Registers a tab; the same id again warns and replaces (last wins — reveals HMR re-evaluation, duplicate loads, typos). */
export function registerSettingsTab(entry: SettingsTabEntry): void {
  if (entries.has(entry.id)) console.warn(`[settingsTabs] duplicate tab re-registered — replaced: '${entry.id}'`)
  entries.set(entry.id, entry)
}

export function isOpenable(entry: SettingsTabEntry): entry is OpenableSettingsTab {
  return entry.panel !== undefined
}

/** Every registered tab by `order`, ties by id — independent of registration order. */
export function settingsTabs(): SettingsTabEntry[] {
  return [...entries.values()].sort((a, b) => a.order - b.order || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
}

/**
 * The tab a settings slot shows: its saved id when that is a registered openable tab, else the first openable tab — a saved id this
 * version does not know (a newer version's tab, a coming-soon id) is shown as the first tab and never written back. `null` = none.
 */
export function shownSettingsTab(saved: string): OpenableSettingsTab | null {
  const openable = settingsTabs().filter(isOpenable)
  return openable.find(entry => entry.id === saved) ?? openable[0] ?? null
}

/** Test only — empties the registry between tests; never call from production code. */
export function __resetSettingsTabsForTest(): void {
  entries.clear()
}
