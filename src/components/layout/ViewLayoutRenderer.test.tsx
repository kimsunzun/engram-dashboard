import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// ── Tauri / transport layer stubs ────────────────────────────────────────────────
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async () => undefined),
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => vi.fn()),
}))

// ── agentClient / clientFactory stub ─────────────────────────────────────────
// TerminalSlot imports agentClient internally, but this test mocks TerminalSlot itself,
// so no real call happens. clientFactory also uses Tauri invoke, so it is stubbed.
// killAgent is stubbed too — the SlotContextMenu 'kill agent' path calls it.
const clientMock = vi.hoisted(() => ({
  spawnAgent: vi.fn(async () => ({ agent: { id: 'spawned-agent-id' }, notices: [] })),
  killAgent: vi.fn(async () => undefined),
  spawnProfile: vi.fn(async () => ({ id: 'spawned-agent-id' })),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    subscribeOutput: vi.fn(async () => ({ unsubscribe: vi.fn() })),
    writeStdin: vi.fn(async () => undefined),
    resizePty: vi.fn(async () => undefined),
    spawnAgent: (...args: unknown[]) => clientMock.spawnAgent(...(args as [])),
    killAgent: (...args: unknown[]) => clientMock.killAgent(...(args as [])),
    // The runtime failure panel's start action (ADR-0475) and its profile re-pull.
    spawnProfile: (...args: unknown[]) => clientMock.spawnProfile(...(args as [])),
    listProfiles: vi.fn(async () => []),
    connectionState: 'down',
    // Connection-state surface — the slot reads it for the absence-veil verdict (notifies once on registration + returns a disposer).
    onConnectionStateChange: (cb: (s: string) => void) => {
      cb('down')
      return () => {}
    },
  },
  getAgentClient: vi.fn(),
}))

// ── agentStore stub — the LayoutLeaf drawn by ViewLayoutRenderer looks up caps via `useAgentStore(s => s.agents)`. ──
// FIX 1 (ADR-0041): the renderer branch depends on the store's AgentInfo presence and caps, so the test must control agents.
// A mutable holder is made with vi.hoisted and fed to the selector (TerminalSlot/RichSlot are stubs so
// their own useAgentStore calls are harmless). Reset in afterEach.
// ADR-0148: the three-way gate (roster not received / profile alive / profile absent) looks at agentsLoaded and profiles together.
const agentStoreState = vi.hoisted(() => ({
  agents: [] as unknown[],
  agentsLoaded: false,
  profiles: [] as unknown[],
  profilesLoaded: false,
}))
vi.mock('../../store/agentStore', () => ({
  useAgentStore: Object.assign(
    (selector: (s: typeof agentStoreState) => unknown) => selector(agentStoreState),
    { getState: () => agentStoreState },
  ),
}))

// ── Native folder picker stub (ADR-0064 · ADR-0492) — slot.createAgentHere / agentlist.createAgent call the shell's
//    os_pick_folder through pickFolder. The return (path/null) is swapped per test. ──
const pickMock = vi.hoisted(() => ({ pickFolder: vi.fn(async (_title: string) => null as string | null) }))
vi.mock('../../api/localOs', () => ({
  pickFolder: (title: string) => pickMock.pickFolder(title),
}))

// ── Three slot stubs — only check mount presence and the props passed, with no real subscription/xterm ─────────────────
// ★Draw every prop passed★: what the parent passes down is this renderer's contract, so if props are not drawn,
//   drift is invisible in the DOM. ★If the epoch is revived here that value becomes a remount trigger itself,
//   and the moment the roster reaps on exit the value drops and the conversation being preserved is erased★ (regression case below).
vi.mock('../slot/TerminalSlot', () => ({
  default: ({ viewId, agentId }: { viewId: string; agentId: string }) => (
    <div data-testid="terminal-slot" data-agent-id={agentId} data-view-id={viewId} />
  ),
}))

vi.mock('../slot/ShellTerminalSlot', () => ({
  default: ({ viewId, terminalId, shell }: { viewId: string; terminalId: string; shell: string }) => (
    <div data-testid="shell-terminal-slot" data-view-id={viewId} data-terminal={terminalId} data-shell={shell} />
  ),
}))

vi.mock('../slot/RichSlot', () => ({
  default: ({ viewId, agentId }: { viewId?: string; agentId: string }) => (
    <div data-testid="rich-slot" data-agent-id={agentId} data-view-id={viewId} />
  ),
}))

vi.mock('../slot/DomSlot', () => ({
  default: ({ viewId, agentId }: { viewId: string; agentId: string }) => (
    <div data-testid="dom-slot" data-agent-id={agentId} data-view-id={viewId} />
  ),
}))

// ── UsageSlot stub — only checks the usage variant mounts and the toggles and slot coordinates passed down (the screen is UsageSlot.test's job) ──
vi.mock('../slot/UsageSlot', () => ({
  default: ({
    content,
    viewId,
    slotId,
  }: {
    content: { show_claude: boolean; show_codex: boolean }
    viewId: string | null
    slotId: string
  }) => (
    <div
      data-testid="usage-slot"
      data-show-claude={String(content.show_claude)}
      data-show-codex={String(content.show_codex)}
      data-view-id={String(viewId)}
      data-slot-id={slotId}
    />
  ),
}))
// ── AgentList stub (ADR-0060/0062) — only checks the agent_list variant mounts (internal wiring is AgentList.test's job) ──
vi.mock('../agent/AgentList', () => ({
  default: () => <div data-testid="agent-list" />,
}))
// ── ReferenceGraphSlot stub — only checks the reference_graph variant mounts (the viewer itself is ReferenceGraphSlot.test's job) ──
vi.mock('../../slots/library/LibrarySlot', () => ({
  default: ({ slotId, number }: { slotId: string; number: number }) => (
    <div data-testid="library-slot" data-slot-id={slotId} data-number={number} />
  ),
}))
vi.mock('../../slots/agent-presets/AgentPresetsSlot', () => ({
  default: ({ slotId, agentId, title }: { slotId: string; agentId: string; title: string }) => (
    <div data-testid="agent-presets-slot" data-slot-id={slotId} data-agent-id={agentId} data-title={title} />
  ),
}))
vi.mock('../../slots/reference-graph/ReferenceGraphSlot', () => ({
  default: () => <div data-testid="reference-graph-slot" />,
}))
// ── SettingsSlot stub — only checks the settings variant mounts with its tab (the slot itself is SettingsSlot.test's job) ──
vi.mock('../../slots/settings/SettingsSlot', () => ({
  default: ({ tab, slotId }: { tab: string; slotId: string }) => (
    <div data-testid="settings-slot" data-tab={tab} data-slot-id={slotId} />
  ),
}))

// ── @xterm stub — TerminalSlot is not actually rendered, but this guards import resolution ────
vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    loadAddon = vi.fn()
    open = vi.fn()
    reset = vi.fn()
    write = vi.fn()
    onData = vi.fn(() => ({ dispose: vi.fn() }))
    dispose = vi.fn()
    cols = 80
    rows = 24
  },
}))
vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    fit = vi.fn()
  },
}))

// ── Subject under test ────────────────────────────────────────────────────────────────
// ADR-0064: the unified menu resolves command references with buildSlotMenu(content.type) → the commands and contributions must be
//   registered in the registry. The manifest is side-effect imported to register the same as boot.
import '../../commands/contributions'
import ViewLayoutRenderer from './ViewLayoutRenderer'
import { setLanguage } from '../../i18n'
// The menu placement anchor gap (ADR-0143 decision 4) belongs to the shared placement rule (`ui/floatingPlacement`) — here the coordinate expectations derive from that constant.
import { ANCHOR_GAP } from '../ui/floatingPlacement'
import type { LayoutNode, SlotContent, SplitDir } from '../../api/layoutTypes'
import type { AgentInfo, Capabilities } from '../../api/types'
import { useTerminalPickerStore } from '../../store/terminalPickerStore'
import { useTerminalStore } from '../../store/terminalStore'
import { useViewStore } from '../../store/viewStore'
import { rectsFor } from './testing/rects'
import { __resetUiMetricsReportForTest } from './uiMetricsReport'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'
import { phoneState } from '../../slots/settings/phoneLink/testing/phoneLinkState'
import { letGoOfHandle, longPress, mainPointer, rightClick } from '../../device/testing/finger'

// When a leaf mounts it sends the area frame metrics once per webview (module state) — cleared every time so test order does not decide whether it was reported.
beforeEach(() => {
  __resetUiMetricsReportForTest()
})

afterEach(() => {
  cleanup()
  useViewStore.setState({ renderModeOverride: {} })
  agentStoreState.agents = []
  agentStoreState.agentsLoaded = false
  agentStoreState.profiles = []
  agentStoreState.profilesLoaded = false
})

// ── Helpers ──────────────────────────────────────────────────────────────────────
function slotNode(id: string, agentId: string | null): LayoutNode {
  return {
    type: 'slot',
    id,
    content: agentId != null ? { type: 'agent', agent_id: agentId } : { type: 'empty' },
  }
}

function splitNode(id: string, a: LayoutNode, b: LayoutNode, ratio = 0.5, dir: SplitDir = 'left_right'): LayoutNode {
  return { type: 'split', id, dir, ratio, a, b }
}

/**
 * Empty-slot placeholder = a `+` icon (ADR-0141 replaced the old `Slot <id8>` / `— empty —` text).
 * Since ADR-0143 it is a pure picture, not a button, so it has no role or accessible name — the svg directly under the area border element is the only surface.
 * ADR-0227: an area is split into a frame (`[data-slot-id]` — position·events) and the border element inside it (`[data-slot-border]` — border·alignment·content).
 *   Looking directly under the frame always gives an empty array so a 「no icon」 assertion would pass vacuously.
 */
function emptyIcons(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>('[data-slot-border] > svg'))
}

/** Area frame (`[data-slot-id]`) — the outer element carrying the rectangle position, click and right-click. */
function frameOf(slotId: string): HTMLElement {
  const el = document.querySelector<HTMLElement>(`[data-slot-id="${slotId}"]`)
  if (el === null) throw new Error(`area frame ${slotId} is missing`)
  return el
}

/** Area border element — must be a direct child of the frame (outside the frame it would not be clipped by the frame's overflow:hidden). */
function borderOf(slotId: string): HTMLElement {
  const el = frameOf(slotId).querySelector<HTMLElement>(':scope > [data-slot-border]')
  if (el === null) throw new Error(`the border element of area ${slotId} is not directly under the frame`)
  return el
}

/**
 * The absence veil the leaf draws itself (`SlotUnavailableVeil`) — looks only directly under the border element. The slot component (a stub here) draws
 * its own veil inside itself, so it is narrowed to direct children to tell them apart.
 */
function leafVeil(slotId: string): HTMLElement | null {
  return borderOf(slotId).querySelector<HTMLElement>(':scope > [data-slot-dead="1"]')
}

/** The four rectangle custom properties carried on the frame (numbers). Throws if missing so an empty value is not read as 0 and matches vacuously. */
function frameRect(slotId: string): { x0: number; y0: number; x1: number; y1: number } {
  const s = frameOf(slotId).style
  const read = (name: string): number => {
    const raw = s.getPropertyValue(name)
    if (raw.trim() === '') throw new Error(`area frame ${slotId} has no ${name}`)
    return Number(raw)
  }
  return { x0: read('--x0'), y0: read('--y0'), x1: read('--x1'), y1: read('--y1') }
}

