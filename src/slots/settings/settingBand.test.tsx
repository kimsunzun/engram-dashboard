// ADR-0598: what `useSettingSend` says of a send that did not land, over the real bands of the window (`FailureNotices`) and the real leave prompt; only the send is a
// fake. What each tab names its settings and what stays in a row: the tabs' own tests.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { BusCommandError, CommandDeadlineError } from '../../api/agentClient'
import { FailureNotices } from '../../components/layout/FailureNotices'
import { Modal } from '../../components/ui/Modal'
import { setLanguage } from '../../i18n'
import { en } from '../../i18n/en'
import { ko } from '../../i18n/ko'
import { askedLeave, confirmLeave } from './leaveCheck'
import LeavePrompt from './LeavePrompt'
import { __resetSettingFailuresForTest, reportSettingFailure, SETTING_FAILURE_HIDE_MS } from './settingFailures'
import { SettingsPanelHost } from './SettingsPanelHost'
import { useSettingSend } from './useSettingSend'

type Fields = { on: boolean; text: string }
interface Sent {
  patch: Partial<Fields>
  land: () => Promise<void>
  refuse: (error?: unknown) => Promise<void>
}

/** Every send of the control `id`, in order. */
let sends: Record<string, Sent[]> = {}
const refusal = (message = 'disk full') => new BusCommandError({ code: 'INTERNAL', message })
const noAnswer = () => new CommandDeadlineError('x', 10_000)

function Control({ id, saved, off, saidInRow }: { id: string; saved: Fields; off?: boolean; saidInRow?: boolean }) {
  const setting = useSettingSend<Fields>({
    setting: { id, name: () => `Setting ${id}`, keptBy: 'daemon' },
    saved,
    source: saved,
    typed: ['text'],
    off,
    saidInRow: saidInRow ? () => true : undefined,
    send: patch =>
      new Promise<void>((resolve, reject) => {
        ;(sends[id] ??= []).push({
          patch,
          land: () => act(async () => resolve()),
          refuse: (error = refusal()) => act(async () => reject(error)),
        })
      }),
  })
  return (
    <>
      <button data-testid={`${id}-on`} aria-pressed={setting.shown('on')} onClick={() => setting.set({ on: !setting.shown('on') })} />
      <button data-testid={`${id}-both`} onClick={() => setting.set({ on: true, text: 'typed' })} />
      <button
        data-testid={`${id}-text`}
        onClick={() => {
          setting.type('text', 'typed')
          setting.commit()
        }}
      />
    </>
  )
}

const OFF: Fields = { on: false, text: '' }
const page = (...controls: Array<Parameters<typeof Control>[0]>) => (
  <>
    <FailureNotices />
    <input data-testid="elsewhere" />
    <SettingsPanelHost slotId="s1">
      {controls.map(control => (
        <Control key={control.id} {...control} />
      ))}
    </SettingsPanelHost>
    <LeavePrompt label="main" />
  </>
)

const press = (testId: string) => act(async () => void fireEvent.click(screen.getByTestId(testId)))
const last = (id: string) => sends[id][sends[id].length - 1]
const bands = () => [...document.querySelectorAll<HTMLElement>('[data-setting-failure]')]
const texts = () => bands().map(band => band.firstElementChild!.textContent)
const wait = (ms: number) => act(async () => void vi.advanceTimersByTime(ms))
const said = (id: string, detail = 'disk full') => `Setting ${id}: ${en.pcLink.refusedOther} ${en.pcLink.refusalTryAgain} ${detail}`
/** Shows until `ms` from now, and no longer. */
const goesAfter = async (ms: number) => {
  await wait(ms - 1)
  expect(bands()).toHaveLength(1)
  await wait(1)
  expect(bands()).toHaveLength(0)
}
/** Presses the switch of `id` and refuses it. */
const fail = async (id: string, error?: unknown) => {
  await press(`${id}-on`)
  await last(id).refuse(error)
}

let inFront = true
const bringToFront = (front: boolean) =>
  act(() => {
    inFront = front
    window.dispatchEvent(new Event(front ? 'focus' : 'blur'))
  })

beforeEach(() => {
  vi.useFakeTimers()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  inFront = true
  vi.spyOn(document, 'hasFocus').mockImplementation(() => inFront)
  sends = {}
})
afterEach(() => {
  act(() => askedLeave()?.settle(false))
  cleanup()
  __resetSettingFailuresForTest()
  vi.restoreAllMocks()
  vi.useRealTimers()
  setLanguage('en')
})

