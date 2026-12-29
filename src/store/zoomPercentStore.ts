// The percentage that shows for a moment after a zoom key (`components/layout/ZoomPercent.tsx`). Set by `commands/zoomCommands.ts` when a person's
//   zoom command changed this window's zoom; nothing else sets it: a level an agent, a setting or a restore gave shows no box.
// ADR-0589

import { create } from 'zustand'

interface ZoomPercentState {
  /** An object per change, so that a further one shows its number for the whole time. */
  shown: { percent: number } | null
  show: (percent: number) => void
  hide: () => void
}

export const useZoomPercentStore = create<ZoomPercentState>(set => ({
  shown: null,
  show: percent => set({ shown: { percent } }),
  hide: () => set({ shown: null }),
}))
