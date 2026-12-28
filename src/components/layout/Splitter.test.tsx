// Splitter unit test — drag · click · double-click · cancel · locked (ADR-0227, TRD §2f).
// jsdom has no layout, so give the root's getBoundingClientRect as a mock. The pointer capture API may be absent in jsdom, so
// the component calls it optionally, and here we fire events carrying coordinates at the window. rAF is replaced by a queue flushed by hand.

import { act, cleanup, fireEvent, render } from '@testing-library/react'
import { StrictMode, useRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { SplitRect } from '../../api/layoutTypes'
import Splitter, { type SplitterProps } from './Splitter'
import { mainPointer } from '../../device/testing/finger'

const ROOT = { left: 100, top: 50, width: 1000, height: 500 }
const ROOT_RECT = {
  ...ROOT,
  x: ROOT.left,
  y: ROOT.top,
  right: ROOT.left + ROOT.width,
  bottom: ROOT.top + ROOT.height,
  toJSON: () => ({}),
} as DOMRect

let frames: Map<number, FrameRequestCallback>
let nextFrame = 0
const flushFrames = () => {
  const cbs = [...frames.values()]
  frames.clear()
  act(() => cbs.forEach(cb => cb(0)))
}

beforeEach(() => {
  frames = new Map()
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
    const id = ++nextFrame
    frames.set(id, cb)
    return id
  })
  vi.stubGlobal('cancelAnimationFrame', (id: number) => {
    frames.delete(id)
  })
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const LR: SplitRect = { split_id: 'sp-lr', dir: 'left_right', x0: 0, y0: 0, x1: 1, y1: 1, at: 0.5 }
const TB: SplitRect = { split_id: 'sp-tb', dir: 'top_bottom', x0: 0.5, y0: 0.2, x1: 1, y1: 1, at: 0.6 }
const LR_HALF: SplitRect = { split_id: 'sp-lr-half', dir: 'left_right', x0: 0, y0: 0, x1: 0.5, y1: 1, at: 0.25 }
const RANGE = { lo: 0.1, hi: 0.9 }

type Handlers = Pick<SplitterProps, 'onDragStart' | 'onPreview' | 'onRelease' | 'onCancel' | 'onReset'>
const handlers = () => ({
  onDragStart: vi.fn(),
  onPreview: vi.fn(),
  onRelease: vi.fn(),
  onCancel: vi.fn(),
  onReset: vi.fn(),
})

function Harness(props: { split: SplitRect; range: SplitterProps['range'] } & Handlers) {
  const rootRef = useRef<HTMLDivElement>(null)
  return (
    <div ref={rootRef} data-testid="root">
      <Splitter rootRef={rootRef} {...props} />
    </div>
  )
}

function setup(
  split: SplitRect = LR,
  range: SplitterProps['range'] = RANGE,
  opts: { strict?: boolean } = {},
) {
  const h = handlers()
  const tree = (s: SplitRect, r: SplitterProps['range']) => {
    const inner = <Harness split={s} range={r} {...h} />
    return opts.strict ? <StrictMode>{inner}</StrictMode> : inner
  }
  const utils = render(tree(split, range))
  utils.getByTestId('root').getBoundingClientRect = () => ROOT_RECT
  const el = utils.container.querySelector<HTMLElement>(`[data-split-id="${split.split_id}"]`)!
  const rerender = (next: { split?: SplitRect; range?: SplitterProps['range'] }) =>
    utils.rerender(tree(next.split ?? split, next.range === undefined ? range : next.range))
  return { ...h, el, utils, rerender, called: () => callCount(h) }
}

const callCount = (h: ReturnType<typeof handlers>) =>
  h.onDragStart.mock.calls.length +
  h.onPreview.mock.calls.length +
  h.onRelease.mock.calls.length +
  h.onCancel.mock.calls.length +
  h.onReset.mock.calls.length

/** Several dividers under one root — attach a separate callback to each divider. */
function setupMany(splits: SplitRect[]) {
  const hs = splits.map(() => handlers())
  function Many() {
    const rootRef = useRef<HTMLDivElement>(null)
    return (
      <div ref={rootRef} data-testid="root">
        {splits.map((s, i) => (
          <Splitter key={s.split_id} rootRef={rootRef} split={s} range={RANGE} {...hs[i]} />
        ))}
      </div>
    )
  }
  const utils = render(<Many />)
  utils.getByTestId('root').getBoundingClientRect = () => ROOT_RECT
  return splits.map((s, i) => ({
    ...hs[i],
    el: utils.container.querySelector<HTMLElement>(`[data-split-id="${s.split_id}"]`)!,
    called: () => callCount(hs[i]),
  }))
}

// A left-right split is the x axis — root left 100 · width 1000, so clientX = 100 + 1000 · normalized coordinate.
const at = (norm: number) => ROOT.left + ROOT.width * norm
const down = (el: HTMLElement, clientX: number, clientY = 300, extra: PointerEventInit = {}) =>
  fireEvent.pointerDown(el, { clientX, clientY, pointerId: 1, button: 0, ...extra })
// A move dragged while held carries the primary button pressed state (buttons bit 0) — the component treats a move with no button as a lost pointerup.
const move = (clientX: number, clientY = 300, pointerId = 1, buttons = 1) => {
  let notPrevented = true
  act(() => {
    notPrevented = fireEvent.pointerMove(document.body, { clientX, clientY, pointerId, buttons })
  })
  return notPrevented
}
const up = (clientX: number, clientY = 300, pointerId = 1) =>
  act(() => {
    fireEvent.pointerUp(document.body, { clientX, clientY, pointerId })
  })

it('a finger gets 24 px to press, a mouse 8', () => {
  const width = () => (document.querySelector('[data-split-id="sp-lr"]') as HTMLElement).style.width
  mainPointer('mouse')
  setup()
  expect(width()).toBe('8px')
  cleanup()
  mainPointer('finger')
  setup()
  expect(width()).toBe('24px')
})

describe('Splitter — markers', () => {
  it('carries data-split-id · data-dir · a direction cursor · no user-select', () => {
    const { el } = setup(LR)
    expect(el.getAttribute('data-split-id')).toBe('sp-lr')
    expect(el.getAttribute('data-dir')).toBe('left_right')
    expect(el.style.cursor).toBe('col-resize')
    expect(el.style.zIndex).toBe('20')
    expect(el.style.userSelect).toBe('none')
    cleanup()
    const tb = setup(TB)
    expect(tb.el.getAttribute('data-dir')).toBe('top_bottom')
    expect(tb.el.style.cursor).toBe('row-resize')
  })
})

describe('Splitter — drag', () => {
  it('down/move/up → onDragStart (first ratio) 1 · onRelease exactly 1 time (in-range value), onCancel 0', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.7))
    expect(s.onDragStart).toHaveBeenCalledTimes(1)
    expect(s.onDragStart).toHaveBeenCalledWith(0.7)
    move(at(0.75))
    flushFrames()
    expect(s.onPreview).toHaveBeenCalledTimes(1)
    expect(s.onPreview).toHaveBeenLastCalledWith(0.75)
    up(at(0.75))
    expect(s.onRelease).toHaveBeenCalledTimes(1)
    expect(s.onRelease).toHaveBeenCalledWith(0.75)
    expect(s.onCancel).not.toHaveBeenCalled()
    // Window events after release call nothing (the listener was detached).
    move(at(0.3))
    up(at(0.3))
    flushFrames()
    expect(s.onRelease).toHaveBeenCalledTimes(1)
    expect(s.onPreview).toHaveBeenCalledTimes(1)
    expect(s.onDragStart).toHaveBeenCalledTimes(1)
  })

  it('the onDragStart ratio is also clipped into the range, and that value does not come again through onPreview', () => {
    const s = setup(LR, { lo: 0.2, hi: 0.8 })
    down(s.el, at(0.5))
    move(at(0.95))
    flushFrames()
    expect(s.onDragStart).toHaveBeenCalledWith(0.8)
    expect(s.onPreview).not.toHaveBeenCalled()
    up(at(0.95))
    expect(s.onPreview).not.toHaveBeenCalled()
    expect(s.onRelease).toHaveBeenCalledTimes(1)
    expect(s.onRelease).toHaveBeenCalledWith(0.8)
  })

  it('the ratio is relative to the split box (top/bottom split — y axis · root top/height)', () => {
    // TB box y = [0.2,1] → y normalized 0.84 gives (0.84 − 0.2)/0.8.
    const s = setup(TB)
    fireEvent.pointerDown(s.el, { clientX: 700, clientY: ROOT.top + ROOT.height * 0.6, pointerId: 1, button: 0 })
    move(700, ROOT.top + ROOT.height * 0.84)
    up(700, ROOT.top + ROOT.height * 0.84)
    expect(s.onRelease).toHaveBeenCalledTimes(1)
    expect(s.onRelease.mock.calls[0][0]).toBeCloseTo((0.84 - 0.2) / 0.8, 12)
  })

  it('pointermove is merged to once per frame and uses the last position', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.55))
    move(at(0.6))
    move(at(0.65))
    expect(s.onDragStart).toHaveBeenCalledWith(0.55)
    expect(s.onPreview).not.toHaveBeenCalled()
    flushFrames()
    expect(s.onPreview).toHaveBeenCalledTimes(1)
    expect(s.onPreview).toHaveBeenCalledWith(0.65)
    up(at(0.65))
  })

  it('if there is a pending frame it is sent out through onPreview first before release', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.4))
    move(at(0.3))
    up(at(0.3))
    expect(s.onPreview).toHaveBeenCalledTimes(1)
    expect(s.onPreview).toHaveBeenCalledWith(0.3)
    expect(s.onRelease).toHaveBeenCalledWith(0.3)
    expect(s.onPreview.mock.invocationCallOrder[0]).toBeLessThan(s.onRelease.mock.invocationCallOrder[0])
    // A cancelled frame does not run late.
    flushFrames()
    expect(s.onPreview).toHaveBeenCalledTimes(1)
  })

  it('the released value is the last pointermove position (even if the pointerup coordinates differ)', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.4))
    up(at(0.9))
    expect(s.onRelease).toHaveBeenCalledWith(0.4)
  })

  it('during the drag it locks body cursor · user-select and restores them after release', () => {
    document.body.style.cursor = 'wait'
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    expect(document.body.style.cursor).toBe('col-resize')
    expect(document.body.style.userSelect).toBe('none')
    up(at(0.6))
    expect(document.body.style.cursor).toBe('wait')
    expect(document.body.style.userSelect).toBe('')
  })

  it('events of another pointerId are ignored', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.7), 300, 2)
    up(at(0.7), 300, 2)
    expect(s.called()).toBe(0)
    move(at(0.7))
    up(at(0.7))
    expect(s.onRelease).toHaveBeenCalledWith(0.7)
  })

  it('it does not drag if not the primary button', () => {
    const s = setup()
    down(s.el, at(0.5), 300, { button: 2 })
    move(at(0.7))
    up(at(0.7))
    flushFrames()
    expect(s.called()).toBe(0)
  })

  it('losing pointer capture is not a cancel — window-level listeners receive up to release', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    fireEvent(s.el, new Event('lostpointercapture'))
    move(at(0.65))
    up(at(0.65))
    expect(s.onCancel).not.toHaveBeenCalled()
    expect(s.onRelease).toHaveBeenCalledWith(0.65)
  })

  it('even in StrictMode (effect run twice) one drag · body restored', () => {
    const s = setup(LR, RANGE, { strict: true })
    down(s.el, at(0.5))
    move(at(0.6))
    expect(document.body.style.userSelect).toBe('none')
    up(at(0.6))
    expect(s.onDragStart).toHaveBeenCalledTimes(1)
    expect(s.onRelease).toHaveBeenCalledTimes(1)
    expect(s.onCancel).not.toHaveBeenCalled()
    expect(document.body.style.userSelect).toBe('')
    expect(document.body.style.cursor).toBe('')
  })
})

