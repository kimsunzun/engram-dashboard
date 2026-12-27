// ADR-0306 — notice band area (below the title bar)
// The layer that covers the layout with notices without pushing it: the work happens in a fixed arrangement, so a notice must not push it on appearing, and covering the canvas top is acceptable — a notice closes with ✕. Several stack and overflow scrolls (ADR-0276 · connection band = ADR-0277).
// ★The title bar is not covered★ — covered window buttons · draggable area would leave the window neither movable nor closable. So the call site passes this layer as `WindowLayout`'s `notices` to attach it to the canvas area below the title bar (T-66).
// Every non-popup notice (band) goes on this layer and its height equals the drawn notice rows — which events are bands vs popups is ADR-0180 decision 2.
// ADR-0287
// ★The positioning reference is laid by the call site★ — this layer attaches to the very top of the nearest positioned ancestor; the call site supplies one, and this layer does not change its size (out of flow).

import type { ReactNode } from 'react'

import { TabMoveNotice } from '../../device/TabMoveNotice'
import { ScrollArea } from '../ui/scroll-area'
import { CreateFailureNotices } from './CreateFailureNotices'
import { KeybindingsFileNotice, KeyFailureNotices } from './KeybindingNotices'

/**
 * `children` = the notices to stack, in order from the top; the bands of a failed "Create agent", of a refused tab move and the
 * keymap's (key-run failures, the keybindings file) follow them in every window, so a call site does not list them. No drawn notice (all `null`) → height 0.
 * ★A notice row must have an opaque background★ — the layer lays none, so the canvas under it would show through.
 * ★The notice's text area must wrap at any position (`wrap-anywhere`)★ — Radix Viewport wraps children in `display: table; min-width: 100%` (`@radix-ui/react-scroll-area` 1.2.11); a long word with no break point (a path) would widen the table beyond the window, clip the horizontal side and push the ✕ off screen (static read — not measured in the GUI).
 */
export default function NoticeOverlay({ children }: { children: ReactNode }) {
  return (
    // ★The position is taken by the wrapping div★ — the Root of Radix ScrollArea plants an inline `position: relative` that a class cannot override.
    // ★The layer's height equals the notice rows★ — a transparent full-height curtain would eat clicks outside the rows. Upper bound = 1/3 of the window height (stacked, 2/3 of the arrangement stays visible). No shadow: the bands' own lines end them, as Chrome's infobar has none (ADR-0546).
    // z 40 = above the split lines · area curtain (z-20) · below the restore modal (z-50 — main only) · menus (1000 and above).
    <div
      data-testid="notice-overlay"
      style={{ position: 'absolute', top: 0, left: 0, right: 0, zIndex: 40 }}
    >
      <ScrollArea viewportClassName="max-h-[33vh]">
        {/* ADR-0542: no gap between rows — the bands' own lines separate them (`NoticeBand`). */}
        <div data-testid="notice-stack" className="flex flex-col">
          {children}
          <CreateFailureNotices />
          <TabMoveNotice />
          <KeyFailureNotices />
          <KeybindingsFileNotice />
        </div>
      </ScrollArea>
    </div>
  )
}
