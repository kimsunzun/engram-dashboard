// Fixtures of the phone's side of the link, for the tests of its page and of the words for its connection.

import type { PhoneLinkPc } from '../../../../../src-tauri/bindings/PhoneLinkPc'
import type { PhoneLinkState } from '../../../../../src-tauri/bindings/PhoneLinkState'

export const PHONE_ID = 'e'.repeat(56) + '0a1b2c3d'
export const PC_ID = 'b'.repeat(56) + '12345678'

export function thePc(over: Partial<PhoneLinkPc> = {}): PhoneLinkPc {
  return { id: PC_ID, name: 'desk', address: null, connected_before: false, ...over }
}

/** A phone that uses `thePc()`, with a network and its endpoint up. */
export function phoneState(over: Partial<PhoneLinkState> = {}): PhoneLinkState {
  return {
    version: 1,
    id: PHONE_ID,
    id_changed: false,
    pc: thePc(),
    methods: { lan: true, relay_on: false, relay: 'default' },
    endpoint: 'up',
    endpoint_error: null,
    online: true,
    failed_tries: 0,
    problem: null,
    ...over,
  }
}