describe('Splitter — default action (text selection · compat mousedown)', () => {
  it('pointerdown does not prevent the default action — a menu that closes on document mousedown keeps closing', () => {
    const s = setup()
    expect(down(s.el, at(0.5))).toBe(true)
    up(at(0.5))
  })

  it('mousedown is prevented (the browser moves the focus by it) with any button and on a locked divider, and still reaches the document', () => {
    const { el, rerender } = setup()
    const reached = vi.fn()
    document.addEventListener('mousedown', reached, true)
    try {
      for (const button of [0, 1, 2]) expect(fireEvent.mouseDown(el, { button })).toBe(false)
      rerender({ range: null })
      expect(fireEvent.mouseDown(el)).toBe(false)
      expect(reached).toHaveBeenCalledTimes(4)
    } finally {
      document.removeEventListener('mousedown', reached, true)
    }
  })

  it("a finger's tap keeps its mousedown default: it ends the typing in a field", () => {
    mainPointer('finger')
    const { el } = setup()
    fireEvent.pointerDown(el, { pointerType: 'touch', pointerId: 7, button: 0 })
    expect(fireEvent.mouseDown(el)).toBe(true)
  })

  it('pointermove during the press prevents the default action (including before moving), and after release it does not', () => {
    const s = setup()
    down(s.el, at(0.5))
    expect(move(at(0.5), 320)).toBe(false)
    expect(move(at(0.6))).toBe(false)
    up(at(0.6))
    expect(move(at(0.7))).toBe(true)
  })
})

