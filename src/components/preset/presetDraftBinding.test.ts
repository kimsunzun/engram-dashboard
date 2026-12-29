import { waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PresetGetOk } from '../../api/busTypes'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import { presetDrafts } from '../../api/presetDrafts'
import { entryArgs, shownLists, type DraftLists } from './presetDraft'
import { PresetDraftBinding, type BindingHost } from './presetDraftBinding'
import { sendDraftMap } from './draftViews'

const P = 'team/p.yaml'
const lists = (skills: string[]): DraftLists => ({
  presets: [],
  instructions: [],
  skills: skills.map(path => ({ path, backend: null })),
  hooks: [],
  settings: [],
  folders: [],
})
const file = (skills: string[], rev = 'r1'): PresetGetOk => ({
  path: P,
  rev,
  presets: [],
  instructions: [],
  skills: skills.map((path, i) => ({ path, line: i + 1 })),
  hooks: [],
  settings: [],
  folders: [],
  conflicts: [],
  problems: [],
  notices: [],
  agents: 0,
})
const shownSkills = (binding: PresetDraftBinding) => shownLists(binding.getState().view)?.skills.map(s => s.path) ?? null
const writtenSkills = () => shell.callsOf('draft_write').map(a => (a.current as { skills: { path: string }[] }).skills.map(s => s.path))
const removeFirst = (binding: PresetDraftBinding) => binding.edit({ type: 'remove', section: 'skills', index: 0 })

let shell: FakeDraftShell
const started: PresetDraftBinding[] = []

function bind(host: Partial<BindingHost> = {}): PresetDraftBinding {
  const binding = new PresetDraftBinding('d', P, { reread: () => {}, element: () => null, ...host })
  binding.start()
  started.push(binding)
  return binding
}

async function loaded(host: Partial<BindingHost> = {}): Promise<PresetDraftBinding> {
  const binding = bind(host)
  await waitFor(() => expect(binding.getState().open).toBe(true))
  return binding
}

beforeEach(() => {
  shell = installFakeDraftShell()
  shell.put('d', P, entryArgs(lists(['team/a', 'team/b', 'team/c'])))
  vi.spyOn(console, 'error').mockImplementation(() => {})
  vi.spyOn(console, 'warn').mockImplementation(() => {})
})

afterEach(() => {
  for (const binding of started.splice(0)) binding.stop()
  removeFakeDraftShell()
  vi.restoreAllMocks()
})

describe('PresetDraftBinding — a change stays pending until the shell takes it', () => {
  it('a change queued behind a write out is written before the view closes its key', async () => {
    const binding = await loaded()
    shell.holdWrites = true
    removeFirst(binding)
    removeFirst(binding)
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(1))
    binding.stop()
    expect(shell.callsOf('draft_close')).toEqual([])
    shell.releaseWrites()
    await waitFor(() => expect(shell.callsOf('draft_close')).toHaveLength(1))
    expect(writtenSkills()).toEqual([['team/b', 'team/c'], ['team/c']])
    expect(shell.entry('d', P)!.current).toEqual(entryArgs(lists(['team/c'])))
    // The close goes after the last write.
    expect(shell.calls.map(c => c.cmd).slice(-2)).toEqual(['draft_write', 'draft_close'])
  })

  it('a refused write keeps the change shown and pending: a save asks it again, and says why when refused again, saving nothing', async () => {
    const binding = await loaded()
    shell.refuseNext('draft_write', 'invalid-argument', 'too many items', 2)
    removeFirst(binding)
    await waitFor(() => expect(binding.getState().failure).toBe('too many items'))
    expect(shownSkills(binding)).toEqual(['team/b', 'team/c'])
    await expect(binding.save()).resolves.toEqual({ failure: 'too many items' })
    expect(shell.callsOf('draft_write')).toHaveLength(2)
    expect(shell.callsOf('draft_save')).toEqual([])
    expect(binding.getState().saveFailure).toBe('too many items')
    // The refusals are spent: the next save writes the change first, then saves it.
    await expect(binding.save()).resolves.toEqual({ outcome: { outcome: 'saved', same: true } })
    expect(shell.entry('d', P)!.baseline).toEqual(entryArgs(lists(['team/b', 'team/c'])))
  })

  it("a change made after the save went out makes a saved answer's same false", async () => {
    const binding = await loaded()
    removeFirst(binding)
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(1))
    let finish: (rev: string) => void = () => {}
    shell.save = () => new Promise(resolve => (finish = resolve))
    shell.holdWrites = true
    const saving = binding.save()
    await waitFor(() => expect(shell.callsOf('draft_save')).toHaveLength(1))
    removeFirst(binding)
    finish('r2')
    await expect(saving).resolves.toEqual({ outcome: { outcome: 'saved', same: false } })
    shell.releaseWrites()
  })
})

