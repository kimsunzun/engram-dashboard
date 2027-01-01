import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// ── react-arborist (react-window) jsdom shim ──────────────────────────────────────
// jsdom has no ResizeObserver — the Tree container measuring hook references it, so a no-op stub.
//   (The callback never runs, but AgentList's dimensions initial value is non-zero so the tree draws rows from the first render.)
globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

// ── clientFactory stub ────────────────────────────────────────────────────────
// ADR-0064: spawn goes through the unified slot menu's agentlist.createAgent command; AgentList does not call registry.run.
const clientMock = vi.hoisted(() => ({
  spawnProfile: vi.fn(async () => ({ agent: { id: 'a' }, notices: [] as unknown[] })),
  killAgent: vi.fn(async (): Promise<unknown> => undefined),
  deleteProfile: vi.fn(async () => undefined),
  renameProfile: vi.fn(async () => undefined),
  reparentProfile: vi.fn(async () => undefined),
  // `agent.rosterSummary` (the marks) and `agent.duplicate` — answered per test; the default summary has no rows.
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({ agents: [] })),
  // The summary's re-fetch causes (`changeTriggers`) — the tests fire them through these.
  listeners: { library: [] as Array<() => void>, agents: [] as Array<() => void>, profiles: [] as Array<() => void> },
}))
vi.mock('../../api/clientFactory', () => {
  const listen = (list: Array<() => void>) => (cb: () => void) => {
    list.push(cb)
    return () => list.splice(list.indexOf(cb), 1)
  }
  return {
    agentClient: {
      spawnProfile: (...args: unknown[]) => clientMock.spawnProfile(...(args as [])),
      killAgent: (...args: unknown[]) => clientMock.killAgent(...(args as [])),
      deleteProfile: (...args: unknown[]) => clientMock.deleteProfile(...(args as [])),
      renameProfile: (...args: unknown[]) => clientMock.renameProfile(...(args as [])),
      reparentProfile: (...args: unknown[]) => clientMock.reparentProfile(...(args as [])),
      busCommand: (name: string, args: unknown) => clientMock.busCommand(name, args),
      connectionState: 'connected',
      onConnectionStateChange: () => () => {},
      onLibraryChanged: listen(clientMock.listeners.library),
      onAgentListUpdated: listen(clientMock.listeners.agents),
      onProfileListUpdated: listen(clientMock.listeners.profiles),
    },
    getAgentClient: vi.fn(),
  }
})
// refreshProfiles is the safety net that re-applies the authoritative list after rename/activate/cancel succeed (against a lost broadcast).
const refreshProfilesMock = vi.hoisted(() => vi.fn(async () => undefined))
vi.mock('../../store/eventBus', () => ({ refreshProfiles: refreshProfilesMock }))
// The shell invokes the row menu and a refused launch reach: `show_agent_presets` and `show_launch_blocked`.
const invokeMock = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => null))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) }))
// CP3 — the graph entry every screen calls; its own steps are measured in referenceGraphCommands.test.ts.
const showInReferenceGraphMock = vi.hoisted(() => vi.fn(async (_target: unknown) => undefined))
vi.mock('../../commands/referenceGraphCommands', async importOriginal => ({
  ...(await importOriginal<typeof import('../../commands/referenceGraphCommands')>()),
  showInReferenceGraph: (target: unknown) => showInReferenceGraphMock(target),
}))
// viewStore only references assignAgent (the open path) — accessed via getState, so the real store is shallowly stubbed.
//   assignAgent is kept in one hoisted place so getState and selectors return the same instance (for call verification).
const assignAgentMock = vi.hoisted(() => vi.fn(async () => undefined))
// selectView returns CachedView({layout, focusedSlotId, foreignSlots}) — openInFocusedSlot picks the target slot with
//   selectOpenTarget(layout, focusedSlotId, foreignSlots). By default the focused slot ('slot-1') is an
//   empty content slot so the default path (assign to the focused slot) holds. The control-slot / no-empty-slot edge cases are verified by the safety-net
//   suite swapping the selectViewMock return (hoisted, so it can change per test).
const selectViewMock = vi.hoisted(() =>
  vi.fn<() => { layout: LayoutNode; focusedSlotId: string | null; foreignSlots: string[] } | null>(() => ({
    layout: { type: 'slot', id: 'slot-1', content: { type: 'empty' } },
    focusedSlotId: 'slot-1',
    foreignSlots: [],
  })),
)
// The actions only a tap uses (`showAgentHere`, whose cases are in its own test).
const tabActions = vi.hoisted(() => ({
  createTab: vi.fn(async (_window: string): Promise<string> => 'new-view'),
  focusSlot: vi.fn(async () => undefined),
  switchTab: vi.fn(async () => undefined),
}))
const currentViewIdMock = vi.hoisted(() => vi.fn(() => 'main-view' as string | null))
vi.mock('../../store/viewStore', () => ({
  useViewStore: Object.assign(
    (sel: (s: unknown) => unknown) => sel({ assignAgent: assignAgentMock }),
    { getState: () => ({ assignAgent: assignAgentMock, layouts: {}, windows: {}, ...tabActions }) },
  ),
  currentViewId: () => currentViewIdMock(),
  readWindowLabelFromHash: () => 'main',
  selectView: () => selectViewMock(),
}))

// Ban = the forbidden marker of the last-failure axis (ADR-0173) — unlike the status axis's 4 shapes (Circle/Square/X) it appears only when `lastFailure`
//   exists. So it is not in the 「nothing outside the 4 shapes comes out」 allowlist below (status axis called alone).
import { Ban, Circle, Loader, Square, X } from 'lucide-react'

import AgentList, { LAUNCH_CUE_DELAY_MS, statusGlyphColor, statusGlyphIcon } from './AgentList'
// The presentation layer is imported directly from statusGlyph, the mapping SSOT — AgentList's re-export is
//   only a path for old importers, so no new axis is added there.
import { rowGlyphColor, rowGlyphIcon, rowPhase } from './statusGlyph'
import { useAgentStore } from '../../store/agentStore'
import { usePeerStore, type ListedPc } from '../../store/peerStore'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'
import { phoneState, thePc } from '../../slots/settings/phoneLink/testing/phoneLinkState'
import type { PeerState } from '../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerAgentsPc } from '../../../crates/engram-dashboard-protocol/bindings/PeerAgentsPc'
import { announceCreate, newCreate, reportRefusedCreate } from '../../lib/launchFeedback'
import { setLanguage, t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { POPUP_SELECTOR } from '../../keymap/areas'
import { MODAL_GUARD_MS } from '../ui/Modal'
// ADR-0505: registers `rename.commit` / `rename.cancel` and their default rows.
import '../../keymap/coreBindings'
import type { KeybindingsClient, KeybindingsSnapshot } from '../../api/keybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
import { register } from '../../commands/registry'
import type { AgentInfo, AgentProfile, Capabilities } from '../../api/types'
import { BusCommandError, CommandDeadlineError, LaunchRefusedError, OutcomeUnknownError } from '../../api/agentClient'
import type { LayoutNode } from '../../api/layoutTypes'
import { blockReasonParts, blockReasonText, blockReasonTooltip, launchNoticeText } from '../../lib/launchText'
import { CommandFailure, run, runAsHuman } from '../../commands/registry'
import { failureLine } from './failureKinds'
import { coarsePointer } from '../../device/pointer'
import { longPress, mainPointer, tap, tapAgain } from '../../device/testing/finger'
import { resetModalCloseForTest } from '../ui/modalStack'
import '../../commands/slotContentCommands' // `agent.kill`
import { fireAndForget } from '../../commands/dispatch'
import { keyFailures } from '../../keymap/keyFailures'
import StopQuestion from './StopQuestion'
import { __resetStopsForTest } from './stopAgent'

const caps = (): Capabilities => ({
  input: { raw: true, message: false, attachment: false },
  output: { terminal_bytes: true, structured: false, markdown: false, tool_events: false, usage: false },
  control: { resize: true, interrupt: true, cancel: false, graceful_shutdown: false },
  session: { resume: true, snapshot: false, cwd_env: true },
  model: { select: false, temperature: false, max_tokens: false },
})

function agent(id: string, cwd: string, status: AgentInfo['status'] = { type: 'Running' }): AgentInfo {
  return { id, name: '', cwd, status, cols: 80, rows: 24, epoch: 1, capabilities: caps() }
}
function profile(
  id: string,
  cwd: string,
  createdAt = 0,
  displayName: string | null = null,
  parentId: string | null = null,
  lastFailure: AgentProfile['last_failure'] = null,
): AgentProfile {
  return {
    id, name: '', display_name: displayName, parent_id: parentId,
    command: { kind: 'Harness', harness: 'claude', mode: 'Terminal', extra_args: [] },
    cwd, env: [], backend_session_id: null, old_session_ids: [], epoch: 0, auto_restore: false,
    restart_policy: 'Never', restart_count: 0, failed_reason: null, last_failure: lastFailure, last_failure_reason: null,
    created_at: createdAt,
    last_active: 0, last_start_at: null,
  }
}

// ── A failed action at its row (ui-rules R50) ─────────────────────────────────────────
const treeRow = (id: string) => document.querySelector(`[data-agent-row="${id}"], [data-remote-agent-row="${id}"]`) as HTMLElement
const failureAt = (id: string) => treeRow(id).querySelector<HTMLElement>('[data-agent-row-error]')
/** The text of the element the row's treeitem names as its description — what a screen reader reads on focus; null = none. */
function failureDescription(id: string): string | null {
  const ref = treeRow(id).closest('[role="treeitem"]')?.getAttribute('aria-describedby') ?? null
  return ref === null ? null : (document.getElementById(ref)?.textContent ?? null)
}
/** The words drawn in a row. */
function drawnWords(id: string): string {
  const copy = treeRow(id).cloneNode(true) as HTMLElement
  for (const el of copy.querySelectorAll('[hidden]')) el.remove()
  return copy.textContent ?? ''
}
/**
 * The row says that an action failed: `line` in full for the keyboard and at the start of the tooltip, `rest` = the tooltip's lines after it,
 * `refusal` = the line of a refused start the keyboard gets too. With a mouse the ⚠ named by the line and no words in the row; with a finger the
 * words (`words`) and no ⚠.
 */
function expectFailure(
  id: string,
  line: string,
  { rest = [], words = line, refusal }: { rest?: string[]; words?: string; refusal?: string } = {},
): void {
  const shown = failureAt(id)
  expect(shown).not.toBeNull()
  expect(shown?.textContent).toBe(coarsePointer() ? words : '')
  expect(shown?.querySelector('svg.lucide-triangle-alert') !== null).toBe(!coarsePointer())
  expect(shown?.getAttribute('role')).toBe(coarsePointer() ? null : 'img')
  expect(shown?.getAttribute('aria-label')).toBe(coarsePointer() ? null : line)
  expect(treeRow(id).getAttribute('title')).toBe([line, ...rest].join('\n'))
  expect(failureDescription(id)).toBe(refusal === undefined ? line : line + t('agentTree.blockReasonSeparator') + refusal)
}
/** A refused start with a mouse: ⊘ alone — no ⚠, no words in the row — and the reason in the tooltip. */
function expectRefusedStart(id: string, tooltip: string, description: string): void {
  expect(treeRow(id).querySelector('[data-agent-glyph]')?.getAttribute('data-agent-glyph-shape')).toBe('blocked')
  expect(failureAt(id)).toBeNull()
  expect(drawnWords(id)).toBe(treeRow(id).querySelector('[data-agent-name]')?.textContent)
  expect(treeRow(id).getAttribute('title')).toBe(tooltip)
  expect(failureDescription(id)).toBe(description)
}
/** What the row writes for its failure where the main pointer is a finger. The mouse is back after it. */
function wordsForFinger(id: string, view: ReturnType<typeof render>): string | undefined {
  mainPointer('finger')
  view.rerender(<AgentList />)
  expect(treeRow(id).querySelector('[data-agent-row-error] svg')).toBeNull()
  const words = failureAt(id)?.textContent
  mainPointer('mouse')
  view.rerender(<AgentList />)
  return words
}
afterEach(() => {
  vi.unstubAllGlobals()
})
/** The row `label` of the open menu; the key beside it is an element of its own. */
const menuRow = (label: string) => within(screen.getByRole('menu')).getByText(label, { selector: '[role="menuitem"]' })
/** A menu row's text without its key. */
const rowLabel = (row: Element) => row.firstChild?.textContent

beforeEach(() => {
  // One test's dialog is not one the next test's follows (ADR-0547).
  resetModalCloseForTest()
  // Nor is a stop one test left without its answer.
  __resetStopsForTest()
  clientMock.spawnProfile.mockClear()
  clientMock.killAgent.mockClear()
  clientMock.deleteProfile.mockClear()
  clientMock.renameProfile.mockClear()
  clientMock.reparentProfile.mockClear()
  clientMock.busCommand.mockReset()
  clientMock.busCommand.mockImplementation(async () => ({ agents: [] }))
  refreshProfilesMock.mockClear()
  invokeMock.mockReset()
  invokeMock.mockImplementation(async (cmd: string) => (cmd === 'show_launch_blocked' ? { shown: 'NotBlocked', reasons: [] } : null))
  showInReferenceGraphMock.mockReset()
  showInReferenceGraphMock.mockImplementation(async () => undefined)
  assignAgentMock.mockClear()
  for (const action of Object.values(tabActions)) action.mockClear()
  // Reset to the default selectView/currentViewId (isolates what the safety-net suite swapped per test).
  selectViewMock.mockReset()
  selectViewMock.mockReturnValue({
    layout: { type: 'slot', id: 'slot-1', content: { type: 'empty' } },
    focusedSlotId: 'slot-1',
    foreignSlots: [],
  })
  currentViewIdMock.mockReset()
  currentViewIdMock.mockReturnValue('main-view')
  // Default is 「roster and profiles both received」 — a test for the not-received span lowers the flag itself.
  useAgentStore.setState({
    agents: [], agentsLoaded: true, profiles: [], profilesLoaded: true, selectedAgentId: null,
  })
})
afterEach(() => {
  cleanup()
  useAgentStore.setState({ agents: [], profiles: [], selectedAgentId: null })
})

// ADR-0505: Enter/Esc in a rename field are keymap rows — the window listener is installed as in the app (no user rows).
// A competing user `global` Esc row (tried before the default `global` row): while its `when` holds it runs instead of `popup.close`
//   there, so it shows which row a key took.
const globalEsc = { live: false, ran: vi.fn() }
register({ id: 'test.globalEsc', title: () => 'global esc', when: () => globalEsc.live, run: globalEsc.ran })
const COMPETING: KeybindingsSnapshot = { rev: 1, file: 'ok', bindings: [{ key: 'escape', area: 'global', command: 'test.globalEsc' }] }
const keymapClient: KeybindingsClient = {
  snapshot: () => COMPETING,
  subscribe: () => () => {},
  write: () => Promise.reject(new Error('not in this test')),
  pull: () => Promise.reject(new Error('not in this test')),
  install: () => () => {},
}
let disposeKeymap: (() => void) | null = null
beforeEach(() => {
  disposeKeymap = installKeybindings(keymapClient)
})
afterEach(() => {
  disposeKeymap?.()
  disposeKeymap = null
  globalEsc.live = false
  globalEsc.ran.mockClear()
})

// ── statusGlyphIcon: every branch (pure, ADR-0062) ─────────────────────────────────
// Icon identity is measured by **component reference** — so the mapping test holds even if lucide's class-name convention changes.
//   Class names are seen only in the render suite below (did a real svg appear).
describe('statusGlyphIcon (pure, all branches)', () => {
  it('Running → filled circle (working)', () => {
    const g = statusGlyphIcon('Running')
    expect(g.Icon).toBe(Circle)
    expect(g.fill).toBe('currentColor')
    expect(g.shape).toBe('filled-circle')
  })
  it('Exiting → square (transition to stopped)', () => expect(statusGlyphIcon('Exiting').Icon).toBe(Square))
  it('Exited → square (stopped)', () => expect(statusGlyphIcon('Exited').Icon).toBe(Square))
  it('Killed → square (stopped)', () => expect(statusGlyphIcon('Killed').Icon).toBe(Square))
  it('Failed → ✗ shape (error)', () => expect(statusGlyphIcon('Failed').Icon).toBe(X))
  it('Reserved → empty circle (idle/not spawned)', () => {
    const g = statusGlyphIcon('Reserved')
    expect(g.Icon).toBe(Circle)
    expect(g.fill).toBe('none')
    expect(g.shape).toBe('circle')
  })
  it('unknown status → empty circle (degrade, avoids an empty cell)', () => {
    const g = statusGlyphIcon('???')
    expect(g.Icon).toBe(Circle)
    expect(g.shape).toBe('circle')
  })

  // ★Successor of the old "does not return ◐" test★ (ADR-0062 — awaiting input is vocabulary only, never lit): since character comparison
  //   is gone, it is measured by a **range allowlist**. If a new branch returns anything outside the 4 shapes below — a half-filled shape (CircleDashed, PieChart…) or whatever —
  //   this breaks here. InputWaiting/Idle/Waiting are mixed into the input list because
  //   if such a branch were really attached it would be attached under these names (if not attached they fall to default and pass).
  it('nothing outside the 4 shapes (including half-filled shapes like ◐) comes out for any input', () => {
    const inputs = [
      'Running', 'Exiting', 'Exited', 'Failed', 'Killed', 'Reserved', 'unknown', '',
      'InputWaiting', 'Idle', 'Waiting',
    ]
    const allowedIcons = [Circle, Square, X]
    const allowedShapes = ['filled-circle', 'square', 'x', 'circle']
    for (const s of inputs) {
      const g = statusGlyphIcon(s)
      expect(allowedIcons).toContain(g.Icon)
      expect(allowedShapes).toContain(g.shape)
      expect(['currentColor', 'none']).toContain(g.fill)
    }
  })
})

// ── statusGlyphColor: color supplement (pure, ADR-0062 color revision) ─────────────────────────
// Color is variables only (no literals) — e-ink neutralizes --status-running to var(--text-muted) in theme.css,
// so the logic here is single regardless of theme.
describe('statusGlyphColor (pure)', () => {
  it('Running → var(--status-running) (active green)', () =>
    expect(statusGlyphColor('Running')).toBe('var(--status-running)'))
  it('Exited → var(--text-muted)', () => expect(statusGlyphColor('Exited')).toBe('var(--text-muted)'))
  it('Killed → var(--text-muted)', () => expect(statusGlyphColor('Killed')).toBe('var(--text-muted)'))
  it('Failed → var(--text-muted)', () => expect(statusGlyphColor('Failed')).toBe('var(--text-muted)'))
  it('Exiting → var(--text-muted)', () => expect(statusGlyphColor('Exiting')).toBe('var(--text-muted)'))
  it('Reserved → var(--text-muted)', () => expect(statusGlyphColor('Reserved')).toBe('var(--text-muted)'))
  it('unknown status → var(--text-muted) (default)', () =>
    expect(statusGlyphColor('???')).toBe('var(--text-muted)'))
})

// ── The last failure swaps the glyph (ADR-0173) ────────────────────────────────
// No extra glyph is added — the forbidden marker **replaces** the status glyph's place and the color changes with it.
//
// ★Assert the `shape` token★ (stable, also goes out to the DOM), not the icon component — even if lucide swaps the component,
//   the token still carries what the glyph reads as.
describe('statusGlyphIcon/Color — last-failure axis', () => {
  const reserved = 'Reserved'
  it('an item at rest is swapped to the forbidden marker regardless of status', () => {
    for (const s of [reserved, 'Exited', 'Killed', 'Failed', '???']) {
      const g = statusGlyphIcon(s, 'NoConversationToResume')
      expect(g.shape).toBe('blocked')
      expect(g.Icon).toBe(Ban)
      // If filled, its silhouette overlaps Running (filled circle) and the distinction vanishes on e-ink.
      expect(g.fill).toBe('none')
      expect(statusGlyphColor(s, 'NoConversationToResume')).toBe('var(--status-blocked)')
    }
  })
  it('★running wins★ — even holding a last failure, Running keeps the original glyph and color', () => {
    expect(statusGlyphIcon('Running', 'NoConversationToResume').shape).toBe('filled-circle')
    expect(statusGlyphColor('Running', 'NoConversationToResume')).toBe('var(--status-running)')
  })
  it('Exiting is transitional so it counts on the running side (it must not flicker for the few seconds of a normal exit)', () => {
    expect(statusGlyphIcon('Exiting', 'NoConversationToResume')).toEqual(statusGlyphIcon('Exiting'))
    expect(statusGlyphColor('Exiting', 'NoConversationToResume')).toBe(statusGlyphColor('Exiting'))
  })
  it('with no last failure the existing mapping does not change a bit', () => {
    for (const s of ['Running', 'Exiting', 'Exited', 'Killed', 'Failed', 'Reserved', '???']) {
      expect(statusGlyphIcon(s, null)).toEqual(statusGlyphIcon(s))
      expect(statusGlyphColor(s, null)).toBe(statusGlyphColor(s))
    }
  })
  it('even with different kinds the glyph is one (no per-kind glyphs are added)', () => {
    const kinds = ['NoConversationToResume', 'SpawnFailed', 'EarlyExitAfterResume', 'Other'] as const
    const shapes = new Set(kinds.map(k => statusGlyphIcon(reserved, k).shape))
    expect(shapes.size).toBe(1)
  })
})

// ── Presentation layer: 「waiting for an answer」 · 「pure」 ────────────────────────
// The backend status becomes Running optimistically the moment a session exists, so it does not mean "connected". So
//   the span before an answer arrives and the span right after a refusal are laid **on top of** the status axis — the meaning of `isFailureBlocked` is unchanged.
describe('rowPhase / rowGlyphIcon / rowGlyphColor (presentation layer, pure)', () => {
  it('priority = pending > rejected > settled (a retry beats a past refusal)', () => {
    expect(rowPhase(true, false)).toBe('pending')
    expect(rowPhase(true, true)).toBe('pending')
    expect(rowPhase(false, true)).toBe('rejected')
    expect(rowPhase(false, false)).toBe('settled')
  })

  it('pending = spoke shape + a new token (the existing five are neither reused nor renamed)', () => {
    const g = rowGlyphIcon('pending', 'Running', null)
    expect(g.Icon).toBe(Loader)
    expect(g.shape).toBe('pending')
    // Spokes are lines with no area to fill — filling would let lucide smear the strokes.
    expect(g.fill).toBe('none')
  })

  it('★no green while waiting★ — even with an optimistic Running the color is pressed down to muted', () => {
    // The core of this defect was that green: claiming "running" in the span where the answer is unknown.
    for (const s of ['Running', 'Exiting', 'Exited', 'Failed', 'Killed', 'Reserved', '???']) {
      expect(rowGlyphColor('pending', s, null)).toBe('var(--text-muted)')
      expect(rowGlyphColor('pending', s, null)).not.toBe('var(--status-running)')
      expect(rowGlyphIcon('pending', s, null).shape).toBe('pending')
    }
  })

  it('★a refusal waits for neither the record nor the observed death★ — forbidden marker even with lastFailure=null and status=Running', () => {
    // The exact span of the measured lie: the RPC already refused but the process is still alive so status is Running.
    const g = rowGlyphIcon('rejected', 'Running', null)
    expect(g.shape).toBe('blocked')
    expect(g.Icon).toBe(Ban)
    expect(rowGlyphColor('rejected', 'Running', null)).toBe('var(--status-blocked)')
    // 「ADR-0173」 is a rule about the record of a *past* attempt so it does not apply here —
    //   the refusal is the answer this screen just received directly.
    expect(rowGlyphIcon('rejected', 'Running', null)).not.toEqual(statusGlyphIcon('Running', null))
  })

  it('settled does not change the status axis a bit (delegation — no copy is made)', () => {
    for (const s of ['Running', 'Exiting', 'Exited', 'Killed', 'Failed', 'Reserved', '???']) {
      for (const f of [null, 'NoConversationToResume'] as const) {
        expect(rowGlyphIcon('settled', s, f)).toEqual(statusGlyphIcon(s, f))
        expect(rowGlyphColor('settled', s, f)).toBe(statusGlyphColor(s, f))
      }
    }
  })

  it('the status axis alone (statusGlyphIcon) never yields pending (the layers do not mix)', () => {
    for (const s of ['Running', 'Exiting', 'Exited', 'Killed', 'Failed', 'Reserved', '???', '']) {
      expect(statusGlyphIcon(s).shape).not.toBe('pending')
      expect(statusGlyphIcon(s, 'SpawnFailed').shape).not.toBe('pending')
    }
  })
})

// ── Before the first list is received (new window) — no intermediate screen is drawn ──────────────────────────
describe('AgentList before the first list is received', () => {
  beforeEach(() => {
    useAgentStore.setState({ agentsLoaded: false, profilesLoaded: false })
  })

  it('neither received → neither the empty-list notice nor the tree (label only)', () => {
    render(<AgentList />)
    expect(screen.queryByText(/No agents/)).toBeNull()
    expect(document.querySelector('[data-testid="agent-tree"]')).toBeNull()
    expect(document.querySelector('[data-slot-label="agent-list"]')).toBeTruthy()
  })

  it('only the roster received, empty (profile pending) → the empty-list notice is not drawn yet', () => {
    render(<AgentList />)
    act(() => useAgentStore.getState().setAgents([]))
    expect(screen.queryByText(/No agents/)).toBeNull()
  })

  it('only profiles received (roster pending) → reserved rows are not drawn first', () => {
    render(<AgentList />)
    act(() => useAgentStore.getState().setProfiles([profile('p1', 'C:/r')]))
    expect(document.querySelector('[data-agent-row="p1"]')).toBeNull()
  })

  it('both received empty → then the empty-list notice', () => {
    render(<AgentList />)
    act(() => {
      useAgentStore.getState().setAgents([])
      useAgentStore.getState().setProfiles([])
    })
    expect(screen.getByText(/No agents/)).toBeTruthy()
  })

  it('both received + non-empty → tree rows, and the empty-list notice never appears', () => {
    render(<AgentList />)
    act(() => {
      useAgentStore.getState().setAgents([agent('a1', 'C:/w')])
      useAgentStore.getState().setProfiles([profile('p1', 'C:/r')])
    })
    const tree = document.querySelector('[data-testid="agent-tree"]')
    expect(tree?.querySelector('[data-agent-row="a1"]')).toBeTruthy()
    expect(tree?.querySelector('[data-agent-row="p1"]')).toBeTruthy()
    expect(screen.queryByText(/No agents/)).toBeNull()
  })
})

// ── Tree render (react-arborist, ADR-0072) ────────────────────────────────────────
describe('AgentList tree render', () => {
  it('empty list → notice text', () => {
    render(<AgentList />)
    expect(screen.getByText(/No agents/)).toBeTruthy()
  })

  // ★The empty-state notice is a flex-1 centering div outside the tree (react-arborist)★ — with no nodes to draw the tree (virtualized scroll) is not
  //   mounted and only the notice text is vertically centered (keeps the old FIX-A intent — an empty state has no scroll surface).
  it('empty list → the notice text is outside the tree container and the tree is not mounted', () => {
    render(<AgentList />)
    const tree = document.querySelector('[data-testid="agent-tree"]')
    expect(tree).toBeNull()
    const empty = screen.getByText(/No agents/)
    expect(empty.closest('[data-testid="agent-tree"]')).toBeNull()
    expect(empty.closest('[data-agent-list]')).toBeTruthy()
  })

  it('empty list → the notice carries the shared status-text class (side padding · centered wrapping)', () => {
    render(<AgentList />)
    expect(screen.getByText(/No agents/).classList.contains('engram-status-text')).toBe(true)
  })

  it('non-empty list → the tree container mounts + rows are inside it', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    const tree = document.querySelector('[data-testid="agent-tree"]')
    expect(tree).toBeTruthy()
    expect(tree?.querySelector('[data-agent-row="a1"]')).toBeTruthy()
  })

  it('running ∪ reserved rows render + display name = cwd basename (name not stored)', () => {
    useAgentStore.setState({
      agents: [agent('a1', 'C:/work/engram')],
      profiles: [profile('p1', '/home/me/reserved-proj')],
    })
    render(<AgentList />)
    expect(document.querySelector('[data-agent-row="a1"]')).toBeTruthy()
    expect(document.querySelector('[data-agent-row="p1"]')).toBeTruthy()
    expect(screen.getByText('engram')).toBeTruthy()
    expect(screen.getByText('reserved-proj')).toBeTruthy()
  })

  // Measure both observation surfaces together: data-agent-glyph-shape (stable token) and the real lucide svg (class + fill).
  //   A regression where only the attribute is right but the icon is not drawn cannot be caught by the token alone.
  it('status shows as an icon shape (Failed=✗ / reserved=empty circle)', () => {
    useAgentStore.setState({
      agents: [agent('a1', 'C:/w', { type: 'Failed', message: 'x' })],
      profiles: [profile('p1', 'C:/r')],
    })
    render(<AgentList />)
    const failGlyph = document.querySelector('[data-agent-row="a1"] [data-agent-glyph]') as HTMLElement
    const resGlyph = document.querySelector('[data-agent-row="p1"] [data-agent-glyph]') as HTMLElement
    expect(failGlyph.dataset.agentGlyphShape).toBe('x')
    expect(resGlyph.dataset.agentGlyphShape).toBe('circle')
    expect(failGlyph.querySelector('svg.lucide-x')).toBeTruthy()
    expect(resGlyph.querySelector('svg.lucide-circle')).toBeTruthy()
  })

  // Running and Reserved are the same circle so **fill is the only shape difference** (on e-ink color is neutralized and only this
  //   remains — ADR-0062). So fill is pinned directly in the DOM.
  it('Running=filled circle / Reserved=empty circle — fill tells the two states apart', () => {
    useAgentStore.setState({
      agents: [agent('a1', 'C:/w')],
      profiles: [profile('p1', 'C:/r')],
    })
    render(<AgentList />)
    const runSvg = document.querySelector('[data-agent-row="a1"] [data-agent-glyph] svg') as SVGElement
    const resSvg = document.querySelector('[data-agent-row="p1"] [data-agent-glyph] svg') as SVGElement
    expect(runSvg.classList.contains('lucide-circle')).toBe(true)
    expect(resSvg.classList.contains('lucide-circle')).toBe(true)
    expect(runSvg.getAttribute('fill')).toBe('currentColor')
    expect(resSvg.getAttribute('fill')).toBe('none')
  })

  // Hanging the selection mark on background color alone silently vanishes per theme — the trigger was a real incident (2026-08-23) where `--surface-elevated` was used and
  //   in light · e-ink became the same color as the panel background so the selection was invisible. jsdom does not resolve CSS variables so it cannot measure the *color itself*,
  //   so the machine-readable channel (`data-selected`) carries the regression net instead.
  it('the selected row is identified not by color but also by data-selected (theme-independent channel)', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w'), agent('a2', 'C:/x')] })
    render(<AgentList />)
    fireEvent.click(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(document.querySelector('[data-agent-row="a1"]')?.getAttribute('data-selected')).toBe('true')
    expect(document.querySelector('[data-agent-row="a2"]')?.getAttribute('data-selected')).toBe('false')
  })

  // An inline background or colour would beat the look's stylesheet rule. That the fill differs from the panel in every theme is measured by `styles/contrast.test.ts`.
  it('the selected row, and only it, takes the shared selected look, with no inline background over it', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w'), agent('a2', 'C:/x')] })
    render(<AgentList />)
    fireEvent.click(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    const looks = (id: string) => {
      const row = document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
      expect(row.style.background).toBe('')
      return [...row.classList].filter(name => name.startsWith('row-selected'))
    }
    // R10: the selection stays when the focus leaves the tree, drawn with the unfocused look.
    act(() => (document.querySelector('[role="tree"]') as HTMLElement).focus())
    expect(looks('a1')).toEqual(['row-selected'])
    expect(looks('a2')).toEqual([])
    act(() => (document.activeElement as HTMLElement).blur())
    expect(looks('a1')).toEqual(['row-selected-inactive'])
    expect(looks('a2')).toEqual([])
  })

  it("while a row's menu is open the focus is in the menu, so the row has the unfocused look; Esc gives the tree the focus and the look back", async () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    usePeerStore.setState({
      listedPcs: [{ id: 'p1', name: 'office', online: 'online' }],
      agentsByPc: new Map([['p1', { id: 'p1', agents: [{ id: 'r1', name: 'builder', state: 'live' }], omitted: 0 }]]),
    })
    render(<AgentList />)
    // This PC's agent and another PC's.
    for (const selector of ['[data-agent-row="a1"]', '[data-remote-agent-row]']) {
      const row = () => document.querySelector(selector) as HTMLElement
      const look = () => [...row().classList].filter(name => name.startsWith('row-selected'))
      const item = row().closest<HTMLElement>('[role="treeitem"]')!
      fireEvent.click(row())
      act(() => item.focus())
      expect(look()).toEqual(['row-selected'])
      fireEvent.contextMenu(row())
      await waitFor(() => expect(document.activeElement?.getAttribute('role')).toBe('menu'))
      expect(look()).toEqual(['row-selected-inactive'])
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      expect(document.activeElement).toBe(item)
      expect(look()).toEqual(['row-selected'])
    }
    usePeerStore.setState({ listedPcs: [], agentsByPc: new Map() })
  })

  describe('a tap on a reserved row', () => {
    afterEach(() => {
      vi.unstubAllGlobals()
    })
    const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
    const setup = (pointer: 'finger' | 'mouse') => {
      mainPointer(pointer)
      useAgentStore.setState({ profiles: [profile('p1', 'C:/a'), { ...profile('p2', 'C:/b'), parent_id: 'p1' }, profile('p3', 'C:/c')] })
      render(<AgentList />)
    }

    it('selects and starts it; on its arrow, tapped once or twice, it does neither', () => {
      setup('finger')
      const arrow = () => rowOf('p1').querySelector('[data-agent-toggle]')!
      tap(arrow(), 1000)
      expect(rowOf('p2')).toBeNull()
      tapAgain(arrow(), 1000)
      expect(clientMock.spawnProfile).not.toHaveBeenCalled()
      expect(useAgentStore.getState().selectedAgentId).toBeNull()
      tap(rowOf('p1'), 2000)
      expect(useAgentStore.getState().selectedAgentId).toBe('p1')
      expect(clientMock.spawnProfile).toHaveBeenCalledWith('p1', false)
    })

    const answered = () => act(async () => {})
    it('opens it once it runs, as "Open" of the menu does', async () => {
      setup('finger')
      let started!: () => void
      clientMock.spawnProfile.mockImplementationOnce(() => new Promise(resolve => (started = () => resolve({ agent: { id: 'p3' }, notices: [] }))))
      tap(rowOf('p3'), 1000)
      await answered()
      expect(assignAgentMock).not.toHaveBeenCalled()
      started()
      await answered()
      expect(assignAgentMock.mock.calls).toEqual([['main-view', 'slot-1', 'p3']])
    })

    it.each<[string, () => void]>([
      ['another row', () => useAgentStore.getState().setSelectedAgent('p1')],
      ['another tab', () => currentViewIdMock.mockReturnValue('other-view')],
      ['another slot', () => selectViewMock.mockReturnValue({ layout: { type: 'slot', id: 'slot-2', content: { type: 'empty' } }, focusedSlotId: 'slot-2', foreignSlots: [] })],
    ])('opens nothing when the person went to %s while it started', async (_where, go) => {
      setup('finger')
      tap(rowOf('p3'), 1000)
      act(go)
      await answered()
      expect(clientMock.spawnProfile).toHaveBeenCalledTimes(1)
      expect(assignAgentMock).not.toHaveBeenCalled()
    })

    it('opens nothing when the start is refused', async () => {
      setup('finger')
      clientMock.spawnProfile.mockRejectedValueOnce(new Error('refused'))
      tap(rowOf('p3'), 1000)
      await answered()
      expect(assignAgentMock).not.toHaveBeenCalled()
    })

    it('a double click, with a mouse, starts it and opens nothing', async () => {
      setup('mouse')
      fireEvent.doubleClick(rowOf('p3'))
      await answered()
      expect(clientMock.spawnProfile).toHaveBeenCalledTimes(1)
      expect(assignAgentMock).not.toHaveBeenCalled()
    })

    it('that closes the menu of another row only selects; the next one starts it', () => {
      setup('finger')
      longPress(rowOf('p1'))
      expect(screen.queryByRole('menu')).not.toBeNull()
      tap(rowOf('p3'), 1000)
      expect(screen.queryByRole('menu')).toBeNull()
      expect(clientMock.spawnProfile).not.toHaveBeenCalled()
      expect(useAgentStore.getState().selectedAgentId).toBe('p3')
      tap(rowOf('p3'), 2000)
      expect(clientMock.spawnProfile).toHaveBeenCalledWith('p3', false)
    })

    it('that ends the rename of another row keeps the name and does not start it', () => {
      setup('finger')
      longPress(rowOf('p1'))
      fireEvent.click(document.querySelector('[data-agent-row-menu-item="rename"]')!)
      const field = document.querySelector<HTMLInputElement>('[data-agent-rename-input]')!
      fireEvent.change(field, { target: { value: 'renamed' } })
      tap(rowOf('p3'), 1000)
      expect(document.querySelector('[data-agent-rename-input]')).toBeNull()
      expect(clientMock.renameProfile).toHaveBeenCalledWith('p1', 'renamed')
      expect(clientMock.spawnProfile).not.toHaveBeenCalled()
    })

    it('where the main pointer is a mouse only selects it, and a double tap starts it, as without this layer', () => {
      setup('mouse')
      tap(rowOf('p3'), 1000)
      expect(useAgentStore.getState().selectedAgentId).toBe('p3')
      expect(clientMock.spawnProfile).not.toHaveBeenCalled()
      tapAgain(rowOf('p3'), 1000)
      expect(clientMock.spawnProfile).toHaveBeenCalledTimes(1)
    })
  })

  describe('a tap on a running row', () => {
    afterEach(() => {
      vi.unstubAllGlobals()
    })
    const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
    const setup = (pointer: 'finger' | 'mouse') => {
      mainPointer(pointer)
      useAgentStore.setState({ agents: [agent('a1', 'C:/a'), agent('a2', 'C:/b')] })
      render(<AgentList />)
    }

    it('selects and opens it, once for a double tap', async () => {
      setup('finger')
      tap(rowOf('a1'), 1000)
      tapAgain(rowOf('a1'), 1000)
      await act(async () => {})
      expect(useAgentStore.getState().selectedAgentId).toBe('a1')
      expect(assignAgentMock.mock.calls).toEqual([['main-view', 'slot-1', 'a1']])
      expect(clientMock.spawnProfile).not.toHaveBeenCalled()
    })

    const treeOnly = () =>
      selectViewMock.mockReturnValue({ layout: { type: 'slot', id: 'tree', content: { type: 'agent_list' } }, focusedSlotId: null, foreignSlots: [] })

    it('goes on to a new tab where "Open" of the menu ends at "no empty slot", and says why when that fails', async () => {
      setup('finger')
      treeOnly()
      tabActions.createTab.mockRejectedValueOnce('no more tabs')
      tap(rowOf('a1'), 1000)
      await act(async () => {})
      expect(tabActions.createTab.mock.calls).toEqual([['main']])
      expectFailure('a1', t('agent.openFailed', { err: 'no more tabs' }), { rest: ['C:\\a'], words: 'no more tabs' })

      longPress(rowOf('a1'))
      fireEvent.click(document.querySelector('[data-agent-row-menu-item="open"]')!)
      expectFailure('a1', t('agent.openFailedNoEmptySlot'), { rest: ['C:\\a'] })
      expect(tabActions.createTab).toHaveBeenCalledTimes(1)
    })

    it('says so when this window does not know its tab yet', async () => {
      setup('finger')
      selectViewMock.mockReturnValue(null)
      tap(rowOf('a1'), 1000)
      await act(async () => {})
      expectFailure('a1', t('agent.openFailedNoSlot'), { rest: ['C:\\a'] })
    })

    it('that closes the menu of another row only selects', () => {
      setup('finger')
      longPress(rowOf('a1'))
      tap(rowOf('a2'), 1000)
      expect(screen.queryByRole('menu')).toBeNull()
      expect(useAgentStore.getState().selectedAgentId).toBe('a2')
      expect(assignAgentMock).not.toHaveBeenCalled()
    })

    it('with a mouse a click selects and a double click does nothing more', () => {
      setup('mouse')
      tap(rowOf('a1'), 1000)
      fireEvent.doubleClick(rowOf('a1'))
      expect(useAgentStore.getState().selectedAgentId).toBe('a1')
      expect(assignAgentMock).not.toHaveBeenCalled()
    })
  })

  describe('"Move under…", where a finger does not drag', () => {
    afterEach(() => {
      vi.unstubAllGlobals()
    })
    const setup = () => {
      useAgentStore.setState({
        profiles: [profile('p1', 'C:/lead'), { ...profile('p2', 'C:/child'), parent_id: 'p1' }, profile('p3', 'C:/other')],
        agents: [agent('adhoc', 'C:/adhoc')],
      })
      render(<AgentList />)
    }
    const moveItem = (id: string) => {
      longPress(document.querySelector(`[data-agent-row="${id}"]`)!)
      return document.querySelector<HTMLElement>('[data-agent-row-menu-item="moveUnder"]')
    }
    const targets = () => [...document.querySelectorAll<HTMLElement>('[data-move-target]')]

    it('is not in the menu with a mouse', () => {
      mainPointer('mouse')
      setup()
      fireEvent.contextMenu(document.querySelector('[data-agent-row="p3"]')!)
      expect(document.querySelector('[data-agent-row-menu-item="rename"]')).not.toBeNull()
      expect(document.querySelector('[data-agent-row-menu-item="moveUnder"]')).toBeNull()
    })

    it('is not offered to an agent with agents under it, or without a profile: it could not be dropped anywhere', () => {
      mainPointer('finger')
      setup()
      expect(moveItem('p1')).toBeNull()
      expect(moveItem('adhoc')).toBeNull()
    })

    it('lists the top level and the agents it can go under, marks the present place, and moves on one press', () => {
      mainPointer('finger')
      setup()
      fireEvent.click(moveItem('p2')!)
      expect(targets().map(el => el.dataset.moveTarget)).toEqual(['', 'p1', 'p3'])
      expect(targets().map(el => el.getAttribute('aria-current'))).toEqual([null, 'true', null])
      fireEvent.click(targets()[2], { detail: 0 })
      expect(clientMock.reparentProfile).toHaveBeenLastCalledWith('p2', 'p3')
      expect(targets()).toEqual([])
    })

    it('the top level takes it out', () => {
      mainPointer('finger')
      setup()
      fireEvent.click(moveItem('p2')!)
      fireEvent.click(targets()[0], { detail: 0 })
      expect(clientMock.reparentProfile).toHaveBeenLastCalledWith('p2', null)
    })

    it('is gone for good when the agent goes: a row that comes back does not bring it back', () => {
      mainPointer('finger')
      setup()
      const { profiles } = useAgentStore.getState()
      fireEvent.click(moveItem('p3')!)
      expect(targets()).not.toEqual([])
      act(() => useAgentStore.setState({ profiles: profiles.filter(p => p.id !== 'p3') }))
      expect(targets()).toEqual([])
      act(() => useAgentStore.setState({ profiles }))
      expect(document.querySelector('[data-agent-row="p3"]')).not.toBeNull()
      expect(targets()).toEqual([])
    })

    it('the place it has already changes nothing', () => {
      mainPointer('finger')
      setup()
      fireEvent.click(moveItem('p2')!)
      fireEvent.click(targets()[1], { detail: 0 })
      expect(targets()).toEqual([])
      expect(clientMock.reparentProfile).not.toHaveBeenCalled()
    })
  })

  it('reserved row double-click → spawnProfile (restore UX kept)', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(document.querySelector('[data-agent-row="p1"]') as HTMLElement)
    expect(clientMock.spawnProfile).toHaveBeenCalledWith('p1', false)
  })

  it('style = variables only (the root background is a var reference)', () => {
    render(<AgentList />)
    const root = document.querySelector('[data-agent-list]') as HTMLElement
    expect(root.style.background).toContain('var(')
  })
})

