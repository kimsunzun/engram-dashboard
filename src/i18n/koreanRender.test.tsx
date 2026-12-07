// ADR-0432: the Korean-render guard — renders a fixed list of surfaces and states in Korean and fails when a visible
//   string (text node, `aria-label`, `title`, `placeholder`) equals an `en.ts` value that differs from its `ko.ts`
//   value, or contains a static piece (3+ characters around `{…}`) of such a value with placeholders. It stands in for the
//   hard-coded-text check the Korean test default used to give; a surface or state not rendered here is not covered.
// Fixtures use no table words and no raw English error causes (ADR-0383 decision 2 keeps those English inside Korean text).

import { act, cleanup, fireEvent, render, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest'

import type { UsageLimitSnapshot } from '../../crates/engram-dashboard-protocol/bindings/UsageLimitSnapshot'
import type { Band } from '../../src-tauri/bindings/Band'

// ── Shell and transport stubs ──
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: { window?: string; viewId?: string }) => {
    if (cmd === 'list_tabs') {
      return { label: args?.window, window_id: `wid-${args?.window}`, tabs: [{ id: 'v1', name: 'alpha', named: true }], active: 'v1', version: 1 }
    }
    if (cmd === 'get_view') {
      return {
        view_id: args?.viewId,
        layout: { type: 'slot', id: 's-main', content: { type: 'empty' } },
        focused_slot_id: 's-main',
        foreign_slots: [],
        slot_spatial: [],
        slot_rects: [],
        split_rects: [],
        ratio_min: 0.1,
        ratio_max: 0.9,
        version: 1,
      }
    }
    if (cmd === 'window_role') return { role: 'model', generation: null }
    if (cmd === 'restore_status') {
      return { crash_copy: 'none', saved_at_ms: null, windows: null, tabs: null, durable: null, saves: true, state_file: 'ok' }
    }
    if (cmd === 'window_control') return { deferred: false, pending: false, shown_all: false, focused: false, close: 'kept' }
    if (cmd === 'reference_graph_take') return null
    return undefined
  }),
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/api/app', () => ({ getIdentifier: async () => 'com.engram.test' }))
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn(async () => undefined) }))

// One agentClient for every surface — the connection band reads `connection*` and is driven by `emitBand`.
const { client, listeners } = vi.hoisted(() => {
  const listeners = new Set<(state: string) => void>()
  const client = {
    connectionState: 'connected' as string,
    connectionBand: null as unknown,
    connectionError: null as string | null,
    onConnectionStateChange(cb: (state: string) => void) {
      listeners.add(cb)
      cb(client.connectionState)
      return () => {
        listeners.delete(cb)
      }
    },
    getAgents: vi.fn(async () => []),
    listProfiles: vi.fn(async () => []),
    subscribeOutput: vi.fn(async () => ({ unsubscribe: vi.fn() })),
    writeStdin: vi.fn(async () => undefined),
    resizePty: vi.fn(async () => undefined),
    getUsageSnapshot: vi.fn(async () => ({ socketEpoch: 0, snapshots: [] })),
    refreshUsageLimits: vi.fn(async () => undefined),
    busCommand: vi.fn(async (_name: string): Promise<unknown> => undefined),
    onLibraryChanged: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  }
  return { client, listeners }
})
vi.mock('../api/clientFactory', () => ({
  agentClient: client,
  getAgentClient: vi.fn(),
  getDaemonControl: () => ({ start: vi.fn(async () => undefined) }),
  attachDaemonAtBoot: vi.fn(async () => {}),
}))

// App's global wiring is out of scope (`App.test.tsx`).
vi.mock('../theme/uiSettings', () => ({ installUiSettings: () => () => {} }))
vi.mock('../commands/viewCommandBridge', () => ({ installViewCommandBridge: () => () => {} }))
vi.mock('../components/ui/nativeScrollActivity', () => ({ installNativeScrollActivity: () => () => {} }))
vi.mock('../theme/firstPaint', () => ({ reportFirstPaint: vi.fn() }))
vi.mock('../store/eventBus', async importOriginal => ({
  ...(await importOriginal<typeof import('../store/eventBus')>()),
  initEventBus: vi.fn(async () => {}),
}))

// The agent slot bodies draw a terminal or a chat stream — their own text is out of this list.
vi.mock('../components/slot/TerminalSlot', () => ({ default: () => <div data-testid="terminal-slot" /> }))
vi.mock('../components/slot/RichSlot', () => ({ default: () => <div data-testid="rich-slot" /> }))
vi.mock('../components/slot/DomSlot', () => ({ default: () => <div data-testid="dom-slot" /> }))

