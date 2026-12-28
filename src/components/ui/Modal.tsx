// The one modal of this frontend (ADR-0484) — every modal renders through it: the restore question, main's approval popup, the PC
//   connection tab's dialogs and the agent monitoring picker (ADR-0531). A new modal adds no portal, stack, trap or shortcut code of its own.
// ★It renders in the window's top layer★ through a portal to the document body, never inside a slot (ADR-0429), capped at the area
//   below the title row with its own scroll (ADR-0431).
// ★The title row stays usable★ (ADR-0540): the overlay starts below it (`TITLE_ROW_HEIGHT_VAR` — the whole window where no row publishes
//   its height), and a strip of the overlay that takes no pointer dims the row with the rest.
// ★While one is open the rest of the window is inert★ through this window's modal stack (`modalStack.ts` `useModalLayer`): only the
//   topmost modal applies inert — to the app, but for the live parts of the title row, and to the overlays of the modals beneath it —
//   and when it closes the next one down applies it again and is told so (`onTopAgain`).
// ★The shortcut dispatcher is paused★ with a hold of the modal's own (`pauseKeybindings` — released on unmount), taken right after commit,
//   before paint, so no key in between reaches a shortcut beneath it. Tab stays inside the dialog box and skips disabled controls.
// ★A portal's events still bubble up the React tree★ to the slot's `LayoutLeaf` (its click focuses the slot, its right-click opens the
//   slot menu), so the overlay stops click, context menu, mouse, pointer and key events.
// ★A menu, popover or tooltip opened from inside renders in the overlay★, beside the box (`boxes`, `ModalBoxesContext`): it is not inert, stands
//   above the dialog, and its presses are not outside. An open popup is closed before the dialog: by Esc, a phone's Back and a press outside it.
//   The input gate and the caller's key policy are for the box alone.
// ★A press outside the box — backdrop or title row — never closes or answers a dialog★ (ADR-0518, settings-ui-conventions rule 12); only
//   a picker that holds no unsaved input may close on it (`lightDismiss`). The modal stack takes that press (`modalStack.ts` head): it
//   keeps the focus in the dialog and opens no context menu.
//   ★A press inside the box keeps its native default★ (focus, caret, text selection): on text the box itself takes the focus
//   (`tabIndex={-1}`), so Esc and Tab still reach its key handler.
// ★The caller owns the policy★: what Esc does (`onEscape` / `onKeyDown`, default nothing), where the focus starts (`initialFocus`,
//   default the box, so Enter / Space press no button), where it goes when the modal is on top again. ★Focus return on close stays
//   with the host★ that opened the modal — so focus does not drop into the window between two modals shown in a row.
// ★Which presses it takes is the input gate's★ (`inputGate.ts`, ADR-0547): one second for a question nobody asked for or that follows another
//   dialog, enforced here so that no button has to cooperate. Buttons show it through `PressHoldContext`.
// ★A question that came up by itself (`appearedByItself`) has the focus on its box★, never on a button, whatever `initialFocus` says — when it
//   appears, when its question changes and when it is on top again — so Enter and Space press nothing until the person moves the focus.
// ADR-0429 · ADR-0431 · ADR-0484

