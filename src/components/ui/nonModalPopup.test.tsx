import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
// ADR-0530: registers `popup.close` and its `popup` / `global` Esc rows.
import '../../keymap/coreBindings'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { useNonModalPopup } from './nonModalPopup'

const onEscape = vi.fn()
const onFocusLeft = vi.fn()

function Host({ open = true, name = 'popup' }: { open?: boolean; name?: string }) {
  const popup = useRef<HTMLDivElement>(null)
  const owner = useRef<HTMLButtonElement>(null)
  useNonModalPopup({ popup, owner, open, onEscape: () => onEscape(name), onFocusLeft })
  return (
    <>
      <button ref={owner} data-testid={`${name}-owner`} />
      <div ref={popup} data-testid={name} data-engram-overlay="1">
        <button data-testid={`${name}-inside`} />
      </div>
      <button data-testid={`${name}-outside`} />
    </>
  )
}

const focus = (testId: string) => act(() => screen.getByTestId(testId).focus())
const esc = () => fireEvent.keyDown(document.activeElement!, { key: 'Escape' })

let dispose: (() => void) | null = null
beforeEach(() => {
  onEscape.mockClear()
  onFocusLeft.mockClear()
  dispose = installKeybindings(fakeKeybindingsClient().client)
})
afterEach(() => {
  cleanup()
  dispose?.()
  dispose = null
})

describe('useNonModalPopup (ADR-0530 decision 1)', () => {
  it('is a registered open popup while open, and not after it closed or went away', () => {
    const view = render(<Host />)
    expect(topmostOpenPopup()?.element).toBe(screen.getByTestId('popup'))
    view.rerender(<Host open={false} />)
    expect(topmostOpenPopup()).toBeUndefined()
    view.rerender(<Host />)
    expect(topmostOpenPopup()?.element).toBe(screen.getByTestId('popup'))
    view.unmount()
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('tells when the focus goes outside it and its owner, not when it moves between them', () => {
    const view = render(<Host />)
    focus('popup-inside')
    focus('popup-owner')
    focus('popup-inside')
    expect(onFocusLeft).not.toHaveBeenCalled()
    focus('popup-outside')
    expect(onFocusLeft).toHaveBeenCalledTimes(1)
    view.rerender(<Host open={false} />)
    focus('popup-inside')
    focus('popup-outside')
    expect(onFocusLeft).toHaveBeenCalledTimes(1)
  })

  it.each(['popup-inside', 'popup-owner', null])('Esc closes it with the focus on %s (null = the body)', where => {
    render(<Host />)
    if (where !== null) focus(where)
    else expect(document.activeElement).toBe(document.body)
    esc()
    expect(onEscape.mock.calls).toEqual([['popup']])
  })

  it('a render of its host keeps its place: Esc from the body closes the one opened last', () => {
    const both = () => (
      <>
        <Host name="first" />
        <Host name="second" />
      </>
    )
    const view = render(both())
    view.rerender(both())
    esc()
    expect(onEscape.mock.calls).toEqual([['second']])
  })
})
