// Where the focus goes in a library slot when what had it goes: to the slot's list, not to the page's body (ADR-0569). A rename does that to the
//   detail or editor of the old path, some time after the person went on to it by Tab or a press.

import { useLayoutEffect, type RefObject } from 'react'

import { LIBRARY_SLOT_ATTR } from '../../commands/focusScope'
import { focusOnBody, returnFocus } from '../../components/ui/returnFocus'
import { useTabShown } from '../../components/ui/tabShown'

/** For what is mounted anew for another item: a focus inside `ref` as it goes is given to the list, unless something else took it meanwhile. */
export function useFocusToList(ref: RefObject<HTMLElement | null>): void {
  const tabShown = useTabShown()
  useLayoutEffect(() => {
    const el = ref.current
    // The cleanup runs while the element is still in the page, with the focus in it.
    return () => {
      if (!tabShown || !el?.contains(document.activeElement)) return
      const list = el.closest(`[${LIBRARY_SLOT_ATTR}]`)?.querySelector<HTMLElement>('[data-library-list-body]')
      queueMicrotask(() => {
        if (focusOnBody()) returnFocus(null, null, () => list ?? null)
      })
    }
  }, [ref, tabShown])
}
