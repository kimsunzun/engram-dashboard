// `window.zoomIn` · `window.zoomOut` · `window.zoomReset` — Ctrl+=, Ctrl+-, Ctrl+0, the wheel with Ctrl (`zoomWheel.ts`) and the buttons of the zoom box (`components/layout/ZoomPercent.tsx`): this window's whole page larger, smaller, back to the default zoom (setting `zoom.default`). The zoom is the shell's; an LLM names
//   the percentage it wants with the bus's `window.setZoom`. A phone's shell refuses.
// ADR-0578
// ADR-0589

import { invoke } from '@tauri-apps/api/core'

import type { WindowZoom } from '../../src-tauri/bindings/WindowZoom'
import type { ZoomStep } from '../../src-tauri/bindings/ZoomStep'
import { windowZoom } from '../components/layout/dock/windowFrame'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { useZoomPercentStore } from '../store/zoomPercentStore'
import { register } from './registry'
import { tagShellRejection } from './tabCommands'
import { LARGEST_ZOOM, SMALLEST_ZOOM } from './zoomSteps'

function registerZoom(id: string, title: () => string, step: ZoomStep, keys: readonly string[], summary: string): void {
  register({
    id,
    title,
    category: 'window',
    oncePerPress: true,
    help: { summary: `${summary} Reply = percent, the zoom of the window now, default_percent = the default zoom, and changed: false when it had that zoom already.`, effect: 'write', args: {} },
    run: async (_args, context) => {
      const scale = window.devicePixelRatio / windowZoom()
      const zoom = await tagShellRejection(id, invoke<WindowZoom>('zoom_window', { step }))
      // ADR-0589: only a person's own change brings the box up.
      if (zoom.changed && context?.human) useZoomPercentStore.getState().show(scale)
      return zoom
    },
  })
  registerDefaultKeybindings(keys.map(key => ({ key, area: AREA.global, command: id })))
}

// Chrome and VS Code, also from a terminal as in VS Code. The keypad's + - 0 come as = - 0 (`keymap/keyEvent.ts`).
registerZoom(
  'window.zoomIn',
  () => t('window.zoomIn'),
  'in',
  ['ctrl+=', 'ctrl+shift+='],
  `Makes everything in the dashboard window the call reaches one zoom step larger, up to ${LARGEST_ZOOM}%. For another window or a percentage of your own, window.setZoom.`,
)
registerZoom(
  'window.zoomOut',
  () => t('window.zoomOut'),
  'out',
  ['ctrl+-'],
  `As window.zoomIn, one step smaller, down to ${SMALLEST_ZOOM}%.`,
)
registerZoom('window.zoomReset', () => t('window.zoomReset'), 'reset', ['ctrl+0'], 'As window.zoomIn, back to the default zoom, the setting zoom.default.')
