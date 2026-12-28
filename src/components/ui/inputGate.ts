// ADR-0547 · ui-rules R24: the one input gate of the app — a press meant for something else never answers a question. Used by `Modal` only.
// ★The second★ (MODAL_GUARD_MS): for a question that came up by itself, for a dialog that comes right after or over another one (told by the
//   modal stack as the dialog registers — no caller says it, so none can forget, and two dialogs mounted in one commit are told apart), and for
//   a new `questionKey` in a dialog that stays mounted. Meanwhile no click in the box and no Enter, Space or Esc does anything.
//   ★It counts only the time the question could be read★: on top of the modals, and between two answers of the shell that the window is on the
//   screen (`windowShown.ts`) — so it always ends on such an answer, never on an older one; a gap in the asking counts for little (STEP_MS). Covered or minimized, the count stands still;
//   it never starts over for the same question — not on focus, scroll, resize or layout.
// ★A press works only if it began here, after the second★: a click needs a pointerdown the gate let through — the pointerdown, not the mousedown:
//   for a touch Chromium sends that only as the finger lifts — and a held key's repeats need a first keydown it let through. A click no
//   pointer made (`detail` 0: the keyboard, a script, a screen reader) goes by the second alone.
// ★The later clicks of a multi-click (`detail` > 1) are refused until a press of its own begins★ — in every dialog, also one the person opened:
//   the second half of the double click that opened it, or that closed the one above it, must not land here. A dialog on top again has no
//   other hold.
// Whether it holds is asked at the event (`holding`), whatever the last render shows; `held` is the look.

import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
  type SyntheticEvent,
} from 'react'

import { isTopModal, subscribeModals } from './modalStack'
import { watchWindow } from './windowShown'

/** How long a question that appeared refuses presses — Firefox's `security.dialog_enable_delay` (ADR-0484). */
export const MODAL_GUARD_MS = 1000

/** The longest the shell is not asked while the second counts, and while it waits for the window. */
const ASK_MS = { counting: 250, waiting: 500 }

/** The most one answer adds: a longer gap is a page that was blocked or a PC that slept, when nobody could read the question. */
const STEP_MS = 2 * ASK_MS.counting

/** The keys that answer a dialog. */
const ANSWER_KEYS = new Set(['Enter', ' ', 'Escape'])

/** A field Space types into. */
const TEXT_ENTRY = 'textarea, input:not([type="checkbox"], [type="radio"], [type="button"], [type="submit"])'

function refuse(e: SyntheticEvent): void {
  e.preventDefault()
  e.stopPropagation()
}

export interface InputGate {
  /** The second runs, or waits to run — for the look (`PressHoldContext`). */
  held: boolean
  /** Whether it refuses a press at this moment, whatever the last render shows. */
  holding: () => boolean
  /** Counts the questions: moves when `questionKey` does. */
  question: number
  /** The dialog is on the modal stack; `sinceOther` = how long ago (ms) another modal of this window was open, 0 = one is. */
  registered: (sinceOther: number) => void
  /** The dialog is on top again: the modal above it closed. */
  resurfaced: () => void
  /** For the dialog box. */
  handlers: {
    onPointerDownCapture: (e: PointerEvent) => void
    onPointerCancelCapture: (e: PointerEvent) => void
    onMouseDownCapture: (e: MouseEvent) => void
    onClickCapture: (e: MouseEvent) => void
    onKeyDownCapture: (e: KeyboardEvent) => void
    onKeyUpCapture: (e: KeyboardEvent) => void
  }
}

