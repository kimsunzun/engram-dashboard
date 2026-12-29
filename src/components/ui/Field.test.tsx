import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { createRef, useState } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Checkbox, SearchField, SelectButton, TextArea, TextField } from './Field'
import { PressHoldContext } from './pressHold'

afterEach(cleanup)

/** The texts an element is described by, in order. */
const describedBy = (el: HTMLElement) =>
  (el.getAttribute('aria-describedby') ?? '')
    .split(' ')
    .filter(Boolean)
    .map(id => document.getElementById(id)?.textContent)

describe.each([
  ['TextField', TextField],
  ['TextArea', TextArea],
] as const)('%s', (_name, Field) => {
  it('is named by its label and described by its error, then its help', () => {
    const { rerender } = render(<Field label="ID" help="64 digits." testId="id" />)
    const field = screen.getByRole('textbox', { name: 'ID' })
    expect(describedBy(field)).toEqual(['64 digits.'])
    expect(field.hasAttribute('aria-invalid')).toBe(false)
    expect(screen.queryByRole('alert')).toBeNull()
    rerender(<Field label="ID" help="64 digits." error="Not a valid ID." testId="id" />)
    expect(field.getAttribute('aria-invalid')).toBe('true')
    expect(describedBy(field)).toEqual(['Not a valid ID.', '64 digits.'])
    const error = screen.getByRole('alert')
    expect(error).toBe(screen.getByTestId('id-error'))
    // The mark that tells an error without colour (e-ink); it is not part of what is read.
    const icon = error.firstElementChild
    expect(icon?.matches('svg.lucide-octagon-alert[aria-hidden="true"]')).toBe(true)
    expect(icon?.nextSibling?.textContent).toBe('Not a valid ID.')
    expect(screen.getByTestId('id')).toBe(field)
  })

  it("keeps the caller's own id and description", () => {
    render(
      <>
        <Field label="Name" id="name" aria-describedby="note" error="Taken." />
        <p id="note">A note.</p>
      </>,
    )
    const field = screen.getByLabelText('Name')
    expect(field.id).toBe('name')
    expect(describedBy(field)).toEqual(['A note.', 'Taken.'])
  })

  it('disabled: it cannot be edited but keeps the focus', () => {
    const { rerender } = render(<Field label="Address" defaultValue="10.0.0.2" />)
    const field = screen.getByLabelText('Address') as HTMLInputElement
    field.focus()
    rerender(<Field label="Address" defaultValue="10.0.0.2" disabled />)
    expect(document.activeElement).toBe(field)
    expect(field.readOnly).toBe(true)
    expect(field.getAttribute('aria-disabled')).toBe('true')
  })

  it('readOnly while it waits: not marked unavailable', () => {
    render(<Field label="Address" readOnly />)
    const field = screen.getByLabelText('Address') as HTMLInputElement
    expect(field.readOnly).toBe(true)
    expect(field.hasAttribute('aria-disabled')).toBe(false)
  })
})

