import { beforeEach, describe, expect, it, vi } from 'vitest'

import { BusCommandError, OutcomeUnknownError } from '../../../api/agentClient'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  invalidate: vi.fn(async () => {}),
}))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))
vi.mock('../libraryQueries', () => ({ invalidateLibrary: () => daemon.invalidate() }))

import { addMount, mountChangeFailureText, mountFailureText, refreshLibrary, renameMount, renamePlanOf, type RenameAsk } from './mountActions'

function refusal(code: string, word: string, args: Record<string, unknown> = {}): BusCommandError {
  return new BusCommandError({ code, message: `${word}`, args: { code: word, args } })
}

const plan = {
  mount: 'team',
  to: 'crew',
  files: [{ mount: 'team', git: true, paths: ['team/a.yaml'] }, { mount: 'mine', git: null, paths: [] }],
  unread: [{ mount: 'far', state: 'unreadable', why: 'no answer', paths: null }],
  agents: [{ id: '1', name: 'alice' }],
  whole_files: true,
  already_pointing: { presets: 2, agents: 0 },
}
const unconfirmed = (digest: string, generation = 7) =>
  refusal('CONFLICT', 'mount-rename-unconfirmed', { plan, root_generation: generation, plan_digest: digest })
const renamed = { stopped: null }

beforeEach(() => {
  daemon.busCommand.mockReset()
  daemon.invalidate.mockClear()
})

describe('mountFailureText — the wording of a mount refusal', () => {
  it("words the daemon's refusal by its code, with its arguments", () => {
    expect(mountFailureText(refusal('CONFLICT', 'mount-name-taken', { name: 'team' }))).toBe('The name team is already used.')
    expect(mountFailureText(refusal('CONFLICT', 'mount-overlaps', { path: 'C:/x', with: 'mount', mount: 'mine' }))).toBe(
      'This folder overlaps the folder of mine.',
    )
    expect(mountFailureText(refusal('INVALID_ARGUMENT', 'mount-name-invalid', { name: '.x', why: 'dot' }))).toMatch(/^Not a usable folder name/)
  })

  it('shows any other failure as it came', () => {
    expect(mountFailureText(new Error('link down'))).toBe('That did not work: link down')
    expect(mountFailureText(refusal('CONFLICT', 'something-new'))).toBe('That did not work: CONFLICT: something-new')
    expect(mountFailureText({ code: 'picker-failed', args: {} })).toBe('That did not work: picker-failed')
  })
})

describe('mountChangeFailureText — a change that did not answer', () => {
  it('says the change may have been made when no answer came, and words a refusal as a refusal', () => {
    const mayHave = 'Engram did not answer in time. The change may or may not have been made — check the list.'
    expect(mountChangeFailureText(new OutcomeUnknownError('connection lost'))).toBe(mayHave)
    expect(mountChangeFailureText(new BusCommandError({ code: 'TIMEOUT', message: 'late' }))).toBe(mayHave)
    expect(mountChangeFailureText(refusal('CONFLICT', 'mount-name-taken', { name: 'team' }))).toBe('The name team is already used.')
  })
})

describe('renamePlanOf', () => {
  it('reads the plan and its tokens from mount-rename-unconfirmed', () => {
    const read = renamePlanOf(unconfirmed('d1'))
    expect(read?.tokens).toEqual({ rootGeneration: 7, digest: 'd1' })
    expect(read?.plan).toEqual({
      files: [
        { mount: 'team', git: true, paths: ['team/a.yaml'] },
        { mount: 'mine', git: null, paths: [] },
      ],
      unread: [{ mount: 'far', state: 'unreadable', why: 'no answer', paths: null }],
      agents: ['alice'],
      alreadyPointing: { presets: 2, agents: 0 },
    })
  })

  it('reads the fresh plan of root-generation-stale with its current generation', () => {
    const stale = refusal('CONFLICT', 'root-generation-stale', { given: 7, current: 9, plan, plan_digest: 'd2' })
    expect(renamePlanOf(stale)?.tokens).toEqual({ rootGeneration: 9, digest: 'd2' })
  })

  it('is null for another refusal or a plan without its tokens', () => {
    expect(renamePlanOf(refusal('CONFLICT', 'mount-name-taken', { name: 'x' }))).toBeNull()
    expect(renamePlanOf(refusal('CONFLICT', 'mount-rename-unconfirmed', { plan }))).toBeNull()
    expect(renamePlanOf(new Error('x'))).toBeNull()
  })
})

