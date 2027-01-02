
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
// ADR-0491: the launch-notice queue acknowledges through the client.
const busCommand = vi.hoisted(() => vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({ recorded: true })))
vi.mock('../api/clientFactory', () => ({ agentClient: { busCommand } }))

import { invoke } from '@tauri-apps/api/core'

import { tagShellRejection } from './tabCommands' // also registers the commands
import { CommandFailure, getCommand, run, runAsHuman } from './registry'
import { LaunchRefusedError, OutcomeUnknownError } from '../api/agentClient'
import { SHELL_SENT_OUTCOME_UNKNOWN } from '../api/tauriTransport'
import { useLaunchNoticeQueue } from '../lib/launchNoticeQueue'
import { useViewStore } from '../store/viewStore'
import type { CachedView, WindowTabsPayload } from '../store/viewStore'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { fireAndForget } from './dispatch'
import { askedLeave, register as registerPanel, type Registration } from '../slots/settings/leaveCheck'
import { __resetSettingsTabsForTest, registerSettingsTab, type OpenableSettingsTab } from '../slots/settings/settingsTabs'
import type { LayoutNode, WindowControlAction, WindowControlOutcome } from '../api/layoutTypes'
import { t } from '../i18n'
import managerSource from '../../src-tauri/src/layout/manager.rs?raw'

const POPUP = 'slot-popup-0a1b2c3d-1'
const POPUP_ID = '7d2f0b8e-1c3a-4f5e-9b6d-2a4c6e8f0a1b'

function payload(label: string, window_id: string, number: number, ids: string[], active: string): WindowTabsPayload {
  return {
    label,
    window_id,
    number,
    title: '',
    tabs: ids.map(id => ({ id, name: id.toUpperCase(), named: true, expanded: false })),
    active,
    version: 1,
  }
}

/**
 * Imitates the shell `list_tabs` — resolves the window argument like the shell resolver (digits only = number refused · persistent id · label). Refuses with `{code, message}`, like the shell (`list_tabs` in `src-tauri/src/commands/layout.rs`).
 */
function shellWith(...windows: WindowTabsPayload[]): void {
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd !== 'list_tabs') return undefined
    const arg = String((args as { window: string }).window).trim()
    const refusal = (code: string, message: string) => ({ code, message, retry: 'never' })
    if (/^\d+$/.test(arg)) throw refusal('INVALID_ARGUMENT', 'a window number is not accepted as a window argument — numbers are reused. Find that number\'s window_id in the details of window.list and pass it, or pass the window (label) of a layout.get row')
    const hit = windows.find(w => w.label === arg || w.window_id === arg)
    if (!hit) throw refusal('CONFLICT', `window not found: ${arg}`)
    return hit
  })
}

const createTabSpy = vi.fn(async () => 'new-view')
const switchTabSpy = vi.fn(async () => undefined)
const closeTabSpy = vi.fn(async () => undefined)
const NEW_WINDOW = { window: 'slot-popup-0a1b2c3d-1', window_id: '7d2f0b8e-1c3a-4f5e-9b6d-2a4c6e8f0a1b', number: 2 }
const createWindowSpy = vi.fn(async () => NEW_WINDOW)
/** Imitates the shell `window_control` answer — every field is set (booleans true, `ui` too), so it shows whether each command trimmed it to the bus answer shape. `close` is main = hide. */
const controlWindowSpy = vi.fn(
  async (window: string, action: WindowControlAction, ifEmpty?: boolean): Promise<WindowControlOutcome> => ({
    deferred: true,
    pending: true,
    shown_all: true,
    focused: true,
    close: action !== 'close' ? null : window === 'main' ? 'hidden_all' : ifEmpty ? 'kept' : 'closed',
    ui: 'building',
  }),
)
const renameTabSpy = vi.fn(async () => undefined)

const origHash = window.location.hash

beforeEach(() => {
  vi.mocked(invoke).mockReset()
  vi.mocked(invoke).mockImplementation(async () => undefined)
  createTabSpy.mockClear()
  switchTabSpy.mockClear()
  closeTabSpy.mockClear()
  createWindowSpy.mockClear()
  controlWindowSpy.mockClear()
  renameTabSpy.mockClear()
  window.location.hash = '#/' // main window context
  useViewStore.setState({
    windows: {},
    createTab: createTabSpy,
    switchTab: switchTabSpy,
    closeTab: closeTabSpy,
    createWindow: createWindowSpy,
    controlWindow: controlWindowSpy,
    renameTab: renameTabSpy,
  })
})
afterEach(() => {
  window.location.hash = origHash
})

