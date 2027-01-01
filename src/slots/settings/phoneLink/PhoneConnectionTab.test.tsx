// The PC connection tab of a phone (ADR-0552 · ADR-0553) — over the real stores and the real `phoneLink.*` commands, with the shell's invokes and the daemon
// call as fakes. Measures: adding a PC from the page, the PC's row with its state and ⋮, this phone's ID and a new one, the methods sent as a whole, a change
// the shell refused said in its dialog or in the popup, a wrong value at its field, and the other PCs read from the PC without a way to add one.

import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PhoneLinkState } from '../../../../src-tauri/bindings/PhoneLinkState'

const shell = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: shell.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
const client = vi.hoisted(() => {
  const heard = new Set<(s: string) => void>()
  return {
    heard,
    connectionState: 'connected',
    connectionBand: null as unknown,
    connectionError: null,
    onConnectionStateChange(cb: (s: string) => void) {
      heard.add(cb)
      cb(client.connectionState)
      return () => heard.delete(cb)
    },
    peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
  } as {
    heard: Set<(s: string) => void>
    connectionState: string
    connectionBand: unknown
    connectionError: null
    onConnectionStateChange(cb: (s: string) => void): () => void
    peerCommand: ReturnType<typeof vi.fn<(name: string, args: Record<string, unknown>) => Promise<unknown>>>
  }
})
const control = vi.hoisted(() => ({ start: vi.fn(async () => undefined as unknown) }))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client, getDaemonControl: () => control }))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { en } from '../../../i18n/en'
import { registerPhoneLinkCommands } from '../../../commands/phoneLinkCommands'
import { run } from '../../../commands/registry'
import { BusCommandError } from '../../../api/agentClient'
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { forgetNotices, raised } from '../../../components/ui/testing/notices'
import { pressButton } from '../../../components/ui/testing/pressButton'
import { answerBack } from '../../../device/backLayers'
import { usePeerStore } from '../../../store/peerStore'
import { hasNoPc, usePhoneLinkStore } from '../../../store/phoneLinkStore'
import { groupId } from '../pcLink/peerUi'
import { advance, click, daemon, isOff, pc, state, type } from '../pcLink/testing/dialogFixtures'
import { focusCalls, WITHOUT_SCROLL } from '../pcLink/testing/focusCalls'
import { SettingsPanelHost } from '../SettingsPanelHost'
import { NoPcAdded } from './NoPcAdded'
import PhoneConnectionTab from './PhoneConnectionTab'
import { PhoneLinkDialogHost } from './PhoneLinkDialogHost'
import { PC_ID, PHONE_ID, phoneState, thePc } from './testing/phoneLinkState'

registerPhoneLinkCommands()

const el = (id: string) => screen.getByTestId(id)
const calls = (name: string) => shell.invoke.mock.calls.filter(c => c[0] === name).map(c => c[1])
const refuse = (why: string) => shell.invoke.mockRejectedValueOnce(why)

async function mount(link: Partial<PhoneLinkState> = {}) {
  usePhoneLinkStore.setState({ link: phoneState(link), pcSilent: false, dialog: null })
  render(
    <>
      <div className="engram-slot-frame" data-slot-id="s1">
        {/* As the ⋮ of the slot and the list of tabs, which come before the page. */}
        <button />
        <SettingsPanelHost slotId="s1">
          <PhoneConnectionTab />
        </SettingsPanelHost>
      </div>
      <PhoneLinkDialogHost />
    </>,
  )
  await act(async () => {})
}
async function menu(item: string) {
  await click(el('phone-pc-more'))
  await click(document.querySelector<HTMLElement>(`[data-phone-pc-menu-item="${item}"]`)!)
  await advance(MODAL_GUARD_MS)
}
const connection = (s: string, band: unknown = null) =>
  act(() => {
    client.connectionState = s
    client.connectionBand = band
    for (const cb of [...client.heard]) cb(s)
  })

