import { beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({ busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))
const drafts = vi.hoisted(() => ({ followReply: vi.fn(async (_daemonId: string | null, _rows: () => unknown): Promise<string | null> => null) }))
vi.mock('../../../components/preset/draftReplies', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../components/preset/draftReplies')>()),
  followReply: (daemonId: string | null, rows: () => unknown) => drafts.followReply(daemonId, rows),
}))

import { BusCommandError, OutcomeUnknownError } from '../../../api/agentClient'
import { escapeControls } from '../../../lib/launchText'
import { isStaleGeneration, RenameRefused, renameFailureWhy, renameItem, type ReferencesAsk } from './newItem'

/** The daemon answers the rename of `m/a.md` with this one row. */
function answering(row: { status: string; code: string | null; args: unknown; to?: string }) {
  daemon.busCommand.mockResolvedValue({
    items: [{ path: 'm/a.md', trashed: [], original: null, left: [], to: null, ...row }],
    mapping: row.status === 'done' ? [{ from: 'm/a.md', to: row.to, exact: false }] : [],
    detached: [], detached_exact: [],
    written: [],
    skipped: [],
    trees: [],
    agents: [],
    stopped: null,
    new_agent_preset: null,
  })
}

const confirm = vi.fn(async (_ask: ReferencesAsk): Promise<'keep' | 'detach' | null> => null)
const rename = (folderish = false) => renameItem({ path: 'm/a.md', folderish }, 'b.md', 1n, 'd', confirm)
async function refusal(): Promise<RenameRefused> {
  const e: unknown = await rename().then(
    () => null,
    (reason: unknown) => reason,
  )
  expect(e).toBeInstanceOf(RenameRefused)
  return e as RenameRefused
}

beforeEach(() => {
  daemon.busCommand.mockReset()
  drafts.followReply.mockClear()
})

describe("renameItem — the status of the answer's row", () => {
  it('done: resolves the new path, the drafts told once', async () => {
    answering({ status: 'done', to: 'm/b.md', code: null, args: null })
    expect(await rename()).toEqual({ path: 'm/b.md', outside: false, left: null })
    expect(daemon.busCommand.mock.calls).toEqual([
      ['library.rename', { path: 'm/a.md', name: 'b.md', root_generation: 1n }],
      ['library.read', { path: 'm/b.md', text: false }],
    ])
    expect(drafts.followReply).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['not-found: outside the library', new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found', args: {} } }), true],
    ['another refusal: not known to be outside', new BusCommandError({ code: 'CONFLICT', message: 'm', args: { code: 'library-unavailable', args: {} } }), false],
    ['no answer: not known to be outside', new OutcomeUnknownError('lost'), false],
  ])('done, and a read of the new path answers %s', async (_what, error, outside) => {
    answering({ status: 'done', to: 'm/b.md', code: null, args: null })
    const renamed = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.read') throw error
      return renamed(name, args)
    })
    expect(await rename()).toEqual({ path: 'm/b.md', outside, left: null })
  })

  it('a folder is not looked for: no read finds a plain one', async () => {
    answering({ status: 'done', to: 'm/b.md', code: null, args: null })
    expect((await rename(true))?.outside).toBe(false)
    expect(daemon.busCommand.mock.calls.map(([name]) => name)).toEqual(['library.rename'])
  })

  it('skipped (the item has that name already) is no refusal', async () => {
    answering({ status: 'skipped', code: 'in-place', args: {} })
    expect(await rename()).toEqual({ path: 'm/b.md', outside: false, left: null })
  })

  it.each([
    ['conflict', 'name-exists', { path: 'm/b.md' }, 'the name b.md is already used'],
    ['failed', 'not-found', { path: 'm/a.md' }, 'it is no longer there'],
    ['failed', 'path-through-link', { path: 'm/a.md' }, 'its path goes through a link'],
    ['failed', 'library-unavailable', { mount: 'm', message: 'missing' }, 'its library folder cannot be read'],
    ['failed', 'library-write-failed', { path: 'm/a.md', to: 'm/b.md', why: 'Access is denied.' }, 'Access is denied.'],
    ['failed', 'a-code-of-tomorrow', { path: 'm/a.md' }, 'an unexpected error occurred'],
    ['failed', 'a-code-of-tomorrow', null, 'an unexpected error occurred'],
  ])('%s %s rejects with the reason in words, the code only in the message for the log; the drafts are not told', async (status, code, args, why) => {
    answering({ status, code, args })
    const e = await refusal()
    expect(e.why).toBe(why)
    expect(e.message).toBe(`${status} ${JSON.stringify({ code, args })}`)
    expect(drafts.followReply).not.toHaveBeenCalled()
  })

  it("the system's reason is shown with its control characters escaped", async () => {
    const why = 'Access\x1b[31m is denied.'
    answering({ status: 'failed', code: 'library-write-failed', args: { why } })
    const shown = (await refusal()).why
    expect(shown).toBe(escapeControls(why))
    expect(shown).not.toContain('\x1b')
  })
})

