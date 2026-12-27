import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { DisclosureButton } from './DisclosureButton'

afterEach(cleanup)

describe('DisclosureButton', () => {
  it('says whether it is open and turns its chevron; a press goes to the caller', () => {
    const onClick = vi.fn()
    const { rerender } = render(<DisclosureButton open={false} onClick={onClick}>Read</DisclosureButton>)
    const head = screen.getByRole('button', { name: 'Read' })
    expect([head.getAttribute('aria-expanded'), head.querySelector('svg.lucide-chevron-right') !== null]).toEqual(['false', true])
    fireEvent.click(head)
    expect(onClick).toHaveBeenCalledTimes(1)
    rerender(<DisclosureButton open onClick={onClick}>Read</DisclosureButton>)
    expect([head.getAttribute('aria-expanded'), head.querySelector('svg.lucide-chevron-down') !== null]).toEqual(['true', true])
  })

  it('with nothing to open: no chevron, no open state, and a press does nothing', () => {
    const onClick = vi.fn()
    render(<DisclosureButton open={null} onClick={onClick} title="private">Thought</DisclosureButton>)
    const head = screen.getByRole('button', { name: 'Thought' })
    expect([head.hasAttribute('aria-expanded'), head.querySelector('svg'), head.title]).toEqual([false, null, 'private'])
    fireEvent.click(head)
    expect(onClick).not.toHaveBeenCalled()
  })

  it('disabled: it keeps its state and takes no press', () => {
    const onClick = vi.fn()
    render(<DisclosureButton open={false} disabled onClick={onClick}>Run</DisclosureButton>)
    const head = screen.getByRole('button', { name: 'Run' }) as HTMLButtonElement
    expect([head.disabled, head.getAttribute('aria-expanded')]).toEqual([true, 'false'])
    fireEvent.click(head)
    expect(onClick).not.toHaveBeenCalled()
  })
})