import App from '../App'
import AgentList from '../components/agent/AgentList'
import ConnectionNotice from '../components/layout/ConnectionNotice'
import RestoreModal from '../components/layout/RestoreModal'
import StateFileNotice from '../components/layout/StateFileNotice'
import TitleRow from '../components/layout/titleRow/TitleRow'
import ViewLayoutRenderer from '../components/layout/ViewLayoutRenderer'
import { OVERLAY_SELECTOR } from '../components/slot/interruptKey'
import UsageSlot from '../components/slot/UsageSlot'
import ReferenceGraphSlot from '../slots/reference-graph/ReferenceGraphSlot'
import SettingsSlot from '../slots/settings/SettingsSlot'
import { node, sampleReply } from '../slots/reference-graph/testing/graphFixtures'
import { view } from '../api/testing/fakeRestoreIpc'
import type { StateFileStatus } from '../api/restoreClient'
import type { AgentInfo, AgentProfile, Capabilities } from '../api/types'
import type { WindowFrameSource } from '../components/layout/dock/windowFrame'
import { useAgentStore } from '../store/agentStore'
import { useUsageStore } from '../store/usageStore'
import { en } from './en'
import { __test__, setLanguage, t } from './index'
import { ko } from './ko'

const HANGUL = /[\u{AC00}-\u{D7A3}]/u

// ── The check ──
type Table = Record<string, Record<string, string>>

/** `en` values that differ from `ko`: plain values are matched by equality, values with placeholders by static piece. */
function englishOnly(): { plain: Map<string, string>; pieces: Array<[string, string]> } {
  const plain = new Map<string, string>()
  const pieces: Array<[string, string]> = []
  const placeholder = new RegExp(__test__.WORD_PLACEHOLDER.source, 'g')
  const koTable = ko as unknown as Table
  for (const [ns, group] of Object.entries(en as unknown as Table)) {
    for (const [key, value] of Object.entries(group)) {
      if (koTable[ns][key] === value) continue
      if (!placeholder.test(value)) {
        plain.set(value, `${ns}.${key}`)
        continue
      }
      placeholder.lastIndex = 0
      for (const piece of value.replace(placeholder, '\0').split('\0')) {
        if (piece.length >= 3) pieces.push([piece, `${ns}.${key}`])
      }
    }
  }
  return { plain, pieces }
}

const ENGLISH = englishOnly()

/**
 * Every visible string under `root`, untrimmed: text nodes and the `aria-label` · `title` · `placeholder` values. Pieces keep
 * their spaces, so they are matched against untrimmed text — JSX `Resets at {time}` renders the text node `Resets at `.
 */
function visibleStrings(root: Element): string[] {
  const out: string[] = []
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
  for (let n = walker.nextNode(); n !== null; n = walker.nextNode()) {
    if (n.parentElement?.closest('style, script')) continue
    const text = n.textContent ?? ''
    if (text.trim()) out.push(text)
  }
  for (const el of root.querySelectorAll('[aria-label], [title], [placeholder]')) {
    for (const attr of ['aria-label', 'title', 'placeholder']) {
      const value = el.getAttribute(attr) ?? ''
      if (value.trim()) out.push(value)
    }
  }
  return out
}

/** Asserts the rendered document is Korean and shows no English table text. */
function expectNoEnglish(): void {
  const strings = visibleStrings(document.body)
  expect(strings.some(s => HANGUL.test(s)), 'the surface rendered Korean text').toBe(true)
  const found: string[] = []
  for (const s of strings) {
    const key = ENGLISH.plain.get(s.trim())
    if (key) found.push(`${key}: ${s}`)
    for (const [piece, pieceKey] of ENGLISH.pieces) if (s.includes(piece)) found.push(`${pieceKey} (${JSON.stringify(piece)}): ${s}`)
  }
  expect(found).toEqual([])
}

// ── Fixtures ──
const caps = (): Capabilities => ({
  input: { raw: true, message: false, attachment: false },
  output: { terminal_bytes: true, structured: false, markdown: false, tool_events: false, usage: false },
  control: { resize: true, interrupt: true, cancel: false, graceful_shutdown: true },
  session: { resume: true, snapshot: false, cwd_env: true },
  model: { select: false, temperature: false, max_tokens: false },
})

function agent(id: string): AgentInfo {
  return { id, name: id, cwd: 'C:/work/alpha', status: { type: 'Running' }, cols: 80, rows: 24, epoch: 1, capabilities: caps() }
}

function profile(id: string, displayName: string | null): AgentProfile {
  return {
    id, name: '', display_name: displayName, parent_id: null,
    command: { kind: 'Claude', extra_args: [], output_format: 'Terminal' },
    cwd: 'C:/work/beta', env: [], backend_session_id: null, old_session_ids: [], epoch: 0, auto_restore: false,
    restart_policy: 'Never', restart_count: 0, failed_reason: null, last_failure: null,
    created_at: 0, last_active: 0, last_start_at: null,
  }
}

class NoopResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function emitBand(band: Band | null, state = 'down'): void {
  act(() => {
    client.connectionState = state
    client.connectionBand = band
    for (const cb of [...listeners]) cb(state)
  })
}

function frameSource(maximized: boolean): WindowFrameSource {
  // One object per source — `useSyncExternalStore` needs a stable snapshot.
  const frame = {
    restored: { w: 1200, h: 800 },
    maximized,
    insets: { t: 0, r: 0, b: 0, l: 0 },
    focused: true,
    caption: { buttons: true, leading_inset: 0, snap_overlay: false },
  }
  return { current: () => frame, subscribe: () => () => {}, install: () => () => {} }
}

beforeAll(() => {
  globalThis.ResizeObserver = NoopResizeObserver as unknown as typeof ResizeObserver
  setLanguage('ko')
})

afterAll(() => {
  setLanguage('en')
  delete (globalThis as { ResizeObserver?: unknown }).ResizeObserver
})

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  client.busCommand.mockReset()
  listeners.clear()
  client.connectionState = 'connected'
  client.connectionBand = null
  useAgentStore.setState({ agents: [], agentsLoaded: false, profiles: [], profilesLoaded: false })
  useUsageStore.setState({ vendors: {}, socketEpoch: 0, pending: {} })
})