describe('PresetDraftBinding — a draft turned clean is read again', () => {
  it('after Discard All, and after its own revert, a view whose draft the shell put back reads its preset again', async () => {
    const reread = vi.fn()
    const binding = await loaded({ reread })
    reread.mockClear()
    removeFirst(binding)
    await waitFor(() => expect(shell.entry('d', P)!.current).toEqual(entryArgs(lists(['team/b', 'team/c']))))
    await presetDrafts.discardAll('d')
    await waitFor(() => expect(binding.dirty).toBe(false))
    expect(reread).toHaveBeenCalledTimes(1)
    removeFirst(binding)
    await waitFor(() => expect(binding.dirty).toBe(true))
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(2))
    await expect(binding.revert()).resolves.toBeNull()
    expect(binding.dirty).toBe(false)
    expect(reread).toHaveBeenCalledTimes(2)
  })
})

describe('PresetDraftBinding — reads', () => {
  it('only a read started after the open answered is handed to the shell, with the rev held at its start', async () => {
    const binding = bind()
    expect(binding.beginRead()).toBeNull()
    await waitFor(() => expect(binding.getState().open).toBe(true))
    const end = binding.beginRead()!
    const rev = binding.rev
    end.done(file(['team/a', 'team/b', 'team/c']))
    await waitFor(() => expect(shell.callsOf('draft_refresh')).toHaveLength(1))
    expect(shell.callsOf('draft_refresh')[0].seenRev).toBe(rev)
  })
})

describe('PresetDraftBinding — recovering a draft that cannot be opened or read', () => {
  it('a failed open: a save says why instead of waiting, and tries the open again first', async () => {
    const binding = await loaded()
    shell.refuseNext('draft_write', 'draft-gone')
    shell.refuseNext('draft_open', 'ipc', 'the shell did not answer', 2)
    removeFirst(binding)
    await waitFor(() => expect(binding.getState().failure).toBe('the shell did not answer'))
    expect(shownSkills(binding)).toEqual(['team/b', 'team/c'])
    await expect(binding.save()).resolves.toEqual({ failure: 'the shell did not answer' })
    expect(shell.callsOf('draft_open')).toHaveLength(3)
    // The open goes through now: the change is written, then saved.
    await expect(binding.save()).resolves.toEqual({ outcome: { outcome: 'saved', same: true } })
    expect(shell.callsOf('draft_open')).toHaveLength(4)
    expect(shell.entry('d', P)!.baseline).toEqual(entryArgs(lists(['team/b', 'team/c'])))
  })

  it('a reopened draft whose reads keep failing gives a save its reason; once a read goes through the change is written and saved', async () => {
    let read: 'fail' | 'ok' = 'fail'
    let bound: PresetDraftBinding | null = null
    const binding = await loaded({
      reread: () => {
        // The first open's read is not needed here: the draft is loaded.
        const end = bound?.beginRead() ?? null
        if (end === null) return
        queueMicrotask(() => (read === 'fail' ? end.failed(new Error('link lost')) : end.done(file(['team/a', 'team/b', 'team/c'], 'r1'))))
      },
    })
    bound = binding
    removeFirst(binding)
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(1))
    // The shell forgot the draft: the next write is refused, and the key opened again is not loaded.
    shell.entries.clear()
    removeFirst(binding)
    await waitFor(() => expect(shell.callsOf('draft_open')).toHaveLength(2))
    await expect(binding.save()).resolves.toEqual({ failure: 'the preset could not be read (link lost)' })
    expect(shownSkills(binding)).toEqual(['team/c'])
    read = 'ok'
    await expect(binding.save()).resolves.toEqual({ outcome: { outcome: 'saved', same: true } })
    expect(shell.entry('d', P)!.baseline).toEqual(entryArgs(lists(['team/c'])))
  })

  it('a map that moves the key while it is opened again: the view keeps the new key and registers there, its change still shown', async () => {
    const binding = await loaded()
    shell.refuseNext('draft_write', 'draft-gone')
    const release = shell.holdAnswer('draft_open')
    removeFirst(binding)
    await waitFor(() => expect(shell.callsOf('draft_open')).toHaveLength(2))
    binding.applyMap({ op: 1, mapping: [{ from: P, to: 'team/q.yaml', exact: true }], removed: [], removed_exact: [], moved: [{ from: P, to: 'team/q.yaml' }], displaced: [] })
    release()
    await waitFor(() => expect(shell.callsOf('draft_open')).toHaveLength(3))
    expect(shell.callsOf('draft_open')[2]).toEqual({ daemonId: 'd', path: 'team/q.yaml' })
    expect(shell.callsOf('draft_close')).toEqual([{ daemonId: 'd', path: P }])
    await waitFor(() => expect(binding.getState().open).toBe(true))
    expect(binding.path).toBe('team/q.yaml')
    expect(shownSkills(binding)).toEqual(['team/b', 'team/c'])
  })

  it('a change the shell refused as gone stays shown across the reopen and is written once the key is held again', async () => {
    const binding = await loaded()
    shell.refuseNext('draft_write', 'draft-gone')
    removeFirst(binding)
    await waitFor(() => expect(shell.callsOf('draft_open')).toHaveLength(2))
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(2))
    expect(shownSkills(binding)).toEqual(['team/b', 'team/c'])
    expect(shell.entry('d', P)!.current).toEqual(entryArgs(lists(['team/b', 'team/c'])))
  })

  it('a draft the shell no longer holds is only opened again: no error is logged, one refused for another reason is', async () => {
    const binding = await loaded()
    shell.refuseNext('draft_write', 'draft-gone')
    removeFirst(binding)
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(2))
    await waitFor(() => expect(binding.getState().open).toBe(true))
    expect(console.error).not.toHaveBeenCalled()
    shell.refuseNext('draft_write', 'ipc', 'the shell did not answer')
    removeFirst(binding)
    await waitFor(() => expect(binding.getState().failure).toBe('the shell did not answer'))
    expect(console.error).toHaveBeenCalledTimes(1)
  })
})

