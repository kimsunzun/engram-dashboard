import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

const screenCommand = vi.hoisted(() => vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})))
vi.mock('../../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (name: string, args: unknown) => screenCommand(name, args),
}))

import type { LibraryViewIpc } from '../library/libraryViewStore'
import {
  installAgentPresetsCollapse,
  refreshAgentPresetsCollapse,
  resetAgentPresetsCollapseForTest,
  setAgentPresetsCollapse,
  useAgentPresetsCollapse,
} from './agentPresetsCollapse'

function fakeIpc(read: { revision: number; agent_presets: { working_folder: boolean; presets: boolean } }) {
  const handlers = new Map<string, (payload: unknown) => void>()
  let reads = 0
  const ipc: LibraryViewIpc = {
    listen: async (event, handler) => {
      handlers.set(event, handler)
      return () => handlers.delete(event)
    },
    invoke: async <T,>(cmd: string) => {
      if (cmd !== 'view_states') throw new Error(cmd)
      reads += 1
      return { libraries: [], library_collapse: {}, selection: { revision: read.revision, libraries: [] }, ...read } as T
    },
  }
  const send = (payload: unknown) => act(() => handlers.get('agent-presets:collapse')?.(payload))
  return { ipc, send, reads: () => reads }
}

afterEach(() => {
  resetAgentPresetsCollapseForTest()
  screenCommand.mockClear()
})

describe('agentPresetsCollapse — the window copy of the shared fold', () => {
  it('is null until read, then follows the read and every newer notice; an older or same-revision notice is dropped', async () => {
    const { ipc, send } = fakeIpc({ revision: 5, agent_presets: { working_folder: true, presets: false } })
    const { result } = renderHook(() => useAgentPresetsCollapse())
    expect(result.current).toBeNull()
    expect(await installAgentPresetsCollapse(ipc)).toBe(true)
    await act(() => refreshAgentPresetsCollapse(ipc))
    expect(result.current).toEqual({ working_folder: true, presets: false })
    send({ revision: 5, state: { working_folder: false, presets: true } })
    expect(result.current).toEqual({ working_folder: true, presets: false })
    send({ revision: 6, state: { working_folder: false, presets: true } })
    expect(result.current).toEqual({ working_folder: false, presets: true })
    send({ revision: 7, state: { presets: 'yes' } })
    expect(result.current).toEqual({ working_folder: false, presets: true })
  })

  it('a read older than a notice already applied changes nothing', async () => {
    const { ipc, send } = fakeIpc({ revision: 3, agent_presets: { working_folder: false, presets: false } })
    const { result } = renderHook(() => useAgentPresetsCollapse())
    await installAgentPresetsCollapse(ipc)
    send({ revision: 4, state: { working_folder: true, presets: true } })
    await act(() => refreshAgentPresetsCollapse(ipc))
    expect(result.current).toEqual({ working_folder: true, presets: true })
  })

  it('a fold is the shell command agentPresets.setCollapse with the area word', async () => {
    const { ipc } = fakeIpc({ revision: 1, agent_presets: { working_folder: true, presets: false } })
    await setAgentPresetsCollapse('WorkingFolder', true, ipc)
    expect(screenCommand.mock.calls).toEqual([['agentPresets.setCollapse', { area: 'WorkingFolder', collapsed: true }]])
  })

  it('a fold after a failed registration registers the listener again, and reads the fold once the write went through', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const failing: LibraryViewIpc = { listen: async () => Promise.reject(new Error('no ipc')), invoke: async () => Promise.reject(new Error('x')) }
    expect(await installAgentPresetsCollapse(failing)).toBe(false)
    const { ipc, send } = fakeIpc({ revision: 2, agent_presets: { working_folder: false, presets: true } })
    const { result } = renderHook(() => useAgentPresetsCollapse())
    await act(() => setAgentPresetsCollapse('Presets', true, ipc))
    // No notice came: the read after the write drew it.
    expect(result.current).toEqual({ working_folder: false, presets: true })
    send({ revision: 3, state: { working_folder: true, presets: true } })
    expect(result.current).toEqual({ working_folder: true, presets: true })
    error.mockRestore()
  })

  it('a refused fold rejects with the refusal and reads nothing after it', async () => {
    const { ipc, reads } = fakeIpc({ revision: 2, agent_presets: { working_folder: false, presets: true } })
    screenCommand.mockRejectedValueOnce(new Error('refused'))
    await expect(setAgentPresetsCollapse('Presets', true, ipc)).rejects.toThrow('refused')
    expect(reads()).toBe(0)
  })

  it('a failure is logged with its control characters escaped', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const failing: LibraryViewIpc = { listen: async () => Promise.reject(new Error('no\nipc')), invoke: async () => Promise.reject(new Error('x')) }
    expect(await installAgentPresetsCollapse(failing)).toBe(false)
    expect(error.mock.calls.map(args => String(args[0]))).toEqual(['[agentPresetsCollapse] listening failed: Error: no\\x0aipc'])
    error.mockRestore()
  })

  it('a failed listen resolves false and the next install tries again', async () => {
    const failing: LibraryViewIpc = { listen: async () => Promise.reject(new Error('no ipc')), invoke: async () => Promise.reject(new Error('x')) }
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    expect(await installAgentPresetsCollapse(failing)).toBe(false)
    const { ipc } = fakeIpc({ revision: 1, agent_presets: { working_folder: false, presets: false } })
    expect(await installAgentPresetsCollapse(ipc)).toBe(true)
    error.mockRestore()
  })
})
