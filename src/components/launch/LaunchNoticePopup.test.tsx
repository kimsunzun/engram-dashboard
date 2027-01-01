// ADR-0491 decision 7 · PRD R58 · SD46: the launch-notice popup — its rows, the acknowledgement once on screen, the 12 s timer
//   held by hover, focus and an inactive window, × and Esc, and where the focus goes when it closes.
// ADR-0503 d3: on screen = at least half of it in the column's view and not under an open modal.

import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const busCommand = vi.hoisted(() => vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({ recorded: true })))
vi.mock('../../api/clientFactory', () => ({ agentClient: { busCommand } }))

import type { LaunchNoticeRow } from '../../api/busTypes'
import type { AgentInfo } from '../../api/types'
import { setLanguage } from '../../i18n'
import { ko } from '../../i18n/ko'
import { queueLaunchNotices, useLaunchNoticeQueue } from '../../lib/launchNoticeQueue'
import { launchNoticeText } from '../../lib/launchText'
import { useAgentStore } from '../../store/agentStore'
import { BottomRightColumn } from '../ui/BottomRightColumn'
import { useModalLayer } from '../ui/modalStack'
import { raiseFailure } from '../ui/daemonWait'
import '../ui/NoticeStack'
import { NOTICE_HIDE_MS, NOTICES_AT_ONCE } from '../ui/PassingNotice'
import { forgetNotices } from '../ui/testing/notices'
import './LaunchNoticePopup'
import { answerBack } from '../../device/backLayers'
import { topmostOpenPopup } from '../../keymap/openPopups'

const LAUNCH_NOTICE_HIDE_MS = NOTICE_HIDE_MS.warning

const ROW = { code: 'missing-item-skipped', args: { item: 'team/a.md', via: [] }, line: null, text: 'Notice: a skipped' }
const ROW2 = { code: 'some-future-code', args: {}, line: null, text: 'Notice: from a newer daemon' }
const AGENT = { id: 'a1', name: 'alpha', cwd: 'C:/work/alpha', status: { type: 'Running' } } as unknown as AgentInfo

let visibility: DocumentVisibilityState = 'visible'
let windowFocused = true
/** Whether a newly observed popup reports itself inside the column's viewport at once. */
let observedInView = true

interface FakeEntry {
  isIntersecting: boolean
  intersectionRatio: number
  target: Element
}

/** Stands in for the browser's IntersectionObserver (jsdom has none): the test says what is in view. */
class FakeIntersectionObserver {
  static all: FakeIntersectionObserver[] = []
  readonly targets: Element[] = []
  constructor(
    readonly callback: (entries: FakeEntry[]) => void,
    readonly options: { root?: Element | null; threshold?: number | number[] },
  ) {
    FakeIntersectionObserver.all.push(this)
  }
  observe(target: Element): void {
    this.targets.push(target)
    // Like the browser's, the first observation always reports — not intersecting when out of view.
    this.callback([{ isIntersecting: observedInView, intersectionRatio: observedInView ? 1 : 0, target }])
  }
  disconnect(): void {
    this.targets.length = 0
  }
}

/** `ratio` of the popup of `agentId` is now inside the column's viewport (0 = none of it). */
function visiblePart(agentId: string, ratio: number): void {
  const popup = popupOf(agentId)!
  act(() => {
    for (const observer of FakeIntersectionObserver.all) {
      if (observer.targets.includes(popup)) observer.callback([{ isIntersecting: ratio > 0, intersectionRatio: ratio, target: popup }])
    }
  })
}

/** The popup of `agentId` scrolls wholly in or out of the column's viewport. */
function inView(agentId: string, on: boolean): void {
  visiblePart(agentId, on ? 1 : 0)
}

