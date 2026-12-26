// ADR-0463 · ADR-0506 · ADR-0512: the PC connection tab of the settings slot — top to bottom (settings-ui rule 9): the switch "Connect
//   with other PCs", This PC (state word, system questions, Name, ID, the new-ID-key action), Requests to confirm (only while something
//   waits or it holds a line), PCs that tried to connect (likewise, and while it holds the focus), Other PCs, PCs nearby, app
//   connection (coming soon, inert) and last the Connection methods card.
// ★It only shows the daemon's peer state and calls `peer.*`★ through the `humanOnly` commands of `commands/peerCommands.ts` run by
//   `runAsHuman` — every behaviour is the daemon's; an agent does the same through the daemon's own `peer.*`, where its trust changes
//   become requests.
// ★The state is `usePeerStore`'s★: this tab reads `peer.list` on mount and every `peers.*` action reads it again; the pushed state
//   arrives only while the shell subscribes (`daemon_client::peer_watch`).
// ★Where the waiting requests show★: agent requests in Requests to confirm (shown only while one waits, an answered placeholder stays or
//   it holds an answer's line); the system questions (no asking agent — accept the trusted list, adopt) as a warning line in This PC
//   (PRD R5b), kept the same way. A line kept there goes when an answer is sent, or when a request not listed before shows in that list
//   while the request the line is about is gone. Both lists answer like the popup (`peers.approve` / `peers.deny`); the `popup` row flag
//   is not read here. Approving a card is not blocked by the card's drafts: what it starts is the saved values its own text lists
//   (ADR-0394 d6).
// ★Mis-aimed clicks★ (rules in `peerUi.tsx`): the hold key counts the cards and placeholders of both lists, the UI language, the size
//   of the tab and its marked boxes, a scroll of the panel it scrolls in, the window events and this slot's place in the layout. Held:
//   the answer buttons, the switch in its turn-on direction and the card's [Save] while what it sends turns a method on (ADR-0463 d4:
//   an agent may only request these). Turning off is never held.
// ★Instant controls and one batched card★ (settings-ui rules 1 – 5, 10): the switch, the Name and every action act at once; only the
//   Connection methods card waits for its [Save]. Its drafts are this panel's own state and go when it unmounts.
// ★Waiting for the daemon★ (`docs/conventions/settings-ui-conventions.md` rule 6, `components/ui/daemonWait.tsx`): each of these is
//   one lock group, off only while its own send waits — a request's answers, a knock row's [Add] and [Ignore], the switch, the Name,
//   the card's [Discard] [Save], the new-ID-key confirm, each dialog, a PC's Remove ([`RemoveGuards`]). Nothing else on the page is
//   held by them. ★Every group joins the panel's one `WaitScope`★, owned by the wrapper above the panel (a hook in the provider's own
//   component would not join), and the panel registers that scope with its card under its slot id (`../leaveCheck.ts`) — what an
//   in-page leave reads.
// ★The new-ID-key confirm, a PC's remove confirm and the add / edit dialogs are modals in the window's top layer★ (ADR-0429 ·
//   ADR-0431 — `Modal.tsx`), one at a time (settings-ui rule 11); a confirm's default answer is Cancel and its confirm button waits out
//   the hold (the shared `components/ui/ConfirmDialog.tsx`). The tab opens the add and edit dialogs through `PcDialogHost` (`PcDialogs.tsx`).
// ★Style = variables only (theme-compliant)★ like the other slot contents.

import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type FocusEvent,
  type ReactNode,
  type RefObject,
} from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateNetwork } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateNetwork'
import type { PeerStatePc } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'
import { BusCommandError } from '../../../api/agentClient'
import { runAsHuman } from '../../../commands/registry'
import { ConfirmDialog } from '../../../components/ui/ConfirmDialog'
import { useDaemonWait, WaitLabel, WaitScope, WaitScopeProvider, WaitSpinner, type DaemonWait } from '../../../components/ui/daemonWait'
import { t } from '../../../i18n'
import { perLanguage } from '../../../i18n/intlLocale'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { register, type CardPatch, type SaveResult } from '../leaveCheck'
import type { SettingsPanelProps } from '../settingsTabs'
import { CARD_KEYS, isMethod, type CardKey, type Method } from './cardFields'
import { PcDialogHost, type PcDialogRequest } from './PcDialogs'
import { pcNameError } from './pcName'
import {
  Btn,
  CopyButton,
  groupId,
  heading,
  HOLD_MS,
  idEnd,
  input,
  merged,
  MoveClockContext,
  muted,
  NO_REGENERATE,
  NoticeLine,
  OnlineWord,
  Outside,
  peerCall,
  RequestList,
  row,
  section,
  Sentence,
  StateWord,
  useGeometry,
  useHold,
  useHumanAct,
  useRevealNew,
  useSlotPlace,
  type ActOn,
  type Done,
  type Ghost,
  type MoveClock,
  type Notice,
  type PeerOp,
} from './peerUi'

/** Where a notice shows — next to what was acted on. */
type Scope = 'switch' | 'requests' | 'system' | 'my' | 'key' | 'knocks'
type Act = (scope: Scope | null, op: PeerOp, id: string, args: Record<string, unknown> | undefined, on: ActOn) => Promise<Done | null>

/**
 * Calls `clear` when `requests` lists one the last render did not while the request the section's line is about (`about`) is no
 * longer listed — a line kept for a gone card does not stay under a new one, and a line for a card still answerable stays.
 */
function useClearOnNew(requests: PeerStateRequest[], about: () => string | undefined, clear: () => void): void {
  const listed = useRef<Set<string>>(new Set())
  const key = requests.map(r => r.request).join('|')
  // Before paint, so a line already set does not show under the new card (one that settles later still can — accepted).
  useLayoutEffect(() => {
    const fresh = requests.some(r => !listed.current.has(r.request))
    listed.current = new Set(requests.map(r => r.request))
    if (fresh && !listed.current.has(about() ?? '')) clear()
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
}

/** A question Engram raises about the peer state (accept the trusted list, adopt) — no asking agent. */
function isSystemQuestion(r: PeerStateRequest): boolean {
  return r.agent_id === null
}

// ADR-0373: in the locale of the UI language.
const relative = perLanguage(locale => new Intl.RelativeTimeFormat(locale, { numeric: 'auto' }))

/** How long ago `ms` (Unix milliseconds) was, in the UI language — a time ahead of this PC's clock reads as now. */
export function ago(ms: number, now: number = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000))
  if (s < 60) return relative().format(-s, 'second')
  if (s < 3600) return relative().format(-Math.floor(s / 60), 'minute')
  if (s < 86400) return relative().format(-Math.floor(s / 3600), 'hour')
  return relative().format(-Math.floor(s / 86400), 'day')
}

/** The nearest ancestor that scrolls this tab — the settings slot's panel; its scroll moves every button in the tab. */
function scrollParent(el: HTMLElement | null): HTMLElement | null {
  for (let p = el?.parentElement ?? null; p !== null; p = p.parentElement) {
    const style = getComputedStyle(p)
    if (/(auto|scroll)/.test(`${style.overflowY} ${style.overflow}`)) return p
  }
  return null
}

/**
 * The panel as the settings slot mounts it: the wait scope every lock group of the panel joins sits here, above the component that
 * holds their hooks — a hook in the component that renders the provider would not join it.
 */
export default function PcConnectionPanel(props: SettingsPanelProps) {
  const [scope] = useState(() => new WaitScope())
  return (
    <WaitScopeProvider scope={scope}>
      <PcConnectionTab {...props} scope={scope} />
    </WaitScopeProvider>
  )
}

