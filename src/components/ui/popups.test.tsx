// Every popup built on `usePopup` goes through the same rules: how it closes, where the focus goes then, what is painted over what. ★A new popup
//   is a row of `POPUPS`★ — the last test finds one that is missing.
// Not provable here: jsdom moves no focus on a press (the tests do it as a browser would), enforces no `inert` and paints nothing, so the layer
//   tests compare the numbers of boxes that are all children of the body.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useEffect, useRef, useState, type ComponentType } from 'react'
import ts from 'typescript'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: async (name: string) =>
      name === 'agent.newAgentPreset' ? { set: false } : name === 'library.status' ? { root_generation: 1, daemon_id: 'd' } : { rows: [], folders: [], unavailable: [], errors: [] },
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
    onLibraryChanged: () => () => {},
    getUsageSnapshot: async () => ({ socketEpoch: 0, snapshots: [] }),
  },
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: async () => undefined }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => undefined }))

import { installFakeDraftShell, removeFakeDraftShell } from '../../api/testing/fakeDraftShell'
import { fakeKeybindingsClient, keybindingsSnapshot } from '../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
import { answerBack, backLayerOpen } from '../../device/backLayers'
import '../../keymap/coreBindings'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import UnsavedDrafts from '../../slots/library/tree/UnsavedDrafts'
import { RelinkButton, usePresetAdding } from '../preset/AddItemsPopover'
import DetailFlyout from '../preset/DetailFlyout'
import EditorSection from '../preset/EditorSection'
import NewAgentPresetPicker from '../preset/NewAgentPresetPicker'
import type { DraftLists } from '../preset/presetDraft'
import UsageSlot from '../slot/UsageSlot'
import { LAYER } from './layers'
import { Modal } from './Modal'
import { PopupSurface } from './PopupSurface'
import { RowMenu } from './RowMenu'
import { TabShownContext } from './tabShown'
import { pressButton } from './testing/pressButton'

// jsdom has no ResizeObserver, which the ScrollArea of a box whose bar stays in view asks for at its first drawing.
globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

const EMPTY: DraftLists = { presets: [], instructions: [], skills: [], hooks: [], settings: [], folders: [] }
const LISTS: DraftLists = { ...EMPTY, skills: [{ path: 'team/gone', backend: null }] }

function Adding() {
  const rootRef = useRef<HTMLDivElement>(null)
  const adding = usePresetAdding({ rootRef, presetPath: 'team/p.yaml', lists: LISTS, selected: null, readOnly: false, dispatch: () => {} })
  return (
    <div ref={rootRef} tabIndex={-1}>
      {adding.layer}
      <EditorSection section="skills" title="Skills" conflicts={[]} {...adding.sectionProps('skills')}>
        <div role="listitem" tabIndex={0}>
          <RelinkButton name="gone" open={adding.relinkOpen('skills', 'team/gone')} onOpen={at => adding.relink!('skills', 'team/gone', at)} />
        </div>
      </EditorSection>
    </div>
  )
}

interface Row {
  name: string
  /** Where it is drawn, under `src/`. */
  file: string
  Host: ComponentType
  /** The button that opens it. */
  button: () => HTMLElement | null
  /** What gets the focus back; absent = the button. */
  returnsTo?: () => HTMLElement
  /** Its owner's elements: the focus on one leaves it open. Absent = it has no owner. */
  owner?: () => HTMLElement[]
  /** A press outside on nothing focusable leaves the focus on the body (`PopupOptions.opener`), and a dialog that opens over it closes it. */
  menu?: true
}

const testId = (id: string) => () => screen.queryByTestId(id)
const named = (name: string) => () => screen.queryByRole('button', { name })
const summary = () => document.querySelector<HTMLElement>('[data-usage-summary]')

