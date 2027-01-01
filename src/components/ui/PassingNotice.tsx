// ADR-0607 decision 7 · ADR-0491 decision 7: the one passing notice of a window — a popup in its bottom-right column (`BottomRightColumn.tsx`) that goes by
//   itself. Its users give a severity, what it says and when it is another one: the words of `noticeQueue.ts`, the launch notice.
// ★Its time is VS Code's, by severity★ (`notificationsToasts.ts` `PURGE_TIMEOUT`), and no longer for a longer text. It runs only while the notice is
//   displayed — in a window that is active, at least half of it in the column's view, under no open modal — and is held while the pointer is over it or the
//   focus is in it; then the full time counts again, and so it does for a new `revision`.
// ★The newest three in a window show, whoever shows them★: an older one goes off the screen for a newer one and comes back, with its full time, when there
//   is room. A new `revision` is the newest again.
// It never takes the focus when it shows. ×, Esc while the focus is in it, and a phone's Back close it; closing it while the focus is in it puts the focus
//   on the last element outside the column that held it (else another notice, else the first focusable element outside the column — the first that
//   actually takes the focus), never on <body>.
// ★For a person only★: an LLM has what it says as the answer to its command (`docs/conventions/failure-reporting-conventions.md` rule e).

import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { Info, OctagonAlert, TriangleAlert, X } from 'lucide-react'

import { useBackLayer } from '../../device/backLayers'
import { t } from '../../i18n'
import { BOTTOM_RIGHT_COLUMN_ATTR, lastFocusOutsideColumn, useColumnViewport } from './BottomRightColumn'
import { IconButton } from './Button'
import { useModalOpen } from './modalStack'
import { PopupFrame } from './PopupSurface'

export type NoticeSeverity = 'info' | 'warning' | 'error'

/** How long a notice stays while nothing holds it. */
export const NOTICE_HIDE_MS: Readonly<Record<NoticeSeverity, number>> = { info: 10_000, warning: 12_000, error: 15_000 }

/** Notices drawn at once in a window. */
export const NOTICES_AT_ONCE = 3

/** The part of a notice that must be inside the column's viewport for it to count as in view. */
const IN_VIEW_RATIO = 0.5

const LOOK = {
  info: { Icon: Info, color: 'var(--text-muted)' },
  warning: { Icon: TriangleAlert, color: 'var(--cue-warning)' },
  error: { Icon: OctagonAlert, color: 'var(--status-danger)' },
} as const satisfies Record<NoticeSeverity, unknown>

const NOTICE_ATTR = 'data-passing-notice'
const COLUMN = `[${BOTTOM_RIGHT_COLUMN_ATTR}]`
const FOCUSABLE = 'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'

/** The notices of this window, drawn or waiting for a place, the newest last. */
let places: readonly object[] = []
const listeners = new Set<() => void>()

function setPlaces(next: readonly object[]): void {
  places = next
  for (const listener of listeners) listener()
}

