import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import type { ProblemRow } from '../../api/busTypes'
import ProblemList, { PROBLEM_LINES_SHOWN, PROBLEM_LIST_MAX_HEIGHT } from './ProblemList'

afterEach(cleanup)

const missing = (item: string): ProblemRow => ({ kind: 'missing', item, via: ['p'], code: 'not-found', args: {} })
const broken: ProblemRow = { kind: 'broken', item: 'team/bad.md', via: ['p'], code: 'yaml-syntax', args: {} }
const mount: ProblemRow = { kind: 'library_unavailable', code: 'library-unavailable', args: { mount: 'm', message: 'not a folder' } }

describe('ProblemList — the problems under the head (R51 · SD44)', () => {
  it('is not drawn when there is no problem', () => {
    render(<ProblemList rows={[]} canPress={() => true} onPress={() => {}} />)
    expect(screen.queryByRole('list', { name: 'Problems' })).toBeNull()
  })

  it('says a missing item will be skipped in the warning mark, and draws only a blocking problem in the blocking colour', () => {
    render(<ProblemList rows={[missing('team/a.md'), broken]} canPress={() => true} onPress={() => {}} />)
    const [first, second] = screen.getAllByRole('listitem')
    expect(first.textContent).toBe('⚠ team/a.md (via p): not found · will be skipped')
    expect(first.getAttribute('style')).toBeNull()
    expect(second.textContent).toContain('⛔ team/bad.md (via p)')
    expect(second.style.color).toBe('var(--cue-blocking)')
  })

  it('shows the first lines, then "+N more", which shows the rest', () => {
    const rows = Array.from({ length: PROBLEM_LINES_SHOWN + 2 }, (_, i) => missing(`team/${i}.md`))
    render(<ProblemList rows={rows} canPress={() => true} onPress={() => {}} />)
    expect(screen.getAllByRole('listitem')).toHaveLength(PROBLEM_LINES_SHOWN)
    fireEvent.click(screen.getByRole('button', { name: '+2 more' }))
    expect(screen.getAllByRole('listitem')).toHaveLength(PROBLEM_LINES_SHOWN + 2)
    expect(screen.queryByRole('button', { name: /more/ })).toBeNull()
  })

  it('a line that names a row is a button handing its problem over; one that names none is plain text', () => {
    const onPress = vi.fn()
    render(<ProblemList rows={[broken, mount]} canPress={row => row !== mount} onPress={onPress} />)
    const [first, second] = screen.getAllByRole('listitem')
    fireEvent.click(first.querySelector('button')!)
    expect(onPress).toHaveBeenCalledWith(broken)
    expect(second.querySelector('button')).toBeNull()
  })

  it('draws the notice lines after the problems as ⚠ lines that press nowhere, counted in the first lines', () => {
    const rows = Array.from({ length: PROBLEM_LINES_SHOWN - 1 }, (_, i) => missing(`team/${i}.md`))
    render(<ProblemList rows={rows} notices={['left out A', 'left out B']} canPress={() => true} onPress={() => {}} />)
    const lines = screen.getAllByRole('listitem')
    expect(lines).toHaveLength(PROBLEM_LINES_SHOWN)
    expect(lines[PROBLEM_LINES_SHOWN - 1].textContent).toBe('⚠ left out A')
    expect(lines[PROBLEM_LINES_SHOWN - 1].getAttribute('data-problem-severity')).toBe('warning')
    expect(lines[PROBLEM_LINES_SHOWN - 1].querySelector('button')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: '+1 more' }))
    const all = screen.getAllByRole('listitem')
    expect(all[all.length - 1].textContent).toBe('⚠ left out B')
  })

  it('is drawn for notices alone', () => {
    render(<ProblemList rows={[]} notices={['left out']} canPress={() => true} onPress={() => {}} />)
    expect(screen.getByRole('list', { name: 'Problems' })).toBeTruthy()
  })

  it('opened in full it keeps to its own share of the height and scrolls, so the rows below keep their room', () => {
    const rows = Array.from({ length: 40 }, (_, i) => missing(`team/${i}.md`))
    render(<ProblemList rows={rows} canPress={() => true} onPress={() => {}} />)
    fireEvent.click(screen.getByRole('button', { name: '+35 more' }))
    const box = document.querySelector<HTMLElement>('[data-problem-list]')!
    expect(box.style.maxHeight).toBe(PROBLEM_LIST_MAX_HEIGHT)
    expect(box.className).toContain('overflow-y-auto')
    expect(box.className).toContain('shrink-0')
  })
})
