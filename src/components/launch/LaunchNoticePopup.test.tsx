// ADR-0491 decision 7 · PRD R58 · SD46: the launch-notice popup — its rows, the acknowledgement once on screen, the 12 s timer
//   held by hover, focus and an inactive window, × and Esc, and where the focus goes when it closes.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const busCommand = vi.hoisted(() => vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({ recorded: true })))
vi.mock('../../api/clientFactory', () => ({ agentClient: { busCommand } }))

import type { LaunchNoticeRow } from '../../api/busTypes'
import type { AgentInfo } from '../../api/types'
import { setLanguage } from '../../i18n'
import { queueLaunchNotices, useLaunchNoticeQueue } from '../../lib/launchNoticeQueue'
import { launchNoticeText } from '../../lib/launchText'
import { useAgentStore } from '../../store/agentStore'
import { BottomRightColumn } from '../ui/BottomRightColumn'
import { LAUNCH_NOTICE_HIDE_MS } from './LaunchNoticePopup'

const ROW = { code: 'missing-item-skipped', args: { item: 'team/a.md', via: [] }, line: null, text: 'Notice: a skipped' }
const ROW2 = { code: 'some-future-code', args: {}, line: null, text: 'Notice: from a newer daemon' }
const AGENT = { id: 'a1', name: 'alpha', cwd: 'C:/work/alpha', status: { type: 'Running' } } as unknown as AgentInfo

let visibility: DocumentVisibilityState = 'visible'
let windowFocused = true
/** Whether a newly observed popup reports itself inside the column's viewport at once. */
let observedInView = true

/** Stands in for the browser's IntersectionObserver (jsdom has none): the test says what is in view. */
class FakeIntersectionObserver {
  static all: FakeIntersectionObserver[] = []
  readonly targets: Element[] = []
  constructor(
    readonly callback: (entries: { isIntersecting: boolean; target: Element }[]) => void,
    readonly options: { root?: Element | null },
  ) {
    FakeIntersectionObserver.all.push(this)
  }
  observe(target: Element): void {
    this.targets.push(target)
    if (observedInView) this.callback([{ isIntersecting: true, target }])
  }
  disconnect(): void {
    this.targets.length = 0
  }
}

/** The popup of `agentId` scrolls in or out of the column's viewport. */
function inView(agentId: string, on: boolean): void {
  const popup = popupOf(agentId)!
  act(() => {
    for (const observer of FakeIntersectionObserver.all) {
      if (observer.targets.includes(popup)) observer.callback([{ isIntersecting: on, target: popup }])
    }
  })
}

const scrollIntoView = vi.fn()
const nativeScrollIntoView = Element.prototype.scrollIntoView

function popups(): HTMLElement[] {
  return [...document.querySelectorAll<HTMLElement>('[data-launch-notice]')]
}

