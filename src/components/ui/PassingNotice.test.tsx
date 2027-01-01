// ADR-0607 decisions 5 · 7: the notices of the window over the real column and queue (`NoticeStack.tsx`) — how long each severity stays, what holds it, the
// newest three, the same words once, the focus, and both languages. What the launch notice adds: `../launch/LaunchNoticePopup.test.tsx`.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { answerBack } from '../../device/backLayers'
import { setLanguage } from '../../i18n'
import { en } from '../../i18n/en'
import { ko } from '../../i18n/ko'
import { BottomRightColumn } from './BottomRightColumn'
import { Modal } from './Modal'
import { raiseNotice } from './noticeQueue'
import './NoticeStack'
import { NOTICE_HIDE_MS, NOTICES_AT_ONCE } from './PassingNotice'
import { forgetNotices, raised } from './testing/notices'

let windowFocused = true

/** Everything is in the column's view (jsdom has no observer). */
class AllInView {
  constructor(readonly callback: (entries: { isIntersecting: boolean; intersectionRatio: number }[]) => void) {}
  observe(): void {
    this.callback([{ isIntersecting: true, intersectionRatio: 1 }])
  }
  disconnect(): void {}
}

const notices = () => [...document.querySelectorAll<HTMLElement>('[data-passing-notice]')]
const words = () => notices().map(el => el.textContent)
const raise = (...args: Parameters<typeof raiseNotice>) => act(() => raiseNotice(...args))
const advance = (ms: number) => act(() => void vi.advanceTimersByTime(ms))
const windowFocus = (on: boolean) => {
  windowFocused = on
  act(() => void window.dispatchEvent(new Event(on ? 'focus' : 'blur')))
}
function mount(): HTMLElement {
  render(
    <>
      <button type="button">behind</button>
      <BottomRightColumn />
    </>,
  )
  const behind = screen.getByRole('button', { name: 'behind' })
  behind.focus()
  return behind
}

beforeEach(() => {
  vi.useFakeTimers()
  forgetNotices()
  windowFocused = true
  vi.stubGlobal('IntersectionObserver', AllInView)
  vi.spyOn(document, 'hasFocus').mockImplementation(() => windowFocused)
  Element.prototype.scrollIntoView = vi.fn()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView
})

describe('how long a notice stays', () => {
  // VS Code's `PURGE_TIMEOUT`.
  it.each([
    ['info', 10_000],
    ['warning', 12_000],
    ['error', 15_000],
  ] as const)('%s: %i ms', (severity, ms) => {
    mount()
    raise(severity, 'ui.commandFailed')
    expect(NOTICE_HIDE_MS[severity]).toBe(ms)
    advance(ms - 1)
    expect(words()).toEqual([en.ui.commandFailed])
    advance(1)
    expect(words()).toEqual([])
    expect(raised()).toEqual([])
  })

  it.each<[string, () => void, () => void]>([
    ['the pointer is over it', () => void fireEvent.mouseEnter(notices()[0]), () => void fireEvent.mouseLeave(notices()[0])],
    ['the focus is in it', () => act(() => notices()[0].querySelector('button')!.focus()), () => act(() => screen.getByRole('button', { name: 'behind' }).focus())],
    ['the window is not active', () => windowFocus(false), () => windowFocus(true)],
  ])('held while %s, then the full time again', async (_what, hold, release) => {
    mount()
    raise('error', 'ui.commandFailed')
    advance(NOTICE_HIDE_MS.error - 1)
    hold()
    advance(NOTICE_HIDE_MS.error * 3)
    expect(notices()).toHaveLength(1)
    release()
    await act(async () => {})
    advance(NOTICE_HIDE_MS.error - 1)
    expect(notices()).toHaveLength(1)
    advance(1)
    expect(notices()).toHaveLength(0)
  })

  it('held under a dialog, where nobody can read it', () => {
    mount()
    const modal = render(<Modal testId="over" labelledBy="over" onEscape={() => {}} onBack="must-answer">{null}</Modal>)
    raise('error', 'ui.commandFailed')
    advance(NOTICE_HIDE_MS.error * 3)
    expect(notices()).toHaveLength(1)
    modal.unmount()
    advance(NOTICE_HIDE_MS.error)
    expect(notices()).toHaveLength(0)
  })
})

