// The viewer's re-fetch causes (ADR-0426): the library changed, the agent list changed, a reserved agent was made or removed
//   (that sends only the profile list), the shell's link to the daemon came back, the slot became visible, its window got focus.
// The last two are pulls on a user action, not polling — they cover a signal the daemon dropped for a full connection queue.
// The reconnect trigger is explicit even though the daemon's greeting also sends the agent list today; the viewer does not rely on that.

import type { AgentClient } from '../../api/agentClient'
import type { Trigger } from './graphSource'

export type TriggerClient = Pick<
  AgentClient,
  'connectionState' | 'onConnectionStateChange' | 'onLibraryChanged' | 'onAgentListUpdated' | 'onProfileListUpdated'
>

export function graphTriggers(client: TriggerClient, element: Element): Trigger[] {
  return [
    fire => client.onLibraryChanged(fire),
    fire => client.onAgentListUpdated(() => fire()),
    fire => client.onProfileListUpdated(() => fire()),
    fire => {
      let prev = client.connectionState
      return client.onConnectionStateChange(state => {
        if (state === 'connected' && prev !== 'connected') fire()
        prev = state
      })
    },
    fire => {
      // The first report only records the starting state — the mount itself already fetches.
      let wasVisible: boolean | null = null
      const io = new IntersectionObserver(entries => {
        for (const entry of entries) {
          const visible = entry.isIntersecting
          if (visible && wasVisible === false) fire()
          wasVisible = visible
        }
      })
      io.observe(element)
      return () => io.disconnect()
    },
    fire => {
      window.addEventListener('focus', fire)
      return () => window.removeEventListener('focus', fire)
    },
  ]
}
