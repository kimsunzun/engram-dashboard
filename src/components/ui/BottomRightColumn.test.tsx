// The bottom-right column's one seam: items placed by their order, replaced by id, taken out by the returned function.

import { act, cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'

import { BottomRightColumn, registerColumnItem } from './BottomRightColumn'

const offs: (() => void)[] = []
afterEach(() => {
  cleanup()
  for (const off of offs.splice(0)) off()
})

function texts(): string[] {
  return screen.queryAllByTestId('item').map((node) => node.textContent ?? '')
}

describe('BottomRightColumn', () => {
  it('places items by order, lower first, whatever the registration order', () => {
    offs.push(registerColumnItem({ id: 'b', order: 20, render: () => <p data-testid="item">late</p> }))
    offs.push(registerColumnItem({ id: 'a', order: 10, render: () => <p data-testid="item">early</p> }))
    render(<BottomRightColumn />)
    expect(texts()).toEqual(['early', 'late'])
  })

  it('an item registered while mounted shows; its off takes it out; the same id replaces', () => {
    render(<BottomRightColumn />)
    let off = () => {}
    act(() => {
      off = registerColumnItem({ id: 'a', order: 10, render: () => <p data-testid="item">one</p> })
    })
    expect(texts()).toEqual(['one'])
    act(() => {
      offs.push(registerColumnItem({ id: 'a', order: 10, render: () => <p data-testid="item">two</p> }))
    })
    expect(texts()).toEqual(['two'])
    // The replaced registration's off no longer removes the item that replaced it.
    act(() => off())
    expect(texts()).toEqual(['two'])
    act(() => offs.splice(0).forEach((f) => f()))
    expect(texts()).toEqual([])
  })
})