export function useInputGate({
  overlay,
  box,
  appearedByItself,
  questionKey,
}: {
  overlay: RefObject<HTMLElement | null>
  box: RefObject<HTMLElement | null>
  /** Read when the dialog mounts. */
  appearedByItself: boolean
  questionKey: string | number | undefined
}): InputGate {
  const [question, setQuestion] = useState({ key: questionKey, nth: 0, waits: appearedByItself })
  // During render, so the very commit that shows a new question holds it.
  if (question.key !== questionKey) setQuestion({ key: questionKey, nth: question.nth + 1, waits: true })
  const { nth, waits } = question
  const [released, setReleased] = useState(-1)
  const held = waits && released !== nth
  const onTop = useSyncExternalStore(subscribeModals, () => isTopModal(overlay.current))

  /** What is left of the question's second; `since` = up to when the window is known to be shown and that time is counted, `null` = not known. */
  const second = useRef<{ nth: number; left: number; since: number | null } | null>(null)
  /** Asks whether the window is shown, while the second counts. */
  const ask = useRef<(() => void) | null>(null)
  /**
   * What began here with the gate open: the last press of each pointer, by its id (`last` = the latest one), and the answering keys now down.
   * `ownPress` = the first press of the latest multi-click began here with the gate open too, so its later clicks are the dialog's own.
   */
  const began = useRef({ presses: new Map<number, boolean>(), last: -1, keys: new Set<string>(), ownPress: false })
  const forget = () => {
    const b = began.current
    b.presses.clear()
    b.keys.clear()
    b.ownPress = false
  }

  useLayoutEffect(() => {
    if (!held) return
    if (second.current?.nth !== nth) {
      second.current = { nth, left: MODAL_GUARD_MS, since: null }
      forget()
    }
    if (!onTop) return
    const now = second.current
    let timer: ReturnType<typeof setTimeout>
    const watch = watchWindow((shown, asked, answered) => {
      if (now.left <= 0) return
      if (!shown) now.since = null
      else if (now.since === null) now.since = answered
      else if (asked > now.since) {
        now.left -= Math.min(asked - now.since, STEP_MS)
        now.since = asked
      }
      if (now.left <= 0) setReleased(nth)
      else plan()
    })
    const plan = () => {
      clearTimeout(timer)
      timer = setTimeout(tick, now.since === null ? ASK_MS.waiting : Math.min(ASK_MS.counting, now.left))
    }
    const tick = () => {
      // Planned first: an answer that never comes must not end the asking.
      plan()
      watch.ask()
    }
    ask.current = watch.ask
    tick()
    return () => {
      // Without a shell the answer comes at once, and the time up to now counts.
      watch.ask()
      watch.stop()
      clearTimeout(timer)
      ask.current = null
      now.since = null
    }
  }, [held, nth, onTop])

  const holding = () => {
    ask.current?.()
    return second.current !== null && second.current.left > 0
  }
  /** `registered` was called. */
  const known = useRef(false)
  /** The dialog was on top once a commit was done. */
  const seen = useRef(false)
  useEffect(() => {
    if (isTopModal(overlay.current)) seen.current = true
  })

  // A portal's events follow the React tree, so a modal rendered as a child of this one passes through here too.
  const inBox = (e: SyntheticEvent) => box.current?.contains(e.target as Node) === true
  const types = (e: KeyboardEvent) => e.key === ' ' && (e.target as Element).matches(TEXT_ENTRY)

  return {
    held,
    holding,
    question: nth,
    registered: sinceOther => {
      // Once: Strict Mode registers the same dialog again.
      if (known.current) return
      known.current = true
      if (sinceOther < MODAL_GUARD_MS) setQuestion(q => ({ ...q, waits: true }))
    },
    resurfaced: () => {
      forget()
      // Covered since the commit that mounted it: nobody has seen it, and it now comes right after the other.
      if (seen.current) return
      seen.current = true
      setQuestion(q => ({ ...q, nth: q.nth + 1, waits: true }))
    },
    handlers: {
      onPointerDownCapture: e => {
        if (!inBox(e)) return
        const b = began.current
        b.last = e.pointerId
        b.presses.set(e.pointerId, !holding())
      },
      // The browser took the press over (a touch that scrolls).
      onPointerCancelCapture: e => began.current.presses.delete(e.pointerId),
      onMouseDownCapture: e => {
        const b = began.current
        // A first press on a popup of the dialog is outside the box: its later clicks can land on the dialog, once the popup closed.
        if (e.detail <= 1) b.ownPress = inBox(e) && b.presses.get(b.last) === true
      },
      onClickCapture: e => {
        if (!inBox(e)) return
        const { presses, last, ownPress } = began.current
        // A click carries the id of its pointer; the one a label passes on to its field may not.
        const { pointerId = last } = e.nativeEvent as Partial<globalThis.PointerEvent>
        const mine = presses.get(presses.has(pointerId) ? pointerId : last) === true && (ownPress || e.detail <= 1)
        if (holding() || (e.detail > 0 && !mine)) refuse(e)
      },
      onKeyDownCapture: e => {
        if (!ANSWER_KEYS.has(e.key) || !inBox(e) || types(e)) return
        const { keys } = began.current
        if (holding() || (e.repeat && !keys.has(e.key))) refuse(e)
        else keys.add(e.key)
      },
      // A button is pressed by the release of Space.
      onKeyUpCapture: e => {
        if (!ANSWER_KEYS.has(e.key)) return
        const mine = began.current.keys.delete(e.key)
        if (!mine && e.key === ' ' && inBox(e) && !types(e)) refuse(e)
      },
    },
  }
}
