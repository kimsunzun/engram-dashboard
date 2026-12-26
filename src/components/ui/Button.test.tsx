import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { createRef } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Button, IconButton, TextLink } from './Button'
import { PressHoldContext } from './pressHold'

afterEach(cleanup)

describe('Button', () => {
  it('runs its action, and is a plain button so it never sends a form around it', () => {
    const run = vi.fn()
    const submit = vi.fn((e: Event) => e.preventDefault())
    render(
      <form onSubmit={e => submit(e.nativeEvent)}>
        <Button onClick={run}>Copy</Button>
      </form>,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Copy' }))
    expect(run).toHaveBeenCalledTimes(1)
    expect(submit).not.toHaveBeenCalled()
  })

  // R16, and the focus rule of dialogs: `disabled` would drop the focus to the body.
  it('disabled: a press does nothing, the focus stays on it, and its reason is still its tooltip and description', () => {
    const run = vi.fn()
    const view = (disabled: boolean) => (
      <>
        <Button onClick={run} disabled={disabled} title="Turn on the switch first" aria-describedby="why">
          Add
        </Button>
        <p id="why">The switch is off.</p>
      </>
    )
    const { rerender } = render(view(false))
    const button = screen.getByRole('button', { name: 'Add' })
    button.focus()
    rerender(view(true))
    expect(document.activeElement).toBe(button)
    expect(button.getAttribute('aria-disabled')).toBe('true')
    expect(button.hasAttribute('disabled')).toBe(false)
    expect(button.title).toBe('Turn on the switch first')
    expect(button.getAttribute('aria-describedby')).toBe('why')
    fireEvent.click(button)
    expect(run).not.toHaveBeenCalled()
    rerender(view(false))
    expect(button.hasAttribute('aria-disabled')).toBe(false)
    fireEvent.click(button)
    expect(run).toHaveBeenCalledTimes(1)
  })

  it('disabled: a press does not reach the row around it either; enabled, that is up to its own handler', () => {
    const row = { onClick: vi.fn(), onDoubleClick: vi.fn() }
    const view = (disabled: boolean) => (
      <div {...row}>
        <Button disabled={disabled}>Add</Button>
        <IconButton label="Undo" disabled={disabled}>
          x
        </IconButton>
        <TextLink disabled={disabled}>Skip</TextLink>
      </div>
    )
    const { rerender } = render(view(true))
    const pressAll = () =>
      screen.getAllByRole('button').forEach(b => {
        fireEvent.click(b)
        fireEvent.doubleClick(b)
      })
    pressAll()
    expect(row.onClick).not.toHaveBeenCalled()
    expect(row.onDoubleClick).not.toHaveBeenCalled()
    rerender(view(false))
    pressAll()
    expect(row.onClick).toHaveBeenCalledTimes(3)
    expect(row.onDoubleClick).toHaveBeenCalledTimes(3)
  })

  it('a disabled submit button does not send its form', () => {
    render(
      <form>
        <Button type="submit" disabled>
          Add
        </Button>
      </form>,
    )
    expect(fireEvent.click(screen.getByRole('button'))).toBe(false)
  })

  it('busy: cannot be pressed, says it is busy and shows a spinner before its label', () => {
    const run = vi.fn()
    const { rerender } = render(<Button onClick={run}>Save</Button>)
    const button = screen.getByRole('button')
    expect(button.querySelector('svg')).toBeNull()
    expect(button.hasAttribute('aria-busy')).toBe(false)
    rerender(
      <Button onClick={run} busy>
        Saving…
      </Button>,
    )
    expect(button.getAttribute('aria-busy')).toBe('true')
    expect(button.getAttribute('aria-disabled')).toBe('true')
    expect(button.firstElementChild?.tagName.toLowerCase()).toBe('svg')
    expect(button.textContent).toBe('Saving…')
    fireEvent.click(button)
    expect(run).not.toHaveBeenCalled()
  })

  it('takes a ref, a test id and the marker attributes a dialog looks for', () => {
    const ref = createRef<HTMLButtonElement>()
    render(
      <Button ref={ref} testId="deny" data-default-answer="">
        Deny
      </Button>,
    )
    expect(screen.getByTestId('deny')).toBe(ref.current)
    expect(ref.current!.hasAttribute('data-default-answer')).toBe(true)
  })

  // The dialog refuses the press; the button only shows it (`pressHold.ts`).
  it('while the dialog around it holds presses it reads as unavailable and keeps the focus', () => {
    const view = (held: boolean) => (
      <PressHoldContext value={held}>
        <Button>Allow</Button>
      </PressHoldContext>
    )
    const { rerender } = render(view(true))
    const button = screen.getByRole('button', { name: 'Allow' })
    button.focus()
    expect(button.getAttribute('aria-disabled')).toBe('true')
    rerender(view(false))
    expect(button.hasAttribute('aria-disabled')).toBe(false)
    expect(document.activeElement).toBe(button)
  })
})

describe('IconButton', () => {
  it('its label is its name and its tooltip; a title can say more', () => {
    const { rerender } = render(<IconButton label="Undo">x</IconButton>)
    const button = screen.getByRole('button', { name: 'Undo' })
    expect(button.title).toBe('Undo')
    rerender(
      <IconButton label="Undo" title="Undo (Ctrl+Z)">
        x
      </IconButton>,
    )
    expect(screen.getByRole('button', { name: 'Undo' }).title).toBe('Undo (Ctrl+Z)')
  })

  it('disabled: a press does nothing', () => {
    const run = vi.fn()
    render(
      <IconButton label="Undo" disabled onClick={run}>
        x
      </IconButton>,
    )
    fireEvent.click(screen.getByRole('button'))
    expect(run).not.toHaveBeenCalled()
  })
})

describe('TextLink', () => {
  it('is a button that runs its action, and does nothing while busy', () => {
    const run = vi.fn()
    const { rerender } = render(<TextLink onClick={run}>Don't save</TextLink>)
    const link = screen.getByRole('button', { name: "Don't save" })
    fireEvent.click(link)
    expect(run).toHaveBeenCalledTimes(1)
    rerender(
      <TextLink onClick={run} busy>
        Don't save
      </TextLink>,
    )
    fireEvent.click(link)
    expect(run).toHaveBeenCalledTimes(1)
    expect(link.getAttribute('aria-busy')).toBe('true')
  })
})