describe('tabCommands routing (window resolution)', () => {
  it('tab.create (window omitted) → createTab(this window=main, undefined)', () => {
    run('tab.create')
    expect(createTabSpy).toHaveBeenCalledWith('main', undefined)
  })

  it('tab.create (window/name given) → createTab(that window, name)', () => {
    run('tab.create', { window: 'slot-popup-2', name: 'My Tab' })
    expect(createTabSpy).toHaveBeenCalledWith('slot-popup-2', 'My Tab')
  })

  it('tab.create (name with leading/trailing spaces) → createTab(that window, trimmed name)', () => {
    run('tab.create', { window: 'slot-popup-2', name: '  My Tab  ' })
    expect(createTabSpy).toHaveBeenCalledWith('slot-popup-2', 'My Tab')
  })

  it('tab.create (blank name) → throw (createTab not called)', () => {
    expect(() => run('tab.create', { name: '   ' })).toThrow()
    expect(createTabSpy).not.toHaveBeenCalled()
  })

  it('tab.create (name omitted · window given) → createTab(that window, undefined) — automatic name', () => {
    run('tab.create', { window: 'slot-popup-2' })
    expect(createTabSpy).toHaveBeenCalledWith('slot-popup-2', undefined)
  })

  it('tab.switch (view given) → switchTab(this window, view)', () => {
    run('tab.switch', { view: 'v7' })
    expect(switchTabSpy).toHaveBeenCalledWith('main', 'v7')
  })

  it('tab.switch (view missing) → throw', () => {
    expect(() => run('tab.switch')).toThrow()
  })

  it('tab.close (view given) → closeTab(this window, view)', () => {
    run('tab.close', { view: 'v3' })
    expect(closeTabSpy).toHaveBeenCalledWith('main', 'v3')
  })

  // ── ★S4-F1★ — view omitted = the active tab of the window the shell resolved ──
  it('tab.close (window label · view omitted) → closes the active tab of that window (not the current webview active)', async () => {
    shellWith(payload('main', 'main', 1, ['mv'], 'mv'), payload(POPUP, POPUP_ID, 2, ['pv'], 'pv'))
    await run('tab.close', { window: POPUP })
    // ★Had it been the bug, it would close with main's active (mv), giving a (popup, mv) mismatch → backend ViewNotFound★.
    expect(closeTabSpy).toHaveBeenCalledWith(POPUP, 'pv')
  })

  it('tab.close (window_id · view omitted) → closes with the label the shell resolved and the active tab of that window', async () => {
    shellWith(payload('main', 'main', 1, ['mv'], 'mv'), payload(POPUP, POPUP_ID, 2, ['pv'], 'pv'))
    await run('tab.close', { window: POPUP_ID })
    expect(invoke).toHaveBeenCalledWith('list_tabs', { window: POPUP_ID })
    expect(closeTabSpy).toHaveBeenCalledWith(POPUP, 'pv')
  })

  it('tab.close (window and view both omitted) → closes the active tab of this webview window (main)', async () => {
    shellWith(payload('main', 'main', 1, ['mv'], 'mv'))
    await run('tab.close')
    expect(closeTabSpy).toHaveBeenCalledWith('main', 'mv')
  })

  it('tab.close (window number · view omitted) → throws the shell refusal (does not close)', async () => {
    shellWith(payload('main', 'main', 1, ['mv'], 'mv'), payload(POPUP, POPUP_ID, 2, ['pv'], 'pv'))
    await expect(run('tab.close', { window: '2' })).rejects.toThrow(/^\[tab\.close\] a window number/)
    expect(closeTabSpy).not.toHaveBeenCalled()
  })

  it('tab.close (unknown window · view omitted) → throws the shell refusal', async () => {
    shellWith(payload('main', 'main', 1, ['mv'], 'mv'))
    await expect(run('tab.close', { window: 'slot-popup-9' })).rejects.toThrow(/window not found: slot-popup-9/)
    expect(closeTabSpy).not.toHaveBeenCalled()
  })

  // ── ★tab.rename(ADR-0057)★ ──
  it('tab.rename (view/name given) → renameTab(view, trimmed name)', () => {
    run('tab.rename', { view: 'v7', name: '  My Tab  ' })
    expect(renameTabSpy).toHaveBeenCalledWith('v7', 'My Tab')
  })

  it('tab.rename (view missing) → throw (renameTab not called)', () => {
    expect(() => run('tab.rename', { name: 'x' })).toThrow()
    expect(renameTabSpy).not.toHaveBeenCalled()
  })

  it('tab.rename (name missing) → throw', () => {
    expect(() => run('tab.rename', { view: 'v1' })).toThrow()
    expect(renameTabSpy).not.toHaveBeenCalled()
  })

  it('tab.rename (blank name) → throw (loud fail before invoke)', () => {
    expect(() => run('tab.rename', { view: 'v1', name: '   ' })).toThrow()
    expect(renameTabSpy).not.toHaveBeenCalled()
  })

  it('window.create → createWindow() · answer = {window, window_id, number}', async () => {
    await expect(run('window.create')).resolves.toEqual(NEW_WINDOW)
    expect(createWindowSpy).toHaveBeenCalledTimes(1)
  })

  it('window.close (window omitted) → window_control close(this window=main) · answer = bus-spelled outcome', async () => {
    await expect(run('window.close')).resolves.toEqual({ outcome: 'HiddenAll' })
    expect(controlWindowSpy).toHaveBeenCalledWith('main', 'close', false, 'command')
  })

  it('window.close (popout window_id) → answer outcome = Closed', async () => {
    await expect(run('window.close', { window: POPUP_ID })).resolves.toEqual({ outcome: 'Closed' })
    expect(controlWindowSpy).toHaveBeenCalledWith(POPUP_ID, 'close', false, 'command')
  })

  it('window.close (if_empty = true · window_id) → sends ifEmpty along · answer outcome = Kept', async () => {
    await expect(run('window.close', { window: POPUP_ID, if_empty: true })).resolves.toEqual({ outcome: 'Kept' })
    expect(controlWindowSpy).toHaveBeenCalledWith(POPUP_ID, 'close', true, 'command')
  })

  // ADR-0456 decision 5: only a person's hide may show the first-hide notice — the human entry point (the title-bar button's path)
  //   hides as `user`, the LLM entry point (`__engramCmd` · the bus bridge) as `command` even when it names a request.
  it('window.close: the human entry point hides as user, the LLM entry point as command', async () => {
    await runAsHuman('window.close', {})
    expect(controlWindowSpy).toHaveBeenLastCalledWith('main', 'close', false, 'user')
    await run('window.close', {})
    expect(controlWindowSpy).toHaveBeenLastCalledWith('main', 'close', false, 'command')
    await run('window.close', {}, { requestId: 'r1' })
    expect(controlWindowSpy).toHaveBeenLastCalledWith('main', 'close', false, 'command')
  })

  it('window.close: a human mark forged through the LLM entry point still hides as command', async () => {
    await run('window.close', {}, { human: true })
    expect(controlWindowSpy).toHaveBeenLastCalledWith('main', 'close', false, 'command')
  })

  it('window.close (if_empty = true · window omitted) → throw — falling back to this window label, the shell finds nothing', () => {
    for (const w of [undefined, null]) {
      expect(() => run('window.close', { window: w, if_empty: true })).toThrow(/^\[window\.close\] if_empty requires window/)
    }
    expect(controlWindowSpy).not.toHaveBeenCalled()
  })

  it('window.close (if_empty not a boolean) → throw', () => {
    for (const ifEmpty of ['true', 1]) {
      expect(() => run('window.close', { window: POPUP_ID, if_empty: ifEmpty })).toThrow(
        /^\[window\.close\] if_empty must be a boolean/,
      )
    }
    expect(controlWindowSpy).not.toHaveBeenCalled()
  })

  // ── Window state commands — the same ids and the same answer shapes as the shell bus (TRD S26-window-chrome §6-1 · §6-4) ──
  it.each([
    ['window.minimize', 'minimize', {}],
    ['window.maximize', 'maximize', { deferred: true }],
    ['window.unmaximize', 'unmaximize', { deferred: true }],
    ['window.raise', 'raise', { shown_all: true, focused: true, pending: true }],
  ] as const)('%s → window_control %s (that window) · answer = only the bus answer fields', async (id, action, answer) => {
    await expect(run(id, { window: POPUP_ID })).resolves.toEqual(answer)
    expect(controlWindowSpy).toHaveBeenCalledWith(POPUP_ID, action)
    await run(id)
    expect(controlWindowSpy).toHaveBeenLastCalledWith('main', action)
  })

  it.each([
    ['window.hideAll', 'hide_all', {}],
    ['window.showAll', 'show_all', { focused: true, ui: 'building' }],
  ] as const)('%s → window_control %s · does not pick a window by the window argument and fills this window label', async (id, action, answer) => {
    window.location.hash = `#/popup?window=${POPUP}`
    for (const w of [undefined, null, 'main', POPUP_ID]) {
      controlWindowSpy.mockClear()
      await expect(run(id, { window: w })).resolves.toEqual(answer)
      expect(controlWindowSpy).toHaveBeenCalledWith(POPUP, action)
    }
  })

  it.each(['window.hideAll', 'window.showAll'])('%s also throws when the given window is empty or not a string', id => {
    for (const w of ['', '   ', 2]) {
      expect(() => run(id, { window: w })).toThrow(new RegExp(`^\\[${id.replace('.', '\\.')}\\] window must be a non-empty`))
    }
    expect(controlWindowSpy).not.toHaveBeenCalled()
  })

  // ADR-0580: which of the two it is, the shell reads.
  it('window.toggleFullScreen → window_control toggle_full_screen of this window, main or a pop-out, whatever the arguments; a refusal keeps its reason', async () => {
    for (const label of ['main', POPUP]) {
      if (label !== 'main') window.location.hash = `#/popup?window=${label}`
      controlWindowSpy.mockClear()
      await expect(run('window.toggleFullScreen', { window: 'other', slotId: 's' })).resolves.toEqual({})
      expect(controlWindowSpy).toHaveBeenCalledExactlyOnceWith(label, 'toggle_full_screen')
    }
    controlWindowSpy.mockRejectedValueOnce('a minimized window — first window.raise')
    await expect(run('window.toggleFullScreen')).rejects.toThrow('[window.toggleFullScreen] a minimized window — first window.raise')
  })

  it('window state commands do not fold an empty window into this window either', () => {
    expect(() => run('window.maximize', { window: '  ' })).toThrow(/^\[window\.maximize\] window must be a non-empty/)
    expect(controlWindowSpy).not.toHaveBeenCalled()
  })

  it.each(['window.minimize', 'window.maximize', 'window.unmaximize', 'window.raise', 'window.hideAll', 'window.showAll'])(
    '%s: a shell refusal (string) is thrown as an Error carrying the command name',
    async id => {
      controlWindowSpy.mockRejectedValueOnce('a window number is not accepted as a window argument')
      const err = await Promise.resolve(run(id, { window: POPUP_ID })).catch((e: unknown) => e)
      expect(err).toBeInstanceOf(Error)
      expect((err as Error).message).toBe(`[${id}] a window number is not accepted as a window argument`)
    },
  )

  it('a shell refusal (string) of window.close is also thrown as an Error carrying the command name', async () => {
    controlWindowSpy.mockRejectedValueOnce('window not found: w-9')
    const err = await Promise.resolve(run('window.close', { window: 'w-9', if_empty: true })).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(Error)
    expect((err as Error).message).toBe('[window.close] window not found: w-9')
  })

  // ── An empty window argument is not folded into this window ──
  it('window: undefined → falls back to this window (main)', () => {
    run('window.close', { window: undefined })
    expect(controlWindowSpy).toHaveBeenCalledWith('main', 'close', false, 'command')
  })

  it('window: null → falls back to this window (main) like undefined', () => {
    run('window.close', { window: null })
    expect(controlWindowSpy).toHaveBeenCalledWith('main', 'close', false, 'command')
  })

  it('throws an error with the command prefix even when window is a BigInt or a cyclic object', () => {
    const circular: Record<string, unknown> = {}
    circular.self = circular
    for (const w of [1n, circular]) {
      expect(() => run('tab.create', { window: w })).toThrow(/^\[tab\.create\] window/)
    }
    expect(createTabSpy).not.toHaveBeenCalled()
  })

  it('window empty string · blank only → throw (not folded into this window)', () => {
    for (const w of ['', '   ']) {
      expect(() => run('window.close', { window: w })).toThrow(/^\[window\.close\] window must be a non-empty string/)
      expect(() => run('tab.create', { window: w })).toThrow(/^\[tab\.create\] window/)
    }
    expect(controlWindowSpy).not.toHaveBeenCalled()
    expect(createTabSpy).not.toHaveBeenCalled()
  })

  it('throws when window is not a string (a number)', async () => {
    expect(() => run('tab.switch', { window: 2, view: 'v1' })).toThrow(/^\[tab\.switch\] window/)
    await expect(run('tab.close', { window: 2 })).rejects.toThrow(/^\[tab\.close\] window/)
    await expect(run('tab.next', { window: 2 })).rejects.toThrow(/^\[tab\.next\] window/)
    expect(switchTabSpy).not.toHaveBeenCalled()
    expect(closeTabSpy).not.toHaveBeenCalled()
    expect(invoke).not.toHaveBeenCalled()
  })
})

