// Who asks to connect to this PC: one row that is always there, so the page does not move as PCs and phones come and go (ADR-0586 decision 9), and the
//   dialog its [Review…] opens, which lists them, PCs and phones apart. [Ignore] is here; [Add] closes the list and opens the page's own dialog
//   (`AddPcDialog.tsx`, `AddPhoneDialog.tsx`), so there is one dialog at a time.
// ★A phone's row never leads to the PC dialog★: a phone added as a PC gets mail rights only, and could then not be added as a phone (ADR-0552).
// ★What an [Ignore] came to is never lost★: it stands in the dialog, or under the row when that has closed meanwhile.

import { useLayoutEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { OneCellText } from '../../../components/ui/OneCellText'
import { SendButton } from '../../../components/ui/SendButton'
import { SettingsGroup, SettingsRow } from '../../../components/ui/SettingsParts'
import { useDialogReturn } from '../../../components/ui/useDialogReturn'
import { t } from '../../../i18n'
import { useBlocked } from './pageBlock'
import { DialogLine, HOLD_MS, NoticeLine, noKeyRepeat, Outside, type Notice, type RunCommand } from './peerUi'
import { ago, AnnouncedName, announcedLine, ASKING_REVIEW, endOf, useLostFocus } from './rowParts'

export type Knock = PeerState['knocks'][number]

/** What asks: its section, its words and its ignore. */
const ASKING = {
  pc: { title: 'pcLink.askingPcs', testId: 'pc-knocks', op: 'ignore', ignore: 'peers.ignore', noAnswer: 'pcLink.noAnswerIgnore', gone: 'pcLink.ignoreGone' },
  phone: { title: 'phones.title', testId: 'phone-knocks', op: 'phoneIgnore', ignore: 'phones.ignore', noAnswer: 'phones.noAnswerIgnore', gone: 'phones.gone' },
} as const

/** What the page calls this kind of knock; a daemon built before phones says no kind, and then it is a PC. */
export type AskingKind = keyof typeof ASKING
const kindOf = (knock: Knock): AskingKind => (knock.kind === 'phone' ? 'phone' : 'pc')

const KINDS = Object.keys(ASKING) as AskingKind[]

export interface AskingProps {
  state: PeerState
  /** Runs an [Ignore] of that kind and keeps what it came to in `notices`. */
  act: Record<AskingKind, RunCommand>
  /** What the last [Ignore] of each kind came to. */
  notices: Partial<Record<AskingKind, Notice>>
  /** Forgets both `notices`. */
  forget: () => void
  /** While the panel showing `notices` is mounted — a knock row's run outlives the row and the dialog ([`DaemonWaitOptions.shownWhile`]). */
  shownWhile: () => boolean
  /** "Connect with other PCs" is off: no PC can be added. */
  switchOff: boolean
  /** [Add] of a row, the list having closed: opens the step that lets it in. */
  onAdd: (knock: Knock) => void
}

export function AskingSection(props: AskingProps) {
  const { state, notices, forget, onAdd } = props
  const blocked = useBlocked()
  const [open, setOpen] = useState(false)
  const reviewButton = useRef<HTMLButtonElement>(null)
  useDialogReturn(open, { fallback: () => reviewButton.current })
  const phones = state.knocks.filter(knock => kindOf(knock) === 'phone').length
  const none = state.knocks.length === 0
  const change = (to: boolean) => {
    // A line that stands was read where it stood.
    forget()
    setOpen(to)
  }
  const said = open ? [] : KINDS.flatMap(kind => notices[kind] ?? [])
  return (
    <>
      <SettingsGroup
        aria-label={t('pcLink.asking')}
        testId="pc-asking"
        off={blocked}
        note={said.length > 0 && said.map((notice, i) => <NoticeLine key={i} notice={notice} />)}
      >
        <SettingsRow
          name={t('pcLink.asking')}
          description={
            <OneCellText
              testId="pc-asking-line"
              texts={{ none: t('pcLink.askingNone'), counts: t('pcLink.askingCounts', { pcs: String(state.knocks.length - phones), phones: String(phones) }) }}
              shown={none ? 'none' : 'counts'}
            />
          }
          control={
            <Button ref={reviewButton} testId={ASKING_REVIEW} disabled={none} onClick={() => change(true)}>
              {t('pcLink.askingReview')}
            </Button>
          }
        />
      </SettingsGroup>
      {open && (
        <AskingDialog
          {...props}
          onClose={() => change(false)}
          onAdd={knock => {
            change(false)
            onAdd(knock)
          }}
        />
      )}
    </>
  )
}

/** Those that ask, each kind in a section of its own while it has a row or its line; with none, the dialog says so until it is closed. */
function AskingDialog({ state, act, notices, shownWhile, switchOff, onAdd, onClose }: AskingProps & { onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  const closeButton = useRef<HTMLButtonElement>(null)
  const blocked = useBlocked()
  // A row that goes with the focus in it (ignored, evicted) hands the focus on instead of dropping it: to the [Ignore] of the nearest row still listed —
  //   the first after it in the old order, else the nearest before — else to [Close].
  const lost = useRef<string | null>(null)
  // The rows' order as last shown — read when the focused row has gone, before this render's order replaces it.
  const shownOrder = useRef<string[]>([])
  // ★A row keeps its place from the press of its [Ignore]★: the push that answers the ignore takes the
  //   row away, often before the reply, and the second click of a double click would ignore the next one.
  const [held, setHeld] = useState<{ knock: Knock; index: number }[]>([])
  const rowsOf = (kind: AskingKind) => {
    const knocks = state.knocks.filter(knock => kindOf(knock) === kind)
    const rows: { knock: Knock; gone: boolean }[] = knocks.map(knock => ({ knock, gone: false }))
    for (const place of held) {
      if (kindOf(place.knock) !== kind || knocks.some(k => k.id === place.knock.id)) continue
      rows.splice(Math.min(place.index, rows.length), 0, { knock: place.knock, gone: true })
    }
    return rows
  }
  const lists = KINDS.map(kind => ({ kind, rows: rowsOf(kind) }))
  const hold = (knock: Knock, index: number) => {
    const place = { knock, index }
    const pressedAt = Date.now()
    setHeld(places => [...places.filter(p => p.knock.id !== knock.id), place])
    return () => {
      const leave = () => setHeld(places => places.filter(p => p !== place))
      const rest = pressedAt + HOLD_MS - Date.now()
      if (rest > 0) setTimeout(leave, rest)
      else leave()
    }
  }
  useLayoutEffect(() => {
    const before = shownOrder.current
    shownOrder.current = lists.flatMap(({ rows }) => rows.map(row => row.knock.id))
    const gone = lost.current
    if (gone === null) return
    lost.current = null
    const listed = new Set(shownOrder.current)
    const at = before.indexOf(gone)
    const heir = [...before.slice(at + 1), ...before.slice(0, Math.max(at, 0)).reverse()].find(id => listed.has(id))
    const next = heir === undefined ? null : box.current?.querySelector<HTMLElement>(`[data-knock="${heir}"] [data-testid$="-knock-ignore"]`)
    ;(next ?? closeButton.current)?.focus()
  })
  const empty = lists.every(({ rows }) => rows.length === 0)
  const pcAsks = lists.some(({ kind, rows }) => kind === 'pc' && rows.length > 0)
  return (
    <Dialog
      testId="pc-asking-overlay"
      title={t('pcLink.asking')}
      maxWidth={520}
      boxRef={box}
      // A row may have gone with the focus while another dialog stood over this one.
      onTopAgain={() => {
        if (!box.current?.contains(document.activeElement)) closeButton.current?.focus()
      }}
      onEscape={onClose}
      onBack={onClose}
      actions={
        <Button ref={closeButton} testId="pc-asking-close" onClick={onClose}>
          {t('pcLink.close')}
        </Button>
      }
    >
      {/* The list scrolls here, so [Close] stays in sight. */}
      <div style={{ maxHeight: 'max(120px, calc(100vh - 220px))', overflowY: 'auto' }}>
        {lists.map(
          ({ kind, rows }) =>
            (rows.length > 0 || notices[kind] !== undefined) && (
              <SettingsGroup
                key={kind}
                title={t(ASKING[kind].title)}
                testId={ASKING[kind].testId}
                off={blocked}
                note={notices[kind] && <NoticeLine notice={notices[kind]} />}
              >
                {rows.map(({ knock: k, gone }, index) => (
                  <KnockRow
                    key={k.id}
                    knock={k}
                    gone={gone}
                    hold={() => hold(k, index)}
                    onFocusLost={() => (lost.current = k.id)}
                    addresses={state.nearby.find(n => n.id === k.id)?.addresses ?? []}
                    act={act[kind]}
                    shownWhile={shownWhile}
                    addOff={kind === 'pc' && switchOff}
                    onAdd={() => onAdd(k)}
                  />
                ))}
              </SettingsGroup>
            ),
        )}
        {empty && <p data-testid="pc-asking-none">{t('pcLink.askingNone')}</p>}
      </div>
      {pcAsks && switchOff && !blocked && <p data-testid="pc-asking-off">{t('pcLink.othersOff')}</p>}
      <DialogLine notice={undefined} />
    </Dialog>
  )
}

/**
 * A PC or a phone asking to connect. A PC shows its announced name and the addresses heard for the same ID on the same network — both
 * unauthenticated, so only with the ID end (ADR-0465 d4); a phone sends no name and gets one when it is added. [Add] and [Ignore] are one lock
 * group; the outcome shows below the rows (the row goes with the push that answers an ignore), so the run outlives the row in the panel's
 * wait scope.
 */
function KnockRow({
  knock: k,
  gone,
  hold,
  onFocusLost,
  addresses,
  act,
  shownWhile,
  addOff,
  onAdd,
}: {
  knock: Knock
  /** It has left the list and only keeps the place: nothing on it can be pressed. */
  gone: boolean
  /** Keeps the row's place until the returned call. */
  hold: () => () => void
  /** Called as the row goes with the focus inside it — before the browser drops that focus. */
  onFocusLost: () => void
  addresses: string[]
  act: RunCommand
  shownWhile: () => boolean
  addOff: boolean
  onAdd: () => void
}) {
  const kind = kindOf(k)
  const words = ASKING[kind]
  const wait = useDaemonWait({ shownWhile })
  const inRow = useLostFocus(onFocusLost)
  const when = ago(k.last_at_ms)
  const line = (end: string) => t('pcLink.knockLine', { when, end })
  return (
    <SettingsRow
      data-knock={k.id}
      name={
        <span ref={inRow}>
          {kind === 'phone' ? t('phones.phone') : <AnnouncedName name={k.name} id={k.id} />}
        </span>
      }
      description={
        <>
          {kind === 'phone' ? line(endOf(k.id)) : announcedLine(k, line, () => t('pcLink.knockLineShort', { when }))}
          {addresses.map(address => (
            <span key={address}>
              {' · '}
              <Outside mono>{address}</Outside>
            </span>
          ))}
        </>
      }
      control={
        <>
          <SendButton
            testId={`${kind}-knock-ignore`}
            wait={wait}
            tag="ignore"
            label={t('pcLink.ignore')}
            busyLabel={t('pcLink.ignoring')}
            disabled={gone}
            // The focus comes here from a row that has gone, maybe under an Enter still held.
            onKeyDown={noKeyRepeat}
            onClick={() => {
              let release = () => {}
              void act(
                words.op,
                words.ignore,
                { id: k.id },
                { wait, tag: 'ignore', noAnswer: words.noAnswer, notFound: words.gone, admitted: () => (release = hold()) },
              ).then(() => release())
            }}
          />
          <Button testId={`${kind}-knock-add`} disabled={gone || wait.waiting || addOff} onClick={onAdd}>
            {t('pcLink.add')}
          </Button>
        </>
      }
    />
  )
}
