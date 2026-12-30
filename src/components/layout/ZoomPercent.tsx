// The box after a person's zoom, "120%" [-] [+] [Reset], for a moment at the window's top right, under the notices. Once per window (`App`).
// - ★It is in nobody's way★: it takes no focus, not from a press on it either, and is no popup of the keymap, so a terminal goes on getting the keys, Esc
//   too. A press beside it and typing close it and go where they were meant for.
// - ★It has one size in window px at every zoom, and [+] is under the pointer for the next press★: it scales itself against the page, and from the moment the
//   pointer is on it keeps its place on the screen (`held`). Until then, and again once a key or the wheel zooms with the pointer elsewhere, it goes down as the
//   title row and the notices grow with the zoom: a pointer on its way to a ✕ must not land on the box, which would then stay there.
// - ★Its number is the zoom the window has★, whoever changed it, and each change starts its time again; only a person's own change brings it up.
// ADR-0589
// ADR-0595
// ADR-0596

import { Minus, Plus } from 'lucide-react'
import { useEffect, useLayoutEffect, useReducer, useRef, useState, useSyncExternalStore } from 'react'

import { settingsClient } from '../../api/settingsClient'
import { fireAndForget } from '../../commands/dispatch'
import { commandOfKey } from '../../commands/keybindings'
import { LARGEST_ZOOM, SMALLEST_ZOOM } from '../../commands/zoomSteps'
import { isZoomTurn } from '../../commands/zoomWheel'
import { t } from '../../i18n'
import { isTypingTarget } from '../../keymap/areas'
import { isBareModifier } from '../../keymap/keyEvent'
import { useZoomPercentStore } from '../../store/zoomPercentStore'
import { Button, IconButton } from '../ui/Button'
import { LAYER } from '../ui/layers'
import { PopupFrame } from '../ui/PopupSurface'
import { windowFrame, windowZoom } from './dock/windowFrame'
import { belowNotices } from './noticeLayer'
import { ZOOM_BOX, ZOOM_BOX_EDGE, zoomBoxPlace } from './zoomBoxPlace'

/** Chrome `zoom_bubble_view.cc`, `kBubbleCloseDelayDefault` and, once one of its buttons was pressed, `kBubbleCloseDelayLong`. */
const SHOWN_MS = 1500
const SHOWN_AFTER_PRESS_MS = 5000

export function ZoomPercent() {
  const shown = useZoomPercentStore(s => s.shown)
  return (
    // The empty box stays: a screen reader announces what comes into a live region that is there already. Not atomic: a new number is read without the buttons.
    <div role="status" aria-atomic={false}>
      {shown !== null && <Box shown={shown} />}
    </div>
  )
}

/** Where this window stands on the screen. Window px at every zoom (measured, ADR-0578). */
const windowOrigin = (): { x: number; y: number } => ({ x: window.screenX, y: window.screenY })