function contentSlotNode(id: string, content: SlotContent): LayoutNode {
  return { type: 'slot', id, content }
}

/** Draws `node` with the shell's rectangles and `slotId` focused. */
function renderFocused(node: LayoutNode, slotId: string, expanded = false): void {
  const { slotRects, splitRects } = rectsFor(node)
  render(<ViewLayoutRenderer node={node} focusedSlotId={slotId} expanded={expanded} slotRects={slotRects} splitRects={splitRects} />)
}

const ringIn = (slotId: string) => borderOf(slotId).querySelector<HTMLElement>(':scope > [data-slot-focus-ring]')

// Only caps matter so the other fields are minimal. structured=true → RichSlot, false → TerminalSlot branch.
function caps(structured: boolean): Capabilities {
  return {
    input: { raw: true, message: false, attachment: false },
    output: { terminal_bytes: !structured, structured, markdown: false, tool_events: false, usage: false },
    control: { resize: true, interrupt: true, cancel: false, graceful_shutdown: true },
    session: { resume: true, snapshot: false, cwd_env: true },
    model: { select: false, temperature: false, max_tokens: false },
  }
}

/** epoch is not used by this renderer's verdict but AgentInfo requires it, so it is filled (the value has no meaning). */
function agentInfo(id: string, structured: boolean, epoch = 2): AgentInfo {
  return {
    id,
    name: id,
    cwd: '/tmp',
    status: { type: 'Running' },
    cols: 80,
    rows: 24,
    epoch,
    capabilities: caps(structured),
  }
}

/** Seed AgentInfo into the store (FIX 1: a concrete renderer mounts only after caps arrive, so most tests need this). */
function seedAgents(...infos: AgentInfo[]): void {
  agentStoreState.agents = infos
}

// ── Test cases ─────────────────────────────────────────────────────────────