function PcConnectionTab({ viewId, slotId, scope }: SettingsPanelProps & { scope: WaitScope }) {
  // Re-render on a language switch — every text here is made at render (ADR-0373).
  const lang = useLanguage()
  const state = usePeerStore(s => s.state)
  const readFailed = usePeerStore(s => s.readFailed)
  const { notices, setNotice, act } = useHumanAct<Scope>()
  const [cardGhosts, setCardGhosts] = useState<Ghost[]>([])
  const [systemGhosts, setSystemGhosts] = useState<Ghost[]>([])
  const [dialog, setDialog] = useState<PcDialogRequest | null>(null)
  const root = useRef<HTMLDivElement>(null)
  const scroller = useRef<HTMLElement | null>(null)
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  // Before `useGeometry`'s effect, which listens to the scroller's scroll.
  useLayoutEffect(() => {
    scroller.current = scrollParent(root.current)
  }, [])
  const geometry = useGeometry(root, scroller, moveClock)
  const place = useSlotPlace(viewId, slotId)
  const card = useMethodsCard(state?.network ?? null, act)
  // ADR-0512: the leave seam reads the card and the panel's open runs through this registration while the panel is mounted.
  const latestCard = useRef(card)
  latestCard.current = card
  useEffect(
    () =>
      register(slotId, {
        hasPendingEdits: () => latestCard.current.hasPending(),
        patch: () => latestCard.current.patch(),
        inFlight: () => scope.inFlight(),
        save: patch => latestCard.current.save(patch),
      }),
    [slotId, scope],
  )
  // A row's send outlives the row (a push can remove it first): its outcome is shown here while this panel is mounted.
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const panelMounted = useCallback(() => mounted.current, [])

  // The tab's own read: makes this PC's ID the first time (ADR-0389 d3) and fills a window that missed the pushed state.
  useEffect(() => {
    void usePeerStore.getState().read()
  }, [])

  const requests = state?.requests ?? []
  const cards = requests.filter(r => !isSystemQuestion(r))
  const system = requests.filter(isSystemQuestion)
  const shown = [...merged(cards, cardGhosts), ...merged(system, systemGhosts)].map(item =>
    'ghost' in item ? `~${item.ghost.id}` : item.request.request,
  )
  // The stale-read line comes and goes above every section, so it moves the guarded controls too.
  const held = useHold(`${lang}|${geometry}|${place}|${readFailed}|${shown.join(',')}`, moveClock)
  const requestsRef = useRef<HTMLElement>(null)
  useRevealNew(requestsRef, cards)
  // The request each section's line is about — set with the line by `RequestList`.
  const lineAbout = useRef<{ requests?: string; system?: string }>({})
  useClearOnNew(cards, () => lineAbout.current.requests, () => setNotice('requests', undefined))
  const systemRef = useRef<HTMLDivElement>(null)
  useRevealNew(systemRef, system)
  useClearOnNew(system, () => lineAbout.current.system, () => setNotice('system', undefined))

  const run = (op: PeerOp, id: string, args: Record<string, unknown>, on: ActOn) => act(null, op, id, args, on)

  return (
    <MoveClockContext.Provider value={moveClock}>
      <div
        ref={root}
        data-testid="settings-pc-connection"
        style={{ display: 'flex', flexDirection: 'column', color: 'var(--text)', fontSize: 12, overflowWrap: 'anywhere', maxWidth: 720 }}
      >
        {state === null ? (
          <div style={{ ...section, ...muted }}>{readFailed ? t('peers.readFailed') : t('peers.loading')}</div>
        ) : (
          <>
            {/* A failed read (the tab's own, or the one after an action) leaves the last state on screen — say it may be stale. */}
            {readFailed && (
              <div role="status" data-testid="pc-read-failed" style={{ ...section, ...muted }}>
                {t('pcLink.readFailedStale')}
              </div>
            )}
            <SwitchSection state={state} held={held} act={act} notice={notices.switch} />
            <Section title={t('pcLink.thisPc')} testId="pc-this">
              {state.state !== 'ready' && (
                <div role="alert" data-peers-geom="">
                  <StateWord word={state.state} />
                </div>
              )}
              {(system.length > 0 || systemGhosts.length > 0 || notices.system !== undefined) && (
                <div
                  ref={systemRef}
                  role="group"
                  aria-label={t('pcLink.systemQuestions')}
                  data-testid="pc-system-questions"
                  data-peers-geom=""
                  style={{ borderLeft: '3px solid var(--status-blocked)', paddingLeft: 8, margin: '4px 0' }}
                >
                  <RequestList
                    requests={system}
                    ghosts={systemGhosts}
                    setGhosts={setSystemGhosts}
                    held={held}
                    shownWhile={panelMounted}
                    run={run}
                    setNotice={(notice, request) => {
                      lineAbout.current.system = request
                      setNotice('system', notice)
                    }}
                  />
                  <NoticeLine notice={notices.system} />
                </div>
              )}
              {state.network !== null && <NameRow network={state.network} effective={state.name} act={act} />}
              <div style={row}>
                <span style={{ ...muted, minWidth: 48 }}>{t('pcLink.id')}</span>
                {state.id !== null ? (
                  <>
                    <span data-testid="pc-my-id">
                      <Outside mono>{groupId(state.id)}</Outside>
                    </span>
                    <CopyButton text={state.id} />
                  </>
                ) : (
                  <span style={muted}>{t('peers.stateNoIdentity')}</span>
                )}
              </div>
              <NoticeLine notice={notices.my} />
              {!NO_REGENERATE.has(state.state) && <NewKeyRow act={act} notice={notices.key} setNotice={setNotice} />}
            </Section>
            {/* Kept while its line is set: the card a failed answer belongs to may already be gone (the daemon consumes a request first). */}
            {(cards.length > 0 || cardGhosts.length > 0 || notices.requests !== undefined) && (
              <Section
                sectionRef={requestsRef}
                title={t('pcLink.requests')}
                testId="pc-requests"
                style={{ background: 'color-mix(in srgb, var(--status-blocked) 12%, transparent)' }}
              >
                <RequestList
                  requests={cards}
                  ghosts={cardGhosts}
                  setGhosts={setCardGhosts}
                  held={held}
                  shownWhile={panelMounted}
                  run={run}
                  setNotice={(notice, request) => {
                    lineAbout.current.requests = request
                    setNotice('requests', notice)
                  }}
                />
                <NoticeLine notice={notices.requests} />
              </Section>
            )}
            <KnocksSection state={state} act={act} notice={notices.knocks} shownWhile={panelMounted} openDialog={setDialog} />
            <OtherPcsSection state={state} openDialog={setDialog} />
            <NearbySection state={state} openDialog={setDialog} />
            <ComingSoonSection />
            {state.network !== null && <MethodsCard network={state.network} card={card} held={held} />}
            <PcDialogHost request={dialog} state={state} onClose={() => setDialog(null)} />
          </>
        )}
      </div>
    </MoveClockContext.Provider>
  )
}

type CardValue = boolean | string

/** A saved value as the daemon words it (`default` = n0's servers, the build's port). */
function savedOf(network: PeerStateNetwork, key: CardKey): CardValue {
  switch (key) {
    case 'relay':
      return network.relay
    case 'port':
      return network.port === null ? 'default' : String(network.port)
    case 'address_lookup':
      return network.address_lookup
    default:
      return network[key]
  }
}

/** A saved value as its field shows it — empty for `default`. */
function shownSaved(network: PeerStateNetwork, key: CardKey): CardValue {
  const saved = savedOf(network, key)
  return saved === 'default' ? '' : saved
}

/** A field's text as the daemon words it — empty = `default`. */
function word(text: string): string {
  return text.trim() === '' ? 'default' : text.trim()
}

function wordOf(value: CardValue): CardValue {
  return typeof value === 'boolean' ? value : word(value)
}

