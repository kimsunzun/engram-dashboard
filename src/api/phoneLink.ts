// The phone's own settings, kept by its shell (`src-tauri/src/mobile/link/invokes.rs`): the PC it uses, its ID, its connection methods. They need no PC and
//   no connection. Every call answers the state after it; a refused one rejects with the shell's text and has changed nothing.
// ADR-0551

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import type { PhoneLinkMethods } from '../../src-tauri/bindings/PhoneLinkMethods'
import type { PhoneLinkState } from '../../src-tauri/bindings/PhoneLinkState'

export const EVT_PHONE_LINK_CHANGED = 'phone-link-changed'

/** The PC as the person types it; `address` = `ip:port`, empty = found by the methods. */
export interface PhonePc {
  id: string
  name: string
  address: string
}

export const phoneLink = {
  state: () => invoke<PhoneLinkState>('phone_link_state'),
  setPc: ({ id, name, address }: PhonePc) =>
    invoke<PhoneLinkState>('phone_link_set_pc', { id, name, address: address.trim() === '' ? null : address.trim() }),
  removePc: () => invoke<PhoneLinkState>('phone_link_remove_pc'),
  askAgain: () => invoke<PhoneLinkState>('phone_link_ask_again'),
  newId: () => invoke<PhoneLinkState>('phone_link_new_id'),
  setMethods: (methods: PhoneLinkMethods) => invoke<PhoneLinkState>('phone_link_set_methods', { methods }),
  onChanged: (cb: (state: PhoneLinkState) => void) => listen<PhoneLinkState>(EVT_PHONE_LINK_CHANGED, e => cb(e.payload)),
}