// ── ★Background (bg) menu removed = bubbles to the unified slot menu (ADR-0064)★ ──────────────────────
describe('background right-click = no own menu (bubbles to the unified slot menu)', () => {
  it('background right-click → the old bg "create agent" menu/picker does not appear (removed)', () => {
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-list]') as HTMLElement)
    expect(document.querySelector('[data-agent-create]')).toBeNull()
    expect(document.querySelector('[data-agent-picker]')).toBeNull()
  })

  it('a background right-click event does not stopPropagation (bubbles so the parent unified slot menu receives it)', () => {
    render(<AgentList />)
    const pane = document.querySelector('[data-agent-list]') as HTMLElement
    // Regression safety net for removing the old stopPropagation.
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true })
    const stopSpy = vi.spyOn(ev, 'stopPropagation')
    pane.dispatchEvent(ev)
    expect(stopSpy).not.toHaveBeenCalled()
  })
})

// ── Row right-click menu: kill · rename wired / restart disabled (ADR-0061 enrichment) ──────────
describe('row right-click menu', () => {
  it('carries the overlay marker only while open (ADR-0237) — it disappears with it when Esc closes it', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    expect(document.querySelector(POPUP_SELECTOR)).toBeNull()
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(document.querySelector(POPUP_SELECTOR)?.textContent).toContain('Stop')
    // ADR-0530: the menu holds the focus, so Esc lands in it and runs its `popup` row.
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(document.querySelector(POPUP_SELECTOR)).toBeNull()
  })

  it('running row: kill calls killAgent, restart is "coming soon" disabled (no-op)', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Restart (coming soon)'))
    expect(clientMock.killAgent).not.toHaveBeenCalled()
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Stop'))
    expect(clientMock.killAgent).toHaveBeenCalledWith('a1', { unlessWorking: true })
  })

  // Enter/Esc are the keymap's `agentlist > textInput` rows (window listener installed above), so they are fired at the input — the key target.
  it('running row rename → inline input → Enter commit → calls renameProfile(id, trimmed)', () => {
    // An ad-hoc running row without a profile has no rename target, but here a matching profile is placed to verify the override save path.
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="a1"]') as HTMLInputElement
    expect(input).toBeTruthy()
    // The field has its own fill, so on a selected row it takes the page's colours back (rowStates.css).
    expect(input.classList.contains('row-own-fill')).toBe(true)
    fireEvent.change(input, { target: { value: '  my agent  ' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(clientMock.renameProfile).toHaveBeenCalledWith('a1', 'my agent')
  })

  it('reserved row rename → Esc cancel → renameProfile not fired (revert)', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="p1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'changed name' } })
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
    expect(document.querySelector('[data-agent-rename-input="p1"]')).toBeNull()
  })

  // T-113: a row renderer identity made per render remounts the row and replaces the input on each keystroke (caret jump, broken IME composition).
  it('typing in the rename input keeps the same input element after each keystroke', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="p1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
    expect(input).toBeTruthy()
    let typed = ''
    for (const ch of 'abc') {
      typed += ch
      fireEvent.change(input, { target: { value: typed } })
      expect(document.querySelector('[data-agent-rename-input="p1"]')).toBe(input)
      expect(input.value).toBe(typed)
      expect(document.activeElement).toBe(input)
    }
  })

  // ADR-0373 `draftStart` (the same rule as TabBar's seed): the baseline is the name the edit started from.
  it('the name changes from outside while editing, then Enter without editing → no renameProfile', () => {
    useAgentStore.setState({ profiles: [profile('p2', 'C:/x', 0, 'fixed name')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="p2"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    act(() => {
      useAgentStore.setState({ profiles: [profile('p2', 'C:/x', 0, 'name changed outside')] })
    })
    const input = document.querySelector('[data-agent-rename-input="p2"]') as HTMLInputElement
    expect(input.value).toBe('fixed name')
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(document.querySelector('[data-agent-rename-input="p2"]')).toBeNull()
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
  })

  it('rename unchanged (same as the display name) → renameProfile not fired', () => {
    useAgentStore.setState({ profiles: [profile('p2', 'C:/x', 0, 'fixed name')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="p2"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    // The seeded draft = the current display name (the fixed-name fixture).
    fireEvent.keyDown(document.querySelector('[data-agent-rename-input="p2"]') as HTMLElement, { key: 'Enter' })
    expect(document.querySelector('[data-agent-rename-input="p2"]')).toBeNull()
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
  })

  // Tauri `drag.js` blocks the default action (focus move) of pressing the window-drag area. The imitation = a listener registered earlier on the document bubble phase — it also cuts the
  //   later listeners (jsdom does not move focus on a press so the default-action side is already the same).
  it('pressing the window-drag area (title row) during rename → commits like losing focus · pressing outside the drag area keeps the edit', () => {
    const grab = document.createElement('div')
    grab.setAttribute('data-tauri-drag-region', '')
    document.body.appendChild(grab)
    const dragJs = (e: MouseEvent) => {
      if (e.target !== grab) return
      e.preventDefault()
      e.stopImmediatePropagation()
    }
    document.addEventListener('mousedown', dragJs)
    try {
      useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
      render(<AgentList />)
      fireEvent.contextMenu(document.querySelector('[data-agent-row="p1"]') as HTMLElement)
      fireEvent.click(screen.getByText('Rename'))
      const input = () => document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
      expect(document.activeElement).toBe(input())
      // The virtual list may re-attach the input field, so the field is re-found each time.
      fireEvent.change(input(), { target: { value: '  new name  ' } })

      fireEvent.mouseDown(document.body)
      expect(document.activeElement).toBe(input())
      expect(clientMock.renameProfile).not.toHaveBeenCalled()

      fireEvent.mouseDown(grab)
      expect(clientMock.renameProfile).toHaveBeenCalledWith('p1', 'new name')
      expect(document.querySelector('[data-agent-rename-input="p1"]')).toBeNull()
    } finally {
      document.removeEventListener('mousedown', dragJs)
      grab.remove()
    }
  })
})

// ── Symptom 4 regression safety net: operating one node does not drop sibling nodes ────────────────────
//   Targets the bug report ("with 3 in the tree, operating one makes the other 2 disappear"). The rename path
//   leaves the store mirror (the whole agents/profiles) as is without an optimistic update, so the sibling rows drawn by mergeTreeNodes
//   must not vanish from the render. Also a rename success must continue to refreshProfiles (the authoritative-list re-apply safety net — against a lost
//   broadcast) symmetric with spawn/delete. If the old regression (overwriting with a partial list) recurs this assertion breaks.
describe('symptom 4 regression: renaming one node does not drop sibling nodes', () => {
  it('rename one of 3 nodes (running 1 + reserved 2) → the other 2 node rows stay + refreshProfiles is called', () => {
    useAgentStore.setState({
      agents: [agent('a1', 'C:/work/aaa')],
      profiles: [profile('p1', 'C:/r/bbb', 1), profile('p2', 'C:/r/ccc', 2)],
    })
    render(<AgentList />)
    expect(document.querySelector('[data-agent-row="a1"]')).toBeTruthy()
    expect(document.querySelector('[data-agent-row="p1"]')).toBeTruthy()
    expect(document.querySelector('[data-agent-row="p2"]')).toBeTruthy()

    fireEvent.contextMenu(document.querySelector('[data-agent-row="p1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'new name' } })
    fireEvent.keyDown(input, { key: 'Enter' })

    expect(clientMock.renameProfile).toHaveBeenCalledWith('p1', 'new name')
    expect(document.querySelector('[data-agent-row="a1"]')).toBeTruthy()
    expect(document.querySelector('[data-agent-row="p1"]')).toBeTruthy()
    expect(document.querySelector('[data-agent-row="p2"]')).toBeTruthy()
    expect(document.querySelectorAll('[data-agent-row]').length).toBe(3)
  })

  it('rename success → refreshProfiles (authoritative-list re-apply safety net) is called — symmetric with spawn/delete', async () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r/bbb', 1)] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="p1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'new name' } })
    await act(async () => {
      fireEvent.keyDown(input, { key: 'Enter' })
      // Flush the microtask in which .then(refreshProfiles) runs after the renameProfile Promise resolves.
      await Promise.resolve()
    })
    expect(refreshProfilesMock).toHaveBeenCalledTimes(1)
  })
})

// ── FIX#1: sync in-flight guard (useRef) — rapid clicks collapse into one fire ─────────────
describe('sync in-flight guard (useRef, FIX#1)', () => {
  // Hold spawnProfile as an unresolved Promise so the second doubleClick arrives while still in flight.
  //   With useState alone both pass via a stale closure before the re-render commits, but the busyRef sync guard blocks at once.
  it('reserved row double-click spam → spawnProfile only once (busyRef sync block)', () => {
    let resolveSpawn: (() => void) | undefined
    clientMock.spawnProfile.mockImplementationOnce(
      () => new Promise<{ agent: { id: string }; notices: unknown[] }>(res => { resolveSpawn = () => res({ agent: { id: 'p1' }, notices: [] }) }),
    )
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    const row = document.querySelector('[data-agent-row="p1"]') as HTMLElement
    fireEvent.doubleClick(row)
    fireEvent.doubleClick(row)
    expect(clientMock.spawnProfile).toHaveBeenCalledTimes(1)
    resolveSpawn?.() // cleanup (avoid an unresolved handle)
  })

  it('running row kill spam → killAgent only once (busyRef sync block)', () => {
    clientMock.killAgent.mockImplementationOnce(() => new Promise<undefined>(() => {})) // never resolves
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    // menu → click kill (the menu closes on click, so reopen each time).
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Stop'))
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Stop'))
    expect(clientMock.killAgent).toHaveBeenCalledTimes(1)
  })

  it('open spam → assignAgent only once (busyRef sync block)', () => {
    assignAgentMock.mockImplementationOnce(() => new Promise<undefined>(() => {})) // never resolves
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Open'))
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Open'))
    expect(assignAgentMock).toHaveBeenCalledTimes(1)
  })
})

// ── ★A double-clicked row does not claim a state until the answer arrives★ ────────────────────────────
//   A measured defect (2026-08-24): 2.4s after the double-click the activation RPC had already **refused**, yet the row drew a
//   green filled circle for 4.2 more seconds — next to the row's failure. Green is drawn following status, and that status becomes
//   Running optimistically the moment the session exists (core) and stays until the process death is observed.
//   The four properties pinned here: ① in-flight = spinner ② refusal = immediate forbidden marker ③ success = usual glyph
//   ④ while waiting, green never appears by any path.
//
//   ★No time is measured★: this repo has precedent of tests made flaky by wall-clock assertions. Instead the spawnProfile
//   Promise is held directly (unresolved/rejected/resolved) and only microtasks are flushed to make the span deterministic.
describe('activation progress/refusal drives the row glyph (green-lie regression safety net)', () => {
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const glyphOf = (id: string) =>
    document.querySelector(`[data-agent-row="${id}"] [data-agent-glyph]`) as HTMLElement

  /** Deterministically drain the microtasks that run through .catch → .finally after reject/resolve (not a timer). */
  async function flush(): Promise<void> {
    await act(async () => {
      await Promise.resolve()
      await Promise.resolve()
      await Promise.resolve()
    })
  }

  // T-110 · PRD OD8: a launch shows ⟳ "Starting…" only after LAUNCH_CUE_DELAY_MS — inside the delay the row keeps its
  //   before-launch look. Virtual time: the cue timer is armed synchronously by the double-click (counted below).
  it('①④ after a double-click before the answer → no cue inside the delay, ⟳ Starting… after it, and an optimistic Running is never green', async () => {
    vi.useFakeTimers()
    try {
      let resolveSpawn: (() => void) | undefined
      clientMock.spawnProfile.mockImplementationOnce(
        () => new Promise<{ agent: { id: string }; notices: unknown[] }>(res => { resolveSpawn = () => res({ agent: { id: 'p1' }, notices: [] }) }),
      )
      useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
      render(<AgentList />)
      const timersBefore = vi.getTimerCount()
      fireEvent.doubleClick(rowOf('p1'))
      expect(vi.getTimerCount()).toBe(timersBefore + 1)

      // Inside the delay: the before-launch look (empty circle, its name), no spin, no dimming, the usual hover, no cue words.
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
      expect(glyphOf('p1').classList.contains('engram-glyph-spin')).toBe(false)
      expect(glyphOf('p1').getAttribute('aria-label')).toBe('Reserved')
      expect(glyphOf('p1').hasAttribute('aria-busy')).toBe(false)
      expect(rowOf('p1').style.opacity).toBe('1')
      expect(rowOf('p1').getAttribute('title')).toBe(t('agent.doubleClickToActivate'))
      expect(rowOf('p1').querySelector('[data-agent-cue]')).toBeNull()

      // ★The exact span of the defect★: the backend raises an optimistic Running into the roster together with session creation. Even so
      //   it is not yet the answer, so it must not switch to green.
      act(() => { useAgentStore.setState({ agents: [agent('p1', 'C:/r')] }) })
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
      expect(glyphOf('p1').style.color).not.toBe('var(--status-running)')

      act(() => { vi.advanceTimersByTime(LAUNCH_CUE_DELAY_MS - 1) })
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
      act(() => { vi.advanceTimersByTime(1) })

      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('starting')
      expect(glyphOf('p1').querySelector('svg.lucide-refresh-cw')).toBeTruthy()
      // Rotation is owned by the stylesheet (agentGlyph.css) — the component only attaches the class.
      expect(glyphOf('p1').classList.contains('engram-glyph-spin')).toBe(true)
      expect(glyphOf('p1').style.color).not.toBe('var(--status-running)')
      // OD8: the words are on the row, beside the symbol — and in the hover and the accessible name.
      expect(rowOf('p1').querySelector('[data-agent-cue]')?.textContent).toBe('Starting…')
      expect(rowOf('p1').getAttribute('title')).toBe('Starting…')
      expect(glyphOf('p1').getAttribute('aria-label')).toBe('Starting…')
      expect(glyphOf('p1').getAttribute('aria-busy')).toBe('true')

      // The reply ends the cue and the lock at once — the profile re-read after it is held open here and does not keep them.
      refreshProfilesMock.mockImplementationOnce(() => new Promise<undefined>(() => {}))
      resolveSpawn?.()
      await flush()
      expect(refreshProfilesMock).toHaveBeenCalledTimes(1)
      expect(glyphOf('p1').dataset.agentGlyphShape).not.toBe('starting')
      expect(glyphOf('p1').hasAttribute('aria-busy')).toBe(false)
      expect(rowOf('p1').querySelector('[data-agent-cue]')).toBeNull()
      expect(rowOf('p1').style.opacity).toBe('1')
    } finally {
      vi.useRealTimers()
    }
  })

  it('unmounting during a launch clears the cue timer', () => {
    vi.useFakeTimers()
    try {
      clientMock.spawnProfile.mockImplementationOnce(() => new Promise(() => {}))
      useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
      const { unmount } = render(<AgentList />)
      const timersBefore = vi.getTimerCount()
      fireEvent.doubleClick(rowOf('p1'))
      expect(vi.getTimerCount()).toBe(timersBefore + 1)
      unmount()
      expect(vi.getTimerCount()).toBe(timersBefore)
    } finally {
      vi.useRealTimers()
    }
  })

  it('inside the delay a marked row keeps its mark (no ⛔ → ○ → ⛔ flash on a quick refusal)', async () => {
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    clientMock.busCommand.mockImplementation(async () => ({
      agents: [{
        agent_id: 'p1', name: 'p1', harness: 'claude', mode: 'Terminal', takes_presets: true, severity: 'blocked',
        reasons: [reason], skipped: [], omissions: [], last_refusal: [],
      }],
    }))
    clientMock.spawnProfile.mockImplementationOnce(() => new Promise(() => {}))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    fireEvent.doubleClick(rowOf('p1'))
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expect(glyphOf('p1').getAttribute('aria-label')).toBe('Reserved')
    expect(rowOf('p1').getAttribute('title')).toBe(blockReasonTooltip(reason))
  })

  it('the launch action stays disabled until the reply (double-click and Activate send once)', async () => {
    let resolveSpawn: (() => void) | undefined
    clientMock.spawnProfile.mockImplementationOnce(
      () => new Promise<{ agent: { id: string }; notices: unknown[] }>(res => { resolveSpawn = () => res({ agent: { id: 'p1' }, notices: [] }) }),
    )
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText('Activate (spawn)'))
    fireEvent.doubleClick(rowOf('p1'))
    expect(clientMock.spawnProfile).toHaveBeenCalledTimes(1)

    resolveSpawn?.()
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
    expect(rowOf('p1').getAttribute('title')).toBe(t('agent.doubleClickToActivate'))
  })

  it('a request that is not a launch keeps the spokes and "In progress…" at once', () => {
    clientMock.killAgent.mockImplementationOnce(() => new Promise(() => {}))
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Stop'))
    expect(glyphOf('a1').dataset.agentGlyphShape).toBe('pending')
    expect(rowOf('a1').getAttribute('title')).toBe('In progress…')
    // Faded by a token, which e-ink sets to 1 (`styles/theme.test.ts`).
    expect(rowOf('a1').style.opacity).toBe('var(--row-waiting-opacity)')
  })

  it('② refusal → the forbidden marker already before the lastFailure record arrives (the same moment as the reason)', async () => {
    clientMock.spawnProfile.mockImplementationOnce(() =>
      Promise.reject(new Error('no conversation to resume')),
    )
    // last_failure = null — the record not having arrived yet is this test's premise.
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()

    expect(useAgentStore.getState().profiles[0].last_failure).toBeNull()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expect(glyphOf('p1').querySelector('svg.lucide-ban')).toBeTruthy()
    expect(glyphOf('p1').style.color).toBe('var(--status-blocked)')
    // The reason in the tooltip = proof the frontend already held the answer. The glyph switches at the same moment.
    const line = t('agent.activateFailed', { err: 'Error: no conversation to resume' })
    expectRefusedStart('p1', line, line)
  })

  it('② after a refusal, even if the process is still alive with status=Running it does not return to green', async () => {
    clientMock.spawnProfile.mockImplementationOnce(() => Promise.reject(new Error('rejected')))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    // The span where a dying process stays in the roster as Running (measured +2.4s ~ +6.6s).
    act(() => { useAgentStore.setState({ agents: [agent('p1', 'C:/r')] }) })

    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expect(glyphOf('p1').style.color).not.toBe('var(--status-running)')
  })

  // ADR-0491 (T-112): the double-click's reply reaches the launch entry points — the notices of a start, the reasons of a block — and
  //   the row words a block from its reasons, as the block window does.
  it('double-click → the launch notices and a block reach the launch entry points; the row words the block from its reasons', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const row = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, line: null, text: 'Notice: …' }
    clientMock.spawnProfile.mockImplementationOnce(async () => ({ agent: { id: 'p1' }, notices: [row] }))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    await flush()
    expect(info).toHaveBeenCalledWith('[launchNotices] agent=p1 count=1 codes=folder-listing-partial')

    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    clientMock.spawnProfile.mockImplementationOnce(() =>
      Promise.reject(new LaunchRefusedError('launch blocked: error team/p.yaml (preset-cycle)', { reasons: [reason] }, null)),
    )
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    await flush()
    expect(info).toHaveBeenCalledWith('[launchBlocked] agent=p1 created=none reasons=1 codes=preset-cycle')
    expectRefusedStart('p1', blockReasonTooltip(reason), t('agent.activateFailed', { err: blockReasonText(reason) }))
    expect(rowOf('p1').outerHTML).not.toContain('launch blocked: error team/p.yaml (preset-cycle)')
    expect(rowOf('p1').outerHTML).not.toContain('LaunchRefusedError')
    // The refusal's rows carry args (a pass-through override can hold a credential) — the error log gets its name, count, first codes and created agent, never its message or rows.
    expect(error.mock.calls.flat().some((arg) => arg instanceof LaunchRefusedError)).toBe(false)
    expect(error).toHaveBeenCalledWith('[spawnProfile] agent=p1', 'LaunchRefusedError reasons=1 codes=preset-cycle created=none')
    expect(JSON.stringify(error.mock.calls)).not.toContain('team/p.yaml')
    info.mockRestore()
    error.mockRestore()
  })

  it('③ success → the usual status glyph (the green filled circle comes only here)', async () => {
    clientMock.spawnProfile.mockImplementationOnce(async () => ({ agent: { id: 'p1' }, notices: [] }))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    act(() => {
      useAgentStore.setState({ agents: [agent('p1', 'C:/r')], profiles: [profile('p1', 'C:/r')] })
    })

    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('filled-circle')
    expect(glyphOf('p1').querySelector('svg.lucide-circle')).toBeTruthy()
    expect(glyphOf('p1').style.color).toBe('var(--status-running)')
    expect(glyphOf('p1').classList.contains('engram-glyph-spin')).toBe(false)
  })

  it('retry after a refusal → the launch beats the forbidden marker (the past answer is not the current fact)', async () => {
    clientMock.spawnProfile.mockImplementationOnce(() => Promise.reject(new Error('rejected')))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')

    let resolveSpawn: (() => void) | undefined
    clientMock.spawnProfile.mockImplementationOnce(
      () => new Promise<{ agent: { id: string }; notices: unknown[] }>(res => { resolveSpawn = () => res({ agent: { id: 'p1' }, notices: [] }) }),
    )
    fireEvent.doubleClick(rowOf('p1'))
    expect(glyphOf('p1').dataset.agentGlyphShape).not.toBe('blocked')
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
    resolveSpawn?.()
  })
})

// ── ★"open" safety net: control-slot focus excluded (selectOpenTarget integration, ADR-0066 refinement)★ ──────────────
//   The click-to-focus gate will no longer seat focus on a control slot, but even in existing/edge backend states (the tree
//   slot already focused or focus=null) "open" must not overwrite a control slot and must fall back to an empty slot.
//   With no empty slot either, nothing is assigned (inline failure, no clobbering).
describe('open safety net — control-slot focus excluded (selectOpenTarget)', () => {
  function openRow(agentId: string): void {
    fireEvent.contextMenu(document.querySelector(`[data-agent-row="${agentId}"]`) as HTMLElement)
    fireEvent.click(screen.getByText('Open'))
  }

  it('focus on the tree (agent_list) + an empty slot exists → assignAgent to the empty slot instead of the tree', () => {
    selectViewMock.mockReturnValue({
      layout: {
        type: 'split', id: 'root', dir: 'left_right', ratio: 0.3,
        a: { type: 'slot', id: 'tree', content: { type: 'agent_list' } },
        b: { type: 'slot', id: 'empty', content: { type: 'empty' } },
      },
      focusedSlotId: 'tree',
      foreignSlots: [],
    })
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    openRow('a1')
    expect(assignAgentMock).toHaveBeenCalledWith('main-view', 'empty', 'a1')
  })

  // TRD S21-storage §6-2: an unknown content slot is carried as `empty` — if the cache's foreignSlots is not passed it would overwrite that original.
  it('focus on an unknown content slot + an empty slot exists → assignAgent to the empty slot instead of that slot', () => {
    selectViewMock.mockReturnValue({
      layout: {
        type: 'split', id: 'root', dir: 'left_right', ratio: 0.5,
        a: { type: 'slot', id: 'foreign', content: { type: 'empty' } },
        b: { type: 'slot', id: 'empty', content: { type: 'empty' } },
      },
      focusedSlotId: 'foreign',
      foreignSlots: ['foreign'],
    })
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    openRow('a1')
    expect(assignAgentMock).toHaveBeenCalledWith('main-view', 'empty', 'a1')
  })

  it('focus on the usage slot (usage) + no empty slot → assignAgent not called + the failure at the row', () => {
    selectViewMock.mockReturnValue({
      layout: {
        type: 'split', id: 'root', dir: 'left_right', ratio: 0.5,
        a: { type: 'slot', id: 'usage', content: { type: 'usage', show_claude: true, show_codex: true } },
        b: { type: 'slot', id: 'busy', content: { type: 'agent', agent_id: 'other' } },
      },
      focusedSlotId: 'usage',
      foreignSlots: [],
    })
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    openRow('a1')
    expect(assignAgentMock).not.toHaveBeenCalled()
    expectFailure('a1', t('agent.openFailedNoEmptySlot'), { rest: ['C:\\w'] })
  })

  it('no active view/cache (selectView=null) → assignAgent not called + the failure at the row', () => {
    selectViewMock.mockReturnValue(null)
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    openRow('a1')
    expect(assignAgentMock).not.toHaveBeenCalled()
    expectFailure('a1', t('agent.openFailedNoSlot'), { rest: ['C:\\w'] })
  })
})

// ── FIX#3: reserved row "delete" → deleteProfile (regression restored) ────────────────────────
//   The menu label is 'delete' (rowCancelReserved). The behavior is deleteProfile, once the question is answered.
describe('delete (deleteProfile, FIX#3)', () => {
  const question = () => screen.queryByRole('alertdialog')
  const button = (answer: 'cancel' | 'confirm') => screen.getByTestId(`agent-delete-${answer}`)
  const press = (id: string) => {
    fireEvent.contextMenu(document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement)
    fireEvent.click(menuRow('Delete'))
  }

  it('reserved row right-click → "delete" asks, naming the agent; only its red [Delete] calls deleteProfile(id)', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r', 0, 'builder')] })
    render(<AgentList />)
    press('p1')
    expect(within(question()!).getByRole('heading').textContent).toBe('Delete “builder”?')
    expect(question()!.textContent).toContain('This cannot be undone.')
    expect(question()!.textContent).not.toContain('under it')
    expect(document.activeElement).toBe(button('cancel'))
    expect(button('confirm').textContent).toBe('Delete')
    expect(button('confirm').dataset.kind).toBe('main')
    expect(button('confirm').dataset.danger).toBeDefined()
    expect(clientMock.deleteProfile).not.toHaveBeenCalled()
    fireEvent.click(button('confirm'))
    expect(question()).toBeNull()
    expect(clientMock.deleteProfile.mock.calls).toEqual([['p1']])
  })

  it('Cancel and Esc delete nothing and give the focus back to the tree; it asks every time, with no "Do not ask me again"', () => {
    // Only the clock a dialog's hold reads.
    vi.useFakeTimers({ toFake: ['performance'] })
    try {
      useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
      render(<AgentList />)
      for (const leave of [() => fireEvent.click(button('cancel')), () => fireEvent.keyDown(button('cancel'), { key: 'Escape' })]) {
        press('p1')
        expect(question()).not.toBeNull()
        expect(screen.queryByTestId('agent-delete-hide')).toBeNull()
        leave()
        expect(question()).toBeNull()
        expect(screen.getByTestId('agent-tree').contains(document.activeElement)).toBe(true)
        // The next press comes a while later: its question does not follow the one just closed.
        vi.advanceTimersByTime(MODAL_GUARD_MS)
      }
      press('p1')
      fireEvent.click(button('confirm'))
      vi.advanceTimersByTime(MODAL_GUARD_MS)
      expect(clientMock.deleteProfile).toHaveBeenCalledTimes(1)
    } finally {
      vi.useRealTimers()
    }
  })

  it('an agent with agents under it: the question says they are not deleted and move up', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r'), profile('c1', 'C:/c', 0, null, 'p1')] })
    render(<AgentList />)
    press('p1')
    expect(question()!.textContent).toContain('The agents under it are not deleted; they move up one level.')
  })

  it.each([
    ['deleted', { profiles: [] }],
    ['started', { agents: [agent('p1', 'C:/r')] }],
  ])('an agent %s elsewhere while it is asked about: the question goes, nothing is deleted, and it does not come back', (_what, change) => {
    const before = { agents: [], profiles: [profile('p1', 'C:/r')] }
    useAgentStore.setState(before)
    render(<AgentList />)
    press('p1')
    act(() => useAgentStore.setState(change))
    expect(question()).toBeNull()
    act(() => useAgentStore.setState(before))
    expect(question()).toBeNull()
    expect(clientMock.deleteProfile).not.toHaveBeenCalled()
  })

  it('an agent renamed elsewhere while it is asked about: the question says the new name', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r', 0, 'builder')] })
    render(<AgentList />)
    press('p1')
    act(() => useAgentStore.setState({ profiles: [profile('p1', 'C:/r', 0, 'reviewer')] }))
    expect(within(question()!).getByRole('heading').textContent).toBe('Delete “reviewer”?')
    fireEvent.click(button('confirm'))
    expect(clientMock.deleteProfile.mock.calls).toEqual([['p1']])
  })

  it('"Stop" of an agent that does not work does not ask', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Stop'))
    expect(question()).toBeNull()
    expect(clientMock.killAgent).toHaveBeenCalledWith('a1', { unlessWorking: true })
  })

  it('a running row menu has no "delete" (reserved only)', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(screen.queryByText('Delete')).toBeNull()
  })
})

