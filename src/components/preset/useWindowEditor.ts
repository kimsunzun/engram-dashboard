// What an agent's preset editor needs of a window (or a dialog) it fills, beside `PresetEditor` itself: the first focus and the library re-fetch causes the
//   agent preset slot also holds (window focus, link back, changes — ADR-0426). Call it in the component that renders the editor; `rootRef` = the content's root.

import { useLayoutEffect, type RefObject } from 'react'

import { useLibraryTriggers } from '../../slots/library/useLibraryTriggers'

export function useWindowEditor(rootRef: RefObject<HTMLElement | null>): void {
  // The editor's root takes the focus when nothing in the window holds it — the content's root only stands in until the editor shows.
  //   A layout effect, so it runs before `useLibraryTriggers` registers its focus-entry trigger (a passive effect) — this first
  //   focus is no person's focus entry and re-reads nothing.
  useLayoutEffect(() => {
    const active = document.activeElement
    if (active === null || active === document.body || active === rootRef.current)
      rootRef.current?.querySelector<HTMLElement>('[data-agent-target]')?.focus()
  }, [rootRef])
  useLibraryTriggers(rootRef)
}