describe('ViewLayoutRenderer — slot branch', () => {
  it('slot with agent_id (non-structured caps) → TerminalSlot mounts and the agentId prop is passed', () => {
    const agentId = 'aaaa-bbbb-cccc-dddd'
    seedAgents(agentInfo(agentId, false))
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    const terminal = screen.getByTestId('terminal-slot')
    expect(terminal).toBeTruthy()
    expect(terminal.getAttribute('data-agent-id')).toBe(agentId)
  })

  it('slot with null agent_id → the `+` icon placeholder shows and there is no TerminalSlot (no old text)', () => {
    render(<ViewLayoutRenderer node={slotNode('s1', null)} focusedSlotId={null} />)
    expect(screen.queryByTestId('terminal-slot')).toBeNull()
    expect(emptyIcons()).toHaveLength(1)
    // Guards against a regression of the old placeholder text (ADR-0141).
    expect(screen.queryByText(/^Slot /)).toBeNull()
    expect(screen.queryByText('— empty —')).toBeNull()
  })

  // ADR-0588
  it('the focused slot of two → the focus ring lies over its content, in the token every theme defines; the other slot has none', () => {
    renderFocused(splitNode('sp', slotNode('s1', null), slotNode('s2', null)), 's1')
    const border = borderOf('s1')
    // ADR-0066 (focus-ring): the ring is drawn as an absolute overlay *above* the content, not as the border (fixes the bug where a child filling 100% of an
    //   overflow:hidden slot covered the inset box-shadow). The anchor is the border element (ADR-0227).
    const ring = ringIn('s1')
    expect(ring).not.toBeNull()
    expect(ring!.parentElement).toBe(border)
    // Its colours and their contrast in each theme: `styles/contrast.test.ts`.
    expect(ring!.style.boxShadow).toBe('var(--slot-focus-ring)')
    expect(ring!.style.pointerEvents).toBe('none')
    expect(ring!.style.position).toBe('absolute')
    expect(ringIn('s2')).toBeNull()
    // The border color does not change with focus — the ring is the overlay's job.
    expect(border.style.borderColor).toBe('var(--border)')
    expect(borderOf('s2').style.borderColor).toBe('var(--border)')
  })

  // ADR-0588 decision 2
  it.each<[string, LayoutNode, boolean, boolean]>([
    ['one agent alone', slotNode('s1', 'a1'), false, false],
    ['an empty slot alone', slotNode('s1', null), false, false],
    ['the agent tree beside one agent', splitNode('sp', contentSlotNode('s2', { type: 'agent_list' }), slotNode('s1', 'a1')), false, false],
    ['settings beside one agent', splitNode('sp', slotNode('s1', 'a1'), contentSlotNode('s2', { type: 'settings', tab: '' })), false, false],
    ['two agents', splitNode('sp', slotNode('s1', 'a1'), slotNode('s2', 'a2')), false, true],
    ['an agent beside an empty slot', splitNode('sp', slotNode('s1', 'a1'), slotNode('s2', null)), false, true],
    [
      'the agent tree beside two agents',
      splitNode('sp', contentSlotNode('s3', { type: 'agent_list' }), splitNode('sp2', slotNode('s1', 'a1'), slotNode('s2', 'a2'))),
      false,
      true,
    ],
    // The shell can hold such a slot as the focused one, though no click makes it so: the slot beside it closed, or its content was changed.
    ...(
      [
        { type: 'agent_list' },
        { type: 'settings', tab: '' },
        { type: 'usage', show_claude: true, show_codex: true },
        { type: 'reference_graph' },
      ] as SlotContent[]
    ).map((content): [string, LayoutNode, boolean, boolean] => [
      `a focused control slot (${content.type}) beside two agents`,
      splitNode('sp', contentSlotNode('s1', content), splitNode('sp2', slotNode('s2', 'a1'), slotNode('s3', 'a2'))),
      false,
      false,
    ]),
    ['one of two agents that fills the tab', splitNode('sp', slotNode('s1', 'a1'), slotNode('s2', 'a2')), true, false],
  ])('%s: the ring shows only on a content slot, and only while two or more are visible', (_what, node, expanded, shown) => {
    renderFocused(node, 's1', expanded)
    expect([...document.querySelectorAll('[data-slot-focus-ring]')]).toEqual(shown ? [ringIn('s1')] : [])
  })

  // ── ADR-0060/0062: agent_list variant → real renderer mounts (hasContent=true) ──
  it('content.type=agent_list slot (Slice C) → AgentList mounts (hasContent=true)', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'agent_list' })} focusedSlotId={null} />)
    expect(screen.getByTestId('agent-list')).toBeTruthy()
    // A real renderer, not the empty placeholder — there must be no centering flex or the list layout breaks.
    //   Alignment is carried by the border element (ADR-0227) — the empty-slot positive pair below guards that the targeting is right.
    expect(emptyIcons()).toHaveLength(0)
    expect(borderOf('s1').style.justifyContent).not.toBe('center')
    expect(borderOf('s1').style.overflow).toBe('hidden')
  })

  it('content.type=reference_graph slot → ReferenceGraphSlot mounts and fills the slot (hasContent=true)', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'reference_graph' })} focusedSlotId={null} />)
    expect(screen.getByTestId('reference-graph-slot')).toBeTruthy()
    expect(emptyIcons()).toHaveLength(0)
    expect(borderOf('s1').style.justifyContent).not.toBe('center')
    expect(borderOf('s1').style.overflow).toBe('hidden')
  })

  // ADR-0462
  it('content.type=settings slot → SettingsSlot mounts with its tab and fills the slot (hasContent=true)', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'settings', tab: 'pc_connection' })} focusedSlotId={null} />)
    expect(screen.getByTestId('settings-slot').getAttribute('data-tab')).toBe('pc_connection')
    expect(emptyIcons()).toHaveLength(0)
    expect(borderOf('s1').style.justifyContent).not.toBe('center')
    expect(borderOf('s1').style.overflow).toBe('hidden')
  })

  // ADR-0428
  it('content.type=library slot → LibrarySlot mounts with its slot and number and fills the slot (no +)', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'library', number: 2 })} focusedSlotId={null} />)
    const slot = screen.getByTestId('library-slot')
    expect(slot.getAttribute('data-slot-id')).toBe('s1')
    expect(slot.getAttribute('data-number')).toBe('2')
    expect(emptyIcons()).toHaveLength(0)
    expect(borderOf('s1').style.justifyContent).not.toBe('center')
    expect(borderOf('s1').style.overflow).toBe('hidden')
  })

  // ADR-0428
  it('content.type=agent_presets slot → AgentPresetsSlot mounts with its slot, its agent and its title and fills the slot (no +)', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'agent_presets', agent_id: 'a-1' })} focusedSlotId={null} />)
    const slot = screen.getByTestId('agent-presets-slot')
    expect(slot.getAttribute('data-slot-id')).toBe('s1')
    expect(slot.getAttribute('data-agent-id')).toBe('a-1')
    expect(slot.getAttribute('data-title')).toBe('Presets - Agent')
    expect(emptyIcons()).toHaveLength(0)
    expect(borderOf('s1').style.justifyContent).not.toBe('center')
    expect(borderOf('s1').style.overflow).toBe('hidden')
  })

  // The slot names the agent as the tree does — the shell's tab name for the slot is the daemon's display name, the same rule (ADR-0101).
  it('content.type=agent_presets slot of an asleep agent with a rename → the slot is named by the rename, not the creation name', () => {
    agentStoreState.profiles = [{ id: 'a-9', name: 'qa-presets', display_name: 'QA shown', cwd: '/tmp/agentcwd', parent_id: null, created_at: 0, epoch: 1 }]
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'agent_presets', agent_id: 'a-9' })} focusedSlotId={null} />)
    expect(screen.getByTestId('agent-presets-slot').getAttribute('data-title')).toBe('Presets - QA shown')
  })

  it('content.type=agent_presets slot of an asleep agent without a rename → the slot is named by its folder', () => {
    agentStoreState.profiles = [{ id: 'a-9', name: 'qa-presets', display_name: null, cwd: 'C:\\data\\agentcwd', parent_id: null, created_at: 0, epoch: 1 }]
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'agent_presets', agent_id: 'a-9' })} focusedSlotId={null} />)
    expect(screen.getByTestId('agent-presets-slot').getAttribute('data-title')).toBe('Presets - agentcwd')
  })

  // The tree names a live agent by its profile's rename, else its session's folder (`mergeTreeNodes` → `treeDisplayName`) — not by
  //   `AgentInfo.name` and not by the profile's own folder, so all three differ here.
  it('content.type=agent_presets slot of a live agent → the slot is named by the folder of its session, as the tree does', () => {
    agentStoreState.agents = [{ id: 'a-9', name: 'roster-name', cwd: '/tmp/agentcwd', status: { type: 'Running' }, capabilities: {} }]
    agentStoreState.profiles = [{ id: 'a-9', name: 'qa-presets', display_name: null, cwd: '.', parent_id: null, created_at: 0, epoch: 1 }]
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'agent_presets', agent_id: 'a-9' })} focusedSlotId={null} />)
    expect(screen.getByTestId('agent-presets-slot').getAttribute('data-title')).toBe('Presets - agentcwd')
  })

  it('content.type=agent_presets slot → the slot names the agent, the agent word when the roster lacks it', () => {
    render(
      <ViewLayoutRenderer node={contentSlotNode('s1', { type: 'agent_presets', agent_id: 'nobody' })} focusedSlotId={null} />,
    )
    expect(screen.getByTestId('agent-presets-slot').getAttribute('data-title')).toBe('Presets - Agent')
    expect(emptyIcons()).toHaveLength(0)
  })

  it('content.type=usage slot → UsageSlot receives the slot content (show_*) and mounts (hasContent=true)', () => {
    render(
      <ViewLayoutRenderer
        node={contentSlotNode('s1', { type: 'usage', show_claude: true, show_codex: false })}
        focusedSlotId={null}
      />,
    )
    const usage = screen.getByTestId('usage-slot')
    expect(usage.getAttribute('data-show-claude')).toBe('true')
    expect(usage.getAttribute('data-show-codex')).toBe('false')
    expect(emptyIcons()).toHaveLength(0)
    expect(borderOf('s1').style.justifyContent).not.toBe('center')
    expect(borderOf('s1').style.overflow).toBe('hidden')
  })

  // ★Positive pair★: the `!== 'center'` assertions above and below pass vacuously if the targeted element is wrong. With the same targeting the empty slot
  //   is also measured to actually show centering.
  it('the border element of an empty slot centers the placeholder (positive pair to confirm the targeting)', () => {
    render(<ViewLayoutRenderer node={slotNode('s1', null)} focusedSlotId={null} />)
    const border = borderOf('s1')
    expect(border.style.display).toBe('flex')
    expect(border.style.justifyContent).toBe('center')
    expect(border.style.alignItems).toBe('center')
    expect(emptyIcons()).toHaveLength(1)
    expect(emptyIcons()[0].parentElement).toBe(border)
  })

  // TRD S21-storage §6-2: an unknown content slot is carried as `empty` but is not empty — draw an icon placeholder instead of `+`
  //   (no text, notice line or veil — user decision 2026-10-06).
  it('a slot in foreignSlots → an 「unknown content」 icon placeholder (no `+`, text or veil), other empty slots stay `+`', () => {
    const node = splitNode('p', slotNode('foreign', null), slotNode('plain', null))
    const { slotRects, splitRects } = rectsFor(node)
    render(
      <ViewLayoutRenderer
        node={node}
        focusedSlotId={null}
        slotRects={slotRects}
        splitRects={splitRects}
        foreignSlots={['foreign']}
      />,
    )
    const foreign = borderOf('foreign')
    const mark = foreign.querySelector<HTMLElement>(':scope > [data-slot-foreign]')
    expect(mark).not.toBeNull()
    expect(mark!.getAttribute('role')).toBe('img')
    expect(mark!.getAttribute('aria-label')).toBe('Unknown content')
    expect(mark!.getAttribute('title')).toBe('Unknown content')
    expect(mark!.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true')
    expect(foreign.textContent).toBe('')
    expect(foreign.querySelector(':scope > svg')).toBeNull()
    expect(foreign.querySelector('[data-slot-dead]')).toBeNull()
    expect(foreign.style.justifyContent).toBe('center')
    expect(borderOf('plain').querySelector(':scope > svg')).not.toBeNull()
    expect(borderOf('plain').querySelector('[data-slot-foreign]')).toBeNull()
    // The icon does not cut pointer-events, so a right-click on it also bubbles to the frame and must open the empty-slot menu.
    fireEvent.contextMenu(mark!)
    expect(screen.getByText('New content')).toBeTruthy()
  })

  it('the data-slot-id attribute is set to node.id (invariant for cdp verification)', () => {
    const id = 'test-slot-uuid'
    render(<ViewLayoutRenderer node={slotNode(id, null)} focusedSlotId={null} />)
    expect(document.querySelector(`[data-slot-id="${id}"]`)).toBeTruthy()
  })

  it('the wrapper of a slot with agent_id (caps arrived) has no centering flex (prevents polluting the terminal layout)', () => {
    seedAgents(agentInfo('some-agent-id', false))
    render(<ViewLayoutRenderer node={slotNode('s1', 'some-agent-id')} focusedSlotId={null} />)
    expect(screen.getByTestId('terminal-slot')).toBeTruthy()
    const border = borderOf('s1')
    expect(border.style.justifyContent).not.toBe('center')
    expect(border.style.alignItems).not.toBe('center')
    expect(border.style.overflow).toBe('hidden')
  })

  // ── FIX 1 (ADR-0041 replay ownership): do not mount a concrete renderer before caps arrive ──────────────
  it('agent assigned but no AgentInfo in the store → "agent connecting…" placeholder (no TerminalSlot/RichSlot)', () => {
    // With the store empty (= caps not arrived), only a neutral placeholder must show to avoid losing replay on a swap.
    render(<ViewLayoutRenderer node={slotNode('s1', 'not-in-store')} focusedSlotId={null} />)
    expect(screen.getByText('Connecting to agent…')).toBeTruthy()
    expect(screen.queryByTestId('terminal-slot')).toBeNull()
    expect(screen.queryByTestId('rich-slot')).toBeNull()
  })

  // ── ADR-0148: split "an agent not in the roster" three ways ────────────────────────────────
  //
  // One state (agent==null) carried three meanings. The real outcome of exit (kill) is that the reaper reaps the session,
  // **removes it from the roster and leaves the profile**, so the old gate drew a dead slot as 「connecting」 and tore
  // the view down — the daemon discards the replay ring with the session, so at that moment the conversation was permanently lost.
  describe('ADR-0148 — three branches of a slot without an agent', () => {
    const GONE = 'gone-agent'

    function profile(id: string, epoch = 3): unknown {
      return { id, name: id, cwd: '/tmp', display_name: null, parent_id: null, created_at: 0, epoch }
    }

    /** Mount once with a live agent to create the "memory". */
    function mountAlive(structured = true, epoch = 3) {
      seedAgents(agentInfo(GONE, structured, epoch))
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = [profile(GONE, epoch)]
      return render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
    }

    // TRD S21-storage §6-8 · user decision 2026-10-06: replaces ADR-0149 (A)'s 「spawn pending is also connecting」 — once the list is
    //   received there is no indefinite 「connecting」, and the same absence veil as a disconnected or dead slot is drawn (no text or button).
    it('profile present + no mount memory → absence veil (no text or button, not 「connecting」)', () => {
      // This is the state right after restore following a tray exit: the profile exists and the daemon did not bring that agent up.
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = [profile(GONE)]
      render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      const veil = leafVeil('s1')
      expect(veil).not.toBeNull()
      expect(veil!.textContent).toBe('')
      expect(screen.queryByRole('button')).toBeNull()
      expect(borderOf('s1').textContent).toBe('')
      expect(screen.queryByText('Connecting to agent…')).toBeNull()
      expect(screen.queryByText('No target')).toBeNull()
      // A slot that has never been up, so no subscription is made with a dead agent.
      expect(screen.queryByTestId('rich-slot')).toBeNull()
      expect(screen.queryByTestId('terminal-slot')).toBeNull()
    })

    // ADR-0475: a launch that failed preparing its runtime says why — with or without a mount memory — and offers the start action instead of the bare veil.
    it('profile present + last failure RuntimeFailed + no mount memory → the failure panel with the reason and a start action', async () => {
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = [
        { ...(profile(GONE) as object), last_failure: 'RuntimeFailed', last_failure_reason: 'adapter download failed: 404' },
      ]
      render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      expect(leafVeil('s1')).toBeNull()
      const panel = borderOf('s1').querySelector<HTMLElement>(':scope > [data-runtime-failed]')
      expect(panel).not.toBeNull()
      expect(panel!.textContent).toContain('adapter download failed: 404')
      expect(panel!.textContent).toContain('Could not prepare the agent runtime')
      expect(screen.queryByTestId('rich-slot')).toBeNull()

      fireEvent.click(panel!.querySelector<HTMLElement>('[data-runtime-start]')!)
      expect(clientMock.spawnProfile).toHaveBeenCalledWith(GONE, false)
      await act(async () => {
        await Promise.resolve()
      })
    })

    it('another last failure kind keeps the bare veil', () => {
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = [{ ...(profile(GONE) as object), last_failure: 'SpawnFailed', last_failure_reason: null }]
      render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      expect(leafVeil('s1')).not.toBeNull()
      expect(document.querySelector('[data-runtime-failed]')).toBeNull()
    })

    // User decision 2026-10-06: the focus-ring color does not vary with slot state — the ring stands above the veil. jsdom does not paint, so only the
    //   inputs of the stacking rule (same z · tree order) are measured. The real color is GUI QA's job.
    it('focused slot without memory: the focus ring stands above the leaf absence veil', () => {
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = [profile(GONE)]
      renderFocused(splitNode('sp', slotNode('s1', GONE), slotNode('s2', null)), 's1')

      const veil = leafVeil('s1')
      const ring = borderOf('s1').querySelector<HTMLElement>(':scope > [data-slot-focus-ring]')
      expect(veil).not.toBeNull()
      expect(ring).not.toBeNull()
      expect(veil!.className.split(' ')).toContain('z-20')
      expect(Number(ring!.style.zIndex)).toBe(20)
      expect(borderOf('s1').lastElementChild).toBe(ring)
      expect(ring!.style.pointerEvents).toBe('none')
    })

    it('even while the roster and profile list themselves are not received it is 「agent connecting…」 (does not leak into 「no target」)', () => {
      // profilesLoaded=false = refreshProfiles not arrived or failed. Leaking into 「no target」 here would
      //   unmount early the view that is preserving the conversation.
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = false
      agentStoreState.profiles = []
      render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      expect(screen.getByText('Connecting to agent…')).toBeTruthy()
      expect(screen.queryByText('No target')).toBeNull()
    })

    it('even if the profile list is received, without the roster it is 「agent connecting…」 (does not leak into the absence veil)', () => {
      // With the roster not received agents=[] so even a running agent looks reserved.
      agentStoreState.agentsLoaded = false
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = [profile(GONE)]
      render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      expect(screen.getByText('Connecting to agent…')).toBeTruthy()
      expect(leafVeil('s1')).toBeNull()
    })

    it('when the list arrives it moves from 「connecting」 to the absence veil', () => {
      agentStoreState.profiles = [profile(GONE)]
      const { rerender } = render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.getByText('Connecting to agent…')).toBeTruthy()
      expect(leafVeil('s1')).toBeNull()

      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.queryByText('Connecting to agent…')).toBeNull()
      expect(leafVeil('s1')).not.toBeNull()
    })

    // Activating in the tree puts it in the roster, and at that moment the slot attaches to the usual screen (the slot does not call activation).
    it('absence veil → when that agent enters the roster, the usual screen (no veil)', () => {
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = [profile(GONE)]
      const { rerender } = render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(leafVeil('s1')).not.toBeNull()

      seedAgents(agentInfo(GONE, false))
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.getByTestId('terminal-slot').getAttribute('data-agent-id')).toBe(GONE)
      expect(leafVeil('s1')).toBeNull()
    })

    // ★F1 regression★: if slot props shake at exit a remount runs and the conversation being preserved is erased on the spot
    //   (the daemon ring also vanishes with the session so even resubscribing cannot revive it). Judged by "is the same DOM node still there" —
    //   looking only at text presence cannot tell a remount from a re-render.
    //   ★The defense is not passing the shaking value at all★ — so the case below guards "what is passed is only viewId and agentId"
    //   rather than "it does not shake whatever is passed" (bottom case).
    it('profile present + memory present → keeps the same node (conversation preserved)', () => {
      const { rerender } = mountAlive(true, 3)
      const before = screen.getByTestId('rich-slot')

      // Exit = disappears from the roster and only the profile remains.
      agentStoreState.agents = []
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      const after = screen.getByTestId('rich-slot')
      expect(Object.is(before, after)).toBe(true) // not remounted = conversation preserved
      expect(screen.queryByText('Connecting to agent…')).toBeNull()
      expect(screen.queryByText('No target')).toBeNull()
      // An absence with memory is not the leaf's absence veil — it is ADR-0149 (B) as is, which keeps the view (the veil is drawn by the slot component).
      expect(leafVeil('s1')).toBeNull()
    })

    it('terminal mode is the same — node kept', () => {
      const { rerender } = mountAlive(false, 5)
      const before = screen.getByTestId('terminal-slot')

      agentStoreState.agents = []
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      const after = screen.getByTestId('terminal-slot')
      expect(Object.is(before, after)).toBe(true)
    })

    // ★Do not put the epoch back into the slot★: that value comes only from the live roster, and exit means disappearing from the roster,
    //   so the moment it is passed down as a prop **exit = prop change = remount = conversation loss**.
    //   Incarnation rotation is judged by the subscription against the authoritative roster and emitted as a clear signal (protocolClient.observeRoster).
    it('what is passed to the slot is only viewId and agentId (the epoch is not passed down)', () => {
      mountAlive(true, 3)
      const slot = screen.getByTestId('rich-slot')
      expect(slot.getAttribute('data-view-id')).toBe('s1')
      expect(slot.getAttribute('data-agent-id')).toBe(GONE)
      expect(slot.getAttribute('data-epoch')).toBeNull()
    })

    // ★F2 regression★: the memory belongs to that agent. Assigning another agent must not skip the caps gate —
    //   if B is in terminal mode but RichSlot appears from A's memory, tag0 bytes are dropped.
    it('assigning another agent to the slot does not use the memory (caps gate kept)', () => {
      const { rerender } = mountAlive(true, 3)
      expect(screen.getByTestId('rich-slot')).toBeTruthy()

      // B assigned — not in the roster yet (caps not arrived).
      const OTHER = 'other-agent'
      agentStoreState.profiles = [profile(GONE), profile(OTHER)]
      rerender(<ViewLayoutRenderer node={slotNode('s1', OTHER)} focusedSlotId={null} />)

      expect(screen.queryByTestId('rich-slot')).toBeNull()
      expect(screen.queryByTestId('terminal-slot')).toBeNull()
      expect(leafVeil('s1')).not.toBeNull()
    })

    // ★G1 regression★: if it exits without having received the profile list (a one-shot pull failed or was delayed) presence is 'unknown'.
    //   Tearing the view down on that permanently loses the conversation being preserved — "no profile" is trusted only after the list is received.
    it('even if it exits without having received the profile list, the view is kept if there is memory', () => {
      // The combination where the roster was received (the agent really came up) and only the profile list was not.
      seedAgents(agentInfo(GONE, true, 4))
      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = false
      agentStoreState.profiles = []
      const { rerender } = render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      const before = screen.getByTestId('rich-slot')

      agentStoreState.agents = []
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      const after = screen.getByTestId('rich-slot')
      expect(Object.is(before, after)).toBe(true)
      expect(screen.queryByText('Connecting to agent…')).toBeNull()
    })

    // ★G2 regression★: if the memory is not erased it revives when the assignment is removed and put back. In between, the view has already unmounted
    //   and there is no conversation, so a revived memory produces "empty screen + dim + subscription with a reaped agent".
    it('moving the assignment to another agent and back does not revive the memory', () => {
      const OTHER = 'other-agent'
      const { rerender } = mountAlive(true, 3)
      expect(screen.getByTestId('rich-slot')).toBeTruthy()

      // Exit → view kept (normal).
      agentStoreState.agents = []
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.getByTestId('rich-slot')).toBeTruthy()

      // Assign B to the same slot → A's view unmounts (the conversation state dies here too) and the memory must also be dropped.
      agentStoreState.profiles = [profile(GONE), profile(OTHER)]
      rerender(<ViewLayoutRenderer node={slotNode('s1', OTHER)} focusedSlotId={null} />)
      expect(screen.queryByTestId('rich-slot')).toBeNull()

      // Assign A again — there is no conversation to revive, so no empty view is brought up.
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.queryByTestId('rich-slot')).toBeNull()
      expect(leafVeil('s1')).not.toBeNull()
    })

    // ★Leaf key = slot id (ADR-0227)★: when a different slot id comes at the same place the leaf is built anew. If the memory passed to s2,
    //   s2 would 「preserve」 a view it never brought up and subscribe with a reaped agent.
    it('when the slot at the same place changes to a different slot id the memory is not carried over (leaf remount)', () => {
      const { rerender } = mountAlive(true, 3)
      expect(screen.getByTestId('rich-slot')).toBeTruthy()

      // Exit — disappears from the roster and the profile stays (reserved). With the same s1 this is the combination that keeps the view.
      agentStoreState.agents = []
      rerender(<ViewLayoutRenderer node={slotNode('s2', GONE)} focusedSlotId={null} />)

      expect(screen.queryByTestId('rich-slot')).toBeNull()
      expect(leafVeil('s2')).not.toBeNull()
    })

    it('no profile → 「no target」 (the view that was being preserved also comes down here — intended)', () => {
      const { rerender } = mountAlive(true, 3)
      expect(screen.getByTestId('rich-slot')).toBeTruthy()

      // After exit, deleting the profile too = the user's explicit cleanup action.
      agentStoreState.agents = []
      agentStoreState.profiles = []
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)

      expect(screen.getByText('No target')).toBeTruthy()
      expect(screen.queryByTestId('rich-slot')).toBeNull()
      expect(leafVeil('s1')).toBeNull()
    })

    // The class sits on the placeholder text itself, not on the border element: the slot menu renders inside the border element
    //   (no portal), so a class there would center the menu items by inheritance.
    it('connecting · no target: the placeholder text carries the shared status-text class, the border element does not', () => {
      agentStoreState.profiles = [profile(GONE)]
      const { rerender } = render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.getByText('Connecting to agent…').classList.contains('engram-status-text')).toBe(true)
      expect(borderOf('s1').classList.contains('engram-status-text')).toBe(false)

      agentStoreState.agentsLoaded = true
      agentStoreState.profilesLoaded = true
      agentStoreState.profiles = []
      rerender(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.getByText('No target').classList.contains('engram-status-text')).toBe(true)
      expect(borderOf('s1').classList.contains('engram-status-text')).toBe(false)
    })

    it('the slot menu opened on a placeholder slot has no status-text ancestor (its items do not inherit centering)', () => {
      agentStoreState.profiles = [profile(GONE)]
      render(<ViewLayoutRenderer node={slotNode('s1', GONE)} focusedSlotId={null} />)
      expect(screen.getByText('Connecting to agent…')).toBeTruthy()
      fireEvent.contextMenu(frameOf('s1'))
      const menu = screen.getByRole('menu')
      expect(borderOf('s1').contains(menu)).toBe(true)
      expect(menu.closest('.engram-status-text')).toBeNull()
    })
  })

  it('agent in the store and structured caps → RichSlot (no TerminalSlot)', () => {
    const agentId = 'struct-agent'
    seedAgents(agentInfo(agentId, true))
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    expect(screen.getByTestId('rich-slot')).toBeTruthy()
    expect(screen.queryByTestId('terminal-slot')).toBeNull()
    expect(screen.queryByText('Connecting to agent…')).toBeNull()
  })

  // ── Default RenderMode derivation (defaultRenderMode): with no override the renderer is decided by caps ──────────
  it('no override + structured=true caps → RichSlot by default derivation (no TerminalSlot)', () => {
    const agentId = 'derive-rich'
    seedAgents(agentInfo(agentId, true))
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    expect(screen.getByTestId('rich-slot')).toBeTruthy()
    expect(screen.queryByTestId('terminal-slot')).toBeNull()
  })

  it('no override + structured=false caps → TerminalSlot by default derivation (no RichSlot)', () => {
    const agentId = 'derive-terminal'
    seedAgents(agentInfo(agentId, false))
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    expect(screen.getByTestId('terminal-slot')).toBeTruthy()
    expect(screen.queryByTestId('rich-slot')).toBeNull()
  })

  // ── An override beats the default (setRenderMode) ────────────────────────────────────────────────
  it('setRenderMode(id,"terminal") overrides the structured default (rich) and mounts TerminalSlot', () => {
    const agentId = 'override-terminal'
    seedAgents(agentInfo(agentId, true))
    useViewStore.getState().setRenderMode('s1', 'terminal')
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    expect(screen.getByTestId('terminal-slot')).toBeTruthy()
    expect(screen.queryByTestId('rich-slot')).toBeNull()
  })

  it('setRenderMode(id,"rich") overrides the non-structured default (terminal) and mounts RichSlot', () => {
    const agentId = 'override-rich'
    seedAgents(agentInfo(agentId, false))
    useViewStore.getState().setRenderMode('s1', 'rich')
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    expect(screen.getByTestId('rich-slot')).toBeTruthy()
    expect(screen.queryByTestId('terminal-slot')).toBeNull()
  })

  // ── DOM override (§5 observation): takes priority over the caps default renderer, caps-ready gating kept ──────────────
  it('slot with renderModeOverride=dom (caps arrived) → DomSlot mounts and Terminal/Rich do not', () => {
    const agentId = 'dom-agent'
    seedAgents(agentInfo(agentId, false)) // even non-structured (terminal default), DOM mode must take priority
    useViewStore.getState().setRenderMode('s1', 'dom')
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    const dom = screen.getByTestId('dom-slot')
    expect(dom).toBeTruthy()
    expect(dom.getAttribute('data-agent-id')).toBe(agentId)
    expect(screen.queryByTestId('terminal-slot')).toBeNull()
    expect(screen.queryByTestId('rich-slot')).toBeNull()
  })

  it('renderModeOverride=dom takes priority over the structured caps default (rich) (DomSlot, not RichSlot)', () => {
    const agentId = 'dom-struct-agent'
    seedAgents(agentInfo(agentId, true))
    useViewStore.getState().setRenderMode('s1', 'dom')
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    expect(screen.getByTestId('dom-slot')).toBeTruthy()
    expect(screen.queryByTestId('rich-slot')).toBeNull()
  })

  it('even with renderModeOverride=dom, if caps have not arrived DomSlot does not show and "agent connecting…" shows (replay gating kept)', () => {
    // If caps have not arrived no concrete renderer is mounted even with an override (prevents losing pre-swap bytes — replay ownership).
    useViewStore.getState().setRenderMode('s1', 'dom')
    render(<ViewLayoutRenderer node={slotNode('s1', 'not-in-store')} focusedSlotId={null} />)
    expect(screen.queryByTestId('dom-slot')).toBeNull()
    expect(screen.getByText('Connecting to agent…')).toBeTruthy()
  })

  it('releasing the override with clearRenderMode(id) returns to the caps-derived default', () => {
    const agentId = 'clear-agent'
    seedAgents(agentInfo(agentId, false)) // default = terminal
    useViewStore.getState().setRenderMode('s1', 'dom')
    useViewStore.getState().clearRenderMode('s1')
    render(<ViewLayoutRenderer node={slotNode('s1', agentId)} focusedSlotId={null} />)
    expect(screen.getByTestId('terminal-slot')).toBeTruthy()
    expect(screen.queryByTestId('dom-slot')).toBeNull()
  })
})

