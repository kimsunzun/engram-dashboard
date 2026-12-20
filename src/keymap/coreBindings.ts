// The keymap's own commands and default rows (ADR-0505 R2/R4, ADR-0530): `popup.close`, its `popup` and `global` Esc rows, and the
//   text-input editing keys as `textInput` unbind rows (the input keeps them, Zed's `Editor` context / VS Code `textInputFocus`).
//   Other owners contribute their rows next to their commands (`tabCommands.ts` …).

import { t } from '../i18n'
import { AREA, POPUP_SELECTOR, type AreaValue } from './areas'
import { topmostOpenPopup } from './openPopups'
import { registerDefaultKeybindings, type DefaultRowInput } from './rows'
import { registerWidgetCommand } from './widgetHandlers'

/**
 * ADR-0530 decision 2: `popup.close` acts on the popup that holds the key target (its widget handler); when the target is in no popup,
 * on the topmost registered open popup. With neither, its `when` is false and the row is inert.
 */
export function registerKeymapCommands(): void {
  registerWidgetCommand({
    id: 'popup.close',
    title: () => t('keybindings.popupClose'),
    fallback: ctx => (ctx.target?.closest(POPUP_SELECTOR) ? undefined : topmostOpenPopup()?.close),
  })
}

function rows(area: AreaValue, command: string | null, keys: readonly string[]): DefaultRowInput[] {
  return keys.map(key => ({ key, area, command }))
}

const EDIT_MOVES = ['left', 'right', 'up', 'down', 'home', 'end', 'pageup', 'pagedown']

/** Default rows owned by the keymap itself. */
export const KEYMAP_DEFAULT_ROWS: readonly DefaultRowInput[] = [
  // ADR-0530 decision 2–3: outermost, so every deeper Esc row wins first.
  ...rows(AREA.global, 'popup.close', ['escape', 'shift+escape']),
  ...rows(AREA.popup, 'popup.close', ['escape', 'shift+escape']),
  ...rows(AREA.textInput, null, [
    'ctrl+a',
    'ctrl+c',
    'ctrl+v',
    'ctrl+x',
    'ctrl+z',
    'ctrl+y',
    'ctrl+shift+z',
    ...EDIT_MOVES.flatMap(k => [k, `shift+${k}`, `ctrl+${k}`, `ctrl+shift+${k}`]),
    'backspace',
    'ctrl+backspace',
    'delete',
    'ctrl+delete',
    'enter',
    'shift+enter',
  ]),
]

registerKeymapCommands()
registerDefaultKeybindings(KEYMAP_DEFAULT_ROWS)
