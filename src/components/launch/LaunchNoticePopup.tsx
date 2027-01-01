// ADR-0491 decision 7 · PRD R58 · SD46: the launch-notice popup — "Launch notice - <agent>" and every notice row, as a passing notice of warning level
//   (`../ui/PassingNotice.tsx`: its time, what holds it, how it closes, where the focus goes, how many show at once — ADR-0607 decision 7). No longer time
//   for longer text: the rows stay re-readable in the agent's preset slot and the daemon log.
// ×, Esc and the timer are view-only by decision: an LLM that launched through a webview command gets the same rows in that
//   command's result, so there is nothing for it to close.
// The queue and the acknowledgement are `src/lib/launchNoticeQueue.ts`.

import { useEffect } from 'react'

import { t } from '../../i18n'
import {
  acknowledgeShown,
  dismissLaunchNotice,
  mountLaunchNoticeHost,
  showPendingLaunchNotices,
  useLaunchNoticeQueue,
  type LaunchNoticeEntry,
} from '../../lib/launchNoticeQueue'
import { launchNoticeText } from '../../lib/launchText'
import { useAgentStore } from '../../store/agentStore'
import { agentTreeName } from '../agent/mergeTreeNodes'
import { registerColumnItem } from '../ui/BottomRightColumn'
import { PassingNotice } from '../ui/PassingNotice'

function LaunchNoticePopup({ entry }: { entry: LaunchNoticeEntry }) {
  const name = useAgentStore((s) => agentTreeName(entry.agentId, s.agents, s.profiles)) ?? entry.agentId
  const title = t('launchNotice.title', { agent: name })
  return (
    <PassingNotice
      data-launch-notice={entry.agentId}
      severity="warning"
      revision={entry.revision}
      label={title}
      // ADR-0491 decision 1: the set is acknowledged when it is first displayed — when its 12 s first start to run.
      onDisplayed={() => acknowledgeShown(entry)}
      onClose={() => dismissLaunchNotice(entry.agentId)}
    >
      <div className="font-semibold">{title}</div>
      <ul className="mt-1 max-h-48 overflow-auto text-muted">
        {entry.notices.map((row, i) => (
          <li key={i}>{launchNoticeText(row)}</li>
        ))}
      </ul>
    </PassingNotice>
  )
}

/** This window's launch notices on screen, oldest first. Counts as a host while mounted and shows waiting sets when the window shows. */
export function LaunchNoticeStack() {
  const entries = useLaunchNoticeQueue((s) => s.entries)
  useEffect(() => mountLaunchNoticeHost(), [])
  useEffect(() => {
    document.addEventListener('visibilitychange', showPendingLaunchNotices)
    return () => document.removeEventListener('visibilitychange', showPendingLaunchNotices)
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
