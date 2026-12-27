// ADR-0491 decision 7 · PRD R58 · SD46: the launch-notice popup — warning level, "Launch notice - <agent>", every notice row,
//   in the window's bottom-right column, the newest nearest the corner and scrolled into view when it arrives. It hides itself
//   after 12 s (VS Code's warning `PURGE_TIMEOUT`) of being displayed, and is held while the pointer is over it or the focus is
//   in it — then it counts the full 12 s again. ×, and Esc while the focus is in it, close it. No longer time for longer text:
//   the rows stay re-readable in the agent's preset slot and the daemon log.
// It never takes the focus when it shows. Closing it while the focus is in it puts the focus on the last element outside the
//   column that held it (else another launch notice, else the first focusable element outside the column — the first that
//   actually takes the focus) — never on <body>.
// ×, Esc and the timer are view-only by decision: an LLM that launched through a webview command gets the same rows in that
//   command's result, so there is nothing for it to close.
// The queue and the acknowledgement are `src/lib/launchNoticeQueue.ts`.

import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'
import { TriangleAlert, X } from 'lucide-react'

import { useBackLayer } from '../../device/backLayers'
import { t } from '../../i18n'
import { launchNoticeText } from '../../lib/launchText'
import {
  acknowledgeShown,
  dismissLaunchNotice,
  mountLaunchNoticeHost,
  showPendingLaunchNotices,
  useLaunchNoticeQueue,
  type LaunchNoticeEntry,
} from '../../lib/launchNoticeQueue'
import { useAgentStore } from '../../store/agentStore'
import { agentTreeName } from '../agent/mergeTreeNodes'
import { BOTTOM_RIGHT_COLUMN_ATTR, registerColumnItem, useColumnViewport } from '../ui/BottomRightColumn'
import { IconButton } from '../ui/Button'
import { useModalOpen } from '../ui/modalStack'
import { PopupFrame } from '../ui/PopupSurface'

/** How long a popup stays while nothing holds it. */
export const LAUNCH_NOTICE_HIDE_MS = 12_000

/** The part of a popup that must be inside the column's viewport for it to count as in view. */
const LAUNCH_NOTICE_IN_VIEW_RATIO = 0.5

const POPUP_ATTR = 'data-launch-notice'
const COLUMN = `[${BOTTOM_RIGHT_COLUMN_ATTR}]`
const FOCUSABLE = 'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'

/** This window's last element outside the column that held the focus — where a closing popup sends the focus. */
let lastFocusOutside: HTMLElement | null = null

function trackFocusOutside(e: globalThis.FocusEvent): void {
  if (e.target instanceof HTMLElement && e.target.closest(COLUMN) === null) lastFocusOutside = e.target
}

/**
 * Moves the focus out of `closing`: to the first candidate that actually takes it — a connected element can still refuse
 * (inside a hidden tab kept mounted with `display: none`, or disabled), and `focus()` then does nothing.
 */
