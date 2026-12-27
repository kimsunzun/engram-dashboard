import { beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.fn(async (_cmd: string, ..._rest: unknown[]) => null as unknown)
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, ...rest: unknown[]) => invokeMock(cmd, ...rest),
}))

import { useFolderPicker } from '../device/folderPicker'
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

  // ADR-0553: the phone's own folders are not the PC's.
  it('on a phone asks in the page and invokes nothing', async () => {
    document.documentElement.dataset.device = 'phone'
    try {
      const picked = pickFolder('Select the working folder')
      const question = useFolderPicker.getState().question
      expect(question?.title).toBe('Select the working folder')
      question?.answer('C:/work')
      await expect(picked).resolves.toBe('C:/work')
      expect(useFolderPicker.getState().question).toBeNull()
      expect(invokeMock).not.toHaveBeenCalled()
    } finally {
      delete document.documentElement.dataset.device
    }
  })

  it('on a phone a second question ends the first without a folder', async () => {
    document.documentElement.dataset.device = 'phone'
    try {
      const first = pickFolder('one')
      const second = pickFolder('two')
      await expect(first).resolves.toBeNull()
      useFolderPicker.getState().question?.answer(null)
      await expect(second).resolves.toBeNull()
    } finally {
      delete document.documentElement.dataset.device
    }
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
