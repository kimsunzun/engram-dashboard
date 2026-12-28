// The keyboard focus of the shown tab. When the tab shown changes — the first one a window shows included — or a slot leaves it, the focus is left
//   on the body: the keys no longer reach the terminal that wears the focus ring, and Ctrl+W, the shell's own key there, would close the tab.
//   It then goes to what had it last in the shown tab, else into the content of that tab's focused slot (Windows Terminal `Tab`: the last
//   focused control of the tab, `TerminalPage`: the active control at startup; Chrome `StoreFocus` / `RestoreFocus` per tab).
// - ★Whatever changed the tab or the slots★ — a key, a click, an agent's command: it goes by what is drawn, not by who asked.
// - ★The title row and the notices keep no focus from the mouse★: a press there changes no slot, so the ring stays, and neither the body nor the
//   pressed button is where the keys belong. The same when what had the focus there goes (a name field, a closed notice), or the panel of a failed
//   start with the focus on its button. By Tab a button there keeps the focus.
// - ★No such rule for a press on a slot★: the ring follows that click only once the shell has answered, so until then the old slot would get the
//   focus. A terminal's own margin is `LayoutLeaf.tsx`'s.
// - Else never away from an element that has the focus, and only the page's focus: no window is raised.
// - ★A dialog or popup comes first★: while one is open nothing is moved, and once it is gone its own return (`useDialogReturn`, `usePopup`) has
//   already run — every look happens in this component's passive effect, and React runs the effects of the commit that closed it before it.
// F6 enters a slot here too (`enterSlot`), by the same record of what had the focus last.
// - ★The slot's own root holds the focus only until the slot shows something that takes it★: an agent that is known or started later, the tree of a
//   list that arrives. Not an empty slot's: an agent put into it gets no focus (ADR-0531 decision 5).
// ADR-0526 decision 2: this moves the DOM focus; the keymap still reads its area from there, never from the shell's focused slot.

import { useEffect, useReducer, useRef, type RefObject } from 'react'

