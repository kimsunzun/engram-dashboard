// The title row's share of TRD S26-window-chrome §10-3 — layout order · draggable area attributes · number badge · window buttons (registry commands · state · accessibility ·
//   main/popout third) · settings button · dimming · waiting mode · chrome shape. The tab bar itself is a placeholder child (the tab bar's share = `TabBar.test.tsx`).

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.hoisted(() =>
  vi.fn(async (..._args: unknown[]): Promise<unknown> => ({
    deferred: false,
    pending: false,
    shown_all: false,
    focused: false,
    close: 'closed',
  })),
)
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))

import '../../../commands/settingsCommands' // `settings.open` (ADR-0462), which the settings button runs
import '../../../commands/tabCommands' // Registration of `window.*` that the buttons call (in production `commands/contributions.ts`)
import { fakeKeybindingsClient, keybindingsSnapshot } from '../../../api/testing/fakeKeybindingsClient'
import type { WindowFrame, WindowFrameSource } from '../dock/windowFrame'
import { __resetMinSizeReportForTest, minWindowSizeSettled } from './minSizeReport'
import TitleRow from './TitleRow'
import FloatingLayer from '../../ui/FloatingLayer'
import type { RunResult } from '../../ui/daemonWait'
import { en } from '../../../i18n/en'
import { askedLeave, register as registerPanel } from '../../../slots/settings/leaveCheck'
import LeavePrompt from '../../../slots/settings/LeavePrompt'
import { useViewStore, type CachedView } from '../../../store/viewStore'
import type { KeybindingsClient } from '../../../api/keybindingsClient'
import { t } from '../../../i18n'

// Reads the theme.css source with Node fs — the reason and declaration shape are the same as `store/chatStyleStore.test.ts`.
declare function require(id: string): { readFileSync(p: string, enc: string): string }
declare const process: { cwd(): string }

const FRAME: WindowFrame = {
  restored: { w: 1200, h: 800 },
  maximized: false,
  fullscreen: false,
  insets: { t: 0, r: 0, b: 0, l: 0 },
  focused: true,
  caption: { buttons: true, leading_inset: 0, snap_overlay: false },
  zoom: 1,
}

function fakeFrame(initial: WindowFrame | null = FRAME) {
  let frame = initial
  const fns = new Set<() => void>()
  const source: WindowFrameSource = {
    current: () => frame,
    subscribe: fn => {
      fns.add(fn)
      return () => {
        fns.delete(fn)
      }
    },
    install: () => () => {},
  }
  return {
    source,
    set: (next: WindowFrame | null) =>
      act(() => {
        frame = next
        fns.forEach(fn => fn())
      }),
  }
}

function renderRow(o: { label?: string; number?: number | null; standby?: boolean; frame?: WindowFrameSource; keybindings?: KeybindingsClient } = {}) {
  return render(
    <TitleRow
      label={o.label ?? 'main'}
      number={o.number === undefined ? 1 : o.number}
      standby={o.standby}
      frame={o.frame ?? fakeFrame().source}
      keybindings={o.keybindings}
    >
      <div data-testid="tab-bar" />
    </TitleRow>,
  )
}

const row = () => screen.getByTestId('title-row')
const gear = () => screen.getByTestId('tab-settings')
/** The row's parts in order — a cell that only holds a button counts as that button. */
const parts = () =>
  [...row().children].map(el => (el as HTMLElement).dataset.testid ?? (el.firstElementChild as HTMLElement).dataset.testid)
const button = (id: 'caption-minimize' | 'caption-maximize' | 'caption-close') => screen.getByTestId(id)
const controlCalls = () => invokeMock.mock.calls.filter(c => c[0] === 'window_control')
const DRAG = 'data-tauri-drag-region'

beforeEach(() => {
  invokeMock.mockClear()
  __resetMinSizeReportForTest()
})
afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