describe('SearchField', () => {
  function Search({ onChange }: { onChange?: (v: string) => void }) {
    const [value, setValue] = useState('')
    return (
      <SearchField
        label="Search skills"
        value={value}
        onChange={v => {
          onChange?.(v)
          setValue(v)
        }}
      />
    )
  }

  it('is a search box named by its label, which is also its placeholder', () => {
    render(<Search />)
    const field = screen.getByRole('searchbox', { name: 'Search skills' }) as HTMLInputElement
    expect(field.placeholder).toBe('Search skills')
  })

  it('the clear button shows once there is text; it empties the field and gives it the focus', () => {
    const onChange = vi.fn()
    render(<Search onChange={onChange} />)
    const field = screen.getByRole('searchbox') as HTMLInputElement
    expect(screen.queryByRole('button', { name: 'Clear search' })).toBeNull()
    fireEvent.change(field, { target: { value: 'rules' } })
    const clear = screen.getByRole('button', { name: 'Clear search' })
    clear.focus()
    fireEvent.click(clear)
    expect(onChange).toHaveBeenLastCalledWith('')
    expect(field.value).toBe('')
    expect(document.activeElement).toBe(field)
    expect(screen.queryByRole('button', { name: 'Clear search' })).toBeNull()
  })

  it('disabled or read-only it cannot be cleared; disabled it keeps the focus', () => {
    const view = (state: { disabled?: boolean; readOnly?: boolean }) => <SearchField label="Search" value="rules" onChange={() => {}} {...state} />
    const { rerender } = render(view({}))
    const field = screen.getByRole('searchbox') as HTMLInputElement
    field.focus()
    expect(screen.queryByRole('button')).not.toBeNull()
    rerender(view({ readOnly: true }))
    expect(screen.queryByRole('button')).toBeNull()
    expect(field.readOnly).toBe(true)
    expect(field.hasAttribute('aria-disabled')).toBe(false)
    rerender(view({ disabled: true }))
    expect(screen.queryByRole('button')).toBeNull()
    expect(field.readOnly).toBe(true)
    expect(field.getAttribute('aria-disabled')).toBe('true')
    expect(field.disabled).toBe(false)
    expect(document.activeElement).toBe(field)
  })

  it("the caller's ref gets the input", () => {
    const ref = createRef<HTMLInputElement>()
    render(<SearchField ref={ref} label="Search" value="" onChange={() => {}} />)
    expect(ref.current).toBe(screen.getByRole('searchbox'))
  })
})

describe('SelectButton', () => {
  it('says whether its list is open, and reads its row name and then its value', () => {
    const open = vi.fn()
    const view = (isOpen: boolean) => (
      <>
        <span id="row">Preset for new agents</span>
        <SelectButton open={isOpen} aria-labelledby="row" onClick={open}>
          Default
        </SelectButton>
      </>
    )
    const { rerender } = render(view(false))
    const button = screen.getByRole('button', { name: 'Preset for new agents Default' })
    expect(button.getAttribute('aria-haspopup')).toBe('listbox')
    expect(button.getAttribute('aria-expanded')).toBe('false')
    fireEvent.click(button)
    expect(open).toHaveBeenCalledTimes(1)
    rerender(view(true))
    expect(button.getAttribute('aria-expanded')).toBe('true')
  })
})

describe('Checkbox', () => {
  it('a press on its label turns it; disabled, a press changes nothing and it keeps the focus', () => {
    const onChange = vi.fn()
    const view = (disabled: boolean) => (
      <Checkbox checked={false} onChange={onChange} disabled={disabled}>
        Do not ask me again
      </Checkbox>
    )
    const { rerender } = render(view(false))
    const box = screen.getByRole('checkbox', { name: 'Do not ask me again' })
    fireEvent.click(screen.getByText('Do not ask me again'))
    expect(onChange.mock.calls).toEqual([[true]])
    box.focus()
    rerender(view(true))
    fireEvent.click(box)
    expect(onChange).toHaveBeenCalledTimes(1)
    expect(document.activeElement).toBe(box)
    expect(box.getAttribute('aria-disabled')).toBe('true')
  })

  it('in a dialog that holds presses it looks and reads unavailable, and is itself again after', () => {
    const view = (held: boolean) => (
      <PressHoldContext.Provider value={held}>
        <Checkbox checked={false} onChange={() => {}}>
          Do not ask me again
        </Checkbox>
      </PressHoldContext.Provider>
    )
    const { rerender } = render(view(true))
    const box = screen.getByRole('checkbox')
    const looks = () => [box.getAttribute('aria-disabled'), box.closest('label')!.hasAttribute('data-disabled')]
    expect(looks()).toEqual(['true', true])
    rerender(view(false))
    expect(looks()).toEqual([null, false])
  })

  it('disabled: a press on the box or its label does not reach the row around it', () => {
    const row = vi.fn()
    render(
      <div onClick={row} onDoubleClick={row}>
        <Checkbox checked onChange={() => {}} disabled>
          Fixed
        </Checkbox>
      </div>,
    )
    for (const el of [screen.getByRole('checkbox'), screen.getByText('Fixed')]) {
      fireEvent.click(el)
      fireEvent.doubleClick(el)
    }
    expect(row).not.toHaveBeenCalled()
  })
})
