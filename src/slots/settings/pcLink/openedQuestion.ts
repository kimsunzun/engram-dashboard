// ADR-0586 decision 2: whether the person opened Engram's own question from the PC connection page. One per window; the dialog is the approval popup's
//   (`ApprovalPopup.tsx`), so that main never has two. ★Only a press opens it★ — no command does (ADR-0394: a trust question is a person's).

import { create } from 'zustand'

import type { PeerStateRequest } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'

interface OpenedQuestion {
  opened: boolean
  open(): void
  close(): void
}

export const useOpenedQuestion = create<OpenedQuestion>()(set => ({
  opened: false,
  open: () => set({ opened: true }),
  close: () => set({ opened: false }),
}))

/** The question Engram asks about its own state (accept the list, adopt): no agent asks it, and at most one is listed (ADR-0586 decision 3). */
export function systemQuestion(requests: readonly PeerStateRequest[]): PeerStateRequest | undefined {
  return requests.find(request => request.agent_id === null)
}
