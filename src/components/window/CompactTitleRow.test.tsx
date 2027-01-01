// The two users of the small windows' title row side by side: a light window's (`CompactTitleRow`) and a pop-out's while it is compact (`TitleRow` with `TabBar` in it).
// ADR-0599, ADR-0610

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { Network } from 'lucide-react'
import { afterEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'slot-popup-1' }) }))
vi.mock('@tauri-apps/api/app', () => ({ getIdentifier: async () => 'com.Engram.Test' }))

import '../../commands/tabCommands'
import type { WindowFrame, WindowFrameSource } from '../layout/dock/windowFrame'
import TabBar from '../layout/TabBar'
import TitleRow from '../layout/titleRow/TitleRow'
import CompactTitleRow from './CompactTitleRow'

const TITLE = 'Reference graph'
const noop = () => {}

function source(focused: boolean): WindowFrameSource {
  const frame: WindowFrame = {
    restored: null,
    maximized: false,
    fullscreen: false,
    insets: { t: 0, r: 0, b: 0, l: 0 },
    focused,
    caption: { buttons: true, leading_inset: 0, snap_overlay: false },
    zoom: 1,
  }
  return { current: () => frame, subscribe: () => noop, install: () => noop }
}

const px = (value: string) => parseFloat(value) || 0

interface Drawn {
  row: HTMLElement
  title: HTMLElement
  close: HTMLElement
  /** From the window's edge to what stands first in the title's box, and from its top to that box, in which the title is centred. */
  left: number
  top: number
}

const USERS: Record<string, (focused?: boolean) => Promise<Drawn>> = {
  'a light window': async (focused = true) => {
    render(<CompactTitleRow title={TITLE} focused={focused} onClose={noop} />)
    const title = screen.getByRole('heading', { level: 1 })
    const box = title.parentElement!
    return {
      row: screen.getByTestId('light-title-row'),
      title,
      close: screen.getByTestId('light-window-close'),
      left: px(box.style.marginLeft) + px(box.style.paddingLeft),
      top: px(box.style.marginTop),
    }
  },
  "a pop-out's compact row": async (focused = true) => {
    render(
      <TitleRow label="slot-popup-1" number={1} compact frame={source(focused)}>
        <TabBar
          label="slot-popup-1"
          tabs={[{ id: 'v1', name: TITLE, named: false, expanded: false }]}
          active="v1"
          onSwitch={noop}
          onCreate={noop}
          onClose={noop}
          onRename={noop}
          onCollapse={noop}
          pullFrame={false}
          compactIcon={Network}
        />
      </TitleRow>,
    )
    await act(async () => {})
    const row = screen.getByTestId('title-row')
    const title = screen.getByTestId('tab-name')
    const bar = screen.getByTestId('tab-bar')
    return {
      row,
      title,
      close: screen.getByTestId('caption-close'),
      left: px(bar.style.paddingLeft) + px(title.parentElement!.style.paddingLeft),
      // The bar stands at the row's bottom, over its line.
      top: px(row.style.height) - px(row.style.borderBottom) - px(bar.style.height),
    }
  },
}

afterEach(() => {
  cleanup()
  invokeMock.mockClear()
})

