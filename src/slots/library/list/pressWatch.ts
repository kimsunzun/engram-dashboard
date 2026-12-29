// The press of the pointer under way in this window, for what must not happen in the middle of one: a dialog that comes up or rows that move between
//   the button going down and its click take that click away from what was pressed.
// A press lasts from the pointer going down to its click; where none comes (another button, a scroll bar, a drag), to its release, cancel or drop.
// ★Its end is told in a task of its own★ (`setTimeout` 0 — an order, not a delay): release, click and context menu are one task of the browser, so then
//   the click has run and what it opened is open. A microtask would run between two listeners of one event.
// ★A finger's tap can be two presses★: its focus change and its click come as mouse events, in a later task than the finger's release.

export interface PressHandlers {
  /** `mousedown` for the second part of a finger's tap, else `pointerdown`. */
  onStart(e: MouseEvent): void
  /** Its click, before anything it was made on hears it. */
  onClick(): void
  onEnd(): void
}

export interface PressWatch {
  /** Once no press is under way; at once when none is. */
  idle(): Promise<void>
  stop(): void
}

export function watchPresses({ onStart, onClick, onEnd }: PressHandlers): PressWatch {
  let press: { dragging: boolean } | null = null
  let waiting: (() => void)[] = []
  const letGo = () => {
    press = null
    const resolved = waiting
    waiting = []
    for (const resolve of resolved) resolve()
  }
  const end = (ended: typeof press) => {
    if (press === null || press !== ended) return
    onEnd()
    letGo()
  }
  const endSoon = () => {
    const ended = press
    if (ended !== null) setTimeout(() => end(ended), 0)
  }
  const on: { [K in keyof WindowEventMap]?: (e: WindowEventMap[K]) => void } = {
    pointerdown: e => {
      // Its end was missed.
      end(press)
      press = { dragging: false }
      onStart(e)
    },
    mousedown: e => {
      if (press !== null) return
      press = { dragging: false }
      onStart(e)
    },
    click: () => {
      if (press === null) return
      onClick()
      endSoon()
    },
    pointerup: endSoon,
    // A drag cancels the pointer as it starts.
    dragstart: () => {
      if (press !== null) press.dragging = true
    },
    pointercancel: () => {
      if (press?.dragging !== true) endSoon()
    },
    dragend: endSoon,
    // The system took the release (a window moved by its title row).
    pointermove: e => {
      if (e.pointerType !== 'touch' && e.buttons === 0) end(press)
    },
  }
  const listeners = Object.entries(on) as [string, EventListener][]
  for (const [type, listener] of listeners) window.addEventListener(type, listener, true)
  return {
    idle: async () => {
      while (press !== null) await new Promise<void>(resolve => waiting.push(resolve))
    },
    stop: () => {
      for (const [type, listener] of listeners) window.removeEventListener(type, listener, true)
      letGo()
    },
  }
}

/** Whether `e` is on a scroll bar of the element it is told on. */
export function onScrollbar(e: MouseEvent): boolean {
  const el = e.target
  if (!(el instanceof HTMLElement)) return false
  const scrolls = (overflow: string) => overflow === 'auto' || overflow === 'scroll'
  const { overflowX, overflowY } = getComputedStyle(el)
  const { left, top } = el.getBoundingClientRect()
  return (
    (scrolls(overflowY) && el.offsetWidth > el.clientWidth && e.clientX - left - el.clientLeft >= el.clientWidth) ||
    (scrolls(overflowX) && el.offsetHeight > el.clientHeight && e.clientY - top - el.clientTop >= el.clientHeight)
  )
}
