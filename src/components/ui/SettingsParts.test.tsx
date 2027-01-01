import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import type { ReactElement, ReactNode } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { TextField } from './Field'
import { SettingsGroup, SettingsPage, SettingsRow, SettingsTabs } from './SettingsParts'
import { Switch } from './Switch'

afterEach(cleanup)

describe('SettingsGroup', () => {
  it('is a region named by its title, with its action beside the title and its note after the rows', () => {
    render(
      <SettingsPage>
        <SettingsGroup title="Other PCs" action={<button>Add PC</button>} note="A note." testId="others">
          <SettingsRow name="laptop" />
        </SettingsGroup>
      </SettingsPage>,
    )
    const group = screen.getByRole('region', { name: 'Other PCs' })
    expect(group).toBe(screen.getByTestId('others'))
    expect(within(group).getByRole('heading', { name: 'Other PCs' })).not.toBeNull()
    expect(within(group).getByRole('button', { name: 'Add PC' })).not.toBeNull()
    expect(group.textContent).toBe('Other PCsAdd PClaptopA note.')
  })

  it('without a title it draws no heading and takes its name from the caller', () => {
    render(
      <SettingsGroup aria-label="Connection">
        <SettingsRow name="Connect with other PCs" />
      </SettingsGroup>,
    )
    expect(screen.getByRole('region', { name: 'Connection' })).not.toBeNull()
    expect(screen.queryByRole('heading')).toBeNull()
  })
})

describe('SettingsRow', () => {
  it('ties its name and description to the control and to what stands under them', () => {
    render(
      <SettingsRow
        name="Relay server"
        description="Connects PCs on other networks."
        control={ids => <Switch checked={false} onChange={() => {}} aria-labelledby={ids.nameId} aria-describedby={ids.descriptionId} />}
      >
        {ids => <TextField aria-labelledby={ids.nameId} />}
      </SettingsRow>,
    )
    const control = screen.getByRole('switch', { name: 'Relay server' })
    expect(document.getElementById(control.getAttribute('aria-describedby')!)?.textContent).toBe('Connects PCs on other networks.')
    expect(screen.getByRole('textbox', { name: 'Relay server' })).not.toBeNull()
  })

  it('has no description id without a description, and shows an error as an alert', () => {
    const seen: (string | undefined)[] = []
    const view = (error?: string) => (
      <SettingsRow
        name="Name"
        testId="row"
        error={error}
        control={ids => {
          seen.push(ids.descriptionId)
          return null
        }}
      />
    )
    const { rerender } = render(view())
    expect(new Set(seen)).toEqual(new Set([undefined]))
    expect(screen.queryByRole('alert')).toBeNull()
    rerender(view('Engram did not answer in time.'))
    expect(screen.getByRole('alert').textContent).toBe('Engram did not answer in time.')
    expect(screen.getByRole('alert')).toBe(screen.getByTestId('row-error'))
  })
})

describe('a row with a field', () => {
  const view = (error?: string) => (
    <SettingsRow
      name="Relay server"
      description="For PCs on other networks."
      testId="row"
      error="Not turned on."
      control={ids => <Switch checked={false} onChange={() => {}} aria-labelledby={ids.nameId} aria-describedby={ids.descriptionId} />}
      field={{
        label: 'Server address',
        help: 'Leave empty to use the default.',
        error,
        testId: 'relay',
        input: props => <TextField {...props} testId="relay" />,
      }}
    />
  )
  const describedBy = (el: HTMLElement) => el.getAttribute('aria-describedby')!.split(' ').map(id => document.getElementById(id)?.textContent)

  it('has all its text above the field, the help line last, and under it only what is wrong', () => {
    render(view('Enter an address.'))
    const field = screen.getByTestId('relay')
    const side = (text: string) =>
      field.compareDocumentPosition(screen.getByText(text)) & Node.DOCUMENT_POSITION_PRECEDING ? 'above' : 'under'
    const texts = ['Relay server', 'For PCs on other networks.', 'Leave empty to use the default.', 'Server address', 'Enter an address.', 'Not turned on.']
    expect(texts.map(side)).toEqual(['above', 'above', 'above', 'above', 'under', 'under'])
    expect(screen.getByTestId('row').textContent).toBe(texts.join(''))
  })

  it('names the field by its label and describes it by its help line, and by the error while there is one', () => {
    const { rerender } = render(view())
    const field = screen.getByRole('textbox', { name: 'Server address' })
    expect(field).toBe(screen.getByTestId('relay'))
    expect([describedBy(field), field.getAttribute('aria-invalid')]).toEqual([['Leave empty to use the default.'], null])
    expect(screen.queryByTestId('relay-error')).toBeNull()
    rerender(view('Enter an address.'))
    expect([describedBy(field), field.getAttribute('aria-invalid')]).toEqual([['Leave empty to use the default.', 'Enter an address.'], 'true'])
    expect(screen.getByTestId('relay-error').getAttribute('role')).toBe('alert')
    expect(screen.getByTestId('relay-help').textContent).toBe('Leave empty to use the default.')
  })

  it('reads the name and the switch before the description and the field', () => {
    render(view('Enter an address.'))
    const order = [screen.getByText('Relay server'), screen.getByRole('switch'), screen.getByText('For PCs on other networks.'), screen.getByTestId('relay-help'), screen.getByTestId('relay'), screen.getByTestId('relay-error')]
    const later = (a: Element, b: Element) => Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING)
    expect(order.slice(1).map((el, i) => later(order[i], el))).toEqual(order.slice(1).map(() => true))
  })

  it('leaves the help line out of what describes its switch', () => {
    render(view())
    expect(describedBy(screen.getByRole('switch', { name: 'Relay server' }))).toEqual(['For PCs on other networks.'])
  })
})