describe('Korean render shows no English table text', () => {
  it('App (default)', async () => {
    window.location.hash = '#/'
    render(<App />)
    await waitFor(() => expect(document.querySelector('[data-slot-id="s-main"]')).not.toBeNull())
    expectNoEnglish()
  })

  it('ViewLayoutRenderer — an empty slot, a slot waiting for its agent, and the open slot menu with its content flyout', () => {
    render(<ViewLayoutRenderer node={{ type: 'slot', id: 's1', content: { type: 'empty' } }} focusedSlotId={null} />)
    render(<ViewLayoutRenderer node={{ type: 'slot', id: 's2', content: { type: 'agent', agent_id: 'a-1' } }} focusedSlotId={null} />)
    fireEvent.contextMenu(document.querySelector('[data-slot-id="s1"]') as HTMLElement)
    fireEvent.mouseEnter(document.querySelector('[data-slot-menu-container="container:slot.newContent"]') as HTMLElement)
    expect(document.querySelector('[data-slot-menu-flyout="container:slot.newContent"]')).not.toBeNull()
    expectNoEnglish()
  })

  it('ViewLayoutRenderer — a live agent slot, a stopped agent slot, and the agent slot menu', () => {
    useAgentStore.setState({ agents: [agent('a-1')], agentsLoaded: true, profiles: [], profilesLoaded: true })
    render(<ViewLayoutRenderer node={{ type: 'slot', id: 's1', content: { type: 'agent', agent_id: 'a-1' } }} focusedSlotId={null} />)
    render(<ViewLayoutRenderer node={{ type: 'slot', id: 's2', content: { type: 'agent', agent_id: 'a-gone' } }} focusedSlotId={null} />)
    fireEvent.contextMenu(document.querySelector('[data-slot-id="s1"]') as HTMLElement)
    expect(document.querySelector('[role="menu"]')).not.toBeNull()
    expectNoEnglish()
  })

  it('AgentList — rows', () => {
    useAgentStore.setState({
      agents: [agent('a-1')],
      agentsLoaded: true,
      profiles: [profile('p-1', 'alpha'), profile('p-2', null)],
      profilesLoaded: true,
    })
    render(<AgentList />)
    expect(document.querySelector('[data-agent-row="p-1"]')).not.toBeNull()
    expectNoEnglish()
  })

  it.each(['a-1', 'p-1'])('AgentList — the open row menu of %s', id => {
    useAgentStore.setState({ agents: [agent('a-1')], agentsLoaded: true, profiles: [profile('p-1', 'alpha')], profilesLoaded: true })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement)
    expect(document.querySelector(OVERLAY_SELECTOR)).not.toBeNull()
    expectNoEnglish()
  })

  it('AgentList — the empty list', () => {
    useAgentStore.setState({ agents: [], agentsLoaded: true, profiles: [], profilesLoaded: true })
    render(<AgentList />)
    expectNoEnglish()
  })

  it('UsageSlot — the summary and the open popup', () => {
    const now = Math.floor(Date.now() / 1000)
    const snap = (vendor: 'claude' | 'codex', state: UsageLimitSnapshot['state']): UsageLimitSnapshot => ({
      vendor,
      account_key: 'default',
      five_hour: { used_pct: 38, resets_at: now + 7_980, age_secs: 0, expired: false },
      weekly: { used_pct: 59, resets_at: now + 86_400 * 3, age_secs: 2_000, expired: false },
      model_scoped: [],
      plan: null,
      in_flight: false,
      state,
      revision: 1,
    })
    const receivedAt = performance.now()
    useUsageStore.setState({
      vendors: {
        claude: { snapshot: snap('claude', { kind: 'Ready' }), receivedAt, revision: 1 },
        codex: { snapshot: snap('codex', { kind: 'Rejected', retry_in_secs: 720, detail: null }), receivedAt, revision: 1 },
      },
    })
    render(<UsageSlot content={{ type: 'usage', show_claude: true, show_codex: true }} viewId="v1" slotId="s1" />)
    expectNoEnglish()
    fireEvent.click(document.querySelector('[data-usage-summary]') as HTMLElement)
    expect(document.querySelector('[role="dialog"]')).not.toBeNull()
    expectNoEnglish()
  })

  it('ReferenceGraphSlot — the toolbar, nodes with a problem or in an unusable mount, and an open node tooltip', async () => {
    vi.stubGlobal('IntersectionObserver', NoopResizeObserver)
    // React Flow reads the viewport transform through DOMMatrixReadOnly, which jsdom lacks.
    vi.stubGlobal(
      'DOMMatrixReadOnly',
      class {
        m22 = 1
      },
    )
    const reply = sampleReply()
    reply.nodes.push(node('down/x.md', 'Instruction', { mount: 'down', problem: { code: 'library-unavailable', args: { mount: 'down' } } }))
    reply.unavailable = [{ mount: 'down', state: 'missing', why: '' }]
    // More problem lines than the tooltip shows, so it says how many it left out.
    for (let i = 0; i < 10; i++) {
      reply.nodes.push(node(`lib/gone${i}.md`, 'Missing'))
      reply.edges.push({ from: 'lib/p2.preset.yaml', to: `lib/gone${i}.md`, via: 'item', problem: { code: 'not-found', args: {} } })
    }
    client.busCommand.mockImplementation(async (name: string) => (name === 'library.referenceGraph' ? reply : undefined))
    render(<ReferenceGraphSlot slotId="s1" />)
    const nodeEl = (id: string) =>
      [...document.querySelectorAll<HTMLElement>('[data-graph-node]')].find(el => el.dataset.graphNode === id) ?? null
    await waitFor(() => expect(nodeEl('lib/p2.preset.yaml')).not.toBeNull())
    expect(nodeEl('lib/p2.preset.yaml')!.querySelector('[data-problem-badge]')).not.toBeNull()
    expect(nodeEl('down/x.md')!.textContent).toContain(t('referenceGraph.mountMissing'))
    expectNoEnglish()
    fireEvent.mouseEnter(nodeEl('lib/p2.preset.yaml')!.closest('.react-flow__node')!, { clientX: 10, clientY: 10 })
    await waitFor(() => expect(document.querySelector('[role="tooltip"]')).not.toBeNull())
    const tip = document.querySelector('[role="tooltip"]')!
    expect(tip.querySelectorAll('.rg-popup-problem')).toHaveLength(8)
    expect(tip.textContent).toContain(t('referenceGraph.tipMore', { count: '2' }))
    expectNoEnglish()
  })

  // ADR-0462: the tab list with the coming-soon entries and the PC connection tab.
  it('SettingsSlot — the tab list and the PC connection tab', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(document.querySelectorAll('[role="tab"]')).toHaveLength(3)
    expectNoEnglish()
  })

  it.each<[string, Band]>([
    ['not connected', { kind: 'not_connected', refused: false }],
    ['refused', { kind: 'not_connected', refused: true }],
    ['version, can stop', { kind: 'version', can_stop: true }],
    ['version, cannot stop', { kind: 'version', can_stop: false }],
  ])('ConnectionNotice — the %s band', (_name, band) => {
    render(<ConnectionNotice actions />)
    emitBand(band)
    expect(document.querySelector('[role="alert"]')).not.toBeNull()
    expectNoEnglish()
  })

  it.each([true, false])('RestoreModal — durable %s', durable => {
    render(<RestoreModal status={view('awaiting', { durable })} onAnswer={async () => undefined} />)
    expectNoEnglish()
  })

  it.each<[StateFileStatus, boolean]>([
    ['unreadable', false],
    ['newer', false],
    ['corrupt_copied_aside', true],
    ['corrupt_not_copied', true],
    ['ok', false],
  ])('StateFileNotice — %s (saves %s)', (stateFile, saves) => {
    render(<StateFileNotice stateFile={stateFile} saves={saves} />)
    expect(document.querySelector('[role="status"]')).not.toBeNull()
    expectNoEnglish()
  })

  it.each<[string, string, boolean]>([
    ['the main window', 'main', false],
    ['the main window, maximized', 'main', true],
    ['a popout window', 'w-2', false],
  ])('TitleRow — %s', (_name, label, maximized) => {
    render(
      <TitleRow label={label} number={1} frame={frameSource(maximized)}>
        <div />
      </TitleRow>,
    )
    expectNoEnglish()
  })
})
