// The unsaved-drafts summary (`draftSummary.ts`) over the fake draft shell: a list answer an event overtook is not shown, whatever read
//   asked for it, and what shows in the end is what the shell holds.

import { cleanup, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import { readDraftList, rereadDrafts, useUnsavedDrafts, watchDrafts } from './draftSummary'
import { entryArgs, type DraftLists } from './presetDraft'

const P = 'team/p.yaml'
const Q = 'team/q.yaml'
const lists = (skills: string[]) =>
  entryArgs({ presets: [], instructions: [], skills: skills.map(path => ({ path, backend: null })), hooks: [], settings: [], folders: [] } satisfies DraftLists)

let shell: FakeDraftShell

/** The shell's draft of `path` turns unsaved or clean, and says so. */
function turns(path: string, dirty: boolean) {
  shell.put('d', path, lists(dirty ? [] : ['team/a']), { baseline: lists(['team/a']) })
  shell.emit('drafts:changed', { daemon_id: 'd', path, dirty, saving: false })
}

const { waitFor } = vi
const reads = () => shell.callsOf('draft_list').length
let surface: { current: ReturnType<typeof useUnsavedDrafts> }
/** The drafts a surface shows as unsaved. */
const unsaved = () => surface.current.rows.map(row => row.path)

/** Every read of the store, started after its first one landed. */
const READS: [string, () => unknown][] = [
  ['the re-read of the library screens', rereadDrafts],
  ['the read of a held quit', () => readDraftList('d')],
]

beforeEach(() => {
  shell = installFakeDraftShell()
  surface = renderHook(() => useUnsavedDrafts('d')).result
})
afterEach(() => {
  cleanup()
  removeFakeDraftShell()
  vi.restoreAllMocks()
})

describe('a list answer older than an event', () => {
  // [Revert] as the press that brings the focus back — that press re-reads the list, and its answer came after the "clean" event.
  it.each(READS)('%s: a draft that turned clean meanwhile stays clean, and the list is read again', async (_name, start) => {
    turns(P, true)
    watchDrafts('d')
    await waitFor(() => expect(unsaved()).toEqual([P]))
    const release = shell.holdAnswer('draft_list')
    start()
    await waitFor(() => expect(reads()).toBe(2))
    turns(P, false)
    release()
    await waitFor(() => expect(reads()).toBe(3))
    await waitFor(() => expect(unsaved()).toEqual([]))
  })

  it.each(READS)('%s: a draft that turned unsaved meanwhile stays unsaved', async (_name, start) => {
    watchDrafts('d')
    await waitFor(() => expect(reads()).toBe(1))
    const release = shell.holdAnswer('draft_list')
    start()
    await waitFor(() => expect(reads()).toBe(2))
    turns(P, true)
    release()
    await waitFor(() => expect(reads()).toBe(3))
    await waitFor(() => expect(unsaved()).toEqual([P]))
  })

  it('the first read of a daemon: the event stands, and the drafts only the list names show too', async () => {
    shell.put('d', Q, lists([]), { baseline: lists(['team/a']) })
    const release = shell.holdAnswer('draft_list')
    watchDrafts('d')
    await waitFor(() => expect(reads()).toBe(1))
    turns(P, true)
    release()
    await waitFor(() => expect(unsaved()).toEqual([P, Q]))
  })

  it('what the shell holds shows in the end though no event follows: an event that was the older one does not stay', async () => {
    watchDrafts('d')
    await waitFor(() => expect(reads()).toBe(1))
    const release = shell.holdAnswer('draft_list')
    rereadDrafts()
    await waitFor(() => expect(reads()).toBe(2))
    // Sent before the draft turned clean, delivered last.
    shell.emit('drafts:changed', { daemon_id: 'd', path: P, dirty: true, saving: false })
    release()
    await waitFor(() => expect(reads()).toBe(3))
    await waitFor(() => expect(unsaved()).toEqual([]))
  })

  it('the "could not be written" mark is kept the same way', async () => {
    watchDrafts('d')
    await waitFor(() => expect(reads()).toBe(1))
    const list = shell.invoke.bind(shell)
    const release = shell.holdAnswer('draft_list')
    let failed = false
    vi.spyOn(shell, 'invoke').mockImplementation(async <T,>(cmd: string, args?: Record<string, unknown>) => {
      const unwritten = failed
      const answer = await list<object>(cmd, args)
      return (cmd === 'draft_list' ? { ...answer, unwritten } : answer) as T
    })
    rereadDrafts()
    await waitFor(() => expect(reads()).toBe(2))
    failed = true
    shell.emit('drafts:unwritten', { failed })
    release()
    await waitFor(() => expect(reads()).toBe(3))
    await waitFor(() => expect(surface.current.unwritten).toBe(true))
  })
})

it('the list is read once the events are heard: a change between the two is not missed', async () => {
  let heard = () => {}
  const listen = shell.listen.bind(shell)
  vi.spyOn(shell, 'listen').mockImplementation(async (event, handler) => {
    await new Promise<void>(go => (heard = go))
    return listen(event, handler)
  })
  const read = readDraftList('d')
  await Promise.resolve()
  expect(reads()).toBe(0)
  heard()
  await waitFor(() => expect(shell.listen).toHaveBeenCalledTimes(2))
  expect(reads()).toBe(0)
  heard()
  expect(await read).toBe(true)
  expect(reads()).toBe(1)
})