// ── ★layout.setSlotContent variant shape validation (FIX LOW)★ ─────────────────────────────────────────
// What this suite blocks: a malformed value like {type:'agent'} (agent_id missing) passing the registry and blowing up late in Rust
// deserialization — loud fail before invoke.
describe('layout.setSlotContent variant shape validation', () => {
  const setSlotContentSpy = vi.fn(async () => undefined)
  beforeEach(() => {
    setSlotContentSpy.mockClear()
    useViewStore.setState({ setSlotContent: setSlotContentSpy })
  })

  it('agent variant without agent_id → throw (loud fail at the registry boundary, before invoke)', () => {
    expect(() =>
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'agent' } }),
    ).toThrow(/agent_id/)
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  it('agent variant whose agent_id is a non-string (number) → throw', () => {
    expect(() =>
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'agent', agent_id: 42 } }),
    ).toThrow(/agent_id/)
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  it('agent variant whose agent_id is an empty string → throw', () => {
    expect(() =>
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'agent', agent_id: '' } }),
    ).toThrow(/agent_id/)
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  it('an unknown type still throws (whitelist)', () => {
    expect(() =>
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'bogus' } }),
    ).toThrow(/SlotContent variant/)
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  it('a valid agent variant (agent_id string) → routed to setSlotContent', () => {
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'agent', agent_id: 'a-1' } })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's1', { type: 'agent', agent_id: 'a-1' })
  })

  it('unit variants (empty/agent_list) pass without extra fields', () => {
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'empty' } })
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's2', content: { type: 'agent_list' } })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's1', { type: 'empty' })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's2', { type: 'agent_list' })
  })

  it('the reference_graph unit variant passes the whitelist · its tag folds to the declared spelling', () => {
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'reference_graph' } })
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's2', content: { type: 'Reference_Graph' } })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's1', { type: 'reference_graph' })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's2', { type: 'reference_graph' })
  })

  // ADR-0462
  it('the settings variant passes the whitelist with its tab · its tag folds to the declared spelling', () => {
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'settings', tab: 'pc_connection' } })
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's2', content: { type: 'Settings', tab: 'pc_connection' } })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's1', { type: 'settings', tab: 'pc_connection' })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's2', { type: 'settings', tab: 'pc_connection' })
  })

  it('a settings variant without a string tab → throw', () => {
    expect(() => run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'settings' } })).toThrow(/tab/)
    expect(() =>
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'settings', tab: '' } }),
    ).toThrow(/tab/)
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  it.each(['preset_palette', 'peers'])('the removed kind %s is refused by the whitelist', type => {
    expect(() => run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type } })).toThrow(/SlotContent variant/)
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  // ★Case-insensitive acceptance + normalization to the declared spelling★: the tag flowing to the store and backend must be the declared spelling of the SlotContent union, not the caller's (wire bytes identical).
  it('type accepted case-insensitively → normalized to the declared spelling and routed', () => {
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'EMPTY' } })
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's2', content: { type: 'Agent_List' } })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's1', { type: 'empty' })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's2', { type: 'agent_list' })
  })

  it('agent variant folds only the tag and carries agent_id as is', () => {
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'Agent', agent_id: 'A-1' } })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's1', { type: 'agent', agent_id: 'A-1' })
  })

  // ── Usage slot (TRD S21 usage-limit-slot §1-8) — show_* is a boolean when present · a missing field is that slot's current value (the shell serde default when none) ──
  it('usage variant — show_* booleans as is · missing fields of an unknown slot are passed on unfilled · the tag is folded', () => {
    run('layout.setSlotContent', {
      viewId: 'v1',
      slotId: 's1',
      content: { type: 'Usage', show_claude: false, show_codex: true },
    })
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's2', content: { type: 'usage', show_codex: false } })
    run('layout.setSlotContent', { viewId: 'v1', slotId: 's3', content: { type: 'usage' } })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's1', { type: 'usage', show_claude: false, show_codex: true })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's2', { type: 'usage', show_codex: false })
    expect(setSlotContentSpy).toHaveBeenCalledWith('v1', 's3', { type: 'usage' })
  })

  it('usage variant — ids in capitals are the same slot: missing show fields are filled from it', () => {
    const [view, slot] = ['0f8fad5b-d9cb-469f-a165-70867728950e', '7c9e6679-7425-40de-944b-e07fc1f90ae7']
    const layout: LayoutNode = { type: 'slot', id: slot, content: { type: 'usage', show_claude: false, show_codex: false } }
    useViewStore.setState({ layouts: { [view]: { layout } as never } })
    try {
      run('layout.setSlotContent', { viewId: view.toUpperCase(), slotId: slot.toUpperCase(), content: { type: 'usage', show_codex: true } })
      expect(setSlotContentSpy.mock.calls).toEqual([[view, slot, { type: 'usage', show_claude: false, show_codex: true }]])
    } finally {
      useViewStore.setState({ layouts: {} })
    }
  })

  // Must give the same result as the bus `layout.setSlotContent` (merge inside the shell lock) — so the two LLM paths do not diverge (TRD §3 #20).
  it('usage variant — missing show fields of a slot that is already usage are filled with the current value · given fields as is', () => {
    const layout: LayoutNode = {
      type: 'split',
      id: 'sp',
      dir: 'left_right',
      ratio: 0.5,
      a: { type: 'slot', id: 'u1', content: { type: 'usage', show_claude: false, show_codex: false } },
      b: { type: 'slot', id: 'e1', content: { type: 'empty' } },
    }
    useViewStore.setState({ layouts: { v1: { layout } as never } })
    try {
      run('layout.setSlotContent', { viewId: 'v1', slotId: 'u1', content: { type: 'usage', show_codex: true } })
      run('layout.setSlotContent', { viewId: 'v1', slotId: 'u1', content: { type: 'usage' } })
      // A slot that is not usage now is not merged — the shell reads missing fields as true.
      run('layout.setSlotContent', { viewId: 'v1', slotId: 'e1', content: { type: 'usage', show_claude: false } })
      expect(setSlotContentSpy.mock.calls).toEqual([
        ['v1', 'u1', { type: 'usage', show_claude: false, show_codex: true }],
        ['v1', 'u1', { type: 'usage', show_claude: false, show_codex: false }],
        ['v1', 'e1', { type: 'usage', show_claude: false }],
      ])
    } finally {
      useViewStore.setState({ layouts: {} })
    }
  })

  it('usage variant — throw before invoke when show_* is not a boolean', () => {
    for (const bad of ['false', 0, null, {}]) {
      expect(() =>
        run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'usage', show_claude: bad } }),
      ).toThrow(/show_claude of the usage variant must be a boolean/)
      expect(() =>
        run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'usage', show_codex: bad } }),
      ).toThrow(/show_codex of the usage variant must be a boolean/)
    }
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  it.each([
    [{ type: 'agent' }, 'agent variant requires a string agent_id'],
    [{ type: 'agent_presets', agent_id: '' }, 'agent_presets variant requires a string agent_id'],
    [{ type: 'settings', tab: 3 }, 'settings variant requires a string tab'],
    [{ type: 'library', number: 1.5 }, 'library variant requires an integer number'],
    [{ type: 'library', number: '1' }, 'library variant requires an integer number'],
    [{ type: 'usage', show_codex: 1 }, 'show_codex of the usage variant must be a boolean'],
  ])('a refused shape names the command, the field and what was sent: %j', (content, reason) => {
    expect(() => run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content })).toThrow(
      new CommandFailure('INVALID_ARGUMENT', `[layout.setSlotContent] ${reason} (got: ${JSON.stringify(content)})`),
    )
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })

  it('library and agent_presets variants pass the whitelist with their field', () => {
    for (const content of [{ type: 'library', number: 2 }, { type: 'agent_presets', agent_id: 'a-1' }]) {
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content })
      expect(setSlotContentSpy).toHaveBeenLastCalledWith('v1', 's1', content)
    }
  })

  it('only the letter case is folded — a different spelling still throws', () => {
    expect(() =>
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'agentlist' } }),
    ).toThrow(/SlotContent variant/)
    expect(() =>
      run('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'Emptyy' } }),
    ).toThrow(/SlotContent variant/)
    expect(setSlotContentSpy).not.toHaveBeenCalled()
  })
})

