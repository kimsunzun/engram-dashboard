// Key labels (R12): the key shown next to a command is one that would run that command in that place, in VS Code's format
//   (`Ctrl+Shift+Y`, `Esc`, `Up`), not translated. Menus and tooltips (a later unit) read these.

import type { ChainLink } from './areas'
import { landingRow } from './resolver'
import type { KeyRow, RowIndex } from './rows'

const WORDS = new Map<string, string>(Object.entries({
  ctrl: 'Ctrl',
  alt: 'Alt',
  shift: 'Shift',
  meta: 'Meta',
  escape: 'Esc',
  enter: 'Enter',
  tab: 'Tab',
  space: 'Space',
  backspace: 'Backspace',
  delete: 'Delete',
  home: 'Home',
  end: 'End',
  pageup: 'PageUp',
  pagedown: 'PageDown',
  insert: 'Insert',
  up: 'Up',
  down: 'Down',
  left: 'Left',
  right: 'Right',
}))

/** `ctrl+shift+y` → `Ctrl+Shift+Y`. */
export function keyLabel(key: string): string {
  return key
    .split('+')
    .map(part => WORDS.get(part) ?? part.toUpperCase())
    .join('+')
}

/**
 * The key to show for `commandId` in the place `chain` describes: each key that has a row for the command is resolved against the
 * chain (ignoring `when`) and kept if it lands on that command; the first kept wins — deepest area first, user rows latest first,
 * then default rows in declaration order (so `chat.send` shows `Enter`, not `Ctrl+Enter`). `null` = no key runs it there.
 */
export function keyForCommand(commandId: string, chain: readonly ChainLink[], rows: readonly KeyRow[], index: RowIndex): string | null {
  for (const link of chain) {
    const inArea = rows.filter(r => r.area === link.area && r.command === commandId)
    const ordered = [
      ...inArea.filter(r => r.user).sort((a, b) => b.order - a.order),
      ...inArea.filter(r => !r.user).sort((a, b) => a.order - b.order),
    ]
    for (const row of ordered) {
      if (landingRow(chain, row.key, index)?.command === commandId) return row.key
    }
  }
  return null
}