const POPUPS: Row[] = [
  {
    name: 'a menu',
    file: 'components/ui/ContextMenu.tsx',
    Host: () => <RowMenu testId="more" items={[{ id: 'a', label: 'A' }]} />,
    button: testId('more'),
    menu: true,
  },
  {
    name: 'the usage popup',
    file: 'components/slot/UsageSlot.tsx',
    Host: () => <UsageSlot content={{ type: 'usage', show_claude: true, show_codex: true }} viewId="v1" slotId="s1" />,
    button: summary,
    owner: () => [summary()!, document.querySelector<HTMLElement>('[data-usage-slot] [data-usage-refresh]')!],
  },
  { name: 'the add-items popover', file: 'components/preset/AddItemsPopover.tsx', Host: Adding, button: named('Add to Skills') },
  {
    name: 'the relink popover',
    file: 'components/preset/AddItemsPopover.tsx',
    Host: Adding,
    button: named('Relink gone'),
    returnsTo: () => screen.getByRole('listitem'),
  },
  {
    name: 'the new-agent preset picker',
    file: 'components/preset/NewAgentPresetPicker.tsx',
    Host: NewAgentPresetPicker,
    button: testId('new-agent-preset-button'),
    owner: () => [screen.getByTestId('new-agent-preset-button')],
  },
  {
    name: 'the unsaved-drafts list',
    file: 'slots/library/tree/UnsavedDrafts.tsx',
    Host: () => <UnsavedDrafts daemonId="d" />,
    button: testId('drafts-unsaved'),
    owner: () => [screen.getByTestId('drafts-unsaved')],
  },
]
const ROWS = POPUPS.map(row => [row.name, row] as const)

async function advance() {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0)
  })
}

const pageEsc = vi.fn()
let release: () => void = () => {}
let showTab: (shown: boolean) => void = () => {}

const dialogEsc = vi.fn()
const dialogBack = vi.fn()
const dialogOut = vi.fn()

/** Opens the popup from its button as a mouse does; answers its element. `inDialog` = its button is in a dialog that a press outside closes. */
async function open({ Host, button }: Row, { keymap = true, inDialog = false } = {}): Promise<HTMLElement> {
  if (keymap) release = installKeybindings(fakeKeybindingsClient().client)
  function Tab() {
    const [shown, setShown] = useState(true)
    showTab = setShown
    return (
      <TabShownContext value={shown}>
        <LibraryQueryProvider>
          {inDialog ? (
            <Modal testId="around" labelledBy="around-title" onEscape={dialogEsc} onBack={dialogBack} lightDismiss={dialogOut}>
              <h2 id="around-title">Around</h2>
              <Host />
              <button data-testid="in-dialog" />
            </Modal>
          ) : (
            <Host />
          )}
        </LibraryQueryProvider>
      </TabShownContext>
    )
  }
  render(
    <>
      <Tab />
      <button data-testid="outside" />
    </>,
  )
  for (let i = 0; i < 20 && button() === null; i++) await advance()
  pressButton(button()!)
  await advance()
  const popup = topmostOpenPopup()?.element
  expect(popup).toBeInstanceOf(HTMLElement)
  return popup as HTMLElement
}

/** Gone from the page and from every list of open things. */
function expectClosed(popup: HTMLElement) {
  expect(popup.isConnected).toBe(false)
  expect(topmostOpenPopup()).toBeUndefined()
  expect(backLayerOpen()).toBe(false)
  // Nothing is left to take the page's Esc.
  expect(fireEvent.keyDown(document.body, { key: 'Escape' })).toBe(true)
}

