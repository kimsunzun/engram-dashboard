// TRD S21-slot-docking §3-8: this window's window facts (restored inner size · maximized · full screen · frame inset · front window · chrome shape — the last two TRD S26-window-chrome §6-5) — pulled once at mount with `window_frame`, then `window:frame` (pushed by the shell only on change) is received and only the last value held. The source webview uses it at dragstart to compute the original size (R7 · R22), and the title row to draw maximize · dimming · buttons (TRD S26-window-chrome §7 — `subscribe`).
// It is communication outside the drag, so it is received without blocking even during a drag (ADR-0297); the drag reads the value once at dragstart.
// ★Do not compute the frame inset in the web as `outer* − inner*`★ — whether that matches the window frame on WebView2 is untested, so only the shell-computed value is used.

import type { CaptionChrome } from '../../../../src-tauri/bindings/CaptionChrome'
import type { Insets } from '../../../../src-tauri/bindings/Insets'
import type { SizeCss } from '../../../../src-tauri/bindings/SizeCss'
import type { WindowFrame } from '../../../../src-tauri/bindings/WindowFrame'
import { listenThen, readRetried, windowIpc, type ShellIpc } from '../../../api/shellMirror'

export type { WindowFrame }

export const CMD_WINDOW_FRAME = 'window_frame'
export const EVT_WINDOW_FRAME = 'window:frame'

export type WindowFrameIpc = ShellIpc

export interface WindowFrameSource {
  /** The last value received — `null` if not yet received (meanwhile the target treats it as no size · TRD §4-2). The same reference until the next value is received. */
  current(): WindowFrame | null
  /** Called every time `current()` changes (`useSyncExternalStore` style). Return = detach. Receiving is attached separately by `install`. */
  subscribe(listener: () => void): () => void
  /** Pull once after attaching event listening. Return = detach. */
  install(): () => void
}

function finite(x: unknown): x is number {
  return typeof x === 'number' && Number.isFinite(x)
}

function sizeOf(raw: unknown): SizeCss | null | undefined {
  if (raw === null) return null
  if (typeof raw !== 'object') return undefined
  const v = raw as Record<string, unknown>
  return finite(v.w) && finite(v.h) ? { w: v.w, h: v.h } : undefined
}

function insetsOf(raw: unknown): Insets | undefined {
  if (raw === null || typeof raw !== 'object') return undefined
  const v = raw as Record<string, unknown>
  return finite(v.t) && finite(v.r) && finite(v.b) && finite(v.l) ? { t: v.t, r: v.r, b: v.b, l: v.l } : undefined
}

function captionOf(raw: unknown): CaptionChrome | undefined {
  if (raw === null || typeof raw !== 'object') return undefined
  const v = raw as Record<string, unknown>
  return typeof v.buttons === 'boolean' && finite(v.leading_inset) && typeof v.snap_overlay === 'boolean'
    ? { buttons: v.buttons, leading_inset: v.leading_inset, snap_overlay: v.snap_overlay }
    : undefined
}

/** `null` if the shape differs from the contract. */
function frameOf(raw: unknown): WindowFrame | null {
  if (raw === null || typeof raw !== 'object') return null
  const v = raw as Record<string, unknown>
  const restored = sizeOf(v.restored)
  const insets = insetsOf(v.insets)
  const caption = captionOf(v.caption)
  const zoom = v.zoom
  if (
    restored === undefined ||
    insets === undefined ||
    caption === undefined ||
    !finite(zoom) ||
    zoom <= 0 ||
    typeof v.maximized !== 'boolean' ||
    typeof v.fullscreen !== 'boolean' ||
    typeof v.focused !== 'boolean'
  )
    return null
  return { restored, maximized: v.maximized, fullscreen: v.fullscreen, insets, focused: v.focused, caption, zoom }
}

export function createWindowFrame(ipc: WindowFrameIpc): WindowFrameSource {
  let frame: WindowFrame | null = null
  // Number of `window:frame` received — a pull answer is discarded if even one event came after it was issued.
  let pushes = 0
  const listeners = new Set<() => void>()
  const set = (next: WindowFrame): void => {
    frame = next
    listeners.forEach(fn => fn())
  }
  const frameFrom = (raw: unknown, where: string): WindowFrame | null => {
    const next = frameOf(raw)
    if (next === null) console.warn(`[windowFrame] ${where}: shape differs from the contract — dropped:`, raw)
    return next
  }

  return {
    current: () => frame,

    subscribe(listener) {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },

    install: () =>
      listenThen(
        {
          tag: 'windowFrame',
          event: EVT_WINDOW_FRAME,
          listen: ipc.listen,
          onEvent: raw => {
            const next = frameFrom(raw, EVT_WINDOW_FRAME)
            if (next === null) return
            pushes += 1
            set(next)
          },
          deaf: 'this window will not receive window-fact changes',
        },
        (_listening, isCancelled) => {
          const seen = pushes
          return readRetried({
            tag: 'windowFrame',
            cmd: CMD_WINDOW_FRAME,
            read: () => ipc.invoke<unknown>(CMD_WINDOW_FRAME),
            onAnswer: raw => {
              // An event since then carries the last value (the shell pushes on every change), and this answer may be older.
              if (pushes !== seen) return
              const next = frameFrom(raw, CMD_WINDOW_FRAME)
              if (next !== null) set(next)
            },
            unread: `no window fact until the next ${EVT_WINDOW_FRAME}`,
            isCancelled,
          })
        },
      ),
  }
}

/** One per webview. */
export const windowFrame: WindowFrameSource = createWindowFrame(windowIpc)

/**
 * Window pixels per page pixel of this window — 1 until the first window fact. What the page measures of itself (`getBoundingClientRect`, `clientX`, `innerWidth`) is page
 * pixels; the shell takes and gives window pixels only, and so do `window:frame`, `screen.avail*` and another window's drag data. ★Multiply by this where a size or a
 * position leaves the page, and divide what comes from another window★; a value compared only within this window (canvas, bands, ratios) stays as it is.
 */
// ADR-0578
export const windowZoom = (): number => windowFrame.current()?.zoom ?? 1