// ── The ROW menu keeps stopPropagation (item-targeted, ADR-0064) ─────────────────
describe('row right-click stopPropagation (the row menu wins over the unified menu)', () => {
  it('a row right-click event does stopPropagation (so the parent unified slot menu does not appear)', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    const row = document.querySelector('[data-agent-row="a1"]') as HTMLElement
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true })
    const stopSpy = vi.spyOn(ev, 'stopPropagation')
    row.dispatchEvent(ev)
    expect(stopSpy).toHaveBeenCalled()
  })
})

// ── Close an open row menu with Escape ──────────────────────────────────────────────
// ADR-0530 decision 4: the row menu takes the focus on open, closes on Esc through its `popup` row and when the focus leaves, and on
//   close returns the focus only while it is still in the menu or on the body.
describe('close the row menu with Escape', () => {
  const treeItem = (id: string) => document.querySelector(`[data-agent-row="${id}"]`)!.closest('[role="treeitem"]') as HTMLElement
  const rowMenu = () => document.querySelector('[data-engram-overlay]') as HTMLElement | null

  it('row menu open → Escape → closed', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(screen.getByText('Open')).toBeTruthy()
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(screen.queryByText('Open')).toBeNull()
  })

  it('the menu takes the focus on open, and Esc runs its popup row ahead of a user global Esc row and returns the focus to the row', () => {
    globalEsc.live = true
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    const row = treeItem('a1')
    act(() => row.focus())
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(document.activeElement).toBe(rowMenu())
    expect(fireEvent.keyDown(rowMenu()!, { key: 'Escape' })).toBe(false)
    expect(rowMenu()).toBeNull()
    expect(globalEsc.ran).not.toHaveBeenCalled()
    expect(document.activeElement).toBe(row)
  })

  it('focus falling to the body without a focusin (its tab hidden) leaves the menu open — Esc on the body closes it through the global row', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    const row = treeItem('a1')
    act(() => row.focus())
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    act(() => rowMenu()!.blur())
    expect(document.activeElement).toBe(document.body)
    expect(rowMenu()).not.toBeNull()
    // A live user global Esc row shadows the default there — the key went the global path.
    globalEsc.live = true
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(globalEsc.ran).toHaveBeenCalledTimes(1)
    expect(rowMenu()).not.toBeNull()
    globalEsc.live = false
    expect(fireEvent.keyDown(document.body, { key: 'Escape' })).toBe(false)
    expect(rowMenu()).toBeNull()
    expect(document.activeElement).toBe(row)
  })

  it('a context menu inside the rename field opens no menu and keeps the edit with its draft — no rename runs', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w')] })
    const outerMenu = vi.fn()
    render(
      <div onContextMenu={outerMenu}>
        <AgentList />
      </div>,
    )
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="a1"]') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'draft name' } })
    // Not default-prevented: the field keeps its native menu.
    expect(fireEvent.contextMenu(input)).toBe(true)
    expect(rowMenu()).toBeNull()
    expect(outerMenu).not.toHaveBeenCalled()
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
    expect(document.querySelector('[data-agent-rename-input="a1"]')).toBe(input)
    expect(input.value).toBe('draft name')
    expect(document.activeElement).toBe(input)
  })

  it('a context menu elsewhere on the editing row (its icon) opens the row menu as before', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    expect(document.querySelector('[data-agent-rename-input="a1"]')).not.toBeNull()
    const glyph = document.querySelector('[data-agent-row="a1"] [data-agent-glyph]') as HTMLElement
    expect(fireEvent.contextMenu(glyph)).toBe(false)
    expect(rowMenu()).not.toBeNull()
  })

  it('focus moving outside the menu closes it, and the focus stays where it went', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(
      <>
        <AgentList />
        <button data-testid="outside">outside</button>
      </>,
    )
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(rowMenu()).not.toBeNull()
    const outside = screen.getByTestId('outside')
    act(() => outside.focus())
    expect(rowMenu()).toBeNull()
    expect(document.activeElement).toBe(outside)
  })

  it('Rename keeps the focus in its new field — the closing menu does not take it back', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w')] })
    render(<AgentList />)
    act(() => treeItem('a1').focus())
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="a1"]') as HTMLInputElement
    expect(input).not.toBeNull()
    expect(document.activeElement).toBe(input)
  })
})

// ── The row menu closes when the target disappears from the list (stale-target guard) ──────────────────
//   rowMenu state outlives its row: even if the list changes and the target agentId drops out of rows (kill/delete/
//   last agent removed) rowMenu stays. The tree container unmounts on the empty transition so the menu vanishes briefly, and
//   when a new agent appears and it remounts non-empty a menu aimed at the departed agentId revives at stale coordinates.
describe('row menu closes when the target disappears (stale-target guard)', () => {
  it('row menu open → target agent removed (list empty) → menu disappears', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(screen.getByText('Open')).toBeTruthy()
    // Wrap in act to flush the reset effect.
    act(() => useAgentStore.setState({ agents: [] }))
    expect(screen.queryByText('Open')).toBeNull()
  })

  it('after removing the target another agent appears (non-empty remount) → the stale menu does not revive', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(screen.getByText('Open')).toBeTruthy()
    // Flush each transition with act.
    act(() => useAgentStore.setState({ agents: [] }))
    act(() => useAgentStore.setState({ agents: [agent('a2', 'C:/x')] }))
    expect(screen.queryByText('Open')).toBeNull()
    expect(document.querySelector('[data-agent-row="a2"]')).toBeTruthy()
  })

  it('among several rows only the target removed (list stays non-empty) → menu disappears', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w'), agent('a2', 'C:/x')] })
    render(<AgentList />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    expect(screen.getByText('Open')).toBeTruthy()
    // Flush with act.
    act(() => useAgentStore.setState({ agents: [agent('a2', 'C:/x')] }))
    expect(screen.queryByText('Open')).toBeNull()
  })
})

// ── Hierarchical nesting render + collapse/expand (react-arborist, ADR-0072) ──────────────────────────
describe('hierarchical nesting (parent_id → child under parent, ADR-0072)', () => {
  it('a child (parent_id=A) renders nested under parent A + the child row is indented more', () => {
    // Rendered with the children also expanded since openByDefault.
    useAgentStore.setState({
      profiles: [profile('A', 'C:/a', 1), profile('B', 'C:/b', 2, null, 'A')],
    })
    render(<AgentList />)
    const parentRow = document.querySelector('[data-agent-row="A"]') as HTMLElement
    const childRow = document.querySelector('[data-agent-row="B"]') as HTMLElement
    expect(parentRow).toBeTruthy()
    expect(childRow).toBeTruthy()
    expect(parentRow.querySelector('[data-agent-toggle="1"]')).toBeTruthy()
    expect(childRow.querySelector('[data-agent-toggle="1"]')).toBeNull()
    const parentPad = parseInt(parentRow.style.paddingLeft || '0', 10)
    const childPad = parseInt(childRow.style.paddingLeft || '0', 10)
    expect(childPad).toBeGreaterThan(parentPad)
  })

  it('parent toggle click → children collapse (disappear), click again → expand', () => {
    useAgentStore.setState({
      profiles: [profile('A', 'C:/a', 1), profile('B', 'C:/b', 2, null, 'A')],
    })
    render(<AgentList />)
    expect(document.querySelector('[data-agent-row="B"]')).toBeTruthy()
    const toggle = document.querySelector('[data-agent-row="A"] [data-agent-toggle="1"]') as HTMLElement
    act(() => { fireEvent.click(toggle) })
    expect(document.querySelector('[data-agent-row="B"]')).toBeNull()
    // The toggle is a re-lookup — the parent row stays in the collapsed state.
    const toggle2 = document.querySelector('[data-agent-row="A"] [data-agent-toggle="1"]') as HTMLElement
    act(() => { fireEvent.click(toggle2) })
    expect(document.querySelector('[data-agent-row="B"]')).toBeTruthy()
  })
})


