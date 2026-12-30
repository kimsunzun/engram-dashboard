// Who asks to connect to this PC: PCs and phones, each kind in a section of its own at the top of the page. [Ignore] is here; what [Add] opens is the
//   page's (`AddPcDialog.tsx`, `AddPhoneDialog.tsx`).
// ★A phone's row never leads to the PC dialog★: a phone added as a PC gets mail rights only, and could then not be added as a phone (ADR-0552).

import { useLayoutEffect, useRef, useState, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { OneCellText } from '../../../components/ui/OneCellText'
import { SendButton } from '../../../components/ui/SendButton'
import { SettingsGroup, SettingsRow } from '../../../components/ui/SettingsParts'
import { t } from '../../../i18n'
import { useBlocked } from './pageBlock'
import { HOLD_MS, NoticeLine, noKeyRepeat, Outside, type Notice, type RunCommand } from './peerUi'
import { ago, AnnouncedName, announcedLine, endOf, sectionOf, useLostFocus } from './rowParts'

export type Knock = PeerState['knocks'][number]

/** What asks: its section, its words and its ignore. */
const ASKING = {
  pc: { title: 'pcLink.knocks', testId: 'pc-knocks', op: 'ignore', ignore: 'peers.ignore', noAnswer: 'pcLink.noAnswerIgnore', gone: 'pcLink.ignoreGone' },
  phone: { title: 'phones.asking', testId: 'phone-knocks', op: 'phoneIgnore', ignore: 'phones.ignore', noAnswer: 'phones.noAnswerIgnore', gone: 'phones.gone' },
} as const

/** What the page calls this kind of knock; a daemon built before phones says no kind, and then it is a PC. */
export type AskingKind = keyof typeof ASKING
const kindOf = (knock: Knock): AskingKind => (knock.kind === 'phone' ? 'phone' : 'pc')

/**
 * PCs or phones asking to connect — a section for each (ui-rules R31, R35), shown while it lists a row, holds its line or holds the focus: an
 * ignored row goes with the push, often before the answer brings the line, and the focus it held is handed to the section's heading, so the
 * section stays until the focus leaves it. The page is longer by its rows (ui-rules R56), never by the line that says why no PC can be added: that
 * one's place is there with the rows.
 */
export function KnocksSection({
  kind,
  state,
  page,
  act,
  notice,
  shownWhile,
  switchOff = false,
  onAdd,
}: {
  kind: AskingKind
  state: PeerState
  page: RefObject<HTMLElement | null>
  /** Runs an [Ignore] and keeps what it came to as `notice`. */
  act: RunCommand
  /** What the last [Ignore] came to — below the rows, so it stays when its row has gone. */
  notice: Notice | undefined
  /** While the panel showing `notice` is mounted — a knock row's run outlives the row ([`DaemonWaitOptions.shownWhile`]). */
  shownWhile: () => boolean
  /** For PCs: "Connect with other PCs" is off, so none can be added. */
  switchOff?: boolean
  /** [Add] of a row: opens the step that lets it in. */
  onAdd: (knock: Knock) => void
}) {
  const words = ASKING[kind]
  const blocked = useBlocked()
  const knocks = state.knocks.filter(knock => kindOf(knock) === kind)
  // A knock row that goes with the focus in it (ignored, added, evicted) hands the focus on instead of dropping it to the page: the
  //   [Ignore] of the nearest row still listed — the first after it in the old order, else the nearest before — else the section's
  //   first button, else its heading (focusable only until it loses the focus).
  const lost = useRef<string | null>(null)
  // The rows' order as last shown — read when the focused row has gone, before this render's order replaces it.
  const shownOrder = useRef<string[]>([])
  const [holdsFocus, setHoldsFocus] = useState(false)
  // ★A row keeps its place from the press of its [Ignore]★: the push that answers the ignore takes the
  //   row away, often before the reply, and the second click of a double click would ignore the next PC.
  const [held, setHeld] = useState<{ knock: Knock; index: number }[]>([])
  const rows: { knock: Knock; gone: boolean }[] = knocks.map(knock => ({ knock, gone: false }))
  for (const place of held) {
    if (!knocks.some(k => k.id === place.knock.id)) rows.splice(Math.min(place.index, rows.length), 0, { knock: place.knock, gone: true })
  }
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
    shownOrder.current = rows.map(row => row.knock.id)
    const gone = lost.current
    const box = sectionOf(page, words.testId)
    if (gone === null || box === null) return
    lost.current = null
    const listed = new Set(shownOrder.current)
    const at = before.indexOf(gone)
    const heir = [...before.slice(at + 1), ...before.slice(0, Math.max(at, 0)).reverse()].find(id => listed.has(id))
    const rowButton = heir === undefined ? null : box.querySelector<HTMLElement>(`[data-knock="${heir}"] [data-testid="${kind}-knock-ignore"]`)
    const next = rowButton ?? box.querySelector<HTMLElement>('button')
    const heading = box.querySelector<HTMLElement>('h3')
    if (next) next.focus({ preventScroll: true })
    else if (heading) {
      heading.tabIndex = -1
      heading.addEventListener('blur', () => heading.removeAttribute('tabindex'), { once: true })
      heading.focus({ preventScroll: true })
    }
  })
  if (rows.length === 0 && notice === undefined && !holdsFocus) return null
  const why = kind === 'pc' && rows.length > 0 && (
    <OneCellText testId="pc-knocks-why" texts={{ none: '', off: t('pcLink.knocksOff') }} shown={switchOff && !blocked ? 'off' : 'none'} />
  )
  return (
    <SettingsGroup
      title={t(words.title)}
      testId={words.testId}
      off={blocked}
      note={
        (why || notice) && (
          <>
            {why}
            {notice && <NoticeLine notice={notice} />}
          </>
        )
      }
      onFocus={() => setHoldsFocus(true)}
      onBlur={e => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHoldsFocus(false)
      }}
    >
      {rows.map(({ knock: k, gone }, index) => (
        <KnockRow
          key={k.id}
          knock={k}
          gone={gone}
          hold={() => hold(k, index)}
          onFocusLost={() => (lost.current = k.id)}
          // The first only, as in PCs nearby: one more, heard later, would add a line (ui-rules R56).
          address={state.nearby.find(n => n.id === k.id)?.addresses[0]}
          act={act}
          shownWhile={shownWhile}
          addOff={switchOff}
          onAdd={() => onAdd(k)}
        />
      ))}
    </SettingsGroup>
  )
}

/**
 * A PC or a phone asking to connect. A PC shows its announced name and an address heard for the same ID on the same network — both
 * unauthenticated, so only with the ID end (ADR-0465 d4); a phone sends no name and gets one when it is added. [Add] and [Ignore] are one lock
 * group; the outcome shows below the rows (the row goes with the push that answers an ignore), so the run outlives the row in the panel's
 * wait scope.
 */
function KnockRow({
  knock: k,
  gone,
  hold,
  onFocusLost,
  address,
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
  address: string | undefined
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
          {address !== undefined && (
            <>
              {' · '}
              <Outside mono>{address}</Outside>
            </>
          )}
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
          <Button kind="main" testId={`${kind}-knock-add`} disabled={gone || wait.waiting || addOff} onClick={onAdd}>
            {t('pcLink.add')}
          </Button>
        </>
      }
    />
  )
}