describe('what is said in a band', () => {
  it('a refused switch: once, with its name and the reason, the control back at the old value', async () => {
    render(page({ id: 'a', saved: OFF }))
    await press('a-on')
    expect(bands()).toHaveLength(0)
    await last('a').refuse()
    expect(texts()).toEqual([said('a')])
    expect(bands()[0].getAttribute('role')).toBe('alert')
    expect(bands()[0].className).toContain('band-danger')
    expect(bands()[0].querySelector('bdi[data-outside]')?.textContent).toBe('disk full')
    expect(screen.getByTestId('a-on').getAttribute('aria-pressed')).toBe('false')
  })

  it('no answer: as a warning, not as a failure, and in words of its own though the control gave none', async () => {
    render(page({ id: 'a', saved: OFF }))
    await fail('a', noAnswer())
    expect(texts()).toEqual([`Setting a: ${en.pcLink.noAnswerSwitch}`])
    expect(bands()[0].getAttribute('role')).toBe('status')
    expect(bands()[0].className).toContain('band-warning')
  })

  it('follows a language switch without starting its time again', async () => {
    render(page({ id: 'a', saved: OFF }))
    await fail('a')
    await wait(10_000)
    act(() => setLanguage('ko'))
    expect(texts()[0]).toContain(ko.pcLink.refusedOther)
    expect(screen.getByRole('button', { name: ko.settings.dismissFailed })).toBeTruthy()
    await goesAfter(5000)
  })

  it.each([
    ['a typed value', 'a-text', {}],
    ['a switch sent together with its field', 'a-both', {}],
    ['what the row says itself', 'a-on', { saidInRow: true }],
  ])('not %s', async (_name, button, over) => {
    render(page({ id: 'a', saved: OFF, ...over }))
    await press(button)
    await last('a').refuse()
    expect(bands()).toHaveLength(0)
  })
})

describe('how long it shows', () => {
  it('15 s', async () => {
    expect(SETTING_FAILURE_HIDE_MS).toBe(15_000)
    render(page({ id: 'a', saved: OFF }))
    await fail('a')
    await goesAfter(15_000)
  })

  const elsewhere = () => screen.getByTestId('elsewhere')
  it.each([
    ['the pointer is on it', () => fireEvent.mouseEnter(bands()[0]), () => fireEvent.mouseLeave(bands()[0])],
    ['the focus is in it', async () => act(async () => bands()[0].querySelector('button')!.focus()), async () => act(async () => elsewhere().focus())],
    ['its window is in the background', () => bringToFront(false), () => bringToFront(true)],
  ])('while %s its time stands still, and then starts again in full', async (_name, hold, release) => {
    render(page({ id: 'a', saved: OFF }))
    await fail('a')
    await wait(14_000)
    await hold()
    await wait(3_600_000)
    expect(bands()).toHaveLength(1)
    await release()
    await goesAfter(15_000)
  })

  it('while it is under an open dialog its time stands still, and then starts again in full', async () => {
    render(page({ id: 'a', saved: OFF }))
    await fail('a')
    await wait(14_000)
    const dialog = render(
      <Modal testId="dialog" labelledBy="x" onBack="must-answer">
        <button />
      </Modal>,
    )
    await wait(3_600_000)
    expect(bands()).toHaveLength(1)
    dialog.unmount()
    await goesAfter(15_000)
  })

  it('one that comes while the window is in the background waits for it', async () => {
    render(page({ id: 'a', saved: OFF }))
    bringToFront(false)
    await fail('a')
    await wait(3_600_000)
    expect(bands()).toHaveLength(1)
    bringToFront(true)
    await goesAfter(15_000)
  })

  it('its ✕ takes it away, and it does not come back', async () => {
    const { rerender } = render(page({ id: 'a', saved: OFF }))
    await fail('a')
    fireEvent.click(screen.getByRole('button', { name: en.settings.dismissFailed }))
    expect(bands()).toHaveLength(0)
    rerender(page({ id: 'a', saved: { ...OFF } }))
    expect(bands()).toHaveLength(0)
  })
})

describe('several', () => {
  it('a second failure of the same setting takes the place of the first and has the whole time; another setting has a band of its own', async () => {
    render(page({ id: 'a', saved: OFF }, { id: 'b', saved: OFF }))
    await fail('a', refusal('first'))
    await fail('b')
    const first = bands()[0]
    await wait(14_000)
    await fail('a', refusal('second'))
    expect(texts()).toEqual([said('b'), said('a', 'second')])
    // A new element, so that a screen reader reads it out.
    expect(first.isConnected).toBe(false)
    await wait(1000)
    expect(texts()).toEqual([said('a', 'second')])
    await goesAfter(14_000)
  })
})

