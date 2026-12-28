// RestoreModal — it covers main and blocks input · shortcuts stop · it closes only by state (TRD S21-storage §6-7 · §8 「frontend modal」).
//
// Run the whole wiring (AppLayout + restoreClient + the shortcut dispatcher) over a fake IPC — the modal alone cannot measure 「blocks main」
// (the lock is one set: the modal stack's `inert` plus the modal's focus · stop). The title row that stays usable (ADR-0540) is in
// `titleRowUnderModal.test.tsx`; the stand-in WindowLayout here has none, so everything is blocked.

import { StrictMode, useRef, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest'

// The canvas is out of interest — we only check whether input beneath it is locked. The notice layer is received as `notices` and drawn inside it.
vi.mock('./WindowLayout', () => ({
  default: ({ notices }: { notices?: ReactNode }) => (
    <div data-testid="window-layout">
      {notices}
      <input data-testid="under-input" />
    </div>
  ),
}))
vi.mock('./ConnectionNotice', () => ({ default: () => null }))

import AppLayout from './AppLayout'
import { formatSavedAt } from './RestoreModal'
import { createRestoreClient, type RestoreStatusView } from '../../api/restoreClient'
import { deferred, fakeRestoreIpc, flush, view } from '../../api/testing/fakeRestoreIpc'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest, register } from '../../commands/registry'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../../keymap/rows'
import { setLanguage, t } from '../../i18n'
import { SHOW_AFTER_MS } from '../ui/daemonWait'
import { MODAL_GUARD_MS } from '../ui/Modal'
import { useModalLayer } from '../ui/modalStack'
import type { AnswerReply } from '../../../src-tauri/bindings/AnswerReply'

async function settle(): Promise<void> {
  await act(async () => {
    await flush()
  })
}

function mount(initial: RestoreStatusView, opts: { strict?: boolean } = {}) {
  const f = fakeRestoreIpc(initial)
  const client = createRestoreClient(f.ipc)
  const ui = <AppLayout restore={client} />
  const r = render(opts.strict ? <StrictMode>{ui}</StrictMode> : ui)
  // The body child the modal stack locks.
  const layer = () => r.container
  return { f, client, layer, ...r }
}

const dialog = () => screen.queryByRole('alertdialog')
const overlay = () => screen.queryByTestId('restore-overlay')
/** Past the question's first second (ADR-0547) — the IPC fakes run on promises alone, which the fake clock leaves as they are. */
const pastGuard = () => act(() => void vi.advanceTimersByTime(MODAL_GUARD_MS))
const acceptBtn = () => screen.getByRole('button', { name: t('restore.accept') }) as HTMLButtonElement
const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'
const rejectBtn = () => screen.getByRole('button', { name: t('restore.reject') }) as HTMLButtonElement

function fireCtrlTab(target: EventTarget): KeyboardEvent {
  const e = new KeyboardEvent('keydown', { key: 'Tab', ctrlKey: true, bubbles: true, cancelable: true })
  target.dispatchEvent(e)
  return e
}

let disposeKeys: (() => void) | null = null
let shortcut: Mock<() => void>

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['performance', 'setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  shortcut = vi.fn<() => void>()
  register({ id: 'tab.next', title: () => 'next', run: shortcut })
  // The Ctrl+Tab row `tabCommands.ts` contributes — that module is not loaded here.
  __resetDefaultKeybindingsForTest()
  registerDefaultKeybindings([{ key: 'ctrl+tab', area: 'global', command: 'tab.next' }])
  disposeKeys = installKeybindings()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
})