describe('TitleRow — layout · drag spot', () => {
  // ui-rules R41: the settings button is at the right end, next to the window number.
  it('row order = tab bar → empty drag spot → settings → number marker → window buttons (minimize → maximize → third)', () => {
    renderRow({ number: 4 })
    expect(parts()).toEqual(['tab-bar', 'title-grab-gap', 'tab-settings', 'window-number', 'caption-buttons'])
    expect([...screen.getByTestId('caption-buttons').children].map(el => (el as HTMLElement).dataset.testid)).toEqual([
      'caption-minimize',
      'caption-maximize',
      'caption-close',
    ])
  })

  it('drag spot = the row itself · empty drag spot (a valueless attribute — itself only) · absent on settings · marker · button · tab bar spot', () => {
    renderRow()
    expect(row().getAttribute(DRAG)).toBe('')
    expect(screen.getByTestId('title-grab-gap').getAttribute(DRAG)).toBe('')
    for (const id of ['tab-settings', 'window-number', 'caption-buttons', 'caption-minimize', 'caption-maximize', 'caption-close', 'tab-bar']) {
      expect(screen.getByTestId(id).hasAttribute(DRAG), id).toBe(false)
    }
  })

  it('only the tab bar shrinks — empty drag spot (42) · settings (28) · marker · buttons do not shrink', () => {
    renderRow()
    const gap = screen.getByTestId('title-grab-gap').style
    expect([gap.flexGrow, gap.flexShrink, gap.flexBasis]).toEqual(['0', '0', '42px'])
    const settings = gear().parentElement!.style
    expect([settings.flexGrow, settings.flexShrink, settings.flexBasis]).toEqual(['0', '0', '28px'])
    for (const id of ['window-number', 'caption-buttons']) {
      const s = screen.getByTestId(id).style
      expect([s.flexGrow, s.flexShrink], id).toEqual(['0', '0'])
    }
  })

  // ui-rules R41: one line — each takes the whole row height and centres in it. The settings button stood lower than the window buttons.
  it('settings · marker · window buttons stand on one line — all three stretch over the row and centre their content', () => {
    renderRow()
    const marker = screen.getByTestId('window-number')
    for (const el of [gear().parentElement!, marker, button('caption-minimize')]) expect(el.style.alignItems).toBe('center')
    for (const el of [gear().parentElement!, marker, screen.getByTestId('caption-buttons')]) expect([el.style.alignSelf, el.style.height]).toEqual(['stretch', ''])
    expect(marker.style.paddingTop).toBe('0px')
  })

  it('height = top margin 6 + tab bar 34, the same when maximized · data-maximized · left margin of the chrome shape', () => {
    const f = fakeFrame()
    renderRow({ frame: f.source })
    expect([row().style.height, row().dataset.maximized, row().style.paddingLeft]).toEqual(['40px', 'false', '0px'])
    f.set({ ...FRAME, maximized: true, caption: { ...FRAME.caption, leading_inset: 70 } })
    expect([row().style.height, row().dataset.maximized, row().style.paddingLeft]).toEqual(['40px', 'true', '70px'])
  })

  // ADR-0540: an open modal's overlay starts at this value.
  it('publishes its height on the document element — the same after maximize · gone with the row', () => {
    const published = () => document.documentElement.style.getPropertyValue('--title-row-height')
    const f = fakeFrame()
    const view = renderRow({ frame: f.source })
    expect(published()).toBe('40px')
    f.set({ ...FRAME, maximized: true })
    expect([published(), row().style.height]).toEqual(['40px', '40px'])
    view.unmount()
    expect(published()).toBe('')
  })

  // ADR-0580: the tab bar in it receives the window facts, so it must stay mounted.
  it('full screen hides the row without unmounting it and publishes height 0; left, both are as before', () => {
    const published = () => document.documentElement.style.getPropertyValue('--title-row-height')
    for (const maximized of [false, true]) {
      const f = fakeFrame({ ...FRAME, maximized })
      const view = renderRow({ frame: f.source })
      const before = [row().style.display, row().style.height, published()]
      expect(before).toEqual(['flex', '40px', '40px'])
      const bar = screen.getByTestId('tab-bar')
      f.set({ ...FRAME, maximized, fullscreen: true })
      expect([row().style.display, published()]).toEqual(['none', '0px'])
      expect(screen.getByTestId('tab-bar')).toBe(bar)
      f.set({ ...FRAME, maximized })
      expect([row().style.display, row().style.height, published()]).toEqual(before)
      view.unmount()
    }
  })

  // The loading and the boot failure screen have no other way to close the window.
  it('without a window number the row is shown in full screen too', () => {
    const f = fakeFrame({ ...FRAME, fullscreen: true })
    renderRow({ frame: f.source, number: null })
    expect([row().style.display, document.documentElement.style.getPropertyValue('--title-row-height')]).toEqual(['flex', '40px'])
  })

  it('a box beside something in the page moves with it when the row goes, whether the window is resized before or after', () => {
    const resize = () => act(() => void window.dispatchEvent(new Event('resize')))
    for (const order of ['before', 'after']) {
      const f = fakeFrame()
      renderRow({ frame: f.source })
      const top = () => (row().style.display === 'none' ? 100 : 140)
      render(
        <FloatingLayer anchor={() => ({ kind: 'point', x: 10, y: top() })} onBack="not-a-layer">
          <p>box</p>
        </FloatingLayer>,
      )
      const box = screen.getByText('box').parentElement!
      const was = parseFloat(box.style.top)
      if (order === 'before') resize()
      f.set({ ...FRAME, fullscreen: true })
      if (order === 'after') resize()
      expect(parseFloat(box.style.top), order).toBe(was - 40)
      f.set(FRAME)
      expect(parseFloat(box.style.top), order).toBe(was)
      cleanup()
    }
  })

  it('before receiving the window fact = the same height · front window · draws buttons', () => {
    renderRow({ frame: fakeFrame(null).source })
    expect([row().style.height, row().dataset.windowActive]).toEqual(['40px', 'true'])
    expect(screen.getByTestId('caption-buttons')).toBeTruthy()
  })
})