// Two pages in one window can each have a send of the same setting out: neither sees the other's.
it('a failure reported over the one of the same setting stands in its place as a new band with the whole time, and what ended the first leaves it alone', async () => {
  const report = (id: string, text: string) => reportSettingFailure({ setting: { id, name: () => id, keptBy: 'shell' }, noAnswer: false, words: () => text })
  render(page())
  let endFirst = () => {}
  act(() => void (endFirst = report('a', 'first')))
  const first = bands()[0]
  await wait(14_000)
  act(() => void report('b', 'other'))
  act(() => void report('a', 'second'))
  expect(texts()).toEqual(['second', 'other'])
  expect(first.isConnected).toBe(false)
  act(() => endFirst())
  await wait(14_999)
  expect(texts()).toEqual(['second', 'other'])
  await wait(1)
  expect(texts()).toEqual([])
})

describe('it goes early', () => {
  it('when the setting comes to have the value', async () => {
    const { rerender } = render(page({ id: 'a', saved: OFF }))
    await fail('a')
    rerender(page({ id: 'a', saved: { ...OFF } }))
    expect(bands()).toHaveLength(1)
    rerender(page({ id: 'a', saved: { ...OFF, on: true } }))
    expect(bands()).toHaveLength(0)
  })

  it('as a newer value goes out, before its answer', async () => {
    render(page({ id: 'a', saved: OFF }))
    await fail('a')
    await press('a-on')
    expect(bands()).toHaveLength(0)
    await last('a').land()
    expect(bands()).toHaveLength(0)
  })

  it('as the page around the control is blocked, and does not come back after it', async () => {
    const { rerender } = render(page({ id: 'a', saved: OFF }))
    await fail('a')
    rerender(page({ id: 'a', saved: OFF, off: true }))
    expect(bands()).toHaveLength(0)
    rerender(page({ id: 'a', saved: OFF }))
    expect(bands()).toHaveLength(0)
  })

  it('not because the field beside the switch is sent', async () => {
    render(page({ id: 'a', saved: OFF }))
    await fail('a')
    await press('a-text')
    expect(sends.a.map(({ patch }) => patch)).toEqual([{ on: true }, { text: 'typed' }])
    expect(bands()).toHaveLength(1)
  })
})

describe('the panel goes', () => {
  it('the band stays for its time, and a newer value sent from a page opened again takes it away', async () => {
    const { rerender } = render(page({ id: 'a', saved: OFF }))
    await fail('a')
    rerender(page())
    expect(texts()).toEqual([said('a')])
    await wait(14_000)
    rerender(page({ id: 'a', saved: OFF }))
    expect(bands()).toHaveLength(1)
    await press('a-on')
    expect(bands()).toHaveLength(0)
    await last('a').refuse()
    rerender(page())
    await goesAfter(15_000)
  })
})

describe('a leave that waits for the send', () => {
  const leave = () => act(async () => void confirmLeave(['s1']))
  const prompt = () => screen.queryByTestId('leave-prompt-error')?.querySelector('p')?.textContent ?? null
  const answer = (go: boolean) => act(async () => askedLeave()!.settle(go))

  it.each([['[Cancel]', false], ['[Leave]', true]])('the failure the prompt says has no band, also after %s; the others come then', async (_name, go) => {
    render(page({ id: 'a', saved: OFF }, { id: 'b', saved: OFF }))
    await press('a-on')
    await press('b-on')
    await leave()
    await last('b').refuse(refusal('second'))
    expect(bands()).toHaveLength(0)
    await last('a').refuse(refusal('first'))
    expect(prompt()).toContain('first')
    expect(bands()).toHaveLength(0)
    await answer(go)
    expect(texts()).toEqual([said('b', 'second')])
  })

  it('called off before the answer said nothing, so the band comes', async () => {
    render(page({ id: 'a', saved: OFF }))
    await press('a-on')
    await leave()
    await answer(false)
    await last('a').refuse()
    expect(texts()).toEqual([said('a')])
  })

  it('a later failure of the control whose first one the prompt said has its band', async () => {
    render(page({ id: 'a', saved: OFF }))
    await press('a-on')
    await leave()
    await last('a').refuse()
    await answer(false)
    expect(bands()).toHaveLength(0)
    await fail('a', refusal('again'))
    expect(texts()).toEqual([said('a', 'again')])
  })
})