// ── ADR-0373: a language switch neither freezes a shown error nor saves an untouched draft ──────────────────
describe('AgentList — language switch', () => {
  afterEach(() => {
    act(() => {
      setLanguage('en')
    })
  })

  /** Stands in for `App`, which re-renders the tree on a switch — AgentList itself does not subscribe. */
  function Root() {
    useLanguage()
    return <AgentList />
  }

  it('an error shown before the switch is shown in the new language after it', () => {
    selectViewMock.mockReturnValue(null)
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<Root />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Open'))
    expectFailure('a1', 'Open failed: no active view or focused slot.', { rest: ['C:\\w'] })

    act(() => {
      setLanguage('ko')
    })

    expect(t('agent.openFailedNoSlot')).not.toBe('Open failed: no active view or focused slot.')
    expectFailure('a1', t('agent.openFailedNoSlot'), { rest: ['C:\\w'] })
  })

  it('an error with a raw cause keeps the cause and translates the frame', async () => {
    clientMock.killAgent.mockRejectedValueOnce(new Error('boom'))
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<Root />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="a1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Stop'))
    await act(async () => {
      for (let i = 0; i < 5; i++) await Promise.resolve()
    })
    expectFailure('a1', 'Stop failed: Error: boom', { rest: ['C:\\w'] })

    act(() => {
      setLanguage('ko')
    })

    expect(t('agent.killFailed', { err: 'Error: boom' })).not.toBe('Stop failed: Error: boom')
    expectFailure('a1', t('agent.killFailed', { err: 'Error: boom' }), { rest: ['C:\\w'] })
  })

  it('a draft being edited is not saved by a switch (a blank-path name changes language under it)', () => {
    useAgentStore.setState({ profiles: [profile('p1', '')] })
    render(<Root />)
    fireEvent.contextMenu(document.querySelector('[data-agent-row="p1"]') as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    const input = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
    expect(input.value).toBe('(no path)')

    act(() => {
      setLanguage('ko')
    })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(document.querySelector('[data-agent-rename-input="p1"]')).toBeNull()

    expect(clientMock.renameProfile).not.toHaveBeenCalled()
  })
})

// ADR-0505: Enter/Esc in the tree's name field are the keymap's `agentlist > textInput` rows (window listener installed above); while
//   editing, the row div keeps react-arborist's tree container from taking typed keys.
describe('agent tree rename keys through the keymap', () => {
  const renameInput = (id: string) => document.querySelector(`[data-agent-rename-input="${id}"]`) as HTMLInputElement | null
  const openRename = (id: string): HTMLInputElement => {
    fireEvent.contextMenu(document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement)
    fireEvent.click(screen.getByText('Rename'))
    return renameInput(id)!
  }

  it.each([
    ['enter', {}],
    ['shift+enter', { shiftKey: true }],
    ['ctrl+enter', { ctrlKey: true }],
    ['alt+enter', { altKey: true }],
  ])('%s commits the changed name and is consumed', (_key, mods) => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    const input = openRename('p1')
    fireEvent.change(input, { target: { value: 'new name' } })
    expect(fireEvent.keyDown(input, { key: 'Enter', ...mods })).toBe(false)
    expect(clientMock.renameProfile).toHaveBeenCalledWith('p1', 'new name')
    expect(renameInput('p1')).toBeNull()
  })

  it.each([
    ['escape', {}],
    ['shift+escape', { shiftKey: true }],
  ])('%s cancels (no rename, the field closes) and is consumed', (_key, mods) => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    const input = openRename('p1')
    fireEvent.change(input, { target: { value: 'new name' } })
    expect(fireEvent.keyDown(input, { key: 'Escape', ...mods })).toBe(false)
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
    expect(renameInput('p1')).toBeNull()
  })

  it.each([
    ['ctrl+shift+enter', { key: 'Enter', ctrlKey: true, shiftKey: true }],
    ['meta+enter', { key: 'Enter', metaKey: true }],
    ['ctrl+escape', { key: 'Escape', ctrlKey: true }],
  ])('%s, a combination outside the default rows, neither commits nor cancels', (_key, init) => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    const input = openRename('p1')
    fireEvent.change(input, { target: { value: 'new name' } })
    expect(fireEvent.keyDown(input, init)).toBe(true)
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
    expect(renameInput('p1')).toBe(input)
  })

  it('a composing Enter (IME) stays with the field — no commit; a plain Enter then commits', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    const input = openRename('p1')
    fireEvent.change(input, { target: { value: 'new name' } })
    expect(fireEvent.keyDown(input, { key: 'Enter', isComposing: true })).toBe(true)
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
    expect(renameInput('p1')).toBe(input)
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(clientMock.renameProfile).toHaveBeenCalledWith('p1', 'new name')
  })

  it('Space, arrows, Home/End, PageDown and a letter typed while renaming are not taken by the tree — focus and the edit stay', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r', 1), profile('p2', 'C:/s', 2)] })
    render(<AgentList />)
    const input = openRename('p1')
    expect(document.activeElement).toBe(input)
    for (const key of [' ', 'ArrowDown', 'ArrowUp', 'Home', 'End', 'PageDown', 's']) {
      expect(fireEvent.keyDown(input, { key }), key).toBe(true)
      expect(renameInput('p1'), key).toBe(input)
      expect(document.activeElement, key).toBe(input)
    }
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
  })
})

// ── S25 step 13 ④ (piece C): row menu items, roster marks, block-window request, agentTree.select ──────────────
describe('row menu — Presets… · Show in reference graph · Duplicate (PRD OD6 · OD9)', () => {
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const menuLabels = () =>
    within(screen.getByRole('menu')).getAllByRole('menuitem').map(rowLabel)
  async function flush(): Promise<void> {
    await act(async () => {
      for (let i = 0; i < 5; i++) await Promise.resolve()
    })
  }
  function summaryAnswer(rows: Array<Record<string, unknown>>) {
    clientMock.busCommand.mockImplementation(async (name: string) => (name === 'agent.rosterSummary' ? { agents: rows } : {}))
  }
  const summaryRow = (id: string, over: Record<string, unknown> = {}) => ({
    agent_id: id, name: id, harness: 'claude', mode: 'Terminal', takes_presets: true, severity: 'none',
    reasons: [], skipped: [], omissions: [], last_refusal: [], ...over,
  })

  it('reserved row: Activate · Presets… · Show in reference graph · Duplicate · Rename · Delete', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('p1'))
    expect(menuLabels()).toEqual(['Activate (spawn)', 'Presets…', 'Show in reference graph', 'Duplicate', 'Rename', 'Delete'])
  })

  it('running row with a profile: Open · Presets… · Show in reference graph · Duplicate · Rename · Restart · Stop', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('a1'))
    expect(menuLabels()).toEqual(['Open', 'Presets…', 'Show in reference graph', 'Duplicate', 'Rename', 'Restart (coming soon)', 'Stop'])
  })

  it('a running agent with no profile (ad-hoc) has no Presets… and no Duplicate', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('a1'))
    expect(menuLabels()).toEqual(['Open', 'Show in reference graph', 'Rename', 'Restart (coming soon)', 'Stop'])
  })

  it('an agent whose summary row says takes_presets: false has no Presets… (OD9); the other items stay', async () => {
    summaryAnswer([summaryRow('a1', { harness: 'shell', takes_presets: false }), summaryRow('p1')])
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w'), profile('p1', 'C:/r')] })
    render(<AgentList />)
    await flush()
    fireEvent.contextMenu(rowOf('a1'))
    expect(menuLabels()).not.toContain('Presets…')
    expect(menuLabels()).toContain('Duplicate')
    fireEvent.keyDown(document, { key: 'Escape' })
    fireEvent.contextMenu(rowOf('p1'))
    expect(menuLabels()).toContain('Presets…')
  })

  it("Presets… → show_agent_presets with the row's rectangle, so the window opens beside it (ADR-0591)", async () => {
    const rect = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const top = this.dataset.agentRow === 'p2' ? 62 : 34
      return { left: 12, top, width: 220, height: 28, x: 12, y: top, right: 232, bottom: top + 28, toJSON: () => ({}) } as DOMRect
    })
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r'), profile('p2', 'C:/s')] })
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('p2'))
    fireEvent.click(screen.getByText('Presets…'))
    await flush()
    rect.mockRestore()
    expect(invokeMock).toHaveBeenCalledWith('show_agent_presets', { agent: 'p2', anchor: { x: 12, y: 62, w: 220, h: 28 } })
  })

  it('Presets… refused → the mark at the row, the reason in its tooltip (failure-reporting rule a)', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    invokeMock.mockImplementation(async () => {
      throw { code: 'CONFLICT', message: 'no empty area' }
    })
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    const view = render(<AgentList />)
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText('Presets…'))
    await flush()
    expectFailure('p1', t('agentTree.presetsFailed', { err: 'CONFLICT: no empty area' }))
    // The cause leads the words a finger gets — the action words and the code are in the full line only.
    expect(wordsForFinger('p1', view)).toBe('no empty area')
    vi.mocked(console.error).mockRestore()
  })

  it("Show in reference graph → showInReferenceGraph({agent}); a failure shows at the row in CP3's wording", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    const view = render(<AgentList />)
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Show in reference graph'))
    await flush()
    expect(showInReferenceGraphMock).toHaveBeenCalledWith({ agent: 'a1' })

    showInReferenceGraphMock.mockRejectedValueOnce(new Error('no node'))
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Show in reference graph'))
    await flush()
    expectFailure('a1', t('graphLinks.graphFailed', { name: 'w', why: 'no node' }), { rest: ['C:\\w'] })
    expect(wordsForFinger('a1', view)).toBe('no node')
    vi.mocked(console.error).mockRestore()
  })

  it('Duplicate → agent.duplicate {target} then the profile list is re-read; a refusal shows at the row', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async (name: string) =>
      name === 'agent.duplicate' ? { agent_id: 'p2', name: 'r(1)', state: 'reserved' } : { agents: [] },
    )
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    const view = render(<AgentList />)
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText('Duplicate'))
    await flush()
    expect(clientMock.busCommand).toHaveBeenCalledWith('agent.duplicate', { target: 'p1' })
    expect(refreshProfilesMock).toHaveBeenCalled()

    const { BusCommandError } = await import('../../api/agentClient')
    clientMock.busCommand.mockImplementation(async (name: string) => {
      if (name === 'agent.duplicate') throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'gemini has no LLM policy' })
      return { agents: [] }
    })
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText('Duplicate'))
    await flush()
    expectFailure('p1', t('agentTree.duplicateFailed', { err: 'INVALID_ARGUMENT: gemini has no LLM policy' }))
    expect(wordsForFinger('p1', view)).toBe('gemini has no LLM policy')
    vi.mocked(console.error).mockRestore()
  })

  // T-249 (6)
  it.each<['spawnProfile' | 'deleteProfile' | 'renameProfile', 'agent.activateMayFinish' | 'agent.cancelReservedMayFinish' | 'agent.renameMayFinish', () => void]>([
    ['spawnProfile', 'agent.activateMayFinish', () => fireEvent.doubleClick(rowOf('p1'))],
    ['deleteProfile', 'agent.cancelReservedMayFinish', () => {
      fireEvent.contextMenu(rowOf('p1'))
      fireEvent.click(menuRow(t('agent.rowCancelReserved')))
      fireEvent.click(screen.getByTestId('agent-delete-confirm'))
    }],
    ['renameProfile', 'agent.renameMayFinish', () => {
      fireEvent.contextMenu(rowOf('p1'))
      fireEvent.click(screen.getByText(t('agent.rowRename')))
      const input = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
      fireEvent.change(input, { target: { value: 'new name' } })
      fireEvent.keyDown(input, { key: 'Enter' })
    }],
  ])('%s whose answer was lost says it may still finish, marks no refusal, and re-reads the profiles', async (call, key, act_) => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    clientMock[call].mockRejectedValueOnce(new OutcomeUnknownError('connection lost'))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    refreshProfilesMock.mockClear()
    act_()
    await flush()
    expectFailure('p1', t(key))
    expect(document.querySelector('[data-agent-row="p1"] [data-agent-glyph]')?.getAttribute('data-agent-glyph-shape')).not.toBe('blocked')
    expect(refreshProfilesMock).toHaveBeenCalledTimes(1)
    error.mockRestore()
  })

  it('stop whose answer was lost says it may still finish; one the daemon refused says it failed', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w')] })
    render(<AgentList />)
    const stop = async () => {
      fireEvent.contextMenu(rowOf('a1'))
      fireEvent.click(screen.getByText('Stop'))
      await flush()
    }
    clientMock.killAgent.mockRejectedValueOnce(new OutcomeUnknownError('connection lost'))
    await stop()
    expectFailure('a1', t('agent.killMayFinish'), { rest: ['C:\\w'] })
    clientMock.killAgent.mockRejectedValueOnce(new Error('no such agent'))
    await stop()
    expectFailure('a1', t('agent.killFailed', { err: 'Error: no such agent' }), { rest: ['C:\\w'] })
    error.mockRestore()
  })

  // ADR-0576
  it('stop of an agent that works: asked first, and one started again meanwhile says at the row that it was not stopped', async () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/builder')], profiles: [profile('a1', 'C:/builder')] })
    render(
      <>
        <AgentList />
        <StopQuestion />
      </>,
    )
    clientMock.killAgent.mockResolvedValueOnce({ reason: 'working', epoch: 1 }).mockResolvedValueOnce({ reason: 'replaced', epoch: 2 })
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Stop'))
    await flush()
    expect(screen.getByRole('alertdialog', { name: 'Stop “builder”?' })).toBeTruthy()
    expect(failureAt('a1')).toBeNull()
    fireEvent.click(screen.getByTestId('agent-stop-confirm'))
    await flush()
    expect(clientMock.killAgent.mock.calls).toEqual([['a1', { unlessWorking: true }], ['a1', { epoch: 1 }]])
    expectFailure('a1', t('agent.stopReplaced'), { rest: ['C:\\builder'] })
  })

  // ADR-0576: both places press the same stop, so the second press starts nothing of its own.
  it.each(['the tree, then the slot menu', 'the slot menu, then the tree'])('a stop pressed in %s: one request, one question', async order => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/builder')], profiles: [profile('a1', 'C:/builder')] })
    render(
      <>
        <AgentList />
        <StopQuestion />
      </>,
    )
    let answer: (held: unknown) => void = () => {}
    clientMock.killAgent.mockImplementationOnce(() => new Promise(resolve => (answer = resolve)))
    const presses = [
      () => {
        fireEvent.contextMenu(rowOf('a1'))
        fireEvent.click(screen.getByText('Stop'))
      },
      // What the item of the slot menu runs (`SlotContextMenu`).
      () => fireAndForget('agent.kill', { agentId: 'a1' }),
    ]
    for (const press of order.startsWith('the tree') ? presses : presses.reverse()) press()
    await flush()
    expect(clientMock.killAgent.mock.calls).toEqual([['a1', { unlessWorking: true }]])
    await act(async () => answer({ reason: 'working', epoch: 1 }))
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1)
    fireEvent.click(screen.getByTestId('agent-stop-confirm'))
    await flush()
    expect(clientMock.killAgent.mock.calls).toEqual([['a1', { unlessWorking: true }], ['a1', { epoch: 1 }]])
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(failureAt('a1')).toBeNull()
    expect(keyFailures()).toEqual([])
  })

  it('a made copy whose profile re-read fails is not "Duplicate failed" — the re-read failure is only logged', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async (name: string) =>
      name === 'agent.duplicate' ? { agent_id: 'p2', name: 'r(1)', state: 'reserved' } : { agents: [] },
    )
    refreshProfilesMock.mockImplementationOnce(async () => {
      throw new Error('link down')
    })
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText('Duplicate'))
    await flush()
    expect(refreshProfilesMock).toHaveBeenCalledTimes(1)
    expect(failureAt('p1')).toBeNull()
    expect(failureDescription('p1')).toBeNull()
    expect(error).toHaveBeenCalledWith('[refreshProfiles] after agent.duplicate agent=p1', expect.any(Error))
    error.mockRestore()
  })
})

describe('roster marks (agent.rosterSummary — main default Q7)', () => {
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const glyphOf = (id: string) => document.querySelector(`[data-agent-row="${id}"] [data-agent-glyph]`) as HTMLElement
  async function flush(): Promise<void> {
    await act(async () => {
      for (let i = 0; i < 5; i++) await Promise.resolve()
    })
  }
  const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
  const skipped = { kind: 'missing', item: 'team/gone.md', via: [], code: 'not-found', args: {} }
  const row = (id: string, over: Record<string, unknown>) => ({
    agent_id: id, name: id, harness: 'claude', mode: 'Terminal', takes_presets: true, severity: 'none',
    reasons: [], skipped: [], omissions: [], last_refusal: [], ...over,
  })

  it('blocked → ⛔ with the reason in the hover; warning → ⚠; none → the status glyph', async () => {
    clientMock.busCommand.mockImplementation(async () => ({
      agents: [row('p1', { severity: 'blocked', reasons: [reason] }), row('p2', { severity: 'warning', skipped: [skipped] }), row('p3', {})],
    }))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a', 1), profile('p2', 'C:/b', 2), profile('p3', 'C:/c', 3)] })
    render(<AgentList />)
    await flush()

    expect(clientMock.busCommand).toHaveBeenCalledWith('agent.rosterSummary', {})
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expect(glyphOf('p1').style.color).toBe('var(--status-blocked)')
    expect(rowOf('p1').getAttribute('title')).toBe(blockReasonTooltip(reason))
    expect(glyphOf('p2').dataset.agentGlyphShape).toBe('warning')
    expect(glyphOf('p2').querySelector('svg.lucide-triangle-alert')).toBeTruthy()
    expect(glyphOf('p3').dataset.agentGlyphShape).toBe('circle')
  })

  it('the ADR-0173 last failure with a summary none → ⛔ with the last-failure line in the hover', async () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a', 1, null, null, 'SpawnFailed')] })
    render(<AgentList />)
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expect(rowOf('p1').getAttribute('title')).toBe(failureLine('SpawnFailed'))
  })

  it("a start refused for another cause than the summary's: the hover says that cause first, then the summary's block reasons", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async () => ({ agents: [row('p1', { severity: 'blocked', reasons: [reason] })] }))
    // The link is down: the last summary stays, and it knows nothing of this.
    clientMock.spawnProfile.mockImplementationOnce(() => Promise.reject(new Error('daemon not connected')))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
    render(<AgentList />)
    await flush()
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    const line = t('agent.activateFailed', { err: 'Error: daemon not connected' })
    expectRefusedStart('p1', `${line}\n${blockReasonTooltip(reason)}`, line)
    // Also with a summary read after it: that one says nothing of the refusal either.
    act(() => {
      for (const fire of clientMock.listeners.library) fire()
    })
    await flush()
    expectRefusedStart('p1', `${line}\n${blockReasonTooltip(reason)}`, line)
    vi.mocked(console.error).mockRestore()
  })

  describe('the mark of a start refused with block reasons goes once the block is gone', () => {
    const blocked = () => Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [reason] }, null))
    const summary = (over: Record<string, unknown>) => async () => ({ agents: [row('p1', over)] })
    const libraryChanged = async () => {
      act(() => {
        for (const fire of clientMock.listeners.library) fire()
      })
      await flush()
    }
    /** The row `p1`, its start refused with `refuse`, the summary it was drawn with saying `before`. */
    async function refusedRow(refuse: () => Promise<never>, before: Record<string, unknown> = {}) {
      clientMock.busCommand.mockImplementation(summary(before))
      clientMock.spawnProfile.mockImplementationOnce(refuse)
      useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
      render(<AgentList />)
      await flush()
      fireEvent.doubleClick(rowOf('p1'))
      await flush()
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
      expect(failureAt('p1')).toBeNull()
      expect(failureDescription('p1')).not.toBeNull()
      expect(rowOf('p1').getAttribute('title')).not.toBe(t('agent.doubleClickToActivate'))
    }
    beforeEach(() => void vi.spyOn(console, 'error').mockImplementation(() => {}))
    afterEach(() => vi.mocked(console.error).mockRestore())

    it('while the summary still says blocked it stays; the first summary that does not takes the mark and its reason, for good', async () => {
      await refusedRow(blocked)
      clientMock.busCommand.mockImplementation(summary({ severity: 'blocked', reasons: [reason] }))
      await libraryChanged()
      expect(failureDescription('p1')).not.toBeNull()
      // A working-folder block: only the last refusal says it.
      clientMock.busCommand.mockImplementation(summary({ severity: 'blocked', last_refusal: [reason] }))
      await libraryChanged()
      expect(failureDescription('p1')).not.toBeNull()

      clientMock.busCommand.mockImplementation(summary({}))
      await libraryChanged()
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
      expect(failureDescription('p1')).toBeNull()
      expect(rowOf('p1').getAttribute('title')).toBe(t('agent.doubleClickToActivate'))
      expect(clientMock.spawnProfile).toHaveBeenCalledTimes(1)
    })

    // ADR-0583: the daemon ends the refusal's record with `agent.setWorkspace` and sends the profile list.
    it('a changed working folder takes the mark, its hover and its description with the profile list', async () => {
      const gone = {
        kind: 'broken', item: 'working-folder:C:/a', via: [], code: 'working-folder-not-found', args: { cwd: 'C:/a', why: 'missing' },
      }
      await refusedRow(() => Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [gone] }, null)))
      const profileList = async (cwd: string, failure: AgentProfile['last_failure'], over: Record<string, unknown>) => {
        clientMock.busCommand.mockImplementation(summary(over))
        act(() => {
          useAgentStore.setState({ profiles: [profile('p1', cwd, 0, null, null, failure)] })
          for (const fire of clientMock.listeners.profiles) fire()
        })
        await flush()
      }
      await profileList('C:/a', 'Other', { severity: 'blocked', last_refusal: [gone] })
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
      expect(rowOf('p1').getAttribute('title')).toBe(blockReasonTooltip(gone))

      await profileList('C:/b', null, {})
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
      expect(failureDescription('p1')).toBeNull()
      expect(rowOf('p1').getAttribute('title')).toBe(t('agent.doubleClickToActivate'))
    })

    it('an answer whose read began before the refusal does not clear it; the read after it does', async () => {
      const answers: Array<() => void> = []
      clientMock.busCommand.mockImplementation(() => new Promise(resolve => answers.push(() => resolve({ agents: [row('p1', {})] }))))
      clientMock.spawnProfile.mockImplementationOnce(blocked)
      useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
      render(<AgentList />)
      expect(answers).toHaveLength(1)
      fireEvent.doubleClick(rowOf('p1'))
      await flush()
      // The preset is repaired while the first read is still out: one more read waits behind it.
      await libraryChanged()
      expect(answers).toHaveLength(1)

      answers[0]()
      await flush()
      expect(answers).toHaveLength(2)
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
      expect(failureDescription('p1')).not.toBeNull()

      answers[1]()
      await flush()
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
      expect(failureDescription('p1')).toBeNull()
    })

    it('a summary without the agent says nothing about it', async () => {
      await refusedRow(blocked)
      clientMock.busCommand.mockImplementation(async () => ({ agents: [] }))
      await libraryChanged()
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
      expect(failureDescription('p1')).not.toBeNull()
    })

    it.each([
      ['a refusal without block reasons', () => Promise.reject(new LaunchRefusedError('spawn failed', null, null))],
      ['a start that ran and failed', () => Promise.reject(new Error('no conversation to resume'))],
    ])('%s keeps its mark until the next start', async (_what, refuse) => {
      await refusedRow(refuse)
      await libraryChanged()
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
      expect(failureDescription('p1')).not.toBeNull()
    })

    it('a block the summary at hand does not know yet: its reason first; the reasons of a summary asked for after it stand for it', async () => {
      const unsafe = { kind: 'broken', item: 'folder:C:/x', via: [], code: 'folder-unreadable', args: {} }
      await refusedRow(() => Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [unsafe] }, null)), {
        severity: 'blocked', reasons: [reason],
      })
      const line = t('agent.activateFailed', { err: blockReasonText(unsafe) })
      expectRefusedStart('p1', `${blockReasonTooltip(unsafe)}\n${blockReasonTooltip(reason)}`, line)
      await libraryChanged()
      expectRefusedStart('p1', blockReasonTooltip(reason), line)
    })

    it('a row still listed as running says the reason once, whether the summary is older than the refusal or not', async () => {
      await refusedRow(blocked, { severity: 'blocked', reasons: [reason] })
      act(() => useAgentStore.setState({ agents: [agent('p1', 'C:/a')] }))
      const once = [`${blockReasonTooltip(reason)}\nC:\\a`, t('agent.activateFailed', { err: blockReasonText(reason) })] as const
      expectRefusedStart('p1', ...once)
      await libraryChanged()
      expectRefusedStart('p1', ...once)
    })

    // Every action takes its own last failure off the row as it starts.
    const chooseRow = (label: string) => {
      fireEvent.contextMenu(rowOf('p1'))
      fireEvent.click(menuRow(label))
    }
    const refusals: Array<[string, () => Promise<never>, string, string]> = [
      [
        'without block reasons', () => Promise.reject(new Error('daemon not connected')),
        t('agent.activateFailed', { err: 'Error: daemon not connected' }), t('agent.activateFailed', { err: 'Error: daemon not connected' }),
      ],
      ['with block reasons', blocked, blockReasonTooltip(reason), t('agent.activateFailed', { err: blockReasonText(reason) })],
    ]
    const boom = () => Promise.reject(new Error('boom'))
    const err = 'Error: boom'
    // [action, whether the row is listed as running, how it fails, start it, its line]
    const actions: Array<[string, boolean, () => void, () => void, string]> = [
      ['Presets…', false, () => invokeMock.mockImplementation(boom), () => chooseRow('Presets…'), t('agentTree.presetsFailed', { err: 'boom' })],
      ['Show in reference graph', false, () => showInReferenceGraphMock.mockImplementationOnce(boom), () => chooseRow('Show in reference graph'), t('graphLinks.graphFailed', { name: 'a', why: 'boom' })],
      ['Duplicate', false, () => clientMock.busCommand.mockImplementation(async (name: string) => (name === 'agent.duplicate' ? boom() : { agents: [] })), () => chooseRow('Duplicate'), t('agentTree.duplicateFailed', { err: 'boom' })],
      ['Rename', false, () => clientMock.renameProfile.mockImplementationOnce(boom), () => {
        chooseRow('Rename')
        const field = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
        fireEvent.change(field, { target: { value: 'new' } })
        fireEvent.keyDown(field, { key: 'Enter' })
      }, t('agent.renameFailed', { err })],
      ['Delete', false, () => clientMock.deleteProfile.mockImplementationOnce(boom), () => {
        chooseRow('Delete')
        fireEvent.click(screen.getByTestId('agent-delete-confirm'))
      }, t('agent.cancelReservedFailed', { err })],
      ['Move', false, () => clientMock.reparentProfile.mockImplementationOnce(boom), () => {
        mainPointer('finger')
        longPress(rowOf('p1'))
        fireEvent.click(document.querySelector('[data-agent-row-menu-item="moveUnder"]') as HTMLElement)
        fireEvent.click(document.querySelector('[data-move-target="top"]') as HTMLElement, { detail: 0 })
        mainPointer('mouse')
      }, t('agent.reparentFailed', { err })],
      ['Open', true, () => assignAgentMock.mockImplementationOnce(boom), () => chooseRow('Open'), t('agent.openFailed', { err })],
      ['Open by a tap', true, () => assignAgentMock.mockImplementationOnce(boom), () => {
        mainPointer('finger')
        tap(rowOf('p1'), 1000)
        mainPointer('mouse')
      }, t('agent.openFailed', { err })],
      ['Stop', true, () => clientMock.killAgent.mockImplementationOnce(boom), () => chooseRow('Stop'), t('agent.killFailed', { err })],
    ]
    describe.each(refusals)('a start refused %s, then', (_kind, refuse, reasonLines, refusal) => {
      const setUp = async (running: boolean) => {
        await refusedRow(refuse)
        act(() =>
          useAgentStore.setState({ agents: running ? [agent('p1', 'C:/a')] : [], profiles: [profile('p1', 'C:/a', 1), profile('top', 'C:/t', 2)] }),
        )
        return running ? ['C:\\a'] : []
      }

      it.each(actions)('%s that works: ⊘ keeps its reason in the hover and the description', async (_what, running, _fail, start) => {
        const folder = await setUp(running)
        start()
        await flush()
        expectRefusedStart('p1', [reasonLines, ...folder].join('\n'), refusal)
      })

      it.each(actions)('%s that fails: the ⚠ and its failure first, then the reason of ⊘', async (_what, running, fail, start, line) => {
        const folder = await setUp(running)
        fail()
        start()
        await flush()
        expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
        expectFailure('p1', line, { rest: [reasonLines, ...folder], refusal })
      })
    })

    it('with a finger the words at the end are the last action\'s alone, and none once it works', async () => {
      await refusedRow(blocked)
      mainPointer('finger')
      invokeMock.mockImplementation(boom)
      chooseRow('Presets…')
      await flush()
      expect(failureAt('p1')?.textContent).toBe('boom')
      invokeMock.mockImplementation(async () => null)
      chooseRow('Presets…')
      await flush()
      expect(failureAt('p1')).toBeNull()
      expect(rowOf('p1').getAttribute('title')).toBe(blockReasonTooltip(reason))
    })

    it('what another action has put at the row since stays', async () => {
      await refusedRow(blocked)
      clientMock.killAgent.mockImplementationOnce(() => Promise.reject(new Error('no such process')))
      act(() => useAgentStore.setState({ agents: [agent('p1', 'C:/a')] }))
      fireEvent.contextMenu(rowOf('p1'))
      fireEvent.click(screen.getByText('Stop'))
      await flush()
      act(() => useAgentStore.setState({ agents: [] }))
      await libraryChanged()
      expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
      expectFailure('p1', t('agent.killFailed', { err: 'Error: no such process' }))
    })
  })

  it('a profile list update re-reads the summary and the mark follows it', async () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
    render(<AgentList />)
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')

    clientMock.busCommand.mockImplementation(async () => ({ agents: [row('p1', { severity: 'blocked', reasons: [reason] })] }))
    act(() => {
      for (const fire of clientMock.listeners.profiles) fire()
    })
    await flush()
    expect(clientMock.busCommand).toHaveBeenCalledTimes(2)
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
  })

  // ADR-0582: the daemon records no last failure for a block the summary finds, so the summary alone draws the mark.
  it('where nobody pressed start, the mark of a blocked start goes with the first summary after the repair; a recorded last failure would keep it', async () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
    render(<AgentList />)
    await flush()
    const reread = async (listeners: Array<() => void>, over: Record<string, unknown>) => {
      clientMock.busCommand.mockImplementation(async () => ({ agents: [row('p1', over)] }))
      act(() => {
        for (const fire of listeners) fire()
      })
      await flush()
    }
    // The profile list the daemon sends after the refused start.
    await reread(clientMock.listeners.profiles, { severity: 'blocked', reasons: [reason] })
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    // The repair.
    await reread(clientMock.listeners.library, {})
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
    expect(rowOf('p1').getAttribute('title')).toBe(t('agent.doubleClickToActivate'))

    act(() => useAgentStore.setState({ profiles: [profile('p1', 'C:/a', 0, null, null, 'Other')] }))
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
  })

  it('an answer without an agents list is a failed read (logged), not a crash', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async () => undefined)
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
    render(<AgentList />)
    await flush()
    expect(warn).toHaveBeenCalledWith('[agent.rosterSummary] read failed: the answer has no agents list')
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
    warn.mockRestore()
  })

  it('a failed read is logged and the last marks stay', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async () => ({ agents: [row('p1', { severity: 'warning', skipped: [skipped] })] }))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
    render(<AgentList />)
    await flush()
    clientMock.busCommand.mockImplementation(async () => {
      throw new Error('link down')
    })
    act(() => {
      window.dispatchEvent(new Event('focus'))
    })
    await flush()
    expect(warn).toHaveBeenCalledWith('[agent.rosterSummary] read failed: link down')
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('warning')
    warn.mockRestore()
  })

  // ADR-0554
  it("another daemon's rows never carry the marks of the first one, also when its own summary cannot be read", async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async () => ({ agents: [row('p1', { severity: 'warning', skipped: [skipped] })] }))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
    render(<AgentList />)
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('warning')
    clientMock.busCommand.mockImplementation(async () => {
      throw new Error('link down')
    })
    act(() => {
      useAgentStore.getState().daemonReplaced()
      useAgentStore.setState({ agents: [], agentsLoaded: true, profiles: [profile('p1', 'C:/a')], profilesLoaded: true })
    })
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('circle')
    warn.mockRestore()
  })
})

