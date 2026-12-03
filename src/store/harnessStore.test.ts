import { beforeEach, describe, expect, it, vi } from 'vitest'

const busCommand = vi.hoisted(() => vi.fn())
vi.mock('../api/clientFactory', () => ({ agentClient: { busCommand } }))

import type { HarnessRow } from '../api/busTypes'
import { useHarnessStore } from './harnessStore'

const ROW: HarnessRow = { id: 'claude', name: 'Claude Code', source: 'Builtin', selectable: true, modes: ['terminal', 'chat'], state: 'Ready' }

beforeEach(() => {
  busCommand.mockReset()
  busCommand.mockResolvedValue({ harnesses: [ROW] })
  useHarnessStore.setState({ rows: null })
})

describe('harnessStore', () => {
  it('refresh asks harness.list and keeps the rows', async () => {
    await useHarnessStore.getState().refresh()
    expect(busCommand).toHaveBeenCalledWith('harness.list', {})
    expect(useHarnessStore.getState().rows).toEqual([ROW])
  })

  it('a change notice before any pull asks nothing', () => {
    useHarnessStore.getState().changed()
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('a change notice after a pull asks again and takes the new rows', async () => {
    await useHarnessStore.getState().refresh()
    const next: HarnessRow = { ...ROW, selectable: false, state: 'Disabled' }
    busCommand.mockResolvedValueOnce({ harnesses: [next] })
    useHarnessStore.getState().changed()
    await vi.waitFor(() => expect(useHarnessStore.getState().rows).toEqual([next]))
    expect(busCommand).toHaveBeenCalledTimes(2)
  })

  // The first pull is out (rows still null) when a harness changes: its answer may be older than the change, so one more pull follows.
  it('a change notice while the first pull is out → one more pull after it lands, and its rows win', async () => {
    let answer: (ok: { harnesses: HarnessRow[] }) => void = () => {}
    busCommand.mockImplementationOnce(() => new Promise(resolve => (answer = resolve)))
    const next: HarnessRow = { ...ROW, selectable: false, state: 'Disabled' }
    busCommand.mockResolvedValueOnce({ harnesses: [next] })
    const first = useHarnessStore.getState().refresh()
    useHarnessStore.getState().changed()
    expect(busCommand).toHaveBeenCalledTimes(1)
    answer({ harnesses: [ROW] })
    await first
    await vi.waitFor(() => expect(useHarnessStore.getState().rows).toEqual([next]))
    expect(busCommand).toHaveBeenCalledTimes(2)
  })

  it('a failed re-ask keeps the rows held and only warns', async () => {
    await useHarnessStore.getState().refresh()
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    busCommand.mockRejectedValueOnce(new Error('connection lost'))
    useHarnessStore.getState().changed()
    await vi.waitFor(() => expect(warn).toHaveBeenCalled())
    expect(useHarnessStore.getState().rows).toEqual([ROW])
    warn.mockRestore()
  })
})
