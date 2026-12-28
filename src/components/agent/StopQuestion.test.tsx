// A person's stop (`stopAgent.ts`) with its question drawn, over a fake daemon client: when it asks, what each request carries, how it ends, and
//   whose turn it is among the dialogs of the window. The dialog's own rules (keys, the saving of "Do not ask me again"): `ConfirmDialog.test`.
// ADR-0576

import { act, cleanup, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { HeldStop, StopCondition } from '../../api/agentClient'

const kill = vi.hoisted(() => vi.fn<(agentId: string, condition?: StopCondition) => Promise<HeldStop | undefined>>())
vi.mock('../../api/clientFactory', () => ({ agentClient: { killAgent: kill } }))
const hidden = vi.hoisted(() => ({ ids: new Set<string>(), hide: vi.fn(async (_id: string) => ({})) }))
vi.mock('../../api/confirmHidden', () => ({
  isConfirmHidden: (id: string) => hidden.ids.has(id),
  hideConfirm: hidden.hide,
}))

import type { AgentInfo } from '../../api/types'
import { setLanguage, t } from '../../i18n'
import { ko } from '../../i18n/ko'
import { useAgentStore } from '../../store/agentStore'
import { Modal, MODAL_GUARD_MS } from '../ui/Modal'
import { resetModalCloseForTest } from '../ui/modalStack'
import { pressButton } from '../ui/testing/pressButton'
import StopQuestion from './StopQuestion'
import { __resetStopsForTest, stopAsPerson, type StopResult } from './stopAgent'

const WORKING: HeldStop = { reason: 'working', epoch: 7 }
const agent = (id: string, cwd: string) => ({ id, name: id, cwd, epoch: 7, status: { type: 'Running' } }) as AgentInfo

/** A person presses "Stop" of `id`; `end` = how it ended so far. */
async function press(id: string) {
  const ended: { end?: StopResult; failed?: unknown } = {}
  await act(async () => {
    stopAsPerson(id).then(
      end => (ended.end = end),
      (e: unknown) => (ended.failed = e),
    )
  })
  return ended
}
const question = () => screen.queryByRole('alertdialog')
const title = () => question()?.querySelector('h2')?.textContent
const button = (name: 'cancel' | 'confirm') => screen.getByTestId(`agent-stop-${name}`)
async function answer(name: 'cancel' | 'confirm') {
  pressButton(button(name))
  await act(async () => {})
}
const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)))
/** The daemon's next answer, given by the test. */
function heldAnswer() {
  let give: (held: HeldStop | undefined) => void = () => {}
  kill.mockImplementationOnce(() => new Promise(resolve => (give = resolve)))
  return (held: HeldStop | undefined) => act(async () => give(held))
}

beforeEach(() => {
  vi.useFakeTimers()
  resetModalCloseForTest()
  kill.mockReset()
  kill.mockResolvedValue(undefined)
  hidden.ids.clear()
  hidden.hide.mockClear()
  useAgentStore.setState({ agents: [agent('a1', 'C:/work/builder'), agent('b1', 'C:/work/tester')], profiles: [] })
})
afterEach(() => {
  act(() => __resetStopsForTest())
  cleanup()
  setLanguage('en')
  vi.useRealTimers()
})