describe('block window on a refused launch (12a hand-over · ADR-0497)', () => {
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const glyphOf = (id: string) => document.querySelector(`[data-agent-row="${id}"] [data-agent-glyph]`) as HTMLElement
  async function flush(): Promise<void> {
    await act(async () => {
      for (let i = 0; i < 6; i++) await Promise.resolve()
    })
  }
  const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }

  it('a refusal with block reasons asks show_launch_blocked with the row rectangle; the row keeps its refusal display', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    vi.spyOn(console, 'info').mockImplementation(() => {})
    const rect = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
      left: 12, top: 34, width: 220, height: 28, x: 12, y: 34, right: 232, bottom: 62, toJSON: () => ({}),
    } as DOMRect)
    invokeMock.mockImplementation(async () => ({ shown: 'NoWindow', reasons: [] }))
    clientMock.spawnProfile.mockImplementationOnce(() =>
      Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [reason] }, null)),
    )
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()

    expect(invokeMock).toHaveBeenCalledWith('show_launch_blocked', { agentId: 'p1', anchor: { x: 12, y: 34, w: 220, h: 28 } })
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expectRefusedStart('p1', blockReasonTooltip(reason), t('agent.activateFailed', { err: blockReasonText(reason) }))
    rect.mockRestore()
    vi.mocked(console.error).mockRestore()
    vi.mocked(console.info).mockRestore()
  })

  it('a refusal without block reasons opens no window', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    clientMock.spawnProfile.mockImplementationOnce(() => Promise.reject(new LaunchRefusedError('spawn failed', null, null)))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    expect(invokeMock).not.toHaveBeenCalledWith('show_launch_blocked', expect.anything())
    vi.mocked(console.error).mockRestore()
  })

  it('a failed window request is logged with its code only; the row keeps its refusal display', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    invokeMock.mockImplementation(async () => {
      throw { code: 'NOT_FOUND', message: 'gone' }
    })
    clientMock.spawnProfile.mockImplementationOnce(() =>
      Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [reason] }, null)),
    )
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.doubleClick(rowOf('p1'))
    await flush()
    expect(warn).toHaveBeenCalledWith('[show_launch_blocked] request failed agent=p1 code=NOT_FOUND')
    expectRefusedStart('p1', blockReasonTooltip(reason), t('agent.activateFailed', { err: blockReasonText(reason) }))
    warn.mockRestore()
    vi.mocked(console.error).mockRestore()
  })
})

describe('agentTree.select on a mounted tree (CP5)', () => {
  const ID1 = '00000000-0000-4000-8000-000000000001'
  const ID2 = '00000000-0000-4000-8000-000000000002'
  const ID3 = '00000000-0000-4000-8000-000000000003'
  const rowOf = (id: string, root: ParentNode = document) => root.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const treeitemOf = (id: string, root: ParentNode = document) => rowOf(id, root).closest('[role="treeitem"]') as HTMLElement
  // jsdom lays nothing out, so every element reports no box; a tree under `[data-hidden-tab]` stands for one in a hidden tab
  //   (`display: none`, ADR-0056), any other for a shown one.
  let rects: ReturnType<typeof vi.spyOn>
  beforeEach(() => {
    rects = vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
      return (this.closest('[data-hidden-tab]') ? [] : [{}]) as unknown as DOMRectList
    })
  })
  afterEach(() => rects.mockRestore())

  it('selects the row and answers selected: true; an unknown agent answers false and changes nothing', () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r', 1), profile(ID2, 'C:/s', 2)] })
    render(<AgentList />)
    let answer: unknown
    act(() => {
      answer = run('agentTree.select', { agent: ID2 })
    })
    expect(answer).toEqual({ selected: true })
    expect(useAgentStore.getState().selectedAgentId).toBe(ID2)
    expect(rowOf(ID2).dataset.selected).toBe('true')
    expect(treeitemOf(ID2).getAttribute('aria-selected')).toBe('true')
    expect(run('agentTree.select', { agent: ID3 })).toEqual({ selected: false })
    expect(useAgentStore.getState().selectedAgentId).toBe(ID2)
  })

  it("a person's call puts the tree's keyboard position on the row — the arrow keys go on from it; an LLM call leaves the focus where it was (ADR-0302)", () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r', 1), profile(ID2, 'C:/s', 2), profile(ID3, 'C:/t', 3)] })
    render(<AgentList />)
    act(() => {
      run('agentTree.select', { agent: ID2 })
    })
    expect(document.activeElement).toBe(document.body)

    act(() => {
      runAsHuman('agentTree.select', { agent: ID2 })
    })
    expect(document.activeElement).toBe(treeitemOf(ID2))
    act(() => {
      fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ArrowDown' })
    })
    expect(document.activeElement).toBe(treeitemOf(ID3))
  })

  // react-arborist selects only a row it shows: a child under a collapsed parent is opened to first, on both paths.
  it('a row under a collapsed parent: the LLM call opens the parent and the row is selected (aria-selected), focus unmoved', () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r', 1), profile(ID2, 'C:/s', 2, null, ID1)] })
    render(<AgentList />)
    fireEvent.click(rowOf(ID1).querySelector('[data-agent-toggle]') as HTMLElement)
    expect(rowOf(ID2)).toBeNull()
    let answer: unknown
    act(() => {
      answer = run('agentTree.select', { agent: ID2 })
    })
    expect(answer).toEqual({ selected: true })
    expect(treeitemOf(ID2).getAttribute('aria-selected')).toBe('true')
    expect(document.activeElement).toBe(document.body)
  })

  it("a row under a collapsed parent: a person's call opens the parent, selects the row and puts the keyboard position on it", () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r', 1), profile(ID2, 'C:/s', 2, null, ID1)] })
    render(<AgentList />)
    fireEvent.click(rowOf(ID1).querySelector('[data-agent-toggle]') as HTMLElement)
    expect(rowOf(ID2)).toBeNull()
    act(() => {
      runAsHuman('agentTree.select', { agent: ID2 })
    })
    expect(treeitemOf(ID2).getAttribute('aria-selected')).toBe('true')
    expect(document.activeElement).toBe(treeitemOf(ID2))
  })

  it('a tree in a hidden tab answers selected: false; with a shown tree mounted too, the shown one is selected', () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r')] })
    const hidden = render(
      <div data-hidden-tab="1">
        <AgentList />
      </div>,
    )
    expect(run('agentTree.select', { agent: ID1 })).toEqual({ selected: false })
    expect(useAgentStore.getState().selectedAgentId).toBeNull()

    const shown = render(<AgentList />)
    act(() => {
      expect(runAsHuman('agentTree.select', { agent: ID1 })).toEqual({ selected: true })
    })
    expect(shown.container.contains(document.activeElement)).toBe(true)
    expect(hidden.container.contains(document.activeElement)).toBe(false)
  })

  it('a name or another non-id is refused INVALID_ARGUMENT, saying it takes the agent id', () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r')] })
    render(<AgentList />)
    let error: unknown
    try {
      run('agentTree.select', { agent: 'reviewer' })
    } catch (e) {
      error = e
    }
    expect(error).toBeInstanceOf(CommandFailure)
    expect((error as CommandFailure).code).toBe('INVALID_ARGUMENT')
    expect((error as CommandFailure).message).toContain('takes the agent id')
  })

  it('after the tree unmounts the command answers selected: false', () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r')] })
    const { unmount } = render(<AgentList />)
    unmount()
    expect(run('agentTree.select', { agent: ID1 })).toEqual({ selected: false })
  })
})

describe('rowPhase / rowGlyphIcon — launch cue and roster mark (pure)', () => {
  it('a launch beats every other phase: shown → starting, quiet → launching', () => {
    expect(rowPhase(true, true, 'shown')).toBe('starting')
    expect(rowPhase(true, true, 'quiet')).toBe('launching')
    expect(rowPhase(true, true, null)).toBe('pending')
  })

  it('the roster mark takes the symbol only when settled — a refusal or a request in flight wins', () => {
    expect(rowGlyphIcon('settled', 'Reserved', null, 'warning').shape).toBe('warning')
    expect(rowGlyphIcon('settled', 'Reserved', null, 'blocked').shape).toBe('blocked')
    expect(rowGlyphIcon('pending', 'Reserved', null, 'warning').shape).toBe('pending')
    expect(rowGlyphColor('settled', 'Reserved', null, 'warning')).toBe('var(--cue-warning)')
    expect(rowGlyphColor('starting', 'Running', null, 'blocked')).toBe('var(--text-muted)')
  })
})

// ── S25 edition-1 polish: the row menu by keyboard, leaf rows, the running row's omission ⚠, a row's failure, Duplicate past its
//   deadline, the working folder in the hover ──────────────────────────────────────────────────────────────────────────────
describe('agent tree polish (S25 edition 1)', () => {
  const ID1 = '00000000-0000-4000-8000-000000000001'
  const ID2 = '00000000-0000-4000-8000-000000000002'
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const treeitemOf = (id: string) => rowOf(id).closest('[role="treeitem"]') as HTMLElement
  const glyphOf = (id: string) => rowOf(id).querySelector('[data-agent-glyph]') as HTMLElement
  const omissionMarkOf = (id: string) => rowOf(id).querySelector('[data-agent-omission-mark]') as HTMLElement | null
  async function flush(): Promise<void> {
    await act(async () => {
      for (let i = 0; i < 6; i++) await Promise.resolve()
    })
  }
  const summaryRow = (id: string, over: Record<string, unknown> = {}) => ({
    agent_id: id, name: id, harness: 'claude', mode: 'Terminal', takes_presets: true, severity: 'none',
    reasons: [], skipped: [], omissions: [], last_refusal: [], ...over,
  })
  const omission = { code: 'codex-terminal-omitted', args: { items: ['team/a.md'] }, line: null, text: 'Notice: left out' }
  const skipped = { kind: 'missing', item: 'team/gone.md', via: [], code: 'not-found', args: {} }
  // jsdom lays nothing out — every tree counts as shown, so a person's `agentTree.select` puts the keyboard on its row.
  let rects: ReturnType<typeof vi.spyOn>
  beforeEach(() => {
    rects = vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(() => [{}] as unknown as DOMRectList)
  })
  afterEach(() => rects.mockRestore())
  const focusRow = (id: string) =>
    act(() => {
      runAsHuman('agentTree.select', { agent: id })
    })

  it('the Menu key on the focused row opens the row menu (menu · menuitem) with the focus inside; Esc puts it back on the row', async () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r')] })
    render(<AgentList />)
    focusRow(ID1)
    expect(document.activeElement).toBe(treeitemOf(ID1))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ContextMenu' })
    const menu = screen.getByRole('menu')
    expect(within(menu).getAllByRole('menuitem').map(rowLabel)).toEqual([
      'Activate (spawn)', 'Presets…', 'Show in reference graph', 'Duplicate', 'Rename', 'Delete',
    ])
    expect(useAgentStore.getState().selectedAgentId).toBe(ID1)
    await waitFor(() => expect(menu.contains(document.activeElement)).toBe(true))
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ArrowDown' })
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(treeitemOf(ID1))
  })

  // ui-rules R34: the item that ends or removes the agent stands apart at the end; only the one that removes it is red.
  it.each([
    [
      'reserved',
      { profiles: [profile(ID1, 'C:/r')] },
      ['Activate (spawn)', '|', 'Presets…', 'Show in reference graph', 'Duplicate', 'Rename', '|', 'Delete (red)'],
    ],
    [
      'running',
      { agents: [agent(ID1, 'C:/r')], profiles: [profile(ID1, 'C:/r')] },
      ['Open', '|', 'Presets…', 'Show in reference graph', 'Duplicate', 'Rename', 'Restart (coming soon)', '|', 'Stop'],
    ],
    // No profile: neither "Presets…" nor "Duplicate" — the group keeps its separator.
    ['running without a profile', { agents: [agent(ID1, 'C:/r')] }, ['Open', '|', 'Show in reference graph', 'Rename', 'Restart (coming soon)', '|', 'Stop']],
  ])('a %s row: its menu in groups, what ends or removes it last', (_name, agents, expected) => {
    useAgentStore.setState(agents)
    render(<AgentList />)
    fireEvent.contextMenu(rowOf(ID1))
    const drawn = [...screen.getByRole('menu').querySelectorAll<HTMLElement>('[role="separator"], [role="menuitem"]')]
    expect(drawn.map(el => (el.getAttribute('role') === 'separator' ? '|' : `${rowLabel(el)}${el.dataset.danger === undefined ? '' : ' (red)'}`))).toEqual(expected)
  })

  it('a running row keeps its omission ⚠ while a request on it is in flight (ADR-0503 d1 — always while running)', async () => {
    let release = () => {}
    clientMock.busCommand.mockImplementation(async (name: string) => {
      if (name === 'agent.duplicate') {
        return new Promise(resolve => {
          release = () => resolve({ agent_id: 'p2', name: 'w(1)', state: 'reserved' })
        })
      }
      return { agents: [summaryRow('a1', { harness: 'codex', severity: 'warning', omissions: [omission] })] }
    })
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')], profiles: [profile('a1', 'C:/w')] })
    render(<AgentList />)
    await flush()
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Duplicate'))
    await flush()
    expect(glyphOf('a1').dataset.agentGlyphShape).toBe('pending')
    expect(omissionMarkOf('a1')?.getAttribute('aria-label')).toBe(launchNoticeText(omission))
    act(() => release())
    await flush()
    expect(omissionMarkOf('a1')).not.toBeNull()
  })

  it('the keyboard menu opens under the focused row, not over it', () => {
    const rect = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
      left: 12, top: 34, width: 220, height: 28, x: 12, y: 34, right: 232, bottom: 62, toJSON: () => ({}),
    } as DOMRect)
    useAgentStore.setState({ agents: [agent(ID1, 'C:/w')] })
    render(<AgentList />)
    focusRow(ID1)
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ContextMenu' })
    expect(parseFloat(screen.getByRole('menu').style.top)).toBeGreaterThanOrEqual(62)
    rect.mockRestore()
  })

  it('the keyboard menu of a row with no room below opens above the row, clear of it', () => {
    const bottom = window.innerHeight
    const rect = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return new DOMRect(12, bottom - 30, 220, 24)
    })
    useAgentStore.setState({ agents: [agent(ID1, 'C:/w')] })
    render(<AgentList />)
    focusRow(ID1)
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'F10', shiftKey: true })
    const menu = screen.getByRole('menu')
    expect(parseFloat(menu.style.top) + 100).toBeLessThanOrEqual(bottom - 30)
    expect(parseFloat(menu.style.left)).toBe(12)
    rect.mockRestore()
  })

  it('Shift+F10 opens it too; F10 alone does not', () => {
    useAgentStore.setState({ agents: [agent(ID1, 'C:/w')] })
    render(<AgentList />)
    focusRow(ID1)
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'F10' })
    expect(screen.queryByRole('menu')).toBeNull()
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'F10', shiftKey: true })
    expect(within(screen.getByRole('menu')).getByText('Stop')).toBeTruthy()
  })

  it('Enter on a focused menu row runs it — the keyboard reaches the actions the mouse does', async () => {
    useAgentStore.setState({ agents: [agent(ID1, 'C:/w')] })
    render(<AgentList />)
    focusRow(ID1)
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ContextMenu' })
    const stop = within(screen.getByRole('menu')).getByText('Stop')
    act(() => stop.focus())
    fireEvent.keyDown(stop, { key: 'Enter' })
    expect(clientMock.killAgent).toHaveBeenCalledWith(ID1, { unlessWorking: true })
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('a row without children carries no aria-expanded; a parent row does', () => {
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r', 1), profile(ID2, 'C:/s', 2, null, ID1)] })
    render(<AgentList />)
    expect(treeitemOf(ID1).getAttribute('aria-expanded')).toBe('true')
    expect(treeitemOf(ID2).hasAttribute('aria-expanded')).toBe(false)
  })

  it("ADR-0503 d1: a running row with omissions shows ⚠ after its status glyph, named by the omission lines; a running row's skipped rows stay hover-only", async () => {
    clientMock.busCommand.mockImplementation(async () => ({
      agents: [
        summaryRow('a1', { harness: 'codex', severity: 'warning', omissions: [omission] }),
        summaryRow('a2', { severity: 'warning', skipped: [skipped] }),
      ],
    }))
    useAgentStore.setState({ agents: [agent('a1', 'C:/w'), agent('a2', 'C:/x')] })
    render(<AgentList />)
    await flush()

    expect(glyphOf('a1').dataset.agentGlyphShape).toBe('filled-circle')
    const mark = omissionMarkOf('a1') as HTMLElement
    expect(glyphOf('a1').nextElementSibling).toBe(mark)
    expect(mark.getAttribute('role')).toBe('img')
    expect(mark.getAttribute('aria-label')).toBe(launchNoticeText(omission))
    expect(mark.querySelector('svg.lucide-triangle-alert')).toBeTruthy()

    expect(glyphOf('a2').dataset.agentGlyphShape).toBe('filled-circle')
    expect(omissionMarkOf('a2')).toBeNull()
    expect(rowOf('a2').getAttribute('title')).toBe(`C:\\x\n${t('presetEditor.skippedLine', { reason: blockReasonText(skipped) })}`)
  })

  it('a row that is not up keeps one symbol: its omissions take the status glyph place as ⚠, with no second mark', async () => {
    clientMock.busCommand.mockImplementation(async () => ({
      agents: [summaryRow('p1', { harness: 'codex', severity: 'warning', omissions: [omission] })],
    }))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('warning')
    expect(omissionMarkOf('p1')).toBeNull()
  })

  it("a shell wrapper's failure: the tooltip and the treeitem's description are the full line, a finger's words the cause without the [command] tag", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    const view = render(<AgentList />)
    expect(treeitemOf('a1').hasAttribute('aria-describedby')).toBe(false)
    showInReferenceGraphMock.mockRejectedValueOnce(new Error('[referenceGraph.show] no window could be read'))
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Show in reference graph'))
    await flush()
    expectFailure('a1', t('graphLinks.graphFailed', { name: 'w', why: '[referenceGraph.show] no window could be read' }), { rest: ['C:\\w'] })
    expect(wordsForFinger('a1', view)).toBe('no window could be read')
    vi.mocked(console.error).mockRestore()
  })

  it("a typed refusal's code never leads a finger's words (CommandFailure); a no-empty-area refusal writes its translated line (ADR-0503 d7)", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    useAgentStore.setState({ agents: [agent('a1', 'C:/w')] })
    const view = render(<AgentList />)
    showInReferenceGraphMock.mockRejectedValueOnce(new CommandFailure('NOT_FOUND', 'NOT_FOUND: no agent a1'))
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Show in reference graph'))
    await flush()
    expectFailure('a1', t('graphLinks.graphFailed', { name: 'w', why: 'NOT_FOUND: no agent a1' }), { rest: ['C:\\w'] })
    expect(wordsForFinger('a1', view)).toBe('no agent a1')

    showInReferenceGraphMock.mockRejectedValueOnce(new CommandFailure('CONFLICT', 'no empty area', { reason: 'no-empty-slot' }))
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Show in reference graph'))
    await flush()
    expectFailure('a1', t('graphLinks.noEmptySlot'), { rest: ['C:\\w'] })
    expect(wordsForFinger('a1', view)).toBe(t('graphLinks.noEmptySlot'))
    vi.mocked(console.error).mockRestore()
  })

  it('a refusal with no cause gives a finger its whole line, not an empty span', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    invokeMock.mockImplementation(async () => {
      throw { code: 'CONFLICT', message: '' }
    })
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    const view = render(<AgentList />)
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText('Presets…'))
    await flush()
    expectFailure('p1', t('agentTree.presetsFailed', { err: 'CONFLICT: ' }))
    expect(wordsForFinger('p1', view)).toBe(t('agentTree.presetsFailed', { err: 'CONFLICT: ' }))
    vi.mocked(console.error).mockRestore()
  })

  it.each([
    ['answered TIMEOUT', new BusCommandError({ code: 'TIMEOUT', message: 'no outcome came back before the deadline' })],
    ['whose connection dropped after the send', new OutcomeUnknownError('connection lost')],
    ['past its deadline', new CommandDeadlineError('agent.duplicate', 10_000)],
  ])('Duplicate %s says it may still finish and re-reads the profile list', async (_name, noAnswer) => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async (name: string) => {
      if (name === 'agent.duplicate') throw noAnswer
      return { agents: [] }
    })
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText('Duplicate'))
    await flush()
    expectFailure('p1', 'Duplicate may still finish — check the tree.')
    expect(refreshProfilesMock).toHaveBeenCalledTimes(1)
    vi.mocked(console.error).mockRestore()
  })

  it("a running row's hover shows its working folder with the OS's separators (display only)", () => {
    useAgentStore.setState({ agents: [agent('a1', 'I:/work/qa')] })
    render(<AgentList />)
    expect(rowOf('a1').getAttribute('title')).toBe('I:\\work\\qa')
  })

  it("a running row's hover keeps its working folder line and adds its mark lines (a codex terminal's omissions)", async () => {
    clientMock.busCommand.mockImplementation(async () => ({
      agents: [summaryRow('a1', { harness: 'codex', severity: 'warning', omissions: [omission] })],
    }))
    useAgentStore.setState({ agents: [agent('a1', 'I:/work/qa')] })
    render(<AgentList />)
    await flush()
    expect(omissionMarkOf('a1')).not.toBeNull()
    expect(rowOf('a1').getAttribute('title')).toBe(`I:\\work\\qa\n${launchNoticeText(omission)}`)
  })

  it("a blocked launch says its reasons in this page's words, never the daemon's text: two lines in the tooltip, the block window's in the description, the cause first for a finger", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    vi.spyOn(console, 'info').mockImplementation(() => {})
    invokeMock.mockImplementation(async () => ({ shown: 'NoWindow', reasons: [] }))
    const reason = { kind: 'broken', item: 'working-folder:C:/w/a&b', via: [], code: 'codex-working-folder-unsafe', args: {} }
    clientMock.spawnProfile.mockImplementationOnce(() =>
      Promise.reject(
        new LaunchRefusedError(
          'launch blocked: error working-folder:C:/w/a&b (codex-working-folder-unsafe)',
          { reasons: [reason] },
          null,
        ),
      ),
    )
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r')] })
    const view = render(<AgentList />)
    fireEvent.doubleClick(rowOf(ID1))
    await flush()
    expectRefusedStart(
      ID1,
      'Codex terminal mode cannot start in this working folder\nC:\\w\\a&b',
      t('agent.activateFailed', { err: blockReasonText(reason) }),
    )
    expect(wordsForFinger(ID1, view)).toBe(
      t('agentTree.blockReasonCauseFirst', {
        reason: t('launch.codexWorkingFolderUnsafe'),
        subject: t('launch.subjectWorkingFolder', { path: 'C:\\w\\a&b' }),
      }),
    )
    expect(rowOf(ID1).outerHTML).not.toContain('codex-working-folder-unsafe')
    vi.mocked(console.error).mockRestore()
    vi.mocked(console.info).mockRestore()
  })

  // ADR-0583
  it.each([
    ['en', 'folder not found — working folder C:\\w\\gone', 'Folder not found\nC:\\w\\gone'],
    ['ko', '폴더를 찾을 수 없음 — 작업 폴더 C:\\w\\gone', '폴더를 찾을 수 없음\nC:\\w\\gone'], // hangul-ok
  ] as const)('a missing working folder (%s): ⊘ alone, and the hover says it once in two lines, from the summary, the refusal or both', async (language, forFinger, hover) => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    vi.spyOn(console, 'info').mockImplementation(() => {})
    setLanguage(language)
    try {
      const reason = {
        kind: 'broken', item: 'working-folder:C:/w/gone', via: [], code: 'working-folder-not-found', args: { cwd: 'C:/w/gone', why: 'missing' },
      }
      // A start another agent asked for: this page got no reply, only the summary that kept the row.
      clientMock.busCommand.mockImplementation(async () => ({
        agents: [summaryRow(ID1, { severity: 'blocked', last_refusal: [reason] })],
      }))
      useAgentStore.setState({ profiles: [{ ...profile(ID1, 'C:/w/gone'), last_failure: 'Other' }] })
      const view = render(<AgentList />)
      await flush()
      expect(rowOf(ID1).getAttribute('title')).toBe(hover)
      expect(failureAt(ID1)).toBeNull()

      invokeMock.mockImplementation(async () => ({ shown: 'NoWindow', reasons: [] }))
      clientMock.spawnProfile.mockImplementationOnce(() =>
        Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [reason] }, null)),
      )
      fireEvent.doubleClick(rowOf(ID1))
      await flush()
      const line = t('agent.activateFailed', { err: blockReasonText(reason) })
      expectRefusedStart(ID1, hover, line)
      expect(wordsForFinger(ID1, view)).toBe(forFinger)

      // The refusal alone: this page's summary does not say it yet.
      view.unmount()
      clientMock.busCommand.mockImplementation(async () => ({ agents: [] }))
      clientMock.spawnProfile.mockImplementationOnce(() =>
        Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [reason] }, null)),
      )
      render(<AgentList />)
      await flush()
      fireEvent.doubleClick(rowOf(ID1))
      await flush()
      expectRefusedStart(ID1, hover, line)
    } finally {
      setLanguage('en')
      vi.mocked(console.error).mockRestore()
      vi.mocked(console.info).mockRestore()
    }
  })

  it("a failed action on a running row: its ⚠ at the end beside the omission ⚠, and the hover says the failure, then the working folder and the mark lines", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    clientMock.busCommand.mockImplementation(async () => ({
      agents: [summaryRow('a1', { harness: 'codex', severity: 'warning', omissions: [omission] })],
    }))
    useAgentStore.setState({ agents: [agent('a1', 'I:/work/qa')] })
    render(<AgentList />)
    await flush()
    showInReferenceGraphMock.mockRejectedValueOnce(new CommandFailure('CONFLICT', 'no empty area', { reason: 'no-empty-slot' }))
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Show in reference graph'))
    await flush()
    expectFailure('a1', t('graphLinks.noEmptySlot'), { rest: ['I:\\work\\qa', launchNoticeText(omission)] })
    expect(glyphOf('a1').dataset.agentGlyphShape).toBe('filled-circle')
    expect(glyphOf('a1').nextElementSibling).toBe(omissionMarkOf('a1'))
    expect(rowOf('a1').lastElementChild).toBe(failureAt('a1'))
    expect(failureAt('a1')?.style.flexShrink).toBe('0')
    expect(failureAt('a1')?.style.color).toBe('var(--cue-warning)')
    vi.mocked(console.error).mockRestore()
  })

  it('a failed rename on a row that a launch block marks: ⊘ and ⚠, and the hover says both, the rename first', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    clientMock.busCommand.mockImplementation(async () => ({ agents: [summaryRow('p1', { severity: 'blocked', reasons: [reason] })] }))
    clientMock.renameProfile.mockRejectedValueOnce(new Error('name taken'))
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    const view = render(<AgentList />)
    await flush()
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(screen.getByText(t('agent.rowRename')))
    const input = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
    fireEvent.change(input, { target: { value: 'new name' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    await flush()
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expectFailure('p1', t('agent.renameFailed', { err: 'Error: name taken' }), { rest: ['The preset includes itself', 'team/p.yaml'] })
    expect(wordsForFinger('p1', view)).toBe('name taken')
    vi.mocked(console.error).mockRestore()
  })

  it('a block with two reasons: the hover says each in two lines; the description joins the full lines; a finger gets each reason before its subject, separated', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    vi.spyOn(console, 'info').mockImplementation(() => {})
    invokeMock.mockImplementation(async () => ({ shown: 'NoWindow', reasons: [] }))
    const cycle = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    const unsafe = { kind: 'broken', item: 'working-folder:C:/w/a&b', via: [], code: 'codex-working-folder-unsafe', args: {} }
    clientMock.spawnProfile.mockImplementationOnce(() =>
      Promise.reject(new LaunchRefusedError('launch blocked', { reasons: [cycle, unsafe] }, null)),
    )
    useAgentStore.setState({ profiles: [profile(ID1, 'C:/r')] })
    const view = render(<AgentList />)
    fireEvent.doubleClick(rowOf(ID1))
    await flush()
    const sep = t('agentTree.blockReasonSeparator')
    expect(sep.trim()).not.toBe('')
    const words = wordsForFinger(ID1, view)
    expect(words).toBe(
      t('agentTree.blockReasonCauseFirst', { reason: t('launch.presetCycle'), subject: 'team/p.yaml' }) +
        sep +
        t('agentTree.blockReasonCauseFirst', {
          reason: t('launch.codexWorkingFolderUnsafe'),
          subject: t('launch.subjectWorkingFolder', { path: 'C:\\w\\a&b' }),
        }),
    )
    expect(words?.startsWith(t('launch.presetCycle'))).toBe(true)
    expectRefusedStart(
      ID1,
      'The preset includes itself\nteam/p.yaml\nCodex terminal mode cannot start in this working folder\nC:\\w\\a&b',
      t('agent.activateFailed', { err: blockReasonText(cycle) + sep + blockReasonText(unsafe) }),
    )
    vi.mocked(console.error).mockRestore()
    vi.mocked(console.info).mockRestore()
  })

  it("an exited row with a last failure: ⛔, and its hover is the working folder, then the last-failure line", () => {
    useAgentStore.setState({
      agents: [agent('a1', 'I:/work/qa', { type: 'Exited', code: 1 })],
      profiles: [profile('a1', 'I:/work/qa', 0, null, null, 'SpawnFailed')],
    })
    render(<AgentList />)
    expect(glyphOf('a1').dataset.agentGlyphShape).toBe('blocked')
    expect(rowOf('a1').getAttribute('title')).toBe(`I:\\work\\qa\n${failureLine('SpawnFailed')}`)
  })
})