describe('renameItem — what did not follow', () => {
  const done = { items: [], mapping: [], detached: [], detached_exact: [], written: [], skipped: [], trees: [], agents: [], stopped: null, new_agent_preset: null }

  it('a stop at the agents names no file: its reason does; the drafts that stayed come last', async () => {
    drafts.followReply.mockResolvedValueOnce('map refused')
    daemon.busCommand.mockResolvedValue({
      ...done,
      skipped: [{ path: 'm/p.yaml', code: 'rev-mismatch', args: { why: 'changed' } }],
      stopped: { path: null, code: 'profile-store-refused', args: { why: 'agent-profiles.json is read-only' }, message: 'library.rename: profile-store-refused' },
    })
    expect((await rename())?.left).toBe(
      'Some references still name the old path:\nm/p.yaml: changed\nagent-profiles.json is read-only\nUnsaved drafts still name the old paths: map refused',
    )
  })
})

describe('renameItem — a reference fix that stopped part-way', () => {
  it('names the presets, the agents and the setting it left as they were', async () => {
    daemon.busCommand.mockResolvedValue({
      items: [], mapping: [], detached: [], detached_exact: [], written: ['m/aa.yaml'], skipped: [], trees: [], agents: [], new_agent_preset: null,
      stopped: { path: 'm/ro.yaml', code: 'library-write-failed', args: { why: 'Access is denied.' }, message: '' },
      unfixed: { presets: ['m/zz.yaml'], agents: [{ id: '1', name: 'hanna' }], new_agent_preset: true },
    })
    expect((await rename())?.left).toBe(
      'Some references still name the old path:\nm/ro.yaml: Access is denied.\nPresets not changed: m/zz.yaml\nAgents not changed: hanna\nSetting not changed: Preset attached to new agents',
    )
  })
})

describe('renameItem — skipped rows that are no reference left behind', () => {
  const skipping = (...skipped: { path: string; code: string }[]) =>
    daemon.busCommand.mockResolvedValue({
      items: [], mapping: [], detached: [], detached_exact: [], written: [], trees: [], agents: [], stopped: null, new_agent_preset: null,
      skipped: skipped.map(row => ({ ...row, args: {} })),
    })

  it("a mount's own row (nothing is known of what it holds), a file that is gone and one that is no preset now: nothing is said", async () => {
    skipping({ path: 'team', code: 'library-unavailable' }, { path: 'm/gone.yaml', code: 'not-found' }, { path: 'm/x.yaml', code: 'wrong-kind' })
    expect((await rename())?.left).toBeNull()
  })

  it('a known referrer in a mount that cannot be read has a row of its own, and is told', async () => {
    skipping({ path: 'team', code: 'library-unavailable' }, { path: 'team/p.yaml', code: 'library-unavailable' })
    expect((await rename())?.left).toBe('Some references still name the old path:\nteam/p.yaml: its library folder cannot be read')
  })
})

describe('renameFailureWhy — an error of the command, in words', () => {
  const error = (word: string, args: unknown = {}) => new BusCommandError({ code: 'CONFLICT', message: `library.rename: ${word}`, args: { code: word, args } })
  it.each([
    ['item-path-invalid', { why: 'a dot or temp name' }, 'the name .x is not valid as a file or folder name'],
    ['root-generation-stale', { given: 1, current: 2 }, 'the library folders changed since they were read — they are read again, try again'],
    ['library-unavailable', { mount: 'm' }, 'its library folder cannot be read'],
    ['a-code-of-tomorrow', { path: 'm/a.md' }, 'an unexpected error occurred'],
  ])('%s', (word, args, why) => {
    expect(renameFailureWhy(error(word, args), '.x')).toBe(why)
    expect(isStaleGeneration(error(word, args))).toBe(word === 'root-generation-stale')
  })

  it("a refusal without a reason code (the agents' store) shows no code either; a transport error keeps its text", () => {
    expect(renameFailureWhy(new BusCommandError({ code: 'CONFLICT', message: 'library.rename: read-only' }), 'x')).toBe('an unexpected error occurred')
    expect(renameFailureWhy(new Error('socket closed'), 'x')).toBe('socket closed')
  })

  it('a refusal that is no question, or a question without its plan, is not asked but thrown', async () => {
    for (const e of [error('root-generation-stale'), error('skill-unconfirmed'), new OutcomeUnknownError('lost')]) {
      daemon.busCommand.mockRejectedValueOnce(e)
      await expect(rename()).rejects.toBe(e)
    }
    expect(confirm).not.toHaveBeenCalled()
  })
})
