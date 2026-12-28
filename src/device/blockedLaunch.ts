// The refused start a phone shows in a dialog of its one window (`BlockedLaunchDialog.tsx`), where the PC opens a window (`src-tauri/src/launch_block.rs`).
// ADR-0497 · ADR-0551

import { create } from 'zustand'

import type { ShowBlockedAnswer } from '../../src-tauri/bindings/ShowBlockedAnswer'

export interface BlockedLaunch {
  agentId: string
  /** The refused start's reasons, as the daemon sent them. */
  reasons: ShowBlockedAnswer['reasons']
  /** When they came (`Date.now()` ms). */
  at: number
  /** What had the focus — it goes back there. */
  opener: Element | null
}

export const useBlockedLaunch = create<{ blocked: BlockedLaunch | null }>(() => ({ blocked: null }))

export function showBlockedLaunch(agentId: string, reasons: ShowBlockedAnswer['reasons']): void {
  useBlockedLaunch.setState({ blocked: { agentId, reasons, at: Date.now(), opener: document.activeElement } })
}

export function closeBlockedLaunch(): void {
  useBlockedLaunch.setState({ blocked: null })
}
