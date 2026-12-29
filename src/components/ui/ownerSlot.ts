// Which slot a component is drawn for. A box in the window's top layer is outside its slot's frame, so `FloatingLayer` writes the slot on it — every
//   popup, menu and card has it from there, also one opened from another. React context passes through a portal. `LayoutLeaf` provides it per slot;
//   `null` = no slot (the title row).

import { createContext } from 'react'

import { SLOT_FRAME_SELECTOR } from '../../keymap/areas'

export const OwnerSlotContext = createContext<string | null>(null)

export const OWNER_SLOT_ATTR = 'data-owner-slot'

/** The slot `el` is in, or was opened from; `null` = none. */
export function ownerSlotOf(el: Element | null): string | null {
  const place = el?.closest(`${SLOT_FRAME_SELECTOR}, [${OWNER_SLOT_ATTR}]`)
  return place?.getAttribute(OWNER_SLOT_ATTR) ?? place?.getAttribute('data-slot-id') ?? null
}