describe('TitleRow — number marker', () => {
  it('text = number only · outside Tab order · hidden from the screen reader · does not take a press (goes to the parent drag spot)', () => {
    renderRow({ number: 7 })
    const marker = screen.getByTestId('window-number')
    expect(marker.textContent).toBe('7')
    expect(marker.hasAttribute('tabindex')).toBe(false)
    expect(marker.getAttribute('aria-hidden')).toBe('true')
    expect(marker.style.pointerEvents).toBe('none')
    expect(marker.style.fontVariantNumeric).toBe('tabular-nums')
  })

  it('width = minimum 28 · 8 on each side of the text — widens by the number of digits and does not clip', () => {
    for (const n of [7, 42, 123]) {
      const view = renderRow({ number: n })
      const s = screen.getByTestId('window-number').style
      expect(screen.getByTestId('window-number').textContent).toBe(String(n))
      expect([s.minWidth, s.paddingLeft, s.paddingRight, s.whiteSpace, s.overflow, s.width], String(n)).toEqual([
        '28px',
        '8px',
        '8px',
        'nowrap',
        '',
        '',
      ])
      view.unmount()
    }
  })
})

// ADR-0462 · ui-rules R41
describe('TitleRow — settings button', () => {
  it('named "Open settings" · click → settings.open → invoke open_settings with no tab (a reused settings slot keeps its tab)', () => {
    renderRow()
    invokeMock.mockClear()
    expect(gear().getAttribute('aria-label')).toBe('Open settings')
    fireEvent.click(gear())
    expect(invokeMock.mock.calls).toEqual([['open_settings', { tab: null }]])
  })

  it('the tooltip shows the key that runs it — live, and one a tab bar row takes there still counts (it is outside the tab bar)', () => {
    const keys = fakeKeybindingsClient(null)
    renderRow({ keybindings: keys.client })
    expect(gear().title).toBe(`${t('settings.open')} (Ctrl+,)`)
    act(() =>
      keys.set(
        keybindingsSnapshot(1, [
          { key: 'ctrl+shift+s', command: 'settings.open' },
          { key: 'ctrl+shift+s', area: 'tabbar', command: 'tab.close' },
        ]),
      ),
    )
    expect(gear().title).toBe(`${t('settings.open')} (Ctrl+Shift+S)`)
    act(() => keys.set(keybindingsSnapshot(2, [{ key: 'ctrl+,', command: null }])))
    expect(gear().title).toBe(t('settings.open'))
  })

  it('takes the glyph colour of the window buttons, so it dims with an inactive window', () => {
    renderRow()
    expect(gear().className.split(' ')).toContain('text-[color:var(--caption-fg)]')
    expect([gear().style.color, gear().style.background]).toEqual(['', ''])
  })

  // `contrast.test.ts`: the glyph dimmed for a window that is not in front is under 3:1 on the hover fill.
  it('a hovered button that fills quietly shows its glyph undimmed: settings, minimize, maximize, hide all', () => {
    renderRow()
    const buttons = [gear(), ...(['caption-minimize', 'caption-maximize', 'caption-close'] as const).map(button)]
    for (const b of buttons) {
      expect(b.className.split(' '), b.title).toEqual(expect.arrayContaining(['hover:bg-[var(--caption-hover-bg)]', 'hover:text-[color:var(--text)]']))
    }
    expect(button('caption-maximize').className.split(' ')).toContain('data-[snap-hover=true]:text-[color:var(--text)]')
  })
})

