// ADR-0067: the agent monitoring picker — assigns a running agent to the right-clicked slot. The picker itself (modal, search, keys, focus return) is `SlotPicker.tsx`.
// ★Role★: slot right-click "agent monitoring" (slot.assignRunningAgent) opens it through monitoringPickerStore. No placement state of its own — the choice flows through viewStore.assignAgent (assign_agent), the §5 single control surface (ADR-0067 invariant).
// ★No optimistic update (ADR-0035)★: assignAgent only invokes assign_agent; the picker closes at the choice and the slot swap is drawn by the backend-authoritative layout:updated emit.

import { reportClickFailure } from '../../commands/dispatch'
import { t } from '../../i18n'
import { confirmLeave } from '../../slots/settings/leaveCheck'
import { useAgentStore } from '../../store/agentStore'
import { useMonitoringPickerStore } from '../../store/monitoringPickerStore'
import { useSlotFocusRequest, type SlotFocusRequest } from '../../store/slotFocusRequestStore'
import type { SlotPickerTarget } from '../../store/slotPickerStore'
import { useViewStore } from '../../store/viewStore'
import { replaceAsking } from '../preset/draftClose'
import { filterMonitoringCandidates } from './monitoringPickerFilter'
import SlotPicker, { targetFrame } from './SlotPicker'
import { terminalIn } from './terminalClose'

/**
 * ADR-0512: the choice is what takes the slot's panel away, so the leave question is asked here. ADR-0603: so is the one about a plain terminal in it, which
 * only a person's own key row can bring the picker to; one that took the slot since keeps it. `false` = Cancel in either, nothing assigned. A failure shows this window's failure band.
 */
async function assign(agentId: string, target: SlotPickerTarget): Promise<boolean> {
  try {
    if (!(await confirmLeave([target.slotId]))) return false
    const frame = targetFrame(target)
    const letGo = terminalIn(frame)
    const assigned = await replaceAsking(frame, async () => {
      const { slotGenerations, assignAgent } = useViewStore.getState()
      const request: SlotFocusRequest = { ...target, agentId, generation: slotGenerations[target.slotId] ?? 0 }
      const { ask, drop } = useSlotFocusRequest.getState()
      // Before the call: the slot can show the agent before the shell answers.
      ask(request)
      await assignAgent(target.viewId, target.slotId, agentId, letGo).catch(e => {
        drop(request)
        throw e
      })
      return true
    })
    return assigned === true
  } catch (e) {
    reportClickFailure('slot.assignRunningAgent', e)
    return true
  }
}

export default function AgentMonitoringPicker() {
  const agents = useAgentStore(s => s.agents)
  // ADR-0061: the display name derives from the profile's display_name like the tree (filterMonitoringCandidates joins); profiles come from the same store as agents (single source with mergeTreeNodes).
  const profiles = useAgentStore(s => s.profiles)
  return (
    <SlotPicker
      store={useMonitoringPickerStore}
      testId="agent-monitoring-picker"
      marker="monitoring"
      label={t('agent.monitoringLabel')}
      searchLabel={t('agent.monitoringSearch')}
      rowsFor={query => filterMonitoringCandidates(agents, profiles, query).map(({ id, name, cwd }) => ({ id, name, detail: cwd, tip: cwd }))}
      empty={agents.some(a => a.status.type === 'Running') ? t('agent.noCandidates') : t('agent.noRunning')}
      onChoose={assign}
    />
  )
}
