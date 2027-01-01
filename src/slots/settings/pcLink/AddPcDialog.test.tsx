// AddPcDialog (ADR-0463, PRD R6) — through the tab's seam (`PcDialogHost`) over the real peer store and the real `peers.*` commands;
// only the daemon call is a fake (no answer = it rejecting with `CommandDeadlineError`, the client deadline's own error). Measures: the
// checks that send nothing (format, own ID, already added), the first press of [Add], the wait that starts at the add answer and ends on a pushed
// online / refused or after CONNECT_WAIT_MS, [Try again], [Cancel adding] with the entry token and its outcomes, the peer link not up and back
// up, the daemon's refusals shown in the dialog, the hold of each part that takes the place of the one before, each send on the dialog's lock group (its label, no answer)
// and the submitted-ID push rule.

import { act, cleanup, fireEvent, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import { BusCommandError, CommandDeadlineError } from '../../../api/agentClient'
import { SHOW_AFTER_MS, WaitScope, WaitScopeProvider } from '../../../components/ui/daemonWait'
import { raised } from '../../../components/ui/testing/notices'
import '../../../commands/peerCommands' // side-effect: peers.* registration
import { t } from '../../../i18n'
import { usePeerStore } from '../../../store/peerStore'
import { CONNECT_WAIT_MS, parsePeerId } from './AddPcDialog'
import { MAX_NAME_BYTES } from './pcName'
import { groupId } from './peerUi'
import { advance, ask, click, daemon, isOff, later, MY_ID, open, pastHold, PC_ID, pc, push, seam, state, type } from './testing/dialogFixtures'

const NOW = Date.UTC(2026, 11, 8, 12, 0, 0)
const idField = () => screen.getByTestId('pc-add-id') as HTMLTextAreaElement
const sent = (name: string) => daemon.sent(client.peerCommand, name)
const addAnswer = { outcome: 'applied', request: null, message: 'm', entry: 'e1' }
const refusal = (code: string, message = 'refused') => () => {
  throw new BusCommandError({ code, message })
}

/** The add dialog prefilled with PC_ID, [Add] pressed and answered — the dialog waits, its first second over. */
async function connecting(s = state()) {
  daemon.answers['peer.add'] = () => addAnswer
  await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, s)
  await click(screen.getByTestId('pc-add-submit'))
  expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
  await pastHold()
}

