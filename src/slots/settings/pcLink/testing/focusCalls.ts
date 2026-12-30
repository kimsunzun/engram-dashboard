import { vi } from 'vitest'

/** The arguments of each `focus()` that `run` brings about: jsdom scrolls nothing, so a test can only see whether the call would. */
export function focusCalls(run: () => void): unknown[][] {
  const focus = vi.spyOn(HTMLElement.prototype, 'focus')
  try {
    run()
    return [...focus.mock.calls]
  } finally {
    focus.mockRestore()
  }
}
/** One hand-over of the focus that leaves the page where it is. */
export const WITHOUT_SCROLL = [[{ preventScroll: true }]]