describe('Splitter — click · double-click', () => {
  it('a click without movement (split-axis coordinate unchanged) → no callbacks at all', () => {
    const s = setup()
    down(s.el, at(0.5), 300)
    move(at(0.5), 320) // The split axis (x) stays as is, only the orthogonal axis moves
    up(at(0.5), 320)
    fireEvent.click(s.el)
    flushFrames()
    expect(s.called()).toBe(0)
    expect(document.body.style.cursor).toBe('')
  })

  it('double-click → onReset 1 time, and the two clicks in between call nothing', () => {
    const s = setup()
    for (let i = 0; i < 2; i++) {
      down(s.el, at(0.5))
      up(at(0.5))
      fireEvent.click(s.el)
    }
    fireEvent.doubleClick(s.el)
    expect(s.onReset).toHaveBeenCalledTimes(1)
    expect(s.called()).toBe(1)
  })
})

describe('Splitter — multiple pointers', () => {
  it('during a press the pointerdown of another pointer is ignored (the drag in progress is kept)', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    down(s.el, at(0.3), 300, { pointerId: 2 })
    move(at(0.3), 300, 2)
    up(at(0.3), 300, 2)
    expect(s.onCancel).not.toHaveBeenCalled()
    move(at(0.7))
    up(at(0.7))
    expect(s.onDragStart).toHaveBeenCalledTimes(1)
    expect(s.onRelease).toHaveBeenCalledTimes(1)
    expect(s.onRelease).toHaveBeenCalledWith(0.7)
  })

  it('if the same pointer presses again without releasing (pointerup lost) it cancels the earlier drag and grabs anew', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    down(s.el, at(0.4))
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    move(at(0.3))
    up(at(0.3))
    expect(s.onDragStart).toHaveBeenCalledTimes(2)
    expect(s.onRelease).toHaveBeenCalledTimes(1)
    expect(s.onRelease).toHaveBeenCalledWith(0.3)
  })

  it('if the same pointer presses another divider it cancels the earlier divider\'s drag, and the body lock is released when all remaining drags end', () => {
    document.body.style.cursor = 'wait'
    const [a, b, c] = setupMany([LR, TB, LR_HALF])

    // C is being dragged with another pointer — it holds the lock to the end regardless of the replacement below.
    down(c.el, at(0.25), 300, { pointerId: 2 })
    move(at(0.3), 300, 2)
    down(a.el, at(0.5), 300, { pointerId: 1 })
    move(at(0.6), 300, 1)
    expect(a.onDragStart).toHaveBeenCalledWith(0.6)

    fireEvent.pointerDown(b.el, { clientX: 800, clientY: 350, pointerId: 1, button: 0 })
    expect(a.onCancel).toHaveBeenCalledTimes(1)
    expect(document.body.style.userSelect).toBe('none')

    // Move x too so that if A were still alive it would react with a different ratio.
    move(800, 400, 1)
    move(820, 420, 1)
    flushFrames()
    up(820, 420, 1)
    expect(b.onDragStart).toHaveBeenCalledTimes(1)
    expect(b.onDragStart.mock.calls[0][0]).toBeCloseTo((0.7 - 0.2) / 0.8, 12)
    expect(b.onRelease).toHaveBeenCalledTimes(1)
    expect(b.onRelease.mock.calls[0][0]).toBeCloseTo((0.74 - 0.2) / 0.8, 12)
    expect(b.onCancel).not.toHaveBeenCalled()
    expect(a.onDragStart).toHaveBeenCalledTimes(1)
    expect(a.onPreview).not.toHaveBeenCalled()
    expect(a.onRelease).not.toHaveBeenCalled()
    expect(a.onCancel).toHaveBeenCalledTimes(1)
    expect(c.called()).toBe(1)
    // C is still being dragged, so the lock remains.
    expect(document.body.style.cursor).toBe('col-resize')
    expect(document.body.style.userSelect).toBe('none')

    up(at(0.3), 300, 2)
    expect(c.onRelease).toHaveBeenCalledWith(0.6)
    expect(c.onCancel).not.toHaveBeenCalled()
    expect(document.body.style.cursor).toBe('wait')
    expect(document.body.style.userSelect).toBe('')
  })

  it('dragging two dividers at once, the body style returns to the original value when the last drag ends', () => {
    document.body.style.cursor = 'wait'
    const a = handlers()
    const b = handlers()
    function Two() {
      const rootRef = useRef<HTMLDivElement>(null)
      return (
        <div ref={rootRef} data-testid="root">
          <Splitter rootRef={rootRef} split={LR} range={RANGE} {...a} />
          <Splitter rootRef={rootRef} split={TB} range={RANGE} {...b} />
        </div>
      )
    }
    const utils = render(<Two />)
    utils.getByTestId('root').getBoundingClientRect = () => ROOT_RECT
    const elA = utils.container.querySelector<HTMLElement>('[data-split-id="sp-lr"]')!
    const elB = utils.container.querySelector<HTMLElement>('[data-split-id="sp-tb"]')!

    down(elA, at(0.5), 300, { pointerId: 1 })
    move(at(0.6), 300, 1)
    fireEvent.pointerDown(elB, { clientX: 700, clientY: 350, pointerId: 2, button: 0 })
    move(700, 400, 2)
    expect(document.body.style.cursor).toBe('row-resize')
    up(at(0.6), 300, 1)
    expect(a.onRelease).toHaveBeenCalledTimes(1)
    // B is still being dragged — the lock remains.
    expect(document.body.style.userSelect).toBe('none')
    expect(document.body.style.cursor).toBe('row-resize')
    up(700, 400, 2)
    expect(b.onRelease).toHaveBeenCalledTimes(1)
    expect(document.body.style.cursor).toBe('wait')
    expect(document.body.style.userSelect).toBe('')
  })
})