/** From [`connecting`] to no response, its first second over. */
async function noResponse() {
  await advance(CONNECT_WAIT_MS)
  expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
  await pastHold()
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('the checks before anything is sent', () => {
  it.each([
    ['a malformed ID', 'not-an-id', 'pcLink.badId'],
    ['too few digits', 'b'.repeat(63), 'pcLink.badId'],
    ["this PC's own ID", MY_ID, 'pcLink.ownId'],
    ['an already listed ID', PC_ID, 'pcLink.alreadyAdded'],
  ] as const)('%s shows its inline error, [Add] stays off and nothing is sent', async (_name, id, key) => {
    await open({ kind: 'add' }, state({ pcs: [pc('offline')] }))
    type(screen.getByTestId('pc-add-id'), id)
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t(key))
    const add = screen.getByTestId('pc-add-submit')
    expect(isOff(add)).toBe(true)
    await click(add)
    expect(sent('peer.add')).toEqual([])
  })

  // ADR-0552: added as a PC it could only send mail, and its own request to be added as a phone would be refused.
  it.each([
    ['a phone on the list', { phones: [{ id: PC_ID, name: 'my phone', connected: false, last_connected_ms: null }] }],
    ['a phone that asks to connect', { knocks: [{ kind: 'phone', id: PC_ID, name: null, count: 1, last_at_ms: NOW }] }],
  ] as [string, Partial<ReturnType<typeof state>>][])('the ID of %s is refused in words of its own and not sent, also when it turns out to be one while the dialog is open', async (_name, over) => {
    await open({ kind: 'add' })
    type(idField(), groupId(PC_ID))
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    push(state(over))
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('phones.notPc'))
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([])
  })

  it.each(['pc', undefined])('a PC that asked to connect (kind %s) can be added by its ID', async kind => {
    await open({ kind: 'add' }, state({ knocks: [{ kind, id: PC_ID, name: null, count: 1, last_at_ms: NOW }] }))
    type(idField(), PC_ID)
    expect(screen.queryByTestId('pc-add-id-error')).toBeNull()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
  })

  it('reads the ID in the daemon forms — grouped and uppercase — and sends the canonical text; the field shows the whole ID in groups of four', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add' })
    type(screen.getByTestId('pc-add-id'), ` ${groupId(PC_ID).toUpperCase()} `)
    type(screen.getByTestId('pc-add-name'), 'office')
    expect(screen.queryByTestId('pc-add-id-error')).toBeNull()
    expect(idField().value).toBe(groupId(PC_ID))
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: 'office' }])
  })

  it('parsePeerId takes the canonical, grouped and uppercase forms and refuses anything else', () => {
    expect(parsePeerId(PC_ID)).toBe(PC_ID)
    expect(parsePeerId(groupId(PC_ID).toUpperCase())).toBe(PC_ID)
    // The field is two lines high: an ID copied over a line break reads as itself.
    expect(parsePeerId(groupId(PC_ID).replace(' ', '\r\n'))).toBe(PC_ID)
    expect(parsePeerId(`+${PC_ID.slice(1)}`)).toBeNull()
    expect(parsePeerId(`${PC_ID}0`)).toBeNull()
    expect(parsePeerId(PC_ID.replace(/b/g, 'g'))).toBeNull()
  })

  it('an empty name becomes the ID end', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: '12345678' }])
  })

  it.each([
    ['too long', 'n'.repeat(MAX_NAME_BYTES + 1), 'pcLink.nameTooLong'],
    ['a space', 'office pc', 'pcLink.nameCharacters'],
    ['an @', 'me@office', 'pcLink.nameCharacters'],
  ] as const)('a name with %s shows its inline error, [Add] stays off and nothing is sent', async (_name, name, key) => {
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    type(screen.getByTestId('pc-add-name'), name)
    expect(screen.getByTestId('pc-add-name-error').textContent).toBe(t(key))
    expect(screen.getByTestId('pc-add-name').getAttribute('aria-invalid')).toBe('true')
    const add = screen.getByTestId('pc-add-submit')
    expect(isOff(add)).toBe(true)
    await click(add)
    expect(sent('peer.add')).toEqual([])
  })

  it('a name with U+0085 at an end shows no error and is sent — the daemon trims it (Rust str::trim)', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    type(screen.getByTestId('pc-add-name'), '\u0085office')
    expect(screen.queryByTestId('pc-add-name-error')).toBeNull()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: '\u0085office' }])
  })

  it('the name is checked as it is sent — trimmed — so a name at the byte limit with spaces around it is sent', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: null } })
    const name = 'n'.repeat(MAX_NAME_BYTES)
    type(screen.getByTestId('pc-add-name'), ` ${name} `)
    expect(screen.queryByTestId('pc-add-name-error')).toBeNull()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name }])
  })
})

describe('the backdrop', () => {
  it('a backdrop press does not close the form — the typed ID and name stay (settings-ui rule 12)', async () => {
    await open({ kind: 'add' })
    type(screen.getByTestId('pc-add-id'), PC_ID)
    type(screen.getByTestId('pc-add-name'), 'office')
    fireEvent.mouseDown(screen.getByTestId('pc-add-overlay'), { button: 0 })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    expect(idField().value).toBe(groupId(PC_ID))
    expect((screen.getByTestId('pc-add-name') as HTMLInputElement).value).toBe('office')
  })
})

// ADR-0547
describe('the first press of [Add]', () => {
  it.each([
    ['as the dialog opens', () => {}],
    ['when the window gains the focus', () => window.dispatchEvent(new Event('focus'))],
    ['when the page becomes visible', () => document.dispatchEvent(new Event('visibilitychange'))],
    ['when the window is resized', () => window.dispatchEvent(new Event('resize'))],
    ['when the dialog box scrolls', () => fireEvent.scroll(screen.getByRole('dialog'))],
  ])('sends %s', async (_name, happen) => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    act(() => void happen())
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(1)
  })

  it('right after a different valid ID was typed it sends that ID', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    type(screen.getByTestId('pc-add-id'), 'c'.repeat(64))
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: 'c'.repeat(64), name: 'office' }])
  })

  it('another prefill takes the place of the dialog: that one follows it, so its first second is held', async () => {
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    const other = 'c'.repeat(64)
    await ask({ kind: 'add', prefill: { id: other, name: 'study' } })
    expect(idField().value).toBe(groupId(other))
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([])
    await pastHold()
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(1)
  })
})