// Tab order and active tab are based on the shell answer (list_tabs) — the web store is not consulted.
describe('tab.next (Ctrl+Tab cycling)', () => {
  it('several tabs → cycles to the right (switch to the tab after active)', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b', 'c'], 'a'))
    await run('tab.next')
    expect(invoke).toHaveBeenCalledWith('list_tabs', { window: 'main' })
    expect(switchTabSpy).toHaveBeenCalledWith('main', 'b')
  })

  it('last tab active → wraps to the first tab', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'b'))
    await run('tab.next')
    expect(switchTabSpy).toHaveBeenCalledWith('main', 'a')
  })

  it('1 tab → no-op (switch not called)', async () => {
    shellWith(payload('main', 'main', 1, ['a'], 'a'))
    await run('tab.next')
    expect(switchTabSpy).not.toHaveBeenCalled()
  })

  it('moves by the shell answer even when the web store does not have that window', async () => {
    useViewStore.setState({ windows: {} })
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'a'))
    await run('tab.next')
    expect(switchTabSpy).toHaveBeenCalledWith('main', 'b')
  })

  it('window label → moves in that window', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'a'), payload(POPUP, POPUP_ID, 2, ['p', 'q'], 'q'))
    await run('tab.next', { window: POPUP })
    expect(switchTabSpy).toHaveBeenCalledWith(POPUP, 'p')
  })

  it('window_id → moves by the label the shell resolved', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'a'), payload(POPUP, POPUP_ID, 2, ['p', 'q'], 'p'))
    await run('tab.next', { window: POPUP_ID })
    expect(invoke).toHaveBeenCalledWith('list_tabs', { window: POPUP_ID })
    expect(switchTabSpy).toHaveBeenCalledWith(POPUP, 'q')
  })

  it('window number → throws the shell refusal (does not move)', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'a'), payload(POPUP, POPUP_ID, 2, ['p', 'q'], 'p'))
    await expect(run('tab.next', { window: '2' })).rejects.toThrow(/^\[tab\.next\] a window number/)
    expect(switchTabSpy).not.toHaveBeenCalled()
  })

  it('unknown window → throws the shell refusal', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'a'))
    await expect(run('tab.next', { window: 'slot-popup-9' })).rejects.toThrow(/window not found: slot-popup-9/)
    expect(switchTabSpy).not.toHaveBeenCalled()
  })
})

