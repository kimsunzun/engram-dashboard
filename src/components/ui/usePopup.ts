// How a non-modal popup closes and where the focus goes then — the one implementation: a menu has it through `ContextMenu`, every other popup
//   through `PopupSurface`. A popup is open only while the focus is in it, on its owner or on the body:
// - It takes the focus when it is shown, and closes on a press outside it (capture phase — a press on the window-drag area never reaches the
//   bubble phase, `layout/titleRow/dragRegion.ts`), on the focus going anywhere else, when its tab stops being shown and on a phone's Back.
// - ★Esc is the keymap's★: its `popup` row runs the `popup.close` this provides, and while the focus is on the owner or on the body (a press on
//   text or padding, a focused element that went away) the `global` row finds it as a registered open popup. It answers Esc itself only where no
//   keymap runs (`escIsOwn`): elsewhere an unbound Esc leaves it open.
// - Closing gives the focus back to its opener while the focus is still in it or on the body — never into a tab that is not shown, and never
//   away from where a press or an action put it.
// - ★A dialog that opens over it does not close it★: the popup is inert under it with what was typed into it, and has the focus again after it. A
//   menu closes (`closesUnderDialog`).
// - Opened from inside a dialog it is part of that dialog (`ModalBoxesContext`), whose keymap pause leaves Esc to the popup, then to the dialog.
// ADR-0530 · ADR-0533 · ADR-0539

import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { KeyboardEvent as ReactKeyboardEvent, RefObject } from 'react'

