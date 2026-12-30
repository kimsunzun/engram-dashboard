// Whether the zoom box shows (`components/layout/ZoomPercent.tsx`). Set by `commands/zoomCommands.ts` when a person's zoom command (a key, Ctrl+wheel, a
//   button of the box) changed this window's zoom; nothing else sets it: a zoom an agent, a setting or a restore gave shows no box, it only changes the number in one that is up.
// ADR-0589

import { create } from 'zustand'

interface ZoomPercentState {
  /** An object per change, so that a further one starts the box's time again. The number is the window's (`windowZoom`), not kept here. */
  shown: object | null
  show: () => void
  hide: () => void
}

export const useZoomPercentStore = create<ZoomPercentState>(set => ({
  shown: null,
  show: () => set({ shown: {} }),
  hide: () => set({ shown: null }),
}))