type Entries = Partial<Record<CardKey, CardValue>>

/** `entries` without the fields `drop` picks — the same object when it picks none. */
function without(entries: Entries, drop: (key: CardKey, value: CardValue) => boolean): Entries {
  const gone = CARD_KEYS.filter(key => entries[key] !== undefined && drop(key, entries[key]!))
  if (gone.length === 0) return entries
  const next = { ...entries }
  for (const key of gone) delete next[key]
  return next
}

interface MethodsCardState {
  /** The lock group of [Discard] [Save] — while it waits, the card's fields are read-only too. */
  wait: DaemonWait
  /** What a field shows: its draft, else the text the person has on screen in the focused field, else its saved value. */
  value(key: CardKey): CardValue
  set(key: CardKey, value: CardValue): void
  focus(key: CardKey): void
  blur(key: CardKey): void
  /** The fields holding a draft as of this render, in card order. */
  pendingKeys: CardKey[]
  /** A field holds a draft now — also before the render an update has scheduled. */
  hasPending(): boolean
  /** The drafts now as `peers.setNetwork` fields and values, in card order — exactly what [Save] sends. */
  patch(): CardPatch
  /** The drafts turn a method on — [Save] is held like the other turn-on controls. */
  turnsOn: boolean
  /** A refused or unanswered Save's line, while something is pending. */
  line: Notice | undefined
  discard(): void
  /** Sends `patch()`. */
  saveCard(): void
  /** The leave seam's save ([`Registration.save`]). */
  save(patch: CardPatch): Promise<SaveResult>
}

/**
 * ADR-0512: the Connection methods card's drafts — this panel's own state, gone when it unmounts. ★A field has a draft only while its
 * value, as the daemon words it, differs from the latest pushed saved value★: the person's edit back to it, or a push showing it, ends
 * the draft, also in the focused field — whose text then stays on screen while that field has focus and the pushed value words the
 * same, never pending and never sent (a trailing space, `default` typed for an empty value); a push with another value never changes or drops a draft, so [Save] sends it over that change. A
 * refused or unanswered Save keeps every draft and shows its line beside the buttons until the next Save, [Discard] or nothing pending.
 * ★The drafts are kept in a ref beside the state★, so the leave seam reads them as they are now: a successful Save ends the drafts it
 * sent inside its run, before the run settles in the panel's wait scope. No revision on `PeerState`: until the push carrying a change
 * arrives the card can briefly show the old value (accepted).
 */
function useMethodsCard(network: PeerStateNetwork | null, act: Act): MethodsCardState {
  const wait = useDaemonWait()
  const [entries, setEntries] = useState<Entries>({})
  const drafts = useRef(entries)
  const update = (change: (d: Entries) => Entries) => {
    const next = change(drafts.current)
    if (next === drafts.current) return
    drafts.current = next
    setEntries(next)
  }
  // The focused field's text while it holds no draft because it words the pushed value — only while that field has focus and the
  //   pushed value still words the same; a push with another value, a blur or the card going away (no settings known) clears it.
  const [screen, setScreen] = useState<{ key: CardKey; text: string } | null>(null)
  const [line, setLine] = useState<Notice | undefined>(undefined)
  const focused = useRef<CardKey | null>(null)
  // The leave seam's saves still open — resolved as not saved when the panel unmounts first.
  const openSaves = useRef(new Set<(result: SaveResult) => void>())
  useEffect(() => {
    const open = openSaves.current
    return () => {
      for (const resolve of open) resolve({ outcome: 'failed' })
      open.clear()
    }
  }, [])
  useEffect(() => {
    if (network === null) {
      // The card unmounts with its fields, without a blur.
      focused.current = null
      setScreen(null)
      return
    }
    const key = focused.current
    const typed = key === null ? undefined : drafts.current[key]
    update(d => without(d, (k, value) => wordOf(value) === savedOf(network, k)))
    if (key !== null && typeof typed === 'string' && word(typed) === savedOf(network, key)) setScreen({ key, text: typed })
    else setScreen(s => (s !== null && s.key === focused.current && word(s.text) === savedOf(network, s.key) ? s : null))
  }, [network]) // eslint-disable-line react-hooks/exhaustive-deps

  const pendingIn = (d: Entries, key: CardKey): CardValue | undefined => {
    const value = d[key]
    if (value === undefined || network === null) return undefined
    return wordOf(value) !== savedOf(network, key) ? wordOf(value) : undefined
  }
  const pendingNow = () => CARD_KEYS.filter(key => pendingIn(drafts.current, key) !== undefined)
  const patch = (): CardPatch => Object.fromEntries(pendingNow().map(key => [key, pendingIn(drafts.current, key)]))
  const pendingKeys = CARD_KEYS.filter(key => pendingIn(entries, key) !== undefined)
  const clean = pendingKeys.length === 0
  useEffect(() => {
    if (clean && line !== undefined) setLine(undefined)
  }, [clean, line])

  const send = async (fields: CardPatch): Promise<SaveResult> => {
    const done = await act(null, 'methods', 'peers.setNetwork', fields, {
      wait,
      noAnswer: 'pcLink.noAnswerMethods',
      admitted: () => setLine(undefined),
      ok: () => update(d => without(d, (key, value) => fields[key] !== undefined && wordOf(value) === fields[key])),
    })
    // Busy = this card's own Save is open: nothing was sent. A leave waits for that Save before it saves, so its prompt never lands here.
    if (done === null) return { outcome: 'failed' }
    if (done.outcome === 'ok') return { outcome: 'ok' }
    setLine(done.notice)
    if (done.outcome === 'noAnswer') return { outcome: 'noAnswer', label: 'pcLink.noAnswerMethods' }
    return done.notice.kind === 'failed' ? { outcome: 'failed', refusal: done.notice.refusal } : { outcome: 'failed' }
  }

  return {
    wait,
    value: key => entries[key] ?? (screen?.key === key ? screen.text : network === null ? '' : shownSaved(network, key)),
    set: (key, value) => {
      if (network === null || wait.waiting) return
      const draft = wordOf(value) !== savedOf(network, key)
      update(d => {
        if (!draft) return without(d, k => k === key)
        return { ...d, [key]: value }
      })
      setScreen(s => (typeof value === 'string' && !draft && value !== shownSaved(network, key) ? { key, text: value } : s?.key === key ? null : s))
    },
    focus: key => {
      focused.current = key
    },
    blur: key => {
      focused.current = null
      setScreen(s => (s?.key === key ? null : s))
    },
    pendingKeys,
    hasPending: () => pendingNow().length > 0,
    patch,
    turnsOn: pendingKeys.some(key => isMethod(key) && pendingIn(entries, key) === true),
    line: clean ? undefined : line,
    discard: () => {
      update(() => ({}))
      setScreen(null)
      setLine(undefined)
    },
    saveCard: () => void send(patch()),
    save: fields => {
      const live = Object.fromEntries(
        Object.entries(fields).filter(
          ([key]) => (CARD_KEYS as readonly string[]).includes(key) && pendingIn(drafts.current, key as CardKey) !== undefined,
        ),
      )
      if (Object.keys(live).length === 0) return Promise.resolve({ outcome: 'ok' })
      return new Promise(resolve => {
        openSaves.current.add(resolve)
        void send(live).then(result => {
          openSaves.current.delete(resolve)
          resolve(result)
        })
      })
    },
  }
}

/** ⑥ — app connection, coming soon: dimmed and inert (nothing in it takes focus or a click). */
function ComingSoonSection() {
  const titleId = useId()
  return (
    <section aria-labelledby={titleId} aria-disabled="true" inert data-testid="pc-app-connection" style={{ ...section, opacity: 0.5 }}>
      <h3 id={titleId} style={{ ...heading, display: 'flex', gap: 6, fontSize: 13 }}>
        <span>{t('pcLink.appConnection')}</span>
        <span style={muted}>{t('settings.comingSoon')}</span>
      </h3>
    </section>
  )
}