// ── Split tree (ADR-0227 flat renderer) ─────────────────────────────────────────────────────────
// A split tree is not unrolled recursively — the area frames are laid side by side under one root using the shell snapshot's rectangles, with dividers behind them.
//   Rectangles are made by a test-only fixture (`testing/rects.ts`). Here we only see that the renderer carries the rectangles it received as they are,
//   and do not check whether the values equal the shell's (geometry = the Rust `geometry.rs` tests' job). Remount and order are measured by `.flat.test.tsx`.
describe('ViewLayoutRenderer — split branch (shell rectangles)', () => {
  function renderTree(node: LayoutNode) {
    const { slotRects, splitRects } = rectsFor(node)
    return render(
      <ViewLayoutRenderer node={node} focusedSlotId={null} slotRects={slotRects} splitRects={splitRects} />,
    )
  }

  it('left_right split → two area frames are drawn with left/right rectangles (--x*·--y*) and one divider is attached', () => {
    const node = splitNode('sp', slotNode('s1', null), slotNode('s2', null), 0.5, 'left_right')
    renderTree(node)
    expect(frameRect('s1')).toEqual({ x0: 0, y0: 0, x1: 0.5, y1: 1 })
    expect(frameRect('s2')).toEqual({ x0: 0.5, y0: 0, x1: 1, y1: 1 })
    const divider = document.querySelector<HTMLElement>('[data-split-id="sp"][data-dir="left_right"]')
    expect(divider).not.toBeNull()
    // The divider is a direct sibling of the root, not inside an area frame (an overlay that takes no layout space).
    expect(divider!.parentElement).toBe(frameOf('s1').parentElement)
    expect(divider!.getAttribute('aria-orientation')).toBe('vertical')
  })

  // The dir → screen direction mapping (ADR-0140) is resolved by the shell with rectangles — the renderer carries the received y boundaries as they are.
  it('top_bottom split → two area frames are drawn with top/bottom rectangles and the divider data-dir is top_bottom', () => {
    const node = splitNode('sp', slotNode('s1', null), slotNode('s2', null), 0.5, 'top_bottom')
    renderTree(node)
    expect(frameRect('s1')).toEqual({ x0: 0, y0: 0, x1: 1, y1: 0.5 })
    expect(frameRect('s2')).toEqual({ x0: 0, y0: 0.5, x1: 1, y1: 1 })
    const divider = document.querySelector<HTMLElement>('[data-split-id="sp"]')
    expect(divider?.getAttribute('data-dir')).toBe('top_bottom')
    expect(divider?.getAttribute('aria-orientation')).toBe('horizontal')
  })

  it('carries the received rectangle values as they are (ratio 0.2 fixture → first area x1 = 0.2)', () => {
    const node = splitNode('sp', slotNode('s1', null), slotNode('s2', null), 0.2)
    const { slotRects } = rectsFor(node)
    renderTree(node)
    for (const r of slotRects) {
      expect(frameRect(r.slot_id)).toEqual({ x0: r.x0, y0: r.y0, x1: r.x1, y1: r.y1 })
    }
    expect(frameRect('s1').x1).toBe(0.2)
  })

  it('nested split → three areas and two dividers are laid flat under one root', () => {
    const node = splitNode('outer', slotNode('s1', null), splitNode('inner', slotNode('s2', null), slotNode('s3', null), 0.5, 'top_bottom'))
    renderTree(node)
    const root = frameOf('s1').parentElement!
    for (const id of ['s2', 's3']) expect(frameOf(id).parentElement).toBe(root)
    expect(root.querySelectorAll(':scope > [data-split-id]')).toHaveLength(2)
    expect(frameRect('s2')).toEqual({ x0: 0.5, y0: 0, x1: 1, y1: 0.5 })
    expect(frameRect('s3')).toEqual({ x0: 0.5, y0: 0.5, x1: 1, y1: 1 })
  })

  it('a split child with agent_id (caps arrived) mounts TerminalSlot only in that area', () => {
    const agentId = 'zzzz-agent'
    seedAgents(agentInfo(agentId, false))
    renderTree(splitNode('sp', slotNode('s1', agentId), slotNode('s2', null)))
    const terminals = screen.getAllByTestId('terminal-slot')
    expect(terminals).toHaveLength(1)
    expect(terminals[0].getAttribute('data-agent-id')).toBe(agentId)
    expect(terminals[0].getAttribute('data-view-id')).toBe('s1')
    expect(borderOf('s1').contains(terminals[0])).toBe(true)
    expect(emptyIcons()).toHaveLength(1)
    expect(borderOf('s2').contains(emptyIcons()[0])).toBe(true)
  })

  // Not in the production path (the snapshot always carries rectangles) — the screen does not compute tree geometry itself, so it does not draw but reports.
  it('a root that is a split without rectangles leaves an error and draws nothing', () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
    try {
      const { container } = render(
        <ViewLayoutRenderer node={splitNode('sp', slotNode('s1', null), slotNode('s2', null))} focusedSlotId={null} />,
      )
      expect(container.innerHTML).toBe('')
      expect(consoleError).toHaveBeenCalled()
    } finally {
      consoleError.mockRestore()
    }
  })

  it('a root that is a slot without rectangles is drawn as the full box (0,0)-(1,1)', () => {
    render(<ViewLayoutRenderer node={slotNode('s1', null)} focusedSlotId={null} />)
    expect(frameRect('s1')).toEqual({ x0: 0, y0: 0, x1: 1, y1: 1 })
    expect(document.querySelectorAll('[data-split-id]')).toHaveLength(0)
  })
})

