// The PC connection tab's dialogs — the add and edit dialogs (`AddPcDialog.tsx`, `EditPcDialog.tsx`, opened by `PcDialogs.tsx`), the confirms (new ID key, remove a PC) — share this
//   modal. ★Each renders in the window's top layer★ through a portal to the document body, never inside the slot (ADR-0429), capped at
//   the window with its own scroll (ADR-0431).
// ★While one is open the rest of the window is inert★ through this window's modal stack (`components/ui/modalStack.ts`
//   `useModalLayer`): only the topmost modal applies inert — to the app and to the overlays of the modals beneath it (a confirm opened
//   from the edit dialog makes the edit dialog inert) — and when it closes the next one down applies it again; main's approval popup
//   (`ApprovalPopup.tsx`) registers on the same stack and, being the newest, is on top.
// ★The shortcut dispatcher is paused★ with a hold of the modal's own (`pauseKeybindings` — released on unmount), taken right after commit,
//   before paint, so no key in between reaches a shortcut beneath it. Tab stays inside the dialog box.
// ★A portal's events still bubble up the React tree★ to the slot's `LayoutLeaf` (its click focuses the slot, its right-click opens the
//   slot menu), so the overlay stops click, context menu, mouse, pointer and key events.
// ★A press on the backdrop has its mousedown default prevented★ — otherwise the browser moves the focus to the body after the dialog
//   gave it back to its opener; only a primary press calls `onBackdrop` (a right press would leave its contextmenu to land beneath the
//   closed overlay), and a modal without `onBackdrop` ignores the press. ★A press on the dialog's text keeps its default★, so text can
//   be selected (a full ID, a refusal): the dialog box takes the focus then (`tabIndex={-1}`), so the focus stays inside and Esc and
//   Tab still reach the box's key handler.
// ★A modal that is on top again★ because one above it closed (main's approval popup) is told so through `onTopAgain` — its held
//   buttons wait out the hold again, so the second click of a double-click on the closed modal does not land on them.
// ADR-0429 · ADR-0431

import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type Ref, type RefObject } from 'react'
import { createPortal } from 'react-dom'

import { pauseKeybindings } from '../../../commands/keybindings'
import { useModalLayer } from '../../../components/ui/modalStack'
import { t } from '../../../i18n'
import { Btn, MoveClockContext, muted, useGeometry, useHold, type MoveClock } from './peerUi'

/** What can take the focus inside a dialog — the Tab trap goes by it. */
const FOCUSABLE = 'button, input, textarea, select, a[href], [tabindex]:not([tabindex="-1"])'

export function PcModal({
  testId,
  role = 'dialog',
  labelledBy,
  describedBy,
  maxWidth = 380,
  fill,
  onBackdrop,
  onKeyDown,
  onTopAgain,
  boxRef,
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
  /** A primary press on the backdrop; absent = the press does nothing. */
  onBackdrop?: () => void
  /** Keys inside the dialog box, before the Tab trap. */
  onKeyDown?: (e: KeyboardEvent<HTMLDivElement>) => void
  /** This modal is on top again (the head). */
  onTopAgain?: () => void
  /** Takes the dialog box — the element that scrolls. */
  boxRef?: RefObject<HTMLDivElement | null>
  children: ReactNode
}) {
  const overlay = useRef<HTMLDivElement>(null)
  const ownBox = useRef<HTMLDivElement>(null)
  const dialog = boxRef ?? ownBox
  useModalLayer(overlay, onTopAgain)
  useLayoutEffect(() => pauseKeybindings(), [])
  const keyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    onKeyDown?.(e)
    if (e.defaultPrevented || e.key !== 'Tab') return
    const items = [...(dialog.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])]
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
      onMouseDown={e => {
        e.stopPropagation()
        if (!dialog.current?.contains(e.target as Node)) {
          e.preventDefault()
          if (e.button === 0) onBackdrop?.()
        }
      }}
      onClick={e => e.stopPropagation()}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation()
      }}
      onPointerDown={e => e.stopPropagation()}
      onKeyDown={e => e.stopPropagation()}
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 50,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: 16,
        boxSizing: 'border-box',
        background: 'rgba(0, 0, 0, 0.55)',
        fontFamily: 'var(--font-ui)',
        fontSize: 12,
      }}
    >
      <div
        ref={dialog}
        role={role}
        aria-modal="true"
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        tabIndex={-1}
        onKeyDown={keyDown}
        style={{
          outline: 'none',
          ...(fill ? { width: '100%' } : {}),
          maxWidth,
          maxHeight: '100%',
          overflowY: 'auto',
          boxSizing: 'border-box',
          padding: 16,
          borderRadius: 6,
          border: '1px solid var(--border)',
          background: 'var(--bg-secondary)',
          color: 'var(--text)',
          overflowWrap: 'anywhere',
        }}
      >
        {children}
      </div>
    </div>,
    document.body,
  )
}

