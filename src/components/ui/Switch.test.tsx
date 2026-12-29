import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Switch } from './Switch'

afterEach(cleanup)

describe('Switch', () => {
  it('reads as on or off and asks for the other state', () => {
    const onChange = vi.fn()
    const { rerender } = render(<Switch checked={false} onChange={onChange} aria-label="Local network" />)
    const control = screen.getByRole('switch', { name: 'Local network' })
    expect(control.getAttribute('aria-checked')).toBe('false')
    fireEvent.click(control)
    rerender(<Switch checked onChange={onChange} aria-label="Local network" />)
    expect(control.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(control)
    expect(onChange.mock.calls).toEqual([[true], [false]])
  })

  it('busy: says so and can still be pressed; disabled: a press asks for nothing and the focus stays', () => {
    const onChange = vi.fn()
    const { rerender } = render(<Switch checked={false} busy onChange={onChange} aria-label="Local network" />)
    const control = screen.getByRole('switch')
    expect(control.getAttribute('aria-busy')).toBe('true')
    fireEvent.click(control)
    expect(onChange).toHaveBeenCalledTimes(1)
    control.focus()
    rerender(<Switch checked={false} disabled onChange={onChange} aria-label="Local network" />)
    fireEvent.click(control)
    expect(onChange).toHaveBeenCalledTimes(1)
    expect(control.getAttribute('aria-disabled')).toBe('true')
    expect(document.activeElement).toBe(control)
  })
})