describe('waiting for the new PC', () => {
  it.each(['online', 'refused'])('a pushed %s for that PC closes the dialog', async online => {
    await connecting()
    push(state({ pcs: [pc('offline')] }))
    expect(seam.closed).toBe(0)
    push(state({ pcs: [pc(online)] }))
    expect(seam.closed).toBe(1)
    expect(screen.queryByTestId('pc-add-overlay')).toBeNull()
  })

  it('the wait starts when the add answer arrives, not at the click — no response after CONNECT_WAIT_MS from the answer', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    await advance(CONNECT_WAIT_MS)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await act(async () => answer.resolve(addAnswer))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    await advance(CONNECT_WAIT_MS - 1)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await advance(1)
    expect(screen.getByTestId('pc-add-no-response').textContent).toBe(t('pcLink.noResponse'))
    expect(screen.getByTestId('pc-add-close').textContent).toBe(t('pcLink.close'))
    expect(screen.getByTestId('pc-add-retry').textContent).toBe(t('pcLink.tryAgain'))
    expect(seam.closed).toBe(0)
  })

  it('a PC that connects after no response closes the dialog', async () => {
    await connecting()
    await advance(CONNECT_WAIT_MS)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
    push(state({ pcs: [pc('online')] }))
    expect(seam.closed).toBe(1)
  })

  it('[Close] after no response keeps the PC listed — nothing is removed', async () => {
    await connecting()
    await noResponse()
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
    expect(sent('peer.remove')).toEqual([])
  })

  it('[Try again] runs peers.redial for that PC and waits again from its answer', async () => {
    const redial = later<unknown>()
    daemon.answers['peer.redial'] = () => redial.promise
    await connecting()
    await noResponse()
    await click(screen.getByTestId('pc-add-retry'))
    expect(sent('peer.redial')).toEqual([{ id: PC_ID }])
    // The redial answers late: a whole wait passes before its answer, and the wait starts only then.
    await advance(CONNECT_WAIT_MS)
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
    await act(async () => redial.resolve({}))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    await advance(CONNECT_WAIT_MS - 1)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await advance(1)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
    push(state({ pcs: [pc('online')] }))
    expect(seam.closed).toBe(1)
  })

  it('a refused redial is said there and stays at no response', async () => {
    daemon.answers['peer.redial'] = refusal('NOT_FOUND', 'no trusted PC has the ID')
    await connecting()
    await noResponse()
    await click(screen.getByTestId('pc-add-retry'))
    expect(screen.getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect(screen.getByTestId('pc-add-retry')).toBeTruthy()
  })

  it('the peer link going down while it waits says why and offers only [Close]', async () => {
    await connecting()
    push(state({ endpoint: 'error', endpoint_error: 'bind failed', pcs: [pc('endpoint_error')] }))
    expect(screen.getByTestId('pc-add-not-linking').textContent).toBe(`${t('pcLink.endpointFailed')} bind failed`)
    expect(screen.queryByTestId('pc-add-retry')).toBeNull()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    await advance(CONNECT_WAIT_MS)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await pastHold()
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })
})

