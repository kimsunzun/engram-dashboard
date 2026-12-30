// Ctrl+wheel zooms this window, one step a notch (`window.zoomIn` · `window.zoomOut`, run as the person's). Installed once per window, not on a phone (`App`).
// - ★Nobody else gets such a turn★: it is taken in the window's capture phase, so a terminal sends it to no program and nothing scrolls. The shell leaves the
//   webview's own zoom off (wry sets `IsZoomControlEnabled` and `IsPinchZoomEnabled` to false).
// - ★What zooms by itself keeps it★: the reference graph, as a page that handles the wheel does in Chrome. A new such surface is named beside it in `isZoomTurn`.
// - Not under a dialog, as the zoom keys.
// ADR-0595

import type { WindowZoom } from '../../src-tauri/bindings/WindowZoom'
import { windowZoom } from '../components/layout/dock/windowFrame'
import { modalOpen } from '../components/ui/modalStack'
import { reportClickFailure } from './dispatch'
import { runAsHuman } from './registry'

/** `wheelDeltaY` of one notch (Blink `WheelEvent::kTickMultiplier`). Not `deltaY`: that is 1 to many lines, by the Windows setting. */
const NOTCH = 120
/** `deltaY` of one line, the least a notch scrolls. */
const LINE_PX = 33

/**
 * How much of a notch the event is, up = positive, at most 1: Chrome takes one step per event too (`WebContentsImpl::HandleWheelEvent`).
 * - Blink divides both deltas by `devicePixelRatio`, the zoom of the page in it, and multiplies them by the screen's scale before unless the wheel scrolls by pages (`wheel_event.cc`, `blink_event_util.cc`).
 * - A pinch on a touchpad comes as Ctrl+wheel with a full notch in every small event (`touchpad_pinch_event_queue.cc`), so what it scrolls limits it.
 */
function notchesOf(e: WheelEvent): number {
  const byPixel = e.deltaMode === WheelEvent.DOM_DELTA_PIXEL
  // lib.dom does not know it.
  const { wheelDeltaY } = e as WheelEvent & { wheelDeltaY: number }
  const turned = (wheelDeltaY * (byPixel ? windowZoom() : window.devicePixelRatio)) / NOTCH
  const scrolled = byPixel ? (Math.abs(e.deltaY) * windowZoom()) / LINE_PX : 1
  return Math.sign(turned) * Math.min(1, Math.abs(turned), scrolled)
}

/** Whether a turn of the wheel is this window's zoom, for `onWheel` and for one who only watches (the zoom box). A turn that is may still be less than a step, or at the limit. */
export function isZoomTurn(e: WheelEvent): boolean {
  return e.ctrlKey && !modalOpen() && !(e.target instanceof Element && e.target.closest('[data-reference-graph]') !== null)
}

/** Returns = disposer. */
export function installZoomWheel(): () => void {
  /** What small events added up to since the last step. */
  let part = 0
  /** Steps not run yet, in = positive. */
  let waiting = 0
  let running = false

  // One call at a time: every step sizes the shown terminals anew. Turns in both directions meanwhile cancel out.
  const run = async (): Promise<void> => {
    if (running) return
    running = true
    while (waiting !== 0) {
      const step = Math.sign(waiting)
      waiting -= step
      const changed = await zoomBy(step)
      // At the limit, or refused: the rest of the same turn would end the same.
      if (!changed && Math.sign(waiting) === step) waiting = 0
    }
    running = false
  }

  const onWheel = (e: WheelEvent): void => {
    if (!isZoomTurn(e)) return
    e.preventDefault()
    // Not `stopImmediatePropagation`: the zoom box listens on the window too.
    e.stopPropagation()
    const notches = notchesOf(e)
    // About a notch is a notch: the page can still count by the zoom before the last step.
    part = Math.abs(notches) >= 0.5 ? Math.sign(notches) : part + notches
    const steps = Math.round(part)
    if (steps === 0) return
    part -= steps
    waiting += steps
    void run()
  }

  // Not passive: a wheel listener of the window is by default, and could not prevent anything then.
  window.addEventListener('wheel', onWheel, { capture: true, passive: false })
  return () => {
    window.removeEventListener('wheel', onWheel, { capture: true })
    waiting = 0
  }
}

/** Whether it changed the zoom. A failure shows as a click's. */
async function zoomBy(step: number): Promise<boolean> {
  const id = step > 0 ? 'window.zoomIn' : 'window.zoomOut'
  try {
    return ((await runAsHuman(id)) as WindowZoom).changed
  } catch (err) {
    reportClickFailure(id, err)
    return false
  }
}
