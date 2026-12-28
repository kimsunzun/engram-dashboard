// Why the shell refused a close: a second press or click lands before the screen drew the first close, and asks for nothing new — that is no
//   failure to tell the person; a tab that another window has now is.

import { invoke } from '@tauri-apps/api/core'

import type { ViewSnapshot } from '../api/layoutTypes'
import { t } from '../i18n'
import type { WindowTabsPayload } from '../store/viewStore'

/** What was to be closed is closed already. Its message is the shell's refusal. */
export class AlreadyClosed extends Error {}

/** `quietKeyFailures` of the close commands: only the log line tells it. */
export const isAlreadyClosed = (err: unknown): boolean => err instanceof AlreadyClosed

/** Whether `e` is the shell's `LayoutError` "<what> not found: <id>" (`src-tauri/src/layout/manager.rs`), with a command's tag or without. */
export function isNotFound(e: unknown, ...what: ('view' | 'slot' | 'window')[]): boolean {
  const text = textOf(e).replace(/^\[[^\]]+\] /, '')
  return what.some(kind => text.startsWith(`${kind} not found: `))
}

function textOf(e: unknown): string {
  return e instanceof Error ? e.message : String(e)
}

/** `e` as an [`AlreadyClosed`] when it says one of `what` is not found, else `e`. */
export function closedIfNotFound(e: unknown, ...what: ('view' | 'slot' | 'window')[]): unknown {
  return isNotFound(e, ...what) ? new AlreadyClosed(textOf(e)) : e
}

/** What a person is told of the shell's refusal `e` to close tab `viewId` of window `label`. */
export async function tabCloseRefusal(e: unknown, label: string, viewId: string): Promise<unknown> {
  if (!isNotFound(e, 'view', 'window')) return e
  const at = await whereTabIs(label, viewId)
  if (at === 'closed') return new AlreadyClosed(textOf(e))
  return at === 'elsewhere' ? new Error(t('tab.movedAway')) : e
}

/**
 * Where tab `viewId` is after window `label` could not close it — asked of the shell, as this window may not have received the change yet.
 * `'elsewhere'` = another window has it (an agent moved it meanwhile); `null` = the shell did not say.
 */
export async function whereTabIs(label: string, viewId: string): Promise<'here' | 'elsewhere' | 'closed' | null> {
  try {
    await invoke<ViewSnapshot>('get_view', { viewId })
  } catch (e) {
    // Any other refusal says nothing about the tab.
    return isNotFound(e, 'view') ? 'closed' : null
  }
  try {
    const { tabs } = await invoke<WindowTabsPayload>('list_tabs', { window: label })
    return tabs.some(tab => tab.id === viewId) ? 'here' : 'elsewhere'
  } catch {
    // This window is gone and the tab is not: it was a pop-out's last tab, moved out.
    return 'elsewhere'
  }
}