describe('[Cancel adding] while connecting', () => {
  // The token can come in the middle of a press aimed at [Close]: a spot that turned from Close into Cancel would remove the PC.
  it('is a button of its own: [Close] is there before the token and after it, the same last button, and closes without removing', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    await pastHold()
    const buttons = () => within(screen.getByRole('dialog')).getAllByRole('button').map(b => b.textContent)
    const close = screen.getByTestId('pc-add-close')
    expect(buttons()).toEqual([t('pcLink.close')])
    fireEvent.mouseDown(close)
    await act(async () => answer.resolve(addAnswer))
    expect(buttons()).toEqual([t('pcLink.cancelAdd'), t('pcLink.close')])
    expect(screen.getByTestId('pc-add-close')).toBe(close)
    await click(close)
    expect(seam.closed).toBe(1)
    expect(sent('peer.remove')).toEqual([])
  })

  it('removes the PC with the entry token peer.add answered, and closes once removed and saved', async () => {
    daemon.answers['peer.remove'] = () => ({ id: PC_ID, name: 'office', saved: true, message: 'm' })
    await connecting()
    expect(screen.getByTestId('pc-add-cancel').textContent).toBe(t('pcLink.cancelAdd'))
    await click(screen.getByTestId('pc-add-cancel'))
    expect(sent('peer.remove')).toEqual([{ id: PC_ID, entry: 'e1' }])
    expect(seam.closed).toBe(1)
  })

  /** `peer.remove` finds nothing; the list read after it is `listed`, `null` = it cannot be read. */
  const findsNothing = (listed: ReturnType<typeof state> | null) => () => {
    if (listed !== null) daemon.listed = listed
    else client.peerCommand.mockRejectedValue(new Error('not connected'))
    throw new BusCommandError({ code: 'NOT_FOUND', message: 'no trusted PC has the ID' })
  }

  it.each<[string, () => unknown, boolean, 'pcLink.removeNotSaved' | 'pcLink.staysListed']>([
    ['removed but not saved', () => ({ id: PC_ID, name: 'office', saved: false, message: 'm' }), false, 'pcLink.removeNotSaved'],
    ['CONFLICT (another entry, or a daemon that started again)', refusal('CONFLICT'), true, 'pcLink.staysListed'],
    ['any other refusal', refusal('INTERNAL'), true, 'pcLink.staysListed'],
    // The daemon that could not take the list in finds nothing: the PC is still in the file.
    ['NOT_FOUND with a list it could not take in', findsNothing(state({ state: 'list_refused' })), true, 'pcLink.staysListed'],
    ['NOT_FOUND with the PC in the list', findsNothing(state({ pcs: [pc('offline')] })), true, 'pcLink.staysListed'],
    ['NOT_FOUND with a list that cannot be read again', findsNothing(null), true, 'pcLink.staysListed'],
  ])('%s keeps the dialog with its line and only [Close]', async (_name, answer, failed, key) => {
    if (key === 'pcLink.staysListed') vi.spyOn(console, 'warn').mockImplementation(() => {})
    await connecting()
    daemon.answers['peer.remove'] = answer
    await click(screen.getByTestId('pc-add-cancel'))
    expect(screen.getByTestId('pc-add-outcome').textContent).toBe(t(key))
    expect(screen.queryByRole('status')?.textContent).toBe(failed ? t('ui.commandFailed') : undefined)
    expect(seam.closed).toBe(0)
    expect(screen.queryByTestId('pc-add-retry')).toBeNull()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    // A later push of that PC online does not close it — the outcome stays until [Close].
    push(state({ pcs: [pc('online')] }))
    expect(seam.closed).toBe(0)
    await pastHold()
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })

  it('NOT_FOUND with a list that counts and does not have the PC is done: the dialog closes without a word', async () => {
    await connecting()
    daemon.answers['peer.remove'] = findsNothing(state())
    await click(screen.getByTestId('pc-add-cancel'))
    expect(seam.closed).toBe(1)
    expect(raised()).toEqual([])
  })

  it('a push that overtakes the list read again counts for it', async () => {
    await connecting()
    daemon.answers['peer.remove'] = refusal('NOT_FOUND')
    const read = later<ReturnType<typeof state>>()
    const answer = client.peerCommand.getMockImplementation()!
    client.peerCommand.mockImplementation(async (name, args) => (name === 'peer.list' ? read.promise : answer(name, args)))
    await click(screen.getByTestId('pc-add-cancel'))
    expect(seam.closed).toBe(0)
    push(state())
    await act(async () => read.resolve(state({ pcs: [pc('offline')] })))
    expect(seam.closed).toBe(1)
  })

  it('a refused cancel is logged once under its operation, and its words are not shown', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    daemon.answers['peer.remove'] = refusal('INTERNAL', 'could not save the list')
    await connecting()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(screen.getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect(screen.getByTestId('pc-add-close')).toBeTruthy()
    // ADR-0519: logged once, by the wait that ran it, under the operation's tag.
    expect(warn.mock.calls.filter(call => String(call[0]).includes('refused'))).toEqual([['[addCancel] refused:', JSON.stringify('INTERNAL: could not save the list')]])
  })
})