describe('PresetDraftBinding — a structural rewrite of the file under an unsaved draft', () => {
  const relink = { mapping: [{ from: 'team/a', to: 'team/x', exact: true }], removed: [], removedExact: [], written: [P], trashed: [] }

  // The file as the next preset.get reads it; the reread answers it a microtask after it starts, as a cache refetch would.
  async function dirtyView(disk: { file: PresetGetOk }) {
    let bound: PresetDraftBinding | null = null
    const binding = await loaded({
      reread: () => {
        const end = bound?.beginRead() ?? null
        if (end === null) return
        const answer = disk.file
        queueMicrotask(() => end.done(answer))
      },
    })
    bound = binding
    removeFirst(binding)
    await waitFor(() => expect(shell.entry('d', P)!.current).toEqual(entryArgs(lists(['team/b', 'team/c']))))
    return binding
  }

  it.each(['before', 'after'] as const)(
    "the person's own relink shows no hint, though the read the library change started answers %s the rewrite",
    async when => {
      const disk = { file: file(['team/a', 'team/b', 'team/c']) }
      const binding = await dirtyView(disk)
      // library-changed rang as the daemon wrote the file: its read starts before the shell's rewrite.
      const early = binding.beginRead()!
      disk.file = file(['team/x', 'team/b', 'team/c'], 'r2')
      if (when === 'before') {
        early.done(disk.file)
        await waitFor(() => expect(shell.callsOf('draft_refresh').slice(-1)[0]?.file).toMatchObject({ rev: 'r2' }))
        await waitFor(() => expect(binding.getState().hint).toBe(true))
      }
      await sendDraftMap('d', relink)
      if (when === 'after') early.done(disk.file)
      await waitFor(() => expect(shell.entry('d', P)!.baseRev).toBe('r2'))
      await waitFor(() => expect(binding.getState().hint).toBe(false))
      expect(binding.dirty).toBe(true)
      expect(shell.entry('d', P)!.baseline).toEqual(entryArgs(lists(['team/x', 'team/b', 'team/c'])))
    },
  )

  it('a file that holds more than the rewrite keeps the hint', async () => {
    const disk = { file: file(['team/a', 'team/b', 'team/c']) }
    const binding = await dirtyView(disk)
    disk.file = file(['team/x', 'team/b', 'team/c', 'team/outside'], 'r3')
    await sendDraftMap('d', relink)
    await waitFor(() => expect(shell.callsOf('draft_refresh').slice(-1)[0]?.file).toMatchObject({ rev: 'r3' }))
    await waitFor(() => expect(binding.getState().hint).toBe(true))
    expect(shell.entry('d', P)!.baseRev).toBe('r1')
  })
})
