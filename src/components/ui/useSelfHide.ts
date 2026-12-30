// A notice that goes by itself: its time runs only while the window is in front and neither the pointer nor the focus is on it, and starts again in full
//   after that (VS Code `notificationsToasts.ts`). How long it stays and what its going means are the notice's.

import { useEffect, useRef, useState, type RefObject } from 'react'

function windowInFront(): boolean {
  return document.visibilityState === 'visible' && document.hasFocus()
}

/** Whether this window is the one in front. A minimized WebView2 window can still report `visibilityState` 'visible' (tauri-apps/tauri#10592), so its focus counts too. */
export function useWindowInFront(): boolean {
  const [inFront, setInFront] = useState(windowInFront)
  useEffect(() => {
    const blur = () => setInFront(false)
    const update = () => setInFront(windowInFront())
    // It can have changed since the render.
    update()
    window.addEventListener('blur', blur)
    window.addEventListener('focus', update)
    document.addEventListener('visibilitychange', update)
    return () => {
      window.removeEventListener('blur', blur)
      window.removeEventListener('focus', update)
      document.removeEventListener('visibilitychange', update)
    }
  }, [])
  return inFront
}

export interface SelfHideOptions {
  /** The time in ms; `undefined` = it does not go by itself. */
  after: number | undefined
  /** Something else keeps it now. */
  held?: boolean
  /** Another value starts the time again. */
  restart?: unknown
  /** The time is over. */
  hide: () => void
}

/** Runs the time of the notice whose outermost element is `root`, which takes the handlers returned. */
export function useSelfHide(root: RefObject<HTMLElement | null>, { after, held = false, restart, hide }: SelfHideOptions) {
  const inFront = useWindowInFront()
  const [hovered, setHovered] = useState(false)
  const [focusInside, setFocusInside] = useState(false)
  /** Counts the times the focus left — each one starts the time again. */
  const [focusLeft, setFocusLeft] = useState(0)
  const latest = useRef(hide)
  useEffect(() => {
    latest.current = hide
  })
  const waits = after === undefined || held || !inFront || hovered || focusInside
  useEffect(() => {
    if (waits) return
    const timer = setTimeout(() => {
      // React drops the focus event of a focus moved during its commit, so `focusInside` can miss it: the focus is checked again before the notice goes.
      if (root.current?.contains(document.activeElement)) setFocusInside(true)
      else latest.current()
    }, after)
    return () => clearTimeout(timer)
  }, [waits, after, restart, focusLeft, root])
  return {
    onMouseEnter: () => setHovered(true),
    onMouseLeave: () => setHovered(false),
    onFocus: () => setFocusInside(true),
    // Focus inside = where the document's focus is, not the last blur: the window losing the focus blurs the element but keeps it the document's active element.
    //   The check waits for the blur to finish moving the focus. A focus that leaves counts even when `focusInside` never saw it arrive (moved during a commit).
    onBlur: () =>
      queueMicrotask(() => {
        const inside = root.current?.contains(document.activeElement) ?? false
        setFocusInside(inside)
        if (!inside) setFocusLeft(n => n + 1)
      }),
  }
}
