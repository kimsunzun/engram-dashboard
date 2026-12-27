// The copy button of a code block: hidden at rest, shown by the pointer and by the keyboard (ADR-0546). jsdom paints no state, so the two are asserted by class.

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
})