function Section({
  title,
  testId,
  children,
  sectionRef,
  style,
  actions,
  onFocus,
  onBlur,
}: {
  title: string
  testId: string
  children: ReactNode
  sectionRef?: RefObject<HTMLElement | null>
  style?: CSSProperties
  /** Buttons at the right of the heading. */
  actions?: ReactNode
  onFocus?: () => void
  onBlur?: (e: FocusEvent<HTMLElement>) => void
}) {
  const titleId = useId()
  return (
    <section
      ref={sectionRef}
      aria-labelledby={titleId}
      data-testid={testId}
      data-peers-geom=""
      style={{ ...section, ...style }}
      onFocus={onFocus}
      onBlur={onBlur}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 4 }}>
        <h3 id={titleId} style={{ ...heading, margin: 0, flex: 1, fontSize: 13 }}>
          {title}
        </h3>
        {actions}
      </div>
      {children}
    </section>
  )
}

/**
 * An on/off switch — `aria-disabled`, not `disabled`, so a focused switch that becomes unavailable keeps the focus. ★Turning it on is
 * held★ like an answer button: off while `held`, and a press within [`HOLD_MS`] of the last move ([`MoveClock`]) is refused at click
 * time; turning it off never is. The hold counts every move of the tab, the switch's own effects included: a notice line appearing
 * under it (an error, an outcome) re-holds it for HOLD_MS, so a second turn-on within that second is refused, dimmed.
 */
function Toggle({
  checked,
  labelledBy,
  describedBy,
  off,
  busy,
  held,
  testId,
  onChange,
}: {
  checked: boolean
  labelledBy: string
  describedBy?: string
  off?: boolean
  /** Its own send waits for the daemon — told apart from plain off in the accessibility tree. */
  busy?: boolean
  held: boolean
  testId: string
  onChange: (on: boolean) => void
}) {
  const clock = useContext(MoveClockContext)
  const unavailable = off || (!checked && held)
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
      aria-disabled={unavailable || undefined}
      aria-busy={busy || undefined}
      data-testid={testId}
      onClick={() => {
        if (unavailable) return
        if (!checked && performance.now() - clock.last < HOLD_MS) return
        onChange(!checked)
      }}
      style={{
        position: 'relative',
        flexShrink: 0,
        width: 28,
        height: 16,
        padding: 0,
        borderRadius: 8,
        border: '1px solid var(--border)',
        background: checked ? 'var(--accent)' : 'var(--bg-secondary)',
        cursor: unavailable ? 'default' : 'pointer',
        opacity: unavailable ? 0.45 : undefined,
      }}
    >
      <span
        aria-hidden="true"
        style={{ position: 'absolute', top: 1, left: checked ? 13 : 1, width: 12, height: 12, borderRadius: '50%', background: 'var(--text)' }}
      />
    </button>
  )
}

/** The master switch — instant, never blocked by the card's drafts (settings-ui rule 1). */
function SwitchSection({ state, held, act, notice }: { state: PeerState; held: boolean; act: Act; notice: Notice | undefined }) {
  const labelId = useId()
  const lineId = useId()
  const wait = useDaemonWait()
  return (
    <section aria-labelledby={labelId} data-testid="pc-switch-section" data-peers-geom="" style={section}>
      {state.network !== null && (
        <div style={row}>
          <Toggle
            checked={state.network.enabled}
            labelledBy={labelId}
            describedBy={lineId}
            off={wait.waiting}
            busy={wait.waiting}
            held={held}
            testId="pc-switch"
            onChange={on => void act('switch', 'networkSwitch', 'peers.setNetwork', { enabled: on }, { wait, noAnswer: 'pcLink.noAnswerSwitch' })}
          />
          <strong id={labelId} style={{ fontSize: 13 }}>
            {t('pcLink.switch')}
          </strong>
          {/* A switch's label does not change while it waits — the spinner beside it says so. */}
          {wait.showing && <WaitSpinner />}
        </div>
      )}
      <div id={lineId} style={muted}>
        {t('pcLink.switchLine')}
      </div>
      {state.endpoint === 'error' && state.endpoint_error !== null && (
        <div role="alert">
          <Sentence text={t('peers.endpointError', { error: '{error}' })} values={{ error: state.endpoint_error }} />
        </div>
      )}
      <NoticeLine notice={notice} />
    </section>
  )
}

/**
 * ADR-0512: this PC's name on the same network — the saved `lan_name` (empty = the computer name, `default` to the daemon), applied at
 * once (settings-ui rule 1), never a draft of the card. ★A commit needs typing since focus or since the last send★: Enter or blur then
 * sends `peers.setNetwork { lan_name }` alone when the field's word differs from the latest pushed word, else sends nothing and the
 * field follows pushes again. While focused with typed text, and while its send waits (read-only), pushes do not change the text. After
 * a refusal or no answer the typed text stays with its line until the person types again — after no answer also until a push shows its
 * word. On success the field follows pushes; until the push carrying the rename arrives it can briefly show the old name (accepted).
 * ★A name the daemon's name rule refuses (`pcName.ts`) is never sent★: its line shows while the field holds it, and Enter or a blur
 * sends nothing; a name the daemon still refuses shows its refusal.
 */
function NameRow({ network, effective, act }: { network: PeerStateNetwork; effective: string | null; act: Act }) {
  const inputId = useId()
  const hintId = useId()
  const lineId = useId()
  const errorId = useId()
  const wait = useDaemonWait()
  const saved = network.lan_name ?? 'default'
  // The person's text — `null` while the field follows pushes.
  const [text, setText] = useState<string | null>(null)
  const [kept, setKept] = useState<{ notice: Notice; noAnswer: boolean } | null>(null)
  const typed = useRef(false)
  useEffect(() => {
    if (kept?.noAnswer && text !== null && word(text) === saved) {
      setText(null)
      setKept(null)
    }
  }, [saved, kept]) // eslint-disable-line react-hooks/exhaustive-deps
  const commit = () => {
    if (!typed.current || text === null) return
    typed.current = false
    const name = word(text)
    if (name === saved) {
      setText(null)
      setKept(null)
      return
    }
    if (pcNameError(name) !== null) return
    void act(null, 'lanName', 'peers.setNetwork', { lan_name: name }, { wait, noAnswer: 'pcLink.noAnswerName', admitted: () => setKept(null) }).then(done => {
      if (done === null) return
      if (done.outcome === 'ok') {
        setText(null)
        setKept(null)
      } else {
        setKept({ notice: done.notice, noAnswer: done.outcome === 'noAnswer' })
      }
    })
  }
  const nameError = text !== null ? pcNameError(word(text)) : null
  const describedBy = [effective !== null ? hintId : null, nameError !== null ? errorId : null, kept !== null ? lineId : null]
    .filter(id => id !== null)
    .join(' ')
  return (
    <>
      <div style={row}>
        <label htmlFor={inputId} style={{ ...muted, minWidth: 48 }}>
          {t('pcLink.name')}
        </label>
        <input
          id={inputId}
          data-testid="pc-name"
          aria-describedby={describedBy === '' ? undefined : describedBy}
          aria-invalid={nameError !== null || (kept !== null && !kept.noAnswer) || undefined}
          readOnly={wait.waiting}
          style={{ ...input, flex: '0 1 220px' }}
          value={text ?? (saved === 'default' ? '' : saved)}
          placeholder={effective ?? ''}
          onFocus={() => {
            typed.current = false
          }}
          onChange={e => {
            if (wait.waiting) return
            typed.current = true
            setText(e.target.value)
            setKept(null)
          }}
          onBlur={commit}
          onKeyDown={e => {
            // An Enter that confirms IME composition (isComposing, keyCode 229 in WebView2) is not a commit — as `RichSlot`'s input.
            if (e.key === 'Enter' && !(e.nativeEvent.isComposing || e.keyCode === 229)) commit()
          }}
        />
      </div>
      {nameError !== null && (
        <div id={errorId} role="alert" data-testid="pc-name-error" style={{ color: 'var(--status-danger)', marginLeft: 54 }}>
          {t(nameError)}
        </div>
      )}
      {kept !== null && (
        <div id={lineId} data-testid="pc-name-line" style={{ marginLeft: 54 }}>
          <NoticeLine notice={kept.notice} />
        </div>
      )}
      {effective !== null && (
        <div id={hintId} style={{ ...muted, marginLeft: 54 }}>
          <Sentence text={t('pcLink.nameHint', { name: '{name}' })} values={{ name: effective }} />
        </div>
      )}
    </>
  )
}

