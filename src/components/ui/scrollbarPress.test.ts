import { afterEach, describe, expect, it } from 'vitest'

import { onScrollbar } from './scrollbarPress'

describe('onScrollbar', () => {
  afterEach(() => document.body.replaceChildren())
  /** A box of 100 by 100 with 15 px bars, at 10, 10 with a border of 1; jsdom lays nothing out. */
  function boxWith(style: string): HTMLElement {
    const el = document.createElement('div')
    el.style.cssText = style
    document.body.append(el)
    el.getBoundingClientRect = () => ({ left: 10, top: 10 }) as DOMRect
    for (const [name, value] of Object.entries({ offsetWidth: 102, offsetHeight: 102, clientWidth: 85, clientHeight: 85, clientLeft: 1, clientTop: 1 }))
      Object.defineProperty(el, name, { value })
    return el
  }
  const press = (el: HTMLElement, clientX: number, clientY: number) => {
    const e = new MouseEvent('mousedown', { clientX, clientY })
    Object.defineProperty(e, 'target', { value: el })
    return onScrollbar(e)
  }
  it.each([
    ['overflow-x: auto; overflow-y: auto', 97, 30, true],
    ['overflow-x: auto; overflow-y: auto', 30, 97, true],
    ['overflow-x: auto; overflow-y: auto', 95, 30, false],
    ['overflow-y: scroll; overflow-x: hidden', 30, 97, false],
    ['', 97, 30, false],
  ])('in a box with "%s" at %i, %i: %s', (style, x, y, on) => {
    expect(press(boxWith(style), x, y)).toBe(on)
  })
})
