// modalStack — only the topmost modal makes the rest of the window inert, including the modals beneath it; closing it gives the
// lower modal back its turn; a body child added while a modal is open is made inert, a modal's own overlay never; whether any
// modal is open is published (ADR-0503 d3). What carries `MODAL_LIVE` stays out of it, and a press outside the box is taken here
// (ADR-0540). jsdom does not enforce `inert`, move the focus on Tab or hit-test — asserted by attribute and by `defaultPrevented`.

import { act, cleanup, fireEvent, render } from '@testing-library/react'
import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { mayTakeFocus, MODAL_LIVE, useModalLayer, useModalOpen } from './modalStack'

function Layer({ id }: { id: string }) {
  const ref = useRef<HTMLDivElement>(null)
  useModalLayer(ref)
  return createPortal(<div ref={ref} data-layer={id} />, document.body)
}

function OpenProbe() {
  return <p data-testid="open">{String(useModalOpen())}</p>
}

const layer = (id: string) => document.querySelector(`[data-layer="${id}"]`) as HTMLElement
const inert = (el: Element) => el.hasAttribute('inert')

afterEach(() => {
  cleanup()
})

describe('modal stack', () => {
  it('two stacked modals: only the top is interactive; closing it gives the lower one back its turn', () => {
    const app = render(<p>app</p>).container
    const lower = render(<Layer id="a" />)
    expect(inert(app)).toBe(true)
    expect(inert(layer('a'))).toBe(false)
    const upper = render(<Layer id="b" />)
    expect(inert(app)).toBe(true)
    expect(inert(layer('a'))).toBe(true)
    expect(inert(layer('b'))).toBe(false)
    upper.unmount()
    expect(inert(layer('a'))).toBe(false)
    expect(inert(app)).toBe(true)
    lower.unmount()
    expect(inert(app)).toBe(false)
  })

  it('a stray child added while open is made inert and freed at close; a node inert before stays inert', async () => {
    const before = document.createElement('div')
    before.setAttribute('inert', '')
    document.body.appendChild(before)
    const open = render(<Layer id="a" />)
    const later = document.createElement('div')
    document.body.appendChild(later)
    await act(async () => {})
    expect(inert(later)).toBe(true)
    open.unmount()
    expect(inert(later)).toBe(false)
    expect(inert(before)).toBe(true)
    later.remove()
    before.remove()
  })

  it('whether a modal is open follows the stack: open while any modal is, closed after the last one closes', () => {
    const probe = render(<OpenProbe />)
    const open = () => probe.getByTestId('open').textContent
    expect(open()).toBe('false')
    const lower = render(<Layer id="a" />)
    expect(open()).toBe('true')
    const upper = render(<Layer id="b" />)
    upper.unmount()
    expect(open()).toBe('true')
    lower.unmount()
    expect(open()).toBe('false')
  })

  it("a modal mounted while another is open is not taken for a stray child — it ends on top, interactive", async () => {
    render(<Layer id="a" />)
    render(<Layer id="b" />)
    await act(async () => {})
    expect(inert(layer('b'))).toBe(false)
    expect(inert(layer('a'))).toBe(true)
  })
})

/** A window with a title row: two live controls, a live plain element, and blocked parts at every level of the path to them. */
function Row({ extra = false }: { extra?: boolean }) {
  return (
    <main data-el="page">
      <header data-el="row">
        <div data-el="tabs">
          <button data-el="tab" />
        </div>
        <div data-el="gap" {...MODAL_LIVE} />
        <div data-el="buttons">
          <button data-el="min" {...MODAL_LIVE} />
          <button data-el="max" {...MODAL_LIVE} tabIndex={0}>
            <i data-el="glyph" />
          </button>
          <button data-el="close" />
          {extra && <button data-el="late-blocked" />}
          {extra && <button data-el="late-live" {...MODAL_LIVE} />}
        </div>
        {extra && (
          <div data-el="late-group">
            <button data-el="late-nested-live" {...MODAL_LIVE} />
            <button data-el="late-nested-blocked" />
          </div>
        )}
      </header>
      <section data-el="canvas">
        <input data-el="field" />
      </section>
      {extra && <aside data-el="late-page" />}
    </main>
  )
}