function returnFocusFrom(closing: HTMLElement): void {
  const popups = [...(closing.closest(COLUMN)?.querySelectorAll<HTMLElement>(`[${POPUP_ATTR}]`) ?? [])]
  const outside = [...document.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((node) => node.closest(COLUMN) === null)
  const candidates = [lastFocusOutside, ...popups.filter((popup) => popup !== closing), ...outside]
  for (const candidate of candidates) {
    if (!candidate?.isConnected) continue
    candidate.focus()
    if (document.activeElement === candidate) return
  }
}

function windowActive(): boolean {
  return document.visibilityState === 'visible' && document.hasFocus()
}

function LaunchNoticePopup({ entry }: { entry: LaunchNoticeEntry }) {
  const root = useRef<HTMLDivElement>(null)
  const viewport = useColumnViewport()
  const [hovered, setHovered] = useState(false)
  const [focusInside, setFocusInside] = useState(false)
  /** Counts the times the focus left the popup — each one restarts the full 12 s. */
  const [focusLeft, setFocusLeft] = useState(0)
  const [active, setActive] = useState(windowActive)
  /** The last in-view measurement and the revision it was taken for — a replacement's rows are measured afresh. */
  const [inView, setInView] = useState<{ revision: number; yes: boolean } | null>(null)
  const underModal = useModalOpen()
  /** The revision this popup acknowledged — once per entry, kept as long as the popup lives. */
  const acknowledgedRevision = useRef<number | null>(null)
  const name = useAgentStore((s) => agentTreeName(entry.agentId, s.agents, s.profiles)) ?? entry.agentId
  const title = t('launchNotice.title', { agent: name })
  // ADR-0491 decision 1: displayed to the person = rendered in a visible window that has the focus, inside the column's
  //   viewport. A minimized WebView2 window can still report `visibilityState` 'visible' (tauri-apps/tauri#10592), so the
  //   window focus is part of it; a popup below the column's fold is not displayed until it scrolls into view.
  // ADR-0503 d3: in view = at least half of it inside the viewport, and not under an open modal (`modalStack.ts`). The
  //   measurement counts only for the revision it was taken for, so a replacement is not displayed (nor acknowledged) on the
  //   strength of the rows it replaced.
  const displayed = active && inView?.revision === entry.revision && inView.yes && !underModal
  const held = hovered || focusInside || !displayed

  // The newest popup comes in nearest the corner; scrolling it into view moves no focus.
  // A block body, not an expression: WebView2's `scrollIntoView` returns a Promise, which React would take for the cleanup
  //   and fail on ("destroy is not a function"), taking the window down.
  useEffect(() => {
    root.current?.scrollIntoView({ block: 'nearest' })
  }, [entry.revision])

  // An observer reports only threshold crossings after its first callback; `observe` always delivers that first callback,
  //   so observing again for each revision is what measures a replacement whose box stayed in or out of view.
  const revision = entry.revision
  useEffect(() => {
    const box = root.current
    if (viewport === null || box === null) return
    const observer = new IntersectionObserver(
      ([seen]) => setInView({ revision, yes: seen.isIntersecting && seen.intersectionRatio >= LAUNCH_NOTICE_IN_VIEW_RATIO }),
      { root: viewport, threshold: [LAUNCH_NOTICE_IN_VIEW_RATIO] },
    )
    observer.observe(box)
    return () => observer.disconnect()
  }, [viewport, revision])

  // ADR-0491 decision 1: the set is acknowledged when it is first displayed — when its 12 s first start to run.
  useEffect(() => {
    if (!displayed || acknowledgedRevision.current === entry.revision) return
    acknowledgedRevision.current = entry.revision
    acknowledgeShown(entry)
  }, [displayed, entry])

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

  useEffect(() => {
    if (held) return
    const timer = setTimeout(() => {
      // React drops the focus event of a focus moved during its commit (another popup's removal — the layout cleanup below
      //   sends the focus here), so `focusInside` can miss it: the focus is checked again before the popup goes.
      if (root.current?.contains(document.activeElement)) setFocusInside(true)
      else dismissLaunchNotice(entry.agentId)
    }, LAUNCH_NOTICE_HIDE_MS)
    return () => clearTimeout(timer)
  }, [held, entry.agentId, entry.revision, focusLeft])

  // A popup taken off without its close (the queue drops a set never displayed — `launchNoticeQueue.ts` `queueLaunchNotices`)
  //   still puts the focus back, never on <body>. A layout cleanup runs while the popup is still in the document.
  useLayoutEffect(() => {
    const box = root.current
    return () => {
      if (box?.contains(document.activeElement)) returnFocusFrom(box)
    }
  }, [])

  const close = () => {
    const box = root.current
    if (box?.contains(document.activeElement)) returnFocusFrom(box)
    dismissLaunchNotice(entry.agentId)
  }

  useBackLayer(underModal ? null : close)

  // Focus inside = where the document's focus is, not the last blur: the window losing the focus blurs the element but keeps it
  //   the document's active element, and the popup stays held. The check waits for the blur to finish moving the focus.
  // A focus that leaves restarts the full 12 s even when `focusInside` never saw it arrive (a focus moved during a commit).
  const recheckFocus = () =>
    queueMicrotask(() => {
      const inside = root.current?.contains(document.activeElement) ?? false
      setFocusInside(inside)
      if (!inside) setFocusLeft((n) => n + 1)
    })

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== 'Escape') return
    e.preventDefault()
    e.stopPropagation()
    close()
  }

  return (
    <PopupFrame
      ref={root}
      {...{ [POPUP_ATTR]: entry.agentId }}
      role="status"
      aria-label={title}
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
        <TriangleAlert aria-hidden size={16} className="my-0.5 shrink-0" style={{ color: 'var(--cue-warning)' }} />
        <div className="min-w-0 flex-1">
          <div className="font-semibold wrap-anywhere">{title}</div>
          <ul className="mt-1 max-h-48 overflow-auto text-muted">
            {entry.notices.map((row, i) => (
              <li key={i} className="wrap-anywhere">
                {launchNoticeText(row)}
              </li>
            ))}
          </ul>
        </div>
        <IconButton small label={t('launchNotice.close')} onClick={close} className="-my-0.5">
          <X aria-hidden />
        </IconButton>
      </div>
    </PopupFrame>
  )
}

/** This window's launch notices on screen, oldest first. Counts as a host while mounted and shows waiting sets when the window shows. */
export function LaunchNoticeStack() {
  const entries = useLaunchNoticeQueue((s) => s.entries)
  useEffect(() => mountLaunchNoticeHost(), [])
  useEffect(() => {
    document.addEventListener('focusin', trackFocusOutside, true)
    document.addEventListener('visibilitychange', showPendingLaunchNotices)
    return () => {
      document.removeEventListener('focusin', trackFocusOutside, true)
      document.removeEventListener('visibilitychange', showPendingLaunchNotices)
    }
  }, [])
  return (
    <>
      {entries.map((entry) => (
        <LaunchNoticePopup key={entry.agentId} entry={entry} />
      ))}
    </>
  )
}

registerColumnItem({ id: 'launch-notices', order: 10, render: () => <LaunchNoticeStack /> })