/**
 * ③ — the listed PCs, each row with [Edit] and [Remove] (ADR-0518 d2). [Remove] opens one confirm from the page ([`RemoveConfirm`]); the
 * Remove itself runs on the PC's guard ([`RemoveGuards`]), so it outlives the confirm and the row. A Remove's outcome the confirm does
 * not show goes to the section's line, below the rows, since the row goes with any removal.
 */
function OtherPcsSection({ state, openDialog }: { state: PeerState; openDialog: (request: PcDialogRequest) => void }) {
  const up = state.endpoint === 'up'
  const [line, setLine] = useState<OthersLine | undefined>(undefined)
  // The PC whose remove confirm is open, named as its row showed it when [Remove] was pressed.
  const [asking, setAsking] = useState<{ id: string; name: string } | null>(null)
  const sectionRef = useRef<HTMLElement>(null)
  const wasAsking = useRef<string | null>(null)
  // A row went with the focus inside it (its [Remove] after a confirm closed, say): the focus goes to [Add PC], not to the body.
  const focusLost = useRef(false)
  useLayoutEffect(() => {
    if (!focusLost.current) return
    focusLost.current = false
    const add = sectionRef.current?.querySelector<HTMLElement>('[data-testid="pc-add"]')
    if (add && add.closest('[inert]') === null) add.focus()
  })
  // Back to the row's [Remove] once the confirm is gone and the window is no longer inert; with the row gone, to [Add PC] — WAI-ARIA
  //   APG dialog pattern: focus goes to the invoking element, or to one in the logical work flow when it no longer exists.
  useEffect(() => {
    const was = wasAsking.current
    wasAsking.current = asking?.id ?? null
    const box = sectionRef.current
    if (was === null || asking !== null || box === null) return
    const rowEl = [...box.querySelectorAll<HTMLElement>('[data-pc]')].find(el => el.dataset.pc === was)
    const back = rowEl?.querySelector<HTMLElement>('[data-testid="pc-remove"]') ?? box.querySelector<HTMLElement>('[data-testid="pc-add"]')
    back?.focus()
  }, [asking])
  const listed = state.pcs.map(pc => pc.id)
  const listedIds = new Set(listed)
  return (
    <Section
      title={t('pcLink.otherPcs')}
      testId="pc-others"
      sectionRef={sectionRef}
      actions={
        <Btn testId="pc-add" onClick={() => openDialog({ kind: 'add' })}>
          {t('pcLink.addPc')}
        </Btn>
      }
    >
      {!up && (
        <div data-testid="pc-turn-on-hint" style={muted}>
          {t('pcLink.turnOnHint')}
        </div>
      )}
      {state.pcs.length === 0 && <div style={muted}>{t('pcLink.noPcs')}</div>}
      {/* The open confirm's PC keeps its guard once no longer listed, so its [Remove] can be pressed again after no answer (`RemoveConfirm`). */}
      <RemoveGuards ids={asking === null ? listed : [...listed, asking.id]} showLine={setLine}>
        {removals => (
          <>
            {state.pcs.map(pc => {
              const guard = removals.guardOf(pc.id)
              return (
                <PcRow
                  key={pc.id}
                  pc={pc}
                  onEdit={() => openDialog({ kind: 'edit', id: pc.id })}
                  removeOff={guard === undefined || guard.wait.waiting}
                  onRemove={() => setAsking({ id: pc.id, name: pc.name })}
                  onFocusLost={() => (focusLost.current = true)}
                />
              )
            })}
            {asking !== null && (
              <RemoveConfirm
                key={asking.id}
                pc={asking}
                listed={listedIds.has(asking.id)}
                removals={removals}
                showLine={setLine}
                onClose={() => setAsking(null)}
              />
            )}
          </>
        )}
      </RemoveGuards>
      <div data-testid="pc-others-line">
        {line?.kind === 'removeNotSaved' ? (
          <div role="status" style={{ ...muted, marginTop: 4 }}>
            {t('pcLink.removeNotSaved')}
          </div>
        ) : (
          <NoticeLine notice={line} />
        )}
      </div>
    </Section>
  )
}

/**
 * The confirm of one PC's Remove, opened from its row — one dialog at a time (settings-ui rule 11). While it is open it shows the
 * Remove's outcome: removed (saved or not) or no longer listed closes it, the warnings going to the section's line; a refusal or no
 * answer shows in it with its buttons on again, so [Remove] can be pressed again (settings-ui rule 6 — T-222).
 * ★Once its PC has left the list it never acts on a listed entry again★ — `peers.remove` names only the ID, so it would remove an entry
 * added again meanwhile. It closes, sending nothing, when its PC is not listed and no Remove it sent may have removed it (none sent, or
 * the last one refused), and whenever the same ID is listed again after leaving; only a Remove waiting or unanswered keeps it open while
 * the PC is not listed (the T-222 retry). The line it shows as it closes goes to the section's line, and it does not come back.
 */
function RemoveConfirm({
  pc,
  listed,
  removals,
  showLine,
  onClose,
}: {
  pc: { id: string; name: string }
  /** Its PC is in the list. */
  listed: boolean
  removals: PcRemovals
  /** Sets the Other PCs section's line — where this confirm's line goes when it closes on its own. */
  showLine: (line: OthersLine) => void
  onClose: () => void
}) {
  const guard = removals.guardOf(pc.id)
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  // Set as the Remove is sent; a refusal removed nothing, so only no answer keeps it.
  const [mayHaveRemoved, setMayHaveRemoved] = useState(false)
  const close = useRef(onClose)
  close.current = onClose
  const { listen } = removals
  useEffect(
    () =>
      listen(pc.id, outcome => {
        if ('close' in outcome) {
          close.current()
          return
        }
        setNotice(outcome.notice)
        setMayHaveRemoved(outcome.noAnswer)
      }),
    [listen, pc.id],
  )
  // Sticky: its PC left the list while this confirm was open.
  const [left, setLeft] = useState(false)
  if (!listed && !left) setLeft(true)
  const stale = (!listed && !mayHaveRemoved) || (left && listed)
  const shown = useRef({ notice, showLine })
  shown.current = { notice, showLine }
  // Gone in the very commit that makes it stale; the panel forgets it before paint, and its line moves to the section's.
  useLayoutEffect(() => {
    if (!stale) return
    const { notice: line, showLine: show } = shown.current
    if (line !== undefined) show(line)
    close.current()
  }, [stale])
  // Placed before the row could open this confirm, and kept while it is open (`OtherPcsSection`).
  if (guard === undefined || stale) return null
  return (
    <ConfirmDialog
      testId="pc-remove"
      title={<Sentence text={t('pcLink.removeTitle', { name: '{name}' })} values={{ name: pc.name }} />}
      confirmLabel={t('peers.remove')}
      danger
      hold
      notice={notice && <NoticeLine notice={notice} />}
      onAnswer={answer => {
        if (answer !== 'confirm') {
          onClose()
          return
        }
        setNotice(undefined)
        setMayHaveRemoved(true)
        guard.remove()
      }}
      waiting={{ wait: guard.wait, busyLabel: t('pcLink.removing') }}
    />
  )
}

