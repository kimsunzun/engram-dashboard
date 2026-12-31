//! ScrollArea — the app-wide overlay scroll area seam (ADR-0053).
//!
//! ★Role★: a **swap point** thinly wrapping the Radix ScrollArea (@radix-ui/react-scroll-area) primitive, for the surfaces whose bar floats over the
//!   content: the chat, the terminal output as text, the notice stacks and a few lists and popups. They depend only on this seam and do not handle Radix
//!   Root/Viewport directly; directly exposing the Radix Root is forbidden (ADR-0053 decision).
//!   ★Every other surface scrolls by itself with the system's bar★ (ADR-0602): this viewport breaks what sizes itself by its scroller (the virtual trees
//!   and the table, popups, dialogs). index.css gives those bars, and the terminal's own thumb, the same --scrollbar-* tokens.
//!
//! ★Invariants (do not change — basis ADR-0053 · ADR-0602)★:
//!   - TRUE overlay: native scrollbar hidden (the Radix viewport removes `::-webkit-scrollbar`) + the custom
//!     scrollbar floats absolute over the content with gutter 0 (content width unchanged).
//!   - Appears only while scrolling (type="scroll") · hides after scrollHideDelay (500ms) once scrolling stops. It does not react to
//!     hover (ADR-0053 user decision — resolves the scrollbar showing too early from whole-screen hover). A box cut to a height says
//!     `barInView` instead: there the bar is what tells that there is more (ADR-0602).
//!   - ★Scroll target = ScrollArea.Viewport (not Root)★: the real overflow/scrollTop is the viewport DOM node.
//!     RichSlot/DomSlot's scroll-follow (ADR-0242 — writes to the bottom only while attached) must measure and write this node,
//!     so the ref is forwarded to the Viewport. Aiming at the Root makes scrolling not work (regression warning).
//!   - ★children's absolute overlay attaches to the Root★: only the Root is positioned (relative), and the Viewport and the content
//!     wrapper inside it must not be positioned. That way an `absolute inset-0` veil that children lay on does not scroll
//!     and covers exactly this area — RichSlot's history-wait loading veil relies on this (ADR-0226). Giving the Viewport
//!     a position makes the veil scroll with the content, and giving it to the wrapper shrinks it to the content height.

import { forwardRef, type ReactNode } from 'react'
import * as RadixScrollArea from '@radix-ui/react-scroll-area'

import { isPhone } from '@/device/phone'
import { cn } from '@/lib/utils'
import './scroll-area.css'

/**
 * Lingering before the scrollbar hides after scrolling stops — ADR-0053 requirement (4) "hide after ~0.5s".
 *
 * Also the delay of the panes whose native bar hides (`nativeScrollActivity.ts`, ADR-0602).
 */
export const SCROLL_HIDE_DELAY_MS = 500

export interface ScrollAreaProps {
  children: ReactNode
  className?: string
  viewportClassName?: string
  style?: React.CSSProperties
  viewportStyle?: React.CSSProperties
  /** `-1` lets the caller put the focus on the scrolling box, so the arrow and Page keys scroll it — a popup whose focus would otherwise sit on the frame around it. */
  viewportTabIndex?: number
  /** When a horizontal list/code view appears, extend here (keep the single seam). */
  orientation?: 'vertical' | 'horizontal'
  /** ADR-0602: the bar stays in view while there is more, for a box cut to a height inside something else (not on a phone). It floats over the last
   *  --scrollbar-size px of the right side: the caller keeps text and buttons out of there. */
  barInView?: boolean
  /** Marker to check mount presence and target in cdp eval and tests. */
  'data-testid'?: string
  /** `TOUCH_SELECTS` (`device/presses.ts`). */
  'data-touch-selects'?: string
}

// ADR-0053: the ref is forwarded to the Viewport (the real scroll node) — RichSlot/DomSlot plug scroll-follow (ADR-0242)
//   into this ref (header invariants above).
export const ScrollArea = forwardRef<HTMLDivElement, ScrollAreaProps>(function ScrollArea(
  { children, className, viewportClassName, style, viewportStyle, viewportTabIndex, orientation = 'vertical', barInView = false, ...rest },
  viewportRef,
) {
  // ADR-0602: a phone's bars stay as they were.
  const staysInView = barInView && !isPhone()
  return (
    <RadixScrollArea.Root
      type={staysInView ? 'auto' : 'scroll'}
      // ★scrollHideDelay★: 500ms lingering — vanishing right after scrolling ends feels abrupt, so it is left briefly
      scrollHideDelay={SCROLL_HIDE_DELAY_MS}
      className={cn('relative overflow-hidden', className)}
      style={style}
      data-testid={rest['data-testid']}
      data-touch-selects={rest['data-touch-selects']}
    >
      <RadixScrollArea.Viewport
        ref={viewportRef}
        // ★h-full w-full required★: the Radix Viewport must receive the parent (Root) height for scrolling to appear when the inner content overflows.
        //   The Root gets height as a flex child (min-h-0 flex-1) and the Viewport fills it.
        className={cn('h-full w-full', viewportClassName)}
        style={viewportStyle}
        tabIndex={viewportTabIndex}
      >
        {children}
      </RadixScrollArea.Viewport>
      <RadixScrollArea.Scrollbar
        orientation={orientation}
        // Radix mounts it only while scrolling and unmounts it after scrollHideDelay (type="scroll"), or keeps it while the content overflows (type="auto")
        className="engram-scrollbar"
        data-in-view={staysInView ? '' : undefined}
      >
        <RadixScrollArea.Thumb className="engram-scrollbar-thumb" />
      </RadixScrollArea.Scrollbar>
      <RadixScrollArea.Corner />
    </RadixScrollArea.Root>
  )
})

export default ScrollArea
