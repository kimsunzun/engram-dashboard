// ADR-0468: the in-app approval popup — main window only (mounted by `AppLayout`), modal over main like the restore question. It shows
//   the one request whose `popup` flag the daemon set (at most one — the daemon paces it per kind on a clock shared with its OS dialog)
//   and "{n} more waiting" for the rest, which ① of any open PC connection tab lists at once. Nothing shows while no row carries the flag
//   — nor while the daemon connection is down (`peerStore.dropRequests`), when no answer could reach the daemon (a question answered
//   here before that stays until its reply — below).
// ★It answers as the OS dialog does★: the card and its buttons are the tab's (`RequestCard` in `peerUi.tsx`) in their dialog form; ✕
//   and Esc deny. There is no way to close it without an answer (the user's "X = deny").
// ADR-0484: ★it is a guarded modal★ (the shared `Modal` with `guard`) — for MODAL_GUARD_MS after the question appears, its window
//   comes to the front or becomes visible, or the modal above it closes, every button (✕ and the plain no included) and Esc do
//   nothing; then each works. No layout move holds it. Each of those attention events gives the focus to the dialog box itself, never
//   a button (the OS dialog never takes the foreground — `TDF_NO_SET_FOREGROUND`), so Enter and Space press nothing until the person
//   moves the focus; the first Tab from the box lands on the plain no. When the popup goes, the focus goes back where it was before
//   the first question, if that is still there and usable.
// ★It never raises, shows or restores the window★ (ADR-0410 decisions 2 · 3): it renders into whatever state main is in.
// ★Top layer★ (ADR-0429 · ADR-0431): the shared modal on this window's modal stack — the newest modal is on top, so a PC-tab dialog or
//   the restore question open before it goes inert beneath it. A press on the backdrop answers nothing (a stray click must not deny or
//   allow).
// An answer here or in ① consumes the request once at the daemon — the other place's late answer finds nothing.
// ★A refusal outlives its row★: the daemon consumes the request before applying it, so a push can take the row away before the reply.
//   The popup keeps the answered question up while its answer is on its way. A refused answer — or one answered `NOT_FOUND`, "no
//   longer waiting" — stays with its line whenever its row goes, before or after the reply: while the row is listed the answers are
//   on again; once it has gone they are off, and ✕ or Esc closes it without sending anything. A success closes it with the row, so a
//   success notice (moved fields, a new ID) goes with it. A row that left and is listed again (the daemon pushed the request again —
//   after a dropped connection, say) is a new dialog: the answer in flight or refused is dropped, and the guard starts over.
// ★Each answer has a token★, taken when the answer's lock group admits it (a press while one waits takes none): a reply settles only
//   the answer it belongs to, so the reply to an answer from before the dialog started over cannot end a newer one.
// ★No answer is not a refusal★ (`components/ui/daemonWait.tsx`): the no-answer line shows and the answers come back on while the
//   row is listed — a repeat to a question already answered is refused `NOT_FOUND`, said as "no longer waiting"; when the row goes,
//   the popup goes with it.
// ADR-0394

import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Modal } from '../../../components/ui/Modal'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { Btn, muted, NoticeLine, Outside, RequestCard, useHumanAct, type AnswerTag, type Done, type Notice } from './peerUi'

const NO_REQUESTS: PeerStateRequest[] = []

/**
 * The question this popup answered, from the admitted answer until its reply — kept after a refusal (head). `left` = its row went
 * away meanwhile; `failed` = the refusal's line, `null` while the answer is on its way.
 */
type Answered = { request: PeerStateRequest; token: number; failed: Notice | null; left: boolean }