describe('TitleRow — window buttons', () => {
  it('all three type=button · accessible name = tooltip — main = minimize · maximize · hide all windows', () => {
    renderRow()
    expect(
      (['caption-minimize', 'caption-maximize', 'caption-close'] as const).map(id => [
        button(id).getAttribute('type'),
        button(id).getAttribute('aria-label'),
        button(id).getAttribute('title'),
      ]),
    ).toEqual([
      ['button', 'Minimize', 'Minimize'],
      ['button', 'Maximize', 'Maximize'],
      ['button', 'Hide all windows', 'Hide all windows'],
    ])
  })

  it('pressing → registry window.* command → shell invoke window_control (this window label) — main third = window.close (the shell hides all)', async () => {
    renderRow()
    fireEvent.click(button('caption-minimize'))
    fireEvent.click(button('caption-maximize'))
    fireEvent.click(button('caption-close'))
    // ADR-0512: `window.close` declares `leaves`, so a person's close goes through the leave seam first (async).
    await waitFor(() => expect(controlCalls()).toHaveLength(3))
    expect(controlCalls()).toEqual([
      ['window_control', { window: 'main', action: 'minimize', ifEmpty: null }],
      ['window_control', { window: 'main', action: 'maximize', ifEmpty: null }],
      // ADR-0456: the button is a person's click — the hide carries `user` (the first-hide notice reads it).
      ['window_control', { window: 'main', action: 'close', ifEmpty: false, origin: 'user' }],
    ])
  })

  it('maximized state = second button 「restore previous size」 (overlapping boxes) → window.unmaximize · redraws when the fact changes', () => {
    const f = fakeFrame()
    renderRow({ frame: f.source })
    expect(button('caption-maximize').querySelector('svg.lucide-square')).toBeTruthy()
    f.set({ ...FRAME, maximized: true })
    expect(button('caption-maximize').getAttribute('aria-label')).toBe('Restore down')
    expect(button('caption-maximize').getAttribute('title')).toBe('Restore down')
    expect(button('caption-maximize').querySelector('svg.lucide-copy')).toBeTruthy()
    fireEvent.click(button('caption-maximize'))
    expect(controlCalls()).toEqual([['window_control', { window: 'main', action: 'unmaximize', ifEmpty: null }]])
    f.set({ ...FRAME, maximized: false })
    expect(button('caption-maximize').getAttribute('aria-label')).toBe('Maximize')
  })

  it('main third = eye cover · faint hover (not red) / popout third = 「close window」 × · red hover → window.close', async () => {
    const main = renderRow({ label: 'main' })
    const hideAll = button('caption-close')
    expect(hideAll.querySelector('svg.lucide-eye-off')).toBeTruthy()
    expect(hideAll.className.split(' ')).toContain('hover:bg-[var(--caption-hover-bg)]')
    expect(hideAll.className).not.toContain('--caption-close-hover-bg')
    main.unmount()

    renderRow({ label: 'slot-popup-3', number: 2 })
    const close = button('caption-close')
    expect([close.getAttribute('aria-label'), close.getAttribute('title')]).toEqual(['Close window', 'Close window'])
    expect(close.querySelector('svg.lucide-x')).toBeTruthy()
    expect(close.className.split(' ')).toEqual(
      expect.arrayContaining(['hover:bg-[var(--caption-close-hover-bg)]', 'hover:text-[color:var(--caption-close-hover-fg)]']),
    )
    expect(button('caption-minimize').querySelector('svg.lucide-minus')).toBeTruthy()
    fireEvent.click(close)
    await waitFor(() =>
      expect(controlCalls()).toEqual([
        ['window_control', { window: 'slot-popup-3', action: 'close', ifEmpty: false, origin: 'user' }],
      ]),
    )
  })

  it('hover · text color only by class — no inline color · background (inline would beat hover) · focus border', () => {
    renderRow()
    for (const id of ['caption-minimize', 'caption-maximize', 'caption-close'] as const) {
      const b = button(id)
      expect([b.style.color, b.style.background, b.style.backgroundColor], id).toEqual(['', '', ''])
      expect(b.className.split(' '), id).toEqual(
        expect.arrayContaining(['text-[color:var(--caption-fg)]', 'focus-visible:outline', 'focus-visible:outline-accent']),
      )
    }
  })

  // TRD §8-4 — the details of reporting · hover are covered by `snapOverlay.test.ts`. Here, whether the window fact field opens and closes that path.
  it('snap overlay — if caption.snap_overlay is false (default build) it does not report the maximize button rectangle · if true it reports and withdraws on release', () => {
    const snapCalls = () => invokeMock.mock.calls.filter(c => c[0] === 'report_max_button_rect')
    const off = renderRow()
    expect(snapCalls()).toEqual([])
    expect(button('caption-maximize').dataset.snapHover).toBe('false')
    expect(button('caption-maximize').className.split(' ')).toContain('data-[snap-hover=true]:bg-[var(--caption-hover-bg)]')
    off.unmount()
    expect(snapCalls()).toEqual([])

    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(DOMRect.fromRect({ x: 900, y: 0, width: 46, height: 34 }))
    const on = renderRow({ frame: fakeFrame({ ...FRAME, caption: { ...FRAME.caption, snap_overlay: true } }).source })
    expect(snapCalls()).toEqual([['report_max_button_rect', { rect: { x: 900, y: 0, width: 46, height: 34 } }]])
    on.unmount()
    expect(snapCalls().slice(-1)[0]).toEqual(['report_max_button_rect', { rect: null }])
  })

  it('if the chrome shape leaves buttons to the OS (caption.buttons false) it does not draw them — the marker as is', () => {
    renderRow({ frame: fakeFrame({ ...FRAME, caption: { ...FRAME.caption, buttons: false } }).source })
    expect(screen.queryByTestId('caption-buttons')).toBeNull()
    expect(screen.getByTestId('window-number')).toBeTruthy()
  })
})

