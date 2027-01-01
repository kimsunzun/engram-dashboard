// ADR-0468 · ADR-0586: the dialog in which a request is answered — the only place that asks one. Every window mounts it once and for good, modal over the
//   window like the restore question: main (`AppLayout`) whole, any other window (`PopoutPage`) for the question the person opens there (`openedOnly`), however
//   many PC connection pages it shows. It shows, one at a time:
//   - ★what came up by itself★ (main only): the one request whose `popup` flag the daemon set (at most one — the daemon paces it, `ask_user.rs`) and
//     "{n} more waiting" for the rest; a question put off, or one that waits for the end of a block, is neither (ADR-0549). There is no way to close it
//     without an answer (the user's "X = deny"): Esc is the plain no.
//   - ★the question of Engram the person opened★ from the PC connection page (`openedQuestion.ts`): also one put off, with a way out that answers nothing.
//     It goes before the flagged one, so main never has two dialogs. It is closed when no such question is listed any more.
//   While the daemon connection is down no question is asked (`peerStore.dropRequests`), since no answer could reach the daemon; one answered before that
//   stays with what came of the answer (below).
// ADR-0547: ★what came up by itself★ (the shared `Dialog` with `appearedByItself`) — every button (the plain no included) and Esc do
//   nothing for the first second the question can be read (on top, main on the screen), once per question; then each works on the first press.
//   The focus is on the dialog box itself, never a button (the OS dialog never takes the foreground — `TDF_NO_SET_FOREGROUND`), also when the
//   popup is on top again, so Enter and Space press nothing until the person moves the focus; the first Tab from the box lands on the
//   plain no. ★What the person opened★ has no such second and the focus on its way out; a question that takes its place there does have the second.
// ★It never raises, shows or restores the window★ (ADR-0410 decisions 2 · 3): it renders into whatever state main is in.
// ★Top layer★ (ADR-0429 · ADR-0431): the shared modal on this window's modal stack — the newest modal is on top, so a PC-tab dialog or
//   the restore question open before it goes inert beneath it. A press on the backdrop answers nothing (a stray click must not deny or
//   allow).
// An answer consumes the request once at the daemon — another window's late answer finds nothing.
// ★What came of an answer outlives its row★: the daemon consumes the request before applying it, so a push can take the row away before the reply.
//   The popup keeps the answered question up while its answer is on its way. ★Kept until [Close] or Esc, which send nothing★: an answer refused or not
//   answered in time whose row has gone — while the row is listed the answers are on again; and a success that
//   says something, moved fields or a new ID, which is said nowhere else. Any other success closes the dialog. A row that left and is listed again (the
//   daemon pushed the request again — after a dropped connection, say) is a new dialog: the answer before is dropped, and its first second is held again.
// ★A block of the page ends the asking★ (ADR-0586 decision 6): a refusal `blocked` and a request withdrawn for the block close the popup; the request waits
//   and comes up again once the block has ended.
// ★A question that changed meanwhile★ (`question_changed`) is a refusal with the new one in the same dialog: the answer named the asking on
//   screen, and the new `presentation` is a new question (`questionKey`), held for its first second.
// ★Each answer has a token★, taken when the answer's lock group admits it (a press while one waits takes none) and retired when the dialog closes or starts
//   over: a reply settles only the answer it belongs to, so a late one cannot touch a dialog opened, or an answer given, after it.
// ★No answer is not a refusal★ (`components/ui/daemonWait.tsx`): the daemon may have recorded it, and lists a request no more while it applies the yes. The
//   no-answer line says so; a reply after that never comes (`agentClient.peerCommand`). A repeat to a question already answered is refused `NOT_FOUND`, as is an
//   answer to one that is gone: the dialog says that the request is no longer waiting, and the state is read again.
// ADR-0394

import { useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { useDialogReturn } from '../../../components/ui/useDialogReturn'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { systemQuestion, useOpenedQuestion } from './openedQuestion'
import { askingOf, isBlocked, NoticeLine, plainNo, RequestBody, RequestButtons, RequestTitle, runHuman, type Done, type Given, type Notice } from './peerUi'
import { idCopyBeside } from './rowParts'

const NO_REQUESTS: PeerStateRequest[] = []

/**
 * The question this popup answered, from the admitted answer until the dialog closes or starts over (head).
 * `opened` = the person had opened it; `left` = its row went away meanwhile; `said` = the line of what came of it, `null` while the answer is on its
 * way; `done` = that is a success.
 */
type Answered = { request: PeerStateRequest; opened: boolean; token: number; said: Notice | null; done: boolean; left: boolean }

export default function ApprovalPopup({ openedOnly = false }: { openedOnly?: boolean }) {
  const requests = usePeerStore(s => s.state?.requests ?? NO_REQUESTS)
  const { opened, close } = useOpenedQuestion()
  const [answered, setAnswered] = useState<Answered | null>(null)
  const tokens = useRef(0)
  // Bumped when an answered row is listed again — part of the dialog's key, so that dialog starts over (head).
  const [generation, setGeneration] = useState(0)
  /** The asking whose answer the block refused: not shown again before the daemon has taken its flag back. */
  const [withheld, setWithheld] = useState<string | null>(null)
  const flagged = openedOnly ? undefined : requests.find(r => r.popup && r.put_off == null)
  if (withheld !== null && (flagged === undefined || askingOf(flagged) !== withheld)) setWithheld(null)
  // A question put off meanwhile — here or in another window — cannot be answered in the popup that came up by itself: as if its row had gone, only what
  //   came of the answer given here still shows.
  const row = answered === null ? undefined : requests.find(r => r.request === answered.request.request && (answered.opened || r.put_off == null))
  const listed = row !== undefined
  // Adjusted during render, so no frame shows the old dialog over a row listed again.
  if (answered !== null && !answered.done) {
    if (!listed && !answered.left) setAnswered({ ...answered, left: true })
    if (listed && answered.left) {
      tokens.current += 1
      setAnswered(null)
      setGeneration(g => g + 1)
    }
    // Withdrawn for a block (head).
    if (row?.waits_for_ready && answered.said !== null) setAnswered(null)
  }
  const over = answered !== null && (answered.done || !listed)
  const question = opened ? systemQuestion(requests) : undefined
  // Nothing left to ask, and no answer of it to show.
  const ended = opened && answered === null && question === undefined
  useLayoutEffect(() => {
    if (ended) close()
  }, [ended, close])
  // An answer given keeps its question up, also when the daemon has put another one forward meanwhile.
  const next = question ?? (flagged !== undefined && askingOf(flagged) !== withheld ? flagged : undefined)
  const shown = over ? answered.request : (row ?? next)
  const byPerson = answered?.opened ?? question !== undefined
  // The line that had the focus can go with the answer (ui-rules R44). Read before the dialog takes the focus.
  const asking = useRef({ on: false, heir: null as (() => HTMLElement | null) | null })
  if (asking.current.on !== (shown !== undefined)) {
    asking.current = { on: shown !== undefined, heir: shown === undefined ? asking.current.heir : idCopyBeside(document.activeElement) }
  }
  // Kept across questions: the focus goes back when the last one goes.
  useDialogReturn(shown !== undefined, { fallback: () => asking.current.heir?.() ?? null })
  if (!shown) return null
  const answer = (request: PeerStateRequest): number => {
    tokens.current += 1
    setAnswered({ request, opened: byPerson, token: tokens.current, said: null, done: false, left: false })
    return tokens.current
  }
  const leave = () => {
    tokens.current += 1
    setAnswered(null)
    close()
  }
  const settled = (token: number, request: PeerStateRequest, done: Done) => {
    // The dialog closed or started over since, or a newer answer was given.
    if (tokens.current !== token) return
    if (done.outcome === 'ok' && done.notice.kind === 'done') leave()
    else if (isBlocked(done.notice)) {
      setWithheld(askingOf(request))
      leave()
    } else setAnswered(a => (a?.token === token ? { ...a, said: done.notice, done: done.outcome === 'ok' } : a))
  }
  // A new question is a new dialog: the hold and the focus start again.
  return (
    <PopupDialog
      key={`${shown.request}#${generation}#${byPerson}`}
      request={shown}
      over={over}
      said={answered?.request.request === shown.request ? answered.said : null}
      more={requests.filter(r => r.request !== shown.request && r.put_off == null && !r.waits_for_ready).length}
      byPerson={byPerson}
      onAnswer={answer}
      onSettled={settled}
      onLeave={leave}
    />
  )
}

function PopupDialog({
  request,
  over,
  said,
  more,
  byPerson,
  onAnswer,
  onSettled,
  onLeave,
}: {
  request: PeerStateRequest
  /** Nothing is left to answer: the row left after this popup answered it, or the answer has something to say — only the outcome and [Close] remain. */
  over: boolean
  /** What came of this question's last answer — kept by the popup, so a dialog shown again still says it. */
  said: Notice | null
  more: number
  /** The person opened it (head). */
  byPerson: boolean
  /** An answer was admitted — returns its token. */
  onAnswer: (request: PeerStateRequest) => number
  onSettled: (token: number, request: PeerStateRequest, done: Done) => void
  /** Closes the dialog and answers nothing. */
  onLeave: () => void
}) {
  // Re-rendered on a language switch, so the question's words follow it.
  useLanguage()
  // ADR-0607 decision 6: in an open dialog the failure stays in the dialog.
  const wait = useDaemonWait({ saidBy: 'here' })
  const dialog = useRef<HTMLDivElement>(null)
  const wayBack = useRef<HTMLButtonElement>(null)
  const closing = over && !wait.waiting
  // The answers went, one of them maybe with the focus. On the box, so that a key still held presses nothing.
  useLayoutEffect(() => {
    const box = dialog.current
    if (closing && box !== null && !box.contains(document.activeElement) && box.closest('[inert]') === null) box.focus()
  }, [closing])

  const answer = ({ command, args, tag }: Given) => {
    let token = 0
    void runHuman(wait, 'answer', command, args, {
      tag,
      admitted: () => {
        token = onAnswer(request)
      },
    }).then(done => {
      if (done !== null) onSettled(token, request, done)
    })
  }
  const escape = () => {
    // A stray key must not hide the outcome.
    if (wait.waiting) return
    if (over || byPerson) onLeave()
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

  return (
    <Dialog
      testId="approval-popup-overlay"
      role="alertdialog"
      title={<RequestTitle request={request} />}
      // Room for the answers of Engram's own question in one row, in both languages.
      maxWidth={byPerson || request.kind === 'adopt' ? 520 : 440}
      boxRef={dialog}
      appearedByItself={!byPerson}
      initialFocus={wayBack}
      questionKey={askingOf(request)}
      onEscape={escape}
      onBack={escape}
      onKeyDown={onKeyDown}
      actions={
        closing ? (
          <Button testId="approval-popup-close" onClick={onLeave}>
            {t('pcLink.close')}
          </Button>
        ) : (
          <RequestButtons request={request} wait={wait} answer={answer} back={byPerson ? { ref: wayBack, onClose: onLeave } : undefined} />
        )
      }
    >
      {/* The question about the PC list shows every PC with its whole ID: it scrolls here, so the buttons stay in sight. */}
      <div style={{ maxHeight: 'max(120px, calc(100vh - 260px))', overflowY: 'auto' }}>
        <RequestBody request={request} />
      </div>
      {said !== null && <NoticeLine notice={said} />}
      {more > 0 && !byPerson && <p data-testid="approval-popup-more">{t('pcLink.moreWaiting', { count: String(more) })}</p>}
    </Dialog>
  )
}