/** The Other PCs section's line — a Remove's outcome ([`RemoveGuards`]). */
type OthersLine = Notice | { kind: 'removeNotSaved' }

/** What a Remove of one PC came to, as the remove confirm open for that PC is told. */
type RemoveOutcome =
  /** Removed (saved or not) or no longer listed: the confirm closes — a warning shows in the Other PCs section. */
  | { close: true }
  /** Refused, or no answer in time: shown in the confirm, or in the Other PCs section line when the confirm closes itself. */
  | { notice: Notice; noAnswer: boolean }

/** The panel's Remove guard of one PC. */
interface RemoveGuard {
  /** Its lock group — waiting while a Remove of that PC is on its way. */
  wait: DaemonWait
  /** Sends `peers.remove --id` on it; nothing while it waits. */
  remove(): void
}

/** The panel's Remove guards, as the Other PCs rows and the remove confirm reach them. */
interface PcRemovals {
  /** The guard of a placed PC — `undefined` until [`RemoveGuards`] has placed it. */
  guardOf(id: string): RemoveGuard | undefined
  /** Makes `show` the receiver of that PC's Remove outcomes until the returned call — the remove confirm open for that PC. */
  listen(id: string, show: (outcome: RemoveOutcome) => void): () => void
}

/**
 * ★The panel's per-row Remove guards★: one lock group per PC, held here and not in the confirm, so a Remove outlives the confirm that
 * sent it and counts in the panel's wait scope. A guard is placed for every PC in `ids` and stays while its Remove waits — also after
 * the push that drops the row (`PeerStore::remove` drops the PC before it saves). ★Where the outcome shows★: in the remove confirm open
 * for that PC then (`listen`) — a refusal or no answer; removed (saved or not) or no longer listed (`NOT_FOUND`) closes it.
 * `showLine` gets every outcome while no confirm for that PC is open, and "not saved" / "no longer in the list" always; a send clears
 * it. Removed but not saved is not a failure (a leave waiting on it goes on), so it is also logged — the line goes with the panel such a
 * leave removes (`docs/conventions/failure-reporting-conventions.md` exception).
 */
function RemoveGuards({
  ids,
  showLine,
  children,
}: {
  /** The PCs to place a guard for. */
  ids: string[]
  showLine: (line: OthersLine | undefined) => void
  children: (removals: PcRemovals) => ReactNode
}) {
  const [waits, setWaits] = useState<ReadonlyMap<string, DaemonWait>>(() => new Map())
  const listeners = useRef(new Map<string, (outcome: RemoveOutcome) => void>())
  const line = useRef(showLine)
  line.current = showLine
  const publish = useCallback((id: string, wait: DaemonWait | null) => {
    setWaits(m => {
      const next = new Map(m)
      if (wait === null) next.delete(id)
      else next.set(id, wait)
      return next
    })
  }, [])
  const listen = useCallback((id: string, show: (outcome: RemoveOutcome) => void) => {
    listeners.current.set(id, show)
    return () => {
      if (listeners.current.get(id) === show) listeners.current.delete(id)
    }
  }, [])
  const removals = useMemo<PcRemovals>(() => {
    const send = (id: string, wait: DaemonWait) => {
      let saved = true
      let notFound = false
      void wait
        .run(
          async () => {
            line.current(undefined)
            try {
              const answer = await peerCall('remove', () => runAsHuman('peers.remove', { id }))
              saved = (answer as { saved?: unknown } | null)?.saved !== false
            } catch (e) {
              notFound = e instanceof BusCommandError && e.code === 'NOT_FOUND'
              throw e
            }
          },
          undefined,
          { noAnswerLabel: 'pcLink.noAnswerChange', notFoundLabel: 'pcLink.ignoreGone' },
        )
        .then(result => {
          if ('busy' in result) return
          const show = listeners.current.get(id)
          if ('ok' in result) {
            show?.({ close: true })
            if (!saved) {
              console.warn('[RemoveGuards] peers.remove: removed for this run, not saved:', JSON.stringify(id))
              line.current({ kind: 'removeNotSaved' })
            } else if (show === undefined) line.current({ kind: 'done' })
          } else if (notFound) {
            show?.({ close: true })
            line.current({ kind: 'line', key: 'pcLink.ignoreGone' })
          } else {
            const notice: Notice = 'noAnswer' in result ? { kind: 'line', key: 'pcLink.noAnswerChange' } : result.failed
            if (show) show({ notice, noAnswer: 'noAnswer' in result })
            else line.current(notice)
          }
        })
    }
    return {
      guardOf: id => {
        const wait = waits.get(id)
        return wait === undefined ? undefined : { wait, remove: () => send(id, wait) }
      },
      listen,
    }
  }, [waits, listen])
  const placed = new Set(ids)
  for (const [id, wait] of waits) if (wait.waiting) placed.add(id)
  return (
    <>
      {[...placed].map(id => (
        <RemoveGuard key={id} id={id} publish={publish} />
      ))}
      {children(removals)}
    </>
  )
}

/** One PC's Remove guard — renders nothing; hands its lock group to [`RemoveGuards`] whenever it changes. */
function RemoveGuard({ id, publish }: { id: string; publish: (id: string, wait: DaemonWait | null) => void }) {
  const wait = useDaemonWait()
  // The hook's object is new each render; it is handed on only when what it says changes.
  useLayoutEffect(() => publish(id, wait), [id, publish, wait.waiting, wait.showing, wait.tag, wait.run]) // eslint-disable-line react-hooks/exhaustive-deps
  useLayoutEffect(() => () => publish(id, null), [id, publish])
  return null
}

/** One state for a PC row: the approved words for connected, requested and disconnected, the existing words for the rest. */
function PcState({ pc }: { pc: PeerStatePc }) {
  switch (pc.online) {
    case 'online':
      return <>{t('pcLink.stateConnected')}</>
    case 'refused':
      return <>{t('pcLink.stateRequested')}</>
    case 'offline':
      return (
        <>
          {t('pcLink.stateDisconnected')}
          {pc.last_connected_ms !== null && ` · ${t('pcLink.lastConnected', { when: ago(pc.last_connected_ms) })}`}
        </>
      )
    default:
      return <OnlineWord word={pc.online} />
  }
}

function PcRow({
  pc,
  onEdit,
  removeOff,
  onRemove,
  onFocusLost,
}: {
  pc: PeerStatePc
  onEdit: () => void
  /** Off while a Remove of this PC waits ([`RemoveGuards`]). */
  removeOff: boolean
  onRemove: () => void
  /** Called as the row goes with the focus inside it — before the browser drops that focus. */
  onFocusLost: () => void
}) {
  const rowRef = useRef<HTMLDivElement>(null)
  const lost = useRef(onFocusLost)
  lost.current = onFocusLost
  // A layout cleanup runs while the row is still in the document, so the focus can still be seen inside it.
  useLayoutEffect(() => {
    const el = rowRef.current
    return () => {
      if (el?.contains(document.activeElement)) lost.current()
    }
  }, [])
  return (
    <div ref={rowRef} data-pc={pc.id} style={{ padding: '4px 0', borderTop: '1px solid var(--border)' }}>
      <div style={row}>
        <span style={{ flex: 1, minWidth: 0 }}>
          <strong>
            <Outside>{pc.name}</Outside>
          </strong>{' '}
          <span data-online={pc.online} style={muted}>
            <PcState pc={pc} />
          </span>
        </span>
        <Btn testId="pc-edit" ariaLabel={t('pcLink.editTitle', { name: pc.name })} onClick={onEdit}>
          {t('pcLink.edit')}
        </Btn>
        <Btn testId="pc-remove" ariaLabel={t('pcLink.removeLabel', { name: pc.name })} off={removeOff} onClick={onRemove}>
          <span style={{ color: 'var(--status-danger)' }}>{t('peers.remove')}</span>
        </Btn>
      </div>
      {pc.warning !== null && (
        <div role="alert">
          <Outside>{pc.warning}</Outside>
        </div>
      )}
    </div>
  )
}

