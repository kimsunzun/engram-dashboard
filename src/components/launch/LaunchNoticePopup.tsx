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
import { useSelfHide, useWindowInFront } from '../ui/useSelfHide'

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

function LaunchNoticePopup({ entry }: { entry: LaunchNoticeEntry }) {
  const root = useRef<HTMLDivElement>(null)
  const viewport = useColumnViewport()
  const active = useWindowInFront()
  /** The last in-view measurement and the revision it was taken for — a replacement's rows are measured afresh. */
  const [inView, setInView] = useState<{ revision: number; yes: boolean } | null>(null)
  const underModal = useModalOpen()
  /** The revision this popup acknowledged — once per entry, kept as long as the popup lives. */
  const acknowledgedRevision = useRef<number | null>(null)
  const name = useAgentStore((s) => agentTreeName(entry.agentId, s.agents, s.profiles)) ?? entry.agentId
  const title = t('launchNotice.title', { agent: name })
  // ADR-0491 decision 1: displayed to the person = rendered in a visible window that has the focus, inside the column's
  //   viewport; a popup below the column's fold is not displayed until it scrolls into view.
  // ADR-0503 d3: in view = at least half of it inside the viewport, and not under an open modal (`modalStack.ts`). The
  //   measurement counts only for the revision it was taken for, so a replacement is not displayed (nor acknowledged) on the
  //   strength of the rows it replaced.
  const displayed = active && inView?.revision === entry.revision && inView.yes && !underModal
  const holds = useSelfHide(root, {
    after: LAUNCH_NOTICE_HIDE_MS,
    held: !displayed,
    restart: entry.revision,
    hide: () => dismissLaunchNotice(entry.agentId),
  })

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
      {...holds}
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