function Box({ shown }: { shown: object }) {
  const hide = useZoomPercentStore(s => s.hide)
  const box = useRef<HTMLDivElement>(null)
  const zoom = useSyncExternalStore(windowFrame.subscribe, windowZoom)
  const defaultZoom = useSyncExternalStore(settingsClient.subscribe, () => settingsClient.get('zoom.default') ?? '100')
  const [, onWindowResize] = useReducer((n: number) => n + 1, 0)
  // Its place on the screen, in window px, from when the pointer comes onto the box until `onZoomBeside`; else `null`. A larger zoom raises the window's
  //   minimum size (`minSizeReport.ts`): the shell widens the window, and at an edge of the screen moves it too, a settings window also upwards (`fit_min_width`,
  //   `fit_settings_min` of `landing.rs`).
  const [held, setHeld] = useState<{ x: number; y: number } | null>(null)
  const [origin, setOrigin] = useState(windowOrigin)
  const [pointed, setPointed] = useState(false)
  const [time, setTime] = useState(SHOWN_MS)
  const percent = Math.round(zoom * 100)
  const holds = held !== null

  // Clear of the ✕ of every band, measured at each render while the place is not held. `zoomBoxPlace` divides by the same `zoom`, so the measured part
  //   comes out as the page px it was read in: right for the page as it is laid out now, also when `window:frame` is not here yet. A layout that comes after the render
  //   is told by the resize below. A band that comes or goes between two renders is not followed: nothing tells the box of it.
  const place = holds ? zoomBoxPlace(held.y - origin.y, held.x - origin.x, zoom) : zoomBoxPlace(belowNotices() * zoom + ZOOM_BOX_EDGE, null, zoom)

  // A zoom changes the page's width and with it how the bands wrap, and full screen hides the title row (`TitleRow` sends the event then).
  useLayoutEffect(() => {
    if (holds) return
    window.addEventListener('resize', onWindowResize)
    return () => window.removeEventListener('resize', onWindowResize)
  }, [holds])

  useEffect(() => {
    if (pointed) return
    const timer = setTimeout(hide, time)
    return () => clearTimeout(timer)
  }, [shown, percent, pointed, time, hide])

  // The page is not told of a move of its window, and the shell moves first and sizes after (`move_steps`), so no event says that the new place can be read. Hence each
  //   frame while the place is held, a few seconds: whenever the move comes, the next frame has it.
  useEffect(() => {
    if (!holds) return
    let frame = 0
    const read = (): void => {
      const now = windowOrigin()
      setOrigin(before => (before.x === now.x && before.y === now.y ? before : now))
      frame = requestAnimationFrame(read)
    }
    read()
    return () => cancelAnimationFrame(frame)
  }, [holds])

  useEffect(() => {
    const onPress = (e: PointerEvent): void => {
      if (!box.current?.contains(e.target as Node)) hide()
    }
    // ★A zoom from elsewhere ends the hold; a leave of the pointer or a button of the box never does★: the browser sends a leave to a resting pointer when a press of
    //   [+] draws the box beside it for a moment, and a finger is off the box between two presses.
    const onZoomBeside = (): void => {
      if (!pointed) setHeld(null)
    }
    const onWheel = (e: WheelEvent): void => {
      if (isZoomTurn(e)) onZoomBeside()
    }
    // As Chrome (`WebContentMouseHandler::OnEvent`): Esc anywhere, any other key where it is typed.
    const onKey = (e: KeyboardEvent): void => {
      if (commandOfKey(e)?.startsWith('window.zoom')) onZoomBeside()
      else if (!isBareModifier(e.key) && (e.key === 'Escape' || isTypingTarget(e.target instanceof Element ? e.target : null))) hide()
    }
    window.addEventListener('pointerdown', onPress, true)
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('wheel', onWheel, { capture: true, passive: true })
    return () => {
      window.removeEventListener('pointerdown', onPress, true)
      window.removeEventListener('keydown', onKey, true)
      window.removeEventListener('wheel', onWheel, true)
    }
  }, [hide, pointed])

  const press = (command: string) => () => {
    setTime(SHOWN_AFTER_PRESS_MS)
    fireAndForget(command)
  }

  return (
    <div
      ref={box}
      className="fixed"
      style={{
        ...place,
        fontFamily: 'var(--font-ui)',
        zIndex: LAYER.zoomPercent,
      }}
      // Keeps the focus where it is.
      onMouseDown={e => e.preventDefault()}
      onPointerEnter={e => {
        setPointed(true)
        if (held !== null) return
        const at = e.currentTarget.getBoundingClientRect()
        const from = windowOrigin()
        setOrigin(from)
        setHeld({ x: from.x + at.left * windowZoom(), y: from.y + at.top * windowZoom() })
      }}
      onPointerLeave={() => setPointed(false)}
    >
      <PopupFrame className="flex items-center gap-1 p-1.5" style={{ width: ZOOM_BOX.width, zoom: 1 / zoom }}>
        {/* One text, so that a change is read whole. */}
        <span className="flex-1 text-center text-[13px] leading-5 font-medium tabular-nums">{`${percent}%`}</span>
        <IconButton small tabIndex={-1} label={t('window.zoomOut')} disabled={percent <= SMALLEST_ZOOM} onClick={press('window.zoomOut')}>
          <Minus aria-hidden="true" />
        </IconButton>
        <IconButton small tabIndex={-1} label={t('window.zoomIn')} disabled={percent >= LARGEST_ZOOM} onClick={press('window.zoomIn')}>
          <Plus aria-hidden="true" />
        </IconButton>
        <Button small tabIndex={-1} disabled={String(percent) === defaultZoom} onClick={press('window.zoomReset')}>
          {t('window.zoomResetButton')}
        </Button>
      </PopupFrame>
    </div>
  )
}
