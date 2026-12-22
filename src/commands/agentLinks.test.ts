import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({ focusLast: vi.fn(async (_agentId: string): Promise<boolean> => false) }))
vi.mock('../api/libraryScreenCommand', () => ({ focusLast: (agentId: string) => shell.focusLast(agentId) }))

import { AGENT_ROW_COMMAND, showAgentLink } from './agentLinks'
import { __resetRegistryForTest, register } from './registry'

beforeEach(() => {
  __resetRegistryForTest()
  shell.focusLast.mockReset()
  shell.focusLast.mockResolvedValue(false)
})

afterEach(() => {
  __resetRegistryForTest()
})

const tree = (answer: unknown) => {
  const select = vi.fn(async () => answer)
  register({ id: AGENT_ROW_COMMAND, title: () => 'select', run: select })
  return select
}

describe('showAgentLink — the agent-link rule (SD17 · CP5)', () => {
  it('an open preset slot wins: it is shown and the tree row is not touched', async () => {
    const select = tree({ selected: true })
    shell.focusLast.mockResolvedValue(true)
    await expect(showAgentLink('id-7')).resolves.toBe('slot')
    expect(shell.focusLast).toHaveBeenCalledWith('id-7')
    expect(select).not.toHaveBeenCalled()
  })

  it('no slot open: agentTree.select {agent: id} on the human path; selected = the row was shown', async () => {
    const select = tree({ selected: true })
    await expect(showAgentLink('id-7')).resolves.toBe('row')
    expect(select).toHaveBeenCalledWith({ agent: 'id-7' }, { human: true })
  })

  it('selected: false (no tree here, or no such row) — or any other answer — counts as not shown', async () => {
    tree({ selected: false })
    await expect(showAgentLink('id-7')).resolves.toBe('none')
    __resetRegistryForTest()
    tree(undefined)
    await expect(showAgentLink('id-7')).resolves.toBe('none')
  })

  it('no row command registered yet: nothing changes and the caller is told', async () => {
    await expect(showAgentLink('id-7')).resolves.toBe('none')
  })

  it('a refusal rejects with it', async () => {
    shell.focusLast.mockRejectedValue(new Error('gone'))
    await expect(showAgentLink('id-7')).rejects.toThrow('gone')
    shell.focusLast.mockResolvedValue(false)
    register({ id: AGENT_ROW_COMMAND, title: () => 'select', run: async () => Promise.reject(new Error('tree refused')) })
    await expect(showAgentLink('id-7')).rejects.toThrow('tree refused')
  })
})
