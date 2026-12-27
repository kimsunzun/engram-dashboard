// ADR-0468: the in-app approval popup — main window only (mounted by `AppLayout`), modal over main like the restore question. It shows
//   the one request whose `popup` flag the daemon set (at most one — the daemon paces it per kind on a clock shared with its OS dialog)
//   and "{n} more waiting" for the rest, which any open PC connection tab lists at once; a question put off ("Later") is neither (ADR-0549). Nothing shows while no row carries the flag
//   — nor while the daemon connection is down (`peerStore.dropRequests`), when no answer could reach the daemon (a question answered
//   here before that stays until its reply — below).
// ★It answers as the OS dialog does★: the question and its buttons are the tab's (`RequestBody`, `RequestButtons` in `peerUi.tsx`), the buttons
//   in their dialog form; Esc denies. There is no way to close it without an answer (the user's "X = deny").
// ADR-0547: ★it comes up by itself★ (the shared `Dialog` with `appearedByItself`) — every button (the plain no included) and Esc do
//   nothing for the first second the question can be read (on top, main on the screen), once per question; then each works on the first press.
//   The focus is on the dialog box itself, never a button (the OS dialog never takes the foreground — `TDF_NO_SET_FOREGROUND`), also when the
//   popup is on top again, so Enter and Space press nothing until the person moves the focus; the first Tab from the box lands on the
//   plain no. When the popup goes, the focus goes back where it was before the first question, if that is still there and usable.
// ★It never raises, shows or restores the window★ (ADR-0410 decisions 2 · 3): it renders into whatever state main is in.
// ★Top layer★ (ADR-0429 · ADR-0431): the shared modal on this window's modal stack — the newest modal is on top, so a PC-tab dialog or
//   the restore question open before it goes inert beneath it. A press on the backdrop answers nothing (a stray click must not deny or
//   allow).
// An answer here or in the tab consumes the request once at the daemon — the other place's late answer finds nothing.
// ★A refusal outlives its row★: the daemon consumes the request before applying it, so a push can take the row away before the reply.
//   The popup keeps the answered question up while its answer is on its way. A refused answer — or one answered `NOT_FOUND`, "no
//   longer waiting" — stays with its line whenever its row goes, before or after the reply: while the row is listed the answers are
//   on again; once it has gone [Close] takes their place, and that or Esc closes it without sending anything. A success closes it with the row, so a
//   success notice (moved fields, a new ID) goes with it. A row that left and is listed again (the daemon pushed the request again —
//   after a dropped connection, say) is a new dialog: the answer in flight or refused is dropped, and its first second is held again.
// ★A question that changed meanwhile★ (`question_changed`) is a refusal with the new one in the same dialog: the answer named the asking on
//   screen, and the new `presentation` is a new question (`questionKey`), held for its first second.
// ★Each answer has a token★, taken when the answer's lock group admits it (a press while one waits takes none): a reply settles only
//   the answer it belongs to, so the reply to an answer from before the dialog started over cannot end a newer one.
// ★No answer is not a refusal★ (`components/ui/daemonWait.tsx`): the no-answer line shows and the answers come back on while the
//   row is listed — a repeat to a question already answered is refused `NOT_FOUND`, said as "no longer waiting"; when the row goes,
//   the popup goes with it.
// ADR-0394

import { useEffect, useRef, useState, type KeyboardEvent } from 'react'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { mayTakeFocus } from '../../../components/ui/modalStack'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { askingOf, NoticeLine, plainNo, RequestBody, RequestButtons, RequestTitle, useHumanAct, type Done, type Given, type Notice } from './peerUi'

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
  // A question put off meanwhile — here or in another window — cannot be answered in the popup: as if its row had gone, only what came of the
  //   answer given here still shows.
  const row = answered === null ? undefined : requests.find(r => r.request === answered.request.request && r.put_off !== true)
  const listed = row !== undefined
  // Adjusted during render, so no frame shows the old dialog over a row listed again.
  if (answered !== null && !listed && !answered.left) setAnswered({ ...answered, left: true })
  if (answered !== null && listed && answered.left) {
    setAnswered(null)
    setGeneration(g => g + 1)
  }
  const gone = answered !== null && !listed
  // An answer on its way or refused keeps its question up, also when the daemon has put another one forward meanwhile.
  const shown = gone ? answered.request : (row ?? requests.find(r => r.popup && r.put_off !== true))
  // What had the focus before the first question — kept across questions, given back when the last one goes.
  const returnTo = useRef<Element | null>(null)
  const open = shown !== undefined
  // Read in render, before the dialog's modal layer makes main inert and its focus moves to the box.
  if (open && returnTo.current === null) returnTo.current = document.activeElement
  useEffect(() => {
    if (open) return
    const el = returnTo.current
    returnTo.current = null
    // After the dialog's unmount, which took it off the modal stack.
    if (mayTakeFocus(el)) el.focus()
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
  // A new question is a new dialog: the hold and the focus start again.
  return (
    <PopupDialog
      key={`${shown.request}#${generation}`}
      request={shown}
      gone={gone}
      failed={answered?.request.request === shown.request ? answered.failed : null}
      more={requests.filter(r => r.request !== shown.request && r.put_off !== true).length}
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
  /** The row left, or was put off, after this popup answered it — only the outcome and [Close] remain. */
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
  const wait = useDaemonWait()
  const { notices, act } = useHumanAct<'popup'>()
  const dialog = useRef<HTMLDivElement>(null)

  const answer = ({ command, args, tag }: Given) => {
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
    else answer(plainNo(request))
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

  const notice = failed ?? notices.popup
  return (
    <Dialog
      testId="approval-popup-overlay"
      role="alertdialog"
      title={<RequestTitle request={request} />}
      maxWidth={440}
      boxRef={dialog}
      appearedByItself
      questionKey={askingOf(request)}
      onEscape={deny}
      onBack={deny}
      onKeyDown={onKeyDown}
      actions={
        gone && !wait.waiting ? (
          <Button testId="approval-popup-close" onClick={onDismiss}>
            {t('pcLink.close')}
          </Button>
        ) : (
          <RequestButtons request={request} wait={wait} asDialog answer={answer} />
        )
      }
    >
      {/* A trusted list lists every PC with its whole ID: it scrolls here, so the buttons stay in sight. */}
      <div style={{ maxHeight: 'max(120px, calc(100vh - 260px))', overflowY: 'auto' }}>
        <RequestBody request={request} />
      </div>
      {notice && <NoticeLine notice={notice} />}
      {more > 0 && <p data-testid="approval-popup-more">{t('pcLink.moreWaiting', { count: String(more) })}</p>}
    </Dialog>
  )
}
