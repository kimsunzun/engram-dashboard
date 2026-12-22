import { beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({
  run: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  focusLast: vi.fn(async (_agentId: string): Promise<boolean> => false),
}))
vi.mock('../../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (name: string, args: unknown) => shell.run(name, args),
  focusLast: (agentId: string) => shell.focusLast(agentId),
}))

import { nodeLocation, revealInLibrary } from './nodeMenu'
import { node } from './testing/graphFixtures'

beforeEach(() => {
  shell.run.mockReset()
  shell.run.mockResolvedValue({})
  shell.focusLast.mockReset()
  shell.focusLast.mockResolvedValue(false)
})

describe('nodeLocation — which nodes carry "Go to location" (Q8)', () => {
  it('a library node goes to its path, built-ins and skill / hook folders included', () => {
    for (const row of [
      node('lib/p1.preset.yaml', 'Preset'),
      node('lib/CLAUDE.md', 'Instruction'),
      node('lib/skills/s1', 'Skill'),
      node('lib/hooks/h1', 'Hook'),
      node('lib/settings.json', 'Settings'),
      node('built-in/presets/default.yaml', 'Preset', { mount: 'built-in', builtin: true }),
    ]) {
      expect(nodeLocation(row), row.id).toEqual({ kind: 'library', path: row.id })
    }
  })

  it('an agent node follows the agent link by its id', () => {
    expect(nodeLocation(node('agent:7f3c', 'Agent'))).toEqual({ kind: 'agent', agentId: '7f3c' })
  })

  it('Missing and Unknown nodes, a folder entry and odd agent ids have none', () => {
    expect(nodeLocation(node('lib/gone.md', 'Missing'))).toBeNull()
    expect(nodeLocation(node('lib/p.preset.yaml#skill:0:x', 'Unknown'))).toBeNull()
    expect(nodeLocation(node('C:/work/repo', 'Folder', { mount: null }))).toBeNull()
    expect(nodeLocation(node('agent:', 'Agent'))).toBeNull()
    expect(nodeLocation(node('agent:7f3c#preset:0:x', 'Agent'))).toBeNull()
  })
})

describe('revealInLibrary', () => {
  it('sends libraryView.reveal with no number — the shell finds the library area (find-and-focus)', async () => {
    await revealInLibrary('lib/CLAUDE.md')
    expect(shell.run).toHaveBeenCalledWith('libraryView.reveal', { path: 'lib/CLAUDE.md' })
  })
})