beforeEach(() => {
  vi.useFakeTimers()
  forgetNotices()
  let version = 1
  shell.invoke.mockReset().mockImplementation(async (name: string, args: Record<string, never>) => {
    const now = usePhoneLinkStore.getState().link!
    const next = { ...now, version: ++version }
    if (name === 'phone_link_set_pc') return { ...next, pc: { ...thePc(), ...(args as object) } }
    if (name === 'phone_link_remove_pc') return { ...next, pc: null }
    if (name === 'phone_link_set_methods') return { ...next, methods: args.methods }
    return next
  })
  control.start.mockReset().mockResolvedValue(undefined)
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
  client.connectionState = 'connected'
  client.connectionBand = null
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('the PC', () => {
  it('with none, [Add PC] takes the pasted ID, a name and an address, and the row stands for it then', async () => {
    await mount({ pc: null })
    expect(el('phone-pc').textContent).toContain('No PC added yet.')
    // The band would cover this [Add PC] to say the same.
    expect(usePhoneLinkStore.getState().saying).toBe(1)
    expect(screen.queryByTestId('pc-others')).toBeNull()
    await click(el('phone-pc-add'))
    await advance(MODAL_GUARD_MS)
    expect(isOff(el('phone-pc-save'))).toBe(true)
    type(el('phone-pc-id'), 'b'.repeat(12))
    expect(el('phone-pc-overlay').textContent).toContain('That is not a valid ID. Paste all 64 characters.')
    type(el('phone-pc-id'), PHONE_ID)
    expect(el('phone-pc-overlay').textContent).toContain('That ID belongs to this phone.')
    expect(isOff(el('phone-pc-save'))).toBe(true)
    type(el('phone-pc-id'), groupId(PC_ID).toUpperCase())
    type(el('phone-pc-name'), 'desk')
    type(el('phone-pc-address'), ' 10.0.2.2:47199 ')
    await click(el('phone-pc-save'))
    expect(calls('phone_link_set_pc')).toEqual([{ id: PC_ID, name: 'desk', address: '10.0.2.2:47199' }])
    expect(screen.queryByTestId('phone-pc-overlay')).toBeNull()
    expect(el('phone-pc-row').textContent).toContain('desk')
    expect(screen.queryByTestId('phone-pc-add')).toBeNull()
    expect(usePhoneLinkStore.getState().saying).toBe(0)
  })

  it('added, its [Add PC] goes and the focus is on the ⋮ of the PC', async () => {
    await mount({ pc: null })
    pressButton(el('phone-pc-add'))
    await advance(MODAL_GUARD_MS)
    type(el('phone-pc-id'), PC_ID)
    await click(el('phone-pc-save'))
    expect(screen.queryByTestId('phone-pc-add')).toBeNull()
    expect(document.activeElement).toBe(el('phone-pc-more'))
  })

  it('added from the empty screen of a slot, the focus is on what the slot holds then', async () => {
    function Slot() {
      return (
        <div className="engram-slot-frame" data-slot-id="s1">
          {usePhoneLinkStore(hasNoPc) ? <NoPcAdded /> : <button data-testid="held" />}
        </div>
      )
    }
    usePhoneLinkStore.setState({ link: phoneState({ pc: null }), pcSilent: false, dialog: null })
    render(
      <>
        <button />
        <Slot />
        <PhoneLinkDialogHost />
      </>,
    )
    pressButton(el('no-pc-add'))
    await advance(MODAL_GUARD_MS)
    type(el('phone-pc-id'), PC_ID)
    await click(el('phone-pc-save'))
    expect(screen.queryByTestId('no-pc-add')).toBeNull()
    expect(document.activeElement).toBe(el('held'))
  })

  it('an address that is none is said at its field and never sent; a refusal of the shell shows in the dialog; what was typed stays', async () => {
    await mount({ pc: null })
    await click(el('phone-pc-add'))
    await advance(MODAL_GUARD_MS)
    type(el('phone-pc-id'), PC_ID)
    type(el('phone-pc-address'), 'nowhere')
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el('phone-pc-save'))
    expect(el('phone-pc-address-error').textContent).toBe(en.pcLink.badAddress)
    expect(within(el('phone-pc-overlay')).queryByRole('status')).toBeNull()
    expect(calls('phone_link_set_pc')).toEqual([])
    expect((el('phone-pc-address') as HTMLInputElement).value).toBe('nowhere')
    type(el('phone-pc-address'), '192.168.0.7:47120')
    expect(screen.queryByTestId('phone-pc-address-error')).toBeNull()
    refuse('disk full')
    await click(el('phone-pc-save'))
    expect(within(el('phone-pc-overlay')).getByRole('status').textContent).toBe(en.ui.commandFailed)
    expect((el('phone-pc-address') as HTMLInputElement).value).toBe('192.168.0.7:47120')
    expect(raised()).toEqual([])
    vi.restoreAllMocks()
  })

  it.each([
    ['a control character', `desk${String.fromCharCode(9)}top`, 'phone-pc-name-error', en.phone.nameCharacters],
    ['more than 64 characters', 'n'.repeat(65), 'phone-pc-name-error', en.phone.nameTooLong.replace('{max}', '64')],
  ])('a name with %s is said at its field and never sent', async (_name, name, error, words) => {
    await mount()
    await menu('edit')
    type(el('phone-pc-name'), name)
    expect(el(error).textContent).toBe(words)
    expect(isOff(el('phone-pc-save'))).toBe(true)
    await click(el('phone-pc-save'))
    expect(calls('phone_link_set_pc')).toEqual([])
    type(el('phone-pc-name'), 'my desk @ home')
    expect(screen.queryByTestId(error)).toBeNull()
    await click(el('phone-pc-save'))
    expect(calls('phone_link_set_pc')).toMatchObject([{ name: 'my desk @ home' }])
  })

  it.each(['add', 'edit'] as const)('Back closes the dialog as [Cancel] does, but not while the shell writes: %s', async kind => {
    await mount(kind === 'add' ? { pc: null } : {})
    const open = async () => {
      if (kind === 'add') await click(el('phone-pc-add'))
      else await menu('edit')
      await advance(MODAL_GUARD_MS)
    }
    await open()
    act(() => void answerBack())
    expect(screen.queryByTestId('phone-pc-overlay')).toBeNull()
    expect(calls('phone_link_set_pc')).toEqual([])

    await open()
    if (kind === 'add') type(el('phone-pc-id'), PC_ID)
    type(el('phone-pc-name'), 'other')
    let refused = (_: string) => {}
    shell.invoke.mockImplementationOnce(() => new Promise((_, reject) => (refused = reject)))
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el('phone-pc-save'))
    act(() => expect(answerBack()).toBe(true))
    expect(el('phone-pc-overlay')).toBeTruthy()
    await act(async () => refused('disk full'))
    act(() => void answerBack())
    expect(screen.queryByTestId('phone-pc-overlay')).toBeNull()
    vi.restoreAllMocks()
  })

  it('its row says how the connection stands, in the words of the band', async () => {
    await mount()
    expect(el('phone-pc-row').querySelector('[data-online]')?.textContent).toBe('Connected')
    connection('down', { kind: 'access_off' })
    expect(el('phone-pc-row').querySelector('[data-online]')?.textContent).toBe('Phone access is turned off on the PC.')
    connection('down')
    expect(el('phone-pc-row').querySelector('[data-online]')?.textContent).toBe('Connecting to desk…')
  })

  // The band has the same buttons, but it can be closed; in these states nothing else would ask the PC again while the app stays in front.
  it.each<[string, unknown, Partial<PhoneLinkState>, string | null]>([
    ['removed', { kind: 'not_added', removed: true }, {}, 'Ask again'],
    ['not reached', { kind: 'not_connected', refused: false }, { failed_tries: 3 }, 'Try again'],
    ['refused without a word about this phone', { kind: 'not_connected', refused: true }, {}, 'Try again'],
    ['the phone cannot link', null, { endpoint: 'failed' }, 'Try again'],
    ['a PC to update', { kind: 'other_version', older: 'pc' }, {}, 'Try again'],
    ['this app to update', { kind: 'other_version', older: 'app' }, {}, null],
    ['waiting to be added', { kind: 'not_added', removed: false }, {}, null],
    ['access off', { kind: 'access_off' }, {}, null],
    ['connecting', null, {}, null],
  ])('%s: its row has the way on', async (_name, band, link, button) => {
    await mount(link)
    connection('down', band)
    expect(screen.queryByTestId('phone-pc-ask')?.textContent ?? null).toBe(button)
  })

  it('[Ask again] in its row asks the PC again; a change that could not be saved is said in the popup', async () => {
    await mount()
    connection('down', { kind: 'not_added', removed: true })
    refuse('disk full')
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el('phone-pc-ask'))
    expect(raised()).toEqual([en.ui.commandFailed])
    await click(el('phone-pc-ask'))
    expect(calls('phone_link_ask_again')).toHaveLength(2)
    expect(control.start).not.toHaveBeenCalled()
    vi.restoreAllMocks()
  })

  it('[Try again] in its row is the one start of every reconnect, and is off while it runs', async () => {
    let done = (_: unknown) => {}
    control.start.mockImplementation(() => new Promise(resolve => (done = resolve)))
    await mount({ failed_tries: 3 })
    connection('down', { kind: 'not_connected', refused: false })
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      await click(el('phone-pc-ask'))
      expect([el('phone-pc-ask').textContent, isOff(el('phone-pc-ask'))]).toEqual(['Try again', true])
      await click(el('phone-pc-ask'))
      expect(control.start).toHaveBeenCalledTimes(1)
      act(() => void vi.advanceTimersByTime(SHOW_AFTER_MS))
      expect([el('phone-pc-ask').textContent, isOff(el('phone-pc-ask'))]).toEqual(['Retrying…', true])
      await act(async () => done(undefined))
      expect([el('phone-pc-ask').textContent, isOff(el('phone-pc-ask'))]).toEqual(['Try again', false])
    } finally {
      vi.useRealTimers()
    }
  })

  it.each<[string, unknown, Partial<PhoneLinkState>]>([
    ['Ask again', { kind: 'not_added', removed: true }, {}],
    ['Try again', { kind: 'not_connected', refused: false }, { failed_tries: 3 }],
  ])('a press of [%s] that worked takes the button away and leaves the focus in its row', async (label, band, link) => {
    await mount(link)
    connection('down', band)
    act(() => el('phone-pc-ask').focus())
    await click(el('phone-pc-ask'))
    expect(document.activeElement?.textContent).toBe(label)
    connection('connected')
    expect(screen.queryByTestId('phone-pc-ask')).toBeNull()
    expect(document.activeElement).toBe(el('phone-pc-more'))
  })

  it('a button that goes by itself with the focus hands it on without scrolling the page', async () => {
    await mount()
    connection('down', { kind: 'not_added', removed: true })
    act(() => el('phone-pc-ask').focus())
    expect(focusCalls(() => connection('connected'))).toEqual(WITHOUT_SCROLL)
    expect(document.activeElement).toBe(el('phone-pc-more'))
  })

  it('a button that goes while the focus is elsewhere leaves it there', async () => {
    await mount()
    connection('down', { kind: 'not_added', removed: true })
    act(() => el('phone-new-id').focus())
    connection('connected')
    expect(document.activeElement).toBe(el('phone-new-id'))
  })

  // The commands change the PC while a dialog about it is open.
  const now = (over: Partial<PhoneLinkState>) =>
    act(() => usePhoneLinkStore.getState().receive(phoneState({ version: usePhoneLinkStore.getState().link!.version + 1, ...over })))
  const OTHER = thePc({ id: 'f'.repeat(64), name: 'laptop' })

  it.each<[string, Partial<PhoneLinkState>[]]>([
    ['another PC at once', [{ pc: OTHER }]],
    ['no PC, then another one', [{ pc: null }, { pc: OTHER }]],
  ])('the question before Remove goes with the PC it was about: %s', async (_name, steps) => {
    await mount()
    await menu('remove')
    expect(screen.getByRole('alertdialog').textContent).toContain('desk')
    for (const step of steps) now(step)
    expect(el('phone-pc-row').textContent).toContain('laptop')
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('Edit… goes with the PC it was about, so saving cannot bring that one back; new words about the same PC leave it open', async () => {
    await mount()
    await menu('edit')
    now({ failed_tries: 1 })
    expect(el('phone-pc-overlay')).toBeTruthy()
    now({ pc: OTHER })
    expect(screen.queryByTestId('phone-pc-overlay')).toBeNull()
    expect(usePhoneLinkStore.getState().dialog).toBeNull()
  })

  it('Edit… changes the name and the address of the same ID', async () => {
    await mount({ pc: thePc({ address: '10.0.2.2:1' }) })
    await menu('edit')
    expect(el('phone-pc-id').textContent).toBe(groupId(PC_ID))
    expect(isOff(el('phone-pc-save'))).toBe(true)
    // A phone has no External direct connection to use the address with.
    expect(el('phone-pc-address-help').textContent).toBe('Leave it empty to find it automatically.')
    type(el('phone-pc-address'), '')
    await click(el('phone-pc-save'))
    expect(calls('phone_link_set_pc')).toEqual([{ id: PC_ID, name: 'desk', address: null }])
  })

  it('Remove… asks once; a change that could not be saved is told there, and the PC stays', async () => {
    await mount()
    await menu('remove')
    refuse('disk full')
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    expect(el('phone-pc-remove-confirm').hasAttribute('data-danger')).toBe(true)
    await click(el('phone-pc-remove-confirm'))
    expect(screen.getByRole('alertdialog').textContent).toContain(en.ui.commandFailed)
    expect(raised()).toEqual([])
    await click(el('phone-pc-remove-confirm'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(el('phone-pc').textContent).toContain('No PC added yet.')
    // Its row went with the focus.
    expect(focusCalls(() => vi.advanceTimersByTime(20))).toEqual(WITHOUT_SCROLL)
    expect(document.activeElement).toBe(el('phone-pc-add'))
    vi.restoreAllMocks()
  })
})

describe('a copy that failed', () => {
  it.each([
    ['Copy ID of the PC, under its group', () => menu('copy-id'), 'phone-pc', en.pcLink.copyFailed],
    ["[Copy] of this phone's ID, beside it", () => click(within(el('phone-this')).getByRole('button', { name: en.peers.copy })), 'phone-this', en.peers.copyFailed],
  ])('%s: it says so for a moment', async (_name, copy, group, words) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText: () => Promise.reject(new Error('denied')) } })
    try {
      await mount()
      await copy()
      expect(within(el(group)).getByText(words)).toBeTruthy()
      await advance(1500)
      expect(within(el(group)).queryByText(words)).toBeNull()
    } finally {
      vi.unstubAllGlobals()
      warn.mockRestore()
    }
  })
})

