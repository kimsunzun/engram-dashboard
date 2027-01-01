// The send the form dialogs share (`useDialogSubmit.ts`), over a dialog of its own; what each dialog sends and says is in their tests.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { CommandDeadlineError } from '../../../api/agentClient'
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { SendButton } from '../../../components/ui/SendButton'
import { forgetNotices, raised } from '../../../components/ui/testing/notices'
import { answerBack } from '../../../device/backLayers'
import { en } from '../../../i18n/en'
import { NoticeLine } from './peerUi'
import { advance, click, isOff } from './testing/dialogFixtures'
import { useDialogSubmit, type DialogSubmitOptions } from './useDialogSubmit'

const onClose = vi.fn()
let answer: { resolve: () => void; reject: (e: unknown) => void }
const send = vi.fn(() => new Promise<void>((resolve, reject) => (answer = { resolve, reject })))

function Form(options: Partial<DialogSubmitOptions>) {
  const form = useDialogSubmit({ send, onClose, ...options })
  return (
    <Dialog
      testId="form"
      title="Form"
      {...form.dialog}
      actions={
        <>
          <button data-testid="edit" onClick={form.clearNotice} />
          <span data-testid="sent">{String(form.sent)}</span>
          <SendButton {...form.button} testId="send" label="Save" busyLabel="Saving…" />
        </>
      }
    >
      <NoticeLine notice={form.notice} />
    </Dialog>
  )
}

const line = () => screen.queryByRole('status')?.textContent ?? null
const esc = () => fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
const settle = (how: () => void) => act(async () => how())

beforeEach(() => {
  vi.useFakeTimers()
  forgetNotices()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  vi.spyOn(console, 'info').mockImplementation(() => {})
})
afterEach(() => {
  cleanup()
  onClose.mockClear()
  send.mockClear()
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('useDialogSubmit', () => {
  it('an answer closes the dialog', async () => {
    render(<Form />)
    expect(screen.getByTestId('sent').textContent).toBe('false')
    await click(screen.getByTestId('send'))
    expect(screen.getByTestId('sent').textContent).toBe('true')
    expect(onClose).not.toHaveBeenCalled()
    await settle(() => answer.resolve())
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('while it waits a second press sends nothing, Esc and Back do nothing, and the button says so after a second', async () => {
    render(<Form />)
    await click(screen.getByTestId('send'))
    await click(screen.getByTestId('send'))
    expect(send).toHaveBeenCalledTimes(1)
    esc()
    act(() => expect(answerBack()).toBe(true))
    expect(onClose).not.toHaveBeenCalled()
    expect(screen.getByTestId('send').textContent).toBe('Save')
    await advance(SHOW_AFTER_MS)
    expect(screen.getByTestId('send').textContent).toBe('Saving…')
  })

  it.each([
    ['a refusal', new Error('disk full'), en.ui.commandFailed],
    ['no answer in time', new CommandDeadlineError('x', 1), en.ui.commandNoAnswer],
  ])('%s keeps it open with the app\'s sentence and no popup, the button and Esc on again; a changed field takes the line away', async (_what, error, text) => {
    render(<Form />)
    await click(screen.getByTestId('send'))
    await settle(() => answer.reject(error))
    expect(line()).toBe(text)
    expect(raised()).toEqual([])
    expect(isOff(screen.getByTestId('send'))).toBe(false)
    expect(onClose).not.toHaveBeenCalled()
    await click(screen.getByTestId('edit'))
    expect(line()).toBeNull()
    esc()
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('the next send takes the line of the last one away', async () => {
    render(<Form />)
    await click(screen.getByTestId('send'))
    await settle(() => answer.reject(new Error('disk full')))
    await click(screen.getByTestId('send'))
    expect(line()).toBeNull()
  })

  it('what cannot be sent turns the button off', async () => {
    render(<Form send={null} />)
    expect(isOff(screen.getByTestId('send'))).toBe(true)
  })

  it('what follows a refusal holds the same button, with the line shown, and is no part of a no-answer', async () => {
    let done = () => {}
    const onRefused = vi.fn((wait: Parameters<NonNullable<DialogSubmitOptions['onRefused']>>[0]) =>
      wait.run(() => new Promise<void>(resolve => (done = resolve))).then(() => {}),
    )
    render(<Form onRefused={onRefused} />)
    await click(screen.getByTestId('send'))
    await settle(() => answer.reject(new CommandDeadlineError('x', 1)))
    expect(onRefused).not.toHaveBeenCalled()
    await click(screen.getByTestId('send'))
    await settle(() => answer.reject(new Error('disk full')))
    expect(onRefused).toHaveBeenCalledTimes(1)
    expect(line()).toBe(en.ui.commandFailed)
    expect(isOff(screen.getByTestId('send'))).toBe(true)
    await settle(() => done())
    expect(isOff(screen.getByTestId('send'))).toBe(false)
  })

  it('an answer that comes after the dialog was left does not close the one opened since', async () => {
    const seen: string[] = []
    let next = () => {}
    function Host() {
      const [name, setName] = useState<string | null>('first')
      next = () => setName(now => (now === 'first' ? 'second' : null))
      seen.push(String(name))
      return name === null ? null : <Form key={name} onClose={() => setName(null)} />
    }
    render(<Host />)
    await click(screen.getByTestId('send'))
    const first = answer
    act(() => next())
    await settle(() => first.resolve())
    expect(screen.queryByTestId('form')).not.toBeNull()
    expect(seen[seen.length - 1]).toBe('second')
  })

  it.each([
    ['is said in the popup', false, [en.ui.commandFailed]],
    ['is nobody\'s failure once the list shows what was sent', true, []],
  ])('a refusal that comes after the dialog was left %s', async (_what, shown, words) => {
    const landed = { current: false }
    const { unmount } = render(<Form landed={landed} />)
    await click(screen.getByTestId('send'))
    landed.current = shown
    unmount()
    await settle(() => answer.reject(new Error('disk full')))
    expect(raised()).toEqual(words)
  })
})
