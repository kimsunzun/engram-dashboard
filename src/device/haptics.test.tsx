import { cleanup, fireEvent, render } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'

import ContextMenu from '../components/ui/ContextMenu'
import { longPress, mainPointer } from './testing/finger'

const vibrate = vi.fn(() => true)
Object.defineProperty(navigator, 'vibrate', { configurable: true, value: vibrate })

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vibrate.mockClear()
})

const menu = () => render(<ContextMenu x={0} y={0} onClose={() => {}} items={[{ id: 'a', label: 'A' }]} />)

it('a menu a finger opens ticks once; one a mouse opens does not, beside a finger too', () => {
  mainPointer('finger')
  longPress(document.body)
  menu()
  expect(vibrate).toHaveBeenCalledTimes(1)
  cleanup()
  fireEvent.pointerDown(document.body, { pointerType: 'mouse' })
  menu()
  expect(vibrate).toHaveBeenCalledTimes(1)
})