/** Every element of the row fixture with no inert at or above it — the whole tree, not a sample. */
const usable = () =>
  [...document.querySelectorAll<HTMLElement>('[data-el]')].filter(el => el.closest('[inert]') === null).map(el => el.dataset.el)
const el = (id: string) => document.querySelector(`[data-el="${id}"]`) as HTMLElement
const LIVE = ['page', 'row', 'gap', 'buttons', 'min', 'max', 'glyph']

describe('what carries MODAL_LIVE under a modal (ADR-0540)', () => {
  it('only the live elements and the path to them stay usable; closing gives everything back', () => {
    const stray = render(<p data-el="stray" />).container
    render(<Row />)
    const all = usable()
    const open = render(<Layer id="a" />)
    expect(usable()).toEqual(LIVE)
    expect(inert(stray)).toBe(true)
    open.unmount()
    expect(usable()).toEqual(all)
    expect(document.querySelectorAll('[inert]')).toHaveLength(0)
  })

  it('stacked modals: the same parts stay usable under the upper one, the lower one is blocked; the lower closing first changes nothing', () => {
    render(<Row />)
    const lower = render(<Layer id="a" />)
    const upper = render(<Layer id="b" />)
    expect(usable()).toEqual(LIVE)
    expect([inert(layer('a')), inert(layer('b'))]).toEqual([true, false])
    lower.unmount()
    expect(usable()).toEqual(LIVE)
    upper.unmount()
    expect(document.querySelectorAll('[inert]')).toHaveLength(0)
  })

  it('a child added on the path while a modal is open follows the same rule at every level', async () => {
    const row = render(<Row />)
    const open = render(<Layer id="a" />)
    row.rerender(<Row extra />)
    await act(async () => {})
    expect(usable()).toEqual([...LIVE, 'late-live', 'late-group', 'late-nested-live'])
    expect([el('late-live').tabIndex, el('late-nested-live').tabIndex]).toEqual([-1, -1])
    open.unmount()
    expect(document.querySelectorAll('[inert]')).toHaveLength(0)
    expect([el('late-live').tabIndex, el('late-nested-live').tabIndex]).toEqual([0, 0])
  })

  it('a node on the path made inert by someone else keeps it, and blocks what is live below it', () => {
    render(<Row />)
    el('buttons').setAttribute('inert', '')
    const open = render(<Layer id="a" />)
    expect(usable()).toEqual(['page', 'row', 'gap'])
    open.unmount()
    expect(inert(el('buttons'))).toBe(true)
  })

  // The dialog's focused button was disabled → the focus is on the body, and Tab goes on from there: nothing outside the modal may take it.
  it('no element outside the modal is a Tab stop while it is open; each gets its own tabindex back', () => {
    render(<Row />)
    const tabStops = () => [...document.querySelectorAll<HTMLElement>('[data-el]')].filter(x => x.tabIndex >= 0 && x.closest('[inert]') === null)
    const before = tabStops().map(x => [x.dataset.el, x.getAttribute('tabindex')])
    const lower = render(<Layer id="a" />)
    const upper = render(<Layer id="b" />)
    expect(tabStops()).toEqual([])
    // Not a control: it does not become focusable.
    expect(el('gap').hasAttribute('tabindex')).toBe(false)
    upper.unmount()
    lower.unmount()
    expect(tabStops().map(x => [x.dataset.el, x.getAttribute('tabindex')])).toEqual(before)
  })
})

describe('mayTakeFocus', () => {
  it('with no modal open: anything in the page but the body and what is inert', () => {
    render(<Row />)
    const gone = document.createElement('button')
    expect([el('min'), el('field'), document.body, gone, null, undefined].map(mayTakeFocus)).toEqual([true, true, false, false, false, false])
    el('canvas').setAttribute('inert', '')
    expect(mayTakeFocus(el('field'))).toBe(false)
  })

  it('under a modal: only what is inside the top one — not a live title-row button', () => {
    render(<Row />)
    const lower = render(<Layer id="a" />)
    const inLower = layer('a').appendChild(document.createElement('button'))
    expect([el('min'), el('field'), inLower].map(mayTakeFocus)).toEqual([false, false, true])
    const upper = render(<Layer id="b" />)
    const inUpper = layer('b').appendChild(document.createElement('button'))
    expect([el('min'), inLower, inUpper].map(mayTakeFocus)).toEqual([false, false, true])
    upper.unmount()
    expect([el('min'), inLower].map(mayTakeFocus)).toEqual([false, true])
    lower.unmount()
    expect(mayTakeFocus(el('min'))).toBe(true)
  })
})

