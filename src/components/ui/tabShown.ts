// Whether the tab around a component is the one its window shows. A tab that stops being shown stays mounted under `display: none`
//   (ADR-0056), but a box in the window's top layer is outside that element, so `FloatingLayer` reads this to go with its tab.
//   React context passes through a portal, so the value reaches the box from the tab it was opened in. `WindowLayout` provides it per
//   tab canvas, and `LayoutLeaf` makes it `false` in a slot hidden behind the one that fills the tab (ADR-0574); with no provider (the
//   launch-block window has no tabs) it is `true`.

import { createContext, useContext } from 'react'

export const TabShownContext = createContext(true)

export function useTabShown(): boolean {
  return useContext(TabShownContext)
}
