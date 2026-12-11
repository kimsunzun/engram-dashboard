import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const busMock = vi.hoisted(() => ({ busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => busMock.busCommand(name, args) },
}))

import type { LibraryKind } from '../../api/busTypes'
import {
  clearLibraryQueriesForTest,
  invalidateLibrary,
  LibraryQueryProvider,
  useLibraryFolders,
  useLibraryList,
  useLibraryRead,
  useLibraryStatus,
  type LibraryQuery,
} from './libraryQueries'

function Show({ name, q }: { name: string; q: LibraryQuery<unknown> }) {
  return (
    <div data-testid={name} data-pending={String(q.isPending)}>
      {q.error ? `error:${q.error.message}` : q.data === undefined ? 'none' : JSON.stringify(q.data)}
    </div>
  )
}

function Status() {
  return <Show name="status" q={useLibraryStatus()} />
}

function MaybeStatus({ show }: { show: boolean }) {
  return show ? <Status /> : null
}

function Reads({ path, kinds }: { path: string | null; kinds: LibraryKind[] | null }) {
  return (
    <>
      <Show name="folders" q={useLibraryFolders()} />
      <Show name="list" q={useLibraryList('team', 'rev', kinds)} />
      <Show name="read" q={useLibraryRead(path)} />
    </>
  )
}

const calls = (name: string) => busMock.busCommand.mock.calls.filter(([n]) => n === name)

beforeEach(() => {
  busMock.busCommand.mockReset()
  busMock.busCommand.mockImplementation(async name => ({ answered: name }))
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
})

describe('libraryQueries — one bus command per read (ADR-0426)', () => {
  it('each hook sends its command with its arguments and shows the answer', async () => {
    render(
      <LibraryQueryProvider>
        <Status />
        <Reads path="team/rules.md" kinds={['Skill', 'SkillFile']} />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(screen.getByTestId('read').textContent).toBe('{"answered":"library.read"}'))
    expect(screen.getByTestId('status').textContent).toBe('{"answered":"library.status"}')
    expect(calls('library.status')).toEqual([['library.status', {}]])
    expect(calls('library.folders')).toEqual([['library.folders', {}]])
    expect(calls('library.list')).toEqual([['library.list', { folder: 'team', query: 'rev', kinds: ['Skill', 'SkillFile'] }]])
    expect(calls('library.read')).toEqual([['library.read', { path: 'team/rules.md', text: true }]])
  })

  it('a read with no path sends nothing and stays pending', async () => {
    render(
      <LibraryQueryProvider>
        <Reads path={null} kinds={null} />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(screen.getByTestId('list').textContent).not.toBe('none'))
    expect(calls('library.list')).toEqual([['library.list', { folder: 'team', query: 'rev', kinds: null }]])
    expect(calls('library.read')).toEqual([])
    expect(screen.getByTestId('read').getAttribute('data-pending')).toBe('true')
  })

  it('a refusal is the hook error after one call — no retry', async () => {
    busMock.busCommand.mockRejectedValue(new Error('library-unavailable: the library root cannot be read'))
    render(
      <LibraryQueryProvider>
        <Status />
      </LibraryQueryProvider>,
    )
    await waitFor(() =>
      expect(screen.getByTestId('status').textContent).toBe('error:library-unavailable: the library root cannot be read'),
    )
    expect(calls('library.status')).toHaveLength(1)
  })

  it('it reads while the browser reports no network (a local bus read)', async () => {
    // The provider subscribes to the browser's online state when it mounts — go offline after that, then start the read.
    const { rerender } = render(
      <LibraryQueryProvider>
        <MaybeStatus show={false} />
      </LibraryQueryProvider>,
    )
    act(() => {
      window.dispatchEvent(new Event('offline'))
    })
    try {
      rerender(
        <LibraryQueryProvider>
          <MaybeStatus show />
        </LibraryQueryProvider>,
      )
      await waitFor(() => expect(screen.getByTestId('status').textContent).toBe('{"answered":"library.status"}'))
    } finally {
      act(() => {
        window.dispatchEvent(new Event('online'))
      })
    }
  })

  it('a window focus does not re-fetch; invalidateLibrary re-fetches what is shown, once', async () => {
    // jsdom's document is not visible, which TanStack reads as unfocused — make the focus event a real one.
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible')
    render(
      <LibraryQueryProvider>
        <Status />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(screen.getByTestId('status').textContent).not.toBe('none'))
    await act(async () => {
      window.dispatchEvent(new Event('visibilitychange'))
      // TanStack reacts to the focus through a chain of microtasks; one macrotask turn drains them all — the checkpoint for "no fetch".
      await new Promise(resolve => setTimeout(resolve, 0))
    })
    expect(calls('library.status')).toHaveLength(1)
    await act(async () => {
      await invalidateLibrary()
    })
    expect(calls('library.status')).toHaveLength(2)
    visibility.mockRestore()
  })
})
