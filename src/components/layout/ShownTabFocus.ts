// The keyboard focus of the shown tab. When the tab shown changes — the first one a window shows included — or a slot leaves it, the focus is left
//   on the body: the keys no longer reach the terminal of the focused slot, and Ctrl+W, the shell's own key there, would close the tab.
//   It then goes to what had it last in the shown tab, else into the content of that tab's focused slot (Windows Terminal `Tab`: the last
//   focused control of the tab, `TerminalPage`: the active control at startup; Chrome `StoreFocus` / `RestoreFocus` per tab).
// - ★Whatever changed the tab or the slots★ — a key, a click, an agent's command: it goes by what is drawn, not by who asked.
// - ★The title row and the notices keep no focus from the mouse★: a press there changes no slot, so the focused slot stays, and neither the body nor the
//   pressed button is where the keys belong. The same when what had the focus there goes (a name field, a closed notice), or the panel of a failed
//   start with the focus on its button. By Tab a button there keeps the focus.
// - ★No such rule for a press on a slot★: the focused slot follows that click only once the shell has answered, so until then the old slot would get the
//   focus. A terminal's own margin is `LayoutLeaf.tsx`'s.
// - Else never away from an element that has the focus, and only the page's focus: no window is raised.
// - ★A dialog or popup comes first★: while one is open nothing is moved, and once it is gone its own return (`useDialogReturn`, `usePopup`) has
//   already run — every look happens in this component's passive effect, and React runs the effects of the commit that closed it before it.
// - ★The same when a slot came to fill the tab, or no longer does★ (ADR-0574): what had the focus may be hidden now, and the slot that fills the tab is the
//   focused one. After it the focus is still in that slot, so nothing is moved.
// - ★The same when the title row went with full screen★ (ADR-0580): a button or a name field there had the focus.
// - ★A person's choice of the agent or plain terminal a slot shows moves it too★ (`slotFocusRequestStore.ts`): into that slot once it shows that one, by the rule for a
//   focused slot, which it is by then. It is over when that cannot come any more (something else was put there, the agent ended, the slot closed or is
//   hidden behind one that fills the tab) and when the person went elsewhere meanwhile, by a press, by the focus or by F6, or another tab is shown.
// ADR-0577
// F6 enters a slot here too (`arriveAt`), by the same record of what had the focus last. ★Of F6 and such a choice the later one counts★: each ends the
//   other while that is still on its way.
// - ★The slot's own root holds the focus only until the slot shows something that takes it★: an agent that is known or started later, the tree of a
//   list that arrives. Not an empty slot's: an agent that a command puts into it gets no focus (ADR-0577 decision 3).
// ADR-0526 decision 2: this moves the DOM focus; the keymap still reads its area from there, never from the shell's focused slot.

import { invoke } from '@tauri-apps/api/core'
import { useEffect, useReducer, useRef, useSyncExternalStore, type RefObject } from 'react'
import { flushSync } from 'react-dom'

