// NoticeBand — the one look of every band: severity surface and icon, the text cell, the action, ✕. What each notice says and remembers is tested with that notice.
// jsdom cannot measure size — the lines and the narrow width are asserted by class.

import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import NoticeBand from './NoticeBand'

afterEach(cleanup)

const classes = (el: Element | null | undefined) => (el?.getAttribute('class') ?? '').split(' ')

describe('NoticeBand', () => {
  it.each([
    ['danger', 'lucide-octagon-alert', 'text-[color:var(--status-danger)]'],
    ['warning', 'lucide-triangle-alert', 'text-[color:var(--status-blocked)]'],
  ] as const)('%s has its own surface, line colour and icon shape, and no left bar', (severity, shape, colour) => {
    render(
      <NoticeBand severity={severity} role="alert" dismissLabel="close" onDismiss={() => {}}>
        text
      </NoticeBand>,
    )
    const band = screen.getByRole('alert')
    expect(classes(band)).toEqual(
      expect.arrayContaining([`bg-[var(--band-${severity}-bg)]`, `border-[color:var(--band-${severity}-border)]`]),
    )
    expect(band.style.borderLeft).toBe('')
    const icon = band.querySelector('svg')
    expect(classes(icon)).toEqual(expect.arrayContaining([shape, colour]))
    // Role and text already say it.
    expect(icon?.getAttribute('aria-hidden')).toBe('true')
  })

  it('has a line below, and one above only as the first of the stack', () => {
    render(
      <NoticeBand severity="danger" role="alert" dismissLabel="close" onDismiss={() => {}}>
        text
      </NoticeBand>,
    )
    const own = classes(screen.getByRole('alert'))
    expect(own).toEqual(expect.arrayContaining(['border-b', 'first:border-t']))
    expect(own).not.toContain('border-t')
    expect(own).not.toContain('border-y')
  })

  it('puts the action right after the text and ✕ at the far right', () => {
    render(
      <NoticeBand
        severity="danger"
        role="alert"
        action={{ label: 'Do it', busy: false, onClick: () => {} }}
        dismissLabel="close"
        onDismiss={() => {}}
      >
        text
      </NoticeBand>,
    )
    const band = screen.getByRole('alert')
    const action = screen.getByRole('button', { name: 'Do it' })
    const dismiss = screen.getByRole('button', { name: 'close' })
    expect([...band.children]).toEqual([band.firstElementChild, action, dismiss])
    expect(band.firstElementChild?.textContent).toBe('text')
    // The text cell does not grow, so the action follows the text; the free space goes before ✕.
    expect(classes(band.firstElementChild)).not.toContain('flex-1')
    expect(classes(dismiss)).toContain('ml-auto')
  })

  it('at a narrow width only the text gives way — it wraps anywhere, the buttons keep their size', () => {
    render(
      <NoticeBand
        severity="warning"
        role="status"
        action={{ label: 'Do it', busy: false, onClick: () => {} }}
        dismissLabel="close"
        onDismiss={() => {}}
      >
        text
      </NoticeBand>,
    )
    expect(classes(screen.getByRole('status').firstElementChild)).toEqual(expect.arrayContaining(['min-w-0', 'break-keep', 'wrap-anywhere']))
    expect(screen.getAllByRole('button').map(b => classes(b).includes('shrink-0'))).toEqual([true, true])
  })

  it('a busy action is disabled and says so; ✕ stays on', () => {
    const onClick = vi.fn()
    const onDismiss = vi.fn()
    const band = (busy: boolean) => (
      <NoticeBand severity="danger" role="alert" action={{ label: 'Do it', busy, onClick }} dismissLabel="close" onDismiss={onDismiss}>
        text
      </NoticeBand>
    )
    const { rerender } = render(band(false))
    const action = screen.getByRole('button', { name: 'Do it' })
    expect([action.getAttribute('aria-disabled'), action.getAttribute('aria-busy')]).toEqual([null, null])
    fireEvent.click(action)
    expect(onClick).toHaveBeenCalledTimes(1)

    rerender(band(true))
    expect([action.getAttribute('aria-disabled'), action.getAttribute('aria-busy')]).toEqual(['true', 'true'])
    fireEvent.click(action)
    expect(onClick).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByRole('button', { name: 'close' }))
    expect(onDismiss).toHaveBeenCalledTimes(1)
  })
})
