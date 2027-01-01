// A person chose the agent or the plain terminal a slot is to show: the keyboard focus goes into that slot once it shows it. Asked by the pickers and by the
//   menu that opens a terminal, served or dropped by `components/layout/ShownTabFocus.ts`.
// ★Only a person's choice asks★: an agent's command assigns through `viewStore` or the shell and moves no focus.
// ADR-0577

import { create } from 'zustand'

interface SlotOfRequest {
  viewId: string
  slotId: string
  /** The slot's content generation when it was asked (`ViewSnapshot::slot_generations`): another one with another content = something else was put there. */
  generation: number
  /**
   * What had the focus when the choice was made in a menu: a menu gives the focus back to where the person was, often another terminal, before its entry runs.
   * The focus being there still is no sign that they went elsewhere, so it is taken from there. Absent = the focus must be free.
   */
  from?: Element | null
}

export type SlotFocusRequest = SlotOfRequest & ({ agentId: string; terminalId?: undefined } | { terminalId: string; agentId?: undefined })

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