/** A modal overlay on the window's modal stack while mounted — the overlay a portal into the body, as `Modal` renders it. */
function FakeModal() {
  const overlay = useRef<HTMLDivElement>(null)
  useModalLayer(overlay)
  return createPortal(
    <div ref={overlay}>
      <button type="button">in the modal</button>
    </div>,
    document.body,
  )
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
  forgetNotices()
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

  // ui-rules R14, ADR-0546: the shared frame is its only edge; the severity is the icon's.
  it('is drawn in the shared popup frame with a warning icon and no bar at its left', () => {
    mount()
    show('a1')
    const popup = popupOf('a1')!
    expect(popup.classList.contains('ui-popup-frame')).toBe(true)
    expect([popup.style.borderLeft, popup.className.split(' ').filter((c) => c.startsWith('border'))]).toEqual(['', []])
    expect(popup.querySelector('svg.lucide-triangle-alert')).not.toBeNull()
  })

  it('reads the title in Korean under the same key', () => {
    setLanguage('ko')
    mount()
    show('a1')
    expect(popupOf('a1')!.getAttribute('aria-label')).toBe(ko.launchNotice.title.replace('{agent}', 'alpha'))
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

  it('a sliver in view does not count: no acknowledgement and no timer until at least half of it is in view', () => {
    observedInView = false
    mount()
    show('a1', [ROW], 'tok')
    const observers = FakeIntersectionObserver.all
    // ADR-0503 d3 pins half — literal values, not the constant, so moving the cutoff fails here.
    expect(observers[observers.length - 1].options.threshold).toEqual([0.5])
    visiblePart('a1', 0.01)
    visiblePart('a1', 0.49)
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    expect(busCommand).not.toHaveBeenCalled()
    visiblePart('a1', 0.5)
    expect(busCommand).toHaveBeenCalledWith('agent.noticesShown', { target: 'a1', token: 'tok' })
    advance(LAUNCH_NOTICE_HIDE_MS)
    expect(popupOf('a1')).toBeNull()
  })

  // ADR-0503 d2: a changed empty set makes a set the person has not seen out of date.
  it('an empty set for the agent takes off its popup that was never displayed; a displayed one stays', () => {
    observedInView = false
    mount()
    show('a1', [ROW], 'tok-1')
    show('a2', [ROW], 'tok-2')
    inView('a2', true)
    expect(busCommand).toHaveBeenCalledTimes(1)
    show('a1', [])
    show('a2', [])
    expect(popupOf('a1')).toBeNull()
    expect(popupOf('a2')).not.toBeNull()
    expect(busCommand).toHaveBeenCalledTimes(1)
  })

  // Project rule: a popup taken off while it holds the focus puts it back where it came from, never on <body>.
  it('a never-displayed popup holding the focus, dropped by an empty set, puts the focus back outside the column', () => {
    observedInView = false
    const behind = mount()
    behind.focus()
    show('a1', [ROW], 'tok-1')
    act(() => popupOf('a1')!.focus())
    expect(document.activeElement).toBe(popupOf('a1'))
    show('a1', [])
    expect(popupOf('a1')).toBeNull()
    expect(document.activeElement).toBe(behind)
  })

  // The focus a removal sends to another popup moves during React's commit, which drops that popup's focus event.
  it('a popup that gets the focus from a dropped one is not hidden by its timer while it holds the focus', async () => {
    observedInView = false
    mount()
    const transient = document.createElement('button')
    document.body.append(transient)
    transient.focus()
    show('a1', [ROW], 'tok-1')
    show('a2', [ROW], 'tok-2')
    inView('a2', true)
    act(() => popupOf('a1')!.focus())
    transient.remove()
    show('a1', [])
    expect(popupOf('a1')).toBeNull()
    expect(document.activeElement).toBe(popupOf('a2'))
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a2')).not.toBeNull()
    expect(document.activeElement).toBe(popupOf('a2'))
    // Once the focus leaves it, it counts the full 12 s again.
    act(() => popupOf('a2')!.blur())
    await act(async () => {})
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a2')).not.toBeNull()
    advance(1)
    expect(popupOf('a2')).toBeNull()
  })

  it('a popup that got the focus from a dropped one counts the full 12 s from a blur before its first deadline', async () => {
    observedInView = false
    mount()
    const transient = document.createElement('button')
    document.body.append(transient)
    transient.focus()
    show('a1', [ROW], 'tok-1')
    show('a2', [ROW], 'tok-2')
    inView('a2', true)
    advance(LAUNCH_NOTICE_HIDE_MS - 4000)
    act(() => popupOf('a1')!.focus())
    transient.remove()
    show('a1', [])
    expect(document.activeElement).toBe(popupOf('a2'))
    advance(1000)
    act(() => popupOf('a2')!.blur())
    await act(async () => {})
    advance(3000)
    expect(popupOf('a2')).not.toBeNull()
    advance(LAUNCH_NOTICE_HIDE_MS - 3000 - 1)
    expect(popupOf('a2')).not.toBeNull()
    advance(1)
    expect(popupOf('a2')).toBeNull()
  })

  it('under an open modal: no acknowledgement and no timer until the modal closes', () => {
    mount()
    const modal = render(<FakeModal />)
    show('a1', [ROW], 'tok')
    expect(popupOf('a1')).not.toBeNull()
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    expect(busCommand).not.toHaveBeenCalled()
    modal.unmount()
    expect(busCommand).toHaveBeenCalledWith('agent.noticesShown', { target: 'a1', token: 'tok' })
    advance(LAUNCH_NOTICE_HIDE_MS - 1)
    expect(popupOf('a1')).not.toBeNull()
    advance(1)
    expect(popupOf('a1')).toBeNull()
  })

  it('a modal opening over a displayed popup holds its timer; it counts the full 12 s again after the modal closes', () => {
    mount()
    show('a1')
    advance(LAUNCH_NOTICE_HIDE_MS - 1000)
    const modal = render(<FakeModal />)
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    modal.unmount()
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
    // Newest last: the column's corner is its bottom, so the newest popup is its last.
    expect(popups().map((popup) => popup.getAttribute('data-launch-notice'))).toEqual(['a1', 'a2'])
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

describe('LaunchNoticePopup — the newest three (ADR-0607 decision 7)', () => {
  const acknowledged = () => busCommand.mock.calls.map(([, args]) => (args as { target: string }).target)
  const shown = () => popups().map((popup) => popup.dataset.launchNotice)

  it('an older one gives its place to a newer one; back in it, it is not acknowledged again', () => {
    mount()
    for (const id of ['a1', 'a2', 'a3', 'a4']) show(id, [ROW], `token-${id}`)
    expect(popups()).toHaveLength(NOTICES_AT_ONCE)
    expect(shown()).toEqual(['a2', 'a3', 'a4'])
    expect(acknowledged()).toEqual(['a1', 'a2', 'a3', 'a4'])
    fireEvent.click(closeOf('a3'))
    expect(shown()).toEqual(['a1', 'a2', 'a4'])
    expect(acknowledged()).toEqual(['a1', 'a2', 'a3', 'a4'])
  })

  it('one that was off the screen before it was displayed is acknowledged when it is', () => {
    mount()
    windowFocus(false)
    for (const id of ['a1', 'a2', 'a3', 'a4']) show(id, [ROW], `token-${id}`)
    windowFocus(true)
    expect(acknowledged()).toEqual(['a2', 'a3', 'a4'])
    fireEvent.click(closeOf('a4'))
    expect(acknowledged()).toEqual(['a2', 'a3', 'a4', 'a1'])
  })

  it('a failure shows at once over three of them', () => {
    mount()
    for (const id of ['a1', 'a2', 'a3']) show(id)
    act(() => raiseFailure('failed'))
    expect(screen.getByRole('alert')).toBeTruthy()
    expect(shown()).toEqual(['a2', 'a3'])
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

  // ADR-0503 d3: the in-view measurement belongs to the revision it was taken for — a replacement is not displayed on the
  //   strength of the rows it replaced.
  it('a replacement for a displayed popup is not displayed until at least half of it is measured in view', () => {
    mount()
    show('a1', [ROW], 'tok-1')
    expect(busCommand).toHaveBeenCalledTimes(1)
    observedInView = false
    show('a1', [ROW2], 'tok-2')
    expect(popupOf('a1')!.textContent).toContain(launchNoticeText(ROW2))
    advance(LAUNCH_NOTICE_HIDE_MS * 3)
    expect(popupOf('a1')).not.toBeNull()
    expect(busCommand).toHaveBeenCalledTimes(1)
    visiblePart('a1', 0.49)
    expect(busCommand).toHaveBeenCalledTimes(1)
    visiblePart('a1', 0.5)
    expect(busCommand).toHaveBeenCalledTimes(2)
    expect(busCommand).toHaveBeenLastCalledWith('agent.noticesShown', { target: 'a1', token: 'tok-2' })
    advance(LAUNCH_NOTICE_HIDE_MS)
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

  it('Back closes the newest one; neither it nor Esc elsewhere is a popup the PC\'s Esc key closes', () => {
    const behind = mount()
    behind.focus()
    show('a1')
    show('a2')
    // ADR-0530: a notice listed there would take Esc from a terminal.
    expect(topmostOpenPopup()).toBeUndefined()
    act(() => void answerBack())
    expect(popupOf('a2')).toBeNull()
    expect(popupOf('a1')).not.toBeNull()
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