// ── ★click-to-focus gate (control-slot focus excluded — ADR-0066 refinement)★ ─────────────────────────────
// ★What this suite blocks★: a click on the pane of the tree (agent_list) or another control slot must not call focusSlot
// (they are not work slots, so not focus targets). That was the root of the pre-existing UX bug where the following right-click "open" took that control slot as target and
// overwrote the tree with an agent terminal. Content slots (empty/agent) call focusSlot as before.
//
// Strategy: inject a focusSlot spy into the real viewStore (human click = LLM = single surface) and fill windows["main"].active so the
//   targetViewId fallback holds (same setup as the context-menu suite).
describe('ViewLayoutRenderer — click-to-focus gate (control-slot focus excluded)', () => {
  const FOCUS_VIEW = 'focus-view-1'
  const focusSlotSpy = vi.fn(async () => undefined)
  const origHash = window.location.hash

  beforeEach(() => {
    focusSlotSpy.mockClear()
    window.location.hash = '#/'
    useViewStore.setState({
      windows: {
        main: { windowId: 'main', number: 1, tabs: [{ id: FOCUS_VIEW, name: 'View', named: true, expanded: false }], active: FOCUS_VIEW, version: 1 },
      },
      focusSlot: focusSlotSpy,
    })
  })
  afterEach(() => {
    window.location.hash = origHash
  })

  function clickSlot(content: SlotContent): void {
    render(<ViewLayoutRenderer node={contentSlotNode('s1', content)} focusedSlotId={null} />)
    fireEvent.click(document.querySelector('[data-slot-id="s1"]') as HTMLElement)
  }

  it('empty slot click → calls focusSlot(viewId, slotId) (content slot = focus target)', () => {
    clickSlot({ type: 'empty' })
    expect(focusSlotSpy).toHaveBeenCalledWith(FOCUS_VIEW, 's1')
  })

  // ADR-0144: a left-click on an empty slot does not open the menu — focus movement is unchanged.
  it('left-click on an empty slot calls only focusSlot and does not open the menu', () => {
    clickSlot({ type: 'empty' })
    expect(focusSlotSpy).toHaveBeenCalledWith(FOCUS_VIEW, 's1')
    expect(screen.queryByText('Split horizontally')).toBeNull()
  })

  // ★The icon does not swallow clicks★: a click on the icon must also reach the container for focusSlot to be called. Without this,
  //   re-attaching interaction to the icon leaves the suite green and click-to-focus quietly dies (with left-click no longer
  //   opening a menu (ADR-0144) the only visible signal is the focus ring, and a slot alone in its tab has none, ADR-0588).
  it('a click on the `+` icon also reaches the container and calls focusSlot', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'empty' })} focusedSlotId={null} />)
    fireEvent.click(emptyIcons()[0], { clientX: 5, clientY: 5 })
    expect(focusSlotSpy).toHaveBeenCalledWith(FOCUS_VIEW, 's1')
  })

  it('agent slot click → calls focusSlot (content slot)', () => {
    seedAgents(agentInfo('a-focus', false)) // caps arrived (harmless — the gate looks only at content.type)
    render(<ViewLayoutRenderer node={contentSlotNode('s1', { type: 'agent', agent_id: 'a-focus' })} focusedSlotId={null} />)
    fireEvent.click(document.querySelector('[data-slot-id="s1"]') as HTMLElement)
    expect(focusSlotSpy).toHaveBeenCalledWith(FOCUS_VIEW, 's1')
  })

  it('agent_list (tree) slot click → focusSlot not called (control slot = focus excluded)', () => {
    clickSlot({ type: 'agent_list' })
    expect(focusSlotSpy).not.toHaveBeenCalled()
  })

  // The focus gate is an allowlist (isContentSlot), so a new variant is excluded without being singled out.
  it('usage slot click → focusSlot not called', () => {
    clickSlot({ type: 'usage', show_claude: true, show_codex: true })
    expect(focusSlotSpy).not.toHaveBeenCalled()
  })

  it('reference_graph slot click → focusSlot not called', () => {
    clickSlot({ type: 'reference_graph' })
    expect(focusSlotSpy).not.toHaveBeenCalled()
  })
})

