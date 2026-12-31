// The box after a person's zoom, "120%" [-] [+] [Reset], for a moment at the window's top right, under the title row. Once per window (`App`).
// - ★It is in nobody's way★: it takes no focus, not from a press on it either, and is no popup of the keymap, so a terminal goes on getting the keys, Esc
//   too. A press beside it and typing close it and go where they were meant for.
// - ★From when it comes up until it goes it keeps its place on the screen and its size in window px★ (`held`), so [+] is under the pointer for the next press:
//   no zoom, no notice, no pointer and no move of the window by the shell takes it along. It may lie over the ✕ of a notice: it goes by itself.
// - ★Its number is the zoom the window has★, whoever changed it, and each change starts its time again; only a person's own change brings it up.
// ADR-0589
// ADR-0595
// ADR-0596
// ADR-0601

import { Minus, Plus } from 'lucide-react'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'

import { settingsClient } from '../../api/settingsClient'
import { fireAndForget } from '../../commands/dispatch'
import { commandOfKey } from '../../commands/keybindings'
import { LARGEST_ZOOM, SMALLEST_ZOOM } from '../../commands/zoomSteps'
import { t } from '../../i18n'
import { isTypingTarget } from '../../keymap/areas'
import { isBareModifier } from '../../keymap/keyEvent'
import { useZoomPercentStore } from '../../store/zoomPercentStore'
import { Button, IconButton } from '../ui/Button'
import { LAYER } from '../ui/layers'
import { belowTitleRow } from '../ui/modalStack'
import { PopupFrame } from '../ui/PopupSurface'
import { windowFrame, windowZoom } from './dock/windowFrame'
import { minWindowSizeSettled } from './titleRow/minSizeReport'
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
  // Its place on the screen, in window px. `null` = not up yet: the zoom that brings it up is under way.
  // ADR-0601
  const [held, setHeld] = useState<{ x: number; y: number } | null>(null)
  const [origin, setOrigin] = useState(windowOrigin)
  const [pointed, setPointed] = useState(false)
  const [time, setTime] = useState(SHOWN_MS)
  const percent = Math.round(zoom * 100)

  useEffect(() => {
    if (pointed) return
    const timer = setTimeout(hide, time)
    return () => clearTimeout(timer)
  }, [shown, percent, pointed, time, hide])

  useEffect(() => {
    let frame = 0
    let gone = false
    // The page is not told of a move of its window. A larger zoom raises the window's minimum size (`minSizeReport.ts`): the shell widens the window, and at an edge of
    //   the screen moves it too, a settings window also upwards (`fit_min_width`, `fit_settings_min` of `landing.rs`); it moves first and sizes after (`move_steps`),
    //   so no event says that the new place can be read. Hence each frame, a few seconds: whenever the move comes, the next frame has it.
    const follow = (): void => {
      const now = windowOrigin()
      setOrigin(before => (before.x === now.x && before.y === now.y ? before : now))
      frame = requestAnimationFrame(follow)
    }
    const comeUp = (): void => {
      const { top, right } = belowTitleRow()
      const { x, y } = windowOrigin()
      setHeld({ x: x + right * windowZoom() - ZOOM_BOX_EDGE - ZOOM_BOX.width, y: y + top * windowZoom() + ZOOM_BOX_EDGE })
      follow()
    }
    // The shell answers the zoom before it widens the window: `window:frame` brings the title row to report the new minimum size, and that report widens. The answer can
    //   also be here before `window:frame`. So twice: the first frame lets that event in, the second has the page as the widened window lays it out.
    const settle = (rounds: number): void =>
      void minWindowSizeSettled().then(() => {
        if (!gone) frame = requestAnimationFrame(rounds > 1 ? () => settle(rounds - 1) : comeUp)
      })
    settle(2)
    return () => {
      gone = true
      cancelAnimationFrame(frame)
    }
  }, [])

  useEffect(() => {
    const onPress = (e: PointerEvent): void => {
      if (!box.current?.contains(e.target as Node)) hide()
    }
    // As Chrome (`WebContentMouseHandler::OnEvent`): Esc anywhere, any other key where it is typed.
    const onKey = (e: KeyboardEvent): void => {
      if (isBareModifier(e.key) || commandOfKey(e)?.startsWith('window.zoom')) return
      if (e.key === 'Escape' || isTypingTarget(e.target instanceof Element ? e.target : null)) hide()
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

  if (held === null) return null
  return (
    <div
      ref={box}
      className="fixed"
      style={{
        ...zoomBoxPlace(held.y - origin.y, held.x - origin.x, zoom),
        fontFamily: 'var(--font-ui)',
        zIndex: LAYER.zoomPercent,
      }}
      // Keeps the focus where it is.
      onMouseDown={e => e.preventDefault()}
      onPointerEnter={() => setPointed(true)}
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
