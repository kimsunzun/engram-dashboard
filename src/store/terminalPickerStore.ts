// Which slot the picker of open terminals is open for (`OpenTerminalsPicker.tsx`), opened by the slot menu's "Open terminals…".
// ADR-0603

import { createSlotPickerStore } from './slotPickerStore'

export const useTerminalPickerStore = createSlotPickerStore()
