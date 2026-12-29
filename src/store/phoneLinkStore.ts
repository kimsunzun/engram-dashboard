// The phone's side of its link as this window last heard it (`api/phoneLink.ts`), and the dialog about its PC. `null` on a PC, which has no such side.
// ★An answer and an event can cross★: the state with the lower `version` is older and is dropped.
// How the connection stands is not here but in `agentClient` (`ConnectionStatus`), as on a PC; `api/connectionBand.ts` puts the two into words.

import { create } from 'zustand'

import type { PhoneLinkMethods } from '../../src-tauri/bindings/PhoneLinkMethods'
import type { PhoneLinkState } from '../../src-tauri/bindings/PhoneLinkState'
import { EVT_PHONE_LINK_CHANGED, phoneLink } from '../api/phoneLink'
import { listenThen, readRetried } from '../api/shellMirror'

interface PhoneLinkStore {
  link: PhoneLinkState | null
  /** Android reports no network, and the PC has not answered since (`networkCheck.ts` writes it). */
  pcSilent: boolean
  /** The dialog about the phone's PC, asked for from the settings, the empty screen or the band. A new object is a new dialog. */
  dialog: { kind: 'add' | 'edit' } | null
  /** Screens in sight that say "No PC added yet" themselves (`useSaysNoPc`) — the band then does not. */
  saying: number
  receive(link: PhoneLinkState): void
  openDialog(kind: 'add' | 'edit'): void
  closeDialog(): void
}

export const usePhoneLinkStore = create<PhoneLinkStore>()(set => ({
  link: null,
  pcSilent: false,
  dialog: null,
  saying: 0,
  receive: link => set(s => (s.link !== null && link.version < s.link.version ? s : { link })),
  openDialog: kind => set({ dialog: { kind } }),
  closeDialog: () => set({ dialog: null }),
}))

/** This is a phone, and no PC was added to it. */
export const hasNoPc = (s: Pick<PhoneLinkStore, 'link'>): boolean => s.link !== null && s.link.pc === null

/** Listens first, then reads: a change in between comes by event, and the numbers sort the two. */
export function installPhoneLink(): () => void {
  const { receive } = usePhoneLinkStore.getState()
  const tag = 'phoneLinkStore'
  return listenThen(
    {
      tag,
      event: EVT_PHONE_LINK_CHANGED,
      listen: (_event, handler) => phoneLink.onChanged(handler),
      onEvent: receive,
      deaf: 'the state of the phone\'s link stays unknown',
    },
    (listening, isCancelled) =>
      listening &&
      readRetried({ tag, cmd: 'phone_link_state', read: phoneLink.state, onAnswer: receive, unread: 'the state of the phone\'s link is unknown', isCancelled }),
  )
}

/** Runs one change and keeps the state it answers. */
export async function changePhoneLink(change: () => Promise<PhoneLinkState>): Promise<PhoneLinkState> {
  const link = await change()
  usePhoneLinkStore.getState().receive(link)
  return link
}

let methodsSent: Promise<unknown> = Promise.resolve()

/** The shell takes the methods as a whole, so one change waits for the one before it: two at once would each undo the other's. */
export function changePhoneMethods(patch: Partial<PhoneLinkMethods>): Promise<PhoneLinkState> {
  const sent = methodsSent
    .catch(() => {})
    .then(() =>
      changePhoneLink(async () => {
        const { methods } = usePhoneLinkStore.getState().link ?? (await phoneLink.state())
        return phoneLink.setMethods({ ...methods, ...patch })
      }),
    )
  methodsSent = sent
  return sent
}