// ADR-0547: what takes the place of the part before is a new question.
describe('each part that takes the place of the one before', () => {
  it('the wait after [Add]: the focus on the box, every button held for its first second — a second click on [Add] closes nothing', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    screen.getByTestId('pc-add-submit').focus()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('dialog')).toBe(document.activeElement)
    expect(within(screen.getByRole('dialog')).getByRole('heading').textContent).toBe(t('pcLink.connectingTitle', { name: 'office' }))
    for (const id of ['pc-add-close', 'pc-add-cancel']) {
      expect(isOff(screen.getByTestId(id))).toBe(true)
      await click(screen.getByTestId(id))
    }
    expect(seam.closed).toBe(0)
    expect(sent('peer.remove')).toEqual([])
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
  })

  it('no response: held for its first second, the focus on the box; Esc after it closes the dialog', async () => {
    await connecting()
    screen.getByTestId('pc-add-cancel').focus()
    await advance(CONNECT_WAIT_MS)
    expect(document.activeElement).toBe(screen.getByRole('dialog'))
    expect(within(screen.getByRole('dialog')).getByRole('heading').textContent).toBe(t('pcLink.noResponseTitle', { name: 'office' }))
    await click(screen.getByTestId('pc-add-retry'))
    expect(sent('peer.redial')).toEqual([])
    await pastHold()
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  it.each([
    ['a cancel outcome', async () => click(screen.getByTestId('pc-add-cancel'))],
    ['the peer link going down', async () => push(state({ endpoint: 'off' }))],
  ])('%s keeps the focus in the dialog; Esc after its first second closes it', async (_name, happen) => {
    daemon.answers['peer.remove'] = refusal('CONFLICT')
    await connecting()
    screen.getByTestId('pc-add-cancel').focus()
    await happen()
    expect(document.activeElement).toBe(screen.getByRole('dialog'))
    await pastHold()
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })
})

describe('the peer link not up', () => {
  it.each([
    ['the switch off', { enabled: false }, 'off', t('pcLink.othersOff')],
    ['every method off', { lan: false, relay_on: false, direct: false, lookup_on: false }, 'off', t('pcLink.othersNoMethod')],
    ['an endpoint error', {}, 'error', `${t('pcLink.endpointFailed')} bind failed`],
    ['the endpoint starting', {}, 'off', t('pcLink.linkStarting')],
  ])('with %s the dialog says that, and [Add] adds without waiting and closes', async (_name, network, endpoint, why) => {
    const base = state({ endpoint, endpoint_error: endpoint === 'error' ? 'bind failed' : null })
    const s = { ...base, network: { ...base.network!, ...network } }
    daemon.answers['peer.add'] = () => addAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, s)
    expect(screen.getByTestId('pc-add-not-linking').textContent).toBe(why)
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: 'office' }])
    expect(seam.closed).toBe(1)
    expect(screen.queryByTestId('pc-add-retry')).toBeNull()
  })
})

describe("the daemon's refusals", () => {
  it.each([['no entry', {}], ['a blank entry', { entry: '  ' }]])(
    'an add answer with %s says the dialog cannot cancel it and offers only [Close]',
    async (_name, extra) => {
      daemon.answers['peer.add'] = () => ({ outcome: 'applied', request: null, message: 'm', ...extra })
      await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
      await click(screen.getByTestId('pc-add-submit'))
      expect(screen.getByTestId('pc-add-outcome').textContent).toBe(t('pcLink.noEntry'))
      expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
      expect(sent('peer.remove')).toEqual([])
    },
  )

  it('a refusal is said in the dialog and the fields stay editable', async () => {
    daemon.answers['peer.add'] = refusal('INVALID_ARGUMENT', 'name: too long')
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(t('ui.commandFailed'))
    expect((screen.getByTestId('pc-add-name') as HTMLInputElement).readOnly).toBe(false)
    expect(seam.closed).toBe(0)
  })

  it('a refusal because the link is off says to turn it on', async () => {
    daemon.answers['peer.add'] = () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'the peer link is off', args: { reason: 'link_off' } })
    }
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(t('pcLink.refusalLinkOff'))
  })

  it('after a refusal the focus is on the ID field and the next press of [Add] sends again', async () => {
    let refuse = true
    daemon.answers['peer.add'] = () => {
      if (refuse) throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'name: too long' })
      return addAnswer
    }
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    screen.getByTestId('pc-add-submit').focus()
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('pc-add-id'))
    refuse = false
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(2)
  })

  it('a refusal for a PC the list holds by now (added elsewhere) shows "already added", not the daemon words', async () => {
    daemon.answers['peer.add'] = () => {
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
    expect(screen.queryByRole('status')).toBeNull()
  })
})