import type { LayoutNode, SlotContent, ViewSnapshot } from '../../api/layoutTypes'
import { POPUP_SELECTOR, SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { useAgentStore } from '../../store/agentStore'
import { useSlotFocusRequest, type SlotFocusRequest } from '../../store/slotFocusRequestStore'
import { selectView, useViewStore, type CachedView } from '../../store/viewStore'
import { slotFrame, tabCanvas } from '../preset/draftClose'
import { modalOpen, useModalOpen } from '../ui/modalStack'
import { contentRoot, focusOnBody, SLOT_ROOT_ATTR } from '../ui/returnFocus'
import { tabbables } from '../ui/tabbable'
import { slotIds } from './dock/dockedTree'
import { windowFrame } from './dock/windowFrame'
import { NOTICE_LAYER } from './noticeLayer'
import { drawn, FAILED_START, focusContent, giveFocus, terminalInput, textSelectedIn } from './terminalFocus'

/** What had the focus last in each tab and in each slot of this window, by the id of either. Written down the tree: a tree's row stops its focus event on the way up. */
const lastFocused = new Map<string, Element>()

const SLOT_ROOT = `[${SLOT_ROOT_ATTR}]`
/** The root of a slot that is not empty: it stands in for what the slot does not show yet. */
const STAND_IN = `${SLOT_ROOT}:not([${SLOT_ROOT_ATTR}="empty"])`

/**
 * Gives the focus to the slot drawn in `frame`: to what had it last there, else to its input, else to its content's root, else — settings and usage
 * have none — to its first control, else to the slot's own root. `false` = a dialog keeps the focus.
 */
// ADR-0571 decision 4
function enterSlot(frame: Element): boolean {
  const had = lastFocused.get(frame.getAttribute('data-slot-id')!)
  return (
    (had !== undefined && frame.contains(had) && giveFocus(had)) ||
    focusContent(frame) ||
    giveFocus(tabbables(frame)[0]) ||
    giveFocus(frame.querySelector(SLOT_ROOT))
  )
}

/** Where F6 goes, until the window draws what the shell answered to it; `entered` = that slot got the focus and has been drawn since. */
let arriving: { slotId: string; entered: boolean } | null = null

/** The slot the focus is still on its way to: the one a person chose an agent or a terminal for, or F6's while another one fills the tab until the shell's answer is drawn. */
export function slotOnItsWay(): string | null {
  const { request } = useSlotFocusRequest.getState()
  if (request !== null) return request.slotId
  return arriving === null || arriving.entered ? null : arriving.slotId
}

function enterArriving(): void {
  // Asked after F6, which drops an older one.
  if (useSlotFocusRequest.getState().request !== null) arriving = null
  if (arriving === null) return
  const frame = slotFrame(arriving.slotId)
  if (frame === null || !drawn(frame)) arriving.entered = false
  else if (!arriving.entered) arriving.entered = enterSlot(frame)
}

/**
 * Enters slot `slotId` of tab `viewId` now if it is drawn, and again if a slot that fills the tab hides it before `show` — the write that shows all
 * slots — is drawn. ★What this window knows of the tab may be a notice old★, so it does not decide which of the two it is.
 */
// ADR-0574
export async function arriveAt(viewId: string, slotId: string, show: () => Promise<void>): Promise<void> {
  const { request, drop } = useSlotFocusRequest.getState()
  if (request !== null) drop(request)
  const mine = { slotId, entered: false }
  arriving = mine
  enterArriving()
  try {
    await show()
    // The answer can come before the notices, so the tab is asked for; drawn at once, for the effect below to see it while this is still the arrival.
    const now = await invoke<ViewSnapshot>('get_view', { viewId }).catch((e: unknown) => console.warn('[ShownTabFocus] get_view after F6:', e))
    if (now) flushSync(() => useViewStore.getState().applyLayoutUpdated(now))
  } finally {
    if (arriving === mine) arriving = null
  }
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

/** Focuses the content of slot `slotId` of `view` in `canvas`; `'later'` = it is not drawn yet. */
function focusSlotContent(canvas: Element, view: CachedView, slotId: string | null): 'done' | 'later' {
  const frame = slotId === null ? undefined : [...canvas.querySelectorAll('[data-slot-id]')].find(el => el.getAttribute('data-slot-id') === slotId)
  if (frame === undefined) return 'done'
  // The terminal's own input, else the content's root, as `returnFocus` takes it. An agent slot's own root is no content: the wait goes on.
  const content = terminalInput(frame) ?? contentRoot(frame) ?? frame.querySelector(`[${SLOT_ROOT_ATTR}="empty"]`)
  if (content !== null) {
    giveFocus(content)
    return 'done'
  }
  // An agent slot draws its terminal or chat only once the agent is known (`LayoutLeaf.tsx`).
  return contentOf(view.layout, slotId!)?.type === 'agent' ? 'later' : 'done'
}

function contentOf(node: LayoutNode, slotId: string): SlotContent | null {
  if (node.type === 'split') return contentOf(node.a, slotId) ?? contentOf(node.b, slotId)
  return node.id === slotId ? node.content : null
}

/** Slot `request.slotId` of `view` holds what was chosen, and no other slot fills the tab over it. */
function shows(view: CachedView, { slotId, agentId, terminalId }: SlotFocusRequest): boolean {
  const content = contentOf(view.layout, slotId)
  const chosen = content?.type === 'agent' ? content.agent_id === agentId : content?.type === 'terminal' && content.terminal_id === terminalId
  return chosen && (!view.expanded || view.focusedSlotId === slotId)
}

/** Whether slot `request.slotId` of the shown `view` can still come to show what was chosen. Before the write that puts it there a hidden slot can: that write shows all slots (ADR-0574). */
function canCome(request: SlotFocusRequest, shown: string | null, view: CachedView | null, generation: number): boolean {
  if (request.viewId !== shown || view === null || !slotIds(view.layout).includes(request.slotId)) return false
  return generation === request.generation || shows(view, request)
}

/** The person went to `target`: a choice for another slot has no claim to the focus any more. */
function dropRequestElsewhere(target: Element): void {
  const { request, drop } = useSlotFocusRequest.getState()
  if (request !== null && target.closest(SLOT_FRAME_SELECTOR)?.getAttribute('data-slot-id') !== request.slotId) drop(request)
}

/** `shown` = the tab whose canvas the window shows; `bar` = the title row, which holds the tab bar. */
export default function ShownTabFocus({ shown, bar }: { shown: string | null; bar: RefObject<HTMLElement | null> }): null {
  const view = useViewStore(s => selectView(s, shown))
  // Rendered again when the last dialog closes.
  useModalOpen()
  const fullscreen = useSyncExternalStore(windowFrame.subscribe, () => windowFrame.current()?.fullscreen ?? false)
  const [, lookAgain] = useReducer((n: number) => n + 1, 0)
  const request = useSlotFocusRequest(s => s.request)
  const generation = useViewStore(s => (request === null ? 0 : (s.slotGenerations[request.slotId] ?? 0)))
  // A terminal that is gone is seen by its slot: the shell empties it.
  const agentGone = useAgentStore(s => request?.agentId !== undefined && s.agentsLoaded && s.agents.every(({ id }) => id !== request.agentId))
  /** The focus was lost and is not given yet. */
  const wanted = useRef(false)
  /**
   * The button outside the tabs that the mouse went down on. Taken at the press, not after it: a question its click opened has the focus by then, and gives
   * it back to the button when it closes.
   */
  const pressed = useRef<Element | null>(null)
  const before = useRef<{ shown: string | null; slots: string[]; expanded: boolean; fullscreen: boolean }>({ shown: null, slots: [], expanded: false, fullscreen: false })

  useEffect(() => {
    const row = bar.current
    /** The title row or the notice layer around `el`. */
    const placeOf = (el: Element): Element | null => (row?.contains(el) ? row : el.closest(NOTICE_LAYER))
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
      if (!modalOpen()) {
        watch(target, canvas)
        if (placeOf(target) === null) dropRequestElsewhere(target)
      }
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
    // Down the tree too: react-arborist's rows stop the event before it gets back up here (`AgentTreeRow`, `DefaultRow`), but for a focus React gives back
    //   during a commit — then that row, not the one pressed since, would be the last.
    document.addEventListener('focusin', onFocusIn, true)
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
      document.removeEventListener('focusin', onFocusIn, true)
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
    const expanded = view?.expanded ?? false
    before.current = { shown, slots, expanded, fullscreen }
    // An element of a closed tab would keep its whole canvas in memory.
    for (const [id, el] of lastFocused) if (!el.isConnected) lastFocused.delete(id)
    if (was.shown !== shown || was.expanded !== expanded || was.fullscreen !== fullscreen || (view !== null && was.slots.some(id => !slots.includes(id)))) wanted.current = true
    enterArriving()
    const holding = document.activeElement
    if (holding?.matches(STAND_IN)) focusContent(holding.closest(SLOT_FRAME_SELECTOR)!)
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
      const holder = document.activeElement
      const free = focusLost() || holder === pressed.current || (request?.from != null && holder === request.from)
      if (request === null) {
        const had = lastFocused.get(shown)
        if (!free || (had !== undefined && canvas.contains(had) && giveBack(had))) return settled()
        if (view !== null && focusSlotContent(canvas, view, view.focusedSlotId) === 'done') return settled()
      } else if (view !== null && shows(view, request)) {
        const { viewId, slotId } = request
        if (!free && slotFrame(slotId)?.contains(document.activeElement) !== true) return drop(request)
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
