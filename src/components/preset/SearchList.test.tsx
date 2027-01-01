import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

import { BusCommandError } from '../../api/agentClient'
import type { LibraryListOk } from '../../api/busTypes'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { PopupSurface } from '../ui/PopupSurface'
import SearchList, { SEARCH_DELAY_MS, SEARCH_ROW_HEIGHT, type SearchListProps, type SearchRow } from './SearchList'

// The virtual window draws the rows that fit the scroll box's height; jsdom lays nothing out.
const clientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight')
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
})
afterAll(() => {
  if (clientHeight) Object.defineProperty(HTMLElement.prototype, 'clientHeight', clientHeight)
})

function row(path: string, description = '', kind: SearchRow['kind'] = 'Skill'): SearchRow {
  return { path, kind, name: path.split('/').pop()!, references: 0, description }
}

let rows: SearchRow[] = []
const searches = () =>
  daemon.busCommand.mock.calls
    .filter(([name, args]) => name === 'library.list' && (args as { query: string | null }).query !== null)
    .map(([, args]) => args)

async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

/** `onClose` = in a popup, whose closing it is. */
async function mount({ onClose, ...props }: Partial<SearchListProps> & { onClose?: () => void } = {}) {
  const onPick = vi.fn()
  const list = <SearchList kinds={['Skill']} label="Search skills" onPick={onPick} {...props} />
  render(
    <LibraryQueryProvider>
      {onClose ? (
        <PopupSurface closing={{ onClose }} anchor={{ kind: 'point', x: 0, y: 0 }}>
          {list}
        </PopupSurface>
      ) : (
        list
      )}
    </LibraryQueryProvider>,
  )
  await advance()
  return onPick
}

async function type(text: string) {
  fireEvent.change(screen.getByRole('searchbox', { name: 'Search skills' }), { target: { value: text } })
  await advance(SEARCH_DELAY_MS)
  // The read is sent when the term settles and answers on a later turn.
  await advance()
}