/** A name (when announced) · the ID end — an unauthenticated name never shows without the ID end beside it. */
function NameAndEnd({ name, id }: { name: string | null; id: string }) {
  return (
    <>
      {name !== null && (
        <>
          <Outside>{name}</Outside>
          {' · '}
        </>
      )}
      <Outside mono>{idEnd(id)}</Outside>
    </>
  )
}

function NearbySection({ state, openDialog }: { state: PeerState; openDialog: (request: PcDialogRequest) => void }) {
  const lan = state.network?.lan === true
  return (
    <Section title={t('pcLink.nearby')} testId="pc-nearby">
      {!lan ? (
        <div style={muted}>{t('pcLink.nearbyOff')}</div>
      ) : state.nearby.length === 0 ? (
        <div style={muted}>{t('pcLink.nearbyNone')}</div>
      ) : (
        state.nearby.map(n => (
          <div key={n.id} data-nearby={n.id} style={row}>
            <span style={{ flex: 1, minWidth: 0 }}>
              <NameAndEnd name={n.name} id={n.id} />
              {n.addresses.length > 0 && (
                <span style={muted}>
                  {' · '}
                  <Outside mono>{n.addresses[0]}</Outside>
                </span>
              )}
            </span>
            <Btn testId="pc-nearby-add" onClick={() => openDialog({ kind: 'add', prefill: { id: n.id, name: n.name } })}>
              {t('pcLink.add')}
            </Btn>
          </div>
        ))
      )}
    </Section>
  )
}

/**
 * PCs that tried to connect — its own section (settings-ui rule 9: it asks for the person's action), shown while it lists a row, holds
 * its line or holds the focus: an ignored row goes with the push, often before the answer brings the line, and the focus it held is
 * handed to the section's heading, so the section stays until the focus leaves it.
 */
function KnocksSection({
  state,
  act,
  notice,
  shownWhile,
  openDialog,
}: {
  state: PeerState
  act: Act
  /** What the last [Ignore] came to — below the rows, so it stays when its row has gone. */
  notice: Notice | undefined
  /** While the panel showing `notice` is mounted — a knock row's run outlives the row ([`DaemonWaitOptions.shownWhile`]). */
  shownWhile: () => boolean
  openDialog: (request: PcDialogRequest) => void
}) {
  // A knock row that goes with the focus in it (ignored, added, evicted) hands the focus on instead of dropping it to the page: the
  //   [Ignore] of the nearest row still listed — the first after it in the old order, else the nearest before — else the section's
  //   first button, else its heading (focusable only until it loses the focus).
  const sectionRef = useRef<HTMLElement>(null)
  const lost = useRef<string | null>(null)
  // The rows' order as last shown — read when the focused row has gone, before this render's order replaces it.
  const shownOrder = useRef<string[]>([])
  const [holdsFocus, setHoldsFocus] = useState(false)
  useLayoutEffect(() => {
    const before = shownOrder.current
    shownOrder.current = state.knocks.map(k => k.id)
    const gone = lost.current
    const box = sectionRef.current
    if (gone === null || box === null) return
    lost.current = null
    const listed = new Set(shownOrder.current)
    const at = before.indexOf(gone)
    const heir = [...before.slice(at + 1), ...before.slice(0, Math.max(at, 0)).reverse()].find(id => listed.has(id))
    const rowButton = heir === undefined ? null : box.querySelector<HTMLElement>(`[data-knock="${heir}"] [data-testid="pc-knock-ignore"]`)
    const next = rowButton ?? box.querySelector<HTMLElement>('button')
    const heading = box.querySelector<HTMLElement>('h3')
    if (next) next.focus()
    else if (heading) {
      heading.tabIndex = -1
      heading.addEventListener('blur', () => heading.removeAttribute('tabindex'), { once: true })
      heading.focus()
    }
  })
  if (state.knocks.length === 0 && notice === undefined && !holdsFocus) return null
  return (
    <Section
      title={t('pcLink.knocks')}
      testId="pc-knocks"
      sectionRef={sectionRef}
      onFocus={() => setHoldsFocus(true)}
      onBlur={e => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHoldsFocus(false)
      }}
    >
      {state.knocks.map(k => (
        <KnockRow
          key={k.id}
          knock={k}
          onFocusLost={() => (lost.current = k.id)}
          addresses={state.nearby.find(n => n.id === k.id)?.addresses ?? []}
          act={act}
          shownWhile={shownWhile}
          openDialog={openDialog}
        />
      ))}
      <NoticeLine notice={notice} />
    </Section>
  )
}

/**
 * A PC that tried to connect: its announced name and the addresses heard for the same ID on the same network — both unauthenticated, so
 * shown only beside the ID end (ADR-0465 d4). [Add] prefills the add dialog with the ID and the name as its editable label, never an
 * address. Its [Add] and [Ignore] are one lock group; the outcome shows below the rows (the row goes with the push that answers an
 * ignore), so the run outlives the row in the panel's wait scope.
 */
function KnockRow({
  knock: k,
  onFocusLost,
  addresses,
  act,
  shownWhile,
  openDialog,
}: {
  knock: PeerState['knocks'][number]
  /** Called as the row goes with the focus inside it — before the browser drops that focus. */
  onFocusLost: () => void
  addresses: string[]
  act: Act
  shownWhile: () => boolean
  openDialog: (request: PcDialogRequest) => void
}) {
  const wait = useDaemonWait({ shownWhile })
  const rowRef = useRef<HTMLDivElement>(null)
  const lost = useRef(onFocusLost)
  lost.current = onFocusLost
  // A layout cleanup runs while the row is still in the document, so the focus can still be seen inside it.
  useLayoutEffect(() => {
    const el = rowRef.current
    return () => {
      if (el?.contains(document.activeElement)) lost.current()
    }
  }, [])
  return (
    <div ref={rowRef} data-knock={k.id} style={row}>
      <span style={{ flex: 1, minWidth: 0 }}>
        <NameAndEnd name={k.name} id={k.id} />
        <span style={muted}>
          {addresses.map(address => (
            <span key={address}>
              {' · '}
              <Outside mono>{address}</Outside>
            </span>
          ))}
          {' · '}
          {t('peers.knockCount', { count: String(k.count) })}
          {' · '}
          {t('pcLink.knockLast', { when: ago(k.last_at_ms) })}
        </span>
      </span>
      <Btn testId="pc-knock-add" off={wait.waiting} onClick={() => openDialog({ kind: 'add', prefill: { id: k.id, name: k.name } })}>
        {t('pcLink.add')}
      </Btn>
      <Btn
        testId="pc-knock-ignore"
        off={wait.waiting}
        onClick={() =>
          void act('knocks', 'ignore', 'peers.ignore', { id: k.id }, { wait, noAnswer: 'pcLink.noAnswerIgnore', notFound: 'pcLink.ignoreGone' })
        }
      >
        <WaitLabel wait={wait} label={t('pcLink.ignore')} busyLabel={t('pcLink.ignoring')} />
      </Btn>
    </div>
  )
}

