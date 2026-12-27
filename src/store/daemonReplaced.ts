// Drops every copy this window holds of the daemon the link stood for (a phone was given another PC): agents, output, library, settings, and the marks that
//   they were loaded. Tabs are the phone's and stay, and so does what a person typed into the phone's own settings.
// ★A new store that keeps something of the daemon is added here★. What a component keeps by itself goes with `agentStore`'s `daemon` number, which is
//   part of its key (`LayoutLeaf.tsx`, `AgentsTab.tsx`); the output views are `protocolClient`'s.
// ADR-0554

import { clearCreateFailures } from '../lib/createFailures'
import { dropLaunchNotices } from '../lib/launchNoticeQueue'
import { useAgentStore } from './agentStore'
import { useHarnessStore } from './harnessStore'
import { useInterruptStore } from './interruptStore'
import { usePeerStore } from './peerStore'
import { useRuntimeStore } from './runtimeStore'
import { useUsageStore } from './usageStore'

export function dropDaemonCopies(): void {
  for (const store of [useHarnessStore, useInterruptStore, usePeerStore, useRuntimeStore, useUsageStore]) store.getState().daemonReplaced()
  clearCreateFailures()
  dropLaunchNotices()
  // Last: its number remounts the views, which read the stores above.
  useAgentStore.getState().daemonReplaced()
}