describe('renameMount — the plan confirmation round trip (ADR-0400 d12)', () => {
  it('renames in one call when the daemon asks nothing', async () => {
    daemon.busCommand.mockResolvedValueOnce(renamed)
    const confirm = vi.fn(async () => true)
    expect(await renameMount('team', 'crew', confirm)).toEqual({ kind: 'renamed' })
    expect(daemon.busCommand.mock.calls).toEqual([['library.renameMount', { mount: 'team', to: 'crew' }]])
    expect(confirm).not.toHaveBeenCalled()
    expect(daemon.invalidate).toHaveBeenCalledTimes(1)
  })

  it("shows the plan, and a confirmed plan goes back with yes and the plan's tokens", async () => {
    daemon.busCommand.mockRejectedValueOnce(unconfirmed('d1')).mockResolvedValueOnce(renamed)
    const asks: RenameAsk[] = []
    const outcome = await renameMount('team', 'crew', async ask => {
      asks.push(ask)
      return true
    })
    expect(outcome).toEqual({ kind: 'renamed' })
    expect(asks.map(a => [a.from, a.to, a.changed, a.plan.agents])).toEqual([['team', 'crew', false, ['alice']]])
    expect(daemon.busCommand.mock.calls[1]).toEqual([
      'library.renameMount',
      { mount: 'team', to: 'crew', yes: true, root_generation: 7, plan_digest: 'd1' },
    ])
  })

  it('a plan the library outran comes back fresh, marked changed, and its own tokens go next', async () => {
    daemon.busCommand
      .mockRejectedValueOnce(unconfirmed('d1'))
      .mockRejectedValueOnce(refusal('CONFLICT', 'root-generation-stale', { given: 7, current: 8, plan, plan_digest: 'd2' }))
      .mockResolvedValueOnce(renamed)
    const changed: boolean[] = []
    await renameMount('team', 'crew', async ask => {
      changed.push(ask.changed)
      return true
    })
    expect(changed).toEqual([false, true])
    expect(daemon.busCommand.mock.calls[2][1]).toEqual({ mount: 'team', to: 'crew', yes: true, root_generation: 8, plan_digest: 'd2' })
  })

  it('a declined plan sends nothing more', async () => {
    daemon.busCommand.mockRejectedValueOnce(unconfirmed('d1'))
    expect(await renameMount('team', 'crew', async () => false)).toEqual({ kind: 'cancelled' })
    expect(daemon.busCommand).toHaveBeenCalledTimes(1)
    expect(daemon.invalidate).not.toHaveBeenCalled()
  })

  it('answers a part-way stop with its line, and rejects with any other refusal', async () => {
    daemon.busCommand.mockResolvedValueOnce({ stopped: { code: 'x', args: {}, message: 'disk full' } })
    expect(await renameMount('team', 'crew', async () => true)).toEqual({ kind: 'stopped', why: 'disk full' })
    const taken = refusal('CONFLICT', 'mount-name-taken', { name: 'crew' })
    daemon.busCommand.mockRejectedValueOnce(taken)
    await expect(renameMount('team', 'crew', async () => true)).rejects.toBe(taken)
  })
})

describe('mount writes', () => {
  it('mark the library reads stale once the daemon applied them', async () => {
    daemon.busCommand.mockResolvedValueOnce({})
    await addMount('team', 'C:/team')
    expect(daemon.busCommand).toHaveBeenCalledWith('library.addMount', { name: 'team', path: 'C:/team' })
    expect(daemon.invalidate).toHaveBeenCalledTimes(1)
    daemon.busCommand.mockRejectedValueOnce(new Error('no'))
    await expect(addMount('x', 'C:/x')).rejects.toThrow('no')
    expect(daemon.invalidate).toHaveBeenCalledTimes(1)
  })
})

describe('refreshLibrary', () => {
  it('marks the library reads stale once the refresh answered, not when it failed', async () => {
    const answer = { changed: 1, problems: [], no_kind: [], skipped_links: [], errors: [] }
    daemon.busCommand.mockResolvedValueOnce(answer)
    expect(await refreshLibrary('team')).toBe(answer)
    expect(daemon.busCommand).toHaveBeenCalledWith('library.refresh', { folder: 'team' })
    expect(daemon.invalidate).toHaveBeenCalledTimes(1)
    daemon.busCommand.mockRejectedValueOnce(new Error('bad path'))
    await expect(refreshLibrary('x')).rejects.toThrow('bad path')
    expect(daemon.invalidate).toHaveBeenCalledTimes(1)
  })
})