const blur = () => act(() => (document.activeElement as HTMLElement).blur())
/** Esc where the focus is; `false` = something used it. */
const esc = () => fireEvent.keyDown(document.activeElement!, { key: 'Escape' })

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  const wire = { presets: [], instructions: [], skills: [], hooks: [], settings: [], folders: [] }
  installFakeDraftShell().put('d', 'team/a.yaml', wire, { baseline: { ...wire, skills: [{ path: 'team/x', backend: null }] } })
  window.addEventListener('keydown', pageEsc)
})
afterEach(() => {
  cleanup()
  release()
  release = () => {}
  window.removeEventListener('keydown', pageEsc)
  for (const spy of [pageEsc, dialogEsc, dialogBack, dialogOut]) spy.mockClear()
  removeFakeDraftShell()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe.each(ROWS)('%s', (_name, row) => {
  const home = () => row.returnsTo?.() ?? row.button()!

  it('has the focus when it opens, and a press on its text or the focus falling to the body leaves it open', async () => {
    const popup = await open(row)
    expect(popup.contains(document.activeElement)).toBe(true)
    fireEvent.mouseDown(popup)
    blur()
    await advance()
    expect(topmostOpenPopup()?.element).toBe(popup)
  })

  it('closes on a press outside and leaves the focus where the press put it', async () => {
    const popup = await open(row)
    pressButton(screen.getByTestId('outside'))
    await advance()
    expectClosed(popup)
    expect(document.activeElement).toBe(screen.getByTestId('outside'))
  })

  it('a press outside on nothing focusable closes it too', async () => {
    const popup = await open(row)
    fireEvent.mouseDown(document.body)
    // What the browser does with the focus on such a press.
    blur()
    await advance()
    expectClosed(popup)
    expect(document.activeElement).toBe(row.menu ? document.body : home())
  })

  it('a second press on its button closes it', async () => {
    const popup = await open(row)
    pressButton(row.button()!)
    await advance()
    expectClosed(popup)
  })

  it('closes when the focus goes anywhere but to its owner, and leaves it there', async () => {
    const popup = await open(row)
    for (const el of row.owner?.() ?? []) {
      act(() => el.focus())
      expect(topmostOpenPopup()?.element).toBe(popup)
    }
    act(() => screen.getByTestId('outside').focus())
    await advance()
    expectClosed(popup)
    expect(document.activeElement).toBe(screen.getByTestId('outside'))
  })

  describe.each([
    ['the keymap', true],
    ['no keymap (the launch-block window)', false],
  ])('Esc with %s', (_which, keymap) => {
    it('inside it closes it and gives the focus back', async () => {
      const popup = await open(row, { keymap })
      expect(esc()).toBe(false)
      expect(document.activeElement).toBe(home())
      expect(pageEsc).not.toHaveBeenCalled()
      expectClosed(popup)
    })

    it('with the focus on the body closes it and gives the focus back', async () => {
      const popup = await open(row, { keymap })
      blur()
      expect(esc()).toBe(false)
      expect(document.activeElement).toBe(home())
      expect(pageEsc).not.toHaveBeenCalled()
      expectClosed(popup)
    })

    if (!row.owner) return
    it('with the focus on its owner closes it and leaves the focus there', async () => {
      const popup = await open(row, { keymap })
      const el = row.owner!().slice(-1)[0]
      act(() => el.focus())
      expect(esc()).toBe(false)
      expect(document.activeElement).toBe(el)
      expect(pageEsc).not.toHaveBeenCalled()
      expectClosed(popup)
    })
  })

  it('Esc unbound in the keymap leaves it open', async () => {
    const popup = await open(row, { keymap: false })
    release = installKeybindings(fakeKeybindingsClient(keybindingsSnapshot(1, [{ key: 'escape', command: null, area: 'popup' }])).client)
    esc()
    expect(topmostOpenPopup()?.element).toBe(popup)
    release()
    // Not for another reason: the same key closes it with the default rows.
    release = installKeybindings(fakeKeybindingsClient().client)
    esc()
    expectClosed(popup)
  })

  it('closes on Back and gives the focus back', async () => {
    const popup = await open(row)
    act(() => void answerBack())
    expect(document.activeElement).toBe(home())
    expectClosed(popup)
  })

  it('closes when its tab stops being shown, moves no focus into it, and stays closed', async () => {
    const popup = await open(row)
    act(() => showTab(false))
    await advance()
    expectClosed(popup)
    expect(document.activeElement).toBe(document.body)
    act(() => showTab(true))
    expect(topmostOpenPopup()).toBeUndefined()
  })

  it('leaves the open popups when what drew it goes away', async () => {
    const popup = await open(row)
    cleanup()
    expectClosed(popup)
  })

  it(`a dialog that opens over it is above it${row.menu ? ' and closes it' : ', leaves it open, and gives it the focus back when it closes'}`, async () => {
    const popup = await open(row)
    const focused = document.activeElement
    const before = Number(popup.style.zIndex)
    const question = render(<Question />)
    const dialog = screen.getByTestId('question')
    expect(dialog.contains(document.activeElement)).toBe(true)
    expect(dialog.parentElement).toBe(document.body)
    expect(before).toBeGreaterThan(0)
    expect(Number(dialog.style.zIndex)).toBeGreaterThan(before)
    if (row.menu) return expect(popup.isConnected).toBe(false)
    expect(popup.parentElement).toBe(document.body)
    // Neither a press in the dialog nor Esc there is the popup's.
    fireEvent.mouseDown(screen.getByRole('heading', { name: 'Question' }))
    esc()
    await advance()
    expect(topmostOpenPopup()?.element).toBe(popup)
    question.unmount()
    expect(document.activeElement).toBe(focused)
    expect(esc()).toBe(false)
    expectClosed(popup)
  })

  describe('opened from inside a dialog', () => {
    const around = () => screen.getByTestId('around')
    const box = () => around().querySelector<HTMLElement>('[aria-modal]')!
    const closed = (popup: HTMLElement) => !popup.isConnected && topmostOpenPopup() === undefined

    it('is drawn in the overlay of that dialog, beside its box, and nothing around it is inert', async () => {
      const popup = await open(row, { inDialog: true })
      expect(around().contains(popup)).toBe(true)
      expect(box().contains(popup)).toBe(false)
      expect(popup.closest('[inert]')).toBeNull()
      expect(Number(popup.style.zIndex)).toBeGreaterThan(0)
      expect(popup.contains(document.activeElement)).toBe(true)
    })

    it.each([
      ['inside it', true, true],
      ['on the body', false, true],
      ['on the body, in a window without a keymap', false, false],
    ])('one Esc closes it, the next one the dialog: the focus %s', async (_where, focusInside, keymap) => {
      const popup = await open(row, { inDialog: true, keymap })
      if (!focusInside) blur()
      expect(esc()).toBe(false)
      expect(closed(popup)).toBe(true)
      expect(dialogEsc).not.toHaveBeenCalled()
      expect(document.activeElement).toBe(home())
      esc()
      expect(dialogEsc).toHaveBeenCalledTimes(1)
    })

    if (row.owner)
      it('Esc on its owner closes it, not the dialog', async () => {
        const popup = await open(row, { inDialog: true })
        const el = row.owner!().slice(-1)[0]
        act(() => el.focus())
        expect(esc()).toBe(false)
        expect(closed(popup)).toBe(true)
        expect(dialogEsc).not.toHaveBeenCalled()
        expect(document.activeElement).toBe(el)
      })

    it('Back closes it first', async () => {
      const popup = await open(row, { inDialog: true })
      act(() => void answerBack())
      expect(closed(popup)).toBe(true)
      expect(dialogBack).not.toHaveBeenCalled()
      act(() => void answerBack())
      expect(dialogBack).toHaveBeenCalledTimes(1)
    })

    it('a press in it is not outside the dialog; one elsewhere in the dialog closes it alone', async () => {
      const popup = await open(row, { inDialog: true })
      // Its default is kept: it puts the focus and the caret.
      expect(fireEvent.mouseDown(popup)).toBe(true)
      expect(topmostOpenPopup()?.element).toBe(popup)
      pressButton(screen.getByTestId('in-dialog'))
      await advance()
      expect(closed(popup)).toBe(true)
      expect(document.activeElement).toBe(screen.getByTestId('in-dialog'))
      expect(dialogOut).not.toHaveBeenCalled()
    })

    it('a press outside the dialog closes it, and only the next one the dialog', async () => {
      const popup = await open(row, { inDialog: true })
      expect(fireEvent.mouseDown(around())).toBe(false)
      await advance()
      expect(closed(popup)).toBe(true)
      expect(dialogOut).not.toHaveBeenCalled()
      expect(document.activeElement).toBe(home())
      fireEvent.mouseDown(around())
      expect(dialogOut).toHaveBeenCalledTimes(1)
    })
  })
})

/** A question that came up by itself; its host gives no focus back unless `returnsFocus`. */
function Question({ returnsFocus = false }: { returnsFocus?: boolean }) {
  const [before] = useState(() => document.activeElement)
  useEffect(() => () => void (returnsFocus && setTimeout(() => (before as HTMLElement).focus())), [before, returnsFocus])
  return (
    <Modal testId="question" labelledBy="question-title" onBack="must-answer" appearedByItself>
      <h2 id="question-title">Question</h2>
      <button>Answer</button>
    </Modal>
  )
}

describe('a search popover under a question that comes up by itself', () => {
  const row = POPUPS.find(({ name }) => name === 'the add-items popover')!
  const typed = () => screen.getByRole<HTMLInputElement>('searchbox', { hidden: true })

  it.each([
    ['whose host gives no focus back', false, false],
    ['whose host gives the focus back', true, false],
    ['the popover opened from inside a dialog', false, true],
  ])('keeps the typed term and has the focus again after it: %s', async (_what, returnsFocus, inDialog) => {
    const popup = await open(row, { inDialog })
    fireEvent.change(typed(), { target: { value: 'half a wo' } })
    const question = render(<Question returnsFocus={returnsFocus} />)
    await advance()
    expect(typed().closest('[inert]')).not.toBeNull()
    question.unmount()
    await advance()
    expect(topmostOpenPopup()?.element).toBe(popup)
    expect(typed().value).toBe('half a wo')
    expect(document.activeElement).toBe(typed())
    // It closes on the focus leaving it as before.
    act(() => screen.getByTestId(inDialog ? 'in-dialog' : 'outside').focus())
    expect(popup.isConnected).toBe(false)
  })
})

describe('a dialog and what is opened from it', () => {
  const at = { kind: 'point', x: 0, y: 0 } as const
  const key = vi.fn()
  const mount = (more = <></>) =>
    render(
      <Modal testId="around" labelledBy="t" onBack="must-answer" onKeyDown={e => key(e.key)}>
        <h2 id="t">Around</h2>
        <button>first</button>
        <button>last</button>
        {more}
      </Modal>,
    )
  const popover = (
    <PopupSurface closing={{ onClose: () => {}, owner: () => screen.getByRole('button', { name: 'last' }) }} anchor={at}>
      <button>one</button>
      <button>two</button>
    </PopupSurface>
  )
  const button = (name: string) => screen.getByRole('button', { name })
  /** Tab from `from`; answers where the trap put the focus, `null` = the browser moves it. */
  const tab = (from: HTMLElement, shiftKey = false) => {
    act(() => from.focus())
    return fireEvent.keyDown(from, { key: 'Tab', shiftKey }) ? null : document.activeElement?.textContent
  }

  it('a popup and a tooltip drawn in the very commit that opens the dialog are in its overlay', () => {
    mount(
      <>
        {popover}
        <PopupSurface closing="own" tooltip anchor={at} role="tooltip" />
      </>,
    )
    for (const el of [topmostOpenPopup()!.element, screen.getByRole('tooltip')]) {
      expect(screen.getByTestId('around').contains(el)).toBe(true)
      expect(el.closest('[inert]')).toBeNull()
    }
  })

  it('Tab stays among the popup and the dialog', () => {
    mount(popover)
    expect(tab(button('one'))).toBeNull()
    expect(tab(button('last'))).toBe('one')
    expect(tab(button('one'), true)).toBe('last')
    // From the padding of the popup, and from the text of the dialog.
    expect(tab(topmostOpenPopup()!.element as HTMLElement)).toBe('one')
    expect(tab(screen.getByRole('dialog'))).toBe('first')
  })

  it("a key pressed in the popup is not the dialog's own", () => {
    key.mockClear()
    mount(popover)
    fireEvent.keyDown(button('one'), { key: 'Enter' })
    expect(key).not.toHaveBeenCalled()
    fireEvent.keyDown(button('first'), { key: 'Enter' })
    expect(key.mock.calls).toEqual([['Enter']])
  })

  it('a box opened from it stays below the title row', () => {
    document.documentElement.style.setProperty('--title-row-height', '36px')
    try {
      mount(popover)
      expect((topmostOpenPopup()!.element as HTMLElement).style.maxHeight).toBe(`${window.innerHeight - 36 - 8}px`)
    } finally {
      document.documentElement.style.removeProperty('--title-row-height')
    }
  })
})

describe('layers', () => {
  it('bottom to top: the detail card, a tooltip, a popup, a menu, a dialog', () => {
    const z = (el: HTMLElement) => Number(el.style.zIndex)
    const at = { kind: 'point', x: 0, y: 0 } as const
    render(
      <LibraryQueryProvider>
        <DetailFlyout
          row={{ key: 'k', path: 'team/x', section: 'skills', chain: [], index: 0 }}
          edge={document.body}
          side="left"
          links={{ revealPreset: async () => {}, showAgent: async () => true, setCollapse: async () => {} }}
          keys={{ undo() {}, redo() {}, save() {}, closeCard() {} }}
          onStep={() => {}}
          onClose={() => {}}
          cardRef={{ current: null }}
        />
        <PopupSurface closing="own" tooltip anchor={at} role="tooltip" />
        <PopupSurface closing={{ onClose: () => {} }} anchor={at} role="dialog" aria-label="Popup" style={{ zIndex: 9999 }} />
      </LibraryQueryProvider>,
    )
    const boxes = [document.querySelector<HTMLElement>('[data-detail-card]')!, screen.getByRole('tooltip'), screen.getByRole('dialog', { name: 'Popup' })]
    // A caller's own number does not count.
    expect(boxes.map(z)).toEqual([LAYER.card, LAYER.tooltip, LAYER.popup])
    const order = [...boxes.map(z), LAYER.menu, LAYER.modal]
    expect(order).toEqual([...order].sort((a, b) => a - b))
    expect(new Set(order).size).toBe(order.length)
  })
})

describe('the table', () => {
  const SRC = `${ts.sys.getCurrentDirectory().replace(/\\/g, '/')}/src/`
  /** Whether a source draws a popup: it calls `usePopup`, or gives a `PopupSurface` a `closing` other than `own`. */
  function drawsPopup(text: string): boolean {
    if (!/\busePopup\b|<PopupSurface\b/.test(text)) return false
    let found = false
    const visit = (node: ts.Node): void => {
      if (ts.isCallExpression(node) && node.expression.getText() === 'usePopup') found = true
      if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && node.tagName.getText() === 'PopupSurface') {
        const closing = node.attributes.properties.find(a => ts.isJsxAttribute(a) && a.name.getText() === 'closing')
        if (closing?.getText() !== 'closing="own"') found = true
      }
      ts.forEachChild(node, visit)
    }
    visit(ts.createSourceFile('source.tsx', text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX))
    return found
  }

  it('has every source that draws a popup', () => {
    const files = ts.sys
      .readDirectory(SRC, ['.tsx'])
      .map(path => path.replace(/\\/g, '/').slice(SRC.length))
      .filter(path => !/\.test\.tsx$/.test(path) && path !== 'components/ui/PopupSurface.tsx')
    expect(files).toContain('App.tsx')
    expect(files.filter(path => drawsPopup(ts.sys.readFile(SRC + path) ?? '')).sort()).toEqual([...new Set(POPUPS.map(row => row.file))].sort())
  })
})
