// A settings group that is off (`SettingsGroup`'s `off`): the shared controls in it are unavailable without their caller saying so. A key press on a button
//   reaches the page as a click, which jsdom does not make by itself, and so does a script's: `press` is all of them.
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import type { ReactElement, ReactNode } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Button, IconButton, TextLink } from './Button'
import { Chip } from './Chip'
import { DisclosureButton } from './DisclosureButton'
import { Checkbox, SearchField, SelectButton, TextArea, TextField } from './Field'
import { Modal } from './Modal'
import { RowMenu } from './RowMenu'
import { SettingsGroup, SettingsRow, StaysOn } from './SettingsParts'
import { Switch } from './Switch'

afterEach(cleanup)

const group = (off: boolean | undefined, children: ReactNode) => (
  <SettingsGroup title="Other PCs" off={off}>
    <SettingsRow name="laptop" control={children} />
  </SettingsGroup>
)
const press = (el: HTMLElement) => {
  fireEvent.pointerDown(el)
  fireEvent.mouseDown(el)
  fireEvent.keyDown(el, { key: 'Enter' })
  fireEvent.keyDown(el, { key: ' ' })
  act(() => el.click())
  fireEvent.doubleClick(el)
}

describe('a control in a group that is off', () => {
  it.each<[string, (act: () => void) => ReactElement, string]>([
    ['button', act => <Button onClick={act}>x</Button>, 'button'],
    ['icon button', act => <IconButton label="x" onClick={act}>x</IconButton>, 'button'],
    ['link', act => <TextLink onClick={act}>x</TextLink>, 'button'],
    ['switch', act => <Switch aria-label="x" checked={false} onChange={act} />, 'switch'],
    ['select button', act => <SelectButton open={false} onClick={act}>x</SelectButton>, 'button'],
    ['checkbox', act => <Checkbox checked={false} onChange={act} />, 'checkbox'],
    ['chip', act => <Chip onClick={act}>x</Chip>, 'button'],
  ])('%s: a press does nothing and it reads as unavailable; what stays on, and one in a group that is on, takes it', (_what, control, role) => {
    const onPress = vi.fn()
    const { rerender } = render(group(true, control(onPress)))
    const el = () => screen.getByRole(role)
    press(el())
    expect(onPress).not.toHaveBeenCalled()
    expect(el().getAttribute('aria-disabled')).toBe('true')

    rerender(group(true, <StaysOn>{control(onPress)}</StaysOn>))
    press(el())
    expect(onPress).toHaveBeenCalledTimes(1)
    expect(el().hasAttribute('aria-disabled')).toBe(false)

    rerender(group(undefined, control(onPress)))
    press(el())
    expect(onPress).toHaveBeenCalledTimes(2)
  })

  it.each<[string, (heard: { onKeyDown: () => void; onBlur: () => void }) => ReactElement, string]>([
    ['text field', heard => <TextField aria-label="x" value="relay.example" onChange={() => {}} {...heard} />, 'textbox'],
    ['text area', heard => <TextArea aria-label="x" value="relay.example" onChange={() => {}} {...heard} />, 'textbox'],
    ['search field', heard => <SearchField label="x" value="relay.example" onChange={() => {}} {...heard} />, 'searchbox'],
  ])('%s: it keeps its value, takes no text, and its caller hears neither Enter nor that it was left', (_what, field, role) => {
    const heard = { onKeyDown: vi.fn(), onBlur: vi.fn() }
    const { onKeyDown, onBlur } = heard
    const { rerender } = render(group(false, field(heard)))
    const el = () => screen.getByRole<HTMLInputElement>(role)
    const leave = () => act(() => (el().focus(), el().blur()))
    // The group turns off while the focus is in the field.
    act(() => el().focus())
    rerender(group(true, field(heard)))
    fireEvent.keyDown(el(), { key: 'Enter' })
    act(() => el().blur())
    leave()
    expect(onKeyDown).not.toHaveBeenCalled()
    expect(onBlur).not.toHaveBeenCalled()
    expect([el().value, el().readOnly, el().getAttribute('aria-disabled')]).toEqual(['relay.example', true, 'true'])
    // The clear button of a search field.
    expect(screen.queryByRole('button')).toBeNull()

    rerender(group(false, field(heard)))
    fireEvent.keyDown(el(), { key: 'Enter' })
    leave()
    expect(onKeyDown).toHaveBeenCalledTimes(1)
    expect(onBlur).toHaveBeenCalledTimes(1)
    expect([el().readOnly, el().hasAttribute('aria-disabled')]).toEqual([false, false])
  })

  it('a detail still opens: that changes nothing', () => {
    const onPress = vi.fn()
    render(group(true, <DisclosureButton open={false} onClick={onPress}>Details</DisclosureButton>))
    press(screen.getByRole('button', { name: 'Details' }))
    expect(onPress).toHaveBeenCalledTimes(1)
  })

  it('a row that is off alone: its control and its words, not the row beside it', () => {
    const onPress = vi.fn()
    render(
      <SettingsGroup title="This PC">
        <SettingsRow testId="off" name="Name" off control={<Button onClick={onPress}>a</Button>} />
        <SettingsRow testId="on" name="ID" control={<Button onClick={onPress}>b</Button>} />
      </SettingsGroup>,
    )
    press(screen.getByRole('button', { name: 'a' }))
    expect(onPress).not.toHaveBeenCalled()
    press(screen.getByRole('button', { name: 'b' }))
    expect(onPress).toHaveBeenCalledTimes(1)
    expect([screen.getByTestId('off').hasAttribute('data-off'), screen.getByTestId('on').hasAttribute('data-off')]).toEqual([true, false])
  })

  it('a row that is on in a group that is off is off', () => {
    const onPress = vi.fn()
    render(group(true, <Button onClick={onPress}>x</Button>))
    press(screen.getByRole('button'))
    expect(onPress).not.toHaveBeenCalled()
  })

  it('the action beside the title is off too', () => {
    const onPress = vi.fn()
    render(
      <SettingsGroup title="Other PCs" action={<Button onClick={onPress}>Add PC</Button>} off>
        {null}
      </SettingsGroup>,
    )
    press(screen.getByRole('button', { name: 'Add PC' }))
    expect(onPress).not.toHaveBeenCalled()
  })
})

