import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import FloatingLayer from '../components/ui/FloatingLayer'
import { DOUBLE_TAP_MS } from './presses'
import { tapOpens } from './tapOpen'
import { mainPointer, tap } from './testing/finger'

const select = vi.fn()
const open = vi.fn()

/** Closes on a press outside it, as every light popup of the app does: on the mousedown. */
function Popup({ onBack }: { onBack: (() => void) | 'not-a-layer' }) {
  const [shown, setShown] = useState(true)
  return shown ? (
    <FloatingLayer
      anchor={{ kind: 'point', x: 0, y: 0 }}
      onBack={onBack}
      data-testid="popup"
      ref={el => {
        if (el === null) return
        const close = (e: Event) => {
          if (!el.contains(e.target as Node)) setShown(false)
        }
        document.addEventListener('mousedown', close, true)
        return () => document.removeEventListener('mousedown', close, true)
      }}
    />
  ) : null
}

/** A field that goes when it is left, as a rename field does. */
function NameField() {
  const [shown, setShown] = useState(true)
  return shown ? <input data-testid="name" onBlur={() => setShown(false)} /> : null
}

beforeEach(() => {
  mainPointer('finger')
  render(
    <>
      <div data-testid="a" {...tapOpens(() => select('a'), () => open('a'))} />
      <div data-testid="b" {...tapOpens(() => select('b'), () => open('b'))}>
        <button type="button" data-testid="inner" onClick={e => e.stopPropagation()} />
      </div>
      <input data-testid="search" />
    </>,
  )
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.clearAllMocks()
})

const at = (id: string) => screen.getByTestId(id)

it('a tap selects and opens', () => {
  tap(at('a'), 1000)
  expect(select.mock.calls).toEqual([['a']])
  expect(open.mock.calls).toEqual([['a']])
})

it('a tap does more than the double click where the row says so', () => {
  const more = vi.fn()
  render(<div data-testid="c" {...tapOpens(() => select('c'), () => open('c'), more)} />)
  tap(at('c'), 1000)
  expect(more).toHaveBeenCalledTimes(1)
  expect(open).not.toHaveBeenCalled()
  cleanup()
  mainPointer('mouse')
  render(<div data-testid="c" {...tapOpens(() => select('c'), () => open('c'), more)} />)
  fireEvent.doubleClick(at('c'))
  expect(open.mock.calls).toEqual([['c']])
  expect(more).toHaveBeenCalledTimes(1)
})

it('the second half of a double tap does nothing, also on the row that came under the finger, and neither does its dblclick', () => {
  tap(at('a'), 1000)
  tap(at('b'), 1000 + DOUBLE_TAP_MS - 1)
  fireEvent.doubleClick(at('b'))
  expect(select.mock.calls).toEqual([['a']])
  expect(open.mock.calls).toEqual([['a']])
})

it('a tap after the double-tap time opens again', () => {
  tap(at('a'), 1000)
  tap(at('b'), 1000 + DOUBLE_TAP_MS)
  expect(open.mock.calls).toEqual([['a'], ['b']])
})

it('a double tap on a control inside the row, the first press of the page, opens neither the row nor one that came under the finger', () => {
  tap(at('inner'), 1000)
  tap(at('inner'), 1100)
  fireEvent.doubleClick(at('inner'))
  expect(open).not.toHaveBeenCalled()
  tap(at('a'), 1200)
  expect(open).not.toHaveBeenCalled()
})

it.each([
  ['a popup Back closes', () => {}],
  ['a card Back passes by', 'not-a-layer' as const],
])('a tap that closes %s only selects; the next one opens', (_what, onBack) => {
  render(<Popup onBack={onBack} />)
  tap(at('a'), 1000)
  expect(screen.queryByTestId('popup')).toBeNull()
  expect(select.mock.calls).toEqual([['a']])
  expect(open).not.toHaveBeenCalled()
  tap(at('a'), 2000)
  expect(open.mock.calls).toEqual([['a']])
})

it('a popup that stays open through the press, as a notice does, does not keep the row from opening', () => {
  render(<FloatingLayer anchor={{ kind: 'point', x: 0, y: 0 }} onBack={() => {}} />)
  tap(at('a'), 1000)
  expect(open.mock.calls).toEqual([['a']])
})

it('a tap that ends a name edit only selects; one that leaves a field that stays opens', () => {
  render(<NameField />)
  act(() => at('name').focus())
  tap(at('a'), 1000)
  expect(screen.queryByTestId('name')).toBeNull()
  expect(open).not.toHaveBeenCalled()
  act(() => at('search').focus())
  tap(at('a'), 2000)
  expect(open.mock.calls).toEqual([['a']])
})

const click = (id: string) => {
  fireEvent.pointerDown(at(id), { pointerType: 'mouse' })
  fireEvent.mouseDown(at(id))
  fireEvent.click(at(id))
}

it('with a mouse a click only selects and a double click opens', () => {
  tap(at('a'), 1000)
  vi.clearAllMocks()
  click('a')
  click('a')
  expect(select).toHaveBeenCalledTimes(2)
  expect(open).not.toHaveBeenCalled()
  fireEvent.doubleClick(at('a'))
  expect(open).toHaveBeenCalledTimes(1)
})

it('where the main pointer is a mouse, a touch counts as its click: a tap selects, a double tap opens', () => {
  mainPointer('mouse')
  tap(at('a'), 1000)
  tap(at('a'), 1100)
  expect(select).toHaveBeenCalledTimes(2)
  expect(open).not.toHaveBeenCalled()
  fireEvent.doubleClick(at('a'))
  expect(open).toHaveBeenCalledTimes(1)
})
