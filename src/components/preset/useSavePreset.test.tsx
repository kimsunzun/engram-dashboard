import { act, cleanup, render, renderHook, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({ busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

import { BusCommandError } from '../../api/agentClient'
import { clearLibraryQueriesForTest, LibraryQueryProvider, usePresetGet } from '../../slots/library/libraryQueries'
import type { PresetSaveArgs } from '../../api/busTypes'
import { useSavePreset } from './useSavePreset'

const GENERATION = 7 as unknown as bigint

const ARGS: PresetSaveArgs = {
  path: 'team/p.yaml',
  presets: [],
  instructions: [{ path: 'team/a.md', backend: 'claude' }],
  skills: [],
  settings: [{ path: 'team/s.yaml' }],
  root_generation: GENERATION,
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

const request = (instance: number, id: number) => ({ instance, id, generation: GENERATION, args: ARGS })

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
  it('sends the arguments as given; on success hands the request back and puts the answer in the query data', async () => {
    render(
      <LibraryQueryProvider>
        <Rev />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(screen.getByTestId('rev').textContent).toBe('r1'))
    const onSaved = vi.fn()
    const { result } = renderHook(() => useSavePreset(onSaved))
    let outcome: Promise<unknown> = Promise.resolve()
    act(() => {
      outcome = result.current.save(request(3, 4))
    })
    expect(result.current.state).toEqual({ saving: true, failure: null })
    await act(async () => {
      await expect(outcome).resolves.toEqual({ status: 'saved' })
    })
    expect(result.current.state).toEqual({ saving: false, failure: null })
    expect(saves()).toEqual([['preset.save', ARGS]])
    expect(onSaved).toHaveBeenCalledWith(request(3, 4))
    await waitFor(() => expect(screen.getByTestId('rev').textContent).toBe('r2'))
    expect(daemon.busCommand.mock.calls.filter(([n]) => n === 'preset.get')).toHaveLength(1)
  })

  it('a refusal keeps the draft (no mark) and gives the reason — each mismatch with its list in the UI words', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const refusal = new BusCommandError({
      code: 'INVALID_ARGUMENT',
      message: 'refused',
      args: { code: 'preset-save-refused', items: [{ list: 'skills', path: 'team/x', code: 'wrong-kind' }] },
    })
    daemon.busCommand.mockRejectedValue(refusal)
    const onSaved = vi.fn()
    const { result } = renderHook(() => useSavePreset(onSaved))
    let outcome: Promise<unknown> = Promise.resolve()
    act(() => {
      outcome = result.current.save(request(1, 2))
    })
    await act(async () => {
      await expect(outcome).resolves.toEqual({ status: 'failed', error: refusal })
    })
    expect(result.current.state).toEqual({ saving: false, failure: 'the edits do not fit — team/x in Skills (wrong-kind)' })
    expect(onSaved).not.toHaveBeenCalled()
    expect(error).toHaveBeenCalledWith('[PresetEditor] preset.save refused: preset-save-refused')
  })

  it.each([
    ['not-found', 'NOT_FOUND', 'the preset is no longer there (moved, renamed or deleted)'],
    ['root-generation-stale', 'CONFLICT', 'the library folders changed since this preset was read'],
  ])('a %s refusal is named so', async (code, kind, why) => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    daemon.busCommand.mockRejectedValue(new BusCommandError({ code: kind, message: 'no', args: { code } }))
    const { result } = renderHook(() => useSavePreset(() => {}))
    act(() => void result.current.save(request(1, 1)))
    await waitFor(() => expect(result.current.state).toEqual({ saving: false, failure: why }))
  })

  it('a transport failure is logged as a failure, not as a refusal', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    daemon.busCommand.mockRejectedValue(new Error('socket closed'))
    const { result } = renderHook(() => useSavePreset(() => {}))
    act(() => void result.current.save(request(1, 1)))
    await waitFor(() => expect(result.current.state).toEqual({ saving: false, failure: 'socket closed' }))
    expect(error).toHaveBeenCalledWith('[PresetEditor] preset.save failed: Error: socket closed')
  })

  it('one save at a time: a save asked for while one is out is not sent and answers busy; once it answers, the next is sent', async () => {
    const first = deferred()
    daemon.busCommand.mockImplementationOnce(() => first.promise)
    const onSaved = vi.fn()
    const { result } = renderHook(() => useSavePreset(onSaved))
    act(() => void result.current.save(request(1, 1)))
    let second: Promise<unknown> = Promise.resolve()
    act(() => {
      second = result.current.save(request(1, 2))
    })
    await expect(second).resolves.toEqual({ status: 'busy' })
    expect(saves()).toHaveLength(1)
    await act(async () => first.resolve(answer('r2')))
    expect(onSaved.mock.calls).toEqual([[request(1, 1)]])
    expect(result.current.state).toEqual({ saving: false, failure: null })
    await act(async () => {
      await expect(result.current.save(request(1, 2))).resolves.toEqual({ status: 'saved' })
    })
    expect(saves()).toHaveLength(2)
    expect(onSaved.mock.calls).toEqual([[request(1, 1)], [request(1, 2)]])
  })

  it('a failure line stays while the next save is out and goes when it succeeds; dismiss takes it away too', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const retry = deferred()
    daemon.busCommand
      .mockImplementationOnce(async () => {
        throw new Error('lost')
      })
      .mockImplementationOnce(() => retry.promise)
      .mockImplementationOnce(async () => {
        throw new Error('lost again')
      })
    const { result } = renderHook(() => useSavePreset(() => {}))
    await act(async () => void (await result.current.save(request(1, 1))))
    expect(result.current.state).toEqual({ saving: false, failure: 'lost' })
    act(() => void result.current.save(request(1, 2)))
    expect(result.current.state).toEqual({ saving: true, failure: 'lost' })
    await act(async () => retry.resolve(answer('r2')))
    expect(result.current.state).toEqual({ saving: false, failure: null })
    await act(async () => void (await result.current.save(request(1, 3))))
    expect(result.current.state).toEqual({ saving: false, failure: 'lost again' })
    act(() => result.current.dismiss())
    expect(result.current.state).toEqual({ saving: false, failure: null })
  })
})