// T-395: what the shell refuses reaches a bus caller with the code that the shell's own commands give for it.
describe('a window argument the shell refuses', () => {
  const failureOf = (id: string, args: Record<string, unknown>) => Promise.resolve(run(id, args)).then(() => 'it went through', (e: unknown) => e)

  it.each([
    ['tab.next', {}],
    ['tab.previous', {}],
    ['tab.switchByIndex', { index: 1 }],
    ['tab.switchByIndex', { last: true }],
  ])('%s %j: a number is INVALID_ARGUMENT, a window that is not there CONFLICT', async (id, args) => {
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'a'), payload(POPUP, POPUP_ID, 2, ['p', 'q'], 'p'))
    const number = await failureOf(id, { ...args, window: '2' })
    expect(number).toBeInstanceOf(CommandFailure)
    expect(number).toMatchObject({ code: 'INVALID_ARGUMENT', message: expect.stringContaining(`[${id}] a window number is not accepted`) })
    for (const gone of ['slot-popup-9', '0f8fad5b-d9cb-469f-a165-70867728950e']) {
      const missing = await failureOf(id, { ...args, window: gone })
      expect(missing).toBeInstanceOf(CommandFailure)
      expect(missing).toMatchObject({ code: 'CONFLICT', message: `[${id}] window not found: ${gone}` })
    }
    expect(switchTabSpy).not.toHaveBeenCalled()
  })

  it.each([
    ['a text', 'refused (test)', 'refused (test)'],
    ['an Error', new Error('refused (test)'), 'refused (test)'],
    ['an object without a code', { why: 'refused (test)' }, '{"why":"refused (test)"}'],
  ])('a refusal without a code stays a plain error that says it: %s', async (_what, refusal, said) => {
    const failure = await tagShellRejection('x.y', Promise.reject(refusal)).catch((e: unknown) => e)
    expect(failure).toBeInstanceOf(Error)
    expect(failure).not.toBeInstanceOf(CommandFailure)
    expect((failure as Error).message).toBe(`[x.y] ${said}`)
  })
})

describe('tab.close by a person, refused by the shell', () => {
  /** The shell refuses the close; `view` = its answer about the tab, `tabs` = this window's then. */
  function refuse(refusal: string, view: 'known' | string, tabs: string[]): void {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === 'get_view' && view !== 'known') throw view
      return cmd === 'list_tabs' ? payload('main', 'main', 1, tabs, tabs[0]) : undefined
    })
    closeTabSpy.mockRejectedValueOnce(refusal)
  }
  const outcome = async (args: Record<string, unknown>) => {
    const err = await (runAsHuman('tab.close', args) as Promise<unknown>).then(
      () => 'it went through',
      (e: unknown) => e,
    )
    return { message: err instanceof Error ? err.message : err, quiet: getCommand('tab.close')!.quietKeyFailures!(err) }
  }

  it.each([
    ['closed already: only the log says so', 'view not found: v1', 'view not found: v1', ['v2'], { message: 'view not found: v1', quiet: true }],
    ['moved to another window: told in plain words', 'view not found: v1', 'known', ['v2'], { message: t('tab.movedAway'), quiet: false }],
    ['still here: the refusal', 'view not found: v1', 'known', ['v1'], { message: 'view not found: v1', quiet: false }],
    ['the shell does not say where it is: the refusal', 'view not found: v1', 'poisoned lock (test)', ['v2'], { message: 'view not found: v1', quiet: false }],
    ['refused for another reason: the refusal', 'refused (test)', 'view not found: v1', ['v2'], { message: 'refused (test)', quiet: false }],
  ])('%s', async (_what, refusal, view, tabs, expected) => {
    refuse(refusal, view, tabs)
    expect(await outcome({ view: 'v1' })).toEqual(expected)
  })

  it('with no tab named: a pop-out gone with its last tab is closed already; a window that never was is told', async () => {
    window.location.hash = `#/popup?window=${POPUP}`
    shellWith(payload('main', 'main', 1, ['mv'], 'mv'))
    expect(await outcome({})).toEqual({ message: `[tab.close] window not found: ${POPUP}`, quiet: true })
    expect(await outcome({ window: 'slot-popup-9' })).toEqual({ message: '[tab.close] window not found: slot-popup-9', quiet: false })
  })

  it("the shell's words for what is not found are the ones read here", () => {
    for (const what of ['view', 'slot', 'window']) expect(managerSource).toContain(`#[error("${what} not found: {0}")]`)
  })
})

describe('tab.previous (Ctrl+Shift+Tab cycling)', () => {
  it('several tabs → switches to the tab before the active one', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b', 'c'], 'c'))
    await run('tab.previous')
    expect(switchTabSpy).toHaveBeenCalledWith('main', 'b')
  })

  it('first tab active → wraps to the last tab', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b', 'c'], 'a'))
    await run('tab.previous')
    expect(switchTabSpy).toHaveBeenCalledWith('main', 'c')
  })

  it('1 tab → no-op (switch not called)', async () => {
    shellWith(payload('main', 'main', 1, ['a'], 'a'))
    await run('tab.previous')
    expect(switchTabSpy).not.toHaveBeenCalled()
  })

  it('window_id → moves in that window by the label the shell resolved', async () => {
    shellWith(payload('main', 'main', 1, ['a', 'b'], 'a'), payload(POPUP, POPUP_ID, 2, ['p', 'q', 'r'], 'p'))
    await run('tab.previous', { window: POPUP_ID })
    expect(switchTabSpy).toHaveBeenCalledWith(POPUP, 'r')
  })
})

