// Who asks to connect to this PC: PCs and phones, each kind in a section of its own at the top of the page. [Ignore] is here; what [Add] opens is the
//   page's (`AddPcDialog.tsx`, `AddPhoneDialog.tsx`).
// ★A phone's row never leads to the PC dialog★: a phone added as a PC gets mail rights only, and could then not be added as a phone (ADR-0552).

import { useLayoutEffect, useRef, useState, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { SendButton } from '../../../components/ui/SendButton'
import { SettingsGroup, SettingsRow } from '../../../components/ui/SettingsParts'
import { TimeText } from '../../../components/ui/TimeText'
import { t } from '../../../i18n'
import { useBlocked } from './pageBlock'
import { HOLD_MS, NoticeLine, noKeyRepeat, Outside, type Notice, type RunCommand } from './peerUi'
import { AnnouncedName, announcedLine, endOf, ID_COPY, sectionOf, useLostFocus } from './rowParts'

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
 * PCs or phones asking to connect — a section for each (ui-rules R31, R35), shown while it lists a row or holds the line of an [Ignore] that did not
 * work; one that did says nothing, and the section goes with its last row (ADR-0600 decision 5). The line that says why no PC can be added is there only
 * while the switch is off: a person turns that, so it may move the page (ui-rules R56), and a place kept for it would be a gap under this list only.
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
  /** Why the last [Ignore] did not work — below the rows, so it stays when its row has gone. */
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
  //   [Ignore] of the nearest row still listed — the first after it in the old order, else the nearest before. With the last row
  //   it goes to the first button that can be pressed in the section of the other kind that asks, else to this PC's [Copy].
  const lost = useRef<string | null>(null)
  // The rows' order as last shown — read when the focused row has gone, before this render's order replaces it.
  const shownOrder = useRef<string[]>([])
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
    if (gone === null) return
    lost.current = null
    const listed = new Set(shownOrder.current)
    const at = before.indexOf(gone)
    const heir = [...before.slice(at + 1), ...before.slice(0, Math.max(at, 0)).reverse()].find(id => listed.has(id))
    const next =
      heir !== undefined
        ? sectionOf(page, words.testId)?.querySelector<HTMLElement>(`[data-knock="${heir}"] [data-testid="${kind}-knock-ignore"]`)
        : (sectionOf(page, ASKING[kind === 'pc' ? 'phone' : 'pc'].testId)?.querySelector<HTMLElement>('button:not([aria-disabled="true"])') ??
          sectionOf(page, ID_COPY))
    next?.focus({ preventScroll: true })
  })
  if (rows.length === 0 && notice === undefined) return null
  const why = kind === 'pc' && rows.length > 0 && switchOff && !blocked && <div data-testid="pc-knocks-why">{t('pcLink.knocksOff')}</div>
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
 * group; why an ignore did not work shows below the rows (its row may have gone with a push), so the run outlives the row in the panel's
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
          <AskedAgo knock={k} />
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

/** When it last asked, with the ID end. */
function AskedAgo({ knock: k }: { knock: Knock }) {
  return (
    <TimeText type="elapsed" at={k.last_at_ms} length="long">
      {when => {
        const line = (end: string) => t('pcLink.knockLine', { when, end })
        return kindOf(k) === 'phone' ? line(endOf(k.id)) : announcedLine(k, line, () => t('pcLink.knockLineShort', { when }))
      }}
    </TimeText>
  )
}
