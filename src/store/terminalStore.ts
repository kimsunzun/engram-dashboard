// The daemon's plain terminals, as the page last heard them: what a terminal's slot, the picker of open terminals and the slot menu read. Which slot shows
//   which is the layout's (`viewStore.ts`), and a slot whose terminal is gone is emptied by the shell.
// ADR-0603

import { create } from 'zustand'

import type { TerminalInfo } from '../api/types'

interface TerminalState {
  /** Every terminal in every state, in the order they were opened. */
  terminals: TerminalInfo[]
  /** A list came. Before that an id that is not in it is not known, after it that terminal is gone. */
  loaded: boolean
  /** Full replacement; older lists are kept out by the client (`protocolClient.ts` `takeTerminals`). */
  setTerminals: (terminals: TerminalInfo[]) => void
  /** The link stands for another daemon: nothing here is known any more. */
  // ADR-0554
  daemonReplaced: () => void
}

export const useTerminalStore = create<TerminalState>(set => ({
  terminals: [],
  loaded: false,
  setTerminals: terminals => set({ terminals, loaded: true }),
  daemonReplaced: () => set({ terminals: [], loaded: false }),
}))