describe('this phone', () => {
  it('shows its whole ID, what went wrong with it, and that the PC has to add a new one', async () => {
    await mount({ id_changed: true, problem: 'the key was damaged' })
    expect(el('phone-my-id').textContent).toBe(groupId(PHONE_ID))
    expect(el('phone-problem').textContent).toBe('A problem on this phone: the key was damaged')
    expect(el('phone-pc-row').textContent).toContain('It has to be added again on desk.')
  })

  it('makes a new ID after one question', async () => {
    await mount()
    await click(el('phone-new-id'))
    await advance(MODAL_GUARD_MS)
    expect(calls('phone_link_new_id')).toHaveLength(0)
    // ui-rules R34: red is for what removes something.
    expect(el('phone-new-id').hasAttribute('data-danger')).toBe(false)
    expect(el('phone-new-id-confirm').hasAttribute('data-danger')).toBe(false)
    await click(el('phone-new-id-confirm'))
    expect(calls('phone_link_new_id')).toHaveLength(1)
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('a new ID that could not be made: the question stays and says so, the popup once it was closed meanwhile', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount()
    await click(el('phone-new-id'))
    await advance(MODAL_GUARD_MS)
    refuse('disk full')
    await click(el('phone-new-id-confirm'))
    expect(within(screen.getByRole('alertdialog')).getByRole('status').textContent).toBe(en.ui.commandFailed)
    expect(raised()).toEqual([])
    let refused = (_: string) => {}
    shell.invoke.mockImplementationOnce(() => new Promise((_, reject) => (refused = reject)))
    await click(el('phone-new-id-confirm'))
    await click(el('phone-new-id-cancel'))
    await act(async () => refused('disk full'))
    expect(raised()).toEqual([en.ui.commandFailed])
    vi.restoreAllMocks()
  })
})

describe('the methods', () => {
  it('the relay field is named by its label and described by the help line above it, as on the PC', async () => {
    await mount()
    const input = within(el('phone-methods')).getByRole('textbox', { name: 'Server address' }) as HTMLInputElement
    expect(input).toBe(el('phone-relay-value'))
    expect(input.placeholder).toBe('Default server')
    expect(input.getAttribute('aria-describedby')).toBe(el('phone-relay-value-help').id)
    expect(el('phone-relay-value-help').textContent).toBe(
      'Leave empty to use n0’s public servers. If you run your own, enter its address (https://…).',
    )
    expect(input.compareDocumentPosition(el('phone-relay-value-help')) & Node.DOCUMENT_POSITION_PRECEDING).not.toBe(0)
  })

  it('a switch sends all of them, with the value on screen', async () => {
    await mount({ methods: { lan: true, relay_on: false, relay: 'https://r.example' } })
    await click(el('phone-method-relay'))
    await click(el('phone-method-lan'))
    await act(async () => {})
    expect(calls('phone_link_set_methods')).toEqual([
      { methods: { lan: true, relay_on: true, relay: 'https://r.example' } },
      { methods: { lan: false, relay_on: true, relay: 'https://r.example' } },
    ])
  })

  it('an address no server can have is said at its field and never sent; the text stays', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount()
    type(el('phone-relay-value'), 'relay')
    fireEvent.blur(el('phone-relay-value'))
    await act(async () => {})
    expect(el('phone-relay-value-error').textContent).toBe(en.pcLink.badServer)
    expect((el('phone-relay-value') as HTMLInputElement).value).toBe('relay')
    expect(calls('phone_link_set_methods')).toEqual([])
    expect(raised()).toEqual([])
    vi.restoreAllMocks()
  })

  it('an address the shell could not save stays, and goes again by Enter and by leaving the field', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount()
    const field = el('phone-relay-value')
    type(field, 'https://r.example')
    for (const press of [() => fireEvent.blur(field), () => fireEvent.keyDown(field, { key: 'Enter' }), () => fireEvent.blur(field)]) {
      forgetNotices()
      refuse('disk full')
      press()
      await act(async () => {})
      expect(raised()).toEqual([en.ui.commandFailed])
      expect((field as HTMLInputElement).value).toBe('https://r.example')
    }
    expect(calls('phone_link_set_methods')).toHaveLength(3)
    fireEvent.keyDown(field, { key: 'Enter' })
    await act(async () => {})
    fireEvent.blur(field)
    await act(async () => {})
    expect(calls('phone_link_set_methods')).toHaveLength(4)
    vi.restoreAllMocks()
  })

  // ADR-0607: the popup is for a person's press.
  it('one an LLM runs is refused to it alone: no popup', async () => {
    await mount()
    refuse('could not be written')
    await expect(Promise.resolve().then(() => run('phoneLink.setMethods', { lan: false }))).rejects.toBe('could not be written')
    expect(raised()).toEqual([])
  })

  it('a refused one goes back, and the popup says it', async () => {
    await mount()
    refuse('could not be written')
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await click(el('phone-method-lan'))
    expect(el('phone-method-lan').getAttribute('aria-checked')).toBe('true')
    expect(raised()).toEqual([en.ui.commandFailed])
    expect(el('phone-methods').querySelector('.ui-settings-error')).toBeNull()
    vi.restoreAllMocks()
  })
})