function popupOf(agentId: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-launch-notice="${agentId}"]`)
}

function closeOf(agentId: string): HTMLButtonElement {
  return popupOf(agentId)!.querySelector('button')!
}

/** Renders the column with a focusable button standing for the window behind it. */
function mount(): HTMLButtonElement {
  render(
    <>
      <button type="button">behind</button>
      <BottomRightColumn />
    </>,
  )
  return screen.getByRole('button', { name: 'behind' }) as HTMLButtonElement
}

function show(agentId: string, rows: LaunchNoticeRow[] = [ROW], token: string | null = null): void {
  act(() => queueLaunchNotices(agentId, rows, token))
}

function advance(ms: number): void {
  act(() => {
    vi.advanceTimersByTime(ms)
  })
}

/** The window loses or regains the OS focus: the document keeps its active element, as a browser does. */
function windowFocus(on: boolean): void {
  windowFocused = on
  act(() => {
    if (!on) document.activeElement?.dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: null }))
    window.dispatchEvent(new Event(on ? 'focus' : 'blur'))
  })
}

function setVisibility(state: DocumentVisibilityState): void {
  visibility = state
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'))
  })
}

beforeEach(() => {
  vi.useFakeTimers()
  busCommand.mockClear()
  visibility = 'visible'
  windowFocused = true
  observedInView = true
  FakeIntersectionObserver.all = []
  vi.stubGlobal('IntersectionObserver', FakeIntersectionObserver)
  scrollIntoView.mockReset()
  Element.prototype.scrollIntoView = scrollIntoView
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visibility })
  vi.spyOn(document, 'hasFocus').mockImplementation(() => windowFocused)
  useLaunchNoticeQueue.setState({ pending: [], entries: [], hosts: 0 })
  useAgentStore.setState({ agents: [AGENT], profiles: [] })
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  Element.prototype.scrollIntoView = nativeScrollIntoView
  delete (document as { visibilityState?: unknown }).visibilityState
  setLanguage('en')
  useAgentStore.setState({ agents: [], profiles: [] })
})

describe('LaunchNoticePopup — content and acknowledgement', () => {
  it('titles the popup with the agent and lists every notice row; showing it takes no focus', () => {
    const behind = mount()
    behind.focus()
    show('a1', [ROW, ROW2])
    const popup = popupOf('a1')!
    expect(popup.getAttribute('aria-label')).toBe('Launch notice - alpha')
    expect(popup.textContent).toContain('Launch notice - alpha')
    expect([...popup.querySelectorAll('li')].map((li) => li.textContent)).toEqual([launchNoticeText(ROW), launchNoticeText(ROW2)])
    expect(document.activeElement).toBe(behind)
  })

  it('reads the title in Korean under the same key', () => {
    setLanguage('ko')
    mount()
    show('a1')
    expect(popupOf('a1')!.getAttribute('aria-label')).toBe('실행 알림 - alpha')
  })

  it('an agent the tree does not know is titled by its id', () => {
    mount()
    show('gone-agent')
    expect(popupOf('gone-agent')!.getAttribute('aria-label')).toBe('Launch notice - gone-agent')
  })

  it('acknowledges the token by agent id once the popup is on screen — once, also across a re-render', () => {
    mount()
    show('a1', [ROW], 'tok')
    expect(popupOf('a1')).not.toBeNull()
    act(() => useAgentStore.setState({ agents: [{ ...AGENT, name: 'renamed' } as AgentInfo] }))
    expect(busCommand).toHaveBeenCalledTimes(1)
    expect(busCommand).toHaveBeenCalledWith('agent.noticesShown', { target: 'a1', token: 'tok' })
  })

  it('in a hidden window the set waits unacknowledged and shows (and is acknowledged) when the window is visible', () => {
    mount()
    setVisibility('hidden')
    show('a1', [ROW], 'tok')
    expect(popupOf('a1')).toBeNull()
    expect(busCommand).not.toHaveBeenCalled()
    setVisibility('visible')
    expect(popupOf('a1')).not.toBeNull()
    expect(busCommand).toHaveBeenCalledWith('agent.noticesShown', { target: 'a1', token: 'tok' })
  })

  it('a minimized window that still reports visible: no acknowledgement and no timer until the window has the focus', () => {
    windowFocused = false
    mount()
    show('a1', [ROW], 'tok')
    expect(popupOf('a1')).not.toBeNull()
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    expect(busCommand).not.toHaveBeenCalled()
    windowFocus(true)
    expect(busCommand).toHaveBeenCalledWith('agent.noticesShown', { target: 'a1', token: 'tok' })
    windowFocus(false)
    windowFocus(true)
    expect(busCommand).toHaveBeenCalledTimes(1)
    advance(LAUNCH_NOTICE_HIDE_MS)
    expect(popupOf('a1')).toBeNull()
  })

  it('below the column\'s fold: no acknowledgement and no timer until it scrolls into view', () => {
    observedInView = false
    mount()
    show('a1', [ROW], 'tok')
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    expect(busCommand).not.toHaveBeenCalled()
    inView('a1', true)
    expect(busCommand).toHaveBeenCalledWith('agent.noticesShown', { target: 'a1', token: 'tok' })
    advance(LAUNCH_NOTICE_HIDE_MS - 1000)
    inView('a1', false)
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    inView('a1', true)
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a1')).not.toBeNull()
    advance(1)
    expect(popupOf('a1')).toBeNull()
  })

  it('the newest popup is scrolled into view when it arrives — measured against the column, without moving the focus', () => {
    const behind = mount()
    behind.focus()
    show('a1')
    show('a2')
    expect(scrollIntoView.mock.contexts[scrollIntoView.mock.contexts.length - 1]).toBe(popupOf('a2'))
    expect(scrollIntoView).toHaveBeenLastCalledWith({ block: 'nearest' })
    const observers = FakeIntersectionObserver.all
    expect(observers[observers.length - 1].options.root).toBe(popupOf('a2')!.closest('[data-bottom-right-column]')!.querySelector('[data-radix-scroll-area-viewport]'))
    expect(document.activeElement).toBe(behind)
  })

  // Regression: WebView2's scrollIntoView returns a Promise; an effect that returned it crashed the window on update / unmount.
  it('a scrollIntoView that returns a Promise breaks nothing on mount, update or unmount', () => {
    scrollIntoView.mockImplementation(() => Promise.resolve())
    const view = render(<BottomRightColumn />)
    show('a1', [ROW])
    show('a1', [ROW2])
    expect(popupOf('a1')!.textContent).toContain(launchNoticeText(ROW2))
    act(() => useLaunchNoticeQueue.setState({ entries: [] }))
    expect(popupOf('a1')).toBeNull()
    show('a2')
    expect(() => view.unmount()).not.toThrow()
    expect(scrollIntoView).toHaveBeenCalledTimes(3)
  })

  it('mounting the column makes a host; unmounting removes it', () => {
    const view = render(<BottomRightColumn />)
    expect(useLaunchNoticeQueue.getState().hosts).toBe(1)
    view.unmount()
    expect(useLaunchNoticeQueue.getState().hosts).toBe(0)
  })
})

describe('LaunchNoticePopup — the 12 s timer', () => {
  it('hides itself after 12 s', () => {
    mount()
    show('a1')
    expect(vi.getTimerCount()).toBe(1)
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a1')).not.toBeNull()
    advance(1)
    expect(popupOf('a1')).toBeNull()
  })

  it('is held while hovered and counts the full 12 s again after', () => {
    mount()
    show('a1')
    advance(LAUNCH_NOTICE_HIDE_MS - 1000)
    fireEvent.mouseEnter(popupOf('a1')!)
    expect(vi.getTimerCount()).toBe(0)
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    fireEvent.mouseLeave(popupOf('a1')!)
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a1')).not.toBeNull()
    advance(1)
    expect(popupOf('a1')).toBeNull()
  })

  it('is held while the window does not have the focus, and counts the full 12 s again after it regains it', () => {
    mount()
    show('a1')
    advance(LAUNCH_NOTICE_HIDE_MS - 1000)
    windowFocus(false)
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    windowFocus(true)
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a1')).not.toBeNull()
    advance(1)
    expect(popupOf('a1')).toBeNull()
  })

  it('does not start its timer in a window without the focus', () => {
    windowFocused = false
    mount()
    show('a1')
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
  })

  it('is held while the focus is in it — also while the window loses the OS focus — and counts 12 s again after it leaves', async () => {
    const behind = mount()
    behind.focus()
    show('a1')
    advance(LAUNCH_NOTICE_HIDE_MS - 1000)
    act(() => closeOf('a1').focus())
    windowFocus(false)
    await act(async () => {})
    windowFocus(true)
    await act(async () => {})
    expect(document.activeElement).toBe(closeOf('a1'))
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    act(() => behind.focus())
    await act(async () => {})
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a1')).not.toBeNull()
    advance(1)
    expect(popupOf('a1')).toBeNull()
  })

  it('a later reply for the same agent replaces the rows and restarts the timer', () => {
    mount()
    show('a1', [ROW])
    advance(LAUNCH_NOTICE_HIDE_MS - 1000)
    show('a1', [ROW2])
    expect(popups()).toHaveLength(1)
    expect(popupOf('a1')!.textContent).toContain(launchNoticeText(ROW2))
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a1')).not.toBeNull()
    advance(1)
    expect(popupOf('a1')).toBeNull()
  })
})

describe('LaunchNoticePopup — closing and the focus', () => {
  it('× closes it and puts the focus back where it came from', () => {
    const behind = mount()
    behind.focus()
    show('a1')
    act(() => closeOf('a1').focus())
    act(() => closeOf('a1').click())
    expect(popupOf('a1')).toBeNull()
    expect(document.activeElement).toBe(behind)
  })

  it('Esc while the focus is in it closes it, returns the focus, and goes no further', () => {
    const behind = mount()
    const onWindowKey = vi.fn()
    window.addEventListener('keydown', onWindowKey)
    behind.focus()
    show('a1')
    act(() => popupOf('a1')!.focus())
    fireEvent.keyDown(popupOf('a1')!, { key: 'Escape' })
    window.removeEventListener('keydown', onWindowKey)
    expect(popupOf('a1')).toBeNull()
    expect(document.activeElement).toBe(behind)
    expect(onWindowKey).not.toHaveBeenCalled()
  })

  it('another key does not close it', () => {
    mount()
    show('a1')
    fireEvent.keyDown(popupOf('a1')!, { key: 'Enter' })
    expect(popupOf('a1')).not.toBeNull()
  })

  it('closing two notices one after the other returns the focus outside the column both times', () => {
    const behind = mount()
    behind.focus()
    show('a1')
    show('a2')
    // The focus moves A → B: B's origin is A, yet the focus goes back outside the column.
    act(() => closeOf('a1').focus())
    act(() => closeOf('a2').focus())
    fireEvent.keyDown(popupOf('a2')!, { key: 'Escape' })
    expect(document.activeElement).toBe(behind)
    act(() => closeOf('a1').focus())
    fireEvent.keyDown(popupOf('a1')!, { key: 'Escape' })
    expect(popups()).toHaveLength(0)
    expect(document.activeElement).toBe(behind)
  })

  it('focus that came from nowhere goes back to the last element outside the column that held it', () => {
    const behind = mount()
    behind.focus()
    act(() => behind.blur())
    expect(document.activeElement).toBe(document.body)
    show('a1')
    act(() => popupOf('a1')!.focus())
    fireEvent.keyDown(popupOf('a1')!, { key: 'Escape' })
    expect(document.activeElement).toBe(behind)
  })

  it('an element that is still there but refuses the focus is skipped for the next candidate', () => {
    mount()
    const refusing = document.createElement('button')
    document.body.append(refusing)
    refusing.focus()
    show('a1')
    show('a2')
    act(() => closeOf('a1').focus())
    // Stands in for a hidden tab kept mounted (display: none) — jsdom lays nothing out, so a disabled button refuses instead.
    refusing.disabled = true
    fireEvent.keyDown(popupOf('a1')!, { key: 'Escape' })
    expect(popupOf('a1')).toBeNull()
    expect(document.activeElement).toBe(popupOf('a2'))
    refusing.remove()
  })

  it('when that element is gone, the focus goes to another launch notice', () => {
    mount()
    const transient = document.createElement('button')
    document.body.append(transient)
    transient.focus()
    show('a1')
    show('a2')
    act(() => popupOf('a1')!.focus())
    transient.remove()
    fireEvent.keyDown(popupOf('a1')!, { key: 'Escape' })
    expect(popupOf('a1')).toBeNull()
    expect(document.activeElement).toBe(popupOf('a2'))
  })

  it('with no such element and no other notice, the focus goes to a focusable element outside the column, not <body>', () => {
    const behind = mount()
    const transient = document.createElement('button')
    document.body.append(transient)
    transient.focus()
    show('a1')
    act(() => closeOf('a1').focus())
    transient.remove()
    fireEvent.keyDown(popupOf('a1')!, { key: 'Escape' })
    expect(popupOf('a1')).toBeNull()
    expect(document.activeElement).toBe(behind)
  })
})