describe('the address field (ui-rules R37)', () => {
  it('is always there: unavailable with the reason and never sent while External direct is off; a push turning it off keeps the focus there — Esc still closes', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    const s = state()
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, { ...s, network: { ...s.network!, direct: true } })
    const field = screen.getByTestId('pc-add-address') as HTMLInputElement
    expect(screen.getByTestId('pc-add-address-help').textContent).toBe(t('pcLink.addressHelp'))
    type(field, '10.0.0.9:47120')
    field.focus()
    push(state())
    expect(document.activeElement).toBe(field)
    expect(field.getAttribute('aria-disabled')).toBe('true')
    expect(screen.getByTestId('pc-add-address-help').textContent).toBe(t('pcLink.addressOff'))
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: 'office' }])
    cleanup()
    await pastHold()
    await open({ kind: 'add' })
    screen.getByTestId('pc-add-address').focus()
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(1)
  })

  it('an address typed while External direct is on is sent with the PC', async () => {
    daemon.answers['peer.add'] = () => addAnswer
    const s = state()
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, { ...s, network: { ...s.network!, direct: true } })
    type(screen.getByTestId('pc-add-address'), '10.0.0.9:47120')
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toEqual([{ id: PC_ID, name: 'office', address: '10.0.0.9:47120' }])
  })
})

describe('the way out', () => {
  it('says Cancel while nothing was sent, Close once an [Add] was — it takes nothing back', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    expect(screen.getByTestId('pc-add-close').textContent).toBe(t('peers.cancel'))
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-close').textContent).toBe(t('pcLink.close'))
    await act(async () => answer.resolve(Promise.reject(new CommandDeadlineError('peer.add', 10_000))))
    expect(screen.getByTestId('pc-add-close').textContent).toBe(t('pcLink.close'))
  })

  it('[Close] while [Cancel adding] waits works at once — the way out while Esc does nothing', async () => {
    daemon.answers['peer.remove'] = () => later<unknown>().promise
    await connecting()
    await click(screen.getByTestId('pc-add-cancel'))
    fireEvent.keyDown(screen.getByTestId('pc-add-cancel'), { key: 'Escape' })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })

  it('a button that keeps its action keeps working: [Close] while [Add] waits closes at once', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
  })
})

