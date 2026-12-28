import { beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: Record<string, unknown>) => undefined))
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }))

import { useViewStore } from '../store/viewStore'
import { reportSlotFocus } from './focusReport'

function reported(): unknown[] {
  return invokeMock.mock.calls.map(([, args]) => args?.slotId)
}

describe('focusReport (find-and-focus — ADR-0493)', () => {
  beforeEach(() => {
    invokeMock.mockClear()
    document.body.innerHTML = ''
    useViewStore.setState({ layouts: {}, slotGenerations: {} })
  })

  it('reports every pointer-down and focus entry, the same slot again included, with its generation and time', () => {
    reportSlotFocus('a', 1)
    reportSlotFocus('a', 1)
    reportSlotFocus('b', 3)
    expect(reported()).toEqual(['a', 'a', 'b'])
    expect(invokeMock).toHaveBeenCalledWith(
      'slot_focus_report',
      expect.objectContaining({ slotId: 'b', generation: 3, atMs: expect.any(Number) }),
    )
  })

  // A shell show (slot.focusLast · libraryView.open …) can move the record to B without moving this tab's model focus and
  // without a report from here — the next click on A must still reach the shell.
  it('A clicked, the shell shows B without moving the model focus, A clicked again — A is reported again', () => {
    reportSlotFocus('a', 1)
    useViewStore.getState().applyLayoutUpdated({
      view_id: 'v1',
      layout: { type: 'slot', id: 'a', content: { type: 'library', number: 1 } },
      focused_slot_id: 'x',
      expanded: false,
      foreign_slots: [],
      slot_spatial: [],
      slot_rects: [],
      split_rects: [],
      ratio_min: 0.1,
      ratio_max: 0.9,
      slot_generations: [{ slot_id: 'a', generation: 1 }],
      version: 1,
    })
    reportSlotFocus('a', 1)
    expect(reported()).toEqual(['a', 'a'])
  })

  it('the window regaining focus reports the reporting slot focused inside it, with its live generation', () => {
    document.body.innerHTML =
      '<div data-focus-report="a"><button id="inside">x</button></div><div data-slot-id="g"><button id="untracked">y</button></div><button id="outside">z</button>'
    useViewStore.setState({ slotGenerations: { a: 4 } })
    reportSlotFocus('a', 4)
    document.getElementById('inside')!.focus()
    window.dispatchEvent(new Event('focus'))
    expect(invokeMock.mock.calls.map(([, args]) => [args?.slotId, args?.generation])).toEqual([
      ['a', 4],
      ['a', 4],
    ])

    for (const other of ['untracked', 'outside']) {
      document.getElementById(other)!.focus()
      window.dispatchEvent(new Event('focus'))
    }
    expect(reported()).toEqual(['a', 'a'])
  })
})
