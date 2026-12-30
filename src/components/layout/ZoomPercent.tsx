// The box after a person's zoom, "120%" [-] [+] [Reset], for a moment at the window's top right. Once per window (`App`).
// - ★It is in nobody's way★: it takes no focus, not from a press on it either, and is no popup of the keymap, so a terminal goes on getting the keys, Esc
//   too. A press beside it and typing close it and go where they were meant for.
// - ★It has one size and one place in window px at every zoom★: it scales itself against the page, and stays where it came up although the title row grows
//   above it, so that [+] is under the pointer for the next press.
// ADR-0589
// ADR-0595

import { Minus, Plus } from 'lucide-react'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'

import { settingsClient } from '../../api/settingsClient'
import { fireAndForget } from '../../commands/dispatch'
import { commandOfKey } from '../../commands/keybindings'
import { t } from '../../i18n'
import { isTypingTarget } from '../../keymap/areas'
import { isBareModifier } from '../../keymap/keyEvent'
import { useZoomPercentStore } from '../../store/zoomPercentStore'
import { Button, IconButton } from '../ui/Button'
import { LAYER } from '../ui/layers'
import { belowTitleRow } from '../ui/modalStack'
import { PopupFrame } from '../ui/PopupSurface'
import { windowFrame, windowZoom } from './dock/windowFrame'

/** Chrome `zoom_bubble_view.cc`, `kBubbleCloseDelayDefault` and, once one of its buttons was pressed, `kBubbleCloseDelayLong`. */
const SHOWN_MS = 1500
const SHOWN_AFTER_PRESS_MS = 5000

/** The ends of the zoom steps in percent (`src-tauri/src/layout/zoom.rs`). */
const SMALLEST = 58
const LARGEST = 299

// Window px.
/** From the window's right edge and from the title row (Chrome without its tool bar, for the side). */
const EDGE = 20
/** One width for every number and language. */
const WIDTH = 176
/** The box's height and 4 px under it: in a window too low for `EDGE` the box stands higher, over the title row if need be, so it is never cut off. */
const ROOM = 42

export function ZoomPercent() {
  const shown = useZoomPercentStore(s => s.shown)
  return (
    // The empty box stays: a screen reader announces what comes into a live region that is there already. Not atomic: a new number is read without the buttons.
    <div role="status" aria-atomic={false}>
      {shown !== null && <Box shown={shown} />}
    </div>
  )
}

function Box({ shown }: { shown: object }) {
  const hide = useZoomPercentStore(s => s.hide)
  const box = useRef<HTMLDivElement>(null)
  const zoom = useSyncExternalStore(windowFrame.subscribe, windowZoom)
  const defaultZoom = useSyncExternalStore(settingsClient.subscribe, () => settingsClient.get('zoom.default') ?? '100')
  const [top] = useState(() => belowTitleRow().top * windowZoom() + EDGE)
  const [pointed, setPointed] = useState(false)
  const [time, setTime] = useState(SHOWN_MS)
  const percent = Math.round(zoom * 100)
  /** Window px as the page writes them. */
  const px = (length: number): string => `${length / zoom}px`

  useEffect(() => {
    if (pointed) return
    const timer = setTimeout(hide, time)
    return () => clearTimeout(timer)
  }, [shown, pointed, time, hide])

  useEffect(() => {
    const onPress = (e: PointerEvent): void => {
      if (!box.current?.contains(e.target as Node)) hide()
    }
    // As Chrome (`WebContentMouseHandler::OnEvent`): Esc anywhere, any other key where it is typed.
    const onKey = (e: KeyboardEvent): void => {
      if (isBareModifier(e.key) || (e.key !== 'Escape' && !isTypingTarget(e.target instanceof Element ? e.target : null))) return
      if (!commandOfKey(e)?.startsWith('window.zoom')) hide()
    }
    window.addEventListener('pointerdown', onPress, true)
    window.addEventListener('keydown', onKey, true)
    return () => {
      window.removeEventListener('pointerdown', onPress, true)
      window.removeEventListener('keydown', onKey, true)
    }
  }, [hide])

  const press = (command: string) => () => {
    setTime(SHOWN_AFTER_PRESS_MS)
    fireAndForget(command)
  }

  return (
    <div
      ref={box}
      className="fixed"
      style={{
        fontFamily: 'var(--font-ui)',
        top: `clamp(0px, ${px(top)}, 100vh - ${px(ROOM)})`,
        right: `clamp(0px, ${px(EDGE)}, 100vw - ${px(WIDTH)})`,
        zIndex: LAYER.zoomPercent,
      }}
      // Keeps the focus where it is.
      onMouseDown={e => e.preventDefault()}
      onPointerEnter={() => setPointed(true)}
      onPointerLeave={() => setPointed(false)}
    >
      <PopupFrame className="flex items-center gap-1 p-1.5" style={{ width: WIDTH, zoom: 1 / zoom }}>
        {/* One text, so that a change is read whole. */}
        <span className="flex-1 text-center text-[13px] leading-5 font-medium tabular-nums">{`${percent}%`}</span>
        <IconButton small tabIndex={-1} label={t('window.zoomOut')} disabled={percent <= SMALLEST} onClick={press('window.zoomOut')}>
          <Minus aria-hidden="true" />
        </IconButton>
        <IconButton small tabIndex={-1} label={t('window.zoomIn')} disabled={percent >= LARGEST} onClick={press('window.zoomIn')}>
          <Plus aria-hidden="true" />
        </IconButton>
        <Button small tabIndex={-1} disabled={String(percent) === defaultZoom} onClick={press('window.zoomReset')}>
          {t('window.zoomResetButton')}
        </Button>
      </PopupFrame>
    </div>
  )
}
