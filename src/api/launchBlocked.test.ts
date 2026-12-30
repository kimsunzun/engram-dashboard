import { beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.fn(async (_cmd: string, ..._rest: unknown[]) => null as unknown)
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, ...rest: unknown[]) => invokeMock(cmd, ...rest),
}))

import { windowFrame, type WindowFrame } from '../components/layout/dock/windowFrame'
import { useAgentStore } from '../store/agentStore'
import { closeBlockedLaunch, useBlockedLaunch } from '../device/blockedLaunch'
import { BusCommandError } from './agentClient'
import { showLaunchBlocked } from './launchBlocked'

beforeEach(() => {
  invokeMock.mockReset()
})

describe('showLaunchBlocked (ADR-0497)', () => {
  it('asks show_launch_blocked with the agent id and the anchor, and answers the shell\'s outcome', async () => {
    invokeMock.mockResolvedValueOnce({ shown: 'Opened', reasons: [] })
    const anchor = { x: 10, y: 20, w: 200, h: 28 }
    await expect(showLaunchBlocked('5f0c0d3e-0000-4000-8000-000000000001', anchor)).resolves.toEqual({ shown: 'Opened', reasons: [] })
    expect(invokeMock).toHaveBeenCalledWith('show_launch_blocked', { agentId: '5f0c0d3e-0000-4000-8000-000000000001', anchor })
  })

  // ADR-0578: the row is measured in page px, the shell places the window in window px.
  it.each([25, 90, 100, 110, 500])('sends the anchor times the zoom of the window, %i percent', async percent => {
    const zoom = percent / 100
    vi.spyOn(windowFrame, 'current').mockReturnValue({ zoom } as WindowFrame)
    invokeMock.mockResolvedValueOnce({ shown: 'Opened', reasons: [] })
    await showLaunchBlocked('a1', { x: 10, y: 20, w: 200, h: 28 })
    expect(invokeMock).toHaveBeenCalledExactlyOnceWith('show_launch_blocked', {
      agentId: 'a1',
      anchor: { x: 10 * zoom, y: 20 * zoom, w: 200 * zoom, h: 28 * zoom },
    })
    vi.restoreAllMocks()
  })

  // ADR-0551: the shell of a phone opens no window; its page shows the reasons.
  it('on a phone an answer Opened is shown in the page, any other is not', async () => {
    const reasons = [{ kind: 'broken', code: 'yaml-syntax' }]
    document.documentElement.dataset.device = 'phone'
    try {
      for (const shown of ['NoWindow', 'NotBlocked']) {
        invokeMock.mockResolvedValueOnce({ shown, reasons })
        await showLaunchBlocked('a1', null)
        expect(useBlockedLaunch.getState().blocked).toBeNull()
      }
      invokeMock.mockResolvedValueOnce({ shown: 'Opened', reasons })
      await showLaunchBlocked('a1', null)
      expect(useBlockedLaunch.getState().blocked).toMatchObject({ agentId: 'a1', reasons })
    } finally {
      closeBlockedLaunch()
      delete document.documentElement.dataset.device
    }
    invokeMock.mockResolvedValueOnce({ shown: 'Opened', reasons })
    await showLaunchBlocked('a1', null)
    expect(useBlockedLaunch.getState().blocked).toBeNull()
  })

  it('on a phone that was given another PC meanwhile the answer shows nothing', async () => {
    document.documentElement.dataset.device = 'phone'
    try {
      let answer!: (value: unknown) => void
      invokeMock.mockReturnValueOnce(new Promise(resolve => (answer = resolve)))
      const asked = showLaunchBlocked('a1', null)
      useAgentStore.getState().daemonReplaced()
      answer({ shown: 'Opened', reasons: [] })
      await expect(asked).resolves.toMatchObject({ shown: 'Opened' })
      expect(useBlockedLaunch.getState().blocked).toBeNull()
    } finally {
      closeBlockedLaunch()
      delete document.documentElement.dataset.device
    }
  })

  it('sends a null anchor as is (not anchored)', async () => {
    invokeMock.mockResolvedValueOnce({ shown: 'NoWindow', reasons: [] })
    await showLaunchBlocked('a1', null)
    expect(invokeMock).toHaveBeenCalledWith('show_launch_blocked', { agentId: 'a1', anchor: null })
  })

  it('a shell refusal rejects as a BusCommandError with its code and args', async () => {
    invokeMock.mockRejectedValueOnce({ code: 'NOT_FOUND', message: 'no agent a1', args: { target: 'a1' } })
    const error = await showLaunchBlocked('a1', null).catch((e: unknown) => e)
    expect(error).toBeInstanceOf(BusCommandError)
    expect((error as BusCommandError).code).toBe('NOT_FOUND')
    expect((error as BusCommandError).args).toEqual({ target: 'a1' })
  })

  it('an invoke that never reached the command rejects as an Error naming it', async () => {
    invokeMock.mockRejectedValueOnce('command show_launch_blocked not found')
    await expect(showLaunchBlocked('a1', null)).rejects.toThrow('show_launch_blocked: command show_launch_blocked not found')
  })
})