import { POPUP_SELECTOR, SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { selectView, useViewStore, type CachedView } from '../../store/viewStore'
import { tabCanvas } from '../preset/draftClose'
import { modalOpen, useModalOpen } from '../ui/modalStack'
import { contentRoot, focusOnBody, SLOT_ROOT_ATTR } from '../ui/returnFocus'
import { tabbables } from '../ui/tabbable'
import { slotIds } from './dock/dockedTree'
import { drawn, FAILED_START, focusContent, giveFocus, terminalInput, textSelectedIn } from './terminalFocus'

/** What had the focus last in each tab and in each slot of this window, by the id of either. */
const lastFocused = new Map<string, Element>()

const SLOT_ROOT = `[${SLOT_ROOT_ATTR}]`
/** The root of a slot that is not empty: it stands in for what the slot does not show yet. */
const STAND_IN = `${SLOT_ROOT}:not([${SLOT_ROOT_ATTR}="empty"])`

/**
 * Gives the focus to the slot drawn in `frame`: to what had it last there, else to its input, else to its content's root, else — settings and usage
 * have none — to its first control, else to the slot's own root. `false` = a dialog keeps the focus.
 */
// ADR-0571 decision 4
export function enterSlot(frame: Element): boolean {
  const had = lastFocused.get(frame.getAttribute('data-slot-id')!)
  return (
    (had !== undefined && frame.contains(had) && giveFocus(had)) ||
    focusContent(frame) ||
    giveFocus(tabbables(frame)[0]) ||
    giveFocus(frame.querySelector(SLOT_ROOT))
  )
}

/** Gives the focus back to `el`; a slot's own root had it for want of anything better, so that slot is entered again. */
function giveBack(el: Element): boolean {
  return el.matches(SLOT_ROOT) ? enterSlot(el.closest(SLOT_FRAME_SELECTOR)!) : giveFocus(el)
}

/** Nothing the person can see has the focus. */
const focusLost = (): boolean => focusOnBody() || !drawn(document.activeElement!)

function dialogOrPopupOpen(): boolean {
  if (modalOpen() || topmostOpenPopup() !== undefined) return true
  const popup = document.activeElement?.closest(POPUP_SELECTOR) ?? null
  return popup !== null && drawn(popup)
}

/** Focuses the content of the focused slot of `view` in `canvas`; `'later'` = it is not drawn yet. */
function focusSlotContent(canvas: Element, view: CachedView | null): 'done' | 'later' {
  if (view === null) return 'later'
  const slotId = view.focusedSlotId
  const frame = slotId === null ? undefined : [...canvas.querySelectorAll('[data-slot-id]')].find(el => el.getAttribute('data-slot-id') === slotId)
  if (frame === undefined) return 'done'
  // The terminal's own input, else the content's root, as `returnFocus` takes it. An agent slot's own root is no content: the wait goes on.
  const content = terminalInput(frame) ?? contentRoot(frame) ?? frame.querySelector(`[${SLOT_ROOT_ATTR}="empty"]`)
  if (content !== null) {
    giveFocus(content)
    return 'done'
  }
  return holdsAgent(view, slotId!) ? 'later' : 'done'
}

/** An agent slot draws its terminal or chat only once the agent is known (`LayoutLeaf.tsx`). */
function holdsAgent(view: CachedView, slotId: string): boolean {
  const find = (node: CachedView['layout']): boolean =>
    node.type === 'slot' ? node.id === slotId && node.content.type === 'agent' : find(node.a) || find(node.b)
  return find(view.layout)
}

/** The layer of `NoticeOverlay.tsx`, over the top of the canvas. */
const NOTICES = '[data-testid="notice-overlay"]'

/** `shown` = the tab whose canvas the window shows; `bar` = the title row, which holds the tab bar. */
export default function ShownTabFocus({ shown, bar }: { shown: string | null; bar: RefObject<HTMLElement | null> }): null {
  const view = useViewStore(s => selectView(s, shown))
  // Rendered again when the last dialog closes.
  useModalOpen()
  const [, lookAgain] = useReducer((n: number) => n + 1, 0)
  /** The focus was lost and is not given yet. */
  const wanted = useRef(false)
  /**
   * The button outside the tabs that the mouse went down on. Taken at the press, not after it: a question its click opened has the focus by then, and gives
   * it back to the button when it closes.
   */
  const pressed = useRef<Element | null>(null)
  const before = useRef<{ shown: string | null; slots: string[] }>({ shown: null, slots: [] })

  useEffect(() => {
    const row = bar.current
    /** The title row or the notice layer around `el`. */
    const placeOf = (el: Element): Element | null => (row?.contains(el) ? row : el.closest(NOTICES))
    /** What has the focus in one of them, or in the panel of a failed start, or a stand-in root. */
    let holder: Element | null = null
    let pressedIn: Element | null = null
    let afterPress: ReturnType<typeof setTimeout> | undefined
    const want = () => {
      wanted.current = true
      lookAgain()
    }
    const onFocusIn = (e: FocusEvent) => {
      const target = e.target as Element
      const canvas = target.closest('[data-testid="tab-canvas"]')
      const tab = canvas?.getAttribute('data-view-id')
      if (tab && target.closest(POPUP_SELECTOR) === null) {
        lastFocused.set(tab, target)
        const slot = target.closest(SLOT_FRAME_SELECTOR)?.getAttribute('data-slot-id')
        if (slot && !target.matches(SLOT_ROOT)) lastFocused.set(slot, target)
      }
      // In a dialog: its host gives the focus back to the holder, or cannot when that went meanwhile.
      if (!modalOpen()) watch(target, canvas)
      if (wanted.current) lookAgain()
    }
    const watch = (target: Element, canvas: Element | null) => {
      const standIn = target.matches(STAND_IN)
      // The panel goes as a whole, so the canvas around it is watched.
      const watched = placeOf(target) ?? (standIn ? target.closest(SLOT_FRAME_SELECTOR) : target.closest(FAILED_START) === null ? null : canvas)
      holder = watched === null ? null : target
      changed.disconnect()
      if (watched !== null) changed.observe(watched, { childList: true, subtree: true })
      // A dialog can give it back after the content came.
      if (standIn) lookAgain()
    }
    // A press under a dialog (ADR-0540) is that dialog's: it keeps the focus, and where it goes after it is its host's.
    const onMouseDown = (e: MouseEvent) => {
      pressedIn = null
      if (modalOpen()) return
      const target = e.target as Element
      pressedIn = placeOf(target)
      pressed.current = pressedIn === null ? null : target.closest('button')
    }
    // The release, not the click: a right or middle press makes none, nor does one let go elsewhere. Once its event is done: the click has run then,
    //   and the browser has dropped the selection the press was made on.
    const onMouseUp = () => {
      const place = pressedIn
      pressedIn = null
      if (place === null) return
      clearTimeout(afterPress)
      afterPress = setTimeout(() => {
        if (!textSelectedIn(place)) want()
      }, 0)
    }
    document.addEventListener('focusin', onFocusIn)
    // Down the tree: Tauri's drag script stops a press on the drag spot on its way up (`titleRow/dragRegion.ts`).
    document.addEventListener('mousedown', onMouseDown, true)
    document.addEventListener('mouseup', onMouseUp, true)
    // A tab drag given up; it has no mouseup.
    row?.addEventListener('dragend', want)
    const changed = new MutationObserver(() => {
      if (holder === null) return
      if (holder.isConnected) return lookAgain()
      holder = null
      want()
    })
    return () => {
      document.removeEventListener('focusin', onFocusIn)
      document.removeEventListener('mousedown', onMouseDown, true)
      document.removeEventListener('mouseup', onMouseUp, true)
      row?.removeEventListener('dragend', want)
      clearTimeout(afterPress)
      changed.disconnect()
    }
  }, [bar])

  useEffect(() => {
    const was = before.current
    const slots = view === null ? [] : slotIds(view.layout)
    before.current = { shown, slots }
    // An element of a closed tab would keep its whole canvas in memory.
    for (const [id, el] of lastFocused) if (!el.isConnected) lastFocused.delete(id)
    if (was.shown !== shown || (view !== null && was.slots.some(id => !slots.includes(id)))) wanted.current = true
    const holding = document.activeElement
    if (holding?.matches(STAND_IN)) focusContent(holding.closest(SLOT_FRAME_SELECTOR)!)
    if (!wanted.current) return
    const settled = () => {
      wanted.current = false
      pressed.current = null
    }
    const canvas = shown === null ? null : tabCanvas(shown)
    if (shown === null || canvas === null) return settled()
    if (!dialogOrPopupOpen()) {
      const had = lastFocused.get(shown)
      const free = focusLost() || document.activeElement === pressed.current
      if (!free || (had !== undefined && canvas.contains(had) && giveBack(had)) || focusSlotContent(canvas, view) === 'done') return settled()
    }
    // Until then: the content is drawn, or the popup is gone — a popup is a child of the body, the slot menu one of its slot.
    const changed = new MutationObserver(lookAgain)
    changed.observe(document.body, { childList: true })
    changed.observe(canvas, { childList: true, subtree: true })
    return () => changed.disconnect()
  })

  return null
}