describe('a press outside the box (ADR-0540)', () => {
  const outside = vi.fn()
  const lowerOutside = vi.fn()

  function Dialog({ onOutsidePress = outside, id = 'dialog' }: { onOutsidePress?: () => void; id?: string }) {
    const ref = useRef<HTMLDivElement>(null)
    const box = useRef<HTMLDivElement>(null)
    useModalLayer(ref, { box: () => box.current, onOutsidePress })
    return createPortal(
      <div ref={ref} data-layer={id}>
        <div ref={box}>
          <input data-inside={id} />
        </div>
      </div>,
      document.body,
    )
  }
  const inside = () => document.querySelector('[data-inside="dialog"]') as HTMLElement

  afterEach(() => {
    outside.mockClear()
    lowerOutside.mockClear()
  })

  it.each([
    ['a live button', 'min', { button: 0, detail: 1 }, 1],
    ['the row, right button', 'row', { button: 2, detail: 1 }, 0],
    ['the row, middle button', 'row', { button: 1, detail: 1 }, 0],
    ['the row, third press in the same place', 'row', { button: 0, detail: 3 }, 1],
    ['where a blocked ✕ is', 'buttons', { button: 0, detail: 1 }, 1],
  ])('%s: the default is prevented, so the focus stays; only a primary press is told to the modal', (_name, target, press, told) => {
    render(<Row />)
    render(<Dialog />)
    inside().focus()
    expect(fireEvent.mouseDown(el(target), press)).toBe(false)
    expect(document.activeElement).toBe(inside())
    expect(outside).toHaveBeenCalledTimes(told)
  })

  it('the click of a live button still runs', () => {
    const clicked = vi.fn()
    render(<Row />)
    el('min').addEventListener('click', clicked)
    render(<Dialog />)
    fireEvent.mouseDown(el('min'))
    fireEvent.click(el('min'))
    expect(clicked).toHaveBeenCalledTimes(1)
  })

  // Tauri's drag script listens on the document in the bubble phase and does not look at `defaultPrevented`; it stops the event there.
  it('the press goes on to a bubble listener of the document, and is taken even when that listener stops it', () => {
    const drag = vi.fn((e: Event) => e.stopImmediatePropagation())
    document.addEventListener('mousedown', drag)
    render(<Row />)
    render(<Dialog />)
    expect(fireEvent.mouseDown(el('gap'))).toBe(false)
    expect([drag.mock.calls.length, outside.mock.calls.length]).toEqual([1, 1])
    document.removeEventListener('mousedown', drag)
  })

  it('the backdrop is outside too, the box is not; no context menu opens outside', () => {
    render(<Row />)
    render(<Dialog />)
    expect(fireEvent.mouseDown(layer('dialog'))).toBe(false)
    expect(outside).toHaveBeenCalledTimes(1)
    expect(fireEvent.mouseDown(inside())).toBe(true)
    expect(outside).toHaveBeenCalledTimes(1)
    expect(fireEvent.contextMenu(el('row'))).toBe(false)
    expect(fireEvent.contextMenu(layer('dialog'))).toBe(false)
    expect(fireEvent.contextMenu(inside())).toBe(true)
  })

  it('goes to the top modal only, and to none once the last one closed', () => {
    render(<Row />)
    const lower = render(<Dialog id="lower" onOutsidePress={lowerOutside} />)
    const upper = render(<Dialog />)
    fireEvent.mouseDown(el('row'))
    expect([outside.mock.calls.length, lowerOutside.mock.calls.length]).toEqual([1, 0])
    upper.unmount()
    fireEvent.mouseDown(el('row'))
    expect([outside.mock.calls.length, lowerOutside.mock.calls.length]).toEqual([1, 1])
    lower.unmount()
    expect(fireEvent.mouseDown(el('row'))).toBe(true)
    expect(fireEvent.contextMenu(el('row'))).toBe(true)
    expect([outside.mock.calls.length, lowerOutside.mock.calls.length]).toEqual([1, 1])
  })
})
