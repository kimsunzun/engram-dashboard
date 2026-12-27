// What the daemon refuses a phone: the page's copy of the rows marked `Refused` in `crates/engram-dashboard-daemon/src/phone/rights.rs`, which decides
//   (`pcOnly.test.ts` compares the two). A phone's page shows no control for these; a call that comes all the same is answered here, in the page's
//   words instead of the daemon's.
// ADR-0553

import { isPhone } from '../device/phone'
import { t } from '../i18n'
import { BusCommandError } from './agentClient'

export const PC_ONLY_COMMANDS: ReadonlySet<string> = new Set([
  'peer.add',
  'peer.approve',
  'peer.deny',
  'peer.setNetwork',
  'peer.regenerateKey',
  'phone.add',
  'phone.setAccess',
  'phone.rename',
  'phone.remove',
  'phone.ignore',
])

/** The refusal of `command` on this device, or `null` when it may be sent. */
export function pcOnlyRefusal(command: string): BusCommandError | null {
  if (!PC_ONLY_COMMANDS.has(command) || !isPhone()) return null
  return new BusCommandError({ code: 'UNSUPPORTED', message: t('phone.onlyOnPc') })
}
