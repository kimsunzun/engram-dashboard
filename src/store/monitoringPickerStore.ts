// Which slot the agent monitoring picker is open for (`AgentMonitoringPicker.tsx`), opened by the slot menu's "Monitor agent".
// ADR-0067

import { createSlotPickerStore } from './slotPickerStore'

export const useMonitoringPickerStore = createSlotPickerStore()
