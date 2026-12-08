// ADR-0468: the in-app approval popup — main window only (mounted by `AppLayout`), modal over main like the restore question. It shows
//   the one request whose `popup` flag the daemon set (at most one — the daemon paces it per kind on a clock shared with its OS dialog)
//   and "{n} more waiting" for the rest, which ① of any open PC connection tab lists at once. Nothing shows while no row carries the flag
//   — nor while the daemon connection is down (`peerStore.dropRequests`), when no answer could reach the daemon (a question answered
//   here before that stays until its reply — below).
// ★It answers as the OS dialog does★: the card and its buttons are the tab's (`RequestCard` in `peerUi.tsx`) in their dialog form —
//   every answer but the plain no waits out the hold (HOLD_MS after the question appears and after anything that moves the buttons,
//   checked again at click time); ✕ denies, and Esc once the person engaged (below). There is no way to close it without an answer (the
//   user's "X = deny").
// ★Keys typed for main answer nothing until the person engages★ (the OS dialog never takes the foreground —
//   `TDF_NO_SET_FOREGROUND`); known gaps held for the user (S37 TRD M3 note): a Tab typed for main more than HOLD_MS after the popup
//   appears engages it, and the click that brings main to the front can engage it. Each attention event — the
//   question appears, its window comes to the front or becomes visible, or the modal above it closes — gives the focus to the dialog box
//   itself (never a button) and re-arms "not engaged". Until the person engages — a pointer press inside the dialog, or Tab once HOLD_MS
//   has passed since the attention event — Enter, Space and Esc do nothing, after the hold too, and the focus stays on the box. Once
//   engaged, Tab moves among the buttons with the plain no first, Esc denies, and Enter / Space press the focused button. ✕ and the plain
//   no take a mouse press only HOLD_MS after each attention event (not after the layout moves). This narrows TRD M3 / ADR-0468 decision
//   2 ("✕ / Esc = Deny"): Esc denies only after engaging. When the popup goes, the focus goes back where it was, if that is still there
//   and usable.
// ★It never raises, shows or restores the window★ (ADR-0410 decisions 2 · 3): it renders into whatever state main is in.
// ★Top layer★ (ADR-0429 · ADR-0431): a portal to the document body on this window's modal stack (`useModalLayer`) — the newest modal is
//   on top, so a PC-tab dialog or the restore question open before it goes inert beneath it; capped at the window with its own scroll;
//   the shortcut dispatcher paused; Tab stays inside. A press on the backdrop answers nothing (a stray click must not deny or allow) and
//   its mousedown default is prevented, so the focus stays inside. A portal's events still bubble up the React tree, so the overlay
//   stops click, context menu, mouse, pointer and key events.
// An answer here or in ① consumes the request once at the daemon — the other place's late answer finds nothing.
// ★A refusal outlives its row★: the daemon consumes the request before applying it, so a push can take the row away before the reply.
//   The popup keeps the answered question up while its answer is on its way; if the answer then fails with the row gone, it stays with
//   the refusal and its buttons off, and ✕ (or Esc once engaged) closes it without sending anything. Only failures stay: a success
//   closes it with the row, so a success notice (moved fields, a new ID) goes with it. A row that left and is listed again (the daemon
//   pushed the request again — after a dropped connection, say) is a new dialog: the answer in flight or refused is dropped, and the
//   hold and "not engaged" start over. Known limit (raised to the user): a failed reply that comes before the push that removes the
//   row shows its refusal until that push, which then closes the popup with it.
// ADR-0394

import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type MutableRefObject } from 'react'
import { createPortal } from 'react-dom'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { pauseKeybindings } from '../../../commands/keybindings'
import { useModalLayer } from '../../../components/ui/modalStack'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { Btn, MoveClockContext, muted, NoticeLine, Outside, RequestCard, useGeometry, useHold, useHumanAct, type MoveClock } from './peerUi'

