import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const busMock = vi.hoisted(() => ({ busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => busMock.busCommand(name, args) },
}))

import type { AgentPresetsOk, LibraryKind } from '../../api/busTypes'
import { dropDaemonCopies } from '../../store/daemonReplaced'
import {
  clearLibraryQueriesForTest,
  invalidateLibrary,
  LibraryQueryProvider,
  putAgentPresetsView,
  rereadPreset,
  onPresetRead,
  useAgentPresetsView,
  useLibraryFolders,
  useLibraryList,
  useLibraryRead,
  useLibrarySkillMember,
  useLibrarySkillMembers,
  useLibraryStatus,
  usePresetCheck,
  usePresetGet,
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

  it('skill members are walked to the last page and joined; one member reads with its folder and path', async () => {
    busMock.busCommand.mockImplementation(async (name, args) => {
      const { cursor } = (args ?? {}) as { cursor?: string | null }
      if (name === 'library.skillMembers') {
        return cursor == null
          ? { folder: 'team/review', rows: [{ path: 'team/review/a.md' }], cursor: 'p2', partial: false, unlisted: [] }
          : { folder: 'team/review', rows: [{ path: 'team/review/b.md' }], cursor: null, partial: true, unlisted: ['team/review/x'] }
      }
      return { answered: name }
    })
    function Skill() {
      return (
        <>
          <Show name="members" q={useLibrarySkillMembers('team/review')} />
          <Show name="member" q={useLibrarySkillMember('team/review', 'team/review/b.md')} />
          <Show name="none" q={useLibrarySkillMember(null, 'team/review/b.md')} />
        </>
      )
    }
    render(
      <LibraryQueryProvider>
        <Skill />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(screen.getByTestId('members').textContent).not.toBe('none'))
    expect(JSON.parse(screen.getByTestId('members').textContent!)).toEqual({
      rows: [{ path: 'team/review/a.md' }, { path: 'team/review/b.md' }],
      partial: true,
      unlisted: ['team/review/x'],
    })
    expect(calls('library.skillMembers')).toEqual([
      ['library.skillMembers', { folder: 'team/review', cursor: null }],
      ['library.skillMembers', { folder: 'team/review', cursor: 'p2' }],
    ])
    await waitFor(() => expect(screen.getByTestId('member').textContent).toBe('{"answered":"library.skillMember"}'))
    expect(calls('library.skillMember')).toEqual([['library.skillMember', { folder: 'team/review', path: 'team/review/b.md' }]])
  })

  it('preset.get reads one preset; preset.check judges the lists given and sends nothing for null', async () => {
    const draft = { path: 'team/p.yaml', presets: [], instructions: [{ path: 'team/a.md', backend: null }], skills: [], hooks: [], settings: [], folders: [] }
    function Preset() {
      return (
        <>
          <Show name="get" q={usePresetGet('team/p.yaml')} />
          <Show name="check" q={usePresetCheck(draft)} />
          <Show name="none" q={usePresetCheck(null)} />
        </>
      )
    }
    render(
      <LibraryQueryProvider>
        <Preset />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(screen.getByTestId('check').textContent).toBe('{"answered":"preset.check"}'))
    expect(screen.getByTestId('get').textContent).toBe('{"answered":"preset.get"}')
    expect(calls('preset.get')).toEqual([['preset.get', { path: 'team/p.yaml' }]])
    expect(calls('preset.check')).toEqual([['preset.check', draft]])
    expect(screen.getByTestId('none').getAttribute('data-pending')).toBe('true')
  })

  it('onPresetRead hears each preset.get as it starts, keyed by the daemon, and tells that read its own answer or failure; rereadPreset reads it again', async () => {
    let fail = false
    busMock.busCommand.mockImplementation(async name => {
      if (name === 'library.status') return { daemon_id: 'd' }
      if (name === 'preset.get' && fail) throw new Error('link lost')
      return { answered: name }
    })
    const heard: string[] = []
    const release = onPresetRead((path, daemonId) => {
      const read = `${path}@${daemonId}`
      heard.push(`start ${read}`)
      return {
        done: answer => heard.push(`done ${read} ${JSON.stringify(answer)}`),
        failed: error => heard.push(`failed ${read} ${(error as Error).message}`),
      }
    })
    function Get() {
      return <Show name="get" q={usePresetGet('team/p.yaml')} />
    }
    render(
      <LibraryQueryProvider>
        <Get />
      </LibraryQueryProvider>,
    )
    // ADR-0525: the read under the daemon `library.status` names is its own — one daemon's answer never stands for another's.
    await waitFor(() => expect(heard).toContain('done team/p.yaml@d {"answered":"preset.get"}'))
    heard.length = 0
    fail = true
    await act(async () => {
      await rereadPreset('team/p.yaml')
    })
    expect(heard).toEqual(['start team/p.yaml@d', 'failed team/p.yaml@d link lost'])
    fail = false
    await act(async () => {
      await rereadPreset('team/p.yaml')
    })
    expect(heard.slice(2)).toEqual(['start team/p.yaml@d', 'done team/p.yaml@d {"answered":"preset.get"}'])
    release()
    await act(async () => {
      await rereadPreset('team/p.yaml')
    })
    expect(heard).toHaveLength(4)
  })

  it('an agent.presets read out when an edit answer is put answers that view, never its own older one; the read after it shows its own', async () => {
    const shown: unknown[] = []
    function Agent() {
      const q = useAgentPresetsView('a1')
      shown.push(q.data)
      return <Show name="agent" q={q} />
    }
    const reads: ((value: unknown) => void)[] = []
    busMock.busCommand.mockImplementation(name => (name === 'agent.presets' ? new Promise(resolve => reads.push(resolve)) : Promise.resolve({})))
    render(
      <LibraryQueryProvider>
        <Agent />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(reads).toHaveLength(1))
    await act(async () => reads[0]({ read: 1 }))
    await waitFor(() => expect(screen.getByTestId('agent').textContent).toBe('{"read":1}'))
    await act(async () => {
      void invalidateLibrary()
    })
    expect(reads).toHaveLength(2)
    const edited = { put: true } as unknown as AgentPresetsOk
    act(() => putAgentPresetsView('a1', edited))
    await act(async () => reads[1]({ read: 2 }))
    // The read that may predate the edit is followed by one more.
    await waitFor(() => expect(reads).toHaveLength(3))
    await act(async () => reads[2]({ read: 3 }))
    await waitFor(() => expect(screen.getByTestId('agent').textContent).toBe('{"read":3}'))
    expect(shown).toContainEqual(edited)
    expect(shown).not.toContainEqual({ read: 2 })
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

  it('a change signal during the first read queues one more read after it, whose answer is shown', async () => {
    let answerFirst: (v: unknown) => void = () => {}
    busMock.busCommand.mockImplementationOnce(() => new Promise(resolve => (answerFirst = resolve)))
    busMock.busCommand.mockImplementation(async () => ({ read: 'after the change' }))
    render(
      <LibraryQueryProvider>
        <Status />
      </LibraryQueryProvider>,
    )
    await waitFor(() => expect(calls('library.status')).toHaveLength(1))
    await act(async () => {
      void invalidateLibrary()
      void invalidateLibrary()
    })
    expect(calls('library.status')).toHaveLength(1)
    await act(async () => {
      answerFirst({ read: 'before the change' })
    })
    await waitFor(() => expect(screen.getByTestId('status').textContent).toBe('{"read":"after the change"}'))
    expect(calls('library.status')).toHaveLength(2)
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

// A phone was given another PC (ADR-0554): the link stands for a daemon that has none of what was read.
describe('libraryQueries — another daemon', () => {
  const text = (name: string) => screen.getByTestId(name).textContent
  const settle = () => act(async () => new Promise<void>(resolve => setTimeout(resolve, 0)))
  /** TanStack tells its observers in a task of its own, which can come after `settle`. */
  const shows = (name: string, value: string) => waitFor(() => expect(text(name)).toBe(value))

  /** A daemon that answers when the test says; `answer` answers every read of `name` still out. */
  function slowDaemon() {
    const out: { name: string; resolve: (v: unknown) => void }[] = []
    busMock.busCommand.mockImplementation(name => new Promise(resolve => out.push({ name, resolve })))
    return (name: string, value: unknown) =>
      act(async () => {
        const due = out.filter(read => read.name === name)
        expect(due.length).toBeGreaterThan(0)
        for (const read of due) read.resolve(value)
        // TanStack tells its observers in a later task.
        await new Promise<void>(resolve => setTimeout(resolve, 0))
      })
  }

  it('nothing read from the first one is shown while the second does not answer, and a read still out lands nowhere', async () => {
    const answerA = slowDaemon()
    const screens = (
      <LibraryQueryProvider>
        <Status />
      </LibraryQueryProvider>
    )
    const { rerender } = render(screens)
    await answerA('library.status', { of: 'A' })
    await shows('status', '{"of":"A"}')
    // Asked again: this read is still out when the PC changes.
    act(() => void invalidateLibrary())
    await settle()
    expect(calls('library.status')).toHaveLength(2)

    const answerB = slowDaemon()
    act(() => dropDaemonCopies())
    await settle()
    expect(text('status')).toBe('none')
    expect(calls('library.status')).toHaveLength(3)
    await answerA('library.status', { of: 'A, late' })
    expect(text('status')).toBe('none')
    // A screen opened only now does not get it from the cache either.
    rerender(<p />)
    rerender(screens)
    expect(text('status')).toBe('none')

    await answerB('library.status', { of: 'B' })
    await shows('status', '{"of":"B"}')
  })

  it("an agent's view put after an edit does not stand in for the next daemon's answer", async () => {
    putAgentPresetsView('a', { of: 'A' } as unknown as AgentPresetsOk)
    dropDaemonCopies()
    function View() {
      return <Show name="view" q={useAgentPresetsView('a')} />
    }
    const answerB = slowDaemon()
    render(
      <LibraryQueryProvider>
        <View />
      </LibraryQueryProvider>,
    )
    await settle()
    expect(text('view')).toBe('none')
    await answerB('agent.presets', { of: 'B' })
    await shows('view', '{"of":"B"}')
  })
})
