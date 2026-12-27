import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { DOUBLE_TAP_MS, resetTapsForTest, tapOpens } from './tapOpen'
import { tap } from './testing/finger'

const select = vi.fn()
const open = vi.fn()

beforeEach(() => {
  resetTapsForTest()
  render(
    <>
      <div data-testid="a" {...tapOpens(() => select('a'), () => open('a'))} />
      <div data-testid="b" {...tapOpens(() => select('b'), () => open('b'))} />
    </>,
  )
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('a tap selects and opens', () => {
  tap(screen.getByTestId('a'), 1000)
  expect(select.mock.calls).toEqual([['a']])
  expect(open.mock.calls).toEqual([['a']])
})

it('the second half of a double tap does nothing, also on the row that came under the finger, and neither does its dblclick', () => {
  tap(screen.getByTestId('a'), 1000)
  tap(screen.getByTestId('b'), 1000 + DOUBLE_TAP_MS - 1)
  fireEvent.doubleClick(screen.getByTestId('b'))
  expect(select.mock.calls).toEqual([['a']])
  expect(open.mock.calls).toEqual([['a']])
})

it('a tap after the double-tap time opens again', () => {
  tap(screen.getByTestId('a'), 1000)
  tap(screen.getByTestId('b'), 1000 + DOUBLE_TAP_MS)
  expect(open.mock.calls).toEqual([['a'], ['b']])
})

it('with a mouse a click only selects and a double click opens', () => {
  const a = screen.getByTestId('a')
  tap(a, 1000)
  vi.clearAllMocks()
  fireEvent.click(a, { detail: 1 })
  fireEvent.click(a, { detail: 2 })
  expect(select).toHaveBeenCalledTimes(2)
  expect(open).not.toHaveBeenCalled()
  fireEvent.doubleClick(a)
  expect(open).toHaveBeenCalledTimes(1)
})