describe('TitleRow — dimming · waiting mode', () => {
  it('window fact focused → data-window-active · follows when it changes', () => {
    const f = fakeFrame()
    renderRow({ frame: f.source })
    expect(row().dataset.windowActive).toBe('true')
    f.set({ ...FRAME, focused: false })
    expect(row().dataset.windowActive).toBe('false')
    f.set({ ...FRAME, focused: true })
    expect(row().dataset.windowActive).toBe('true')
  })

  it('title row tokens exist in all three themes · dimming swaps the tab text · number · button glyph tokens to the dim color', () => {
    const css = require('node:fs').readFileSync(`${process.cwd()}/src/styles/theme.css`, 'utf8')
    for (const theme of ['dark', 'light', 'e-ink']) {
      const m = css.match(new RegExp(`:root\\[data-theme='${theme}'\\]\\s*\\{\\s*--tab-text:[^}]*\\}`))
      expect(m, `${theme} has no title row block`).not.toBeNull()
      for (const token of [
        '--tab-text',
        '--chrome-number-fg',
        '--chrome-inactive-fg',
        '--caption-fg',
        '--caption-hover-bg',
        '--caption-close-hover-bg',
        '--caption-close-hover-fg',
      ]) {
        expect(m![0], `${theme} has no ${token}`).toMatch(new RegExp(`${token}:\\s*[^;]+;`))
      }
    }
    const dim = css.match(/\[data-window-active='false'\]\s*\{[^}]*\}/)
    expect(dim, 'no dim rule').not.toBeNull()
    for (const token of ['--tab-text', '--tab-text-inactive', '--chrome-number-fg', '--caption-fg']) {
      expect(dim![0]).toContain(`${token}: var(--chrome-inactive-fg);`)
    }
  })

  it('waiting mode (standby · number null) = only row · empty drag spot without settings · marker · buttons — the tab bar stays as a child', () => {
    renderRow({ number: null, standby: true })
    expect([...row().children].map(el => (el as HTMLElement).dataset.testid)).toEqual(['tab-bar', 'title-grab-gap'])
    expect(row().getAttribute(DRAG)).toBe('')
  })

  // Loading · boot failure screens — with no OS frame, this row is the only place to move and close the window (`WindowLayout`).
  it('a normal screen with no number yet = draws the window buttons, only settings and the marker omitted', () => {
    renderRow({ number: null })
    expect([...row().children].map(el => (el as HTMLElement).dataset.testid)).toEqual([
      'tab-bar',
      'title-grab-gap',
      'caption-buttons',
    ])
  })
})

