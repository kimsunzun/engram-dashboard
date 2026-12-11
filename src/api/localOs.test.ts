import { beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.fn(async (_cmd: string, ..._rest: unknown[]) => null as unknown)
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, ...rest: unknown[]) => invokeMock(cmd, ...rest),
}))

import { openPath, pickFolder, reveal } from './localOs'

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

describe('openPath · reveal (ADR-0492)', () => {
  const file = { path: 'team/skills/review/SKILL.md', skill_folder: null }

  it('openPath asks os_open_path with the library file and answers what the shell did', async () => {
    invokeMock.mockResolvedValueOnce({ outcome: 'revealed', why: 'type_not_opened' })
    await expect(openPath(file)).resolves.toEqual({ outcome: 'revealed', why: 'type_not_opened' })
    expect(invokeMock).toHaveBeenCalledWith('os_open_path', { file })
  })

  it('reveal asks os_reveal with the library file', async () => {
    invokeMock.mockResolvedValueOnce(null)
    await reveal(file)
    expect(invokeMock).toHaveBeenCalledWith('os_reveal', { file })
  })

  it("a refusal reaches the caller as the shell's code and arguments", async () => {
    invokeMock.mockRejectedValueOnce({ code: 'path-through-link', args: { path: file.path } })
    await expect(openPath(file)).rejects.toEqual({ code: 'path-through-link', args: { path: file.path } })
  })
})