// ── ADR-0475: a preparing agent and a runtime failure in the tree ─────────────────────────
describe('Preparing glyph and the runtime failure line (ADR-0475)', () => {
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const glyphOf = (id: string) =>
    document.querySelector(`[data-agent-row="${id}"] [data-agent-glyph]`) as HTMLElement
  const preparing: AgentInfo['status'] = { type: 'Preparing', runtime: { plugin: 'claude', adapter: 'claude-agent-acp' } }

  it('Preparing → the spoke figure under its own token, muted, and never swapped for the failure mark (it is on its way up)', () => {
    const g = statusGlyphIcon('Preparing')
    expect(g.Icon).toBe(Loader)
    expect(g.shape).toBe('preparing')
    expect(statusGlyphColor('Preparing')).toBe('var(--text-muted)')
    // A retry after a runtime failure is Preparing while the old record still stands — the record is not the current fact.
    expect(statusGlyphIcon('Preparing', 'RuntimeFailed').shape).toBe('preparing')
    expect(statusGlyphColor('Preparing', 'RuntimeFailed')).toBe('var(--text-muted)')
  })

  it('a preparing row spins its glyph and its menu stops it (any listed id is a running node)', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/w', preparing)], profiles: [profile('a1', 'C:/w')] })
    render(<AgentList />)
    expect(glyphOf('a1').dataset.agentGlyphShape).toBe('preparing')
    expect(glyphOf('a1').classList.contains('engram-glyph-spin')).toBe(true)
    fireEvent.contextMenu(rowOf('a1'))
    fireEvent.click(screen.getByText('Stop'))
    expect(clientMock.killAgent).toHaveBeenCalledWith('a1', { unlessWorking: true })
  })

  it('a reserved node whose launch failed preparing shows the reason text in its hover line', () => {
    useAgentStore.setState({
      profiles: [{ ...profile('p1', 'C:/r', 0, null, null, 'RuntimeFailed'), last_failure_reason: 'download failed:\nconnection reset' }],
    })
    render(<AgentList />)
    expect(glyphOf('p1').dataset.agentGlyphShape).toBe('blocked')
    expect(rowOf('p1').getAttribute('title')).toBe(
      t('agent.failureLineDetail', {
        reason: t('agent.failureRuntime'),
        detail: 'download failed: connection reset',
      }),
    )
  })
})

// ADR-0550 · ui-rules R40
describe("the other PCs' agents", () => {
  type TestPc = ListedPc & PeerAgentsPc
  const pc = (name: string, over: Partial<TestPc> = {}): TestPc => ({ id: name, name, online: 'online', agents: [], omitted: 0, ...over })
  const list = (...pcs: TestPc[]) => usePeerStore.setState({ listedPcs: pcs, agentsByPc: new Map(pcs.map(one => [one.id, one])) })
  const builder = { id: 'r1', name: 'builder', state: 'live' }
  const tester = { id: 'r2', name: 'tester', state: 'sleeping' }
  const items = () => screen.getAllByRole('treeitem')
  const item = (text: string) => items().find(el => el.textContent?.includes(text)) as HTMLElement
  const inRow = (text: string) => item(text).firstElementChild as HTMLElement
  let writeText: ReturnType<typeof vi.fn<(text: string) => Promise<void>>>

  beforeEach(() => {
    writeText = vi.fn(async () => undefined)
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator) as Navigator, { clipboard: { writeText } }))
    useAgentStore.setState({ agents: [agent('a1', 'C:/w/mine')], profiles: [profile('a1', 'C:/w/mine')] })
  })
  afterEach(() => {
    vi.unstubAllGlobals()
    list()
  })

  it('no other PC listed → no group row; the agents are the top level', () => {
    render(<AgentList />)
    expect(items()).toHaveLength(1)
    expect(items()[0].getAttribute('aria-level')).toBe('1')
    expect(screen.queryByText('This PC')).toBeNull()
  })

  it("this PC's group first, then each listed PC with its agents and the count left out; a PC taken off goes, and the last one takes the groups with it", () => {
    list(pc('office', { agents: [builder, tester], omitted: 12 }), pc('home'))
    render(<AgentList />)
    const read = () => items().map(el => [el.getAttribute('aria-level'), (el.textContent ?? '').replace(/[▾▸]/g, '')])
    expect(read()).toEqual([
      ['1', 'This PC'],
      ['2', 'mine'],
      ['1', 'office'],
      ['2', 'builder'],
      ['2', 'tester'],
      ['2', '12 more'],
      ['1', 'home'],
    ])
    expect(within(item('builder')).getByRole('img').getAttribute('aria-label')).toBe('Running')
    expect(within(item('tester')).getByRole('img').getAttribute('aria-label')).toBe('Reserved')

    act(() => list(pc('home')))
    expect(read()).toEqual([['1', 'This PC'], ['2', 'mine'], ['1', 'home']])
    act(() => list())
    expect(read()).toEqual([['1', 'mine']])
  })

  it('on a phone the first group has the name of the PC it uses', () => {
    usePhoneLinkStore.setState({ link: phoneState({ pc: thePc({ name: 'desk' }) }) })
    list(pc('home'))
    render(<AgentList />)
    expect(inRow('desk').dataset.pcRow).toBe('pc:this')
    expect(inRow('desk').title).toBe('desk')
    expect(screen.queryByText('This PC')).toBeNull()
    act(() => usePhoneLinkStore.setState({ link: null }))
    expect(screen.queryByText('This PC')).not.toBeNull()
  })

  it('the agents keep the indent they have without groups', () => {
    const { unmount } = render(<AgentList />)
    const alone = (document.querySelector('[data-agent-row="a1"]') as HTMLElement).style.paddingLeft
    unmount()
    list(pc('office', { agents: [builder] }))
    render(<AgentList />)
    expect((document.querySelector('[data-agent-row="a1"]') as HTMLElement).style.paddingLeft).toBe(alone)
    expect(inRow('builder').style.paddingLeft).toBe(alone)
  })

  it('a PC that is not connected stays, dimmed, with its state in words and its last list; a connected one says nothing', () => {
    list(pc('home', { online: 'offline', agents: [builder] }), pc('office'))
    render(<AgentList />)
    expect(item('home').textContent).toContain('Disconnected')
    const dims = (text: string, name: string) => (within(item(text)).getByText(name) as HTMLElement).style.opacity
    expect(dims('home', 'home')).toBe('var(--row-dimmed-opacity)')
    expect(dims('builder', 'builder')).toBe('var(--row-dimmed-opacity)')
    // Whether it runs there now is not known.
    expect(within(item('builder')).getByRole('img').style.color).toBe('var(--text-muted)')
    expect(item('office').textContent).toBe('office')
    expect(dims('office', 'office')).toBe('')

    act(() => list(pc('home', { online: 'refused' })))
    expect(item('home').textContent).toContain('Waiting to be added')
    expect(inRow('home').title).toBe('home · Connects once home has added this PC too')
    act(() => list(pc('home', { online: 'someday' })))
    expect(item('home').textContent).toContain('someday')
  })

  it("F2 and Del do nothing on a PC, on another PC's agent and on \"N more\"", () => {
    list(pc('office', { agents: [tester], omitted: 12 }))
    render(<AgentList />)
    for (const text of ['This PC', 'tester', '12 more']) {
      act(() => item(text).focus())
      // A PC's row folds by a press on what it holds, not on itself.
      fireEvent.click(item(text))
      expect(document.activeElement).toBe(item(text))
      for (const key of ['F2', 'Delete']) fireEvent.keyDown(item(text), { key })
      expect(document.querySelector('[data-agent-rename-input]')).toBeNull()
      expect(screen.queryByRole('alertdialog')).toBeNull()
    }
    act(() => item('mine').focus())
    fireEvent.click(item('mine'))
    fireEvent.keyDown(item('mine'), { key: 'F2' })
    expect(document.querySelector('[data-agent-rename-input]')).not.toBeNull()
  })

  it("another PC's agent: a press selects it, a double press starts nothing, and its menu only copies its mail address", async () => {
    list(pc('office', { agents: [tester] }))
    render(<AgentList />)
    fireEvent.click(inRow('tester'))
    expect(inRow('tester').dataset.selected).toBe('true')
    expect(document.querySelector('[data-agent-row="a1"]')?.getAttribute('data-selected')).toBe('false')
    fireEvent.doubleClick(inRow('tester'))
    expect(clientMock.spawnProfile).not.toHaveBeenCalled()

    fireEvent.contextMenu(inRow('tester'))
    const rows = within(screen.getByRole('menu')).getAllByRole('menuitem')
    expect(rows.map(row => row.textContent)).toEqual(['Copy mail address'])
    fireEvent.click(rows[0])
    await act(async () => {})
    expect(writeText).toHaveBeenCalledWith('tester@office')
    expect(inRow('tester').querySelector('[data-agent-row-error]')).toBeNull()
  })

  it('a copy that fails: the ⚠ at the row, the reason before the mail address in its hover, and for the keyboard; in words for a finger', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    writeText.mockRejectedValueOnce(new Error('denied'))
    list(pc('office', { agents: [tester] }))
    const view = render(<AgentList />)
    fireEvent.contextMenu(inRow('tester'))
    fireEvent.click(screen.getByRole('menuitem', { name: 'Copy mail address' }))
    await act(async () => {})
    const id = inRow('tester').dataset.remoteAgentRow as string
    expectFailure(id, 'Could not copy the mail address.', { rest: ['tester@office'] })
    expect(drawnWords(id)).toBe('tester')
    expect(wordsForFinger(id, view)).toBe('Could not copy the mail address.')
    vi.mocked(console.warn).mockRestore()
  })

  it('its open menu goes when its row goes', () => {
    list(pc('office', { agents: [tester] }))
    render(<AgentList />)
    fireEvent.contextMenu(inRow('tester'))
    expect(screen.getByRole('menu')).toBeTruthy()
    act(() => list(pc('office')))
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('who is listed, the name and the state are the peer state\'s, also while the rows are behind it', () => {
    list(pc('p1', { name: 'office', agents: [tester] }), pc('p2', { name: 'home', agents: [builder] }))
    render(<AgentList />)
    act(() => usePeerStore.getState().receive({ state: 'ready', pcs: [{ id: 'p1', name: 'desk', online: 'offline' }] } as unknown as PeerState))
    expect(item('home')).toBeUndefined()
    expect(item('builder')).toBeUndefined()
    expect(item('desk').textContent).toContain('Disconnected')
    expect(inRow('tester').title).toBe('tester@desk')
  })

  it('a press on a PC or on "N more" selects nothing: what is announced as selected stays the row painted so', () => {
    list(pc('office', { agents: [tester], omitted: 3 }))
    render(<AgentList />)
    const announced = () => items().filter(el => el.getAttribute('aria-selected') === 'true')
    fireEvent.click(inRow('tester'))
    expect(announced()).toEqual([item('tester')])
    fireEvent.click(inRow('3 more'))
    expect(announced()).toEqual([item('tester')])
    fireEvent.click(inRow('This PC'))
    expect(announced()).toEqual([item('tester')])
    expect(inRow('tester').dataset.selected).toBe('true')
  })

  it("a PC's row opens and closes its group; a right click there goes to the pane's menu", () => {
    list(pc('office', { agents: [tester] }))
    const outer = vi.fn()
    render(
      <div onContextMenu={outer}>
        <AgentList />
      </div>,
    )
    expect(item('office').getAttribute('aria-expanded')).toBe('true')
    fireEvent.click(inRow('office'))
    expect(item('tester')).toBeUndefined()
    expect(item('office').getAttribute('aria-expanded')).toBe('false')
    fireEvent.click(inRow('office'))
    expect(item('tester')).toBeTruthy()

    fireEvent.contextMenu(inRow('office'))
    expect(outer).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it("with no agent of its own this PC still shows the others' groups", () => {
    useAgentStore.setState({ agents: [], profiles: [] })
    list(pc('office', { agents: [builder] }))
    render(<AgentList />)
    expect(items().map(el => el.textContent)).toEqual(['This PC', '▾office', 'builder'])
  })
})

// ADR-0550 decision 1: until the create is answered nobody knows whether its agent runs, so its row waits as a double-clicked one does.
describe('a created agent whose start is not answered yet', () => {
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const glyphOf = (id: string) => rowOf(id).querySelector('[data-agent-glyph]') as HTMLElement
  let started!: () => void
  let refused!: (e: unknown) => void
  let answered!: Promise<unknown>
  /** The daemon lists the agent as running before the create is answered. */
  const appears = () => act(() => useAgentStore.setState({ agents: [agent('made', 'C:/w/new')] }))
  beforeEach(() => {
    vi.useFakeTimers()
    // Another daemon for every test: its agent is another one, though its id is the same here.
    const { agents, agentsLoaded, profiles, profilesLoaded, daemonReplaced } = useAgentStore.getState()
    daemonReplaced()
    useAgentStore.setState({ agents, agentsLoaded, profiles, profilesLoaded })
    answered = announceCreate(
      newCreate('C:\\w\\new'),
      new Promise<{ agent: { id: string } }>((resolve, reject) => {
        started = () => resolve({ agent: { id: 'made' } })
        refused = reject
      }),
    ).catch((e: unknown) => e)
  })
  afterEach(async () => {
    started()
    await answered
    vi.useRealTimers()
  })

  it('the row is never green before the answer: the look of a stopped one, then "Starting…", then what the lists say', async () => {
    render(<AgentList />)
    appears()
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('circle')
    expect(glyphOf('made').style.color).not.toBe('var(--status-running)')
    act(() => void vi.advanceTimersByTime(LAUNCH_CUE_DELAY_MS - 1))
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('circle')
    act(() => void vi.advanceTimersByTime(1))
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('starting')
    expect(rowOf('made').querySelector('[data-agent-cue]')?.textContent).toBe('Starting…')
    // T-383: symbol, name, word. jsdom lays nothing out, so what decides the cut is held as declared: the name as wide as it is, the word only what is left.
    const [name, word] = ['[data-agent-name]', '[data-agent-cue]'].map(part => rowOf('made').querySelector<HTMLElement>(part)!)
    expect(glyphOf('made').compareDocumentPosition(name) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0)
    expect(name.nextElementSibling).toBe(word)
    const flex = ({ style }: HTMLElement) => [style.flexGrow, style.flexShrink, style.flexBasis]
    expect(flex(name)).toEqual(['0', '1', 'auto'])
    expect(flex(word).slice(0, 2)).toEqual(['1', '1'])
    expect(parseInt(flex(word)[2], 10)).toBe(0)
    expect([word.style.minWidth, word.style.overflow, word.style.textOverflow, word.style.whiteSpace]).toEqual([expect.stringMatching(/^0/), 'hidden', 'ellipsis', 'nowrap'])
    expect(word.style.color).toBe('var(--text-muted)')
    // The start is in flight, as after a double click: a second one is not sent.
    act(() => useAgentStore.setState({ agents: [], profiles: [profile('made', 'C:/w/new')] }))
    fireEvent.doubleClick(rowOf('made'))
    expect(clientMock.spawnProfile).not.toHaveBeenCalled()

    appears()
    await act(async () => (started(), await answered))
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('filled-circle')
    expect(glyphOf('made').style.color).toBe('var(--status-running)')
    expect(rowOf('made').querySelector('[data-agent-cue]')).toBeNull()
  })

  it('an answer inside the cue delay shows no cue and leaves no timer', async () => {
    render(<AgentList />)
    const timers = vi.getTimerCount()
    appears()
    expect(vi.getTimerCount()).toBe(timers + 1)
    await act(async () => (started(), await answered))
    expect(vi.getTimerCount()).toBe(timers)
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('filled-circle')
  })

  // The app ends the wait before it reports the refusal; the other order is made here, as it is the only way to a refused start without ⊘.
  it('a refusal while the row still waits: the ⚠ where the row does not draw ⊘, nothing beside "Starting…", ⊘ alone once it is answered', async () => {
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    vi.spyOn(console, 'info').mockImplementation(() => {})
    render(<AgentList />)
    appears()
    act(() => void reportRefusedCreate('made', new LaunchRefusedError('launch refused', { reasons: [reason] }, 'made')))
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('circle')
    expect(failureAt('made')?.getAttribute('aria-label')).toBe(t('agent.activateFailed', { err: blockReasonText(reason) }))
    expect(rowOf('made').getAttribute('title')).toBe(blockReasonTooltip(reason))

    act(() => void vi.advanceTimersByTime(LAUNCH_CUE_DELAY_MS))
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('starting')
    expect(failureAt('made')).toBeNull()
    expect(rowOf('made').getAttribute('title')).toBe('Starting…')

    await act(async () => (refused(new Error('down')), await answered))
    // Still listed as running: the refusal, then the working folder.
    expectRefusedStart('made', `${blockReasonTooltip(reason)}\nC:\\w\\new`, t('agent.activateFailed', { err: blockReasonText(reason) }))
    vi.mocked(console.info).mockRestore()
  })

  // T-383 beside ui-rules R50: jsdom lays nothing out, so what may be cut is held as declared.
  it('with a finger the name, "Starting…" and the words of a failure stand in one row, each cut to what is left', () => {
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    vi.spyOn(console, 'info').mockImplementation(() => {})
    mainPointer('finger')
    render(<AgentList />)
    appears()
    act(() => void reportRefusedCreate('made', new LaunchRefusedError('launch refused', { reasons: [reason] }, 'made')))
    act(() => void vi.advanceTimersByTime(LAUNCH_CUE_DELAY_MS))

    const word = rowOf('made').querySelector<HTMLElement>('[data-agent-cue]')!
    const words = failureAt('made')!
    expect(word.textContent).toBe('Starting…')
    expect(words.textContent).toBe(t('agentTree.blockReasonCauseFirst', blockReasonParts(reason)))
    const drawn = [...rowOf('made').children].filter((el): el is HTMLElement => el instanceof HTMLElement && !el.hidden)
    const name = rowOf('made').querySelector<HTMLElement>('[data-agent-name]')!
    expect(drawn.slice(-3)).toEqual([name, word, words])
    for (const part of [name, word, words]) {
      expect([part.style.flexShrink, part.style.overflow, part.style.textOverflow, part.style.whiteSpace]).toEqual(['1', 'hidden', 'ellipsis', 'nowrap'])
      expect(part.style.minWidth).toMatch(/^0/)
    }
    // Only the word gives way entirely: it asks for no width of its own.
    expect([name, word, words].map(part => part.style.flexBasis)).toEqual(['auto', expect.stringMatching(/^0/), 'auto'])
    vi.mocked(console.info).mockRestore()
  })

  it('a failed start frees the row for the next one', async () => {
    render(<AgentList />)
    appears()
    act(() => void vi.advanceTimersByTime(LAUNCH_CUE_DELAY_MS))
    await act(async () => (refused(new Error('down')), await answered))
    act(() => useAgentStore.setState({ agents: [], profiles: [profile('made', 'C:/w/new')] }))
    expect(rowOf('made').querySelector('[data-agent-cue]')).toBeNull()
    fireEvent.doubleClick(rowOf('made'))
    expect(clientMock.spawnProfile).toHaveBeenCalledTimes(1)
  })

  it('a tree that opens meanwhile shows it too', () => {
    act(() => useAgentStore.setState({ agents: [agent('made', 'C:/w/new')] }))
    render(<AgentList />)
    expect(glyphOf('made').style.color).not.toBe('var(--status-running)')
    act(() => void vi.advanceTimersByTime(LAUNCH_CUE_DELAY_MS))
    expect(glyphOf('made').dataset.agentGlyphShape).toBe('starting')
  })
})

// ADR-0550 decision 1: "Create agent" starts what it made — a refused start marks that row as a refused double-click does.
describe('a created agent whose start was refused', () => {
  const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
  const refusal = new LaunchRefusedError('launch refused', { reasons: [reason] }, 'made')
  let shown = true
  let rects: ReturnType<typeof vi.spyOn>
  beforeEach(() => {
    shown = true
    rects = vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(() => (shown ? [{}] : []) as unknown as DOMRectList)
    vi.spyOn(console, 'info').mockImplementation(() => {})
  })
  afterEach(() => {
    rects.mockRestore()
    vi.mocked(console.info).mockRestore()
  })

  it('the row says why and carries the forbidden marker, also when the row comes after the refusal; the band has it then, so no block window comes', async () => {
    render(<AgentList />)
    let seen: boolean | undefined
    await act(async () => (seen = reportRefusedCreate('made', refusal)))
    // The row is not there yet, so the refusal has to be shown elsewhere too.
    expect(seen).toBe(false)
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'show_launch_blocked')).toEqual([])
    act(() => useAgentStore.setState({ profiles: [profile('made', 'C:/w/new')] }))
    expectRefusedStart('made', blockReasonTooltip(reason), t('agent.activateFailed', { err: blockReasonText(reason) }))
  })

  // react-arborist draws a row past the edge of the view: drawn is not seen. Exactly one of the two shows — the block window, or the band.
  it.each([
    ['inside the view', { top: 372, bottom: 400 }, true],
    ['more than half cut off at the bottom', { top: 390, bottom: 418 }, false],
    ['drawn below the view', { top: 400, bottom: 428 }, false],
    ['scrolled off above', { top: 72, bottom: 100 }, false],
  ])('a row %s → the block window or the band, never both', async (_where, at, inView) => {
    useAgentStore.setState({ profiles: [profile('made', 'C:/w/new')] })
    render(<AgentList />)
    const boxes = vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      const { top, bottom } = this.matches('[data-agent-row]') ? at : { top: 100, bottom: 400 }
      return { x: 0, left: 0, right: 200, width: 200, y: top, top, bottom, height: bottom - top } as DOMRect
    })
    let seen: boolean | undefined
    await act(async () => (seen = reportRefusedCreate('made', refusal)))
    boxes.mockRestore()
    // `false` = the command shows the band (`agentCommands.test.ts`).
    expect(seen).toBe(inView)
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'show_launch_blocked')).toHaveLength(inView ? 1 : 0)
    expectRefusedStart('made', blockReasonTooltip(reason), t('agent.activateFailed', { err: blockReasonText(reason) }))
  })

  it('a tree in a hidden tab marks the row but asks for no window; an unmounted one hears nothing', async () => {
    shown = false
    useAgentStore.setState({ profiles: [profile('made', 'C:/w/new')] })
    const { unmount } = render(<AgentList />)
    let seen: boolean | undefined
    await act(async () => (seen = reportRefusedCreate('made', refusal)))
    expect(seen).toBe(false)
    expectRefusedStart('made', blockReasonTooltip(reason), t('agent.activateFailed', { err: blockReasonText(reason) }))
    shown = true
    await act(async () => (seen = reportRefusedCreate('made', new LaunchRefusedError('refused', null, 'made'))))
    expect(seen).toBe(true)
    unmount()
    expect(reportRefusedCreate('made', refusal)).toBe(false)
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'show_launch_blocked')).toEqual([])
  })
})

