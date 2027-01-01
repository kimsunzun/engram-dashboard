import { beforeEach, expect, it, vi } from 'vitest'

const invokeMock = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => 'none'))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) }))

import { BusCommandError } from './agentClient'
import { showAgentPlace } from './agentPlace'

beforeEach(() => {
  invokeMock.mockReset()
})

it('asks the shell by the agent id and answers what came forward; a refusal rejects as a BusCommandError', async () => {
  invokeMock.mockResolvedValueOnce('window')
  await expect(showAgentPlace('a1')).resolves.toBe('window')
  expect(invokeMock.mock.calls).toEqual([['show_agent_place', { agent: 'a1' }]])
  invokeMock.mockRejectedValueOnce({ code: 'INTERNAL', message: 'not brought forward' })
  await expect(showAgentPlace('a1')).rejects.toBeInstanceOf(BusCommandError)
})
