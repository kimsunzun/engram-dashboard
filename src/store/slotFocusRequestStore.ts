// A person chose the agent a slot is to show: the keyboard focus goes into that slot once it shows it. Asked by the agent monitoring picker, served or
//   dropped by `components/layout/ShownTabFocus.ts`.
// ★Only a person's choice asks★: an agent's command assigns through `viewStore` alone and moves no focus.
// ADR-0577

import { create } from 'zustand'

export interface SlotFocusRequest {
  viewId: string
  slotId: string
  agentId: string
  /** The slot's content generation when it was asked (`ViewSnapshot::slot_generations`): another one with another content = something else was put there. */
  generation: number
}

interface SlotFocusRequestState {
  /** One at most: a newer choice takes the place of the one before. */
  request: SlotFocusRequest | null
  ask: (request: SlotFocusRequest) => void
  /** Ends this very request; a newer one stays. */
  drop: (request: SlotFocusRequest) => void
}

export const useSlotFocusRequest = create<SlotFocusRequestState>(set => ({
  request: null,
  ask: request => set({ request }),
  drop: request => set(s => (s.request === request ? { request: null } : s)),
}))
