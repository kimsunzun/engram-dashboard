import { act, fireEvent } from '@testing-library/react'

/** A mouse press on `el` as a browser sends it. */
export function pressButton(el: HTMLElement): void {
  fireEvent.pointerDown(el)
  // The focus is the default action of the mouse button going down.
  if (fireEvent.mouseDown(el)) act(() => el.focus())
  fireEvent.click(el, { detail: 1 })
}