/** One connection method: its checkbox, its name, its value in the row, and its description always shown below (settings-ui rule 8). */
function MethodRow({
  method,
  checked,
  title,
  description,
  readOnly,
  onChange,
  children,
}: {
  method: 'lan' | 'relay' | 'direct' | 'lookup'
  checked: boolean
  title: string
  description: string
  /** Its card's Save waits — a click or Space changes nothing. */
  readOnly: boolean
  onChange: (on: boolean) => void
  children?: ReactNode
}) {
  const boxId = useId()
  const descId = useId()
  return (
    <div data-method={method} style={{ padding: '4px 0' }}>
      <div style={row}>
        <input
          type="checkbox"
          id={boxId}
          data-testid={`pc-method-${method}`}
          checked={checked}
          aria-describedby={descId}
          aria-readonly={readOnly || undefined}
          onChange={e => onChange(e.target.checked)}
        />
        <label htmlFor={boxId}>{title}</label>
        {children}
      </div>
      <div id={descId} data-testid={`pc-method-${method}-description`} style={{ ...muted, marginLeft: 22 }}>
        {description}
      </div>
    </div>
  )
}

/**
 * ADR-0512: the Connection methods card (settings-ui rules 2 – 5) — the four methods as checkboxes and their values, sent together by
 * its [Save] (one `peers.setNetwork`, so one restart at most) or dropped by [Discard]; both always shown, on only while a draft is
 * pending ([`useMethodsCard`]). A method switched off keeps its value (ADR-0463 d2), so the values stay editable whatever the boxes say.
 */
function MethodsCard({ network, card, held }: { network: PeerStateNetwork; card: MethodsCardState; held: boolean }) {
  const titleId = useId()
  const waiting = card.wait.waiting
  const pending = card.pendingKeys.length > 0
  // The port sits where `{n}` is in "Port {n}", so the words keep each language's order.
  const [portBefore, portAfter] = t('pcLink.port', { n: '\0' }).split('\0')
  const method = (key: Method) => ({
    checked: card.value(key) === true,
    readOnly: waiting,
    onChange: (on: boolean) => card.set(key, on),
  })
  const field = (key: CardKey) => ({
    value: String(card.value(key)),
    readOnly: waiting,
    onFocus: () => card.focus(key),
    onBlur: () => card.blur(key),
    onChange: (e: { target: { value: string } }) => card.set(key, e.target.value),
  })
  const urlInput = (label: string, key: CardKey, testId: string) => (
    <input aria-label={label} data-testid={testId} style={{ ...input, flex: '0 1 260px' }} placeholder={t('pcLink.helperDefault')} {...field(key)} />
  )
  return (
    <section
      aria-labelledby={titleId}
      data-testid="pc-methods"
      data-peers-geom=""
      style={{ margin: '8px 10px', padding: '8px 10px', border: '1px solid var(--border)', borderRadius: 6 }}
    >
      <h3 id={titleId} style={{ ...heading, margin: 0, fontSize: 13 }}>
        {t('pcLink.methods')}
      </h3>
      <div style={{ ...muted, marginBottom: 4 }}>{t('pcLink.methodsSubtitle')}</div>
      <MethodRow method="lan" title={t('pcLink.methodLan')} description={t('pcLink.descLan')} {...method('lan')} />
      <MethodRow method="relay" title={t('pcLink.methodRelay')} description={t('pcLink.descRelay')} {...method('relay_on')}>
        {urlInput(t('pcLink.methodRelay'), 'relay', 'pc-relay-value')}
      </MethodRow>
      <MethodRow method="direct" title={t('pcLink.methodDirect')} description={t('pcLink.descDirect')} {...method('direct')}>
        <label style={row}>
          {portBefore.trim() !== '' && <span>{portBefore.trim()}</span>}
          <input
            data-testid="pc-port-value"
            inputMode="numeric"
            style={{ ...input, width: 70 }}
            placeholder={String(network.listen_port)}
            {...field('port')}
          />
          {portAfter.trim() !== '' && <span>{portAfter.trim()}</span>}
        </label>
      </MethodRow>
      <MethodRow method="lookup" title={t('pcLink.methodLookup')} description={t('pcLink.descLookup')} {...method('lookup_on')}>
        {urlInput(t('pcLink.methodLookup'), 'address_lookup', 'pc-lookup-value')}
      </MethodRow>
      <div style={{ ...muted, marginTop: 4 }}>{t('pcLink.sameRelayNote')}</div>
      <div style={{ ...row, marginTop: 6 }}>
        <div data-testid="pc-methods-line" style={{ flex: 1, minWidth: 0 }}>
          <NoticeLine notice={card.line} />
        </div>
        <Btn testId="pc-methods-discard" off={!pending || waiting} onClick={card.discard}>
          {t('pcLink.discard')}
        </Btn>
        {/* Held like the other turn-on controls while what it sends turns a method on. */}
        <Btn testId="pc-methods-save" off={!pending || waiting || (card.turnsOn && held)} guarded={card.turnsOn} onClick={card.saveCard}>
          <WaitLabel wait={card.wait} label={t('peers.save')} busyLabel={t('pcLink.saving')} />
        </Btn>
      </div>
    </section>
  )
}

/**
 * The new-ID-key action. ★Its wait lives here, not in the confirm★, so the outcome shows when the confirm was cancelled meanwhile. The
 * confirm stays open while the key is made and closes on the outcome. A new key per call (not a repeat that does nothing), so after no
 * answer the confirm is not opened again by itself: the line goes to This PC, whose ID row the next push corrects.
 */
function NewKeyRow({
  act,
  notice,
  setNotice,
}: {
  act: Act
  notice: Notice | undefined
  setNotice: (scope: Scope, notice: Notice | undefined | ((shown: Notice | undefined) => Notice | undefined)) => void
}) {
  const wait = useDaemonWait()
  const [asking, setAsking] = useState(false)
  const opener = useRef<HTMLDivElement>(null)
  const wasAsking = useRef(false)
  // Back to the button that opened it, not to the page — after the dialog is gone, once the window is no longer inert.
  useEffect(() => {
    if (wasAsking.current && !asking) opener.current?.querySelector<HTMLElement>('[data-testid="pc-new-key"]')?.focus()
    wasAsking.current = asking
  }, [asking])
  const close = () => setAsking(false)
  const make = async () => {
    const done = await act(null, 'newKey', 'peers.regenerateKey', undefined, {
      wait,
      noAnswer: 'pcLink.noAnswerNewKey',
      admitted: () => setNotice('key', undefined),
    })
    if (done === null) return
    close()
    setNotice(done.outcome === 'noAnswer' ? 'my' : 'key', done.notice)
    // A key made now settles what an earlier no-answer said in This PC; any other line there stays.
    if (done.outcome === 'ok') setNotice('my', shown => (shown?.kind === 'line' && shown.key === 'pcLink.noAnswerNewKey' ? undefined : shown))
  }
  return (
    <div ref={opener} data-testid="pc-new-key-row" style={{ marginTop: 8 }}>
      <Btn testId="pc-new-key" off={wait.waiting} onClick={() => setAsking(true)}>
        <span style={{ color: 'var(--status-danger)' }}>{t('pcLink.newKey')}</span>
      </Btn>
      <div style={{ ...muted, marginTop: 4 }}>{t('pcLink.newKeyLine')}</div>
      <NoticeLine notice={notice} />
      {asking && (
        <ConfirmDialog
          testId="pc-new-key"
          title={t('pcLink.newKeyTitle')}
          body={t('pcLink.newKeyLine')}
          confirmLabel={t('pcLink.newKeyConfirm')}
          danger
          hold
          onAnswer={answer => (answer === 'confirm' ? void make() : close())}
          waiting={{ wait, busyLabel: t('pcLink.makingNewKey') }}
        />
      )}
    </div>
  )
}