describe('tab.switchByIndex (Ctrl+1 to Ctrl+9)', () => {
  const ids = (count: number) => Array.from({ length: count }, (_, i) => `t${i + 1}`)

  it('index counts from 1 in the shell tab order', async () => {
    shellWith(payload('main', 'main', 1, ['x', 'a', 'm'], 'x'))
    await expect(run('tab.switchByIndex', { index: 1 })).resolves.toEqual({ switched: true })
    expect(switchTabSpy).toHaveBeenLastCalledWith('main', 'x')
    await run('tab.switchByIndex', { index: 3 })
    expect(switchTabSpy).toHaveBeenLastCalledWith('main', 'm')
  })

  it('no tab at that index → nothing happens, and the answer says so', async () => {
    shellWith(payload('main', 'main', 1, ids(3), 't1'))
    await expect(run('tab.switchByIndex', { index: 4 })).resolves.toEqual({ switched: false })
    expect(switchTabSpy).not.toHaveBeenCalled()
  })

  it.each([3, 12])('last = the last of %i tabs', async count => {
    shellWith(payload('main', 'main', 1, ids(count), 't1'))
    await expect(run('tab.switchByIndex', { last: true })).resolves.toEqual({ switched: true })
    expect(switchTabSpy).toHaveBeenCalledWith('main', `t${count}`)
  })

  it('window given → that window', async () => {
    shellWith(payload('main', 'main', 1, ids(3), 't1'), payload(POPUP, POPUP_ID, 2, ['p', 'q'], 'p'))
    await run('tab.switchByIndex', { index: 2, window: POPUP })
    expect(switchTabSpy).toHaveBeenCalledWith(POPUP, 'q')
  })

  it.each([{}, { last: false }, { index: 0 }, { index: 1.5 }, { index: '2' }, { last: 'true' }, { index: 1, last: true }])(
    'refuses %j as INVALID_ARGUMENT before asking the shell',
    async args => {
      const err = await Promise.resolve(run('tab.switchByIndex', args)).catch((e: unknown) => e)
      expect(err).toBeInstanceOf(CommandFailure)
      expect((err as CommandFailure).code).toBe('INVALID_ARGUMENT')
      expect(invoke).not.toHaveBeenCalled()
    },
  )
})

// ADR-0348 · ADR-0491: `agent.spawnInto` reads the widened `spawn_into` answer — it answers `{agent_id, notices}`, the launch
//   notices and a refusal's block reasons go to the screen's launch consumer, and a structured refusal is a typed error.
describe('agent.spawnInto — the spawn_into answer and refusal', () => {
  function shellSpawn(reply: (args: unknown) => unknown): void {
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd !== 'spawn_into') return undefined
      return reply(args)
    })
  }

  beforeEach(() => {
    busCommand.mockClear()
    useLaunchNoticeQueue.setState({ pending: [], entries: [], hosts: 1 })
  })
  afterEach(() => {
    useLaunchNoticeQueue.setState({ pending: [], entries: [], hosts: 0 })
  })

  // ADR-0491 · failure-reporting rule e: the LLM caller reads the rows a person sees, in the shell bus agent.spawnInto's shape.
  it('answers {agent_id, notices} and hands the notices over', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const row = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, text: 'Notice: …' }
    shellSpawn(() => ({ agent_id: 'a1', notices: [row], notice_token: null, notices_changed: false }))
    await expect(run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' })).resolves.toEqual({
      agent_id: 'a1',
      notices: [{ ...row, line: null }],
    })
    expect(info).toHaveBeenCalledWith('[launchNotices] agent=a1 count=1 codes=folder-listing-partial')
    expect(useLaunchNoticeQueue.getState().entries.map((e) => e.agentId)).toEqual(['a1'])
    expect(busCommand).not.toHaveBeenCalled()
    info.mockRestore()
  })

  // ADR-0491 decision 1: the answer's token reaches the popup queue with the rows. ADR-0503 d2: a changed empty set comes with no
  //   token — the daemon recorded it — and still drops a set waiting for that agent.
  it('the notice_token goes to the popup queue with the rows; a changed empty set acknowledges nothing and drops a waiting set', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const row = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, text: 'Notice: …' }
    shellSpawn(() => ({ agent_id: 'a1', notices: [row], notice_token: 'tok-1', notices_changed: true }))
    await run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' })
    expect(useLaunchNoticeQueue.getState().entries.map((e) => [e.agentId, e.token])).toEqual([['a1', 'tok-1']])
    expect(busCommand).not.toHaveBeenCalled()
    const waiting = { agentId: 'a2', notices: [{ ...row, line: null }], token: 'old', revision: 1 }
    useLaunchNoticeQueue.setState({ pending: [waiting] })
    shellSpawn(() => ({ agent_id: 'a2', notices: [], notice_token: null, notices_changed: true }))
    await expect(run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' })).resolves.toEqual({ agent_id: 'a2', notices: [] })
    expect(busCommand).not.toHaveBeenCalled()
    expect(useLaunchNoticeQueue.getState().pending).toEqual([])
    expect(useLaunchNoticeQueue.getState().entries.map((e) => e.agentId)).toEqual(['a1'])
    info.mockRestore()
  })

  it('a launch block rejects with LaunchRefusedError carrying the reasons and the created agent', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    shellSpawn(() => {
      throw {
        message: 'launch refused',
        launch_blocked: { reasons: [reason] },
        created_agent_id: 'a9',
        live_agent_id: null,
        notices: [],
      }
    })
    const err = await (run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' }) as Promise<unknown>).then(
      () => null,
      (e: unknown) => e,
    )
    expect(err).toBeInstanceOf(LaunchRefusedError)
    expect((err as LaunchRefusedError).message).toBe('launch refused')
    expect((err as LaunchRefusedError).blocked).toEqual({ reasons: [reason] })
    expect((err as LaunchRefusedError).createdAgentId).toBe('a9')
    // The bus agent.spawn refusal's code and args: created and asleep = INTERNAL with the agent and the reasons.
    expect((err as LaunchRefusedError).code).toBe('INTERNAL')
    expect((err as LaunchRefusedError).args).toEqual({ reasons: [reason], agent_id: 'a9' })
    expect(info).toHaveBeenCalledWith('[launchBlocked] agent=new created=a9 reasons=1 codes=preset-cycle')
    expect(busCommand).not.toHaveBeenCalled()
    info.mockRestore()
  })

  // ADR-0348: a reason row that does not read is dropped by the reader — the refusal stays the typed error with its other fields.
  it('a block reason that does not read leaves the refusal typed, with the created agent', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    shellSpawn(() => {
      throw {
        message: 'launch refused',
        launch_blocked: { reasons: [{ kind: 'broken', item: 42, via: [], code: 'yaml-syntax', args: {} }] },
        created_agent_id: 'a9',
        live_agent_id: null,
        notices: [],
      }
    })
    const err = await (run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' }) as Promise<unknown>).then(
      () => null,
      (e: unknown) => e,
    )
    expect(err).toBeInstanceOf(LaunchRefusedError)
    expect((err as LaunchRefusedError).blocked).toEqual({ reasons: [] })
    expect((err as LaunchRefusedError).createdAgentId).toBe('a9')
    expect(warn).toHaveBeenCalledTimes(1)
    info.mockRestore()
    warn.mockRestore()
  })

  it("a refusal without structure is an Error with the shell's text", async () => {
    shellSpawn(() => {
      throw { message: 'no such window', launch_blocked: null, created_agent_id: null, live_agent_id: null, notices: [] }
    })
    const err = await (run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' }) as Promise<unknown>).then(
      () => null,
      (e: unknown) => e,
    )
    expect(err).toBeInstanceOf(Error)
    expect(err).not.toBeInstanceOf(LaunchRefusedError)
    expect(err).not.toBeInstanceOf(CommandFailure)
    expect((err as Error).message).toBe('no such window')
  })

  // The timeout text is `reply_timeout_text` of `src-tauri/src/daemon_client/link/errors.rs` (`tauriTransport.test.ts` pins the two together).
  it.each([
    ['the link dropped after the send', SHELL_SENT_OUTCOME_UNKNOWN],
    ['the reply timeout', 'daemon reply timeout — the connection is alive but the daemon sent no reply (over 150s)'],
  ])("a lost answer (%s) is an OutcomeUnknownError that reads as the plain Error did; a click's band shows no error", async (_label, message) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    shellSpawn(() => {
      throw { message, launch_blocked: null, created_agent_id: null, live_agent_id: null, notices: [] }
    })
    const args = { cwd: 'C:/w', harness: 'claude', window: 'main' }
    const err = await (run('agent.spawnInto', args) as Promise<unknown>).then(
      () => null,
      (e: unknown) => e,
    )
    expect(err).toBeInstanceOf(OutcomeUnknownError)
    expect((err as Error).message).toBe(message)
    expect(String(err)).toBe(`Error: ${message}`)
    __resetKeyFailuresForTest()
    fireAndForget('agent.spawnInto', args)
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
    expect(keyFailures()[0]).toMatchObject({ commandId: 'agent.spawnInto', message: null })
    __resetKeyFailuresForTest()
    warn.mockRestore()
  })

  it('a spawn that was not sent stays a plain Error', async () => {
    const message = 'daemon disconnected — command not sent (safe to resend)'
    shellSpawn(() => {
      throw { message, launch_blocked: null, created_agent_id: null, live_agent_id: null, notices: [] }
    })
    const err = await (run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' }) as Promise<unknown>).then(
      () => null,
      (e: unknown) => e,
    )
    expect((err as Error).message).toBe(message)
    expect(err).not.toBeInstanceOf(OutcomeUnknownError)
  })

  it("a start that was not placed is a CONFLICT with the live agent and its rows; the rows go over, unacknowledged", async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const row = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, text: 'Notice: …' }
    shellSpawn(() => {
      throw {
        message: 'placement failed — agent a2 is running',
        launch_blocked: null,
        created_agent_id: null,
        live_agent_id: 'a2',
        notices: [row],
      }
    })
    const err = await (run('agent.spawnInto', { cwd: 'C:/w', harness: 'claude', window: 'main' }) as Promise<unknown>).then(
      () => null,
      (e: unknown) => e,
    )
    expect(err).toBeInstanceOf(CommandFailure)
    expect((err as CommandFailure).message).toBe('placement failed — agent a2 is running')
    expect((err as CommandFailure).code).toBe('CONFLICT')
    expect((err as CommandFailure).args).toEqual({ agent_id: 'a2', notices: [{ ...row, line: null }] })
    expect(info).toHaveBeenCalledWith('[launchNotices] agent=a2 count=1 codes=folder-listing-partial')
    // A refusal carries no token: the rows are shown and never acknowledged (the set shows again on the next launch).
    expect(useLaunchNoticeQueue.getState().entries.map((e) => e.agentId)).toEqual(['a2'])
    expect(busCommand).not.toHaveBeenCalled()
    info.mockRestore()
  })
})