describe('the other PCs of the PC', () => {
  it('are read from it once connected, and none can be added here', async () => {
    daemon.listed = state({ pcs: [pc('online')] })
    connection('down')
    await mount()
    usePeerStore.setState({ state: null })
    await act(async () => {})
    expect(el('pc-others').textContent).toBe('Other PCs of deskShown once this phone is connected.')
    connection('connected')
    await act(async () => {})
    expect(client.peerCommand).toHaveBeenCalledWith('peer.list', { agents: false })
    expect(el('pc-others').textContent).toContain('office')
    expect(screen.queryByTestId('pc-add')).toBeNull()
    expect(screen.queryByTestId('pc-others-why')).toBeNull()
  })

  // ADR-0600 decision 2: the phone hears of them from its PC alone.
  it('none counts as connected once that PC has not been reached for a second', async () => {
    daemon.listed = state({ pcs: [pc('online', { warning: 'two copies' })] })
    await mount()
    act(() => usePeerStore.getState().connection(false))
    await advance(SHOW_AFTER_MS - 1)
    expect(el('pc-others').textContent).toContain('Connected')
    await advance(1)
    expect(el('pc-others').textContent).toBe('Other PCs of deskofficeDisconnected')
    act(() => usePeerStore.getState().connection(true))
  })

  it('a warning about one shows while that PC links with others, not while it cannot', async () => {
    const warned = { pcs: [pc('online', { warning: 'two copies' })] }
    daemon.listed = state(warned)
    await mount()
    await act(async () => {})
    expect(within(el('pc-others')).getByRole('alert').textContent).toBe('two copies')
    const { network } = state()
    act(() => usePeerStore.getState().receive(state({ ...warned, network: { ...network!, enabled: false } })))
    expect(within(el('pc-others')).queryByRole('alert')).toBeNull()
  })

  // Nothing here adds a PC, so the list has no [Add PC] for the focus to go to.
  it.each(['Remove', 'removed elsewhere while it is asked'])('one that is gone leaves the focus on the page: %s', async how => {
    daemon.listed = state({ pcs: [pc('online')] })
    await mount()
    pressButton(el('pc-more'))
    await act(async () => {})
    pressButton(document.querySelector<HTMLElement>('[data-pc-menu-item="remove"]')!)
    await advance(MODAL_GUARD_MS)
    if (how === 'Remove') await click(el('pc-remove-confirm'))
    act(() => usePeerStore.getState().receive(state()))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(screen.queryByTestId('pc-more')).toBeNull()
    expect(document.activeElement).toBe(el('phone-pc-more'))
  })

  it('Remove… of one that the PC does not list any more ends as one that worked', async () => {
    daemon.listed = state({ pcs: [pc('online')] })
    await mount()
    await act(async () => {})
    await click(el('pc-more'))
    await click(document.querySelector<HTMLElement>('[data-pc-menu-item="remove"]')!)
    await advance(MODAL_GUARD_MS)
    daemon.listed = state()
    daemon.answers['peer.remove'] = () => {
      throw new BusCommandError({ code: 'NOT_FOUND', message: 'nothing there' })
    }
    await click(el('pc-remove-confirm'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(document.querySelector('[data-pc]')).toBeNull()
    expect(raised()).toEqual([])
  })

  it('a list that could not be read says so, not "Loading…" for good; one read before says it may be old', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    client.peerCommand.mockRejectedValue(new Error('no answer'))
    await mount()
    expect(el('pc-others').textContent).toBe('Other PCs of deskCould not read the PC list.')
    act(() => usePeerStore.getState().receive(state({ pcs: [pc('online')] })))
    expect(el('pc-others').textContent).toContain('office')
    expect(screen.queryByTestId('pc-read-failed')).toBeNull()
    await act(async () => void (await usePeerStore.getState().read()))
    expect(el('pc-others').textContent).toContain('office')
    expect(el('pc-read-failed').textContent).toBe('Could not read the latest state. What shows here may be out of date.')
    vi.restoreAllMocks()
  })

  it("a dialog about one of them does not come back over the next PC's list", async () => {
    daemon.listed = state({ pcs: [pc('online')] })
    await mount()
    await click(screen.getByTestId('pc-more'))
    await click(document.querySelector<HTMLElement>('[data-pc-menu-item="edit"]')!)
    expect(screen.getByTestId('pc-edit-overlay')).toBeTruthy()
    act(() => {
      usePeerStore.getState().daemonReplaced()
      usePhoneLinkStore.setState({ link: phoneState({ version: 9, pc: thePc({ id: 'f'.repeat(64), name: 'laptop' }) }) })
    })
    await act(async () => {})
    act(() => usePeerStore.getState().receive(state({ pcs: [pc('online')] })))
    expect(el('pc-others').textContent).toContain('office')
    expect(screen.queryByTestId('pc-edit-overlay')).toBeNull()
  })
})