/** The plain button of a dialog — the default answer of a confirm, the dismiss button of the others. */
export function PlainButton({
  onClick,
  children,
  off,
  testId,
  buttonRef,
}: {
  onClick: () => void
  children: ReactNode
  off?: boolean
  testId?: string
  buttonRef?: Ref<HTMLButtonElement>
}) {
  return (
    <button
      ref={buttonRef}
      type="button"
      aria-disabled={off || undefined}
      data-testid={testId}
      onClick={() => {
        if (!off) onClick()
      }}
      style={{
        background: 'var(--bg)',
        color: 'var(--text)',
        border: '1px solid var(--border)',
        borderStyle: off ? 'dashed' : 'solid',
        borderRadius: 4,
        padding: '1px 8px',
        fontSize: 12,
        cursor: off ? 'not-allowed' : 'pointer',
        opacity: off ? 0.45 : undefined,
      }}
    >
      {children}
    </button>
  )
}

/**
 * A confirm of an act that cannot be taken back (a new ID key, removing a PC). ★The default is Cancel★: it has the focus when the
 * dialog opens, and Enter cancels unless the focus is on the confirm button (then the button's own press acts); Esc and a press on
 * the backdrop cancel. The confirm button is held for HOLD_MS after the dialog appears (a double click on what opened it must not land
 * on it), after anything moves it (`useGeometry`, the window brought to the front included) and after it is on top again.
 */
export function ConfirmDialog({
  testId,
  title,
  line,
  confirmLabel,
  onCancel,
  onConfirm,
}: {
  /** Prefix of the test ids: `-overlay`, `-cancel`, `-confirm`. */
  testId: string
  title: ReactNode
  line?: ReactNode
  confirmLabel: string
  onCancel: () => void
  onConfirm: () => void
}) {
  const cancel = useRef<HTMLButtonElement>(null)
  const titleId = useId()
  const descId = useId()
  // Its own clock, stamped by what moves this dialog: its box resized or scrolled, the window resized, brought to the front or shown
  //   again (`useGeometry` — the click that brings the window forward must not land on the confirm button), and on top again.
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  const box = useRef<HTMLDivElement>(null)
  const scroller = useRef<HTMLDivElement>(null)
  const geometry = useGeometry(box, scroller, moveClock)
  const [onTop, setOnTop] = useState(0)
  const held = useHold(`open|${geometry}|${onTop}`, moveClock)
  useEffect(() => {
    cancel.current?.focus()
  }, [])
  return (
    <PcModal
      testId={`${testId}-overlay`}
      role="alertdialog"
      labelledBy={titleId}
      describedBy={line !== undefined ? descId : undefined}
      boxRef={scroller}
      onBackdrop={onCancel}
      onTopAgain={() => {
        moveClock.last = performance.now()
        setOnTop(n => n + 1)
      }}
      onKeyDown={e => {
        if (e.key === 'Escape' || (e.key === 'Enter' && (e.target as HTMLElement).dataset.testid !== `${testId}-confirm`)) {
          e.preventDefault()
          e.stopPropagation()
          onCancel()
        }
      }}
    >
      <div ref={box}>
        <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
          {title}
        </h2>
        {line !== undefined && (
          <p id={descId} style={{ margin: '0 0 12px' }}>
            {line}
          </p>
        )}
        <div style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 6 }}>
          <PlainButton buttonRef={cancel} testId={`${testId}-cancel`} onClick={onCancel}>
            {t('peers.cancel')}
          </PlainButton>
          <MoveClockContext.Provider value={moveClock}>
            <Btn guarded off={held} testId={`${testId}-confirm`} onClick={onConfirm}>
              <span style={{ color: 'var(--status-danger)' }}>{confirmLabel}</span>
            </Btn>
          </MoveClockContext.Provider>
        </div>
      </div>
    </PcModal>
  )
}

/** A labelled field of a dialog form: the label above its control and the lines that belong to it (hint, error) below. */
export function DialogField({ label, inputId, children }: { label: string; inputId: string; children: ReactNode }) {
  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 2, margin: '0 0 8px' }}>
      <label htmlFor={inputId} style={muted}>
        {label}
      </label>
      {children}
    </div>
  )
}
