import { beforeEach, expect, it, vi } from 'vitest'

const invokeMock = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => null))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) }))

import { windowFrame, type WindowFrame } from '../components/layout/dock/windowFrame'
import { BusCommandError } from './agentClient'
import { showAgentPresets } from './agentPresetsWindow'

beforeEach(() => {
  invokeMock.mockReset()
})

// ADR-0578: the row is measured in page px, the shell places the window in window px.
it('sends the agent id and the anchor times the zoom of the window; null = not anchored', async () => {
  vi.spyOn(windowFrame, 'current').mockReturnValue({ zoom: 1.5 } as WindowFrame)
  await showAgentPresets('a1', { x: 10, y: 20, w: 200, h: 28 })
  await showAgentPresets('a1', null)
  expect(invokeMock.mock.calls).toEqual([
    ['show_agent_presets', { agent: 'a1', anchor: { x: 15, y: 30, w: 300, h: 42 } }],
    ['show_agent_presets', { agent: 'a1', anchor: null }],
  ])
  vi.restoreAllMocks()
})

it('a refusal rejects as a BusCommandError, a command never reached as an Error naming it', async () => {
  invokeMock.mockRejectedValueOnce({ code: 'CONFLICT', message: 'no empty slot in this tab' })
  const refused = await showAgentPresets('a1', null).catch((e: unknown) => e)
  expect(refused).toBeInstanceOf(BusCommandError)
  expect((refused as BusCommandError).code).toBe('CONFLICT')
  invokeMock.mockRejectedValueOnce('not found')
  await expect(showAgentPresets('a1', null)).rejects.toThrow('show_agent_presets: not found')
})
