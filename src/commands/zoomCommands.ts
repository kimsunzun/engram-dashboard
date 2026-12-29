// `window.zoomIn` · `window.zoomOut` · `window.zoomReset` — Ctrl+=, Ctrl+-, Ctrl+0: this window's whole page larger, smaller, back to 100%. The level is the shell's; an LLM names
//   the one it wants with the bus's `window.setZoom`. A phone's shell refuses.
// ADR-0578

import { invoke } from '@tauri-apps/api/core'

import type { WindowZoom } from '../../src-tauri/bindings/WindowZoom'
import type { ZoomStep } from '../../src-tauri/bindings/ZoomStep'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { register } from './registry'
import { tagShellRejection } from './tabCommands'

function registerZoom(id: string, title: () => string, step: ZoomStep, keys: readonly string[], summary: string): void {
  register({
    id,
    title,
    category: 'window',
    oncePerPress: true,
    help: { summary: `${summary} Reply = {level, percent} of the window now.`, effect: 'write', args: {} },
    run: () => tagShellRejection(id, invoke<WindowZoom>('zoom_window', { step })),
  })
  registerDefaultKeybindings(keys.map(key => ({ key, area: AREA.global, command: id })))
}

// Chrome and VS Code, also from a terminal as in VS Code. The keypad's + - 0 come as = - 0 (`keymap/keyEvent.ts`).
registerZoom(
  'window.zoomIn',
  () => t('window.zoomIn'),
  'in',
  ['ctrl+=', 'ctrl+shift+='],
  'Makes everything in the dashboard window the call reaches one step larger, up to 299%. For another window or a level, window.setZoom.',
)
registerZoom(
  'window.zoomOut',
  () => t('window.zoomOut'),
  'out',
  ['ctrl+-'],
  'As window.zoomIn, one step smaller, down to 58%.',
)
registerZoom('window.zoomReset', () => t('window.zoomReset'), 'reset', ['ctrl+0'], 'As window.zoomIn, back to 100%.')