const NO_REQUESTS: PeerStateRequest[] = []
/** Keys that act on what has the focus — ignored until the person engages, and during the attention hold. */
const ACTING_KEYS = new Set(['Escape', 'Enter', ' '])

export default function ApprovalPopup() {
  const requests = usePeerStore(s => s.state?.requests ?? NO_REQUESTS)
  // The question this popup answered, from the answer until its reply — kept after a refusal that came with the row gone (head).
  //   `left` = its row went away meanwhile.
  const [answered, setAnswered] = useState<{ request: PeerStateRequest; left: boolean } | null>(null)
  // Bumped when an answered row is listed again — part of the dialog's key, so that dialog starts over (head).
  const [generation, setGeneration] = useState(0)
  const listed = answered !== null && requests.some(r => r.request === answered.request.request)
  // Adjusted during render, so no frame shows the old dialog over a row listed again.
  if (answered !== null && !listed && !answered.left) setAnswered({ ...answered, left: true })
  if (answered !== null && listed && answered.left) {
    setAnswered(null)
    setGeneration(g => g + 1)
  }
  const gone = answered !== null && !listed
  const shown = gone ? answered.request : requests.find(r => r.popup)
  // What had the focus before the first question — kept across questions, given back when the last one goes.
  const returnTo = useRef<Element | null>(null)
  const open = shown !== undefined
  useEffect(() => {
    if (open) return
    const el = returnTo.current
    returnTo.current = null
    // After the dialog's unmount, which lifted the modal stack's inert.
    if (el instanceof HTMLElement && el !== document.body && el.isConnected && el.closest('[inert]') === null) el.focus()
  }, [open])
  if (!shown) return null
  const settled = (request: PeerStateRequest, ok: boolean) => {
    const listedNow = usePeerStore.getState().state?.requests.some(r => r.request === request.request) === true
    setAnswered(a => (a?.request.request === request.request && (ok || listedNow) ? null : a))
  }
  // A new question is a new dialog: the hold and the focus rule start again.
  return (
    <PopupDialog
      key={`${shown.request}#${generation}`}
      request={shown}
      gone={gone}
      more={requests.filter(r => r.request !== shown.request).length}
      returnTo={returnTo}
      onAnswer={request => setAnswered({ request, left: false })}
      onSettled={settled}
      onDismiss={() => setAnswered(null)}
    />
  )
}

