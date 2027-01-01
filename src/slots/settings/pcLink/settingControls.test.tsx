// A typed setting of the PC connection page (`SentField`, ADR-0548) whose send was lost: what sends the kept text again, and what does not. The page stands over
// the real peer store, the real window popup, main's approval popup and a real menu; only the daemon call is a fake. ★The focus is moved as a browser moves
// it★ — a bare blur event does not say where it goes.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError, CommandDeadlineError } from '../../../api/agentClient'

const client = vi.hoisted(() => ({
  peerCommand: vi.fn(async (_name: string, _args: Record<string, unknown>) => ({}) as unknown),
}))
vi.mock('../../../api/clientFactory', () => ({ agentClient: client }))

import '../../../commands/peerCommands' // side-effect: peers.* registration
import { BottomRightColumn } from '../../../components/ui/BottomRightColumn'
import ContextMenu from '../../../components/ui/ContextMenu'
import '../../../components/ui/NoticeStack'
import { raised } from '../../../components/ui/testing/notices'
import { en } from '../../../i18n/en'
import { usePeerStore } from '../../../store/peerStore'
import ApprovalPopup from './ApprovalPopup'
import PcConnectionTab from './PcConnectionTab'
import { advance, click, daemon, pastHold, push, state, type } from './testing/dialogFixtures'

const noAnswer = () => new CommandDeadlineError('peer.setNetwork', 10_000)
const notSaved = () => new BusCommandError({ code: 'INTERNAL', message: 'not saved' })
const badValue = (field: string) => new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'no', args: { reason: 'bad_value', field } })

const question: PeerStateRequest = {
  request: 'r1',
  kind: 'add',
  summary: '',
  agent_id: null,
  agent_name: null,
  origin: null,
  asked_at_ms: 0,
  expires_in_s: 100,
  title: '',
  heading: 'question',
  lines: [],
  popup: true,
  waits_for_ready: false,
}

/** The slot around the page, with its right-click menu, and another one beside it. */
function Window() {
  const [menu, setMenu] = useState(false)
  return (
    <>
      <div data-testid="slot" onContextMenu={() => setMenu(true)}>
        <PcConnectionTab />
      </div>
      <button type="button" data-testid="other-slot" />
      {menu && <ContextMenu x={0} y={0} items={[{ id: 'a', label: 'A', onSelect: () => {} }]} onClose={() => setMenu(false)} />}
      <ApprovalPopup />
      <BottomRightColumn />
    </>
  )
}

const field = (testId = 'pc-name') => screen.getByTestId(testId) as HTMLInputElement
const sent = () => daemon.sent(client.peerCommand, 'peer.setNetwork')
const enter = (repeat = false) => fireEvent.keyDown(document.activeElement!, { key: 'Enter', repeat })
const notice = () => document.querySelector<HTMLElement>('[data-passing-notice]')
/** A mouse press: its default moves the focus to what takes it under the pointer. */
const press = (el: HTMLElement) => {
  fireEvent.mouseDown(el)
  act(() => el.closest<HTMLElement>('button, input, [tabindex]')!.focus())
}
/** The person goes to another control of the page. */
const goElsewhere = async () => {
  press(screen.getByTestId('pc-switch'))
  await act(async () => {})
}

/** `text` typed into the field and sent by Enter, which fails with `error` while the focus is still there. */
async function lost(error: unknown, testId = 'pc-name', text = 'study') {
  let fail = () => {}
  daemon.answers['peer.setNetwork'] = () => new Promise((_resolve, reject) => (fail = () => reject(error)))
  act(() => field(testId).focus())
  type(field(testId), text)
  enter()
  await advance(5_000)
  await act(async () => fail())
  daemon.answers['peer.setNetwork'] = () => {
    throw error
  }
  expect(sent()).toHaveLength(1)
}

beforeEach(async () => {
  vi.useFakeTimers()
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      observe(): void {}
      disconnect(): void {}
    },
  )
  Element.prototype.scrollIntoView = vi.fn()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  client.peerCommand.mockReset()
  daemon.install(client.peerCommand)
  push(state())
  render(<Window />)
  await act(async () => {})
})
afterEach(() => {
  cleanup()
  usePeerStore.getState().connection(true)
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView
})

