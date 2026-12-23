// ADR-0493: the shared confirmation dialog — the default button and its keys, Esc and the backdrop, the third button, the danger look,
//   the move hold, the wait of a confirmed act and its notice (`waiting` · `notice`), "Do not ask me again" over the real settings client (only the Tauri IPC is fake), and `useConfirm`'s skip.
// The settings client is one module instance for the file, so each push carries a higher `rev`.

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { StrictMode, useEffect, useRef, useState } from 'react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const keys = vi.hoisted(() => ({ paused: [] as boolean[] }))
vi.mock('../../commands/keybindings', async importOriginal => ({
  ...(await importOriginal<typeof import('../../commands/keybindings')>()),
  pauseKeybindings: () => {
    keys.paused.push(true)
    return () => keys.paused.push(false)
  },
}))
const ipc = vi.hoisted(() => ({
  handler: null as null | ((payload: unknown) => void),
  invoke: vi.fn(),
}))
vi.mock('../../api/settingsClient', async importOriginal => {
  const real = await importOriginal<typeof import('../../api/settingsClient')>()
  return {
    ...real,
    settingsClient: real.createSettingsClient({
      listen: async (_event, handler) => {
        ipc.handler = handler
        return () => {}
      },
      invoke: <T,>(cmd: string, args?: Record<string, unknown>) => ipc.invoke(cmd, args) as Promise<T>,
    }),
  }
})

import { settingsClient } from '../../api/settingsClient'
import { t } from '../../i18n'
import { ConfirmDialog, useConfirm, type ConfirmAnswer, type ConfirmOptions } from './ConfirmDialog'
import { SHOW_AFTER_MS, useDaemonWait } from './daemonWait'
import { MODAL_GUARD_MS } from './Modal'

let rev = 0
const pushHidden = (value: string) =>
  act(() => {
    ipc.handler!({ rev: ++rev, items: [{ key: 'confirm.hidden', value, is_default: value === '' }] })
  })
const answered = vi.fn<(answer: ConfirmAnswer) => void>()

/** The dialog while it is up; it goes on any answer, as a host does. */
function Host(options: Partial<ConfirmOptions>) {
  const [open, setOpen] = useState(true)
  if (!open) return null
  return (
    <ConfirmDialog
      // Cast: a partial of the option union lets an alternative label and its default come apart; the cases here keep them together.
      {...({ testId: 'c', title: 'Remove it?', body: 'No files will be deleted.', confirmLabel: 'Remove', ...options } as ConfirmOptions)}
      onAnswer={answer => {
        setOpen(false)
        answered(answer)
      }}
    />
  )
}

const settingsHides = () => ipc.invoke.mock.calls.filter(c => c[0] === 'settings_hide_confirm').map(c => c[1])
/** The shell's answer to an add: the id joins the set it holds (here: this window's copy, which is current in these tests). */
const added = (id: string) => {
  const ids = new Set((settingsClient.get('confirm.hidden') ?? '').split(',').filter(x => x !== ''))
  ids.add(id)
  return { rev: ++rev, key: 'confirm.hidden', value: [...ids].sort().join(','), changed: true }
}
const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'
const advance = async (ms: number) => {
  await act(async () => {
    vi.advanceTimersByTime(ms)
  })
}

beforeAll(async () => {
  ipc.invoke.mockImplementation(async (cmd: string) => {
    if (cmd === 'settings_get') return { rev: 0, items: [] }
    throw new Error(`unexpected ${cmd}`)
  })
  settingsClient.install()
  await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith('settings_get', undefined))
})

