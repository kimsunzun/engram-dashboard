// nativeScrollActivity — what the "scrolling now" marker comes on for and when it goes, with the delay of the ScrollArea (ADR-0602).
// ★What cannot be measured here★: whether the bar is painted (jsdom computes no scrollbar property) — its CSS is held by index.css.test.ts.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { installNativeScrollActivity, SCROLL_ACTIVE_ATTR } from './nativeScrollActivity'
import { SCROLL_HIDE_DELAY_MS } from './scroll-area'

/** A pane whose bar hides, as it says itself. */
function mountPane(parent: HTMLElement = document.body): HTMLDivElement {
  const pane = document.createElement('div')
  pane.className = 'engram-scrollbar-hides overflow-auto'
  parent.appendChild(pane)
  return pane
}

let dispose: (() => void) | null = null

beforeEach(() => {
  vi.useFakeTimers()
  dispose = installNativeScrollActivity()
})

afterEach(() => {
  dispose?.()
  dispose = null
  vi.useRealTimers()
  document.body.innerHTML = ''
})

describe('installNativeScrollActivity (ADR-0602: a pane shows its bar only while it scrolls)', () => {
  it('the marker attaches only when scrolling — merely having the pointer come up does not attach it', () => {
    const pane = mountPane()

    pane.dispatchEvent(new Event('mouseover', { bubbles: true }))
    pane.dispatchEvent(new Event('mouseenter'))
    pane.dispatchEvent(new Event('pointerover', { bubbles: true }))
    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(false)

    pane.dispatchEvent(new Event('scroll'))
    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(true)
  })

  it('after the last scroll it stays for the same delay as the seam and then drops', () => {
    const pane = mountPane()
    pane.dispatchEvent(new Event('scroll'))

    vi.advanceTimersByTime(SCROLL_HIDE_DELAY_MS - 1)
    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(true)

    vi.advanceTimersByTime(1)
    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(false)
  })

  it('while scrolling continues hiding is postponed (prevents flicker during continuous scrolling)', () => {
    const pane = mountPane()

    pane.dispatchEvent(new Event('scroll'))
    vi.advanceTimersByTime(SCROLL_HIDE_DELAY_MS - 1)
    pane.dispatchEvent(new Event('scroll'))
    vi.advanceTimersByTime(SCROLL_HIDE_DELAY_MS - 1)

    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(true)
  })

  it('a box whose bar stays in view is not marked, inside a pane that hides its own or around one, and marks no other', () => {
    const inside = document.createElement('pre')
    const pane = mountPane()
    pane.appendChild(inside)
    const around = document.createElement('div')
    document.body.appendChild(around)
    const inner = mountPane(around)

    inside.dispatchEvent(new Event('scroll'))
    around.dispatchEvent(new Event('scroll'))
    expect(document.querySelector(`[${SCROLL_ACTIVE_ATTR}]`)).toBeNull()

    inner.dispatchEvent(new Event('scroll'))
    expect([...document.querySelectorAll(`[${SCROLL_ACTIVE_ATTR}]`)]).toEqual([inner])
  })

  it('the marker and the remaining marker are removed together by the releaser', () => {
    const pane = mountPane()
    pane.dispatchEvent(new Event('scroll'))
    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(true)

    dispose?.()
    dispose = null
    // If a marker attached at teardown time remains, the bar stays in view.
    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(false)

    pane.dispatchEvent(new Event('scroll'))
    expect(pane.hasAttribute(SCROLL_ACTIVE_ATTR)).toBe(false)
  })
})
