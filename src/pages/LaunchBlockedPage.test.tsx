import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// Models Tauri's targets: a listener registered with `target` hears only emits to that label; one without hears every emit.
const LABEL = 'launch-blocked-1'
type Listener = { event: string; target?: string; handler: (e: { payload: unknown }) => void }
const listeners: Listener[] = []
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (event: string, handler: (e: { payload: unknown }) => void, options?: { target?: string }) => {
    const entry = { event, target: options?.target, handler }
    listeners.push(entry)
    return () => listeners.splice(listeners.indexOf(entry), 1)
  }),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: LABEL }) }))

function emitTo(label: string, payload: unknown): void {
  for (const l of listeners.filter((l) => l.event === 'launch-blocked:updated' && (l.target === undefined || l.target === label))) {
    l.handler({ payload })
  }
}

const invokeMock = vi.fn(async (_cmd: string, ..._rest: unknown[]) => undefined as unknown)
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, ...rest: unknown[]) => invokeMock(cmd, ...rest),
}))

vi.mock('../theme/uiSettings', () => ({ installUiSettings: () => () => {} }))
const firstPaint = vi.fn()
vi.mock('../theme/firstPaint', () => ({ reportFirstPaint: (g: number | null) => firstPaint(g) }))

import LaunchBlockedPage from './LaunchBlockedPage'

const view = {
  revision: 1,
  agent_id: 'bbbbbbbb-0000-4000-8000-000000000002',
  agent_name: 'reviewer',
  reasons: [
    { kind: 'broken', item: 'team/review.yaml', via: [], code: 'yaml-syntax', args: {}, line: 3 },
    { kind: 'broken', item: 'team/x.md', via: [], code: 'from-a-newer-daemon', args: {} },
  ],
}

beforeEach(() => {
  listeners.length = 0
  invokeMock.mockReset()
  firstPaint.mockReset()
  invokeMock.mockImplementation(async (cmd: string) => (cmd === 'launch_blocked_view' ? view : undefined))
})

afterEach(() => cleanup())

describe('LaunchBlockedPage', () => {
  it('shows the agent and each reason as a launch line made from its code + args, then reports its first paint', async () => {
    render(<LaunchBlockedPage />)
    expect((await screen.findByTestId('launch-blocked-agent')).textContent).toBe('reviewer')
    const lines = screen.getAllByRole('listitem').map((li) => li.textContent)
    expect(lines).toEqual([
      'team/review.yaml (line 3): YAML syntax error',
      'team/x.md: refused (from-a-newer-daemon)',
    ])
    expect(screen.getByRole('heading').textContent).toBe('Launch blocked')
    expect(firstPaint).toHaveBeenCalledWith(null)
  })

  it('replaces its content with what the shell pushes when it reuses the window', async () => {
    render(<LaunchBlockedPage />)
    await screen.findByTestId('launch-blocked-agent')
    act(() => {
      emitTo(LABEL, { ...view, revision: 2, reasons: [{ kind: 'broken', item: 'team/y.yaml', via: [], code: 'not-found', args: {} }] })
    })
    expect(screen.getAllByRole('listitem').map((li) => li.textContent)).toEqual(['team/y.yaml: not found'])
  })

  it("ignores another block window's push and a view older than the one shown", async () => {
    render(<LaunchBlockedPage />)
    await screen.findByTestId('launch-blocked-agent')
    act(() => {
      emitTo('launch-blocked-2', { ...view, revision: 9, agent_name: 'other', reasons: [] })
      emitTo(LABEL, { ...view, revision: 3, reasons: [{ kind: 'broken', item: 'a', via: [], code: 'not-found', args: {} }] })
      emitTo(LABEL, { ...view, revision: 2, reasons: [{ kind: 'broken', item: 'b', via: [], code: 'not-found', args: {} }] })
    })
    expect(screen.getByTestId('launch-blocked-agent').textContent).toBe('reviewer')
    expect(screen.getAllByRole('listitem').map((li) => li.textContent)).toEqual(['a: not found'])
  })

  it('reads after its listener is registered and keeps a push newer than the late read', async () => {
    let answer: (v: unknown) => void = () => {}
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'launch_blocked_view' ? new Promise((resolve) => (answer = resolve)) : Promise.resolve(undefined),
    )
    render(<LaunchBlockedPage />)
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('launch_blocked_view'))
    expect(listeners.some((l) => l.target === LABEL)).toBe(true)
    act(() => emitTo(LABEL, { ...view, revision: 5, reasons: [] }))
    await act(async () => answer({ ...view, revision: 4 }))
    expect(screen.queryAllByRole('listitem')).toHaveLength(0)
    expect(screen.getByText('Nothing blocks this launch now.')).toBeTruthy()
  })

  // QA: the page runs outside the app root, so with no colour of its own its text was the UA's black on the dark theme.
  it("draws its text in the theme's text colours, the × included", async () => {
    const { container } = render(<LaunchBlockedPage />)
    const agent = await screen.findByTestId('launch-blocked-agent')
    expect((container.firstElementChild as HTMLElement).style.color).toBe('var(--text)')
    expect(screen.getByRole('button', { name: 'Close' }).style.color).toBe('var(--text)')
    expect(agent.style.color).toBe('var(--text-muted)')
    for (const line of [screen.getByRole('heading'), ...screen.getAllByRole('listitem')]) {
      expect(line.style.color, 'inherits the root colour').toBe('')
    }
  })

  it('closes through the shell with × and with Esc', async () => {
    render(<LaunchBlockedPage />)
    await screen.findByTestId('launch-blocked-agent')
    fireEvent.click(screen.getByRole('button', { name: 'Close' }))
    fireEvent.keyDown(window, { key: 'Escape' })
    fireEvent.keyDown(window, { key: 'Enter' })
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'close_launch_blocked')).toHaveLength(2)
  })

  it('says so when the content cannot be read, and still reports its first paint', async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'launch_blocked_view') throw new Error('not a block window')
      return undefined
    })
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    render(<LaunchBlockedPage />)
    expect((await screen.findByRole('alert')).textContent).toBe('Could not read why the launch was blocked.')
    expect(screen.queryAllByRole('listitem')).toHaveLength(0)
    expect(firstPaint).toHaveBeenCalledWith(null)
  })
})