// ADR-0512: a person's tab close, pop-out close and settings switch are in-page leaves — asked about through `runAsHuman` with the targets
//   resolved before the prompt; agents (`run`) never ask.
describe('the in-page leave seam (person)', () => {
  const dirty: Registration = {
    commit: () => {},
    hasPendingEdits: () => true,
    inFlight: () => [],
  }
  const cached = (slotId: string, content: Record<string, unknown> = { type: 'empty' }) =>
    ({ layout: { type: 'slot', id: slotId, content } }) as unknown as CachedView
  const tabsOf = (ids: string[]) => ids.map(id => ({ id, name: id, named: true, expanded: false }))
  let unregister: () => void = () => {}
  beforeEach(() => {
    unregister = registerPanel('s1', dirty)
  })
  afterEach(() => {
    askedLeave()?.settle(false)
    unregister()
    __resetSettingsTabsForTest()
    useViewStore.setState({ layouts: {} })
  })

  it('tab.close (view omitted): asks about the active tab resolved before the prompt and closes that tab even if another became active', async () => {
    shellWith(payload(POPUP, POPUP_ID, 2, ['v1', 'v2'], 'v1'))
    useViewStore.setState({ layouts: { v1: cached('s1'), v2: cached('s2') } })
    const result = runAsHuman('tab.close', { window: POPUP }) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual(['s1']))
    shellWith(payload(POPUP, POPUP_ID, 2, ['v1', 'v2'], 'v2'))
    askedLeave()!.settle(true)
    await result
    expect(closeTabSpy).toHaveBeenCalledWith(POPUP, 'v1')
  })

  it('tab.close cancelled closes nothing', async () => {
    useViewStore.setState({ layouts: { v1: cached('s1') } })
    const result = runAsHuman('tab.close', { view: 'v1' }) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()).not.toBeNull())
    askedLeave()!.settle(false)
    await expect(result).resolves.toBeUndefined()
    expect(closeTabSpy).not.toHaveBeenCalled()
  })

  it('window.close of a pop-out: asks about every slot of its tabs, then closes that window by its window_id', async () => {
    useViewStore.setState({
      windows: { [POPUP]: { windowId: POPUP_ID, number: 2, tabs: tabsOf(['v1', 'v2']), active: 'v1', version: 1 } },
      layouts: { v1: cached('s0'), v2: cached('s1') },
    })
    // A panel in the other tab (not the active one) is asked about too.
    const unregisterOther = registerPanel('s0', dirty)
    const result = runAsHuman('window.close', { window: POPUP }) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId).sort()).toEqual(['s0', 's1']))
    unregisterOther()
    expect(controlWindowSpy).not.toHaveBeenCalled()
    askedLeave()!.settle(true)
    await result
    expect(controlWindowSpy).toHaveBeenCalledWith(POPUP_ID, 'close', false, 'user')
  })

  it("main's close (hide all) and the automatic if_empty close never ask", async () => {
    useViewStore.setState({
      windows: {
        main: { windowId: 'main', number: 1, tabs: tabsOf(['v1']), active: 'v1', version: 1 },
        [POPUP]: { windowId: POPUP_ID, number: 2, tabs: tabsOf(['v2']), active: 'v2', version: 1 },
      },
      layouts: { v1: cached('s1'), v2: cached('s1') },
    })
    await runAsHuman('window.close', { window: 'main' })
    await runAsHuman('window.close', { window: POPUP_ID, if_empty: true })
    expect(askedLeave()).toBeNull()
    expect(controlWindowSpy.mock.calls).toEqual([
      ['main', 'close', false, 'user'],
      [POPUP_ID, 'close', true, 'user'],
    ])
  })

  it.each([
    ['tab.close', (view: string) => ({ view })],
    ['layout.setSlotContent', (view: string, slot: string) => ({ viewId: view, slotId: slot, content: { type: 'empty' } })],
    ['window.close', () => ({ window: POPUP_ID.toUpperCase() })],
  ])('%s with ids in capitals asks about the same slots', async (id, args) => {
    const [view, slot] = ['0f8fad5b-d9cb-469f-a165-70867728950e', '7c9e6679-7425-40de-944b-e07fc1f90ae7']
    useViewStore.setState({
      windows: { [POPUP]: { windowId: POPUP_ID, number: 2, tabs: tabsOf([view]), active: view, version: 1 } },
      layouts: { [view]: cached(slot, { type: 'settings', tab: 'pc_connection' }) },
    })
    const unregisterPanel = registerPanel(slot, dirty)
    try {
      const result = runAsHuman(id, args(view.toUpperCase(), slot.toUpperCase())) as Promise<unknown>
      await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual([slot]))
      askedLeave()!.settle(false)
      await expect(result).resolves.toBeUndefined()
    } finally {
      unregisterPanel()
    }
  })

  it('layout.setSlotContent: a settings slot switched to another panel asks; the same shown panel again does not; an agent never asks', async () => {
    const panel = (id: string, order: number) => ({ id, title: () => id, order, panel: () => null }) as unknown as OpenableSettingsTab
    registerSettingsTab(panel('pc_connection', 1))
    registerSettingsTab(panel('other', 2))
    const setSlotContent = vi.fn(async () => undefined)
    useViewStore.setState({ layouts: { v1: cached('s1', { type: 'settings', tab: 'pc_connection' }) }, setSlotContent })
    const to = (content: Record<string, unknown>) => ({ viewId: 'v1', slotId: 's1', content })

    await runAsHuman('layout.setSlotContent', to({ type: 'settings', tab: 'pc_connection' }))
    expect(askedLeave()).toBeNull()
    expect(setSlotContent).toHaveBeenCalledTimes(1)

    await run('layout.setSlotContent', to({ type: 'empty' }))
    expect(askedLeave()).toBeNull()
    expect(setSlotContent).toHaveBeenCalledTimes(2)

    const result = runAsHuman('layout.setSlotContent', to({ type: 'settings', tab: 'other' })) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual(['s1']))
    expect(setSlotContent).toHaveBeenCalledTimes(2)
    askedLeave()!.settle(true)
    await result
    expect(setSlotContent).toHaveBeenLastCalledWith('v1', 's1', { type: 'settings', tab: 'other' })
  })
})