describe('a row menu', () => {
  const run = vi.fn()
  const items = [
    { id: 'edit', label: 'Edit', onSelect: run },
    { id: 'more', label: 'More', children: [{ id: 'inner', label: 'Inner', onSelect: run }] },
  ]
  const item = (name: string) => screen.getByRole('menuitem', { name })
  afterEach(() => run.mockClear())

  it('does not open in a group that is off, and leaves the focus where its row keeps it', () => {
    const list = document.createElement('div')
    list.tabIndex = -1
    document.body.append(list)
    render(group(true, <RowMenu items={items} returnFocusTo={() => list} />))
    press(screen.getByRole('button'))
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(list)
    list.remove()
  })

  it('that is open when its group turns off runs nothing and opens no submenu', () => {
    const { rerender } = render(group(false, <RowMenu items={items} />))
    fireEvent.click(screen.getByRole('button'))
    rerender(group(true, <RowMenu items={items} />))
    expect(screen.getAllByRole('menuitem').map(el => el.getAttribute('aria-disabled'))).toEqual(['true', 'true'])
    fireEvent.click(item('Edit'))
    fireEvent.mouseEnter(screen.getByRole('menuitem', { name: /More/ }).parentElement!)
    expect(run).not.toHaveBeenCalled()
    expect(screen.queryByText('Inner')).toBeNull()
  })

  it('that stays on opens and runs', () => {
    render(
      group(
        true,
        <StaysOn>
          <RowMenu items={items} />
        </StaysOn>,
      ),
    )
    fireEvent.click(screen.getByRole('button'))
    fireEvent.click(item('Edit'))
    expect(run).toHaveBeenCalledTimes(1)
  })
})

it('a dialog opened from a group that is off answers', () => {
  const onPress = vi.fn()
  render(
    group(
      true,
      <Modal testId="ask" labelledBy="t" onBack={() => {}}>
        <h2 id="t">Remove?</h2>
        <TextField aria-label="Name" />
        <Button onClick={onPress}>Remove</Button>
      </Modal>,
    ),
  )
  fireEvent.click(screen.getByRole('button', { name: 'Remove' }))
  expect(onPress).toHaveBeenCalledTimes(1)
  expect(screen.getByRole<HTMLInputElement>('textbox').readOnly).toBe(false)
})