// `cond && <X/>`, an empty text and a list of nothing: a part draws no box, alert or gap for them.
describe.each([
  ['false', false],
  ["''", ''],
  ['null', null],
  ['a list of nothing', [false, null]],
])('no content given as %s', (_what, none) => {
  it('draws the same as leaving it out', () => {
    const html = (node: ReactElement) => {
      const { container } = render(node)
      const out = container.innerHTML.replace(/_r_\w+_/g, 'id')
      cleanup()
      return out
    }
    // An empty description is one that says nothing now (its least height: `uiParts.test.tsx`).
    expect(
      html(
        <SettingsRow name="Name" description={none} error={none} control={() => none}>
          {none}
        </SettingsRow>,
      ),
    ).toBe(html(<SettingsRow name="Name" description={none === '' ? '' : undefined} />))
    expect(
      html(
        <SettingsGroup title={none} action={none} note={none} aria-label="Group">
          {none}
        </SettingsGroup>,
      ),
    ).toBe('<section aria-label="Group" class="ui-settings-group"></section>')
    expect(html(<TextField label={none} help={none} error={none} />)).toBe(html(<TextField />))
    const tabs = (note?: ReactNode) => (
      <SettingsTabs label="s" tabs={[{ id: 'a', title: 'A', note }]} selected="a" onSelect={() => {}} tabId={id => id} panelId="p" />
    )
    expect(html(tabs(none))).toBe(html(tabs()))
  })
})

describe('SettingsTabs', () => {
  const tabs = [
    { id: 'general', title: 'General' },
    { id: 'pc', title: 'PC connection' },
    { id: 'menu', title: 'Context menu', disabled: true, note: 'Coming soon' },
  ]
  const view = (selected: string | undefined, onSelect = vi.fn()) => (
    <SettingsTabs label="Settings" tabs={tabs} selected={selected} onSelect={onSelect} tabId={id => `t-${id}`} panelId="panel" />
  )

  it('marks the selected tab, which alone points at the panel; a press asks for a tab', () => {
    const onSelect = vi.fn()
    render(view('pc', onSelect))
    expect(screen.getByRole('tablist', { name: 'Settings' }).getAttribute('aria-orientation')).toBe('vertical')
    expect(screen.getAllByRole('tab').map(t => [t.id, t.getAttribute('aria-selected'), t.getAttribute('aria-controls')])).toEqual([
      ['t-general', 'false', null],
      ['t-pc', 'true', 'panel'],
      ['t-menu', 'false', null],
    ])
    fireEvent.click(screen.getByRole('tab', { name: 'General' }))
    expect(onSelect.mock.calls).toEqual([['general']])
  })

  it('a tab that cannot be opened is listed with its note, never selected and never asked for', () => {
    const onSelect = vi.fn()
    render(view('menu', onSelect))
    const tab = screen.getByRole('tab', { name: /Context menu/ })
    expect(tab.textContent).toBe('Context menuComing soon')
    expect(tab.getAttribute('aria-selected')).toBe('false')
    fireEvent.click(tab)
    expect(onSelect).not.toHaveBeenCalled()
  })
})
