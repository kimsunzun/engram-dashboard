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

  it('held: it looks and reads unavailable, takes no press and keeps the focus', () => {
    const onClick = vi.fn()
    const view = (held: boolean) => <DisclosureButton open={false} held={held} onClick={onClick}>Details</DisclosureButton>
    const { rerender } = render(view(true))
    const head = screen.getByRole('button', { name: 'Details' }) as HTMLButtonElement
    head.focus()
    fireEvent.click(head)
    expect(onClick).not.toHaveBeenCalled()
    expect([head.getAttribute('aria-disabled'), head.disabled, head.style.opacity]).toEqual(['true', false, 'var(--row-dimmed-opacity)'])
    rerender(view(false))
    expect([head.hasAttribute('aria-disabled'), head.style.opacity, document.activeElement === head]).toEqual([false, '', true])
    fireEvent.click(head)
    expect(onClick).toHaveBeenCalledTimes(1)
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