describe('a person\'s command the shell refuses keeps the focus in the text field of the panel it leaves there', () => {
  const setSlotContent = vi.fn(async () => undefined)
  it.each([
    ['tab.close', { window: POPUP, view: 'v1' }, closeTabSpy],
    ['window.close', { window: POPUP }, controlWindowSpy],
    ['layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'empty' } }, setSlotContent],
  ])('%s', async (id, args, spy) => {
    const frame = document.createElement('div')
    frame.className = 'engram-slot-frame'
    frame.dataset.slotId = 's1'
    const field = document.createElement('input')
    frame.append(field)
    document.body.append(frame)
    const unregister = registerPanel('s1', {
      commit: () => {},
      hasPendingEdits: () => false,
      inFlight: () => [],
    })
    const { setSlotContent: original } = useViewStore.getState()
    useViewStore.setState({
      windows: { [POPUP]: { windowId: POPUP_ID, number: 2, tabs: [{ id: 'v1', name: 'v1', named: true, expanded: false }], active: 'v1', version: 1 } },
      layouts: { v1: { layout: { type: 'slot', id: 's1', content: { type: 'settings', tab: 'pc_connection' } } } as unknown as CachedView },
      setSlotContent,
    })
    try {
      field.focus()
      spy.mockRejectedValueOnce(new Error('refused (test)'))
      await expect(runAsHuman(id, args)).rejects.toThrow('refused (test)')
      expect(document.activeElement).toBe(field)
    } finally {
      unregister()
      frame.remove()
      useViewStore.setState({ layouts: {}, setSlotContent: original })
    }
  })
})

// ADR-0448: the webview `agent.spawnInto` speaks the bus words — `harness` · `mode` reach the shell's `spawn_into` under those names.
describe('agent.spawnInto → spawn_into', () => {
  // The shell answers `spawn_into` with the agent and its notices (ADR-0491).
  beforeEach(() => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) =>
      cmd === 'spawn_into' ? { agent_id: 'a1', notices: [], notice_token: null, notices_changed: false } : undefined,
    )
  })

  it('passes harness as given and mode in its declared spelling, under the shell argument names harness · mode', async () => {
    await run('agent.spawnInto', { cwd: 'C:/work', harness: 'codex', mode: 'streamjson' })
    expect(invoke).toHaveBeenCalledWith('spawn_into', {
      window: 'main',
      tab: null,
      slot: null,
      harness: 'codex',
      mode: 'StreamJson',
      cwd: 'C:/work',
    })
  })

  it('no mode goes as null — the harness default', async () => {
    await run('agent.spawnInto', { cwd: 'C:/work', harness: 'claude' })
    expect(invoke).toHaveBeenCalledWith('spawn_into', expect.objectContaining({ harness: 'claude', mode: null }))
  })

  it('a missing or blank harness throws before the spawn, as in agent.spawn', () => {
    for (const harness of [undefined, null, ' ', 3]) {
      expect(() => run('agent.spawnInto', { cwd: 'C:/work', harness })).toThrow(/^\[agent\.spawnInto\] harness is required/)
    }
    expect(invoke).not.toHaveBeenCalledWith('spawn_into', expect.anything())
  })

  it('an invalid mode throws before the spawn', () => {
    expect(() => run('agent.spawnInto', { cwd: 'C:/work', harness: 'claude', mode: 'json' })).toThrow(/^\[agent\.spawnInto\] invalid mode: json/)
    expect(invoke).not.toHaveBeenCalledWith('spawn_into', expect.anything())
  })
})