describe('the peer link up again (F2)', () => {
  it('a push with the link up and the PC still listed leaves "down" for a new wait', async () => {
    await connecting()
    push(state({ endpoint: 'off', pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-not-linking')).toBeTruthy()
    await advance(CONNECT_WAIT_MS)
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-not-linking')).toBeNull()
    await advance(CONNECT_WAIT_MS - 1)
    expect(screen.queryByTestId('pc-add-no-response')).toBeNull()
    await advance(1)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
  })

  it('the link up again without the PC listed stays "down"', async () => {
    await connecting()
    push(state({ endpoint: 'off', pcs: [pc('offline')] }))
    push(state())
    expect(screen.getByTestId('pc-add-not-linking')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
  })
})

describe('waiting for the daemon (settings-ui rule 6)', () => {
  const noAnswer = (name: string) => () => Promise.reject(new CommandDeadlineError(name, 10_000))

  it('[Add] is off at once and says "Adding…" after 1 s; Esc and the backdrop do nothing meanwhile', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    const add = () => screen.getByTestId('pc-add-submit')
    expect(isOff(add())).toBe(true)
    expect(add().textContent).toBe(t('pcLink.add'))
    await advance(SHOW_AFTER_MS)
    expect(add().textContent).toBe(t('pcLink.adding'))
    await click(add())
    expect(sent('peer.add')).toHaveLength(1)
    fireEvent.keyDown(screen.getByTestId('pc-add-name'), { key: 'Escape' })
    fireEvent.mouseDown(screen.getByTestId('pc-add-overlay'), { button: 0 })
    await act(async () => {})
    expect(seam.closed).toBe(0)
    await act(async () => answer.resolve(addAnswer))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
  })

  it('no answer to [Add]: the line says so, the fields kept and editable, [Add] and [Close] on again — nothing read', async () => {
    daemon.answers['peer.add'] = noAnswer('peer.add')
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    expect(idField().value).toBe(groupId(PC_ID))
    expect((screen.getByTestId('pc-add-name') as HTMLInputElement).readOnly).toBe(false)
    expect(sent('peer.list')).toEqual([])
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
    expect(seam.closed).toBe(0)
  })

  it('no answer to [Try again]: "Retrying…" meanwhile, then the line with [Try again] and [Close] on again', async () => {
    const redial = later<unknown>()
    daemon.answers['peer.redial'] = () => redial.promise
    await connecting()
    await noResponse()
    await click(screen.getByTestId('pc-add-retry'))
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await advance(SHOW_AFTER_MS)
    expect(screen.getByTestId('pc-add-retry').textContent).toBe(t('pcLink.retrying'))
    await act(async () => redial.resolve(noAnswer('peer.redial')()))
    expect(screen.getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    expect(isOff(screen.getByTestId('pc-add-retry'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
  })

  it('no answer to [Cancel adding]: "Cancelling…" meanwhile with [Close] on, then the line with [Cancel adding] and [Close] on again; a repeat that finds it gone is done', async () => {
    const remove = later<unknown>()
    daemon.answers['peer.remove'] = () => remove.promise
    await connecting()
    await click(screen.getByTestId('pc-add-cancel'))
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await advance(SHOW_AFTER_MS)
    expect(screen.getByTestId('pc-add-cancel').textContent).toBe(t('pcLink.cancelling'))
    await act(async () => remove.resolve(noAnswer('peer.remove')()))
    expect(screen.getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    expect(isOff(screen.getByTestId('pc-add-cancel'))).toBe(false)
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    daemon.answers['peer.remove'] = refusal('NOT_FOUND')
    await click(screen.getByTestId('pc-add-cancel'))
    expect(sent('peer.remove')).toEqual([
      { id: PC_ID, entry: 'e1' },
      { id: PC_ID, entry: 'e1' },
    ])
    expect(seam.closed).toBe(1)
    expect(raised()).toEqual([])
  })
})

describe('the submitted ID (A5)', () => {
  const noAnswer = () => Promise.reject(new CommandDeadlineError('peer.add', 10_000))

  it('a push listing it before the answer takes the added path with [Close] only; the answer within its deadline brings [Cancel adding]', async () => {
    const answer = later<unknown>()
    daemon.answers['peer.add'] = () => answer.promise
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    await act(async () => answer.resolve(addAnswer))
    daemon.answers['peer.remove'] = () => ({ id: PC_ID, name: 'office', saved: true, message: 'm' })
    await click(screen.getByTestId('pc-add-cancel'))
    expect(sent('peer.remove')).toEqual([{ id: PC_ID, entry: 'e1' }])
  })

  it('a read listing it is not a push — the read after a refused repeat brings the list holding it, and no wait starts', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    daemon.answers['peer.add'] = () => {
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    const before = usePeerStore.getState().broadcasts
    await click(screen.getByTestId('pc-add-submit'))
    expect(usePeerStore.getState().state?.pcs.map(p => p.id)).toEqual([PC_ID])
    expect(usePeerStore.getState().broadcasts).toBe(before)
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
  })

  it('a push listing it after no answer takes the added path; a repeat in flight keeps [Close] on, counts in the scope, and its answer is dropped', async () => {
    const scope = new WaitScope()
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, state(), tab => <WaitScopeProvider scope={scope}>{tab}</WaitScopeProvider>)
    await click(screen.getByTestId('pc-add-submit'))
    const repeat = later<unknown>()
    daemon.answers['peer.add'] = () => repeat.promise
    await click(screen.getByTestId('pc-add-submit'))
    expect(sent('peer.add')).toHaveLength(2)
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    await pastHold()
    expect(isOff(screen.getByTestId('pc-add-close'))).toBe(false)
    expect(scope.inFlight()).toHaveLength(1)
    await act(async () => repeat.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' }))))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByText(/CONFLICT/)).toBeNull()
    expect(screen.queryByTestId('pc-add-cancel')).toBeNull()
    expect(scope.inFlight()).toEqual([])
  })

  it('a repeat answered CONFLICT "already trusted as …" before any push says "already added", not a refusal', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    daemon.answers['peer.add'] = () => {
      // The first add landed: the daemon lists it, but no push has come.
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
    expect(screen.queryByText(/CONFLICT/)).toBeNull()
    // While it shows, [Add] stays off — a third press would be refused the same way.
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    // The daemon's state still wins: the push that comes later takes the added path.
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
  })

  it('a push listing it after no answer starts the wait and takes the no-answer line away', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByRole('status').textContent).toBe(t('ui.commandNoAnswer'))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.getByTestId('pc-add-connecting')).toBeTruthy()
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('"already added" from a refused repeat goes when a push no longer lists that ID, and [Add] is on again', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    daemon.answers['peer.add'] = () => {
      daemon.listed = state({ pcs: [pc('offline')] })
      throw new BusCommandError({ code: 'CONFLICT', message: 'that PC is already trusted as "office"' })
    }
    await click(screen.getByTestId('pc-add-submit'))
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(true)
    push(state())
    expect(screen.queryByTestId('pc-add-id-error')).toBeNull()
    expect(isOff(screen.getByTestId('pc-add-submit'))).toBe(false)
  })

  it('the ID field edited after no answer: pushes for the old ID are ignored', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    type(screen.getByTestId('pc-add-id'), 'c'.repeat(64))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
    expect(screen.getByTestId('pc-add-submit')).toBeTruthy()
  })

  it('a refused first add stops the rule: a later push listing that ID (added elsewhere) takes no path', async () => {
    daemon.answers['peer.add'] = refusal('INVALID_ARGUMENT', 'name: too long')
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    expect(screen.queryByTestId('pc-add-connecting')).toBeNull()
    expect(screen.getByTestId('pc-add-id-error').textContent).toBe(t('pcLink.alreadyAdded'))
  })

  it('once the dialog closes on its added path, its run leaves the scope — no leave waits for the repeat', async () => {
    const scope = new WaitScope()
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } }, state(), tab => <WaitScopeProvider scope={scope}>{tab}</WaitScopeProvider>)
    await click(screen.getByTestId('pc-add-submit'))
    const repeat = later<unknown>()
    daemon.answers['peer.add'] = () => repeat.promise
    await click(screen.getByTestId('pc-add-submit'))
    push(state({ pcs: [pc('offline')] }))
    expect(scope.inFlight()).toHaveLength(1)
    await pastHold()
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
    expect(scope.inFlight()).toEqual([])
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await act(async () => repeat.resolve(Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'already trusted' }))))
    warn.mockRestore()
    // The list shows the PC: the repeat's refusal is nobody's failure.
    expect(raised()).toEqual([])
  })

  it.each([
    ['[Add]', 'peer.add', 'pc-add-submit', async () => open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })],
    ['[Cancel adding]', 'peer.remove', 'pc-add-cancel', async () => connecting()],
  ])('a refusal of %s that comes after [Close] is said in the popup', async (_name, command, button, start) => {
    await start()
    const answer = later<unknown>()
    daemon.answers[command] = () => answer.promise
    await click(screen.getByTestId(button))
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await act(async () => answer.resolve(Promise.reject(new BusCommandError({ code: 'INTERNAL', message: 'x' }))))
    expect(raised()).toEqual([t('ui.commandFailed')])
  })
})