// TRD S26-window-chrome §7-7 — the numbers of the computation are covered by `metrics.test.ts`. Here, what is measured and when it is sent.
describe('TitleRow — minimum window size report', () => {
  // Sequence number · epoch are covered by `minSizeReport.test.ts` — here only the size.
  const minReports = () =>
    invokeMock.mock.calls
      .filter(c => c[0] === 'report_window_min_width')
      .map(c => {
        const { width, height } = c[1] as { width: number; height: number }
        return { width, height }
      })
  /** Until all the reports in hand have gone out — if the next value is taken in the meantime, the earlier value is not sent. */
  const settle = () => act(() => minWindowSizeSettled())

  // Badge width = 7 px per character × number of digits + 8 on each side (as drawn — jsdom does no layout).
  function measureMarkerByDigits(): void {
    const real = HTMLElement.prototype.getBoundingClientRect
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.dataset.testid !== 'window-number') return real.call(this)
      const width = 16 + 7 * (this.textContent ?? '').length
      return { left: 0, top: 0, width, height: 28, right: width, bottom: 28, x: 0, y: 0 } as DOMRect
    })
  }

  function rowWith(number: number | null, frame: WindowFrameSource = fakeFrame().source, standby = false, settingsWindow = false) {
    return (
      <TitleRow label="slot-popup-1" number={number} standby={standby} settingsWindow={settingsWindow} frame={frame}>
        <div data-testid="tab-bar" />
      </TitleRow>
    )
  }

  it('sends at mount — measures the marker width and carries three buttons · redrawing with the same value does not resend', async () => {
    const f = fakeFrame()
    renderRow({ frame: f.source })
    await settle()
    f.set({ ...FRAME, focused: false })
    await settle()
    expect(minReports()).toEqual([{ width: 325, height: 70 }])
  })

  // ADR-0587
  it('sends again when the window becomes a settings window and when it is none any more', async () => {
    const f = fakeFrame()
    const view = render(rowWith(2, f.source))
    await settle()
    view.rerender(rowWith(2, f.source, false, true))
    await settle()
    view.rerender(rowWith(2, f.source))
    await settle()
    expect(minReports()).toEqual([
      { width: 325, height: 70 },
      { width: 580, height: 480 },
      { width: 325, height: 70 },
    ])
  })

  // ADR-0594: a tab that joins must find a window wide enough for the full row.
  it('the compact row draws the title and ✕ only, and its minimum is that of the full row, the number of digits counted', async () => {
    measureMarkerByDigits()
    const f = fakeFrame()
    const row = (compact: boolean) => (
      <TitleRow label="slot-popup-1" number={100} compact={compact} frame={f.source}>
        <div data-testid="tab-bar" />
      </TitleRow>
    )
    const view = render(row(true))
    await settle()
    expect(minReports()).toEqual([{ width: 334, height: 70 }])
    const tabBar = screen.getByTestId('tab-bar')
    const drawn = () =>
      ['tab-settings', 'window-number', 'caption-minimize', 'caption-maximize', 'caption-close'].filter(id => {
        const el = screen.queryByTestId(id)
        return el !== null && el.style.visibility !== 'hidden'
      })
    expect(drawn()).toEqual(['caption-close'])
    expect(screen.getByTestId('title-grab-gap').hasAttribute('data-tauri-drag-region')).toBe(true)
    // ADR-0599: what stands on the row's height (a dialog's overlay, the zoom percentage) reads the published one and is told of a change by a resize.
    const heights = () => [screen.getByTestId('title-row').style.height, document.documentElement.style.getPropertyValue('--title-row-height')]
    expect(heights()).toEqual(['32px', '32px'])
    const close = screen.getByTestId('caption-close')
    const resized = vi.fn()
    window.addEventListener('resize', resized)

    view.rerender(row(false))
    window.removeEventListener('resize', resized)
    await settle()
    expect(drawn()).toHaveLength(5)
    expect(screen.getByTestId('tab-bar')).toBe(tabBar)
    expect(screen.getByTestId('caption-close')).toBe(close)
    expect(heights()).toEqual(['40px', '40px'])
    expect(resized).toHaveBeenCalledTimes(1)
    expect(minReports()).toEqual([{ width: 334, height: 70 }])
    view.rerender(row(true))
    expect(heights()).toEqual(['32px', '32px'])
  })

  it('if the number of digits changes it re-measures the marker width and sends (one · two · three digits)', async () => {
    measureMarkerByDigits()
    const view = render(rowWith(9))
    await settle()
    view.rerender(rowWith(10))
    await settle()
    view.rerender(rowWith(100))
    await settle()
    expect(minReports()).toEqual([
      { width: 325, height: 70 },
      { width: 327, height: 70 },
      { width: 334, height: 70 },
    ])
  })

  // The shell withdraws the open mark set when it opened the window at that window's next report — if a report during waiting withdraws the adoption-time mark first, the adopted window is not
  //   pulled wider (`TitleRow` head · head of `src-tauri/src/pc/chrome/book.rs`).
  it('with no number (waiting · loading · boot failure) it does not send · once a number is received it sends the first time carrying marker · buttons', async () => {
    const f = fakeFrame()
    const view = render(rowWith(null, f.source, true))
    await settle()
    view.rerender(rowWith(null, f.source))
    await settle()
    expect(minReports()).toEqual([])
    view.rerender(rowWith(3, f.source))
    await settle()
    expect(minReports()).toEqual([{ width: 325, height: 70 }])
  })

  it('if the chrome shape changes it sends again — if the OS draws the buttons the button share is subtracted · the left margin is added', async () => {
    const f = fakeFrame()
    render(rowWith(1, f.source))
    await settle()
    f.set({ ...FRAME, caption: { ...FRAME.caption, buttons: false } })
    await settle()
    f.set({ ...FRAME, caption: { ...FRAME.caption, leading_inset: 80 } })
    await settle()
    expect(minReports()).toEqual([
      { width: 325, height: 70 },
      { width: 187, height: 70 },
      { width: 405, height: 70 },
    ])
  })

  // ADR-0578
  it('waits for the window facts, which say the zoom, and sends again after each zoom step', async () => {
    const f = fakeFrame(null)
    render(rowWith(1, f.source))
    await act(async () => {})
    expect(minReports()).toEqual([])
    f.set({ ...FRAME, zoom: 1.2 ** -1 })
    await settle()
    f.set({ ...FRAME, zoom: 1.2 })
    await settle()
    expect(minReports()).toEqual([
      { width: 271, height: 59 },
      { width: 390, height: 84 },
    ])
  })

  // ADR-0580: the hidden badge has no width, and would make a two-digit window's minimum too small.
  it('nothing is sent in full screen; a zoom step taken there is sent on leaving', async () => {
    measureMarkerByDigits()
    const f = fakeFrame()
    render(rowWith(100, f.source))
    await settle()
    f.set({ ...FRAME, fullscreen: true })
    f.set({ ...FRAME, fullscreen: true, zoom: 1.2 })
    await settle()
    expect(minReports()).toEqual([{ width: 334, height: 70 }])
    f.set({ ...FRAME, zoom: 1.2 })
    await settle()
    expect(minReports()).toEqual([
      { width: 334, height: 70 },
      { width: 401, height: 84 },
    ])
  })

  it('even when maximized the sent value is the same (based on the normal state — the shell applies it only to a normal-size window)', async () => {
    const f = fakeFrame()
    render(rowWith(1, f.source))
    await settle()
    f.set({ ...FRAME, maximized: true })
    await settle()
    expect(minReports()).toEqual([{ width: 325, height: 70 }])
  })
})

