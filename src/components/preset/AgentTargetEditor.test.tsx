import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({ answers: new Map<string, unknown>() }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: async (name: string, args: { path?: string }) => {
      const value = daemon.answers.get(`${name} ${args.path}`) ?? daemon.answers.get(name)
      if (value === undefined) throw new Error(`unexpected ${name}`)
      return value
    },
  },
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: async () => undefined }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))

import type { AgentPresetsOk, PresetGetOk } from '../../api/busTypes'
import { __resetRegistryForTest } from '../../commands/registry'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { resetAgentPresetsCollapseForTest } from '../../slots/agent-presets/agentPresetsCollapse'
import type { AgentTargetEdits } from './AgentTargetEditor'
import { selectionFills } from '../../styles/testing/selectionFills'
import editorRowCss from './editorRow.css?raw'
import PresetEditor from './PresetEditor'

const AGENT = 'a-1'

const VIEW: AgentPresetsOk = {
  agent_id: AGENT,
  name: 'reviewer',
  default_preset: true,
  presets: ['team/a.yaml', 'team/b.yaml'],
  cwd: 'D:/work',
  workspace_lock: null,
  harness: 'claude',
  mode: 'Terminal',
  base_rev: 'r',
  takes_presets: true,
  folders: [],
  conflicts: [],
  problems: [],
  notices: [],
}

const A_VIEW: PresetGetOk = {
  path: 'team/a.yaml',
  rev: 'r1',
  presets: [],
  instructions: [{ path: 'team/rules.md', line: 2 }],
  skills: [],
  hooks: [],
  settings: [],
  folders: [],
  conflicts: [],
  problems: [],
  notices: [],
  agents: 1,
}

async function mount(edits: AgentTargetEdits) {
  render(
    <LibraryQueryProvider>
      <PresetEditor target={{ kind: 'agent', agentId: AGENT }} agentEdits={edits} />
    </LibraryQueryProvider>,
  )
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0)
  })
}

const row = (name: string) => screen.getByRole('listitem', { name })

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  daemon.answers.clear()
  daemon.answers.set('agent.presets', VIEW)
  daemon.answers.set('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [] })
  daemon.answers.set('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
  daemon.answers.set('preset.get team/a.yaml', A_VIEW)
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  resetAgentPresetsCollapseForTest()
  vi.useRealTimers()
})

it('the box around the areas says that its bar hides (ADR-0602)', async () => {
  await mount({})
  expect(document.querySelector('[data-agent-area="Presets"]')!.closest('.overflow-auto')!.classList.contains('engram-scrollbar-hides')).toBe(true)
})

describe('AgentTargetEditor — the edits a host turns on', () => {
  it('detach: × on every row of the Presets area, built-in/presets/default.yaml included; rows inside a preset have none', async () => {
    await mount({ detach: true })
    expect(within(row('Default (built-in)')).getByRole('button', { name: 'Remove Default (built-in)' })).toBeTruthy()
    expect(within(row('b.yaml')).getByRole('button', { name: 'Remove b.yaml' })).toBeTruthy()
    fireEvent.click(row('a.yaml'))
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(within(row('rules.md')).queryByRole('button', { name: /^Remove/ })).toBeNull()
  })

  it('attach: "+" and "⇐" on the Presets head — ⇐ says why it is off while no library slot holds a preset', async () => {
    await mount({ attach: true })
    const head = document.querySelector<HTMLElement>('[data-agent-area="Presets"]')!
    expect(within(head).getByRole('button', { name: 'Add to Presets' })).toBeTruthy()
    const fromLibrary = within(head).getByRole('button', { name: 'Select a preset in a library slot first' }) as HTMLButtonElement
    expect(fromLibrary.getAttribute('aria-disabled')).toBe('true')
  })

  it('reorder: ⋮⋮ on the attached presets only', async () => {
    await mount({ reorder: true })
    expect(row('Default (built-in)').querySelector('[data-reorder-index]')).toBeNull()
    expect(row('a.yaml').querySelector('[data-reorder-index]')?.getAttribute('data-reorder-index')).toBe('0')
    expect(row('b.yaml').querySelector('[data-reorder-index]')?.getAttribute('data-reorder-index')).toBe('1')
  })

  it('relink: [Relink] beside "Not found" on a not-found attached preset; without it the row has none', async () => {
    const missing = { kind: 'missing', item: 'team/b.yaml', via: [], code: 'not-found', args: {} } as const
    daemon.answers.set('agent.presets', { ...VIEW, problems: [missing] })
    await mount({ relink: true })
    expect(within(row('b.yaml')).getByRole('button', { name: 'Relink b.yaml' })).toBeTruthy()
    cleanup()
    clearLibraryQueriesForTest()
    await mount({ detach: true })
    expect(row('b.yaml').textContent).toContain('Not found')
    expect(within(row('b.yaml')).queryByRole('button', { name: 'Relink b.yaml' })).toBeNull()
  })

  it('no "+" or "⇐" for an agent whose backend takes no presets, even when turned on', async () => {
    daemon.answers.set('agent.presets', { ...VIEW, takes_presets: false, presets: [] })
    await mount({ attach: true, detach: true, reorder: true, relink: true })
    expect(screen.queryByRole('button', { name: 'Add to Presets' })).toBeNull()
    expect(screen.queryByRole('button', { name: /library slot first|Add selected preset/ })).toBeNull()
  })

  it('the selected row is drawn active only while a row of this editor holds the focus (editorRow.css · C11 · R10)', async () => {
    const { active } = selectionFills(editorRowCss)
    await mount({ detach: true })
    fireEvent.click(row('b.yaml'))
    expect(row('b.yaml').matches(active)).toBe(false)
    act(() => row('a.yaml').focus())
    expect(row('b.yaml').matches(active)).toBe(true)
    act(() => screen.getByRole('button', { name: /Graph/ }).focus())
    expect(row('b.yaml').matches(active)).toBe(false)
  })

  it('with no edits turned on: no ×, no ⋮⋮ and no head buttons', async () => {
    await mount({})
    expect(screen.queryByRole('button', { name: /^Remove/ })).toBeNull()
    expect(document.querySelector('[data-reorder-index]')).toBeNull()
    expect(screen.queryByRole('button', { name: 'Add to Presets' })).toBeNull()
  })
})

describe('AgentTargetEditor — the working folder field', () => {
  it('shows the stored folder with the OS separators; that folder typed either way offers no Apply', async () => {
    await mount({})
    const field = screen.getByRole('textbox', { name: 'Working folder path' }) as HTMLInputElement
    expect(field.value).toBe('D:\\work')
    fireEvent.change(field, { target: { value: 'D:/work' } })
    expect(screen.queryByRole('button', { name: 'Apply' })).toBeNull()
    fireEvent.change(field, { target: { value: 'D:\\work' } })
    expect(screen.queryByRole('button', { name: 'Apply' })).toBeNull()
    fireEvent.change(field, { target: { value: 'D:\\other' } })
    expect(screen.getByRole('button', { name: 'Apply' })).toBeTruthy()
  })
})