describe('when it asks', () => {
  it('an agent that does not work is stopped by the one request, with no question', async () => {
    render(<StopQuestion />)
    expect(await press('a1')).toEqual({ end: 'stopped' })
    expect(kill.mock.calls).toEqual([['a1', { unlessWorking: true }]])
    expect(question()).toBeNull()
  })

  it('one that works is asked about in the words of the decision; [Stop] stops the incarnation the question was about', async () => {
    kill.mockResolvedValueOnce(WORKING)
    render(<StopQuestion />)
    const stop = await press('a1')
    expect(title()).toBe('Stop “builder”?')
    expect(question()!.textContent).toContain('Its current work and running commands will stop.')
    expect(screen.getByLabelText('Do not ask me again')).toBeTruthy()
    expect([...question()!.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Cancel', 'Stop'])
    expect(button('confirm').hasAttribute('data-danger')).toBe(false)
    expect(document.activeElement).toBe(button('cancel'))
    expect(stop).toEqual({})

    await answer('confirm')
    expect(kill.mock.calls).toEqual([['a1', { unlessWorking: true }], ['a1', { epoch: 7 }]])
    expect(stop).toEqual({ end: 'stopped' })
    expect(question()).toBeNull()
  })

  it('says it in Korean', async () => {
    kill.mockResolvedValueOnce(WORKING)
    render(<StopQuestion />)
    await press('a1')
    act(() => setLanguage('ko'))
    expect(title()).toBe(ko.agent.stopTitle.replace('{name}', 'builder'))
    expect(question()!.textContent).toContain(ko.agent.stopBody)
    expect(button('confirm').textContent).toBe(ko.agent.rowKill)
  })

  it('[Cancel] sends nothing more', async () => {
    kill.mockResolvedValueOnce(WORKING)
    render(<StopQuestion />)
    const stop = await press('a1')
    await answer('cancel')
    expect(stop).toEqual({ end: 'cancelled' })
    expect(kill).toHaveBeenCalledTimes(1)
    expect(question()).toBeNull()
  })

  it('a hidden question is not asked: the first request stops the agent, working or not', async () => {
    hidden.ids.add('agent-stop')
    render(<StopQuestion />)
    expect(await press('a1')).toEqual({ end: 'stopped' })
    expect(kill.mock.calls).toEqual([['a1', {}]])
  })

  it('"Do not ask me again" saves its own id, then stops', async () => {
    kill.mockResolvedValueOnce(WORKING)
    render(<StopQuestion />)
    const stop = await press('a1')
    pressButton(screen.getByTestId('agent-stop-hide'))
    await answer('confirm')
    expect(hidden.hide.mock.calls).toEqual([['agent-stop']])
    expect(stop).toEqual({ end: 'stopped' })
  })
})

describe('what goes wrong', () => {
  it('a request that fails asks nothing and sends nothing more', async () => {
    const lost = new Error('connection lost')
    kill.mockRejectedValueOnce(lost)
    render(<StopQuestion />)
    expect(await press('a1')).toEqual({ failed: lost })
    expect(question()).toBeNull()
    expect(kill).toHaveBeenCalledTimes(1)
  })

  it('an agent started again while the question was open is not stopped', async () => {
    kill.mockResolvedValueOnce(WORKING).mockResolvedValueOnce({ reason: 'replaced', epoch: 8 })
    render(<StopQuestion />)
    const stop = await press('a1')
    await answer('confirm')
    expect(stop).toEqual({ end: 'replaced' })
    expect(kill).toHaveBeenCalledTimes(2)
  })

  it('an agent that ended while the question was open: the question stays under its name, and [Stop] ends well', async () => {
    kill.mockResolvedValueOnce(WORKING)
    render(<StopQuestion />)
    const stop = await press('a1')
    act(() => useAgentStore.setState({ agents: [], profiles: [] }))
    expect(title()).toBe(t('agent.stopTitle', { name: 'builder' }))
    await answer('confirm')
    expect(stop).toEqual({ end: 'stopped' })
  })
})

describe('one at a time', () => {
  it('a second press on the same agent does nothing while the first is under way, and works again after it', async () => {
    const give = heldAnswer()
    render(<StopQuestion />)
    const first = await press('a1')
    expect(await press('a1')).toEqual({ end: 'under-way' })
    await give(WORKING)
    expect(await press('a1')).toEqual({ end: 'under-way' })
    expect(kill).toHaveBeenCalledTimes(1)
    await answer('cancel')
    expect(first).toEqual({ end: 'cancelled' })
    expect(await press('a1')).toEqual({ end: 'stopped' })
  })

  it("two agents' questions come one after the other, the second held for its first second", async () => {
    kill.mockResolvedValueOnce(WORKING).mockResolvedValueOnce(WORKING)
    render(<StopQuestion />)
    const first = await press('a1')
    const second = await press('b1')
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1)
    expect(title()).toBe(t('agent.stopTitle', { name: 'builder' }))

    await answer('cancel')
    expect([first, second]).toEqual([{ end: 'cancelled' }, {}])
    expect(title()).toBe(t('agent.stopTitle', { name: 'tester' }))
    await answer('confirm')
    expect(second).toEqual({})
    await advance(MODAL_GUARD_MS)
    await answer('confirm')
    expect(second).toEqual({ end: 'stopped' })
    expect(kill).toHaveBeenLastCalledWith('b1', { epoch: 7 })
  })

  it('it waits for another dialog of the window and comes up once that has closed', async () => {
    let close = () => {}
    function Other() {
      const [open, setOpen] = useState(true)
      close = () => setOpen(false)
      return open ? (
        <Modal testId="other" labelledBy="x" onBack="must-answer">
          <p id="x">Another</p>
        </Modal>
      ) : null
    }
    kill.mockResolvedValueOnce(WORKING)
    render(
      <>
        <Other />
        <StopQuestion />
      </>,
    )
    const stop = await press('a1')
    expect(question()).toBeNull()
    act(() => close())
    expect(title()).toBe(t('agent.stopTitle', { name: 'builder' }))
    expect(stop).toEqual({})
  })

  it.each([
    [1000, false],
    [1001, true],
  ])('an answer %i ms after the press: the question came up by itself = %s', async (ms, late) => {
    const give = heldAnswer()
    render(<StopQuestion />)
    const stop = await press('a1')
    await advance(ms)
    await give(WORKING)
    expect(document.activeElement).toBe(late ? question() : button('cancel'))
    await answer('confirm')
    expect(stop).toEqual(late ? {} : { end: 'stopped' })
    if (!late) return
    await advance(MODAL_GUARD_MS)
    await answer('confirm')
    expect(stop).toEqual({ end: 'stopped' })
  })
})