beforeEach(() => {
  vi.useFakeTimers()
  answered.mockClear()
  ipc.invoke.mockClear()
  ipc.invoke.mockImplementation(async (cmd: string, args: { id: string }) => {
    if (cmd === 'settings_hide_confirm') return added(args.id)
    throw new Error(`unexpected ${cmd}`)
  })
  pushHidden('')
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('the default button and the keys', () => {
  it('Cancel is the default when none is given: it has the focus at open and Enter on it answers cancel', () => {
    render(<Host />)
    const cancel = screen.getByTestId('c-cancel')
    expect(cancel.textContent).toBe(t('confirm.cancel'))
    expect(document.activeElement).toBe(cancel)
    fireEvent.keyDown(cancel, { key: 'Enter' })
    expect(answered).toHaveBeenCalledWith('cancel')
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('a chosen default has the focus at open, and Enter with the focus on no button answers it', () => {
    render(<Host defaultAnswer="confirm" />)
    expect(document.activeElement).toBe(screen.getByTestId('c-confirm'))
    const dialog = screen.getByRole('alertdialog', { name: 'Remove it?' })
    dialog.focus()
    fireEvent.keyDown(dialog, { key: 'Enter' })
    expect(answered).toHaveBeenCalledWith('confirm')
  })

  it('an alternative default has the focus at open and answers Enter with the focus on no button', () => {
    render(<Host alternativeLabel="Other" defaultAnswer="alternative" />)
    expect(document.activeElement).toBe(screen.getByTestId('c-alternative'))
    const dialog = screen.getByRole('alertdialog', { name: 'Remove it?' })
    dialog.focus()
    fireEvent.keyDown(dialog, { key: 'Enter' })
    expect(answered).toHaveBeenCalledWith('alternative')
  })

  it('an alternative default without an alternative button is refused by the type', () => {
    const accepts = (_options: ConfirmOptions) => true
    // @ts-expect-error -- the alternative can be the default only with an alternative button
    expect(accepts({ testId: 'c', title: 'T', confirmLabel: 'OK', defaultAnswer: 'alternative' })).toBe(true)
    expect(accepts({ testId: 'c', title: 'T', confirmLabel: 'OK', alternativeLabel: 'Other', defaultAnswer: 'alternative' })).toBe(true)
  })

  it('Enter on a button that is not the default answers that button', () => {
    render(<Host />)
    fireEvent.keyDown(screen.getByTestId('c-confirm'), { key: 'Enter' })
    expect(answered).toHaveBeenCalledWith('confirm')
  })

  // ADR-0518
  it('Esc answers cancel; a press on the backdrop answers nothing and the dialog stays', () => {
    render(<Host defaultAnswer="confirm" />)
    fireEvent.mouseDown(screen.getByTestId('c-overlay'), { button: 0 })
    fireEvent.click(screen.getByTestId('c-overlay'))
    expect(answered).not.toHaveBeenCalled()
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    fireEvent.keyDown(screen.getByTestId('c-confirm'), { key: 'Escape' })
    expect(answered.mock.calls).toEqual([['cancel']])
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('is an alertdialog named by its title and described by its body, on the modal stack with shortcuts paused', () => {
    keys.paused.length = 0
    render(<Host />)
    const dialog = screen.getByRole('alertdialog', { name: 'Remove it?' })
    expect(dialog.getAttribute('aria-describedby')).toBe(screen.getByText('No files will be deleted.').id)
    expect(screen.getByTestId('c-overlay').parentElement).toBe(document.body)
    expect(keys.paused).toEqual([true])
  })
})

describe('the buttons', () => {
  it('with an alternative there are three buttons — Cancel, the alternative, the confirm — and each answers its own', () => {
    render(<Host alternativeLabel="Move and remove references too" confirmLabel="Delete anyway" />)
    const buttons = screen.getAllByRole('button')
    expect(buttons.map(b => b.dataset.testid)).toEqual(['c-cancel', 'c-alternative', 'c-confirm'])
    fireEvent.click(screen.getByTestId('c-alternative'))
    expect(answered).toHaveBeenLastCalledWith('alternative')
  })

  it('a custom cancel label replaces "Cancel"', () => {
    render(<Host cancelLabel="Keep" />)
    expect(screen.getByTestId('c-cancel').textContent).toBe('Keep')
  })

  it('danger colors only the confirm button', () => {
    render(<Host danger alternativeLabel="Other" />)
    expect(screen.getByTestId('c-confirm').style.color).toBe('var(--status-danger)')
    expect(screen.getByTestId('c-alternative').style.color).toBe('var(--text)')
    expect(screen.getByTestId('c-cancel').style.color).toBe('var(--text)')
  })
})

describe('the move hold', () => {
  it('without hold the confirm button acts at once', () => {
    render(<Host />)
    expect(isOff(screen.getByTestId('c-confirm'))).toBe(false)
    fireEvent.click(screen.getByTestId('c-confirm'))
    expect(answered).toHaveBeenCalledWith('confirm')
  })

  it('with hold the acting buttons refuse a press — click or Enter — until MODAL_GUARD_MS after open; Cancel never waits', async () => {
    render(<Host hold alternativeLabel="Other" defaultAnswer="confirm" />)
    const confirm = screen.getByTestId('c-confirm')
    expect(isOff(confirm)).toBe(true)
    // ui-rules R16
    expect(confirm.style.cursor).toBe('default')
    expect(isOff(screen.getByTestId('c-alternative'))).toBe(true)
    expect(isOff(screen.getByTestId('c-cancel'))).toBe(false)
    fireEvent.click(confirm)
    fireEvent.click(screen.getByTestId('c-alternative'))
    fireEvent.keyDown(confirm, { key: 'Enter' })
    expect(answered).not.toHaveBeenCalled()
    await advance(MODAL_GUARD_MS)
    expect(isOff(confirm)).toBe(false)
    fireEvent.click(confirm)
    expect(answered).toHaveBeenCalledWith('confirm')
  })

  it('with hold Cancel answers during the hold', () => {
    render(<Host hold />)
    fireEvent.click(screen.getByTestId('c-cancel'))
    expect(answered).toHaveBeenCalledWith('cancel')
  })

  it('with hold a window resize holds the confirm button again', async () => {
    render(<Host hold />)
    await advance(MODAL_GUARD_MS)
    expect(isOff(screen.getByTestId('c-confirm'))).toBe(false)
    act(() => {
      window.dispatchEvent(new Event('resize'))
    })
    expect(isOff(screen.getByTestId('c-confirm'))).toBe(true)
    fireEvent.click(screen.getByTestId('c-confirm'))
    expect(answered).not.toHaveBeenCalled()
  })
})

describe('a dialog that follows another, without hold', () => {
  const Question = (props: { testId: string; question?: string }) => (
    <ConfirmDialog title={props.testId} confirmLabel="Yes" alternativeLabel="No" defaultAnswer="confirm" onAnswer={answered} {...props} />
  )
  const actingOff = (id: string) => [isOff(screen.getByTestId(`${id}-confirm`)), isOff(screen.getByTestId(`${id}-alternative`))]

  it('holds the acting buttons when a modal closed less than MODAL_GUARD_MS before — Cancel answers — and not after that', async () => {
    render(<Question testId="a" />)
    expect(actingOff('a')).toEqual([false, false])
    cleanup()
    await advance(MODAL_GUARD_MS - 1)
    render(<Question testId="b" />)
    expect(actingOff('b')).toEqual([true, true])
    fireEvent.click(screen.getByTestId('b-alternative'))
    fireEvent.keyDown(screen.getByTestId('b-confirm'), { key: 'Enter' })
    expect(answered).not.toHaveBeenCalled()
    fireEvent.click(screen.getByTestId('b-cancel'))
    expect(answered.mock.calls).toEqual([['cancel']])
    cleanup()
    await advance(MODAL_GUARD_MS)
    render(<Question testId="c" />)
    expect(actingOff('c')).toEqual([false, false])
  })

  it('holds them when the dialog over it closes, and when its question changes', async () => {
    const both = (over: boolean, question: string) => (
      <>
        <Question testId="a" question={question} />
        {over && <Question testId="b" />}
      </>
    )
    const { rerender } = render(both(false, '1'))
    rerender(both(true, '1'))
    await advance(MODAL_GUARD_MS)
    expect(actingOff('a')).toEqual([false, false])
    rerender(both(false, '1'))
    expect(actingOff('a')).toEqual([true, true])
    await advance(MODAL_GUARD_MS)
    expect(actingOff('a')).toEqual([false, false])
    rerender(both(false, '2'))
    expect(actingOff('a')).toEqual([true, true])
    fireEvent.click(screen.getByTestId('a-alternative'))
    expect(answered).not.toHaveBeenCalled()
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('a-alternative'))
    expect(answered.mock.calls).toEqual([['alternative']])
  })
})

describe('the wait of the confirmed act', () => {
  let settle!: () => void
  /** A host that keeps the dialog open while the confirmed act waits, as the PC connection tab does. */
  function Waiter() {
    const wait = useDaemonWait()
    const [done, setDone] = useState(false)
    return (
      <ConfirmDialog
        testId="c"
        title="Remove it?"
        confirmLabel="Remove"
        notice={done ? <p role="status">It was refused.</p> : undefined}
        waiting={{ wait, busyLabel: 'Removing…' }}
        onAnswer={answer => {
          answered(answer)
          if (answer !== 'confirm') return
          void wait.run(() => new Promise<void>(resolve => (settle = resolve))).then(() => setDone(true))
        }}
      />
    )
  }

  it('the confirm button is off at once and says the busy label after 1 s; Cancel says Close; then both are back with the notice', async () => {
    render(<Waiter />)
    const confirm = screen.getByTestId('c-confirm')
    const cancel = screen.getByTestId('c-cancel')
    expect(cancel.textContent).toBe(t('confirm.cancel'))
    fireEvent.click(confirm)
    expect(isOff(confirm)).toBe(true)
    expect(isOff(cancel)).toBe(false)
    expect(cancel.textContent).toBe(t('confirm.close'))
    fireEvent.click(confirm)
    expect(answered.mock.calls).toEqual([['confirm']])
    await advance(SHOW_AFTER_MS - 1)
    expect(confirm.textContent).toBe('Remove')
    await advance(1)
    expect(confirm.textContent).toBe('Removing…')
    expect(screen.queryByRole('status')).toBeNull()
    await act(async () => settle())
    expect(screen.getByRole('status').textContent).toBe('It was refused.')
    expect(isOff(confirm)).toBe(false)
    expect(confirm.textContent).toBe('Remove')
    expect(cancel.textContent).toBe(t('confirm.cancel'))
  })

  it('while it waits Esc, the backdrop and Enter anywhere but on Close answer nothing; Close answers cancel', () => {
    render(<Waiter />)
    const confirm = screen.getByTestId('c-confirm')
    fireEvent.click(confirm)
    answered.mockClear()
    const dialog = screen.getByRole('alertdialog')
    fireEvent.keyDown(screen.getByTestId('c-cancel'), { key: 'Escape' })
    fireEvent.keyDown(confirm, { key: 'Enter' })
    fireEvent.keyDown(dialog, { key: 'Enter' })
    fireEvent.mouseDown(screen.getByTestId('c-overlay'), { button: 0 })
    expect(answered).not.toHaveBeenCalled()
    fireEvent.keyDown(screen.getByTestId('c-cancel'), { key: 'Enter' })
    fireEvent.click(screen.getByTestId('c-cancel'))
    expect(answered.mock.calls).toEqual([['cancel'], ['cancel']])
  })
})

describe('"Do not ask me again"', () => {
  it('shows no checkbox without a hide id', () => {
    render(<Host />)
    expect(screen.queryByTestId('c-hide')).toBeNull()
    expect(screen.queryByText(t('confirm.doNotAskAgain'))).toBeNull()
  })

  it('a confirm with the box checked saves the id into the hidden set, then answers confirm and closes', async () => {
    pushHidden('detach-default')
    render(<Host hideId="mount-remove" />)
    const box = screen.getByLabelText(t('confirm.doNotAskAgain'))
    expect(box).toBe(screen.getByTestId('c-hide'))
    fireEvent.click(box)
    fireEvent.click(screen.getByTestId('c-confirm'))
    expect(settingsHides()).toEqual([{ id: 'mount-remove' }])
    // Not before the save has answered.
    expect(answered).not.toHaveBeenCalled()
    await act(async () => {})
    expect(answered).toHaveBeenCalledWith('confirm')
    expect(answered).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(settingsClient.get('confirm.hidden')).toBe('detach-default,mount-remove')
  })

  it('under Strict Mode a confirm with the box checked still answers confirm once the save succeeds', async () => {
    render(
      <StrictMode>
        <Host hideId="mount-remove" />
      </StrictMode>,
    )
    fireEvent.click(screen.getByTestId('c-hide'))
    fireEvent.click(screen.getByTestId('c-confirm'))
    await act(async () => {})
    expect(answered.mock.calls).toEqual([['confirm']])
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('the box cannot be changed while the save is on its way, and can again after a failed save', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    let fail!: () => void
    ipc.invoke.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          fail = () => reject(new Error('disk full'))
        }),
    )
    render(<Host hideId="mount-remove" />)
    const box = screen.getByTestId('c-hide') as HTMLInputElement
    fireEvent.click(box)
    fireEvent.click(screen.getByTestId('c-confirm'))
    expect(box.getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(box)
    expect(box.checked).toBe(true)
    await act(async () => {
      fail()
    })
    expect(box.hasAttribute('aria-disabled')).toBe(false)
    expect(screen.getByRole('alert')).toBeTruthy()
    // Still checked after the failure: confirming again tries the save again instead of answering without it.
    expect(box.checked).toBe(true)
    fireEvent.click(screen.getByTestId('c-confirm'))
    expect(settingsHides()).toHaveLength(2)
    expect(answered).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it('Enter on the focused box starts the save without disabling the box, and the focus stays in the dialog after it fails', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    let fail!: () => void
    ipc.invoke.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          fail = () => reject(new Error('disk full'))
        }),
    )
    render(<Host hideId="mount-remove" defaultAnswer="confirm" />)
    const box = screen.getByTestId('c-hide') as HTMLInputElement
    box.focus()
    fireEvent.click(box)
    fireEvent.keyDown(box, { key: 'Enter' })
    expect(settingsHides()).toHaveLength(1)
    // jsdom keeps the focus on a disabled element, so `disabled` itself is what this checks; a browser would drop the focus.
    expect(box.disabled).toBe(false)
    await act(async () => {
      fail()
    })
    const dialog = screen.getByRole('alertdialog')
    expect(dialog.contains(document.activeElement)).toBe(true)
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })
    expect(answered).toHaveBeenCalledWith('cancel')
    warn.mockRestore()
  })

  it('writes nothing when the box is left unchecked, or when the answer is cancel or the alternative', async () => {
    render(<Host hideId="mount-remove" />)
    fireEvent.click(screen.getByTestId('c-confirm'))
    cleanup()
    for (const choice of ['cancel', 'alternative'] as const) {
      // Past the hold of a dialog that follows the one before.
      await advance(MODAL_GUARD_MS)
      render(<Host hideId="mount-remove" alternativeLabel="Other" />)
      fireEvent.click(screen.getByTestId('c-hide'))
      fireEvent.click(screen.getByTestId(`c-${choice}`))
      cleanup()
    }
    expect(answered.mock.calls.map(c => c[0])).toEqual(['confirm', 'cancel', 'alternative'])
    expect(settingsHides()).toEqual([])
  })

  it('a failed save keeps the dialog open with an alert line, answers nothing and logs the failure', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    ipc.invoke.mockImplementation(async () => {
      throw new Error('disk full')
    })
    render(<Host hideId="mount-remove" />)
    fireEvent.click(screen.getByTestId('c-hide'))
    fireEvent.click(screen.getByTestId('c-confirm'))
    await act(async () => {})
    expect(answered).not.toHaveBeenCalled()
    expect(screen.getByRole('alertdialog')).toBeTruthy()
    expect(screen.getByRole('alert').textContent).toBe(t('confirm.hideFailed', { error: 'disk full' }))
    expect(isOff(screen.getByTestId('c-confirm'))).toBe(false)
    expect(warn).toHaveBeenCalledWith('[confirm] hideConfirm failed:', 'mount-remove', expect.any(Error))
    warn.mockRestore()
  })

  it('after a failed save, unchecking the box takes the alert away and a confirm answers confirm without saving', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    ipc.invoke.mockImplementation(async () => {
      throw new Error('disk full')
    })
    render(<Host hideId="mount-remove" />)
    fireEvent.click(screen.getByTestId('c-hide'))
    fireEvent.click(screen.getByTestId('c-confirm'))
    await act(async () => {})
    fireEvent.click(screen.getByTestId('c-hide'))
    expect(screen.queryByRole('alert')).toBeNull()
    fireEvent.click(screen.getByTestId('c-confirm'))
    expect(answered).toHaveBeenCalledWith('confirm')
    expect(settingsHides()).toHaveLength(1)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    warn.mockRestore()
  })

  it('while the save is on its way no button, Enter, Esc or backdrop answers; the save then answers once', async () => {
    let finish!: () => void
    ipc.invoke.mockImplementation(
      (_cmd: string, args: { id: string }) =>
        new Promise(resolve => {
          finish = () => resolve(added(args.id))
        }),
    )
    render(<Host hideId="mount-remove" />)
    fireEvent.click(screen.getByTestId('c-hide'))
    const confirm = screen.getByTestId('c-confirm')
    fireEvent.click(confirm)
    expect(isOff(confirm)).toBe(true)
    expect(isOff(screen.getByTestId('c-cancel'))).toBe(true)
    fireEvent.click(confirm)
    fireEvent.click(screen.getByTestId('c-cancel'))
    fireEvent.keyDown(confirm, { key: 'Enter' })
    fireEvent.keyDown(confirm, { key: 'Escape' })
    fireEvent.mouseDown(screen.getByTestId('c-overlay'), { button: 0 })
    expect(answered).not.toHaveBeenCalled()
    expect(settingsHides()).toHaveLength(1)
    await act(async () => {
      finish()
    })
    expect(answered.mock.calls).toEqual([['confirm']])
  })
})

