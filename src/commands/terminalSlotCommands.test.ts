// Plain terminals in the slot menu (ADR-0603): which rows New content ▸ Terminal has where, and what they ask the shell.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../api/clientFactory', () => ({ agentClient: {}, getAgentClient: vi.fn() }))

import './slotContentCommands'
import { setLanguage } from '../i18n'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { useSlotFocusRequest } from '../store/slotFocusRequestStore'
import { useTerminalPickerStore } from '../store/terminalPickerStore'
import { useViewStore } from '../store/viewStore'
import { fireAndForget } from './dispatch'
import { getCommand, run, runAsHuman } from './registry'
import { buildSlotMenu, type SlotMenuCtx } from './slotMenu'

const AT = { viewId: 'v1', slotId: 's1' }
const openTerminal = vi.fn()

beforeEach(() => {
  __resetKeyFailuresForTest()
  openTerminal.mockReset().mockResolvedValue({ id: 't1', state: { type: 'Running', epoch: 1 } })
  useViewStore.setState({ openTerminal, slotGenerations: { s1: 4 } })
  useSlotFocusRequest.setState({ request: null })
  useTerminalPickerStore.setState({ target: null })
})
afterEach(() => {
  setLanguage('en')
  document.body.innerHTML = ''
  delete document.documentElement.dataset.device
})

describe('New content ▸ Terminal', () => {
  const rows = (ctx: Partial<SlotMenuCtx>) =>
    buildSlotMenu('empty')
      .find(item => item.id === 'container:slot.newContent')!
      .children!.find(item => item.id === 'container:slot.newContent.terminal')!
      .children!.filter(row => row.shown?.({ ...AT, ...ctx }) ?? true)
      .map(row => row.label?.({ ...AT, ...ctx }) ?? row.title)

  it('has the two shells where this device opens them, and the open ones only while one is without a slot', () => {
    expect(rows({ opensShells: true })).toEqual(['PowerShell', 'Command Prompt'])
    expect(rows({ opensShells: true, unshownTerminals: true })).toEqual(['PowerShell', 'Command Prompt', 'Open terminals…'])
    expect(rows({ unshownTerminals: true })).toEqual(['Open terminals…'])
    expect(rows({})).toEqual([])
    setLanguage('ko')
    expect(rows({ opensShells: true, unshownTerminals: true })).toEqual(['PowerShell', '명령 프롬프트', '열린 터미널…']) // hangul-ok
  })

  it('on a phone one row leads to the picker, in any case, and there is no submenu', () => {
    const row = (ctx: Partial<SlotMenuCtx>) =>
      buildSlotMenu('empty')
        .find(item => item.id === 'container:slot.newContent')!
        .children!.filter(item => item.id === 'slot.fill.openTerminal' && item.shown!({ ...AT, ...ctx }))
        .map(item => item.label!({ ...AT, ...ctx }))
    expect([row({ phone: true }), rows({ phone: true }), row({ opensShells: true, unshownTerminals: true })]).toEqual([['Terminal…'], [], []])
    setLanguage('ko')
    expect(row({ phone: true })).toEqual(['터미널…']) // hangul-ok
  })

  it('a command says what it does where the menu does not stand round it', () => {
    expect(['slot.fill.powerShell', 'slot.fill.commandPrompt'].map(id => getCommand(id)!.title())).toEqual(['Open PowerShell', 'Open Command Prompt'])
  })
})

describe('opening one', () => {
  it.each([
    ['slot.fill.powerShell', 'PowerShell'],
    ['slot.fill.commandPrompt', 'Cmd'],
  ])('%s opens %s in the slot, which then gets the focus from where it was', async (id, shell) => {
    const before = document.body.appendChild(document.createElement('button'))
    before.focus()
    const opened = runAsHuman(id, AT)
    expect(openTerminal.mock.calls).toEqual([['v1', 's1', { shell }]])
    // Which terminal it is, only the answer says.
    expect(useSlotFocusRequest.getState().request).toBeNull()
    await opened
    expect(useSlotFocusRequest.getState().request).toEqual({ ...AT, terminalId: 't1', generation: 4, from: before })
  })

  it('a run that is no person\'s opens it too, answers its row and moves no focus', async () => {
    expect(await run('slot.fill.powerShell', AT)).toMatchObject({ id: 't1' })
    expect(useSlotFocusRequest.getState().request).toBeNull()
  })

  it("a refusal shows in this window's band and asks for no focus", async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    openTerminal.mockRejectedValue('64 terminals are open. Nothing was opened.')
    fireAndForget('slot.fill.powerShell', AT)
    await vi.waitFor(() => expect(keyFailures()).toMatchObject([{ commandId: 'slot.fill.powerShell', message: '64 terminals are open. Nothing was opened.' }]))
    expect(useSlotFocusRequest.getState().request).toBeNull()
    vi.restoreAllMocks()
  })

  it('a phone opens none: one that tries is told so, in the language of the page', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    document.documentElement.dataset.device = 'phone'
    setLanguage('ko')
    fireAndForget('slot.fill.commandPrompt', AT)
    await vi.waitFor(() => expect(keyFailures()).toMatchObject([{ commandId: 'slot.fill.commandPrompt', message: 'PC에서만 할 수 있습니다.' }])) // hangul-ok
    expect(openTerminal).not.toHaveBeenCalled()
    vi.restoreAllMocks()
  })

  it('"Open terminals…" opens the picker for that slot; all three need the slot', () => {
    run('slot.fill.openTerminal', AT)
    expect(useTerminalPickerStore.getState().target).toEqual(AT)
    for (const id of ['slot.fill.powerShell', 'slot.fill.commandPrompt', 'slot.fill.openTerminal']) expect(() => run(id, { viewId: 'v1' })).toThrow(/slotId required/)
  })
})