/** A right press as a browser does it: the press, its focus on the nearest focusable element, the context menu. */
function rightPress(el: HTMLElement): void {
  if (fireEvent.mouseDown(el, { button: 2 })) act(() => el.closest<HTMLElement>('input, [tabindex]')?.focus())
  fireEvent.contextMenu(el)
}

describe('agent tree focus: right press, delete, rename under scrolling', () => {
  /** Runs `steps` as in a window that is not the active one: elements take the focus, and no event tells of it. */
  const inInactiveWindow = (steps: () => void) => {
    const mute = (e: Event) => e.stopImmediatePropagation()
    const events = ['focus', 'blur', 'focusin', 'focusout']
    for (const name of events) window.addEventListener(name, mute, true)
    try {
      steps()
    } finally {
      for (const name of events) window.removeEventListener(name, mute, true)
    }
  }
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const treeitemOf = (id: string) => rowOf(id).closest('[role="treeitem"]') as HTMLElement
  const fieldOf = (id: string) => document.querySelector(`[data-agent-rename-input="${id}"]`) as HTMLInputElement | null
  const menuKey = () => fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'F10', shiftKey: true })
  const choose = (label: string) => fireEvent.click(menuRow(label))
  async function flush(): Promise<void> {
    await act(async () => {
      for (let i = 0; i < 6; i++) await Promise.resolve()
    })
  }

  // T-344
  it.each([
    ['after a click on another row', true],
    ['in a tree nothing was pressed in', false],
  ])('a right press moves the keyboard to its row, %s: Shift+F10 then opens that row\'s menu, and it is the one read as selected', (_when, clickFirst) => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/a'), agent('b1', 'C:/b')] })
    const slotMenu = vi.fn()
    render(
      <div onKeyDown={slotMenu}>
        <AgentList />
      </div>,
    )
    if (clickFirst) fireEvent.click(rowOf('a1'))
    rightPress(rowOf('b1'))
    expect(treeitemOf('b1').getAttribute('aria-selected')).toBe('true')
    expect(treeitemOf('a1').getAttribute('aria-selected')).toBe('false')
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(treeitemOf('b1'))
    slotMenu.mockClear()
    menuKey()
    expect(slotMenu).not.toHaveBeenCalled()
    choose('Stop')
    expect(clientMock.killAgent.mock.calls).toEqual([['b1', { unlessWorking: true }]])
  })

  it('a right press inside the rename field ends no edit', () => {
    useAgentStore.setState({ agents: [agent('a1', 'C:/a'), agent('b1', 'C:/b')], profiles: [profile('b1', 'C:/b')] })
    render(<AgentList />)
    fireEvent.click(rowOf('a1'))
    fireEvent.contextMenu(rowOf('b1'))
    choose('Rename')
    const field = fieldOf('b1')!
    fireEvent.change(field, { target: { value: 'draft' } })
    rightPress(field)
    expect(document.activeElement).toBe(field)
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
  })

  // T-344
  describe('after a confirmed delete', () => {
    const three = () => [profile('p1', 'C:/a', 1), profile('p2', 'C:/b', 2), profile('p3', 'C:/c', 3)]
    const deleteRow = async (id: string) => {
      rightPress(rowOf(id))
      choose('Delete')
      fireEvent.click(screen.getByTestId('agent-delete-confirm'))
      await flush()
    }
    const drop = (id: string) => act(() => useAgentStore.setState(s => ({ profiles: s.profiles.filter(p => p.id !== id) })))

    it.each([
      ['the next row', 'p2', 'p3', 'ArrowUp', 'p1'],
      ['the row before, for the last one', 'p3', 'p2', 'ArrowUp', 'p1'],
    ])('the focus goes to %s, and the arrow keys go on from there', async (_where, gone, heir, key, then) => {
      useAgentStore.setState({ profiles: three() })
      render(<AgentList />)
      await deleteRow(gone)
      expect(document.activeElement).toBe(treeitemOf(gone))
      drop(gone)
      expect(document.activeElement).toBe(treeitemOf(heir))
      act(() => {
        fireEvent.keyDown(document.activeElement as HTMLElement, { key })
      })
      expect(document.activeElement).toBe(treeitemOf(then))
    })

    it('the focus stays where the person put it meanwhile', async () => {
      useAgentStore.setState({ profiles: three() })
      render(
        <>
          <AgentList />
          <input data-testid="elsewhere" />
        </>,
      )
      await deleteRow('p2')
      act(() => screen.getByTestId('elsewhere').focus())
      drop('p2')
      expect(document.activeElement).toBe(screen.getByTestId('elsewhere'))
    })

    it('one refused while another is on its way: the focus still goes on when that one\'s row leaves', async () => {
      const error = vi.spyOn(console, 'error').mockImplementation(() => {})
      let refuse = () => {}
      clientMock.deleteProfile.mockImplementationOnce(() => new Promise<never>((_, reject) => (refuse = () => reject(new Error('disk full')))))
      useAgentStore.setState({ profiles: three() })
      // The second question does not follow the first at once (ADR-0547).
      vi.useFakeTimers({ toFake: ['performance'] })
      try {
        render(<AgentList />)
        await deleteRow('p1')
        vi.advanceTimersByTime(MODAL_GUARD_MS)
        await deleteRow('p2')
      } finally {
        vi.useRealTimers()
      }
      expect(clientMock.deleteProfile.mock.calls).toEqual([['p1'], ['p2']])
      refuse()
      await flush()
      drop('p2')
      expect(document.activeElement).toBe(treeitemOf('p3'))
      error.mockRestore()
    })

    it('a refused one moves nothing when the agent goes later', async () => {
      const error = vi.spyOn(console, 'error').mockImplementation(() => {})
      clientMock.deleteProfile.mockRejectedValueOnce(new Error('disk full'))
      useAgentStore.setState({ profiles: three() })
      render(<AgentList />)
      await deleteRow('p2')
      act(() => (document.activeElement as HTMLElement).blur())
      drop('p2')
      expect(document.activeElement).toBe(document.body)
      error.mockRestore()
    })

    it.each([
      ['the next row', 'p2', 'p3'],
      ['the row before, for the last one', 'p3', 'p2'],
    ])('one deleted elsewhere with the focus on its row: the focus goes to %s too', (_where, gone, heir) => {
      useAgentStore.setState({ profiles: three() })
      render(<AgentList />)
      fireEvent.click(rowOf(gone))
      expect(document.activeElement).toBe(treeitemOf(gone))
      drop(gone)
      expect(document.activeElement).toBe(treeitemOf(heir))
      act(() => {
        fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ArrowUp' })
      })
      expect(document.activeElement).toBe(treeitemOf('p1'))
    })

    it('one deleted elsewhere with the focus on another row or outside the tree moves nothing', () => {
      useAgentStore.setState({ profiles: three() })
      render(
        <>
          <AgentList />
          <input data-testid="elsewhere" />
        </>,
      )
      fireEvent.click(rowOf('p2'))
      drop('p1')
      expect(document.activeElement).toBe(treeitemOf('p2'))
      act(() => screen.getByTestId('elsewhere').focus())
      drop('p2')
      expect(document.activeElement).toBe(screen.getByTestId('elsewhere'))
    })

    it('with no agent left there is nothing to focus', async () => {
      useAgentStore.setState({ profiles: [profile('p1', 'C:/a')] })
      render(<AgentList />)
      await deleteRow('p1')
      drop('p1')
      expect(document.querySelector('[data-testid="agent-tree"]')).toBeNull()
      expect(document.activeElement).toBe(document.body)
    })
  })

  // T-277: react-arborist draws only the rows in view, so scrolling takes a row's element away and makes a new one.
  describe('a row scrolled out of the drawn window and back', () => {
    const AGENT_ID = '00000000-0000-4000-8000-000000000008'
    const ids = Array.from({ length: 60 }, (_, i) => `p${i}`)
    const scrollTree = (top: number) => {
      const list = document.querySelector<HTMLElement>('[role="tree"] > div')!
      // jsdom lays nothing out, and react-window clamps the offset by these.
      Object.defineProperty(list, 'clientHeight', { value: 400, configurable: true })
      Object.defineProperty(list, 'scrollHeight', { value: ids.length * 28, configurable: true })
      list.scrollTop = top
      fireEvent.scroll(list)
    }
    const away = (id: string) => {
      scrollTree(1000)
      expect(rowOf(id)).toBeNull()
      expect(document.activeElement).toBe(document.body)
    }
    const openTree = () => {
      useAgentStore.setState({ profiles: ids.map((id, i) => profile(id, `C:/${id}`, i)) })
      render(
        <>
          <AgentList />
          <input data-testid="elsewhere" />
        </>,
      )
    }
    const rename = (id: string, draft: string) => {
      fireEvent.click(rowOf(id))
      rightPress(rowOf(id))
      choose('Rename')
      expect(document.activeElement).toBe(fieldOf(id))
      fireEvent.change(fieldOf(id)!, { target: { value: draft } })
    }

    it('its rename field takes the focus back from the page body, with its draft, and Enter saves it', () => {
      openTree()
      rename('p1', 'draft')
      away('p1')
      scrollTree(0)
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
      expect(document.activeElement).toBe(fieldOf('p1'))
      expect(fieldOf('p1')!.value).toBe('draft')
      fireEvent.keyDown(fieldOf('p1')!, { key: 'Enter' })
      expect(clientMock.renameProfile.mock.calls).toEqual([['p1', 'draft']])
    })

    it("further use of the tree's scroll bar with its rename field out of view does not take the focus into the tree, which would save the name", () => {
      openTree()
      rename('p1', 'draft')
      away('p1')
      const list = document.querySelector<HTMLElement>('[role="tree"] > div')!
      list.style.overflowY = 'auto'
      for (const [name, value] of [['offsetWidth', 300], ['clientWidth', 285]] as const) Object.defineProperty(list, name, { configurable: true, value })
      expect(fireEvent.mouseDown(list, { clientX: 290 })).toBe(false)
      act(() => screen.getByTestId('elsewhere').focus())
      expect(clientMock.renameProfile.mock.calls).toEqual([['p1', 'draft']])
      // Its edit is over.
      expect(fireEvent.mouseDown(list, { clientX: 290 })).toBe(true)
    })

    it('going to another field while its rename field is out of view saves the name, and leaves the focus there', () => {
      openTree()
      rename('p1', 'draft')
      away('p1')
      const elsewhere = screen.getByTestId('elsewhere')
      const left = vi.fn()
      elsewhere.addEventListener('blur', left)
      act(() => elsewhere.focus())
      expect(clientMock.renameProfile.mock.calls).toEqual([['p1', 'draft']])
      scrollTree(0)
      expect(rowOf('p1')).not.toBeNull()
      expect(fieldOf('p1')).toBeNull()
      expect(left).not.toHaveBeenCalled()
      expect(document.activeElement).toBe(elsewhere)
    })

    it('so does a press on another row', () => {
      openTree()
      rename('p1', 'draft')
      away('p1')
      act(() => treeitemOf('p40').focus())
      fireEvent.click(rowOf('p40'))
      expect(clientMock.renameProfile.mock.calls).toEqual([['p1', 'draft']])
      expect(document.activeElement).toBe(treeitemOf('p40'))
    })

    it('Rename on another row saves the one still open', () => {
      openTree()
      rename('p1', 'draft')
      away('p1')
      inInactiveWindow(() => {
        rightPress(rowOf('p40'))
        expect(clientMock.renameProfile).not.toHaveBeenCalled()
        choose('Rename')
      })
      expect(clientMock.renameProfile.mock.calls).toEqual([['p1', 'draft']])
      expect(fieldOf('p40')!.value).toBe('p40')
    })

    it('another row that had the focus, drawn again by the scrolling, neither ends the rename nor takes its focus', () => {
      openTree()
      fireEvent.click(rowOf('p13'))
      // A long press: the menu comes with no right press before it.
      fireEvent.contextMenu(rowOf('p1'))
      choose('Rename')
      fireEvent.change(fieldOf('p1')!, { target: { value: 'half' } })
      away('p1')
      expect(rowOf('p13')).toBeNull()
      // Its row is drawn first, then the renamed one.
      scrollTree(5 * 28)
      expect(rowOf('p13')).not.toBeNull()
      expect(rowOf('p1')).toBeNull()
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
      scrollTree(0)
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
      expect(document.activeElement).toBe(fieldOf('p1'))
      expect(fieldOf('p1')!.value).toBe('half')
    })

    it('nor does it where an agent opened the field and the person went into it', async () => {
      openTree()
      act(() => useAgentStore.setState(s => ({ profiles: s.profiles.map(p => (p.id === 'p8' ? { ...p, id: AGENT_ID } : p)) })))
      fireEvent.click(rowOf('p1'))
      const shown = vi.spyOn(Element.prototype, 'getClientRects').mockReturnValue([{}] as unknown as DOMRectList)
      act(() => void run('agentTree.rename', { agent: AGENT_ID }))
      shown.mockRestore()
      // The scrolls of the click and of the command, still on their way.
      await flush()
      act(() => fieldOf(AGENT_ID)!.focus())
      fireEvent.change(fieldOf(AGENT_ID)!, { target: { value: 'half' } })
      scrollTree(5 * 28)
      expect(rowOf('p1')).toBeNull()
      expect(document.activeElement).toBe(fieldOf(AGENT_ID))
      scrollTree(0)
      expect(rowOf('p1')).not.toBeNull()
      expect(document.activeElement).toBe(fieldOf(AGENT_ID))
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
    })

    it('a deleted agent leaving the tree meanwhile does not save the half-typed name', async () => {
      openTree()
      rightPress(rowOf('p3'))
      choose('Delete')
      fireEvent.click(screen.getByTestId('agent-delete-confirm'))
      await flush()
      rename('p1', 'half')
      await flush()
      away('p1')
      act(() => useAgentStore.setState(s => ({ profiles: s.profiles.filter(p => p.id !== 'p3') })))
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
      expect(document.activeElement).toBe(document.body)
      scrollTree(0)
      expect(fieldOf('p1')!.value).toBe('half')
    })

    it('a focused row that is not renamed takes no focus from a field the person went to', () => {
      openTree()
      fireEvent.click(rowOf('p1'))
      expect(document.activeElement).toBe(treeitemOf('p1'))
      away('p1')
      act(() => screen.getByTestId('elsewhere').focus())
      scrollTree(0)
      expect(rowOf('p1')).not.toBeNull()
      expect(document.activeElement).toBe(screen.getByTestId('elsewhere'))
    })

    it('Rename from the keyboard on a row out of view scrolls to it and puts the focus in its field', async () => {
      openTree()
      fireEvent.click(rowOf('p1'))
      // The click's own scroll to the row, still on its way.
      await flush()
      away('p1')
      act(() => document.querySelector<HTMLElement>('[role="tree"]')!.focus())
      menuKey()
      choose('Rename')
      await waitFor(() => expect(fieldOf('p1')).not.toBeNull())
      expect(document.activeElement).toBe(fieldOf('p1'))
    })
  })

  it('a rename opened on a row out of view does not end by a focus move before its field is drawn', async () => {
    const ids = Array.from({ length: 60 }, (_, i) => `p${i}`)
    useAgentStore.setState({ profiles: ids.map((id, i) => profile(id, `C:/${id}`, i)) })
    render(<AgentList />)
    // The keyboard's row, one the tree has not drawn.
    act(() => useAgentStore.setState(s => ({ profiles: [...s.profiles].reverse().map((p, i) => ({ ...p, created_at: i })) })))
    fireEvent.click(rowOf('p59'))
    await flush()
    act(() => useAgentStore.setState(s => ({ profiles: [...s.profiles].reverse().map((p, i) => ({ ...p, created_at: i })) })))
    expect(rowOf('p59')).toBeNull()
    act(() => document.querySelector<HTMLElement>('[role="tree"]')!.focus())
    menuKey()
    choose('Rename')
    expect(fieldOf('p59')).toBeNull()
    act(() => treeitemOf('p1').focus())
    await waitFor(() => expect(fieldOf('p59')).not.toBeNull())
    expect(document.activeElement).toBe(fieldOf('p59'))
  })

  it.each([
    ['Enter', [['p1', 'draft']]],
    ['Escape', []],
  ])('%s in the rename field gives the focus to its row, and the arrow keys go on from there', async (key, saved) => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r', 1), profile('p2', 'C:/s', 2)] })
    render(<AgentList />)
    rightPress(rowOf('p1'))
    choose('Rename')
    fireEvent.change(fieldOf('p1')!, { target: { value: 'draft' } })
    fireEvent.keyDown(fieldOf('p1')!, { key })
    await flush()
    expect(fieldOf('p1')).toBeNull()
    expect(document.activeElement).toBe(treeitemOf('p1'))
    expect(clientMock.renameProfile.mock.calls).toEqual(saved)
    act(() => {
      fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ArrowDown' })
    })
    expect(document.activeElement).toBe(treeitemOf('p2'))
  })

  it('Rename on the row being renamed goes on with what was typed', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    rightPress(rowOf('p1'))
    choose('Rename')
    fireEvent.change(fieldOf('p1')!, { target: { value: 'draft' } })
    inInactiveWindow(() => {
      fireEvent.contextMenu(rowOf('p1'))
      choose('Rename')
    })
    expect(document.activeElement).toBe(fieldOf('p1'))
    expect(fieldOf('p1')!.value).toBe('draft')
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
  })

  it('leaving the rename field saves and takes no focus back', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    render(<AgentList />)
    rightPress(rowOf('p1'))
    choose('Rename')
    fireEvent.change(fieldOf('p1')!, { target: { value: 'draft' } })
    act(() => fieldOf('p1')!.blur())
    expect(clientMock.renameProfile.mock.calls).toEqual([['p1', 'draft']])
    expect(document.activeElement).toBe(document.body)
  })

  it('a tree that goes while an agent is renamed saves the name', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r')] })
    const { unmount } = render(<AgentList />)
    rightPress(rowOf('p1'))
    choose('Rename')
    fireEvent.change(fieldOf('p1')!, { target: { value: 'draft' } })
    unmount()
    expect(clientMock.renameProfile.mock.calls).toEqual([['p1', 'draft']])
  })

  it('Rename from the keyboard on the focused row keeps its field open, with the name selected', () => {
    useAgentStore.setState({ profiles: [profile('p1', 'C:/r', 0, 'builder')] })
    render(<AgentList />)
    fireEvent.click(rowOf('p1'))
    menuKey()
    choose('Rename')
    const field = fieldOf('p1')!
    expect(document.activeElement).toBe(field)
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 'builder'.length])
  })

  it('an agent that goes while it is renamed takes the edit with it: a row that comes back is not being renamed', () => {
    const before = { profiles: [profile('p1', 'C:/r'), profile('p2', 'C:/s', 1)] }
    useAgentStore.setState(before)
    render(<AgentList />)
    fireEvent.contextMenu(rowOf('p1'))
    choose('Rename')
    act(() => useAgentStore.setState({ profiles: [before.profiles[1]] }))
    act(() => useAgentStore.setState(before))
    expect(rowOf('p1')).not.toBeNull()
    expect(fieldOf('p1')).toBeNull()
  })
})

