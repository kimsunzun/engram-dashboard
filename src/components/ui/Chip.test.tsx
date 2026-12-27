import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Chip } from './Chip'

afterEach(cleanup)

describe('Chip', () => {
  it('without an action it is only a word', () => {
    render(<Chip testId="tag">claude</Chip>)
    expect(screen.queryByRole('button')).toBeNull()
    expect(screen.getByTestId('tag').textContent).toBe('claude')
  })

  it('with an action it is a button; `selected` makes it an on/off one', () => {
    const run = vi.fn()
    const { rerender } = render(<Chip onClick={run}>claude</Chip>)
    const chip = screen.getByRole('button', { name: 'claude' })
    expect(chip.hasAttribute('aria-pressed')).toBe(false)
    fireEvent.click(chip)
    expect(run).toHaveBeenCalledTimes(1)
    rerender(
      <Chip onClick={run} selected={false}>
        claude
      </Chip>,
    )
    expect(chip.getAttribute('aria-pressed')).toBe('false')
    rerender(
      <Chip onClick={run} selected>
        claude
      </Chip>,
    )
    expect(chip.getAttribute('aria-pressed')).toBe('true')
  })
})
