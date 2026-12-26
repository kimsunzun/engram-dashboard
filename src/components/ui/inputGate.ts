// ADR-0547 · ui-rules R24: the one input gate of the app — a press meant for something else never answers a question. Used by `Modal` only.
// ★The second★ (MODAL_GUARD_MS): for a question that came up by itself, for a dialog that comes right after or over another one (found by the
//   modal stack, `followsModal` — no caller says it, so none can forget), and for a new `questionKey` in a dialog that stays mounted.
//   Meanwhile no click in the box and no Enter, Space or Esc does anything.
//   ★It counts only the time the question could be read★: on top of the modals and the window on the screen (`windowShown.ts`). Covered or
//   minimized, the count stands still; it never starts over for the same question — not on focus, scroll, resize or layout.
// ★A press works only if it began here, after the second★: the click needs a mousedown the gate let through, and a held key's repeats a first
//   keydown it let through. So a press or key held down since before does nothing when it is released or repeats later. A click without a
//   mousedown (`detail` 0: the keyboard, a script, a screen reader) goes by the second alone.
// ★On top again★ (the modal above closed) there is no second; only the later clicks of a multi-click (`detail` > 1) are refused, until a press
//   of its own begins — the second half of a double click on the upper dialog must not land here.
// The time is read at the event (`holding`), so the boundary decides whatever the last render shows; `held` is the look.

import {
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
  type SyntheticEvent,
} from 'react'

import { followsModal, isTopModal, subscribeModals } from './modalStack'
import { useWindowShown } from './windowShown'

/** How long a question that appeared refuses presses — Firefox's `security.dialog_enable_delay` (ADR-0484). */
export const MODAL_GUARD_MS = 1000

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
  /** Counts the questions: moves when `questionKey` does. */
  question: number
  /** The dialog is on top again: the modal above it closed. */
  resurfaced: () => void
  /** For the dialog box. */
  handlers: {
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
  const [question, setQuestion] = useState(() => ({ key: questionKey, nth: 0, waits: appearedByItself || followsModal(MODAL_GUARD_MS) }))
  // During render, so the very commit that shows a new question holds it.
  if (question.key !== questionKey) setQuestion({ key: questionKey, nth: question.nth + 1, waits: true })
  const { nth, waits } = question
  const [released, setReleased] = useState(-1)
  const held = waits && released !== nth
  const onTop = useSyncExternalStore(subscribeModals, () => isTopModal(overlay.current))
  const shown = useWindowShown(held)
  const counts = onTop && shown

  /** What is left of the question's second; `since` = when it started to count (`performance.now()`), `null` while it stands still. */
  const second = useRef<{ nth: number; left: number; since: number | null } | null>(null)
  /** What began here with the gate open: the last mousedown, and the answering keys now down. */
  const began = useRef({ mouse: false, keys: new Set<string>(), afterAnother: false })
  const forget = () => {
    began.current.mouse = false
    began.current.keys.clear()
  }

  useLayoutEffect(() => {
    if (!held) return
    if (second.current?.nth !== nth) {
      second.current = { nth, left: MODAL_GUARD_MS, since: null }
      forget()
    }
    if (!counts) return
    const now = second.current
    now.since = performance.now()
    const timer = setTimeout(() => {
      now.left = 0
      setReleased(nth)
    }, now.left)
    return () => {
      clearTimeout(timer)
      now.left -= performance.now() - (now.since ?? 0)
      now.since = null
    }
  }, [held, nth, counts])

  const holding = () => {
    const now = second.current
    return now !== null && now.left - (now.since === null ? 0 : performance.now() - now.since) > 0
  }
  // A portal's events follow the React tree, so a modal rendered as a child of this one passes through here too.
  const inBox = (e: SyntheticEvent) => box.current?.contains(e.target as Node) === true
  const types = (e: KeyboardEvent) => e.key === ' ' && (e.target as Element).matches(TEXT_ENTRY)

  return {
    held,
    question: nth,
    resurfaced: () => {
      forget()
      began.current.afterAnother = true
    },
    handlers: {
      onMouseDownCapture: e => {
        if (!inBox(e)) return
        const b = began.current
        if (e.detail <= 1) b.afterAnother = false
        b.mouse = !holding() && !b.afterAnother
      },
      onClickCapture: e => {
        if (inBox(e) && (holding() || (e.detail > 0 && !began.current.mouse))) refuse(e)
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