/** The result row of the item named `name` (the last part of its path). */
const option = (name: string) => screen.getAllByRole('option').find(o => o.getAttribute('data-search-path')?.split('/').pop() === name)!

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  rows = []
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    if (name !== 'library.list') throw new Error(`unexpected ${name}`)
    const answer: LibraryListOk = { rows: (args as { query: string | null }).query === null ? [] : rows, folders: [], unavailable: [] }
    return answer
  })
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('SearchList — one search over the library', () => {
  it('starts in the field; an empty field searches nothing and says to type', async () => {
    await mount()
    expect(document.activeElement).toBe(screen.getByRole('searchbox', { name: 'Search skills' }))
    expect(screen.getByRole('status').textContent).toBe('Type to search')
    // Not even the term-less read (it would list only the mounts).
    expect(daemon.busCommand).not.toHaveBeenCalled()
  })

  it('a settled term searches every mount and subfolder for the kinds asked, one read per settled term', async () => {
    rows = [row('team/alpha', 'Writes alpha'), row('team/beta')]
    await mount()
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'al' } })
    await advance(SEARCH_DELAY_MS - 1)
    expect(searches()).toEqual([])
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'alp ' } })
    await advance(SEARCH_DELAY_MS)
    await advance()
    expect(searches()).toEqual([{ folder: null, query: 'alp', kinds: ['Skill'] }])
    expect(option('alpha').textContent).toContain('Writes alpha')
    expect(option('beta').textContent).toContain('No description')
  })

  it('a click picks a row; a blocked row is dimmed with its reason and does not pick', async () => {
    rows = [row('team/alpha'), row('team/beta')]
    const onPick = await mount({ blockedBy: r => (r.path === 'team/beta' ? 'Already added' : null) })
    await type('a')
    expect(option('beta').getAttribute('aria-disabled')).toBe('true')
    expect(option('beta').textContent).toContain('Already added')
    fireEvent.click(option('beta'))
    expect(onPick).not.toHaveBeenCalled()
    fireEvent.click(option('alpha'))
    expect(onPick).toHaveBeenCalledWith(rows[0])
  })

  it('↓ moves the active row and Enter picks it; Esc in the field closes the popup around it', async () => {
    rows = [row('team/alpha'), row('team/beta')]
    const onClose = vi.fn()
    const onPick = await mount({ onClose })
    await type('a')
    const field = screen.getByRole('searchbox')
    const looksSelected = () => screen.getAllByRole('option').map(o => o.classList.contains('row-selected'))
    expect(looksSelected()).toEqual([true, false])
    fireEvent.keyDown(field, { key: 'ArrowDown' })
    expect(looksSelected()).toEqual([false, true])
    fireEvent.keyDown(field, { key: 'Enter' })
    expect(onPick).toHaveBeenCalledWith(rows[1])
    fireEvent.keyDown(field, { key: 'Escape' })
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('the field is marked for FloatingLayer to focus once the popover is shown', async () => {
    await mount()
    expect(screen.getByRole('searchbox').hasAttribute('data-autofocus')).toBe(true)
  })

  it('a press on a row keeps the focus in the field, so Esc after a pick still closes the popup around it', async () => {
    rows = [row('team/alpha'), row('team/beta')]
    const onClose = vi.fn()
    const onPick = await mount({ onClose })
    await type('a')
    const field = screen.getByRole('searchbox')
    // false = the press's default action (moving the focus to the pressed row) was cancelled.
    expect(fireEvent.mouseDown(option('alpha'))).toBe(false)
    fireEvent.click(option('alpha'))
    expect(onPick).toHaveBeenCalledWith(rows[0])
    expect(document.activeElement).toBe(field)
    fireEvent.keyDown(field, { key: 'Escape' })
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('the clear button empties the field and hands it the focus; Esc on that button closes the popup around it', async () => {
    rows = [row('team/alpha')]
    const onClose = vi.fn()
    await mount({ onClose })
    await type('a')
    const field = screen.getByRole('searchbox') as HTMLInputElement
    const clear = screen.getByRole('button', { name: 'Clear search' })
    clear.focus()
    fireEvent.keyDown(clear, { key: 'Escape' })
    expect(onClose).toHaveBeenCalledTimes(1)
    fireEvent.click(clear)
    expect(field.value).toBe('')
    expect(document.activeElement).toBe(field)
  })

  it('while a typed term waits for its search, the last results are dimmed and neither a click nor Enter picks them', async () => {
    rows = [row('team/alpha'), row('team/beta')]
    const onPick = await mount()
    await type('a')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'b' } })
    expect(screen.getByRole('listbox').getAttribute('aria-busy')).toBe('true')
    expect(option('alpha').getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(option('alpha'))
    fireEvent.keyDown(screen.getByRole('searchbox'), { key: 'Enter' })
    expect(onPick).not.toHaveBeenCalled()
    // Once the term settles and its answer is drawn, the rows pick again.
    await advance(SEARCH_DELAY_MS)
    await advance()
    expect(screen.getByRole('listbox').getAttribute('aria-busy')).toBeNull()
    fireEvent.click(option('alpha'))
    expect(onPick).toHaveBeenCalledWith(rows[0])
  })

  it('check mode marks the checked rows; hide leaves rows out and cap stops the rows drawn', async () => {
    rows = Array.from({ length: 30 }, (_, i) => row(`team/s${String(i).padStart(2, '0')}`))
    rows.push(row('built-in/presets/default.yaml', '', 'Preset'))
    await mount({ checked: new Set(['team/s00']), hide: r => r.path.startsWith('built-in/'), cap: 20 })
    await type('s')
    expect(option('s00').getAttribute('aria-selected')).toBe('true')
    expect(option('s01').getAttribute('aria-selected')).toBe('false')
    expect(screen.queryByText('default')).toBeNull()
    const inner = screen.getByRole('listbox').firstElementChild as HTMLElement
    expect(inner.style.height).toBe(`${20 * SEARCH_ROW_HEIGHT}px`)
  })

  it('says when nothing matches, and why a search did not go through', async () => {
    await mount()
    await type('zzz')
    expect(screen.getByRole('status').textContent).toBe('No results for "zzz"')
    daemon.busCommand.mockRejectedValue(new BusCommandError({ code: 'CONFLICT', message: 'x', args: { code: 'library-unavailable' } }))
    await type('yyy')
    expect(screen.getByRole('status').textContent).toBe('The search did not go through: its library folder cannot be read')
    // The shell's English.
    daemon.busCommand.mockRejectedValue(new Error('link down'))
    await type('xxx')
    expect(screen.getByRole('status').textContent).toBe('The search did not go through.')
  })
})
