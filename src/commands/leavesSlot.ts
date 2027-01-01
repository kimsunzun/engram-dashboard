// ADR-0512: the `leaves` of the commands that take the panel of the slot named by `slotId` off the page (close, empty, pop out, fill).

import { canonicalUuid } from './args'
import type { CommandArgs, LeaveTarget } from './registry'

/** That slot, by the id the run will use (`requireCoords`), with the coordinates as given; `null` = no slot named (the run itself then throws). */
export function leavesSlot(args?: CommandArgs): LeaveTarget | null {
  return args !== undefined && typeof args.slotId === 'string' ? { slots: [canonicalUuid(args.slotId) ?? args.slotId], args } : null
}