describe.each(Object.keys(USERS))('the small windows\' title row: %s', name => {
  const draw = (focused?: boolean) => USERS[name](focused)

  it('is 32 px high in the colour of the tab row, with its edge under it once', async () => {
    const { row } = await draw()
    const { height, boxSizing, background, borderBottom, flexShrink } = row.style
    expect([height, boxSizing, background, borderBottom, flexShrink]).toEqual(['32px', 'border-box', 'var(--tab-bar-bg)', '1px solid var(--tab-bar-edge)', '0'])
    expect([...row.querySelectorAll<HTMLElement>('*')].filter(el => el.style.borderBottom.includes('--tab-bar-edge') && el.style.visibility !== 'hidden')).toEqual([])
  })

  it('starts 12 px from the edge and has its title cut with an ellipsis', async () => {
    const { title, left, top } = await draw()
    expect([left, top]).toEqual([12, 4])
    expect([title.style.fontSize, title.style.fontWeight]).toEqual(['13px', '500'])
    const box = title.parentElement!
    expect([box.style.height, box.style.columnGap || box.style.gap, box.style.whiteSpace]).toEqual(['24px', '7px', 'nowrap'])
    expect([title.style.minWidth, title.style.overflow, title.style.textOverflow]).toEqual(['0px', 'hidden', 'ellipsis'])
    // The nearest colour above the text.
    expect(title.closest<HTMLElement>('[style*=" color:"], [style^="color:"]')!.style.color).toBe('var(--tab-text)')
  })

  it('has a round × of 24 px, 6 px from the edge, that never shrinks, with a quiet hover, its name and a focus ring', async () => {
    const { close } = await draw()
    const { width, height, borderRadius, marginRight, marginTop, flexShrink } = close.style
    expect([width, height, borderRadius, marginRight, marginTop, flexShrink]).toEqual(['24px', '24px', '50%', '6px', '4px', '0'])
    expect(close.querySelector('svg')!.getAttribute('width')).toBe('15')
    expect(close.getAttribute('aria-label')).toBe('Close window')
    const classes = close.className.split(' ')
    expect(classes).toEqual(expect.arrayContaining(['hover:bg-[var(--caption-hover-bg)]', 'hover:text-[color:var(--text)]', 'text-[color:var(--caption-fg)]', 'focus-visible:outline']))
    expect(close.className).not.toContain('close-hover')
    expect(close.style.background).toBe('')
  })

  // The corner of a maximized window closes it. A press on the area is a press on ×, which is hovered there too, and no press on the row, which would move the window.
  it('× also takes the press between its circle and the top and right edges of the window', async () => {
    const { close } = await draw()
    const area = screen.getByTestId('close-press-area')
    expect(area.parentElement).toBe(close)
    expect([area.style.position, close.style.position]).toEqual(['absolute', 'relative'])
    expect([area.style.top, area.style.right, area.style.bottom, area.style.left]).toEqual([`-${close.style.marginTop}`, `-${close.style.marginRight}`, '0px', '0px'])
    expect([area.style.pointerEvents, area.hasAttribute('data-tauri-drag-region'), close.style.overflow]).toEqual(['', false, ''])
  })

  // The browser presses a focused button at every Enter keydown that is not prevented; jsdom does not.
  it('takes an Enter held on × once', async () => {
    const { close } = await draw()
    expect(fireEvent.keyDown(close, { key: 'Enter' }), 'the first press goes through').toBe(true)
    expect(fireEvent.keyDown(close, { key: 'Enter', repeat: true })).toBe(false)
  })

  it('is marked for the dimmed colours while the window has not the focus', async () => {
    expect((await draw(false)).row.dataset.windowActive).toBe('false')
    cleanup()
    expect((await draw(true)).row.dataset.windowActive).toBe('true')
  })
})

describe("a pop-out's compact row", () => {
  it('has the icon first, then the title', async () => {
    const { title } = await USERS["a pop-out's compact row"]()
    const icon = screen.getByTestId('compact-title-icon')
    expect(title.parentElement!.firstElementChild).toBe(icon)
    expect(icon.nextElementSibling).toBe(title)
    expect([icon.getAttribute('width'), icon.getAttribute('stroke-width'), icon.style.color, icon.style.flexShrink]).toEqual(['15', '1.75', 'var(--tab-text-inactive)', '0'])
  })

  it('closes the window by the mouse, in its corner too, and moves it by the bare row below ×', async () => {
    const { close } = await USERS["a pop-out's compact row"]()
    fireEvent.click(screen.getByTestId('close-press-area'))
    await act(async () => {})
    expect(invokeMock.mock.calls.filter(c => c[0] === 'window_control')).toHaveLength(1)
    expect(close.parentElement!.hasAttribute('data-tauri-drag-region')).toBe(true)
    expect(close.hasAttribute('data-tauri-drag-region')).toBe(false)
  })
})

describe('a light window', () => {
  it('has no icon: the title itself starts 12 px from the edge', async () => {
    const { row, title, left } = await USERS['a light window']()
    expect(title.parentElement!.firstElementChild).toBe(title)
    expect(left).toBe(12)
    expect([...row.querySelectorAll('svg')].filter(svg => svg.closest('button') === null)).toEqual([])
  })
})
