// The copy button of a code block: hidden at rest, shown by the pointer, by the keyboard (ADR-0546) and by a failed copy. jsdom paints no state, so these are asserted by class.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { t } from '../../../i18n'
import { Markdown } from './Markdown'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const mount = () => render(<Markdown markdown={'```ts\nconst a = 1\n```'} />)

describe('CopyButton', () => {
  it('stands inside the code block, reachable by Tab, and shows on hover of the block and on keyboard focus', () => {
    const { container } = mount()
    const button = screen.getByRole('button', { name: t('common.codeCopy') })
    const classes = button.className.split(' ')
    expect(classes).toContain('opacity-0')
    expect(classes).toEqual(expect.arrayContaining(['group-hover:opacity-100', 'focus-visible:opacity-100']))
    expect(button.parentElement!.className.split(' ')).toContain('group')
    expect(button.parentElement!.contains(container.querySelector('pre'))).toBe(true)
    expect(button.tabIndex).toBe(0)
  })

  it('copies the code and says so', async () => {
    const writeText = vi.fn(async (_text: string) => {})
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
    mount()
    await act(async () => void fireEvent.click(screen.getByRole('button', { name: t('common.codeCopy') })))
    expect(writeText).toHaveBeenCalledWith('const a = 1\n')
    expect(screen.getByRole('button', { name: t('common.copied') })).toBeTruthy()
  })

  // T-340 (5)
  it('says that a copy failed, also without the pointer on the block, each time for the whole time, then rests again', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText: async () => Promise.reject(new Error('refused (test)')) } })
      mount()
      const button = screen.getByRole('button', { name: t('common.codeCopy') })
      const press = () => act(async () => void fireEvent.click(button))
      const classes = () => button.className.split(' ')
      const failed = () => {
        expect(button.getAttribute('aria-label')).toBe(t('common.copyFailed'))
        expect(button.title).toBe(t('common.copyFailed'))
        expect(button.hasAttribute('data-danger')).toBe(true)
        expect(classes()).toContain('opacity-100')
        expect(classes()).not.toContain('opacity-0')
      }
      await press()
      failed()
      act(() => void vi.advanceTimersByTime(1000))
      await press()
      act(() => void vi.advanceTimersByTime(1499))
      failed()
      act(() => void vi.advanceTimersByTime(1))
      expect(button.getAttribute('aria-label')).toBe(t('common.codeCopy'))
      expect(button.hasAttribute('data-danger')).toBe(false)
      expect(classes()).toContain('opacity-0')
    } finally {
      warn.mockRestore()
      vi.useRealTimers()
    }
  })
})
