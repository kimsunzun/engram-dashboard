import { beforeEach, describe, expect, it, vi } from 'vitest'

const busCommand = vi.hoisted(() => vi.fn())
vi.mock('../api/clientFactory', () => ({ agentClient: { busCommand } }))

import type { HarnessRow } from '../api/busTypes'
import { useHarnessStore } from './harnessStore'

const ROW: HarnessRow = { id: 'claude', name: 'Claude Code', source: 'Builtin', selectable: true, modes: ['terminal', 'chat'], state: 'Ready' }

beforeEach(() => {
  busCommand.mockReset()
  busCommand.mockResolvedValue({ harnesses: [ROW] })
  useHarnessStore.setState({ rows: null, asked: false })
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

  // The pull that is out fails: the follow-up still runs once, so the change is not lost with the failed answer.
  it('a change notice while a pull is out that then fails → the follow-up pull still runs, and its rows are kept', async () => {
    let fail: (err: Error) => void = () => {}
    busCommand.mockImplementationOnce(() => new Promise((_resolve, reject) => (fail = reject)))
    const first = useHarnessStore.getState().refresh()
    useHarnessStore.getState().changed()
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    fail(new Error('connection lost'))
    await expect(first).rejects.toThrow('connection lost')
    await vi.waitFor(() => expect(useHarnessStore.getState().rows).toEqual([ROW]))
    expect(busCommand).toHaveBeenCalledTimes(2)
    warn.mockRestore()
  })

  // A view asked, but its first pull failed — the rows are still null; a later notice must still re-ask.
  it('a change notice after a failed first pull asks again', async () => {
    busCommand.mockRejectedValueOnce(new Error('connection lost'))
    await expect(useHarnessStore.getState().refresh()).rejects.toThrow('connection lost')
    expect(useHarnessStore.getState().rows).toBeNull()
    useHarnessStore.getState().changed()
    await vi.waitFor(() => expect(useHarnessStore.getState().rows).toEqual([ROW]))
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
