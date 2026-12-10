// ADR-0493: find-and-focus reports — a Library or Agent Presets slot tells the shell (`slot_focus_report`) on every pointer-down and
//   every focus entry into it, and again when the window regains focus with it focused: one invoke per pointer-down / focus entry,
//   none per keystroke. Nothing is deduplicated here — the shell checks each report (its window, the slot's content generation, the
//   time) and records it idempotently, so a repeat costs one invoke and a report this side skipped could leave the record behind
//   (a shell show moves it without a report from here). A slot that reports marks its element with `data-focus-report` = its id.

import { invoke } from '@tauri-apps/api/core'

import { useViewStore } from '../store/viewStore'

let listening = false

/** A pointer-down or focus entry inside the slot. */
export function reportSlotFocus(slotId: string, generation: number): void {
  listen()
  send(slotId, generation)
}

function send(slotId: string, generation: number): void {
  invoke('slot_focus_report', { slotId, generation, atMs: Date.now() }).catch(e => {
    console.warn(`[focusReport] slot_focus_report failed: ${String(e)}`)
  })
}

// Another window may have reported since — coming back to this one makes its focused reporting slot the most recent again.
function listen(): void {
  if (listening) return
  listening = true
  window.addEventListener('focus', () => {
    const slotId = document.activeElement?.closest('[data-focus-report]')?.getAttribute('data-focus-report')
    if (slotId) send(slotId, useViewStore.getState().slotGenerations[slotId] ?? 0)
  })
}