// ADR-0512: the pop-out's ✕ is an in-page leave — it asks about the panels with pending edits in that window; main's ✕ only hides.
describe('TitleRow — the window close and the leave seam', () => {
  let unregister: () => void = () => {}
  beforeEach(() => {
    unregister = registerPanel('ps1', {
      commit: () => {},
      hasPendingEdits: () => true,
      inFlight: () => [],
    })
    const tab = (id: string) => [{ id, name: id, named: true, expanded: false }]
    useViewStore.setState({
      windows: {
        main: { windowId: 'main', number: 1, tabs: tab('vm'), active: 'vm', version: 1 },
        'slot-popup-3': { windowId: 'wid-3', number: 2, tabs: tab('vp'), active: 'vp', version: 1 },
      },
      layouts: {
        vm: { layout: { type: 'slot', id: 'ps1', content: { type: 'empty' } } } as unknown as CachedView,
        vp: { layout: { type: 'slot', id: 'ps1', content: { type: 'empty' } } } as unknown as CachedView,
      },
    })
  })
  afterEach(() => {
    askedLeave()?.settle(false)
    unregister()
    useViewStore.setState({ windows: {}, layouts: {} })
  })

  it('pop-out ✕ asks first and closes the window by its id only after the leave goes on', async () => {
    renderRow({ label: 'slot-popup-3', number: 2 })
    fireEvent.click(button('caption-close'))
    await waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual(['ps1']))
    expect(controlCalls()).toEqual([])
    act(() => askedLeave()!.settle(true))
    await waitFor(() =>
      expect(controlCalls()).toEqual([['window_control', { window: 'wid-3', action: 'close', ifEmpty: false, origin: 'user' }]]),
    )
  })

  it.each([
    ['succeeds closes the window', { outcome: 'ok' } as RunResult, true],
    ['is refused keeps it, the prompt showing the refusal', { outcome: 'failed', refusal: { code: 'INVALID_ARGUMENT', detail: 'relay: not a URL', tag: 'methods' } } as RunResult, false],
  ])('pop-out ✕ with a send in flight on a clean panel waits ("Saving changes…"); a send that %s', async (_n, outcome, closes) => {
    let settle: (r: RunResult) => void = () => {}
    const run = new Promise<RunResult>(r => (settle = r))
    const off = registerPanel('ps1', { commit: () => {}, hasPendingEdits: () => false, inFlight: () => [run] })
    try {
      renderRow({ label: 'slot-popup-3', number: 2 })
      render(<LeavePrompt label="slot-popup-3" />)
      fireEvent.click(button('caption-close'))
      await waitFor(() => expect(screen.getByTestId('leave-prompt-waiting').textContent).toBe('Saving changes…'))
      expect(controlCalls()).toEqual([])
      await act(async () => settle(outcome))
      if (closes) {
        await waitFor(() =>
          expect(controlCalls()).toEqual([['window_control', { window: 'wid-3', action: 'close', ifEmpty: false, origin: 'user' }]]),
        )
      } else {
        expect(screen.getByTestId('leave-prompt-error').textContent).toBe(`${en.pcLink.refusedSetting} ${en.pcLink.refusalCheckValue} relay: not a URL`)
        expect(controlCalls()).toEqual([])
      }
    } finally {
      off()
    }
  })

  it("main's ✕ hides all windows without asking", async () => {
    renderRow({ label: 'main' })
    fireEvent.click(button('caption-close'))
    await waitFor(() => expect(controlCalls()).toHaveLength(1))
    expect(askedLeave()).toBeNull()
  })
})
