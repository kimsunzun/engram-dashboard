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
// ★A press outside the box — backdrop or title row — never closes or answers a dialog★ (ADR-0518, settings-ui-conventions rule 12); only
//   a picker that holds no unsaved input may close on it (`lightDismiss`). The modal stack takes that press (`modalStack.ts` head): it
//   keeps the focus in the dialog and opens no context menu.
//   ★A press inside the box keeps its native default★ (focus, caret, text selection): on text the box itself takes the focus
//   (`tabIndex={-1}`), so Esc and Tab still reach its key handler.
// ★The caller owns the policy★: what Esc does (`onEscape` / `onKeyDown`, default nothing), where the focus starts (`initialFocus`,
//   default the box, so Enter / Space press no button), where it goes when the modal is on top again. ★Focus return on close stays
//   with the host★ that opened the modal — so focus does not drop into the window between two modals shown in a row.
// ★The guard★ (`guard`, default off — on for popups the user did not open) is enforced here, so no button has to cooperate: for
//   MODAL_GUARD_MS after the modal mounts, the window gains focus, the page becomes visible or the modal is on top again, a click on any
//   button in the box (keyboard-made included — Enter and Space click) and Esc are dropped; at MODAL_GUARD_MS they work. The attention
//   stamp is taken in the event itself (the mount's at commit) and read at click time, so the boundary decides whatever the last render
//   shows; `useModalGuard` is the look only.
//   The guard moves no focus: `onAttention` is called after each rearm, and the caller places the focus.
// ADR-0429 · ADR-0431 · ADR-0484

import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'

import { pauseKeybindings } from '../../commands/keybindings'
import { TITLE_ROW_HEIGHT_VAR, useModalLayer } from './modalStack'

/** How long the guard holds after each attention event — Firefox's `security.dialog_enable_delay` (ADR-0484). */
export const MODAL_GUARD_MS = 1000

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

const GuardContext = createContext(false)

/** `true` while the guard of the modal around the caller holds — for the look only; the guard itself is enforced at the modal boundary. */
export function useModalGuard(): boolean {
  return useContext(GuardContext)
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
  lightDismiss,
  onTopAgain,
  onAttention,
  initialFocus,
  boxRef,
  guard = false,
  children,
}: {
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
  /**
   * ADR-0518 · ADR-0531: for a picker that holds no unsaved input — closes it on a primary press outside the box. ★Never on a dialog★:
   * a dialog does not close on an outside press.
   */
  lightDismiss?: () => void
  /** This modal is on top again (a modal above it closed). */
  onTopAgain?: () => void
  /** With `guard`: called after each attention rearm (mount, window focus, page visible, on top again), for the caller to place the focus; not when `guard` itself turns on. */
  onAttention?: () => void
  /** What takes the focus when the modal mounts; absent = the dialog box. */
  initialFocus?: RefObject<HTMLElement | null>
  /** Takes the dialog box — the element that scrolls. */
  boxRef?: RefObject<HTMLDivElement | null>
  /** The input guard (head). */
  guard?: boolean
  children: ReactNode
}) {
  const overlay = useRef<HTMLDivElement>(null)
  const ownBox = useRef<HTMLDivElement>(null)
  const dialog = boxRef ?? ownBox
  // The last attention event (`performance.now()`); `null` = not committed yet, held. The mount is stamped at commit, so a slow commit
  //   does not eat into the first second.
  const stamp = useRef<number | null>(null)
  // Bumped on each arming; the release timer settles only the arming it was started for, so a late fire of an older one does not lift
  //   a newer hold.
  const [armed, setArmed] = useState(0)
  const [settled, setSettled] = useState(-1)
  const held = guard && settled !== armed
  const latest = useRef({ onAttention, guard })
  latest.current = { onAttention, guard }
  const holding = () => guard && (stamp.current === null || performance.now() - stamp.current < MODAL_GUARD_MS)
  const rearm = () => {
    if (!latest.current.guard) return
    stamp.current = performance.now()
    setArmed(n => n + 1)
    latest.current.onAttention?.()
  }

  useModalLayer(overlay, {
    box: () => dialog.current,
    onTopAgain: () => {
      onTopAgain?.()
      rearm()
    },
    onOutsidePress: lightDismiss,
  })
  useLayoutEffect(() => pauseKeybindings(), [])
  // Armed at commit, and again whenever `guard` turns on.
  useLayoutEffect(() => {
    if (!guard) return
    stamp.current = performance.now()
    setArmed(n => n + 1)
  }, [guard])
  useLayoutEffect(() => {
    ;(initialFocus?.current ?? dialog.current)?.focus()
    if (latest.current.guard) latest.current.onAttention?.()
  }, []) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!guard) return
    const visible = () => {
      if (document.visibilityState === 'visible') rearm()
    }
    window.addEventListener('focus', rearm)
    document.addEventListener('visibilitychange', visible)
    return () => {
      window.removeEventListener('focus', rearm)
      document.removeEventListener('visibilitychange', visible)
    }
  }, [guard]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!guard || stamp.current === null) return
    const arming = armed
    const timer = setTimeout(() => setSettled(arming), MODAL_GUARD_MS - (performance.now() - stamp.current))
    return () => clearTimeout(timer)
  }, [guard, armed])

  const keyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape' && holding()) {
      e.preventDefault()
      e.stopPropagation()
      return
    }
    onKeyDown?.(e)
    if (e.defaultPrevented) return
    if (e.key === 'Escape') {
      if (onEscape) {
        e.preventDefault()
        e.stopPropagation()
        onEscape()
      }
      return
    }
    if (e.key !== 'Tab') return
    const items = [...(dialog.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])].filter(tabbable)
    const first = items[0]
    const last = items[items.length - 1]
    // From the box itself (after a press on text) too — a Shift+Tab from it would leave the dialog.
    if (document.activeElement === (e.shiftKey ? first : last) || !items.includes(document.activeElement as HTMLElement)) {
      e.preventDefault()
      ;(e.shiftKey ? last : first)?.focus()
    }
  }
  return createPortal(
    <div
      ref={overlay}
      data-testid={testId}
      onMouseDown={e => e.stopPropagation()}
      onClick={e => e.stopPropagation()}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation()
      }}
      onPointerDown={e => e.stopPropagation()}
      onKeyDown={e => e.stopPropagation()}
      style={{
        position: 'fixed',
        top: TITLE_ROW_HEIGHT,
        right: 0,
        bottom: 0,
        left: 0,
        zIndex: 50,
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
      <div
        ref={dialog}
        role={role}
        aria-modal="true"
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        tabIndex={-1}
        onKeyDown={keyDown}
        // Capture phase: the press never reaches the button's own handler (head). Only this box's own buttons — a portal's click
        //   follows the React tree, so a modal rendered as a child of this one passes through here too.
        onClickCapture={e => {
          const button = (e.target as Element).closest('button')
          if (holding() && button !== null && dialog.current?.contains(button) === true) {
            e.preventDefault()
            e.stopPropagation()
          }
        }}
        style={{
          outline: 'none',
          ...(fill ? { width: '100%' } : {}),
          maxWidth,
          maxHeight: '100%',
          overflowY: 'auto',
          boxSizing: 'border-box',
          padding: 16,
          borderRadius: 6,
          border: 'var(--dialog-border-width) solid var(--elevated-border)',
          background: 'var(--surface-elevated)',
          boxShadow: 'var(--dialog-shadow)',
          color: 'var(--text)',
          overflowWrap: 'anywhere',
        }}
      >
        <GuardContext.Provider value={held}>{children}</GuardContext.Provider>
      </div>
    </div>,
    document.body,
  )
}
