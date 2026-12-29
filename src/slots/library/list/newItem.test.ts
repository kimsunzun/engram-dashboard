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

import { escapeControls } from '../../../lib/launchText'
import { RenameRefused, renameItem } from './newItem'

/** The daemon answers the rename of `m/a.md` with this one row. */
function answering(row: { status: string; code: string | null; args: unknown; to?: string }) {
  daemon.busCommand.mockResolvedValue({
    items: [{ path: 'm/a.md', trashed: [], original: null, left: [], to: null, ...row }],
    mapping: row.status === 'done' ? [{ from: 'm/a.md', to: row.to, exact: false }] : [],
    detached: [],
    written: [],
    skipped: [],
    trees: [],
    agents: [],
    stopped: null,
    new_agent_preset: null,
  })
}

const rename = () => renameItem('m/a.md', 'b.md', 1n, 'd')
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
    expect(await rename()).toEqual({ path: 'm/b.md', drafts: null })
    expect(daemon.busCommand.mock.calls).toEqual([['library.rename', { path: 'm/a.md', name: 'b.md', root_generation: 1n }]])
    expect(drafts.followReply).toHaveBeenCalledTimes(1)
  })

  it('skipped (the item has that name already) is no refusal', async () => {
    answering({ status: 'skipped', code: 'in-place', args: {} })
    expect(await rename()).toEqual({ path: 'm/b.md', drafts: null })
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
