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
// - ★A person's choice of the agent a slot shows moves it too★ (`slotFocusRequestStore.ts`): into that slot once it shows that agent, and the
//   ring with it. It is over when that cannot come any more (something else was put there, the agent ended, the slot closed) and when the person went
//   elsewhere meanwhile, by a press or by the focus, or another tab is shown.
// ADR-0577
// ADR-0526 decision 2: this moves the DOM focus; the keymap still reads its area from there, never from the shell's focused slot.

import { useEffect, useReducer, useRef, type RefObject } from 'react'

import type { LayoutNode } from '../../api/layoutTypes'
import { POPUP_SELECTOR, SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { useAgentStore } from '../../store/agentStore'
import { useSlotFocusRequest, type SlotFocusRequest } from '../../store/slotFocusRequestStore'
import { selectView, useViewStore, type CachedView } from '../../store/viewStore'
import { tabCanvas } from '../preset/draftClose'
import { modalOpen, useModalOpen } from '../ui/modalStack'
import { focusOnBody } from '../ui/returnFocus'
import { slotIds } from './dock/dockedTree'
import { drawn, FAILED_START, giveFocus, terminalInput, textSelectedIn } from './terminalFocus'

/** Nothing the person can see has the focus. */
const focusLost = (): boolean => focusOnBody() || !drawn(document.activeElement!)

function dialogOrPopupOpen(): boolean {
  if (modalOpen() || topmostOpenPopup() !== undefined) return true
  const popup = document.activeElement?.closest(POPUP_SELECTOR) ?? null
  return popup !== null && drawn(popup)
}

function slotFrame(canvas: Element, slotId: string): Element | undefined {
  return [...canvas.querySelectorAll('[data-slot-id]')].find(el => el.getAttribute('data-slot-id') === slotId)
}

/** Focuses the content of slot `slotId` of `view` in `canvas`; `'later'` = it is not drawn yet. */
function focusSlotContent(canvas: Element, view: CachedView, slotId: string | null): 'done' | 'later' {
  const frame = slotId === null ? undefined : slotFrame(canvas, slotId)
  if (frame === undefined) return 'done'
  // The terminal's own input, else the slot's root, as `returnFocus` takes it.
  const content = terminalInput(frame) ?? frame.querySelector('[tabindex="-1"]')
  if (content !== null) {
    giveFocus(content)
    return 'done'
  }
  // An agent slot draws its terminal or chat only once the agent is known (`LayoutLeaf.tsx`).
  return agentIn(view.layout, slotId!) === null ? 'done' : 'later'
}

/** The agent slot `slotId` holds; `null` = none. */
function agentIn(node: LayoutNode, slotId: string): string | null {
  if (node.type === 'split') return agentIn(node.a, slotId) ?? agentIn(node.b, slotId)
  return node.id === slotId && node.content.type === 'agent' ? node.content.agent_id : null
}

/** Whether slot `request.slotId` of the shown `view` can still come to show the agent. */
function canCome(request: SlotFocusRequest, shown: string | null, view: CachedView | null, generation: number): boolean {
  if (request.viewId !== shown || view === null || !slotIds(view.layout).includes(request.slotId)) return false
  return generation === request.generation || agentIn(view.layout, request.slotId) === request.agentId
}

/** The person went to `target`: a choice for another slot has no claim to the focus any more. */
function dropRequestElsewhere(target: Element): void {
  const { request, drop } = useSlotFocusRequest.getState()
  if (request !== null && target.closest(SLOT_FRAME_SELECTOR)?.getAttribute('data-slot-id') !== request.slotId) drop(request)
}

/** The layer of `NoticeOverlay.tsx`, over the top of the canvas. */
const NOTICES = '[data-testid="notice-overlay"]'

/** `shown` = the tab whose canvas the window shows; `bar` = the title row, which holds the tab bar. */
export default function ShownTabFocus({ shown, bar }: { shown: string | null; bar: RefObject<HTMLElement | null> }): null {
  const view = useViewStore(s => selectView(s, shown))
  // Rendered again when the last dialog closes.
  useModalOpen()
  const [, lookAgain] = useReducer((n: number) => n + 1, 0)
  const request = useSlotFocusRequest(s => s.request)
  const generation = useViewStore(s => (request === null ? 0 : (s.slotGenerations[request.slotId] ?? 0)))
  const agentGone = useAgentStore(s => request !== null && s.agentsLoaded && s.agents.every(({ id }) => id !== request.agentId))
  /** What had the focus last in each tab. */
  const last = useRef(new Map<string, Element>())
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
    /** What has the focus in one of them, or in the panel of a failed start. */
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
      if (tab && target.closest(POPUP_SELECTOR) === null) last.current.set(tab, target)
      // In a dialog: its host gives the focus back to the holder, or cannot when that went meanwhile.
      if (!modalOpen()) {
        watch(target, canvas)
        if (placeOf(target) === null) dropRequestElsewhere(target)
      }
      if (wanted.current) lookAgain()
    }
    const watch = (target: Element, canvas: Element | null) => {
      // The panel goes as a whole, so the canvas around it is watched.
      const watched = placeOf(target) ?? (target.closest(FAILED_START) === null ? null : canvas)
      holder = watched === null ? null : target
      removed.disconnect()
      if (watched !== null) removed.observe(watched, { childList: true, subtree: true })
    }
    // A press under a dialog (ADR-0540) is that dialog's: it keeps the focus, and where it goes after it is its host's.
    const onMouseDown = (e: MouseEvent) => {
      pressedIn = null
      if (modalOpen()) return
      const target = e.target as Element
      pressedIn = placeOf(target)
      pressed.current = pressedIn === null ? null : target.closest('button')
      if (pressedIn === null) dropRequestElsewhere(target)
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
    const removed = new MutationObserver(() => {
      if (holder === null || holder.isConnected) return
      holder = null
      want()
    })
    return () => {
      document.removeEventListener('focusin', onFocusIn)
      document.removeEventListener('mousedown', onMouseDown, true)
      document.removeEventListener('mouseup', onMouseUp, true)
      row?.removeEventListener('dragend', want)
      clearTimeout(afterPress)
      removed.disconnect()
    }
  }, [bar])

  useEffect(() => {
    const was = before.current
    const slots = view === null ? [] : slotIds(view.layout)
    before.current = { shown, slots }
    // An element of a closed tab would keep its whole canvas in memory.
    for (const [tab, el] of last.current) if (!el.isConnected) last.current.delete(tab)
    if (was.shown !== shown || (view !== null && was.slots.some(id => !slots.includes(id)))) wanted.current = true
    const { drop } = useSlotFocusRequest.getState()
    // Dropping it renders again: what else is wanted has its turn then.
    if (request !== null && (agentGone || !canCome(request, shown, view, generation))) return drop(request)
    if (!wanted.current && request === null) return
    const settled = () => {
      wanted.current = false
      pressed.current = null
    }
    const canvas = shown === null ? null : tabCanvas(shown)
    if (shown === null || canvas === null) return settled()
    if (!dialogOrPopupOpen()) {
      const free = focusLost() || document.activeElement === pressed.current
      if (request === null) {
        const had = last.current.get(shown)
        if (!free || (had !== undefined && canvas.contains(had) && giveFocus(had))) return settled()
        if (view !== null && focusSlotContent(canvas, view, view.focusedSlotId) === 'done') return settled()
      } else if (view !== null && agentIn(view.layout, request.slotId) === request.agentId) {
        const { viewId, slotId } = request
        if (!free && slotFrame(canvas, slotId)?.contains(document.activeElement) !== true) return drop(request)
        if (!free || focusSlotContent(canvas, view, slotId) === 'done') {
          settled()
          drop(request)
          void useViewStore.getState().focusSlot(viewId, slotId).catch(e => console.error('[ShownTabFocus] focusSlot', e))
          return
        }
      }
    }
    // Until then: the content is drawn, or the popup is gone — a popup is a child of the body, the slot menu one of its slot.
    const changed = new MutationObserver(lookAgain)
    changed.observe(document.body, { childList: true })
    changed.observe(canvas, { childList: true, subtree: true })
    return () => changed.disconnect()
  })

  return null
}