describe('how many show', () => {
  it('the same words once: raised again their time starts anew', () => {
    mount()
    for (let i = 0; i < 5; i++) raise('error', 'ui.commandFailed')
    expect(words()).toEqual([en.ui.commandFailed])
    advance(NOTICE_HIDE_MS.error - 1)
    raise('error', 'ui.commandFailed')
    advance(NOTICE_HIDE_MS.error - 1)
    expect(words()).toEqual([en.ui.commandFailed])
    advance(1)
    expect(words()).toEqual([])
  })

  it('the newest three: an older one gives its place to a newer one, and comes back with its full time when there is room', () => {
    mount()
    raise('error', 'ui.commandFailed')
    advance(NOTICE_HIDE_MS.error - 1)
    raise('error', 'ui.commandNoAnswer')
    raise('info', 'peers.copied')
    raise('error', 'peers.copyFailed')
    expect(NOTICES_AT_ONCE).toBe(3)
    expect(words()).toEqual([en.ui.commandNoAnswer, en.peers.copied, en.peers.copyFailed])
    advance(NOTICE_HIDE_MS.info)
    expect(words()).toEqual([en.ui.commandFailed, en.ui.commandNoAnswer, en.peers.copyFailed])
    advance(NOTICE_HIDE_MS.error - 1)
    expect(words()).toEqual([en.ui.commandFailed])
    advance(1)
    expect(words()).toEqual([])
  })

  it('the same words raised again are the newest, also while they wait for a place', () => {
    mount()
    raise('error', 'ui.commandFailed')
    raise('error', 'ui.commandNoAnswer')
    raise('error', 'peers.copied')
    raise('error', 'ui.commandFailed')
    expect(words()).toEqual([en.ui.commandNoAnswer, en.peers.copied, en.ui.commandFailed])
    raise('error', 'peers.copyFailed')
    expect(words()).toEqual([en.peers.copied, en.ui.commandFailed, en.peers.copyFailed])
    raise('error', 'ui.commandNoAnswer')
    expect(words()).toEqual([en.ui.commandFailed, en.peers.copyFailed, en.ui.commandNoAnswer])
  })

  it('one that goes for a newer one with the focus in it gives the focus back', () => {
    const behind = mount()
    raise('error', 'ui.commandFailed')
    act(() => notices()[0].querySelector('button')!.focus())
    for (const other of ['ui.commandNoAnswer', 'peers.copied', 'peers.copyFailed'] as const) raise('error', other)
    expect(words()).not.toContain(en.ui.commandFailed)
    expect(document.activeElement).toBe(behind)
  })
})

describe('the person and the notice', () => {
  it('it is announced and takes no focus; its severity shows as the icon of the band', () => {
    const behind = mount()
    raise('error', 'ui.commandFailed')
    raise('warning', 'ui.commandNoAnswer')
    expect(screen.getByRole('alert').textContent).toBe(en.ui.commandFailed)
    expect(screen.getByRole('status').textContent).toBe(en.ui.commandNoAnswer)
    expect(notices().map(el => [el.classList.contains('ui-popup-frame'), el.querySelector('svg')!.getAttribute('class')])).toEqual([
      [true, expect.stringContaining('lucide-octagon-alert')],
      [true, expect.stringContaining('lucide-triangle-alert')],
    ])
    expect(document.activeElement).toBe(behind)
  })

  it.each<[string, () => void]>([
    ['×', () => void fireEvent.click(screen.getByRole('button', { name: en.ui.close }))],
    ['Esc in it', () => void fireEvent.keyDown(notices()[0], { key: 'Escape' })],
    ['Back', () => act(() => void answerBack())],
  ])('%s closes it and the focus goes back where it was', (_how, close) => {
    const behind = mount()
    raise('error', 'ui.commandFailed')
    act(() => notices()[0].querySelector('button')!.focus())
    close()
    expect(raised()).toEqual([])
    expect(document.activeElement).toBe(behind)
  })

  it('a language switch re-words it', () => {
    mount()
    raise('error', 'ui.commandNoAnswer')
    try {
      act(() => setLanguage('ko'))
      expect(words()).toEqual([ko.ui.commandNoAnswer])
    } finally {
      act(() => setLanguage('en'))
    }
  })
})