// ── ★Right-click unified context menu (§5, ADR-0064)★ ─────────────────────────────────────────────────
// ★What this suite actually blocks★: right-clicking a canvas slot mounts the unified SlotContextMenu (the output of buildSlotMenu(content.type))
// and each item click flows (viewId, slotId, agentId) through its command.run(ctx) to viewStore/agentClient.
// Menu items = command id references (ADR-0064) — content-specific (kill agent · open tree · create) +
// common '*' (split horizontal/vertical · detach popup · clear · close) coexist in one menu.
//
// Strategy: spies for split/closeSlot/assignAgent/setSlotContent/moveSlotToWindow are injected into the real viewStore
// (a command calls them via useViewStore.getState().split(...) → physically identical to LLM/__engramCmd).
// 'kill agent' (agent.kill) continues to agentClient.killAgent.
describe('ViewLayoutRenderer — right-click context menu (§5 single control surface)', () => {
  const ACTIVE_VIEW = 'active-view-9'
  const splitSpy = vi.fn(async () => 'new-slot')
  const closeSlotSpy = vi.fn(async () => undefined)
  const assignAgentSpy = vi.fn(async () => undefined)
  const setSlotContentSpy = vi.fn(async () => undefined)
  const moveSlotToWindowSpy = vi.fn(async () => ({
    window: 'slot-popup-1',
    tab: 'v-new',
    window_id: '7d2f0b8e-1c3a-4f5e-9b6d-2a4c6e8f0a1b',
    number: 2,
  }))
  const origHash = window.location.hash

  beforeEach(() => {
    splitSpy.mockClear()
    closeSlotSpy.mockClear()
    assignAgentSpy.mockClear()
    setSlotContentSpy.mockClear()
    moveSlotToWindowSpy.mockClear()
    clientMock.spawnAgent.mockClear()
    clientMock.killAgent.mockClear()
    pickMock.pickFolder.mockClear()
    pickMock.pickFolder.mockResolvedValue(null)
    // ★Tab ownership model (ADR-0057)★: without viewIdOverride, ViewLayoutRenderer falls back to useCurrentViewId() (this webview window's
    //   active tab) to fill ctx.viewId. Set the main window (#/) context and inject windows["main"].active=ACTIVE_VIEW
    //   → the fallback path picks ACTIVE_VIEW. Layout actions are also injected into the store (single surface).
    window.location.hash = '#/'
    useViewStore.setState({
      windows: {
        main: { windowId: 'main', number: 1, tabs: [{ id: ACTIVE_VIEW, name: 'View', named: true, expanded: false }], active: ACTIVE_VIEW, version: 1 },
      },
      split: splitSpy,
      closeSlot: closeSlotSpy,
      assignAgent: assignAgentSpy,
      setSlotContent: setSlotContentSpy,
      moveSlotToWindow: moveSlotToWindowSpy,
    })
  })

  afterEach(() => {
    window.location.hash = origHash
  })

  /** If viewIdOverride is passed, render with that view (Fix 3). */
  function openMenu(
    slotId: string,
    agentId: string | null,
    viewIdOverride?: string | null,
  ): HTMLElement {
    render(
      <ViewLayoutRenderer
        node={slotNode(slotId, agentId)}
        focusedSlotId={null}
        viewIdOverride={viewIdOverride}
      />,
    )
    const wrapper = document.querySelector(`[data-slot-id="${slotId}"]`) as HTMLElement
    fireEvent.contextMenu(wrapper)
    return wrapper
  }

  const POPUP_VIEW = 'popup-view-77'

  /** ADR-0065: empty-slot fill-ops folded into a "new content" container — the flyout must be opened by hover for the children to show. */
  function openNewContentFlyout(): void {
    fireEvent.mouseEnter(screen.getByText('New content'))
  }

  it('right-click on an empty slot → top level = agent monitoring + new content (container) + common slot ops, fills inside the flyout (ADR-0067/0065)', () => {
    openMenu('s1', null)
    expect(screen.getByText('Monitor agent')).toBeTruthy()
    expect(screen.getByText('New content')).toBeTruthy()
    expect(screen.getByText('Split horizontally')).toBeTruthy()
    expect(screen.getByText('Split vertically')).toBeTruthy()
    expect(screen.getByText('Close')).toBeTruthy()
    expect(screen.queryByText('Clear')).toBeNull()
    expect(screen.getByText('Pop out')).toBeTruthy() // ADR-0228
    expect(screen.queryByText('Open agent tree')).toBeNull()
    openNewContentFlyout()
    expect(screen.getByText('Open agent tree')).toBeTruthy()
    expect(screen.getByText('Open usage limits')).toBeTruthy()
    // ADR-0067
    expect(screen.queryByText('Create agent')).toBeNull()
  })

  it('there is no menu before a right-click (state-based mount after preventDefault)', () => {
    render(<ViewLayoutRenderer node={slotNode('s1', null)} focusedSlotId={null} />)
    expect(screen.queryByText('Split horizontally')).toBeNull()
  })

  // ★Leaf key = slot id (ADR-0227)★: the leaf holds the menu state — a different slot id at the same place is a new leaf so the menu does not follow.
  it('when the slot at the same place changes to a different slot id the open menu closes (leaf remount)', () => {
    const { rerender } = render(<ViewLayoutRenderer node={slotNode('s1', null)} focusedSlotId={null} />)
    const before = document.querySelector('[data-slot-id="s1"]') as HTMLElement
    fireEvent.contextMenu(before)
    expect(screen.getByText('Split horizontally')).toBeTruthy()

    rerender(<ViewLayoutRenderer node={slotNode('s2', null)} focusedSlotId={null} />)

    expect(screen.queryByText('Split horizontally')).toBeNull()
    expect(document.querySelector('[data-slot-id="s2"]')).not.toBeNull()
    expect(before.isConnected).toBe(false)
  })

  // ── ★The menu is right-click only (ADR-0144)★ ────────────────────────────────────────────────────────
  // ADR-0141/0143 made a left-click on an empty slot open the menu too, but after reports of "a menu appears on every click"
  // ADR-0144 reverted it — a left-click on an empty slot now only moves focus. The following three cases verify the invariants of the
  // right-click-opened menu (no re-anchoring · outside-click handling · command path).
  /** The menu div (position:fixed container) — for coordinate assertions. */
  function openedMenu(): HTMLElement {
    return screen.getByText('Split horizontally').closest('[style*="position: fixed"]') as HTMLElement
  }

  /** A left-click on blank margin that is not the icon = the slot wrapper is the target (after ADR-0144 it does not open the menu). */
  function leftClickSlot(slotId: string, x: number, y: number): void {
    fireEvent.click(document.querySelector(`[data-slot-id="${slotId}"]`) as HTMLElement, {
      clientX: x,
      clientY: y,
    })
  }

  /** The menu opener is right-click only (ADR-0144) — cases that need coordinates (re-anchor · outside click) use this instead of openMenu(). */
  function rightClickSlot(slotId: string, x: number, y: number): void {
    fireEvent.contextMenu(document.querySelector(`[data-slot-id="${slotId}"]`) as HTMLElement, {
      clientX: x,
      clientY: y,
    })
  }

  // ★Do not re-attach interaction (ADR-0143 §Impact)★: an empty slot must have no role or button, and nothing Tab reaches —
  //   re-attaching would overlap the container handler and open twice, and revive a path to a menu that cannot be left by keyboard.
  //   Its root takes the focus from code only (ADR-0571) and no pointer, so a press falls through to the slot as before.
  //   ★Limit★: React delegates handlers to the root, so whether an onClick was re-attached to the icon cannot be seen in the DOM
  //   (with both using the same coordinates they cannot be told apart by behavior either). That clause is left to review.
  it('an empty slot has no interactive element (no role · Tab stop · button), and its root takes no pointer', () => {
    render(<ViewLayoutRenderer node={slotNode('slot-inert', null)} focusedSlotId={null} />)
    const wrapper = document.querySelector('[data-slot-id="slot-inert"]') as HTMLElement
    expect(wrapper.querySelector('button, [role]')).toBeNull()
    const focusable = [...wrapper.querySelectorAll<HTMLElement>('[tabindex]')]
    expect(focusable.map(el => [el.dataset.slotRoot, el.tabIndex, getComputedStyle(el).pointerEvents])).toEqual([['empty', -1, 'none']])
    const icon = emptyIcons()[0]
    expect(icon.hasAttribute('tabindex')).toBe(false)
    expect(icon.hasAttribute('role')).toBe(false)
    expect(icon.hasAttribute('aria-label')).toBe(false)
    // ADR-0143 decision 2: a pure picture — pointer-events is cut so clicks always reach the container (still valid after ADR-0144).
    expect(getComputedStyle(icon).pointerEvents).toBe('none')
  })

  // The value per theme = `styles/theme.test.ts`.
  it('the `+` icon is as faint as the theme says', () => {
    render(<ViewLayoutRenderer node={slotNode('slot-faint', null)} focusedSlotId={null} />)
    expect(emptyIcons()[0].style.opacity).toBe('var(--empty-slot-icon-opacity)')
  })

  // ★Icon size = over 32px (ADR-0143 decision 3)★: Tailwind `size-N` = N×0.25rem = N×4px (default scale), so
  //   px is recovered from the class. jsdom does not apply Tailwind so it cannot be seen by computed value (measured in the GUI).
  it('the `+` icon is larger than 32px', () => {
    render(<ViewLayoutRenderer node={slotNode('slot-size', null)} focusedSlotId={null} />)
    const sizeClass = [...emptyIcons()[0].classList].map(c => /^size-(\d+)$/.exec(c)).find(m => m != null)
    expect(sizeClass, 'no size-N utility').not.toBeUndefined()
    expect(Number(sizeClass![1]) * 4).toBeGreaterThan(32)
  })

  // ★An open menu is not re-anchored (a click *inside* the menu)★: SlotContextMenu is mounted inside the slot wrapper, not a portal,
  //   so a click on a submenu container row bubbles to the wrapper. Re-anchoring would make the menu jump under the cursor, the anchor would overlap
  //   the menu and the following click would run the item under the cursor. Even after a left-click stopped opening the menu (ADR-0144)
  //   this invariant must still hold for clicks inside a menu opened by right-click.
  it('a click on the "new content" row of an open menu does not re-anchor the menu', () => {
    render(<ViewLayoutRenderer node={slotNode('slot-reanchor', null)} focusedSlotId={null} />)
    rightClickSlot('slot-reanchor', 42, 77)
    fireEvent.click(screen.getByText('New content'), { clientX: 300, clientY: 400 })
    expect(openedMenu().style.left).toBe(`${42 + ANCHOR_GAP}px`)
    expect(openedMenu().style.top).toBe(`${77 + ANCHOR_GAP}px`)
  })

  // ★A left-click *outside* the menu (slot margin) only closes the menu and does not reopen it at new coordinates (ADR-0144)★: SlotContextMenu's
  //   outside-close still runs first on `mousedown` and clears the state (same as in the ADR-0143 days). What changed is what comes
  //   after — a left-click no longer opens the menu (the "menu is right-click only" section above), so after an outside click the menu is not
  //   moved open at new coordinates and stays closed.
  it('a left-click outside the open menu (slot margin) closes the menu and does not reopen it at new coordinates', () => {
    render(<ViewLayoutRenderer node={slotNode('slot-move', null)} focusedSlotId={null} />)
    rightClickSlot('slot-move', 42, 77)
    expect(openedMenu().style.left).toBe(`${42 + ANCHOR_GAP}px`)
    const wrapper = document.querySelector('[data-slot-id="slot-move"]') as HTMLElement
    fireEvent.mouseDown(wrapper, { clientX: 300, clientY: 400 })
    leftClickSlot('slot-move', 300, 400)
    expect(screen.queryByText('Split horizontally')).toBeNull()
  })

  it('"split horizontally" of a menu opened by right-click also calls split(…, "top_bottom") through the same command path', () => {
    render(<ViewLayoutRenderer node={slotNode('slot-lc2', null)} focusedSlotId={null} />)
    rightClickSlot('slot-lc2', 8, 9)
    fireEvent.click(screen.getByText('Split horizontally'))
    expect(splitSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-lc2', 'top_bottom')
  })

  // ★A left-click opens no menu for any slot type (ADR-0144)★: a menu over terminal input or tree node selection
  //   clicks would cover the click meaning those slots have. An empty slot now follows the same rule (that
  //   case is verified with focusSlot by the click-to-focus gate suite above) and the two cases below are the control
  //   slots' share ('split horizontally' is a common item independent of content kind, so it serves as the discriminator of "did a menu appear").
  it('a left-click on an agent (terminal) slot does not open a menu', () => {
    seedAgents(agentInfo('a-lc', false))
    render(<ViewLayoutRenderer node={slotNode('slot-agent-lc', 'a-lc')} focusedSlotId={null} />)
    leftClickSlot('slot-agent-lc', 20, 30)
    expect(screen.queryByText('Split horizontally')).toBeNull()
  })

  it('a left-click on an agent_list (tree) slot does not open a menu', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('slot-tree-lc', { type: 'agent_list' })} focusedSlotId={null} />)
    leftClickSlot('slot-tree-lc', 20, 30)
    expect(screen.queryByText('Split horizontally')).toBeNull()
  })

  // ★Label ↔ direction wiring (ADR-0140 = vim convention)★: a horizontal line appears and splits up/down → top_bottom. If reversed
  //   the convention the user chose breaks (regresses to the tmux axis convention).
  it('"split horizontally" → calls split(viewId, slotId, "top_bottom") (§5 command path)', () => {
    openMenu('slot-A', null)
    fireEvent.click(screen.getByText('Split horizontally'))
    expect(splitSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-A', 'top_bottom')
  })

  it('"split vertically" → calls split(viewId, slotId, "left_right")', () => {
    openMenu('slot-B', null)
    fireEvent.click(screen.getByText('Split vertically'))
    expect(splitSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-B', 'left_right')
  })

  it('"close" → calls closeSlot(viewId, slotId)', async () => {
    openMenu('slot-C', null)
    fireEvent.click(screen.getByText('Close'))
    // ADR-0512: `slot.close` / `slot.empty` / `slot.popout` / `slot.fill.*` go through the leave seam first (async).
    await waitFor(() => expect(closeSlotSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-C'))
  })

  // ── ★empty fill-ops (ADR-0063/0064/0065)★: inside the "new content" flyout → setSlotContent(view, slot, {type}) ──
  it('"open agent tree" (flyout) → setSlotContent(viewId, slotId, {type:agent_list})', async () => {
    openMenu('slot-T', null)
    openNewContentFlyout()
    fireEvent.click(screen.getByText('Open agent tree'))
    await waitFor(() => expect(setSlotContentSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-T', { type: 'agent_list' }))
  })

  it('"open usage limits" (flyout) → setSlotContent(viewId, slotId, {type:usage, both companies on})', async () => {
    openMenu('slot-W', null)
    openNewContentFlyout()
    fireEvent.click(screen.getByText('Open usage limits'))
    await waitFor(() =>
      expect(setSlotContentSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-W', {
        type: 'usage',
        show_claude: true,
        show_codex: true,
      }),
    )
  })

  it('"reference graph" (flyout) → setSlotContent(viewId, slotId, {type:reference_graph})', async () => {
    openMenu('slot-R', null)
    openNewContentFlyout()
    fireEvent.click(screen.getByText('Open reference graph'))
    await waitFor(() => expect(setSlotContentSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-R', { type: 'reference_graph' }))
  })

  // ADR-0603
  describe('New content ▸ Terminal', () => {
    const openTerminal = vi.fn(async () => ({ id: 't-new' }))
    const shownTerminals = vi.fn(async () => ['t-shown'])
    const running = (id: string) => ({ id, shell: 'Cmd', cwd: 'C:/x', cols: 80, rows: 24, opened_at: 0, state: { type: 'Running', epoch: 1 } }) as const
    const onPlatform = (platform: string) => vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform)
    beforeEach(() => {
      openTerminal.mockClear()
      shownTerminals.mockClear()
      useViewStore.setState({ openTerminal, shownTerminals } as never)
      useTerminalStore.setState({ terminals: [], loaded: true })
    })
    afterEach(() => {
      vi.restoreAllMocks()
      useTerminalStore.setState({ terminals: [], loaded: false })
    })
    async function rows(): Promise<(string | null)[]> {
      await act(async () => {})
      openNewContentFlyout()
      const terminal = screen.queryByText('Terminal')
      if (terminal === null) return []
      fireEvent.mouseEnter(terminal)
      return [...document.querySelectorAll('[data-slot-menu-flyout="container:slot.newContent.terminal"] [role="menuitem"]')].map(row => row.textContent)
    }

    it('on Windows the two shells stand there, and a press opens one in this slot', async () => {
      onPlatform('Win32')
      openMenu('slot-P', null)
      expect(await rows()).toEqual(['PowerShell', 'Command Prompt'])
      // No terminal is open, so the shell is not asked which ones are shown.
      expect(shownTerminals).not.toHaveBeenCalled()
      fireEvent.click(screen.getByText('PowerShell'))
      await waitFor(() => expect(openTerminal).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-P', { shell: 'PowerShell' }))
    })

    it('"Open terminals…" comes with a terminal that no slot shows, and stands alone on a system without these shells', async () => {
      onPlatform('Linux x86_64')
      useTerminalStore.setState({ terminals: [running('t-shown')] })
      openMenu('slot-Q', null)
      expect(await rows()).toEqual([])
      act(() => useTerminalStore.setState({ terminals: [running('t-shown'), running('t-alone')] }))
      expect(await rows()).toEqual(['Open terminals…'])
    })
  })

  // ADR-0603
  it('on a phone New content ▸ Terminal… stands there alone with no terminal open, and opens the picker', async () => {
    document.documentElement.dataset.device = 'phone'
    vi.spyOn(navigator, 'platform', 'get').mockReturnValue('Win32')
    const shownTerminals = vi.fn(async () => [])
    useViewStore.setState({ shownTerminals } as never)
    useTerminalStore.setState({ terminals: [{ id: 't', shell: 'Cmd', cwd: 'C:/x', cols: 80, rows: 24, opened_at: 0, state: { type: 'Running', epoch: 1 } }], loaded: true })
    try {
      openMenu('slot-Q', null)
      openNewContentFlyout()
      expect(screen.queryByText('Terminal')).toBeNull()
      fireEvent.click(screen.getByText('Terminal…'))
      await waitFor(() => expect(useTerminalPickerStore.getState().target).toEqual({ viewId: ACTIVE_VIEW, slotId: 'slot-Q' }))
      expect(shownTerminals).not.toHaveBeenCalled()
    } finally {
      delete document.documentElement.dataset.device
      vi.restoreAllMocks()
      useTerminalPickerStore.setState({ target: null })
      useTerminalStore.setState({ terminals: [], loaded: false })
    }
  })

  it('a plain terminal: its slot is a content slot that names it, and its menu has the slot\'s own entries only', () => {
    render(<ViewLayoutRenderer node={contentSlotNode('slot-X', { type: 'terminal', terminal_id: 't1', shell: 'Cmd' })} focusedSlotId={null} />)
    expect({ ...screen.getByTestId('shell-terminal-slot').dataset }).toMatchObject({ viewId: 'slot-X', terminal: 't1', shell: 'Cmd' })
    const frame = document.querySelector<HTMLElement>('[data-slot-id="slot-X"]')!
    expect([frame.dataset.contentSlot, frame.dataset.slotTerminal]).toEqual(['1', 't1'])
    fireEvent.contextMenu(frame)
    expect(screen.getAllByRole('menuitem').map(row => row.textContent)).toEqual(['Split horizontally', 'Split vertically', 'Expand slot', 'Pop out', 'Clear', 'Close'])
  })

  // ── Usage slot — the right-click menu has no usage items (user decision 2026-09-29 — ⟳ is a small indicator, display toggles are in the popup) ──
  it('right-click on a usage slot → only common slot ops without usage items (⟳ · company display) · UsageSlot receives this slot coordinates', () => {
    render(
      <ViewLayoutRenderer
        node={contentSlotNode('slot-U1', { type: 'usage', show_claude: true, show_codex: false })}
        focusedSlotId={null}
      />,
    )
    fireEvent.contextMenu(document.querySelector('[data-slot-id="slot-U1"]') as HTMLElement)
    expect(screen.queryByText('Refresh usage')).toBeNull()
    expect(screen.queryByText('Show Claude')).toBeNull()
    expect(screen.queryByText('Show Codex')).toBeNull()
    expect(document.querySelector('[data-slot-menu-item^="usageSlot."]')).toBeNull()
    expect(document.querySelector('[data-slot-menu-item="slot.close"]')).not.toBeNull()
    const usage = screen.getByTestId('usage-slot')
    expect(usage.getAttribute('data-view-id')).toBe(ACTIVE_VIEW)
    expect(usage.getAttribute('data-slot-id')).toBe('slot-U1')
  })

  it('an empty slot has no "clear" (ADR-0065 hideOn:["empty"] trim — re-clearing an already empty slot is a no-op)', () => {
    openMenu('slot-V', null)
    expect(screen.queryByText('Clear')).toBeNull()
  })

  it('with viewIdOverride, "open agent tree" (flyout) calls setSlotContent with the override view', async () => {
    openMenu('slot-to', null, POPUP_VIEW)
    openNewContentFlyout()
    fireEvent.click(screen.getByText('Open agent tree'))
    await waitFor(() => expect(setSlotContentSpy).toHaveBeenCalledWith(POPUP_VIEW, 'slot-to', { type: 'agent_list' }))
  })

  // ADR-0067: the slot content-fill menu has no spawn path; direct command routing is covered by slotCommands.test.ts.

  // ── ★agent slot: content-specific "kill agent" + common ops coexist (ADR-0064)★ ──────────────────────
  it('right-click on an agent-assigned slot → clicking "kill agent" (content) calls killAgent(that agentId)', () => {
    openMenu('slot-E', 'assigned-agent')
    fireEvent.click(screen.getByText('Stop agent'))
    // ADR-0576: a person's stop — left alone while it works, and then asked about.
    expect(clientMock.killAgent).toHaveBeenCalledWith('assigned-agent', { unlessWorking: true })
  })

  it('an agent slot also shows the common slot ops (close · split · popup) (prevents the common-loss bug)', () => {
    openMenu('slot-E2', 'some-agent')
    expect(screen.getByText('Stop agent')).toBeTruthy()
    expect(screen.getByText('Close')).toBeTruthy()
    expect(screen.getByText('Pop out')).toBeTruthy()
  })

  it('an empty-slot menu has no "kill agent" (agent-only content item)', () => {
    openMenu('slot-empty-x', null)
    expect(screen.queryByText('Stop agent')).toBeNull()
  })

  // ── TRD S21-storage §6-8: 「no target」 · absence-veil slot = assignment kept + the agent slot menu as is (user decision 2026-10-06) ──
  it('right-click on a 「no target」 slot → the agent slot menu as is — "clear" empties that slot', async () => {
    agentStoreState.agentsLoaded = true
    agentStoreState.profilesLoaded = true
    openMenu('slot-NT', 'deleted-agent')
    expect(screen.getByText('No target')).toBeTruthy()
    expect(screen.getByText('Monitor agent')).toBeTruthy()
    expect(screen.getByText('Stop agent')).toBeTruthy()
    expect(screen.queryByText('New content')).toBeNull()
    fireEvent.click(screen.getByText('Clear'))
    await waitFor(() => expect(setSlotContentSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-NT', { type: 'empty' }))
  })

  it('the menu of an absence-veil slot (profile present · not running) is also the agent slot menu as is ("clear" present)', () => {
    agentStoreState.agentsLoaded = true
    agentStoreState.profilesLoaded = true
    agentStoreState.profiles = [{ id: 'stopped-x', name: 'stopped-x', cwd: '/tmp', display_name: null, parent_id: null, created_at: 0, epoch: 1 }]
    openMenu('slot-ST', 'stopped-x')
    expect(leafVeil('slot-ST')).not.toBeNull()
    expect(screen.getByText('Stop agent')).toBeTruthy()
    expect(screen.getByText('Clear')).toBeTruthy()
    expect(screen.queryByText('New content')).toBeNull()
  })

  // TRD S21-storage §6-2: an unknown content slot can also have other content placed **explicitly** via the empty-slot menu (discarding the original is the shell's job).
  it('right-click on an unknown content slot → empty-slot menu → the fill is placed on that slot', async () => {
    render(<ViewLayoutRenderer node={slotNode('slot-F', null)} focusedSlotId={null} foreignSlots={['slot-F']} />)
    fireEvent.contextMenu(frameOf('slot-F'))
    expect(screen.getByText('Monitor agent')).toBeTruthy()
    openNewContentFlyout()
    fireEvent.click(screen.getByText('Open agent tree'))
    await waitFor(() => expect(setSlotContentSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-F', { type: 'agent_list' }))
  })

  // ── ★"detach to popup" = common (ADR-0064)★: shown regardless of content kind including empty (ADR-0228) and moves (viewId, slotId). ──
  it('"detach to popup" (common, non-empty) → calls moveSlotToWindow(viewId, slotId)', async () => {
    openMenu('slot-P', 'agent-p')
    fireEvent.click(screen.getByText('Pop out'))
    await waitFor(() => expect(moveSlotToWindowSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-P'))
  })

  it('"detach to popup" of an empty slot → calls moveSlotToWindow(viewId, slotId) (ADR-0228)', async () => {
    openMenu('slot-PE', null)
    fireEvent.click(screen.getByText('Pop out'))
    await waitFor(() => expect(moveSlotToWindowSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-PE'))
  })

  // ── ★viewIdOverride threading★ — the popup window path acts on the view passed in instead of activeViewId(=main) ──
  // ViewLayoutRenderer assembles ctx.viewId = viewIdOverride ?? currentViewId and passes it to command.run.
  it('with viewIdOverride, "split horizontally" calls split with the override view', () => {
    openMenu('slot-po', null, POPUP_VIEW)
    fireEvent.click(screen.getByText('Split horizontally'))
    expect(splitSpy).toHaveBeenCalledWith(POPUP_VIEW, 'slot-po', 'top_bottom')
    expect(splitSpy).not.toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-po', 'top_bottom')
  })

  it('with viewIdOverride, "close" calls closeSlot with the override view', async () => {
    openMenu('slot-pc', null, POPUP_VIEW)
    fireEvent.click(screen.getByText('Close'))
    await waitFor(() => expect(closeSlotSpy).toHaveBeenCalledWith(POPUP_VIEW, 'slot-pc'))
  })

  it('with viewIdOverride, "detach to popup" moves with the override view through moveSlotToWindow', async () => {
    openMenu('slot-pp', 'po-agent', POPUP_VIEW)
    fireEvent.click(screen.getByText('Pop out'))
    await waitFor(() => expect(moveSlotToWindowSpy).toHaveBeenCalledWith(POPUP_VIEW, 'slot-pp'))
  })

  it('without viewIdOverride (main window path) it falls back to activeViewId as before (backward compatible)', () => {
    openMenu('slot-main', null)
    fireEvent.click(screen.getByText('Split horizontally'))
    expect(splitSpy).toHaveBeenCalledWith(ACTIVE_VIEW, 'slot-main', 'top_bottom')
  })
})

// ── ADR-0373: a language switch re-renders the memo leaves (no remount) ─────────────────────────────
// Nothing above the leaf re-renders here (no App), so only `useLanguage()` in the memo boundaries can bring the new text.
describe('ViewLayoutRenderer — language switch', () => {
  afterEach(() => {
    act(() => {
      setLanguage('en')
    })
  })

  it('a rendered SlotBody shows the new language, on the same node', () => {
    render(<ViewLayoutRenderer node={slotNode('s1', 'not-in-store')} focusedSlotId={null} />)
    const before = screen.getByText('Connecting to agent…')

    act(() => {
      setLanguage('ko')
    })

    expect(screen.getByText('에이전트 연결 중…')).toBeTruthy() // hangul-ok
    expect(screen.queryByText('Connecting to agent…')).toBeNull()
    // Same DOM node, re-rendered — not a remount.
    expect(before.isConnected).toBe(true)
    expect(before.textContent).toBe('에이전트 연결 중…') // hangul-ok
  })

  it('the open slot menu shows translated command and container titles, and an open flyout stays open', () => {
    render(<ViewLayoutRenderer node={slotNode('s1', null)} focusedSlotId={null} />)
    fireEvent.contextMenu(frameOf('s1'))
    fireEvent.mouseEnter(screen.getByText('New content'))
    expect(screen.getByText('Open agent tree')).toBeTruthy()
    const flyout = document.querySelector('[data-slot-menu-flyout="container:slot.newContent"]')
    expect(flyout).not.toBeNull()

    act(() => {
      setLanguage('ko')
    })

    expect(screen.getByText('새 콘텐츠')).toBeTruthy() // hangul-ok
    expect(screen.getByText('가로 분할')).toBeTruthy() // hangul-ok
    expect(screen.getByText('닫기')).toBeTruthy() // hangul-ok
    // The flyout survived the switch (same node, still open) and its children are translated too.
    expect(document.querySelector('[data-slot-menu-flyout="container:slot.newContent"]')).toBe(flyout)
    expect(screen.getByText('에이전트 트리 열기')).toBeTruthy() // hangul-ok
    expect(screen.queryByText('New content')).toBeNull()
  })
})

describe('the slot menu by finger', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })
  const more = () => screen.queryByRole('button', { name: 'More actions' })
  const usage = contentSlotNode('s1', { type: 'usage', show_claude: true, show_codex: true })

  it('a filled slot shows ⋮, which opens the slot menu and closes it again; an empty slot and a mouse have none', () => {
    mainPointer('mouse')
    const { unmount } = render(<ViewLayoutRenderer node={usage} focusedSlotId={null} viewIdOverride="v1" />)
    expect(more()).toBeNull()
    unmount()
    mainPointer('finger')
    render(<ViewLayoutRenderer node={slotNode('s0', null)} focusedSlotId={null} viewIdOverride="v1" />)
    expect(more()).toBeNull()
    cleanup()
    render(<ViewLayoutRenderer node={usage} focusedSlotId={null} viewIdOverride="v1" />)
    const press = () => {
      fireEvent.pointerDown(more()!)
      fireEvent.mouseDown(more()!)
      fireEvent.click(more()!, { detail: 1 })
    }
    press()
    expect(screen.queryByRole('menu')).not.toBeNull()
    press()
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it.each<SlotContent>([
    { type: 'agent', agent_id: 'gone' },
    { type: 'agent_list' },
    { type: 'usage', show_claude: true, show_codex: true },
    { type: 'reference_graph' },
    { type: 'settings', tab: 'pc_connection' },
    { type: 'library', number: 1 },
    { type: 'agent_presets', agent_id: 'gone' },
    { type: 'of a later version' } as unknown as SlotContent,
  ])('⋮ stands above the slot, outside all it draws: $type', content => {
    mainPointer('finger')
    render(<ViewLayoutRenderer node={contentSlotNode('s1', content)} focusedSlotId={null} viewIdOverride="v1" />)
    // Its size is the shared icon button's under a finger (`touch.css`).
    expect(borderOf('s1').style.inset).toBe('48px 0 0')
    expect(more()!.parentElement).toBe(frameOf('s1'))
    cleanup()
    mainPointer('mouse')
    render(<ViewLayoutRenderer node={contentSlotNode('s1', content)} focusedSlotId={null} viewIdOverride="v1" />)
    expect(borderOf('s1').style.inset).toBe('0px')
  })

  it('with no PC added, an agent slot has [Add PC] under its ⋮ and an empty slot has it alone', () => {
    mainPointer('finger')
    usePhoneLinkStore.setState({ link: phoneState({ pc: null }) })
    try {
      render(<ViewLayoutRenderer node={slotNode('s1', 'a1')} focusedSlotId={null} viewIdOverride="v1" />)
      expect(borderOf('s1').contains(screen.getByTestId('no-pc-add'))).toBe(true)
      expect(borderOf('s1').style.inset).toBe('48px 0 0')
      expect(more()).not.toBeNull()
      cleanup()
      render(<ViewLayoutRenderer node={slotNode('s1', null)} focusedSlotId={null} viewIdOverride="v1" />)
      expect(screen.getByTestId('no-pc-add')).toBeTruthy()
      expect(more()).toBeNull()
    } finally {
      cleanup()
      usePhoneLinkStore.setState({ link: null })
    }
  })

  it.each<SlotContent>([{ type: 'library', number: 1 }, { type: 'reference_graph' }, { type: 'agent_presets', agent_id: 'gone' }])(
    'a slot that only reads the PC says so when there is none: $type',
    content => {
      const node = contentSlotNode('s1', content)
      usePhoneLinkStore.setState({ link: phoneState({ pc: null }) })
      try {
        const { rerender } = render(<ViewLayoutRenderer node={node} focusedSlotId={null} viewIdOverride="v1" />)
        expect(borderOf('s1').contains(screen.getByTestId('no-pc-add'))).toBe(true)
        act(() => usePhoneLinkStore.setState({ link: phoneState() }))
        rerender(<ViewLayoutRenderer node={node} focusedSlotId={null} viewIdOverride="v1" />)
        expect(screen.queryByTestId('no-pc-added')).toBeNull()
      } finally {
        cleanup()
        usePhoneLinkStore.setState({ link: null })
      }
    },
  )

  it('a long press on text to read or a field keeps the selection of the system; elsewhere, with a mouse, and by touch beside a mouse, the menu opens', () => {
    mainPointer('finger')
    render(<ViewLayoutRenderer node={usage} focusedSlotId={null} viewIdOverride="v1" />)
    const text = frameOf('s1').appendChild(document.createElement('p'))
    text.setAttribute('data-touch-selects', '')
    expect(longPress(text).defaultPrevented).toBe(false)
    expect(letGoOfHandle(text).defaultPrevented).toBe(false)
    expect(longPress(frameOf('s1').appendChild(document.createElement('textarea'))).defaultPrevented).toBe(false)
    expect(screen.queryByRole('menu')).toBeNull()
    expect(longPress(screen.getByTestId('usage-slot')).defaultPrevented).toBe(true)
    expect(screen.queryByRole('menu')).not.toBeNull()
    cleanup()
    render(<ViewLayoutRenderer node={usage} focusedSlotId={null} viewIdOverride="v1" />)
    const again = frameOf('s1').appendChild(document.createElement('p'))
    again.setAttribute('data-touch-selects', '')
    expect(rightClick(again)).toBe(false)
    expect(screen.queryByRole('menu')).not.toBeNull()
    fireEvent.mouseDown(document.body)
    expect(screen.queryByRole('menu')).toBeNull()
    mainPointer('mouse')
    expect(longPress(again).defaultPrevented).toBe(true)
    expect(screen.queryByRole('menu')).not.toBeNull()
  })
})