export default function ApprovalPopup() {
  const requests = usePeerStore(s => s.state?.requests ?? NO_REQUESTS)
  const [answered, setAnswered] = useState<Answered | null>(null)
  const tokens = useRef(0)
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
  // Read in render, before the dialog's modal layer makes main inert and its focus moves to the box.
  if (open && returnTo.current === null) returnTo.current = document.activeElement
  useEffect(() => {
    if (open) return
    const el = returnTo.current
    returnTo.current = null
    // After the dialog's unmount, which lifted the modal stack's inert.
    if (el instanceof HTMLElement && el !== document.body && el.isConnected && el.closest('[inert]') === null) el.focus()
  }, [open])
  if (!shown) return null
  const answer = (request: PeerStateRequest): number => {
    tokens.current += 1
    setAnswered({ request, token: tokens.current, failed: null, left: false })
    return tokens.current
  }
  const settled = (token: number, done: Done) =>
    setAnswered(a => {
      if (a?.token !== token) return a
      return done.outcome === 'failed' || done.outcome === 'notFound' ? { ...a, failed: done.notice } : null
    })
  // A new question is a new dialog: the guard and the focus start again.
  return (
    <PopupDialog
      key={`${shown.request}#${generation}`}
      request={shown}
      gone={gone}
      failed={answered?.request.request === shown.request ? answered.failed : null}
      more={requests.filter(r => r.request !== shown.request).length}
      onAnswer={answer}
      onSettled={settled}
      onDismiss={() => setAnswered(null)}
    />
  )
}

function PopupDialog({
  request,
  gone,
  failed,
  more,
  onAnswer,
  onSettled,
  onDismiss,
}: {
  request: PeerStateRequest
  /** The row left after this popup answered it — only the outcome and ✕ (close) remain. */
  gone: boolean
  /** The refusal of this question's last answer — kept by the popup, so a dialog shown again still says it. */
  failed: Notice | null
  more: number
  /** An answer was admitted — returns its token. */
  onAnswer: (request: PeerStateRequest) => number
  onSettled: (token: number, done: Done) => void
  onDismiss: () => void
}) {
  // Re-rendered on a language switch, so the card's words follow it.
  useLanguage()
  // The answers and ✕ are one lock group.
  const wait = useDaemonWait()
  const { notices, act } = useHumanAct<'popup'>()
  const dialog = useRef<HTMLDivElement>(null)
  const titleId = useId()
  const descId = useId()

  const answer = (command: string, args: Record<string, unknown>, tag: AnswerTag) => {
    let token = 0
    void act('popup', 'answer', command, args, {
      wait,
      tag,
      noAnswer: 'pcLink.noAnswerAnswer',
      notFound: 'pcLink.noLongerWaiting',
      admitted: () => {
        token = onAnswer(request)
      },
    }).then(done => {
      if (done !== null) onSettled(token, done)
    })
  }
  const deny = () => {
    if (wait.waiting) return
    if (gone) onDismiss()
    else answer('peers.deny', { request: request.request }, 'no')
  }
  // The first Tab from the box lands on the plain no, a Shift+Tab on the button before it (wrapping); from a button the modal's trap
  //   takes over.
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'Tab' || e.target !== dialog.current) return
    const items = [...(dialog.current?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
    const plainNo = items.findIndex(b => b.hasAttribute('data-default-answer'))
    if (plainNo < 0) return
    e.preventDefault()
    items[e.shiftKey ? (plainNo + items.length - 1) % items.length : plainNo].focus()
  }

  return (
    <Modal
      testId="approval-popup-overlay"
      role="alertdialog"
      labelledBy={titleId}
      describedBy={descId}
      maxWidth={480}
      fill
      boxRef={dialog}
      guard
      onAttention={() => dialog.current?.focus()}
      onEscape={deny}
      onKeyDown={onKeyDown}
    >
      <div>
        <div style={{ display: 'flex', alignItems: 'flex-start', gap: 8 }}>
          <h2 id={titleId} style={{ flex: 1, fontSize: 13, margin: '0 0 4px' }}>
            <Outside>{request.title}</Outside>
          </h2>
          <Btn testId="approval-popup-close" ariaLabel={gone ? t('pcLink.close') : t('pcLink.popupClose')} off={wait.waiting} onClick={deny}>
            ✕
          </Btn>
        </div>
        <RequestCard
          request={request}
          held={false}
          wait={wait}
          off={gone}
          asDialog
          headingId={descId}
          answer={(_card, _verdict, command, args, tag) => answer(command, args, tag)}
        />
        <NoticeLine notice={failed ?? notices.popup} />
        {more > 0 && (
          <div data-testid="approval-popup-more" style={{ ...muted, marginTop: 8 }}>
            {t('pcLink.moreWaiting', { count: String(more) })}
          </div>
        )}
      </div>
    </Modal>
  )
}