function PopupDialog({
  request,
  gone,
  more,
  returnTo,
  onAnswer,
  onSettled,
  onDismiss,
}: {
  request: PeerStateRequest
  /** The row left after this popup answered it — only the outcome and ✕ (close) remain. */
  gone: boolean
  more: number
  returnTo: MutableRefObject<Element | null>
  onAnswer: (request: PeerStateRequest) => void
  onSettled: (request: PeerStateRequest, ok: boolean) => void
  onDismiss: () => void
}) {
  const lang = useLanguage()
  const { busy, notices, act } = useHumanAct<'popup'>()
  const overlay = useRef<HTMLDivElement>(null)
  const dialog = useRef<HTMLDivElement>(null)
  const titleId = useId()
  const descId = useId()
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  // Bumped on each attention event (head) — restarts the holds, puts the focus on the box and re-arms "not engaged".
  const [attention, setAttention] = useState(0)
  const [engaged, setEngaged] = useState(false)
  const again = () => {
    setAttention(n => n + 1)
    setEngaged(false)
  }
  // Before the modal layer marks main inert — what has the focus there now.
  useLayoutEffect(() => {
    if (returnTo.current === null) returnTo.current = document.activeElement
  }, [returnTo])
  useModalLayer(overlay, again)
  // Stops right after commit, before paint — so no key in between reaches a shortcut beneath it.
  useLayoutEffect(() => pauseKeybindings(), [])
  const geometry = useGeometry(dialog, dialog, moveClock)
  const held = useHold(`${lang}|${geometry}|${attention}`, moveClock)
  // The attention events only — what holds ✕, the plain no and Tab (a layout move does not).
  const attentionHeld = useHold(String(attention))
  const keysOff = attentionHeld || !engaged

  useEffect(() => {
    const visible = () => {
      if (document.visibilityState === 'visible') again()
    }
    window.addEventListener('focus', again)
    document.addEventListener('visibilitychange', visible)
    return () => {
      window.removeEventListener('focus', again)
      document.removeEventListener('visibilitychange', visible)
    }
  }, [])
  // Each attention: the box itself, so no key typed for main lands on an answer.
  useLayoutEffect(() => {
    dialog.current?.focus()
  }, [attention])

  const answer = (command: string, args: Record<string, unknown>) => {
    onAnswer(request)
    void act('popup', command, args).then(done => onSettled(request, done.ok))
  }
  const deny = () => {
    if (busy) return
    if (gone) onDismiss()
    else answer('peers.deny', { request: request.request })
  }
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Tab') {
      e.preventDefault()
      e.stopPropagation()
      // A Tab typed for main right after the question appeared does not engage it.
      if (attentionHeld) return
      setEngaged(true)
      // The buttons from the plain no on, in page order, wrapping.
      const items = [...(dialog.current?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
      const start = Math.max(0, items.findIndex(b => b.hasAttribute('data-default-answer')))
      const order = [...items.slice(start), ...items.slice(0, start)]
      const at = order.indexOf(document.activeElement as HTMLButtonElement)
      const next = at < 0 ? (e.shiftKey ? order.length - 1 : 0) : (at + (e.shiftKey ? order.length - 1 : 1)) % order.length
      order[next]?.focus()
      return
    }
    if (keysOff && ACTING_KEYS.has(e.key)) {
      e.preventDefault()
      e.stopPropagation()
      return
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      deny()
    }
  }
  // A button acts on Space at key-up — stopped keys are stopped there too.
  const onKeyUp = (e: KeyboardEvent<HTMLDivElement>) => {
    if (keysOff && ACTING_KEYS.has(e.key)) {
      e.preventDefault()
      e.stopPropagation()
    }
  }

  return createPortal(
    <div
      ref={overlay}
      data-testid="approval-popup-overlay"
      onMouseDown={e => {
        e.stopPropagation()
        // No press answers here — only the buttons do; off a button the default (moving the focus to the body) is cancelled.
        if (!(e.target as Element).closest('button')) e.preventDefault()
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
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descId}
        tabIndex={-1}
        data-testid="approval-popup"
        data-engaged={engaged ? '' : undefined}
        // A pointer press inside the dialog engages it (head).
        onMouseDown={() => setEngaged(true)}
        onKeyDown={onKeyDown}
        onKeyUp={onKeyUp}
        style={{
          width: '100%',
          maxWidth: 480,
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
        <MoveClockContext.Provider value={moveClock}>
          <div>
            <div style={{ display: 'flex', alignItems: 'flex-start', gap: 8 }}>
              <h2 id={titleId} style={{ flex: 1, fontSize: 13, margin: '0 0 4px' }}>
                <Outside>{request.title}</Outside>
              </h2>
              <Btn
                testId="approval-popup-close"
                ariaLabel={gone ? t('pcLink.close') : t('pcLink.popupClose')}
                off={busy || attentionHeld}
                onClick={deny}
              >
                ✕
              </Btn>
            </div>
            <RequestCard
              request={request}
              held={held}
              busy={busy || gone}
              asDialog
              noOff={attentionHeld}
              headingId={descId}
              answer={(_card, _verdict, command, args) => answer(command, args)}
            />
            <NoticeLine notice={notices.popup} />
            {more > 0 && (
              <div data-testid="approval-popup-more" style={{ ...muted, marginTop: 8 }}>
                {t('pcLink.moreWaiting', { count: String(more) })}
              </div>
            )}
          </div>
        </MoveClockContext.Provider>
      </div>
    </div>,
    document.body,
  )
}
