import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import type { DaemonWait } from './daemonWait'
import { SendButton } from './SendButton'

afterEach(cleanup)

const waitOf = (over: Partial<DaemonWait> = {}): DaemonWait => ({ run: vi.fn(), waiting: false, showing: false, tag: null, ...over })

describe('SendButton', () => {
  const button = (wait: DaemonWait) => <SendButton wait={wait} tag="yes" label="Allow" busyLabel="Allowing…" testId="btn" onClick={() => {}} />

  it('is off while its group waits, and says so only once its own run shows', () => {
    const { rerender } = render(button(waitOf({ waiting: true, tag: 'yes' })))
    const btn = screen.getByTestId('btn')
    expect([btn.textContent, btn.getAttribute('aria-disabled'), btn.getAttribute('aria-busy')]).toEqual(['Allow', 'true', 'true'])
    rerender(button(waitOf({ waiting: true, showing: true, tag: 'yes' })))
    expect(btn.textContent).toBe('Allowing…')
    rerender(button(waitOf({ waiting: true, showing: true, tag: 'no' })))
    expect([btn.textContent, btn.getAttribute('aria-disabled'), btn.getAttribute('aria-busy')]).toEqual(['Allow', 'true', null])
  })
})
