import { beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.fn(async (_cmd: string, ..._rest: unknown[]) => null as unknown)
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, ...rest: unknown[]) => invokeMock(cmd, ...rest),
}))

import { pickFolder } from './localOs'

beforeEach(() => {
  invokeMock.mockReset()
})

describe('pickFolder (ADR-0492)', () => {
  it('asks the shell command os_pick_folder with the title and answers the picked folder', async () => {
    invokeMock.mockResolvedValueOnce('C:/picked')
    await expect(pickFolder('Select agent working directory')).resolves.toBe('C:/picked')
    expect(invokeMock).toHaveBeenCalledWith('os_pick_folder', { title: 'Select agent working directory' })
  })

  it('answers null when the person cancels', async () => {
    invokeMock.mockResolvedValueOnce(null)
    await expect(pickFolder('t')).resolves.toBeNull()
  })
})