describe('a kept value goes again when the field is left, and only then', () => {
  it.each([
    ['no answer', noAnswer, en.ui.commandNoAnswer],
    ['a slow refusal', notSaved, en.ui.commandFailed],
  ])('the popup after %s: a press on its text or × sends nothing, and × takes it away', async (_name, error, words) => {
    await lost(error())
    expect(raised()).toEqual([words])
    press(notice()!)
    await act(async () => {})
    expect(notice()!.contains(document.activeElement)).toBe(true)
    act(() => field().focus())
    const close = notice()!.querySelector('button')!
    press(close)
    await click(close)
    expect([notice(), raised()]).toEqual([null, []])
    expect(document.activeElement).toBe(field())
    expect([sent().length, field().value]).toEqual([1, 'study'])
    await goElsewhere()
    expect(sent()).toEqual([{ lan_name: 'study' }, { lan_name: 'study' }])
  })

  it('a question that comes up by itself once the daemon is back takes the focus and sends nothing', async () => {
    await lost(noAnswer())
    act(() => usePeerStore.getState().connection(false))
    act(() => usePeerStore.getState().connection(true))
    push(state({ requests: [question] }))
    expect(screen.getByRole('alertdialog').contains(document.activeElement)).toBe(true)
    await act(async () => {})
    expect(sent()).toHaveLength(1)
    await pastHold()
    push(state())
    expect(document.activeElement).toBe(field())
    await goElsewhere()
    expect(sent()).toHaveLength(2)
  })

  it('another window gets the focus: nothing goes', async () => {
    await lost(noAnswer())
    // The window's blur leaves the element the document's active one.
    fireEvent.blur(field())
    await act(async () => {})
    expect(document.activeElement).toBe(field())
    expect(sent()).toHaveLength(1)
    await goElsewhere()
    expect(sent()).toHaveLength(2)
  })

  it('the right-click menu over the field takes the focus and sends nothing', async () => {
    await lost(noAnswer())
    fireEvent.contextMenu(field())
    await act(async () => {})
    const menu = screen.getByRole('menu')
    expect(menu.contains(document.activeElement)).toBe(true)
    expect(sent()).toHaveLength(1)
    fireEvent.keyDown(menu, { key: 'Escape' })
    expect(document.activeElement).toBe(field())
    await goElsewhere()
    expect(sent()).toHaveLength(2)
  })

  // As `ShownTabFocus` does after a `tab.switch`, or once another slot fills the tab.
  it('the field is hidden under the focus, which then goes elsewhere: nothing goes', async () => {
    await lost(noAnswer())
    const slot = screen.getByTestId('slot')
    slot.style.display = 'none'
    act(() => screen.getByTestId('other-slot').focus())
    await act(async () => {})
    expect(sent()).toHaveLength(1)
    slot.style.display = ''
    act(() => field().focus())
    press(screen.getByTestId('other-slot'))
    await act(async () => {})
    expect(sent()).toHaveLength(2)
  })

  it('a value typed and not sent yet goes also when a question takes the focus or another window gets it', async () => {
    act(() => field().focus())
    type(field(), 'study')
    fireEvent.blur(field())
    await act(async () => {})
    expect(sent()).toEqual([{ lan_name: 'study' }])
    type(field(), 'studio')
    push(state({ requests: [question] }))
    await act(async () => {})
    expect(sent()).toEqual([{ lan_name: 'study' }, { lan_name: 'studio' }])
  })
})

it('a held Enter sends once, however fast each send fails', async () => {
  daemon.answers['peer.setNetwork'] = () => {
    throw notSaved()
  }
  act(() => field().focus())
  type(field(), 'study')
  enter()
  await act(async () => {})
  for (let i = 0; i < 5; i++) {
    enter(true)
    await act(async () => {})
  }
  expect(sent()).toHaveLength(1)
  enter()
  await act(async () => {})
  expect(sent()).toHaveLength(2)
})

it('a value refused for that of another field goes again when its field is left; one refused for itself does not', async () => {
  await lost(badValue('relay'), 'pc-port-value', '47200')
  expect(screen.getByTestId('pc-port-value-error')).toBeTruthy()
  daemon.answers['peer.setNetwork'] = () => {
    throw badValue('port')
  }
  await goElsewhere()
  expect(sent()).toEqual([{ port: '47200' }, { port: '47200' }])
  act(() => field('pc-port-value').focus())
  await goElsewhere()
  expect(sent()).toHaveLength(2)
})