describe('Splitter — cancel', () => {
  it('pointercancel → onCancel 1 time, no onRelease, body style restored', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    act(() => {
      fireEvent.pointerCancel(document.body, { pointerId: 1 })
    })
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    up(at(0.6))
    flushFrames()
    expect(s.onRelease).not.toHaveBeenCalled()
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    expect(document.body.style.cursor).toBe('')
    expect(document.body.style.userSelect).toBe('')
  })

  it('pointermove arriving without the primary button (pointerup lost) → onCancel 1 time, no commit, listeners · frame · body style cleaned up', () => {
    document.body.style.cursor = 'wait'
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    move(at(0.65))
    expect(document.body.style.cursor).toBe('col-resize')
    expect(move(at(0.7), 300, 1, 0)).toBe(true)
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    expect(s.onRelease).not.toHaveBeenCalled()
    expect(document.body.style.cursor).toBe('wait')
    expect(document.body.style.userSelect).toBe('')
    flushFrames()
    // The listener was detached — even a move · release with the button held again calls nothing and does not prevent the default action either.
    expect(move(at(0.8))).toBe(true)
    up(at(0.8))
    flushFrames()
    expect(s.onPreview).not.toHaveBeenCalled()
    expect(s.onRelease).not.toHaveBeenCalled()
    expect(s.onDragStart).toHaveBeenCalledTimes(1)
    expect(s.onCancel).toHaveBeenCalledTimes(1)
  })

  it('pointermove arriving without the primary button before moving → the press ends with no callbacks', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.7), 300, 1, 0)
    move(at(0.8))
    up(at(0.8))
    flushFrames()
    expect(s.called()).toBe(0)
    expect(document.body.style.cursor).toBe('')
  })

  it('window blur → onCancel 1 time, no onRelease', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    act(() => {
      fireEvent.blur(window)
    })
    up(at(0.6))
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    expect(s.onRelease).not.toHaveBeenCalled()
  })

  it('blur of an element inside the window does not cut the drag', () => {
    const s = setup()
    const input = document.createElement('input')
    document.body.appendChild(input)
    input.focus()
    down(s.el, at(0.5))
    move(at(0.6))
    act(() => {
      input.blur()
    })
    up(at(0.6))
    input.remove()
    expect(s.onCancel).not.toHaveBeenCalled()
    expect(s.onRelease).toHaveBeenCalledWith(0.6)
  })

  it('pointercancel · blur before moving call no callbacks', () => {
    const s = setup()
    down(s.el, at(0.5))
    act(() => {
      fireEvent.pointerCancel(document.body, { pointerId: 1 })
    })
    down(s.el, at(0.5))
    act(() => {
      fireEvent.blur(window)
    })
    expect(s.called()).toBe(0)
  })

  it('unmount during the drag → onCancel 1 time, listeners · frame · body style cleaned up', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    move(at(0.65))
    s.utils.unmount()
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    expect(document.body.style.cursor).toBe('')
    expect(document.body.style.userSelect).toBe('')
    flushFrames()
    move(at(0.7))
    up(at(0.7))
    flushFrames()
    expect(s.onPreview).not.toHaveBeenCalled()
    expect(s.onRelease).not.toHaveBeenCalled()
  })

  it('if locked during the drag (range → null) onCancel', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    act(() => s.rerender({ range: null }))
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    up(at(0.6))
    expect(s.onRelease).not.toHaveBeenCalled()
  })

  it('if the direction of the same split id changes during the drag onCancel', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    act(() => s.rerender({ split: { ...LR, dir: 'top_bottom' } }))
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    up(at(0.6))
    expect(s.onRelease).not.toHaveBeenCalled()
  })

  it('if the prop\'s split id changes during the drag onCancel — it does not commit to another split', () => {
    const s = setup()
    down(s.el, at(0.5))
    move(at(0.6))
    act(() => s.rerender({ split: { ...LR, split_id: 'sp-other' } }))
    expect(s.onCancel).toHaveBeenCalledTimes(1)
    move(at(0.7))
    up(at(0.7))
    expect(s.onRelease).not.toHaveBeenCalled()
  })
})

describe('Splitter — locked (range null)', () => {
  it('neither drag nor double-click calls anything and no direction cursor is attached', () => {
    const s = setup(LR, null)
    down(s.el, at(0.5))
    move(at(0.7))
    up(at(0.7))
    fireEvent.doubleClick(s.el)
    flushFrames()
    expect(s.called()).toBe(0)
    expect(s.el.style.cursor).toBe('default')
    expect(document.body.style.cursor).toBe('')
  })
})