describe('[Close] while the list is read again after a refused [Add]', () => {
  const noAnswer = () => Promise.reject(new CommandDeadlineError('peer.add', 10_000))
  const refused = () => new BusCommandError({ code: 'CONFLICT', message: 'x' })
  /** [Add] refused, the read after it out, [Close] pressed; the returned function answers the read. */
  async function closedInTheRead() {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const read = later<ReturnType<typeof state>>()
    client.peerCommand.mockImplementation(async (name: string) => {
      if (name === 'peer.list') return read.promise
      throw refused()
    })
    await click(screen.getByTestId('pc-add-submit'))
    await click(screen.getByTestId('pc-add-close'))
    expect(seam.closed).toBe(1)
    return (s: ReturnType<typeof state>) => act(async () => read.resolve(s))
  }

  it('the popup says it', async () => {
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    const answer = await closedInTheRead()
    await answer(state())
    expect(raised()).toEqual([t('ui.commandFailed')])
  })

  it('a repeat whose first [Add] landed after all is no failure', async () => {
    daemon.answers['peer.add'] = noAnswer
    await open({ kind: 'add', prefill: { id: PC_ID, name: 'office' } })
    await click(screen.getByTestId('pc-add-submit'))
    const answer = await closedInTheRead()
    await answer(state({ pcs: [pc('offline')] }))
    expect(raised()).toEqual([])
  })
})

describe('the focus on the dialog box (F7)', () => {
  it('a press on the dialog text gives the box the focus, and a phase change leaves it there', async () => {
    await connecting()
    const box = screen.getByRole('dialog')
    box.focus()
    await advance(CONNECT_WAIT_MS)
    expect(screen.getByTestId('pc-add-no-response')).toBeTruthy()
    expect(document.activeElement).toBe(box)
  })
})