afterEach(() => {
  cleanup()
  disposeKeys?.()
  disposeKeys = null
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('RestoreModal — covers and blocks', () => {
  it('if the first pull is awaiting it draws at once, and locks the layout beneath it with inert', async () => {
    const { layer } = mount(view('awaiting'))
    await settle()
    expect(dialog()).not.toBeNull()
    expect(layer().hasAttribute('inert')).toBe(true)
    expect(layer().contains(screen.getByTestId('under-input'))).toBe(true)
    // The modal is outside the locked layer — if inside, it locks itself too.
    expect(layer().contains(dialog())).toBe(false)
  })

  // ADR-0540: only the modal stack blocks — so it must hold from the commit that draws the question, before anything can paint or be pressed.
  it('from the commit that draws the question the window is locked, the focus is in it and the shortcuts are stopped', async () => {
    const { f, layer } = mount(view('none'))
    await settle()
    // A MutationObserver callback is the first code to run after that commit.
    const atCommit: unknown[] = []
    const observer = new MutationObserver(() => {
      if (overlay() === null || atCommit.length > 0) return
      fireCtrlTab(document.body)
      atCommit.push(layer().hasAttribute('inert'), document.activeElement === dialog(), shortcut.mock.calls.length)
    })
    observer.observe(document.body, { childList: true })
    f.server.view = view('awaiting')
    f.push('awaiting')
    await settle()
    observer.disconnect()
    expect(atCommit).toEqual([true, true, 0])
  })

  it('the notice layer is also inside the locked layer, and the modal is outside it · above it (z-50 > 40)', async () => {
    const { layer } = mount(view('awaiting', { saves: false }))
    await settle()
    const notices = screen.getByTestId('notice-overlay')
    expect(layer().hasAttribute('inert')).toBe(true)
    expect(layer().contains(notices)).toBe(true)
    expect(notices.contains(screen.getByRole('status'))).toBe(true)
    expect(getComputedStyle(notices).zIndex).toBe('40')
    expect(layer().contains(overlay())).toBe(false)
    expect(overlay()?.style.zIndex).toBe('50')
  })

  // ADR-0468: the approval popup and this modal share main's modal stack — one already open (a stand-in here) goes inert beneath the
  //   restore question when it appears, and the restore question stays usable.
  it('is on the window\'s modal stack — a modal open before it goes beneath it, and gets its turn back after the answer', async () => {
    function Earlier() {
      const ref = useRef<HTMLDivElement>(null)
      useModalLayer(ref)
      return createPortal(<div ref={ref} data-earlier-modal="" />, document.body)
    }
    render(<Earlier />)
    const earlier = document.querySelector('[data-earlier-modal]') as HTMLElement
    mount(view('awaiting'))
    await settle()
    pastGuard()
    expect(overlay()?.parentElement).toBe(document.body)
    expect(overlay()?.hasAttribute('inert')).toBe(false)
    expect(earlier.hasAttribute('inert')).toBe(true)

    fireEvent.click(acceptBtn())
    await settle()
    expect(dialog()).toBeNull()
    expect(earlier.hasAttribute('inert')).toBe(false)
  })

  it('what had the focus before the question came has it again after the answer', async () => {
    const { f } = mount(view('none'))
    await settle()
    const under = screen.getByTestId('under-input')
    act(() => under.focus())
    f.server.view = view('awaiting')
    f.push('awaiting')
    await settle()
    expect(document.activeElement).toBe(dialog())
    pastGuard()
    fireEvent.click(rejectBtn())
    await settle()
    expect(dialog()).toBeNull()
    expect(document.activeElement).toBe(under)
  })

  it('when a modal above it closes, the focus comes back to the dialog box, not to a button (ADR-0547)', async () => {
    mount(view('awaiting'))
    await settle()
    acceptBtn().focus()
    function Above() {
      const ref = useRef<HTMLDivElement>(null)
      useModalLayer(ref)
      return createPortal(
        <div ref={ref}>
          <button type="button" data-above-button="">
            above
          </button>
        </div>,
        document.body,
      )
    }
    const above = render(<Above />)
    ;(document.querySelector('[data-above-button]') as HTMLElement).focus()
    above.unmount()
    expect(document.activeElement).toBe(dialog())
  })

  it('even with a load without a saves field (version mismatch with the shell) the modal shows — there is no guard ⅱ notice', async () => {
    const { saves: _omit, ...withoutSaves } = view('awaiting')
    mount(withoutSaves as RestoreStatusView)
    await settle()
    pastGuard()
    expect(dialog()).not.toBeNull()
    expect(screen.queryByRole('status')).toBeNull()

    fireEvent.click(rejectBtn())
    await settle()
    expect(dialog()).toBeNull()
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('even with a load where state_file is an unknown value (version mismatch with the shell) the modal shows — there is no notice', async () => {
    mount({ ...view('awaiting', { saves: false }), state_file: 'from_a_newer_shell' as never })
    await settle()
    pastGuard()
    expect(dialog()).not.toBeNull()
    expect(screen.queryByRole('status')).toBeNull()

    fireEvent.click(acceptBtn())
    await settle()
    expect(dialog()).toBeNull()
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('if not awaiting there is neither a covering layer nor inert', async () => {
    const { layer } = mount(view('none'))
    await settle()
    expect(dialog()).toBeNull()
    expect(overlay()).toBeNull()
    expect(layer().hasAttribute('inert')).toBe(false)
  })

  it('shows only the saved time · window count · tab count', async () => {
    const at = new Date(2026, 9, 5, 14, 3).getTime()
    mount(view('awaiting', { saved_at_ms: at, windows: 3, tabs: 7 }))
    await settle()
    const d = dialog() as HTMLElement
    expect(d.querySelector('[data-restore-saved-at]')?.textContent).toBe(formatSavedAt(at))
    expect(formatSavedAt(at)).toContain('14:03')
    expect(d.querySelector('[data-restore-windows]')?.textContent).toBe('3')
    expect(d.querySelector('[data-restore-tabs]')?.textContent).toBe('7')
  })

  it('while up the shortcut dispatcher stops, and runs again after the answer (N4)', async () => {
    mount(view('awaiting'))
    await settle()
    pastGuard()
    const blocked = fireCtrlTab(document.body)
    expect(shortcut).not.toHaveBeenCalled()
    expect(blocked.defaultPrevented).toBe(false)

    fireEvent.click(acceptBtn())
    await settle()
    expect(dialog()).toBeNull()
    fireCtrlTab(document.body)
    expect(shortcut).toHaveBeenCalledTimes(1)
  })

  it('moves focus to the dialog box, on no button (ADR-0547) — also focus that was on an input beneath it', async () => {
    const { f } = mount(view('none'))
    await settle()
    const under = screen.getByTestId('under-input')
    under.focus()
    expect(document.activeElement).toBe(under)

    f.server.view = view('awaiting')
    f.push('awaiting')
    await settle()
    expect(document.activeElement).toBe(dialog())
  })

  it('a press outside the box does not take the focus out (its mousedown default is prevented); inside it stays native', async () => {
    mount(view('awaiting'))
    await settle()
    expect(fireEvent.mouseDown(overlay() as HTMLElement)).toBe(false)
    // The box takes the focus of a press on its text (`tabIndex` -1).
    expect(fireEvent.mouseDown(screen.getByRole('heading'))).toBe(true)
    expect(dialog()?.tabIndex).toBe(-1)
    expect(fireEvent.mouseDown(acceptBtn())).toBe(true)
  })

  // ADR-0373: the formatter follows the UI language, made per language when used.
  it('formatSavedAt — in the locale of the UI language', () => {
    const at = new Date(2026, 9, 21, 14, 3).getTime()
    const options = { year: 'numeric', month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const
    try {
      expect(formatSavedAt(at)).toBe(new Intl.DateTimeFormat('en-US', options).format(at))
      setLanguage('ko')
      expect(formatSavedAt(at)).toBe(new Intl.DateTimeFormat('ko-KR', options).format(at))
      expect(formatSavedAt(at)).not.toBe(new Intl.DateTimeFormat('en-US', options).format(at))
    } finally {
      setLanguage('en')
    }
  })

  it('formatSavedAt — formats within the Date range (±8.64e15) and null outside it · for a non-finite value', () => {
    expect(formatSavedAt(8.64e15)).not.toBeNull()
    expect(formatSavedAt(-8.64e15)).not.toBeNull()
    expect(formatSavedAt(8.64e15 + 1)).toBeNull()
    expect(formatSavedAt(1.8e19)).toBeNull()
    expect(formatSavedAt(Number.POSITIVE_INFINITY)).toBeNull()
    expect(formatSavedAt(Number.NaN)).toBeNull()
  })

  it('if the saved time is a value Date cannot represent (near the u64 limit) only that line is dropped and the modal is still usable', async () => {
    const { f } = mount(view('awaiting', { saved_at_ms: 1.8e19 }))
    await settle()
    pastGuard()
    expect(dialog()).not.toBeNull()
    expect(dialog()?.querySelector('[data-restore-saved-at]')).toBeNull()
    expect(dialog()?.querySelector('[data-restore-tabs]')?.textContent).toBe('5')

    fireEvent.click(acceptBtn())
    await settle()
    expect(f.answerArgs).toEqual([true])
    expect(dialog()).toBeNull()
  })

  // ADR-0547: it comes up by itself — it appears at startup, under a click aimed at something else.
  it('a click on its buttons within 1 s of appearing answers nothing; Esc and a backdrop press never close it, before or after', async () => {
    const { f } = mount(view('awaiting'))
    await settle()
    vi.advanceTimersByTime(MODAL_GUARD_MS - 1)
    fireEvent.click(acceptBtn())
    fireEvent.click(rejectBtn())
    fireEvent.keyDown(acceptBtn(), { key: 'Escape' })
    fireEvent.mouseDown(overlay() as HTMLElement, { button: 0 })
    await settle()
    expect(f.answerArgs).toEqual([])
    expect(dialog()).not.toBeNull()
    vi.advanceTimersByTime(1)
    fireEvent.keyDown(acceptBtn(), { key: 'Escape' })
    fireEvent.mouseDown(overlay() as HTMLElement, { button: 0 })
    await settle()
    expect(f.answerArgs).toEqual([])
    expect(dialog()).not.toBeNull()
    fireEvent.click(rejectBtn())
    await settle()
    expect(f.answerArgs).toEqual([false])
  })

  it('Tab cycles inside the modal', async () => {
    mount(view('awaiting'))
    await settle()
    acceptBtn().focus()
    fireEvent.keyDown(acceptBtn(), { key: 'Tab' })
    expect(document.activeElement).toBe(rejectBtn())
    fireEvent.keyDown(rejectBtn(), { key: 'Tab', shiftKey: true })
    expect(document.activeElement).toBe(acceptBtn())
  })

  it('after a StrictMode double effect there is one listener · the dispatcher stays stopped', async () => {
    const { f } = mount(view('awaiting'), { strict: true })
    await settle()
    expect(f.hasListener()).toBe(true)
    expect(f.unlistenCalls).toBe(1)
    expect(dialog()).not.toBeNull()
    fireCtrlTab(document.body)
    expect(shortcut).not.toHaveBeenCalled()
  })

  it('when main goes down (unmount) the dispatcher runs again', async () => {
    const { unmount } = mount(view('awaiting'))
    await settle()
    unmount()
    fireCtrlTab(document.body)
    expect(shortcut).toHaveBeenCalledTimes(1)
  })
})

describe('RestoreModal — answer and closing', () => {
  it('accept answers with accept:true, and closes only in the state pulled again after the answer ends (it does not close at the moment of pressing)', async () => {
    const { f, layer } = mount(view('awaiting'))
    await settle()
    pastGuard()
    const gate = deferred<AnswerReply>()
    f.setOnAnswer(async () => {
      const reply = await gate.promise
      f.server.view = view('answered')
      return reply
    })

    fireEvent.click(acceptBtn())
    await settle()
    expect(f.answerArgs).toEqual([true])
    expect(dialog()).not.toBeNull()
    expect(layer().hasAttribute('inert')).toBe(true)

    gate.resolve({ restored_windows: 2, durable: true })
    await settle()
    expect(dialog()).toBeNull()
    expect(layer().hasAttribute('inert')).toBe(false)
  })

  it('reject answers with accept:false', async () => {
    const { f } = mount(view('awaiting'))
    await settle()
    pastGuard()
    fireEvent.click(rejectBtn())
    await settle()
    expect(f.answerArgs).toEqual([false])
    expect(dialog()).toBeNull()
  })

  it('while an answer is processing both buttons are disabled and a second answer is not made; after a second the pressed one says so', async () => {
    vi.useFakeTimers({ toFake: ['performance', 'setTimeout', 'clearTimeout'] })
    const { f } = mount(view('awaiting'))
    await settle()
    pastGuard()
    const gate = deferred<AnswerReply>()
    f.setOnAnswer(() => gate.promise)

    fireEvent.click(acceptBtn())
    fireEvent.click(rejectBtn())
    await settle()
    expect([isOff(acceptBtn()), isOff(rejectBtn())]).toEqual([true, true])
    act(() => void vi.advanceTimersByTime(SHOW_AFTER_MS))
    expect(isOff(screen.getByRole('button', { name: 'Restoring…' }))).toBe(true)
    expect(isOff(rejectBtn())).toBe(true)
    expect(f.answerArgs).toEqual([true])

    gate.resolve({ restored_windows: 0, durable: true })
    await settle()
  })

  it('on failure it shows an error line, pulls again, and revives the buttons while open', async () => {
    const { f } = mount(view('awaiting'))
    await settle()
    pastGuard()
    f.setOnAnswer(async () => {
      throw 'INTERNAL: shell is still starting'
    })

    fireEvent.click(acceptBtn())
    await settle()
    expect(dialog()).not.toBeNull()
    expect(screen.getByRole('alert').textContent).toBe(t('restore.answerFailed'))
    expect([isOff(acceptBtn()), isOff(rejectBtn())]).toEqual([false, false])
    expect(f.calls.slice(-2)).toEqual(['invoke:restore_answer', 'invoke:restore_status'])
    // Do not show the error string as is.
    expect(dialog()?.textContent).not.toContain('INTERNAL')
  })

  it('the pressed button keeps the focus while its answer is processing and after it failed', async () => {
    const { f } = mount(view('awaiting'))
    await settle()
    pastGuard()
    const gate = deferred<AnswerReply>()
    f.setOnAnswer(() => gate.promise)
    rejectBtn().focus()
    fireEvent.click(rejectBtn())
    await settle()
    // `aria-disabled`, not `disabled`: Chromium drops the focus of a button that becomes disabled (jsdom does not).
    expect([isOff(rejectBtn()), rejectBtn().disabled]).toEqual([true, false])
    gate.reject('INTERNAL')
    await settle()
    expect(isOff(rejectBtn())).toBe(false)
    expect(document.activeElement).toBe(rejectBtn())
  })

  it('pressing again lifts the earlier error line', async () => {
    const { f } = mount(view('awaiting'))
    await settle()
    pastGuard()
    f.setOnAnswer(async () => {
      throw 'CONFLICT'
    })
    fireEvent.click(acceptBtn())
    await settle()
    expect(screen.queryByRole('alert')).not.toBeNull()

    const gate = deferred<AnswerReply>()
    f.setOnAnswer(() => gate.promise)
    fireEvent.click(acceptBtn())
    await settle()
    expect(screen.queryByRole('alert')).toBeNull()
    gate.resolve({ restored_windows: 0, durable: true })
    await settle()
  })

  it('it stays open even when a revert notice (awaiting) arrives', async () => {
    const { f } = mount(view('awaiting'))
    await settle()
    pastGuard()
    const gate = deferred<AnswerReply>()
    f.setOnAnswer(() => gate.promise)
    fireEvent.click(acceptBtn())
    await settle()

    f.push('awaiting')
    await settle()
    expect(dialog()).not.toBeNull()

    gate.reject('INTERNAL')
    await settle()
    expect(dialog()).not.toBeNull()
    expect(isOff(acceptBtn())).toBe(false)
  })
})

describe('RestoreModal — restore:changed', () => {
  it('it is updated by notices — it shows if it appears from none, and closes if it is an answer (answered) sent over the bus', async () => {
    const { f } = mount(view('none'))
    await settle()
    expect(dialog()).toBeNull()

    f.server.view = view('awaiting', { tabs: 9 })
    f.push('awaiting')
    await settle()
    expect(dialog()?.querySelector('[data-restore-tabs]')?.textContent).toBe('9')

    f.server.view = view('answered')
    f.push('answered')
    await settle()
    expect(dialog()).toBeNull()
    fireCtrlTab(document.body)
    expect(shortcut).toHaveBeenCalledTimes(1)
  })
})

describe('RestoreModal — the reject warning splits on durable', () => {
  const warningText = () => dialog()?.querySelector('[data-restore-warning]')?.textContent

  it('with durable:true 「deletes · cannot be undone」', async () => {
    mount(view('awaiting', { durable: true }))
    await settle()
    expect(warningText()).toBe(t('restore.rejectWarning'))
  })

  it.each([
    ['a run that could not read state.json (guard ⅰ)', 'unreadable' as const],
    ['a run that could not make a copy (guard ⅱ — state_file is ok)', 'ok' as const],
  ])('with durable:false 「stays as is and is asked again on the next run」 — %s', async (_label, stateFile) => {
    mount(view('awaiting', { durable: false, state_file: stateFile }))
    await settle()
    const text = warningText()
    expect(text).toBe(t('restore.rejectWarningNotSaving'))
    expect(text).not.toContain('cannot be undone')
    // There are two causes, so we do not name the file.
    expect(text).not.toContain('state.json')
  })

  it('with durable:true even if state_file is unreadable 「deletes」 — the warning does not look at state_file', async () => {
    mount(view('awaiting', { durable: true, state_file: 'unreadable' }))
    await settle()
    expect(warningText()).toBe(t('restore.rejectWarning'))
  })

  it('if durable is null while asking (a value that does not come) it leans toward 「deletes · cannot be undone」', async () => {
    mount(view('awaiting', { durable: null }))
    await settle()
    expect(warningText()).toBe(t('restore.rejectWarning'))
  })
})

describe('AppLayout — state file notice', () => {
  it('reads state_file from the same state set and shows it over main', async () => {
    mount(view('none', { state_file: 'corrupt_copied_aside' }))
    await settle()
    expect(screen.getByRole('status').textContent).toContain('state.json.corrupt')
  })

  // For guard ⅱ, `state_file` is `ok`, so after answering, the single field that carries that fact is `saves` (guard ⅱ notice — ADR-0276).
  it.each([
    ['accept', () => acceptBtn()],
    ['reject', () => rejectBtn()],
  ])('the guard ⅱ (saves:false · ok) notice stays after the modal is closed by %s', async (_label, button) => {
    mount(view('awaiting', { saves: false }))
    await settle()
    pastGuard()
    expect(dialog()).not.toBeNull()

    fireEvent.click(button())
    await settle()
    expect(dialog()).toBeNull()
    const notice = screen.getByRole('status')
    expect(notice.textContent).toContain(t('restore.stateFileNotSaving'))
    expect(notice.getAttribute('data-state-file')).toBe('ok')
  })

  it('a run that saves (saves:true · ok) has no notice even after answering', async () => {
    mount(view('awaiting'))
    await settle()
    pastGuard()
    fireEvent.click(acceptBtn())
    await settle()
    expect(dialog()).toBeNull()
    expect(screen.queryByRole('status')).toBeNull()
  })
})
