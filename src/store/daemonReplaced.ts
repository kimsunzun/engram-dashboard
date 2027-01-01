// Drops every copy this window holds of the daemon the link stood for (a phone was given another PC): agents, output, library, settings, and the marks that
//   they were loaded. Tabs are the phone's and stay, and so does what a person typed into the phone's own settings.
// ★A new store or cache that keeps something of the daemon is added here★. What a component keeps by itself goes with `agentStore`'s `daemon` number,
//   part of its key (`LayoutLeaf.tsx`, `LibraryQueryProvider`) or of its effect (`useRosterSummary.ts`); the output views are
//   `protocolClient`'s. Unsaved preset drafts are the shell's, each under the id of its daemon, so they stay and are not offered on another one.
// ADR-0554

import { clearKeyFailures } from '../keymap/keyFailures'
import { clearCreateFailures } from '../lib/createFailures'
import { dropLaunchNotices } from '../lib/launchNoticeQueue'
import { dropLibraryReads } from '../slots/library/libraryQueries'
import { clearDaemonSettingFailures } from '../slots/settings/settingFailures'
import { useAgentStore } from './agentStore'
import { useHarnessStore } from './harnessStore'
import { useInterruptStore } from './interruptStore'
import { usePeerStore } from './peerStore'
import { useRuntimeStore } from './runtimeStore'
import { useTerminalStore } from './terminalStore'
import { useUsageStore } from './usageStore'

export function dropDaemonCopies(): void {
  for (const store of [useHarnessStore, useInterruptStore, usePeerStore, useRuntimeStore, useTerminalStore, useUsageStore]) store.getState().daemonReplaced()
  clearCreateFailures()
  clearKeyFailures()
  clearDaemonSettingFailures()
  dropLaunchNotices()
  dropLibraryReads()
  // Last: its number remounts the views, which read the stores above.
  useAgentStore.getState().daemonReplaced()
}