describe('useConfirm', () => {
  let ask: ReturnType<typeof useConfirm>['ask']
  function Asker() {
    const confirm = useConfirm()
    ask = confirm.ask
    return <>{confirm.dialog}</>
  }

  it('an id already hidden answers confirm at once, with no dialog', async () => {
    pushHidden('mount-remove')
    render(<Asker />)
    let answer: ConfirmAnswer | undefined
    await act(async () => {
      answer = await ask({ testId: 'c', title: 'Remove it?', confirmLabel: 'Remove', hideId: 'mount-remove' })
    })
    expect(answer).toBe('confirm')
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('an id not hidden shows the dialog and resolves with the answer, and the dialog goes', async () => {
    pushHidden('detach-default')
    render(<Asker />)
    let asked!: Promise<ConfirmAnswer>
    act(() => {
      asked = ask({ testId: 'c', title: 'Remove it?', confirmLabel: 'Remove', hideId: 'mount-remove' })
    })
    expect(screen.getByRole('alertdialog', { name: 'Remove it?' })).toBeTruthy()
    fireEvent.click(screen.getByTestId('c-cancel'))
    await expect(asked).resolves.toBe('cancel')
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('a second ask while one is open settles the first as cancel and shows a fresh dialog — its box unchecked', async () => {
    render(<Asker />)
    let first!: Promise<ConfirmAnswer>
    act(() => {
      first = ask({ testId: 'c', title: 'First?', confirmLabel: 'Remove', hideId: 'mount-remove' })
    })
    fireEvent.click(screen.getByTestId('c-hide'))
    expect((screen.getByTestId('c-hide') as HTMLInputElement).checked).toBe(true)
    let second!: Promise<ConfirmAnswer>
    act(() => {
      second = ask({ testId: 'c', title: 'Second?', confirmLabel: 'Remove', hideId: 'mount-remove' })
    })
    await expect(first).resolves.toBe('cancel')
    expect(screen.getByRole('alertdialog', { name: 'Second?' })).toBeTruthy()
    expect((screen.getByTestId('c-hide') as HTMLInputElement).checked).toBe(false)
    // It took the place of the first: held, as after any dialog of this window.
    fireEvent.click(screen.getByTestId('c-confirm'))
    expect(screen.getByRole('alertdialog', { name: 'Second?' })).toBeTruthy()
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('c-confirm'))
    await expect(second).resolves.toBe('confirm')
    expect(settingsHides()).toEqual([])
  })

  it('a dialog still on screen before its replacement renders cannot answer the newer ask', async () => {
    render(<Asker />)
    let first!: Promise<ConfirmAnswer>
    act(() => {
      first = ask({ testId: 'c', title: 'First?', confirmLabel: 'Remove' })
    })
    const firstConfirm = screen.getByTestId('c-confirm')
    let second!: Promise<ConfirmAnswer>
    let secondAnswer: ConfirmAnswer | undefined
    act(() => {
      second = ask({ testId: 'c', title: 'Second?', confirmLabel: 'Remove' })
      void second.then(a => {
        secondAnswer = a
      })
      // The second dialog has not rendered yet: this press lands on the first one.
      fireEvent.click(firstConfirm)
    })
    await expect(first).resolves.toBe('cancel')
    expect(secondAnswer).toBeUndefined()
    expect(screen.getByRole('alertdialog', { name: 'Second?' })).toBeTruthy()
    fireEvent.click(screen.getByTestId('c-cancel'))
    await expect(second).resolves.toBe('cancel')
  })

  it('a host asking once from its mount effect under Strict Mode gets cancel and no dialog is left behind', async () => {
    let asked: Promise<ConfirmAnswer> | undefined
    function MountAsker() {
      const confirm = useConfirm()
      const once = useRef(false)
      useEffect(() => {
        if (once.current) return
        once.current = true
        asked = confirm.ask({ testId: 'c', title: 'Remove it?', confirmLabel: 'Remove' })
      }, []) // eslint-disable-line react-hooks/exhaustive-deps
      return <>{confirm.dialog}</>
    }
    render(
      <StrictMode>
        <MountAsker />
      </StrictMode>,
    )
    await act(async () => {})
    await expect(asked).resolves.toBe('cancel')
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('the host unmounting while asking settles the ask as cancel', async () => {
    const host = render(<Asker />)
    let asked!: Promise<ConfirmAnswer>
    act(() => {
      asked = ask({ testId: 'c', title: 'Remove it?', confirmLabel: 'Remove' })
    })
    host.unmount()
    await expect(asked).resolves.toBe('cancel')
  })
})