function subscribePlaces(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

/** Takes a place for as long as the caller is mounted, the newest one anew with each `revision`; whether it is among the newest [`NOTICES_AT_ONCE`]. */
function usePlace(revision: number): boolean {
  const [key] = useState(() => ({}))
  useLayoutEffect(() => () => setPlaces(places.filter(place => place !== key)), [key])
  useLayoutEffect(() => setPlaces([...places.filter(place => place !== key), key]), [key, revision])
  return useSyncExternalStore(subscribePlaces, () => places.slice(-NOTICES_AT_ONCE).includes(key))
}

/**
 * Moves the focus out of `closing`: to the first candidate that actually takes it — a connected element can still refuse
 * (inside a hidden tab kept mounted with `display: none`, or disabled), and `focus()` then does nothing.
 */
function returnFocusFrom(closing: HTMLElement): void {
  const notices = [...(closing.closest(COLUMN)?.querySelectorAll<HTMLElement>(`[${NOTICE_ATTR}]`) ?? [])]
  const outside = [...document.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(node => node.closest(COLUMN) === null)
  const candidates = [lastFocusOutsideColumn(), ...notices.filter(notice => notice !== closing), ...outside]
  for (const candidate of candidates) {
    if (!candidate?.isConnected) continue
    candidate.focus()
    if (document.activeElement === candidate) return
  }
}

function windowActive(): boolean {
  return document.visibilityState === 'visible' && document.hasFocus()
}

export interface PassingNoticeProps {
  severity: NoticeSeverity
  /** Another value = another notice in the same place: it counts its full time, and is shown once more. */
  revision: number
  /** Its name for a screen reader, where what it says does not begin with one. */
  label?: string
  /** Called once for each `revision`, when it is first displayed to the person (file head) — not when it is drawn, nor when it comes back. */
  onDisplayed?: () => void
  /** Takes it off the screen: closed, or its time is over. */
  onClose: () => void
  children: ReactNode
  [data: `data-${string}`]: string | undefined
}

export function PassingNotice(props: PassingNoticeProps) {
  // Here, not in the part that goes off the screen: ADR-0491 decision 1 counts the first display.
  const displayedRevision = useRef<number | null>(null)
  return usePlace(props.revision) ? <PlacedNotice {...props} displayedRevision={displayedRevision} /> : null
}

function PlacedNotice({
  severity,
  revision,
  label,
  onDisplayed,
  onClose,
  children,
  displayedRevision,
  ...data
}: PassingNoticeProps & {
  /** The revision last reported as displayed. */
  displayedRevision: RefObject<number | null>
}) {
  const root = useRef<HTMLDivElement>(null)
  const viewport = useColumnViewport()
  const [hovered, setHovered] = useState(false)
  const [focusInside, setFocusInside] = useState(false)
  /** Counts the times the focus left the notice — each one restarts the full time. */
  const [focusLeft, setFocusLeft] = useState(0)
  const [active, setActive] = useState(windowActive)
  /** The last in-view measurement and the revision it was taken for — a replacement is measured afresh. */
  const [inView, setInView] = useState<{ revision: number; yes: boolean } | null>(null)
  const underModal = useModalOpen()
  const latest = useRef({ onDisplayed, onClose })
  latest.current = { onDisplayed, onClose }
  // ADR-0491 decision 1: displayed to the person = rendered in a visible window that has the focus, inside the column's
  //   viewport. A minimized WebView2 window can still report `visibilityState` 'visible' (tauri-apps/tauri#10592), so the
  //   window focus is part of it; a notice below the column's fold is not displayed until it scrolls into view.
  // ADR-0503 d3: in view = at least half of it inside the viewport, and not under an open modal (`modalStack.ts`). The
  //   measurement counts only for the revision it was taken for, so a replacement is not displayed on the strength of what it replaced.
  const displayed = active && inView?.revision === revision && inView.yes && !underModal
  const held = hovered || focusInside || !displayed

  // The newest notice comes in nearest the corner; scrolling it into view moves no focus.
  // A block body, not an expression: WebView2's `scrollIntoView` returns a Promise, which React would take for the cleanup
  //   and fail on ("destroy is not a function"), taking the window down.
  useEffect(() => {
    root.current?.scrollIntoView({ block: 'nearest' })
  }, [revision])

  // An observer reports only threshold crossings after its first callback; `observe` always delivers that first callback,
  //   so observing again for each revision is what measures a replacement whose box stayed in or out of view.
  useEffect(() => {
    const box = root.current
    if (viewport === null || box === null) return
    const observer = new IntersectionObserver(
      ([seen]) => setInView({ revision, yes: seen.isIntersecting && seen.intersectionRatio >= IN_VIEW_RATIO }),
      { root: viewport, threshold: [IN_VIEW_RATIO] },
    )
    observer.observe(box)
    return () => observer.disconnect()
  }, [viewport, revision])

  useEffect(() => {
    if (!displayed || displayedRevision.current === revision) return
    displayedRevision.current = revision
    latest.current.onDisplayed?.()
  }, [displayed, revision, displayedRevision])

  useEffect(() => {
    const blur = () => setActive(false)
    const update = () => setActive(windowActive())
    window.addEventListener('blur', blur)
    window.addEventListener('focus', update)
    document.addEventListener('visibilitychange', update)
    return () => {
      window.removeEventListener('blur', blur)
      window.removeEventListener('focus', update)
      document.removeEventListener('visibilitychange', update)
    }
  }, [])

  const stays = NOTICE_HIDE_MS[severity]
  useEffect(() => {
    if (held) return
    const timer = setTimeout(() => {
      // React drops the focus event of a focus moved during its commit (another notice's removal — the layout cleanup below
      //   sends the focus here), so `focusInside` can miss it: the focus is checked again before the notice goes.
      if (root.current?.contains(document.activeElement)) setFocusInside(true)
      else latest.current.onClose()
    }, stays)
    return () => clearTimeout(timer)
  }, [held, stays, revision, focusLeft])

  // A notice its user takes off without its close still puts the focus back, never on <body>. A layout cleanup runs while the notice is still in the
  //   document.
  useLayoutEffect(() => {
    const box = root.current
    return () => {
      if (box?.contains(document.activeElement)) returnFocusFrom(box)
    }
  }, [])

  const close = () => {
    const box = root.current
    if (box?.contains(document.activeElement)) returnFocusFrom(box)
    onClose()
  }

  useBackLayer(underModal ? null : close)

  // Focus inside = where the document's focus is, not the last blur: the window losing the focus blurs the element but keeps it
  //   the document's active element, and the notice stays held. The check waits for the blur to finish moving the focus.
  // A focus that leaves restarts the full time even when `focusInside` never saw it arrive (a focus moved during a commit).
  const recheckFocus = () =>
    queueMicrotask(() => {
      const inside = root.current?.contains(document.activeElement) ?? false
      setFocusInside(inside)
      if (!inside) setFocusLeft(n => n + 1)
    })

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== 'Escape') return
    e.preventDefault()
    e.stopPropagation()
    close()
  }

  const { Icon, color } = LOOK[severity]
  return (
    <PopupFrame
      ref={root}
      {...data}
      {...{ [NOTICE_ATTR]: severity }}
      role={severity === 'error' ? 'alert' : 'status'}
      aria-label={label}
      // Focusable by a click or a script (Esc then closes it), not by Tab — its × is in the Tab order.
      tabIndex={-1}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setFocusInside(true)}
      onBlur={recheckFocus}
      onKeyDown={onKeyDown}
      className="w-[330px] max-w-[calc(100vw-1.5rem)] shrink-0 py-3 pr-2.5 pl-3.5 text-[13px] leading-5 focus:outline-none"
    >
      <div className="flex items-start gap-2">
        <Icon aria-hidden size={16} className="my-0.5 shrink-0" style={{ color }} />
        <div className="min-w-0 flex-1 wrap-anywhere">{children}</div>
        <IconButton small label={t('ui.close')} onClick={close} className="-my-0.5">
          <X aria-hidden />
        </IconButton>
      </div>
    </PopupFrame>
  )
}