import { isKeymapInstalled } from '../../commands/keybindings'
import { SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { registerOpenPopup, topmostOpenPopup } from '../../keymap/openPopups'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'
import type { FloatingLayerProps } from './FloatingLayer'
import { isUnderModal, modalOpen, subscribeModals } from './modalStack'
import { focusOnBody, returnFocus } from './returnFocus'
import { useTabShown } from './tabShown'

export interface PopupOptions {
  /** Takes the popup away. Called at most once per opening; the focus is this hook's. */
  onClose: () => void
  /**
   * The button (or row) that opened it: gets the focus back, also after a press outside that left the focus nowhere. Absent = what had the
   * focus when it opened, and nothing after such a press — a menu's opener can be a text field, where the focus would end the text
   * selection the press began.
   */
  opener?: () => Element | null
  /** Where the focus goes when the opener cannot take it; absent = the slot's root, if any (`returnFocus`). */
  focusFallback?: () => HTMLElement | null
  /**
   * A press on it and the focus in it are not outside: the button that opens and closes the popup by its own click, the usage summary's row
   * whose ⟳ works with the popup open. ADR-0530 decision 1: it holds no terminal and no text input.
   */
  owner?: () => Element | null
  /** A dialog that opens over it closes it, whoever opened the dialog — a menu: it holds nothing to come back to. */
  closesUnderDialog?: boolean
  /** What takes the focus when the popup is shown; absent = its `data-autofocus` element, else the popup itself. */
  initialFocus?: () => HTMLElement | null
  /** The popup is shown and has taken the focus — once per opening. */
  onShown?: () => void
}

export interface Popup {
  /** Closes the popup and gives the focus back. */
  dismiss(): void
  /** Runs an action with the focus back at the opener, then closes the popup. */
  act(action: (() => void) | undefined): void
  /** For the popup's `FloatingLayer`. */
  layer: Pick<FloatingLayerProps, 'onPlaced' | 'onTabHidden' | 'onBack' | 'tabIndex'> & { 'data-engram-overlay': '1' }
  /** Esc inside the popup where no keymap runs; called after the popup's own keys. */
  onKeyDown(e: ReactKeyboardEvent<HTMLElement>): void
}

/** No keymap runs: the window installs none (the launch-block window, `pages/LaunchBlockedPage.tsx`), or a dialog pauses it (`Modal`). */
export const escIsOwn = () => !isKeymapInstalled() || modalOpen()

/**
 * `ref` = the popup's element. An owner that opens a popup again in the same update as this one's close keeps the instance: that is a new
 * opening — it takes the focus, registers and asks to close again.
 */
export function usePopup(ref: RefObject<HTMLElement | null>, options: PopupOptions): Popup {
  // Read in render, before the popup takes the focus.
  const [firstFocused] = useState(() => document.activeElement)
  const focusedBefore = useRef(firstFocused)
  const frame = useRef<Element | null>(null)
  const tabShown = useTabShown()
  const latest = useRef({ ...options, tabShown })
  latest.current = { ...options, tabShown }
  const taken = useRef(false)
  const unregister = useRef<(() => void) | null>(null)
  /** What last had the focus inside the popup or its owner. */
  const lastInside = useRef<Element | null>(null)
  // While an action runs, the focus goes back to the opener outside the popup — that is no reason to close before the action ran.
  const acting = useRef(false)
  // The parent was asked to close, or took the popup away: giving the focus back is then a `focusin` outside that must not ask again.
  const closed = useRef(false)
  // Rendered although it asked to close before this render: the owner opened a popup again. (A close asked for after the render, as when
  //   its tab is hidden, is still on its way to the owner.)
  const openedAgain = closed.current

  const opener = useCallback(() => (latest.current.opener ? latest.current.opener() : focusedBefore.current), [])
  const giveBack = useCallback(() => {
    if (latest.current.tabShown) returnFocus(opener(), frame.current, () => latest.current.focusFallback?.() ?? null)
  }, [opener])
  const leaveRegistry = useCallback(() => {
    unregister.current?.()
    unregister.current = null
  }, [])
  const dismiss = useCallback(() => {
    leaveRegistry()
    if (closed.current) return
    closed.current = true
    // Here, not only on unmount: React hears no focus event during a commit, and a tree draws its selected row by those.
    if (ref.current?.contains(document.activeElement)) giveBack()
    latest.current.onClose()
  }, [ref, giveBack, leaveRegistry])
  const shown = useCallback(() => {
    const popup = ref.current
    if (taken.current || popup === null) return
    taken.current = true
    // A popup in the window's top layer is outside its slot — its opener is not.
    frame.current = (popup.closest(SLOT_FRAME_SELECTOR) ?? opener()?.closest(SLOT_FRAME_SELECTOR)) ?? null
    const { initialFocus, onShown } = latest.current
    ;(initialFocus?.() ?? popup.querySelector<HTMLElement>('[data-autofocus]') ?? popup).focus()
    onShown?.()
    // Only a popup the focus landed in meets the registration conditions (ADR-0530 decision 1).
    if (!popup.contains(document.activeElement)) return
    lastInside.current = document.activeElement
    unregister.current = registerOpenPopup(popup, dismiss)
  }, [ref, opener, dismiss])
  const act = useCallback(
    (action: (() => void) | undefined) => {
      acting.current = true
      leaveRegistry()
      try {
        // ADR-0531: before the action, so one that records the focused element (the agent monitoring picker's store) records the
        //   opener, not this popup.
        giveBack()
        action?.()
      } finally {
        acting.current = false
        dismiss()
      }
    },
    [giveBack, leaveRegistry, dismiss],
  )

  useEffect(() => {
    const popup = ref.current
    if (!popup) return
    const inside = (target: Node): boolean => popup.contains(target) || latest.current.owner?.()?.contains(target) === true
    const outside = (e: Event): boolean =>
      !acting.current && !inside(e.target as Node) && (latest.current.closesUnderDialog === true || !isUnderModal(popup))
    const onFocusIn = (e: FocusEvent) => {
      if (inside(e.target as Node)) lastInside.current = e.target as Element
      // Not before it has the focus: a list that gets the focus back as the popup opens hands it on to its row (`RowMenu`'s `returnFocusTo`).
      else if (taken.current && outside(e)) dismiss()
    }
    const onPress = (e: MouseEvent) => {
      if (!outside(e)) return
      dismiss()
      // The press moves the focus itself once its event is done; only a press on nothing focusable leaves it on <body>.
      if (latest.current.opener)
        setTimeout(() => {
          if (focusOnBody()) giveBack()
        }, 0)
    }
    // Inside the popup the key is `onKeyDown`'s. A bubble listener of the document: what uses Esc deeper comes first, the page's own Esc after.
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented || !escIsOwn() || isUnderModal(popup)) return
      if (topmostOpenPopup()?.element !== popup) return
      if (e.target !== document.body && !latest.current.owner?.()?.contains(e.target as Node)) return
      e.preventDefault()
      e.stopPropagation()
      dismiss()
    }
    // Capture phase: a tree's row stops the event on its way up, and `RowMenu` that of its own menu.
    document.addEventListener('focusin', onFocusIn, true)
    document.addEventListener('mousedown', onPress, true)
    document.addEventListener('keydown', onEscape)
    const release = provideWidgetHandler(popup, 'popup.close', dismiss)
    return () => {
      document.removeEventListener('focusin', onFocusIn, true)
      document.removeEventListener('mousedown', onPress, true)
      document.removeEventListener('keydown', onEscape)
      release()
      leaveRegistry()
      // The focus was on the body already, or its element left with this commit.
      if (focusOnBody()) giveBack()
    }
  }, [ref, dismiss, giveBack, leaveRegistry])

  // A layout cleanup runs while the popup is still in the document, so the focus can still be seen inside it — and is back before a
  //   dialog opened in the same commit records it.
  useLayoutEffect(() => {
    const popup = ref.current
    closed.current = false
    return () => {
      closed.current = true
      if (popup?.contains(document.activeElement)) giveBack()
    }
  }, [ref, giveBack])

  useLayoutEffect(() => {
    if (!openedAgain) return
    closed.current = false
    taken.current = false
    // The focus still in the popup came from no new opener.
    if (!ref.current?.contains(document.activeElement)) focusedBefore.current = document.activeElement
    shown()
  })

  // The dialog's host may give the focus back itself; one that does not leaves it on <body>.
  const covered = useSyncExternalStore(subscribeModals, () => ref.current !== null && isUnderModal(ref.current))
  const wasCovered = useRef(covered)
  useLayoutEffect(() => {
    const uncovered = wasCovered.current && !covered
    wasCovered.current = covered
    if (uncovered && !closed.current && focusOnBody()) returnFocus(lastInside.current, null, () => ref.current)
  }, [ref, covered])

  const onKeyDown = useCallback(
    (e: ReactKeyboardEvent<HTMLElement>) => {
      if (e.key !== 'Escape' || !escIsOwn()) return
      e.preventDefault()
      e.stopPropagation()
      dismiss()
    },
    [dismiss],
  )
  return {
    dismiss,
    act,
    layer: {
      onPlaced: shown,
      onTabHidden: dismiss,
      onBack: dismiss,
      tabIndex: -1,
      // ADR-0526: the keymap's `popup` area marker (`src/keymap/areas.ts`) — Esc in the popup runs its `popup.close` row. ADR-0237: also
      //   keeps the chat area's Esc from interrupting the turn while the popup is up (`agent.interrupt`'s `when`, `agentCommands.ts`).
      'data-engram-overlay': '1',
    },
    onKeyDown,
  }
}
