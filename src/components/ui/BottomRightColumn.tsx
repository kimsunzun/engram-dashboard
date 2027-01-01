// A column of popups at the window's bottom right, mounted once per window (`App`, which renders the main and the pop-out
//   windows alike). It owns the place only; each item owns its look, focus and lifetime. The column takes no pointer itself —
//   only its items do — so the layout under its empty part stays usable. It is capped at the window's height and scrolls through
//   the ScrollArea seam (ADR-0053 — wheel over an item, or an item scrolling itself into view); its scrollbar shows while it
//   scrolls but takes no pointer either.

import { createContext, useContext, useEffect, useState, useSyncExternalStore, type ReactNode } from 'react'

import { ScrollArea } from './scroll-area'

/** One column item: `render` draws it, `order` places it — lower first, from the top of the column (the corner is the bottom). */
export interface ColumnItem {
  id: string
  order: number
  render: () => ReactNode
}

const items = new Map<string, ColumnItem>()
const listeners = new Set<() => void>()
let snapshot: readonly ColumnItem[] = []

function publish(): void {
  snapshot = [...items.values()].sort((a, b) => a.order - b.order)
  for (const listener of listeners) listener()
}

/**
 * The column's one seam: puts `item` in the column (an item of the same id is replaced); the returned function takes it out.
 * The passing notices (`NoticeStack.tsx`) and the launch notices (`src/components/launch/LaunchNoticePopup.tsx`) register here; the ADR-0452
 * background-work popup joins the same column through this call after the S52 merge, with its own `order`.
 */
export function registerColumnItem(item: ColumnItem): () => void {
  items.set(item.id, item)
  publish()
  return () => {
    if (items.get(item.id) !== item) return
    items.delete(item.id)
    publish()
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

/** Marks the column's element — an item can tell focus inside the column from focus in the window behind it. */
export const BOTTOM_RIGHT_COLUMN_ATTR = 'data-bottom-right-column'

const ColumnViewport = createContext<HTMLElement | null>(null)

/** The column's scrolling element (`null` until mounted) — what an item measures "in view" against. */
export function useColumnViewport(): HTMLElement | null {
  return useContext(ColumnViewport)
}

/** This window's last element outside the column that held the focus. */
let focusOutside: HTMLElement | null = null

function trackFocusOutside(e: FocusEvent): void {
  if (e.target instanceof HTMLElement && e.target.closest(`[${BOTTOM_RIGHT_COLUMN_ATTR}]`) === null) focusOutside = e.target
}

/** Where an item that closes sends the focus back to; `null` = nothing outside has had it since the column came. */
export function lastFocusOutsideColumn(): HTMLElement | null {
  return focusOutside
}

export function BottomRightColumn() {
  const shown = useSyncExternalStore(subscribe, () => snapshot)
  const [viewport, setViewport] = useState<HTMLElement | null>(null)
  useEffect(() => {
    document.addEventListener('focusin', trackFocusOutside, true)
    return () => document.removeEventListener('focusin', trackFocusOutside, true)
  }, [])
  return (
    <div
      {...{ [BOTTOM_RIGHT_COLUMN_ATTR]: '' }}
      className="pointer-events-none fixed right-3 bottom-3"
      // Above the notice bands (`NoticeOverlay`, 40), below modals (`Modal`, 50).
      style={{ zIndex: 45 }}
    >
      <ScrollArea ref={setViewport} viewportClassName="max-h-[calc(100vh-1.5rem)]">
        <ColumnViewport.Provider value={viewport}>
          <div className="flex flex-col items-end gap-2">
            {shown.map((item) => (
              <div key={item.id} className="pointer-events-auto flex flex-col items-end gap-2">
                {item.render()}
              </div>
            ))}
          </div>
        </ColumnViewport.Provider>
      </ScrollArea>
    </div>
  )
}