import { useCallback, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'

import { pauseKeybindings } from '../../commands/keybindings'
import { useBackLayer, type BackAnswer } from '../../device/backLayers'
import { longPressSelects } from '../../device/presses'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { useInputGate } from './inputGate'
import { LAYER } from './layers'
import { ModalBoxesContext, TITLE_ROW_HEIGHT_VAR, useModalLayer } from './modalStack'
import { PressHoldContext } from './pressHold'

export { MODAL_GUARD_MS } from './inputGate'

/** What can take the focus inside a dialog — the Tab trap goes by it, through [`tabbable`]. */
const FOCUSABLE = 'button, input, textarea, select, a[href], [tabindex]'

/** Reached by Tab: not disabled, not taken out of the order (`tabIndex` -1), not hidden. */
function tabbable(el: HTMLElement): boolean {
  if (el.matches(':disabled') || el.tabIndex < 0 || el.closest('[hidden]') !== null) return false
  return typeof el.checkVisibility === 'function' ? el.checkVisibility({ visibilityProperty: true }) : true
}

const TITLE_ROW_HEIGHT = `var(${TITLE_ROW_HEIGHT_VAR}, 0px)`
/** ADR-0546 decision 6: the dimming behind a dialog; e-ink has none, there the 2px border carries the edge. */
const DIMMING = 'var(--scrim)'

export interface ModalProps {
  /** The overlay's `data-testid`. */
  testId: string
  role?: 'dialog' | 'alertdialog'
  labelledBy: string
  describedBy?: string
  maxWidth?: number
  /** The box takes `maxWidth` even when its content is narrower (a form); otherwise it fits its content. */
  fill?: boolean
  /** Keys inside the dialog box, before `onEscape` and the Tab trap; a key it prevents goes no further. */
  onKeyDown?: (e: KeyboardEvent<HTMLDivElement>) => void
  /** Esc inside the dialog box, unless `onKeyDown` prevented it; absent = Esc does nothing here. */
  onEscape?: () => void
  /** A phone's Back: what [Cancel] does, or `must-answer` where only an answer closes it. The modal ignores Back while it holds presses. */
  onBack: BackAnswer
  /**
   * ADR-0518 · ADR-0531: for a picker that holds no unsaved input — closes it on a primary press outside the box. ★Never on a dialog★:
   * a dialog does not close on an outside press.
   */
  lightDismiss?: () => void
  /** This modal is on top again (a modal above it closed). */
  onTopAgain?: () => void
  /** What takes the focus when the modal mounts, and again when its question changes; absent = the dialog box. */
  initialFocus?: RefObject<HTMLElement | null>
  /** Takes the dialog box — the element that scrolls. */
  boxRef?: RefObject<HTMLDivElement | null>
  /** The person did not open it: it holds its first second and keeps the focus on its box (head). Read when the modal mounts. */
  appearedByItself?: boolean
  /** For a modal that stays mounted over several questions: what it asks now. Another value is a new question, with a second of its own. */
  questionKey?: string | number
  /** Around the content; absent = the dialog's own. */
  padding?: string | number
  children: ReactNode
}

export function Modal({
  testId,
  role = 'dialog',
  labelledBy,
  describedBy,
  maxWidth = 380,
  fill,
  onKeyDown,
  onEscape,
  onBack,
  lightDismiss,
  onTopAgain,
  initialFocus,
  boxRef,
  appearedByItself = false,
  questionKey,
  padding = '20px 22px 18px',
  children,
}: ModalProps) {
  const overlay = useRef<HTMLDivElement>(null)
  const ownBox = useRef<HTMLDivElement>(null)
  const dialog = boxRef ?? ownBox
  // Made before the first commit and put in place by a ref ahead of the box, so what the content opens in that very commit is in the page too.
  const [boxes] = useState(() => {
    const el = document.createElement('div')
    el.style.display = 'contents'
    return el
  })
  const placeBoxes = useCallback((el: HTMLElement | null) => el?.append(boxes), [boxes])
  const gate = useInputGate({ overlay, box: dialog, appearedByItself, questionKey })

  useModalLayer(overlay, {
    box: () => dialog.current,
    boxes,
    onRegistered: gate.registered,
    onTopAgain: () => {
      gate.resurfaced()
      if (appearedByItself) dialog.current?.focus()
      onTopAgain?.()
    },
    onOutsidePress: lightDismiss,
    focusOnBox: appearedByItself,
  })
  useBackLayer(
    onBack === 'must-answer'
      ? onBack
      : () => {
          if (!gate.holding()) onBack()
        },
  )
  useLayoutEffect(() => pauseKeybindings(), [])
  useLayoutEffect(() => {
    // A question that changes while another modal covers this one: the focus is that modal's.
    if (dialog.current?.closest('[inert]')) return
    ;((appearedByItself ? null : initialFocus?.current) ?? dialog.current)?.focus()
  }, [gate.question]) // eslint-disable-line react-hooks/exhaustive-deps

  const keyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const box = dialog.current
    if (box === null) return
    // React bubbles the keys of a box opened from here through the dialog.
    if (box.contains(e.target as Node)) onKeyDown?.(e)
    if (e.defaultPrevented) return
    if (e.key === 'Escape') {
      const popup = topmostOpenPopup()
      if (popup !== undefined && boxes.contains(popup.element)) {
        // The focus is on what the popup belongs to; a key inside it was its own.
        e.preventDefault()
        e.stopPropagation()
        popup.close()
      } else if (onEscape) {
        e.preventDefault()
        e.stopPropagation()
        onEscape()
      }
      return
    }
    if (e.key !== 'Tab') return
    // What was opened from the dialog comes before the box, as in the page's own order.
    const items = [boxes, box].flatMap(el => [...el.querySelectorAll<HTMLElement>(FOCUSABLE)]).filter(tabbable)
    const active = document.activeElement as HTMLElement
    const at = items.indexOf(active)
    // From the box itself (after a press on text) too — a Shift+Tab from it would leave the dialog.
    const from = at < 0 && box.contains(active) ? items.filter(el => box.contains(el)) : items
    if (at < 0 || at === (e.shiftKey ? 0 : items.length - 1)) {
      e.preventDefault()
      from[e.shiftKey ? from.length - 1 : 0]?.focus()
    }
  }
  return createPortal(
    <div
      ref={overlay}
      data-testid={testId}
      onMouseDown={e => e.stopPropagation()}
      onClick={e => e.stopPropagation()}
      onContextMenu={e => {
        // A finger pastes into a field by its long press.
        if (!longPressSelects(e)) e.preventDefault()
        e.stopPropagation()
      }}
      onPointerDown={e => e.stopPropagation()}
      onKeyDown={e => e.stopPropagation()}
      // No transform, filter, contain or overflow here: they would shift or cut the boxes opened from the dialog, which are `position: fixed`.
      style={{
        position: 'fixed',
        top: TITLE_ROW_HEIGHT,
        right: 0,
        bottom: 0,
        left: 0,
        zIndex: LAYER.modal,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: 16,
        boxSizing: 'border-box',
        background: DIMMING,
        fontFamily: 'var(--font-ui)',
        fontSize: 12,
      }}
    >
      <div
        aria-hidden
        data-modal-row-dimming=""
        style={{ position: 'absolute', right: 0, bottom: '100%', left: 0, height: TITLE_ROW_HEIGHT, background: DIMMING, pointerEvents: 'none' }}
      />
      <div ref={placeBoxes} style={{ display: 'contents' }} />
      <div
        ref={dialog}
        role={role}
        aria-modal="true"
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        tabIndex={-1}
        onKeyDown={keyDown}
        {...gate.handlers}
        style={{
          outline: 'none',
          ...(fill ? { width: '100%' } : {}),
          maxWidth,
          maxHeight: '100%',
          overflowY: 'auto',
          boxSizing: 'border-box',
          padding,
          borderRadius: 'var(--radius-dialog)',
          border: 'var(--dialog-border-width) solid var(--elevated-border)',
          background: 'var(--surface-elevated)',
          boxShadow: 'var(--dialog-shadow)',
          color: 'var(--text)',
          overflowWrap: 'anywhere',
        }}
      >
        <ModalBoxesContext value={boxes}>
          <PressHoldContext.Provider value={gate.held}>{children}</PressHoldContext.Provider>
        </ModalBoxesContext>
      </div>
    </div>,
    document.body,
  )
}
