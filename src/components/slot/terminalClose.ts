// What closing something would do to the plain terminals in it, asked before a person does (`preset/draftClose.ts`): the shell knows which ones no slot would show
//   any more, the daemon which of those would end with a program running in them.
// ★A look, not a promise★: what starts between the answer and the close ends unasked.
// ADR-0603 decision 3

import type { CloseScope as ShellScope } from '../../../src-tauri/bindings/CloseScope'
import { isNotFound } from '../../commands/closeRefusal'
import { readWindowLabelFromHash, useViewStore } from '../../store/viewStore'
import type { CloseScope } from '../preset/draftClose'

/** On the frame of a slot that shows one (`LayoutLeaf.tsx`). */
const TERMINAL_SLOT = '[data-slot-terminal]'

/** A plain terminal is shown in `scope`, as far as this window draws it. */
export function holdsTerminal(scope: CloseScope): boolean {
  if (scope === 'window') return document.querySelector(TERMINAL_SLOT) !== null
  return scope instanceof Element && (scope.matches(TERMINAL_SLOT) || scope.querySelector(TERMINAL_SLOT) !== null)
}

/** The plain terminal the slot in `frame` shows, as this window draws it. */
export function terminalIn(frame: Element | null): string | null {
  return frame?.getAttribute('data-slot-terminal') ?? null
}

/** The same in the shell's words; `null` = it is neither a slot nor a tab nor the window. */
function shellScope(scope: CloseScope, library: number | undefined): ShellScope | null {
  if (scope === 'window') return { type: 'window', window: readWindowLabelFromHash() }
  if (!(scope instanceof Element)) return null
  const view_id = scope.closest('[data-view-id]')?.getAttribute('data-view-id')
  if (!view_id) return null
  const slot_id = scope.getAttribute('data-slot-id')
  return slot_id ? { type: 'slot', view_id, slot_id, ...(library === undefined ? {} : { library }) } : { type: 'tab', view_id }
}

/** How many terminals would end although something runs in them. `library` = the Library number the slot is to show (`replaceAsking`). An unanswered question counts as one: then the person is asked. */
export async function busyTerminalsIn(scope: CloseScope, library?: number): Promise<number> {
  const asked = shellScope(scope, library)
  if (asked === null) return 0
  try {
    return (await useViewStore.getState().terminalsLeaving(asked)).busy.length
  } catch (e) {
    console.warn('[terminalClose] terminals_leaving failed:', e)
    // Closed meanwhile: the close that follows says so.
    return isNotFound(e, 'slot', 'view', 'window') ? 0 : 1
  }
}