// ADR-0568: the keys of File Explorer and VS Code's explorer, on the focused row.
describe('F2 and Del', () => {
  const A = '00000000-0000-4000-8000-00000000000a'
  const B = '00000000-0000-4000-8000-00000000000b'
  const C = '00000000-0000-4000-8000-00000000000c'
  const rowOf = (id: string, root: ParentNode = document) => root.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  const treeitemOf = (id: string, root?: ParentNode) => rowOf(id, root).closest('[role="treeitem"]') as HTMLElement
  const field = () => document.querySelector<HTMLInputElement>('[data-agent-rename-input]')
  const question = () => screen.queryByRole('alertdialog')
  const asked = () => within(question()!).getByRole('heading').textContent
  /** Presses a key where the focus is; `false` = the app took it. */
  const key = (name: string, init: KeyboardEventInit = {}) => fireEvent.keyDown(document.activeElement!, { key: name, ...init })
  const type = (value: string) => fireEvent.change(field()!, { target: { value } })
  /** A left press and its click, the press moving the focus as a browser does. */
  const press = (el: HTMLElement) => {
    if (fireEvent.mouseDown(el)) act(() => (el.closest<HTMLElement>('input, [tabindex]') ?? (document.activeElement as HTMLElement))[el.closest('input, [tabindex]') ? 'focus' : 'blur']())
    fireEvent.click(el)
  }
  const three = () => ({ profiles: [profile(A, 'C:/a', 1, 'builder'), profile(B, 'C:/b', 2, 'reviewer'), profile(C, 'C:/c', 3, 'writer')] })
  const drop = (id: string) => act(() => useAgentStore.setState(s => ({ profiles: s.profiles.filter(p => p.id !== id) })))
  const settled = () => act(async () => new Promise<void>(resolve => setTimeout(resolve, 0)))
  const refusal = (run: () => unknown): CommandFailure => {
    try {
      run()
    } catch (e) {
      return e as CommandFailure
    }
    throw new Error('it was not refused')
  }
  // jsdom lays nothing out: every tree but one in a hidden tab counts as shown.
  let rects: ReturnType<typeof vi.spyOn>
  beforeEach(() => {
    rects = vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
      return (this.closest('[data-hidden-tab]') ? [] : [{}]) as unknown as DOMRectList
    })
  })
  afterEach(() => rects.mockRestore())

  it('F2 opens the name field of the focused row, not of the selected one, with the focus in it; its repeats leave it open; Enter saves', async () => {
    useAgentStore.setState(three())
    render(<AgentList />)
    press(rowOf(A))
    key('ArrowDown')
    expect(document.activeElement).toBe(treeitemOf(B))
    expect(useAgentStore.getState().selectedAgentId).toBe(A)
    expect(key('F2')).toBe(false)
    expect(rowOf(B).contains(field())).toBe(true)
    expect(document.activeElement).toBe(field())
    expect([field()!.value, field()!.selectionStart, field()!.selectionEnd]).toEqual(['reviewer', 0, 'reviewer'.length])
    expect(key('F2', { repeat: true })).toBe(false)
    expect(document.activeElement).toBe(field())
    type('checker')
    expect(key('Enter')).toBe(false)
    expect(clientMock.renameProfile.mock.calls).toEqual([[B, 'checker']])
    expect(document.activeElement).toBe(treeitemOf(B))
    await settled()
    key('F2')
    expect(document.activeElement).toBe(field())
  })

  it('F2 names a running agent too', () => {
    useAgentStore.setState({ agents: [agent(A, 'C:/a')], profiles: [profile(A, 'C:/a')] })
    render(<AgentList />)
    press(rowOf(A))
    key('F2')
    expect(rowOf(A).contains(document.activeElement)).toBe(true)
    expect(document.activeElement).toBe(field())
  })

  it.each([{}, { shiftKey: true }])('Del %j asks about the focused row, not the selected one; [Delete] deletes that one and the focus goes to the next row', async init => {
    useAgentStore.setState(three())
    render(<AgentList />)
    press(rowOf(A))
    key('ArrowDown')
    expect(key('Delete', init)).toBe(false)
    expect(asked()).toBe('Delete “reviewer”?')
    expect(document.activeElement).toBe(screen.getByTestId('agent-delete-cancel'))
    fireEvent.click(screen.getByTestId('agent-delete-confirm'))
    await settled()
    expect(clientMock.deleteProfile.mock.calls).toEqual([[B]])
    expect(document.activeElement).toBe(treeitemOf(B))
    drop(B)
    expect(document.activeElement).toBe(treeitemOf(C))
  })

  it('one press, one question: a held or second Del adds none, Enter after it answers the default Cancel, and nothing starts or goes', async () => {
    useAgentStore.setState(three())
    render(<AgentList />)
    press(rowOf(B))
    key('Delete')
    key('Delete', { repeat: true })
    key('Delete')
    key('F2')
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1)
    expect(field()).toBeNull()
    key('Enter')
    await settled()
    expect(question()).toBeNull()
    expect(document.activeElement).toBe(treeitemOf(B))
    key('Enter', { repeat: true })
    expect(clientMock.deleteProfile).not.toHaveBeenCalled()
    expect(clientMock.spawnProfile).not.toHaveBeenCalled()
  })

  it('Del on a running agent neither asks nor stops it', () => {
    useAgentStore.setState({ agents: [agent(A, 'C:/a')], profiles: [profile(A, 'C:/a')] })
    render(<AgentList />)
    press(rowOf(A))
    key('Delete')
    expect(runAsHuman('agentTree.delete')).toBe(false)
    expect(question()).toBeNull()
    expect(clientMock.killAgent).not.toHaveBeenCalled()
    expect(clientMock.deleteProfile).not.toHaveBeenCalled()
  })

  it('neither does anything on a row with a request on its way, whose menu has both dimmed', async () => {
    let answer = () => {}
    clientMock.renameProfile.mockImplementationOnce(() => new Promise<undefined>(resolve => (answer = () => resolve(undefined))))
    useAgentStore.setState(three())
    render(<AgentList />)
    press(rowOf(B))
    key('F2')
    type('checker')
    key('Enter')
    key('F2')
    key('Delete')
    expect(field()).toBeNull()
    expect(question()).toBeNull()
    answer()
    await settled()
    key('Delete')
    expect(question()).not.toBeNull()
  })

  it("they are the tree's alone: not taken in the name field, in a row's menu, or with the focus elsewhere", () => {
    useAgentStore.setState(three())
    render(
      <>
        <AgentList />
        <button data-testid="elsewhere" />
      </>,
    )
    press(rowOf(B))
    act(() => screen.getByTestId('elsewhere').focus())
    expect([key('F2'), key('Delete')]).toEqual([true, true])
    press(rowOf(B))
    fireEvent.contextMenu(rowOf(B))
    expect(screen.getByRole('menu').contains(document.activeElement)).toBe(true)
    expect([key('F2'), key('Delete')]).toEqual([true, true])
    fireEvent.click(menuRow('Rename'))
    expect(document.activeElement).toBe(field())
    expect([key('F2'), key('Delete')]).toEqual([true, true])
    expect(document.activeElement).toBe(field())
    expect(question()).toBeNull()
  })

  it('with the tree in two slots the one with the focus takes the key', () => {
    useAgentStore.setState(three())
    const first = render(<AgentList />)
    const second = render(<AgentList />)
    // The first one keeps a focused row of its own.
    press(rowOf(A, first.container))
    press(rowOf(B, second.container))
    key('F2')
    expect(first.container.querySelector('[data-agent-rename-input]')).toBeNull()
    expect(rowOf(B, second.container).contains(document.activeElement)).toBe(true)
  })

  describe('they act on the row with the DOM focus, which has the outline', () => {
    const outlined = () => [...document.querySelectorAll<HTMLElement>('[data-agent-row]')].filter(row => row.style.outline !== '' && row.style.outline !== 'none').map(row => row.dataset.agentRow)
    /** A left press as a browser makes it, up to where its click would come. */
    const hold = (el: HTMLElement) => {
      expect(fireEvent.mouseDown(el, { button: 0 })).toBe(true)
      act(() => el.closest<HTMLElement>('[role="treeitem"]')!.focus())
    }
    /** The tree with A pressed, then left for a terminal. */
    const leftFrom = () => {
      useAgentStore.setState({ profiles: [profile(A, 'C:/a', 1, 'builder'), profile(B, 'C:/b', 2, 'reviewer'), profile(C, 'C:/c', 3, 'writer', B)] })
      render(
        <>
          <AgentList />
          <button data-testid="elsewhere" />
        </>,
      )
      press(rowOf(A))
      act(() => screen.getByTestId('elsewhere').focus())
      expect(outlined()).toEqual([])
    }

    it.each<[string, (row: HTMLElement) => void]>([
      ["a press on its toggle", row => {
        const toggle = row.querySelector<HTMLElement>('[data-agent-toggle]')!
        hold(toggle)
        fireEvent.mouseUp(toggle)
        fireEvent.click(toggle)
      }],
      ['a press that becomes a drag', row => {
        hold(row)
        fireEvent.dragStart(row, { dataTransfer: { setData: () => {}, setDragImage: () => {}, types: [] } })
        fireEvent.dragEnd(row)
      }],
      ['a focus given to it by a program', row => act(() => row.closest<HTMLElement>('[role="treeitem"]')!.focus())],
    ])('%s: Del, F2 and the Menu key take that row, not the one pressed last', (_what, go) => {
      leftFrom()
      go(rowOf(B))
      expect(document.activeElement).toBe(treeitemOf(B))
      expect(outlined()).toEqual([B])
      key('Delete')
      expect(asked()).toBe('Delete “reviewer”?')
      key('Escape')
      key('F10', { shiftKey: true })
      expect(screen.getByRole('menu')).not.toBeNull()
      expect(useAgentStore.getState().selectedAgentId).toBe(B)
      key('Escape')
      key('F2')
      expect(rowOf(B).contains(field())).toBe(true)
    })

    it('with the focus on the tree itself (a press under the rows) they take the row still outlined', () => {
      leftFrom()
      press(rowOf(A))
      act(() => document.querySelector<HTMLElement>('[role="tree"]')!.focus())
      expect(document.activeElement).toBe(document.querySelector('[role="tree"]'))
      expect(outlined()).toEqual([A])
      key('Delete')
      expect(asked()).toBe('Delete “builder”?')
    })

    it('with the focus on the tree itself and that row out of view they do nothing', () => {
      leftFrom()
      press(rowOf(A))
      act(() => document.querySelector<HTMLElement>('[role="tree"]')!.focus())
      const box = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
        return this.dataset.agentRow === undefined ? new DOMRect(0, 0, 200, 400) : new DOMRect(0, -28, 200, 28)
      })
      key('Delete')
      key('F2')
      box.mockRestore()
      expect(question()).toBeNull()
      expect(field()).toBeNull()
    })
  })

  it("a row's menu shows the keys beside its entries", () => {
    useAgentStore.setState(three())
    render(<AgentList />)
    fireEvent.contextMenu(rowOf(B))
    const keys = within(screen.getByRole('menu')).getAllByRole('menuitem').map(row => [rowLabel(row), row.querySelector('[data-agent-row-menu-key]')?.textContent])
    expect(keys.filter(([, shown]) => shown !== undefined)).toEqual([
      ['Rename', 'F2'],
      ['Delete', 'Delete'],
    ])
  })

  describe("an agent's run", () => {
    const rename = (agent: string) => {
      let answer: unknown
      act(() => void (answer = run('agentTree.rename', { agent })))
      return answer
    }

    it("opens the field and moves neither the focus nor the tree's focused row; a press elsewhere takes the field away and nothing is sent", () => {
      useAgentStore.setState({ profiles: [profile(A, 'C:/a', 1), profile(B, 'C:/b', 2, 'reviewer', A), profile(C, 'C:/c', 3)] })
      render(<AgentList />)
      fireEvent.click(rowOf(A).querySelector('[data-agent-toggle]') as HTMLElement)
      expect(rowOf(B)).toBeNull()
      act(() => treeitemOf(C).focus())
      press(rowOf(C))
      expect(rename(B)).toBe(true)
      expect(rowOf(B).contains(field())).toBe(true)
      expect(document.activeElement).toBe(treeitemOf(C))
      key('ArrowUp')
      expect(document.activeElement).toBe(treeitemOf(B))
      expect(field()).not.toBeNull()
      press(rowOf(A))
      expect(field()).toBeNull()
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
    })

    it("is refused while a person names something, touching neither the text nor the focus; its own field gives way, until the person goes into it", () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      press(rowOf(B))
      key('F2')
      type('half')
      const refused = refusal(() => run('agentTree.rename', { agent: A }))
      expect(refused).toBeInstanceOf(CommandFailure)
      expect(refused.code).toBe('CONFLICT')
      expect(refused.message).toContain('agent.rename {target, name}')
      expect(field()!.value).toBe('half')
      expect(document.activeElement).toBe(field())
      key('Escape')
      expect(rename(A)).toBe(true)
      expect(rename(C)).toBe(true)
      expect(rowOf(C).contains(field())).toBe(true)
      act(() => field()!.focus())
      expect(refusal(() => run('agentTree.rename', { agent: A })).code).toBe('CONFLICT')
      type('author')
      key('Enter')
      expect(clientMock.renameProfile.mock.calls).toEqual([[C, 'author']])
    })

    it('its open field does not keep the focus from the next row after a delete', async () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      press(rowOf(B))
      key('Delete')
      fireEvent.click(screen.getByTestId('agent-delete-confirm'))
      await settled()
      rename(A)
      drop(B)
      expect(document.activeElement).toBe(treeitemOf(C))
      expect(rowOf(A).contains(field())).toBe(true)
    })

    it('its open field, without the focus, leaves the scroll bars of the window alone, and a press on one leaves it open', () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      press(rowOf(B))
      rename(A)
      const box = document.querySelector<HTMLElement>('[role="tree"] > div')!
      box.style.overflowY = 'auto'
      for (const [name, value] of [['offsetWidth', 300], ['clientWidth', 285]] as const) Object.defineProperty(box, name, { configurable: true, value })
      expect(fireEvent.mouseDown(box, { clientX: 290 })).toBe(true)
      expect(field()).not.toBeNull()
    })

    it("a person's F2 goes into the field an agent opened there", () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      press(rowOf(B))
      rename(B)
      expect(document.activeElement).toBe(treeitemOf(B))
      key('F2')
      expect(document.activeElement).toBe(field())
      expect(field()!.selectionEnd).toBe('reviewer'.length)
    })

    it('answers false where no shown tree has the row, and refuses what is no agent id', () => {
      useAgentStore.setState({ profiles: [profile(A, 'C:/a')] })
      render(
        <div data-hidden-tab="1">
          <AgentList />
        </div>,
      )
      expect(rename(A)).toBe(false)
      expect(rename(B)).toBe(false)
      expect(field()).toBeNull()
      expect(refusal(() => run('agentTree.rename', { agent: 'builder' })).code).toBe('INVALID_ARGUMENT')
    })

    it('of the delete brings up no question: it is refused', () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      press(rowOf(B))
      const refused = refusal(() => run('agentTree.delete'))
      expect(refused.code).toBe('CONFLICT')
      expect(refused.message).toContain('no command deletes an agent')
      expect(question()).toBeNull()
    })
  })

  describe('a half-typed name', () => {
    const half = (id: string) => {
      press(rowOf(id))
      key('F2')
      type('half')
    }

    it('Alt+Tab leaves the field open with the text and the focus; Enter sends it after', () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      half(B)
      // The window loses the focus: the field is told of a blur and stays the page's focused element.
      fireEvent.blur(field()!)
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
      expect(field()!.value).toBe('half')
      expect(document.activeElement).toBe(field())
      key('Enter')
      expect(clientMock.renameProfile.mock.calls).toEqual([[B, 'half']])
    })

    it('a dialog that comes up over it does not send it and gives the focus back; left without the focus, a press elsewhere sends it', async () => {
      clientMock.killAgent.mockResolvedValue({ reason: 'working', epoch: 1 })
      try {
        useAgentStore.setState({ ...three(), agents: [agent(C, 'C:/c')] })
        render(
          <>
            <AgentList />
            <StopQuestion />
          </>,
        )
        half(B)
        await act(async () => fireAndForget('agent.kill', { agentId: C }))
        expect(question()!.contains(document.activeElement)).toBe(true)
        expect(clientMock.renameProfile).not.toHaveBeenCalled()
        fireEvent.click(screen.getByTestId('agent-stop-cancel'))
        await settled()
        expect(document.activeElement).toBe(field())
        expect(field()!.value).toBe('half')

        // Its focus was taken and not given back, with no word of it.
        const mute = (e: Event) => e.stopImmediatePropagation()
        window.addEventListener('focusout', mute, true)
        act(() => field()!.blur())
        window.removeEventListener('focusout', mute, true)
        expect(field()).not.toBeNull()
        press(rowOf(A))
        expect(field()).toBeNull()
        expect(clientMock.renameProfile.mock.calls).toEqual([[B, 'half']])
      } finally {
        clientMock.killAgent.mockReset()
        clientMock.killAgent.mockResolvedValue(undefined)
      }
    })

    it("stays with the focus in the field while the tree's scroll bar is used; a press beside the bar is elsewhere", () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      half(B)
      const box = document.querySelector<HTMLElement>('[role="tree"] > div')!
      // jsdom lays nothing out: 300 px wide with a bar of 15 at the right.
      box.style.overflowY = 'auto'
      for (const [name, value] of [['offsetWidth', 300], ['clientWidth', 285]] as const) Object.defineProperty(box, name, { configurable: true, value })
      expect(fireEvent.mouseDown(box, { clientX: 290 })).toBe(false)
      expect(document.activeElement).toBe(field())
      expect(fireEvent.mouseDown(box, { clientX: 100 })).toBe(true)
    })

    it('is text to select with the mouse: its row is not dragged while the field is open', () => {
      useAgentStore.setState(three())
      render(<AgentList />)
      expect(rowOf(B).draggable).toBe(true)
      half(B)
      expect(rowOf(B).draggable).toBe(false)
      key('Escape')
      expect(rowOf(B).draggable).toBe(true)
    })

    it.each([
      ['the next row', B, C],
      ['the row before, for the last one', C, B],
    ])('goes with its row, unsent, and the focus to %s', (_where, gone, heir) => {
      useAgentStore.setState(three())
      render(<AgentList />)
      half(gone)
      drop(gone)
      expect(field()).toBeNull()
      expect(document.activeElement).toBe(treeitemOf(heir))
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
    })
  })

  describe('with no agent left the focus goes to the slot, not to the page', () => {
    const slot = () => screen.getByTestId('slot-root')
    beforeEach(() => {
      useAgentStore.setState({ profiles: [profile(A, 'C:/a')] })
      render(
        <div className="engram-slot-frame" data-slot-id="s1">
          <AgentList />
          <div tabIndex={-1} data-slot-root="agent_list" data-testid="slot-root" />
        </div>,
      )
      press(rowOf(A))
    })

    it('after a delete', async () => {
      key('Delete')
      fireEvent.click(screen.getByTestId('agent-delete-confirm'))
      await settled()
      drop(A)
      expect(document.activeElement).toBe(slot())
    })

    it('after the agent being named went', () => {
      key('F2')
      type('half')
      drop(A)
      expect(document.activeElement).toBe(slot())
      expect(clientMock.renameProfile).not.toHaveBeenCalled()
    })
  })
})

// T-315
describe('"may still finish" goes once the lists show that the action worked', () => {
  const rowOf = (id: string) => document.querySelector(`[data-agent-row="${id}"]`) as HTMLElement
  /** The row `p1` says `line`; its hover goes on with the folder unless it is reserved. */
  const expectLine = (line: string) =>
    expectFailure('p1', line, { rest: useAgentStore.getState().agents.some(one => one.id === 'p1') ? ['C:\\r'] : [] })
  const expectNoLine = () => {
    expect(failureAt('p1')).toBeNull()
    expect(failureDescription('p1')).toBeNull()
  }
  const choose = (label: string) => {
    fireEvent.contextMenu(rowOf('p1'))
    fireEvent.click(menuRow(label))
  }
  async function flush(): Promise<void> {
    await act(async () => {
      for (let i = 0; i < 6; i++) await Promise.resolve()
    })
  }
  type Lists = { agents: AgentInfo[]; profiles: AgentProfile[] }
  const p1 = () => profile('p1', 'C:/r', 1, 'old')
  const top = () => profile('top', 'C:/t', 0)
  const reserved = (): Lists => ({ agents: [], profiles: [top(), p1()] })
  const running = (): Lists => ({ agents: [agent('p1', 'C:/r')], profiles: [top(), p1()] })
  const others = () => [agent('other', 'C:/o'), agent('p9', 'C:/r')]
  // [what, before, start it, the line, lists that say nothing about it, lists that show it worked]
  type Line = `agent.${'activate' | 'kill' | 'rename' | 'reparent'}MayFinish` | 'agentTree.duplicateMayFinish'
  const cases: Array<[string, () => Lists, () => void, Line, (now: Lists) => Lists, (now: Lists) => Lists]> = [
    [
      'activate', reserved, () => fireEvent.doubleClick(rowOf('p1')), 'agent.activateMayFinish',
      now => ({ ...now, agents: others() }),
      now => ({ ...now, agents: [agent('p1', 'C:/r')] }),
    ],
    [
      'activate, preparing its runtime', reserved, () => fireEvent.doubleClick(rowOf('p1')), 'agent.activateMayFinish',
      now => ({ ...now, agents: [agent('p1', 'C:/r', { type: 'Failed', message: 'x' })] }),
      now => ({ ...now, agents: [agent('p1', 'C:/r', { type: 'Preparing', runtime: { harness: 'claude', version: '1' } as never })] }),
    ],
    [
      'stop', running, () => choose('Stop'), 'agent.killMayFinish',
      now => ({ ...now, agents: [agent('p1', 'C:/r', { type: 'Exiting' })] }),
      now => ({ ...now, agents: [] }),
    ],
    [
      'stop, seen as ended before the list drops it', running, () => choose('Stop'), 'agent.killMayFinish',
      now => ({ ...now, agents: [...now.agents, ...others()] }),
      now => ({ ...now, agents: [agent('p1', 'C:/r', { type: 'Killed' })] }),
    ],
    [
      'stop, already started again', running, () => choose('Stop'), 'agent.killMayFinish',
      now => ({ ...now, agents: [{ ...agent('p1', 'C:/r'), cols: 81 }] }),
      now => ({ ...now, agents: [{ ...agent('p1', 'C:/r'), epoch: 2 }] }),
    ],
    [
      'rename', reserved, () => {
        choose('Rename')
        const field = document.querySelector('[data-agent-rename-input="p1"]') as HTMLInputElement
        fireEvent.change(field, { target: { value: 'new' } })
        fireEvent.keyDown(field, { key: 'Enter' })
      }, 'agent.renameMayFinish',
      now => ({ ...now, profiles: [{ ...top(), display_name: 'new' }, p1()] }),
      now => ({ ...now, profiles: [top(), { ...p1(), display_name: 'new' }] }),
    ],
    [
      'move', reserved, () => {
        mainPointer('finger')
        longPress(rowOf('p1'))
        fireEvent.click(document.querySelector('[data-agent-row-menu-item="moveUnder"]') as HTMLElement)
        fireEvent.click(document.querySelector('[data-move-target="top"]') as HTMLElement, { detail: 0 })
      }, 'agent.reparentMayFinish',
      now => ({ ...now, profiles: [top(), { ...p1(), display_name: 'new' }] }),
      now => ({ ...now, profiles: [top(), { ...p1(), parent_id: 'top' }] }),
    ],
    [
      'duplicate', reserved, () => choose('Duplicate'), 'agentTree.duplicateMayFinish',
      now => ({ ...now, profiles: [...now.profiles, profile('p7', 'C:/elsewhere', 7)] }),
      now => ({ ...now, profiles: [...now.profiles, profile('p8', 'C:/r', 8)] }),
    ],
  ]
  let error: ReturnType<typeof vi.spyOn>
  beforeEach(() => {
    error = vi.spyOn(console, 'error').mockImplementation(() => {})
  })
  afterEach(() => error.mockRestore())
  const calls = [clientMock.spawnProfile, clientMock.killAgent, clientMock.renameProfile, clientMock.reparentProfile]
  /** Every call of the row waits; what it gives ends the call with no answer. */
  const holdAnswers = () => {
    let lose = () => {}
    const held = () => new Promise<never>((_, reject) => (lose = () => reject(new OutcomeUnknownError('connection lost'))))
    for (const call of calls) call.mockImplementationOnce(held)
    clientMock.busCommand.mockImplementation(async (name: string) => (name === 'agent.duplicate' ? held() : { agents: [] }))
    return async () => {
      lose()
      await flush()
    }
  }
  afterEach(() => {
    vi.unstubAllGlobals()
    // The answers held once and not asked for.
    for (const call of calls) call.mockReset()
    clientMock.spawnProfile.mockImplementation(async () => ({ agent: { id: 'a' }, notices: [] }))
    for (const call of [clientMock.killAgent, clientMock.renameProfile, clientMock.reparentProfile]) call.mockImplementation(async () => undefined)
  })

  it.each(cases)('%s: the line stays while the lists do not show it, goes when they do, and does not come back', async (_what, before, start, key, unrelated, worked) => {
    useAgentStore.setState(before())
    render(<AgentList />)
    const lose = holdAnswers()
    start()
    await lose()
    expectLine(t(key))
    act(() => useAgentStore.setState(unrelated(before())))
    expectLine(t(key))
    act(() => useAgentStore.setState(worked(before())))
    expect(rowOf('p1')).not.toBeNull()
    expectNoLine()
    act(() => useAgentStore.setState(before()))
    expectNoLine()
  })

  it.each(cases)('%s: no line when the lists showed it before the answer was lost', async (_what, before, start, _key, _unrelated, worked) => {
    useAgentStore.setState(before())
    render(<AgentList />)
    const lose = holdAnswers()
    start()
    act(() => useAgentStore.setState(worked(before())))
    await lose()
    expect(refreshProfilesMock).toHaveBeenCalled()
    expectNoLine()
  })

  it('delete: a row that comes back has no line of the earlier delete', async () => {
    clientMock.deleteProfile.mockRejectedValueOnce(new OutcomeUnknownError('connection lost'))
    useAgentStore.setState(reserved())
    render(<AgentList />)
    choose('Delete')
    fireEvent.click(screen.getByTestId('agent-delete-confirm'))
    await flush()
    expectLine(t('agent.cancelReservedMayFinish'))
    act(() => useAgentStore.setState({ profiles: [top()] }))
    act(() => useAgentStore.setState(reserved()))
    expect(rowOf('p1')).not.toBeNull()
    expectNoLine()
  })

  // ADR-0576: the confirmed request names the incarnation the daemon answered with, which the row may not have shown at the press.
  it.each([
    ['the one the row showed', 1],
    ['a newer one than the row showed', 2],
  ])('a confirmed stop whose answer was lost goes by the incarnation it named: %s', async (_what, epoch) => {
    clientMock.killAgent.mockResolvedValueOnce({ reason: 'working', epoch }).mockRejectedValueOnce(new OutcomeUnknownError('connection lost'))
    const at = (epoch: number, type: 'Running' | 'Exiting' | 'Killed') => ({ ...running(), agents: [{ ...agent('p1', 'C:/r', { type }), epoch }] })
    useAgentStore.setState(at(1, 'Running'))
    render(
      <>
        <AgentList />
        <StopQuestion />
      </>,
    )
    choose('Stop')
    await flush()
    fireEvent.click(screen.getByTestId('agent-stop-confirm'))
    await flush()
    expect(clientMock.killAgent).toHaveBeenLastCalledWith('p1', { epoch })
    // The list the press saw, then the incarnation itself, up and on its way out.
    for (const says of [at(1, 'Running'), at(epoch, 'Running'), at(epoch, 'Exiting')]) {
      act(() => useAgentStore.setState(says))
      expectLine(t('agent.killMayFinish'))
    }
    act(() => useAgentStore.setState(at(epoch, 'Killed')))
    expectNoLine()
  })

  it('a refusal stays: the lists do not take it away', async () => {
    clientMock.killAgent.mockRejectedValueOnce(new Error('no such agent'))
    useAgentStore.setState(running())
    render(<AgentList />)
    choose('Stop')
    await flush()
    act(() => useAgentStore.setState(reserved()))
    expectLine(t('agent.killFailed', { err: 'Error: no such agent' }))
  })
})
