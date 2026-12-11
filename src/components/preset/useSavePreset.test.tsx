import { act, cleanup, render, renderHook, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({ busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

import { BusCommandError } from '../../api/agentClient'
import { clearLibraryQueriesForTest, LibraryQueryProvider, usePresetGet } from '../../slots/library/libraryQueries'
import type { DraftLists } from './presetDraft'
import { useSavePreset } from './useSavePreset'

const LISTS: DraftLists = {
  presets: [],
  instructions: [{ path: 'team/a.md', backend: 'claude' }],
  skills: [],
  hooks: [{ path: 'team/h', backend: null }],
  settings: [{ path: 'team/s.yaml', backend: null }],
  folders: [{ path: 'D:/docs', backend: null }],
}

const answer = (rev: string) => ({
  path: 'team/p.yaml',
  rev,
  presets: [],
  instructions: [],
  skills: [],
  hooks: [],
  settings: [],
  folders: [],
  conflicts: [],
  problems: [],
  notices: [],
  agents: 0,
})

function deferred() {
  let resolve: (v: unknown) => void = () => {}
  let reject: (e: unknown) => void = () => {}
  const promise = new Promise<unknown>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

function Rev() {
  const q = usePresetGet('team/p.yaml')
  return <p data-testid="rev">{q.data?.rev ?? 'none'}</p>
}

const saves = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'preset.save')

beforeEach(() => {
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async name => (name === 'preset.get' ? answer('r1') : answer('r2')))
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
})

describe('useSavePreset — the [Save] state machine over preset.save (M81 · M86)', () => {
  it('sends the lists with hooks and folders and no base_rev; on success marks the snapshot and puts the answer in the query data', async () => {
    render(
      <LibraryQueryProvider>
        <Rev />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(screen.getByTestId('rev').textContent).toBe('r1'))
    const onSaved = vi.fn()
    const { result } = renderHook(() => useSavePreset(onSaved))
    act(() => result.current.save({ id: 4, path: 'team/p.yaml', lists: LISTS }))
    expect(result.current.state).toEqual({ status: 'saving' })
    await waitFor(() => expect(result.current.state).toEqual({ status: 'idle' }))
    expect(saves()).toEqual([
      [
        'preset.save',
        {
          path: 'team/p.yaml',
          presets: [],
          instructions: [{ path: 'team/a.md', backend: 'claude' }],
          skills: [],
          hooks: [{ path: 'team/h', backend: null }],
          settings: [{ path: 'team/s.yaml' }],
          folders: ['D:/docs'],
        },
      ],
    ])
    expect(onSaved).toHaveBeenCalledWith(4)
    expect(screen.getByTestId('rev').textContent).toBe('r2')
    expect(daemon.busCommand.mock.calls.filter(([n]) => n === 'preset.get')).toHaveLength(1)
  })

  it('a refusal keeps the draft (no mark) and gives the reason, each mismatch of preset-save-refused named', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    daemon.busCommand.mockRejectedValue(
      new BusCommandError({
        code: 'INVALID_ARGUMENT',
        message: 'refused',
        args: { code: 'preset-save-refused', items: [{ list: 'skills', path: 'team/x', code: 'wrong-kind' }] },
      }),
    )
    const onSaved = vi.fn()
    const { result } = renderHook(() => useSavePreset(onSaved))
    act(() => result.current.save({ id: 1, path: 'team/p.yaml', lists: LISTS }))
    await waitFor(() =>
      expect(result.current.state).toEqual({ status: 'refused', why: 'the edits do not fit — team/x in skills (wrong-kind)' }),
    )
    expect(onSaved).not.toHaveBeenCalled()
  })

  it('a preset moved or deleted since is refused not-found and named so', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    daemon.busCommand.mockRejectedValue(new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found' } }))
    const { result } = renderHook(() => useSavePreset(() => {}))
    act(() => result.current.save({ id: 1, path: 'team/p.yaml', lists: LISTS }))
    await waitFor(() =>
      expect(result.current.state).toEqual({
        status: 'refused',
        why: 'the preset is no longer there (moved, renamed or deleted)',
      }),
    )
  })

  it('when saves overlap only the reply of the last one sent applies — an earlier success or refusal arriving later is dropped', async () => {
    const first = deferred()
    const second = deferred()
    daemon.busCommand.mockImplementationOnce(() => first.promise).mockImplementationOnce(() => second.promise)
    const onSaved = vi.fn()
    const { result } = renderHook(() => useSavePreset(onSaved))
    act(() => result.current.save({ id: 1, path: 'team/p.yaml', lists: LISTS }))
    act(() => result.current.save({ id: 2, path: 'team/p.yaml', lists: LISTS }))
    await act(async () => second.resolve(answer('r3')))
    expect(onSaved.mock.calls).toEqual([[2]])
    expect(result.current.state).toEqual({ status: 'idle' })
    await act(async () => first.reject(new Error('late')))
    await act(async () => first.resolve(answer('r2')))
    expect(onSaved.mock.calls).toEqual([[2]])
    expect(result.current.state).toEqual({ status: 'idle' })
  })
})
