// TRD S26-window-chrome §7-1 · §7-2 · §7-5: the title row at the very top of the window = tab bar → empty draggable area → settings button → number badge → window buttons. The web only draws — window state is read as window facts (`dock/windowFrame`, pushed by the shell) and changed only by registry commands (`CaptionButtons`).
// ★Tabs shrink first★ — only the tab bar shrinks (`TabBar` root `flex: 1 1 0px`), the rest is fixed, so when the row narrows the tab bar's measured width shrinks and tabs shrink and hide by the Chrome rules (`tabStrip/layout.ts` · R13).
// Draggable area = this row itself (the top margin, except above a tab while maximized — `metrics.ts` `TOP_GAP` · the number badge position — the badge takes no presses) · the empty part of the tab strip (`TabBar`) · the empty draggable area (`dragRegion.ts`). Dimming = the text tokens under `data-window-active` (`styles/theme.css`).
// ★Waiting mode (prewarmed window — ADR-0299) also draws this row, leaving out only the settings button, the number badge and the window buttons (`standby` · `number` = `null`)★ — it is outside the shell window model, so there is no number and window commands cannot find it. Removing the row would remount the tab bar on adoption (the tab bar row node changes — the empty frame clause of `WindowLayout`), and the waiting-time canvas size the shell copies into the model on adoption (`src-tauri/src/pc/spare/mod.rs`) would be off from the screen by the top margin. Loading · boot failure screens also draw this row — with no OS frame it is the only place to move and close the window.
// ADR-0580: ★in full screen the row is hidden, never unmounted★ — the tab bar in it receives the window facts, without which the page would not hear that full screen ended. Its published height is 0 then. Loading · boot failure draw it there too: it is the only way to close that window.
// The minimum window size (§7-7) is computed from what this row drew — ★sent only after the window number is received★ (waiting · loading · boot failure do not send). The shell withdraws the open mark set at window open on that window's next report (head of `src-tauri/src/pc/chrome/book.rs`), but for a prewarmed window the report during waiting and the one after adoption are on the same page and cannot be told apart by sequence number — a waiting-time report would withdraw the adoption-time mark first and the adopted window would not be pulled wider. Widening by the width of a screen without a number (no badge) is the same mismatch.
// ADR-0594: ★the compact row is a mode of this one★ — the same nodes in the same places, so neither the tab bar nor the content is mounted again when it changes. Its minimum window size is still that of the full row (the number badge stays, unseen, to be measured), so a tab that joins never lands in a window too narrow for its row.
// ADR-0599: how the compact row looks, its height included, is the small windows' (`window/compactTitle.ts`), which draw it alike. It draws the line under it itself; under the full row every part draws its own piece, broken at the active tab.
// ADR-0540: ★this row stays usable under a modal★ — the empty draggable area and the window buttons carry `MODAL_LIVE` (a popout's ✕ does not), so the modal stack leaves them and this row alone; the tab bar, the settings button and the badge go inert, and a press on them reaches this row and moves the window. The row publishes its height, which the modal's overlay starts below. ★A new part of this row is blocked under a modal unless it carries `MODAL_LIVE`★.

import {
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
  type CSSProperties,
  type ReactNode,
  type Ref,
} from 'react'

import type { KeybindingsClient } from '../../../api/keybindingsClient'
import { useCoarsePointer } from '../../../device/pointer'
import { MAIN_WINDOW_LABEL } from '../../../store/viewStore'
import { MODAL_LIVE, TITLE_ROW_HEIGHT_VAR } from '../../ui/modalStack'
import { COMPACT_ROW, COMPACT_ROW_H } from '../../window/compactTitle'
import { windowFrame, type WindowFrameSource } from '../dock/windowFrame'
import CaptionButtons from './CaptionButtons'
import { dragProps } from './dragRegion'
import { GRAB_MIN_W, minWindowSize, TITLE_ROW_H } from './metrics'
import { reportMinWindowSize } from './minSizeReport'
import NumberMarker from './NumberMarker'
import SettingsButton from './SettingsButton'

interface TitleRowProps {
  label: string
  /** Visible window number — `null` = not yet (waiting mode · loading · boot failure). The badge and the settings button are not drawn and the minimum window size is not sent. */
  number: number | null
  /** Waiting mode (the empty frame of a prewarmed window) — window buttons are not drawn. Default `false`. */
  standby?: boolean
  /** This window is a pop-out whose only tab holds only the settings slot: its minimum size is larger. Default `false`. */
  // ADR-0587
  settingsWindow?: boolean
  /** Draws nothing but the title (the tab bar's own `compactIcon`), the draggable area and ✕. Default `false`. */
  // ADR-0594
  compact?: boolean
  /** Window facts — receiving (`install`) is attached by the tab bar's drag hook (`pullFrame`). Tests swap it in. */
  frame?: WindowFrameSource
  /** `SettingsButton`'s; only tests swap it in. */
  keybindings?: KeybindingsClient
  /** Row element — the tab bar's drop decision measures the tab bar zone against this whole row (`UseTabDragSourceOptions.titleRow`). */
  ref?: Ref<HTMLDivElement>
  /** This window's tab bar (`TabBar`). */
  children: ReactNode
}

export default function TitleRow({
  label,
  number,
  standby = false,
  settingsWindow = false,
  compact = false,
  frame = windowFrame,
  keybindings,
  ref,
  children,
}: TitleRowProps) {
  const facts = useSyncExternalStore(frame.subscribe, frame.current)
  // Before window facts are received = not maximized · front window · draws buttons (the current OS chrome shape — if it changes after receipt, the tab width changes once).
  const maximized = facts?.maximized ?? false
  const active = facts?.focused ?? true
  const buttons = !standby && (facts?.caption.buttons ?? true)
  const leading = facts?.caption.leading_inset ?? 0
  const zoom = facts?.zoom ?? null
  const hidden = (facts?.fullscreen ?? false) && number !== null
  const coarse = useCoarsePointer()

  // ADR-0540: in the commit that changes the row's height, before paint — an open modal's overlay moves with the row.
  const published = hidden ? 0 : compact ? COMPACT_ROW_H : TITLE_ROW_H
  const before = useRef(published)
  useLayoutEffect(() => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, `${published}px`)
    // What floats beside something in the page is placed again on a window resize, and that event can come before the facts that move the page here.
    if (before.current !== published) window.dispatchEvent(new Event('resize'))
    before.current = published
    return () => {
      document.documentElement.style.removeProperty(TITLE_ROW_HEIGHT_VAR)
    }
  }, [published])

  // ★Layout effect★ — the report must be handed over before the `WindowLayout` first-screen effect (passive) of the same commit, so the first-screen notice waits for it (§7-7). Re-measure when the number · buttons · left margin · main pointer · zoom · being a settings window · compact change and when the badge width changes (digits · font · scale — observed); no number → not sent, nor while the row is hidden: the badge has no width then, and the shell applies a minimum to a normal window only.
  const markerRef = useRef<HTMLSpanElement>(null)
  useLayoutEffect(() => {
    if (number === null || hidden) return
    const measure = (): void =>
      reportMinWindowSize(
        minWindowSize({
          leadingInset: leading,
          markerW: markerRef.current === null ? null : markerRef.current.getBoundingClientRect().width,
          buttons,
          coarse,
          settingsWindow,
        }),
        zoom,
      )
    measure()
    const marker = markerRef.current
    // In environments without an observer such as jsdom, it passes with one measurement.
    if (marker === null || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(measure)
    ro.observe(marker)
    return () => ro.disconnect()
  }, [number, hidden, buttons, leading, coarse, settingsWindow, compact, zoom])

  return (
    <div
      ref={ref}
      data-testid="title-row"
      {...dragProps()}
      data-window-active={active ? 'true' : 'false'}
      data-maximized={maximized ? 'true' : 'false'}
      style={{
        ...(compact ? COMPACT_ROW : FULL_ROW),
        display: hidden ? 'none' : 'flex',
        alignItems: 'flex-end',
        paddingLeft: leading,
      }}
    >
      {children}
      <div data-testid="title-grab-gap" aria-hidden {...dragProps()} {...MODAL_LIVE} style={compact ? COMPACT_GRAB_GAP : GRAB_GAP} />
      {number !== null && !compact && <SettingsButton keybindings={keybindings} />}
      {number !== null && <NumberMarker ref={markerRef} n={number} unseen={compact} />}
      {buttons && (
        <CaptionButtons
          label={label}
          main={label === MAIN_WINDOW_LABEL}
          maximized={maximized}
          snapOverlay={facts?.caption.snap_overlay ?? false}
          closeOnly={compact}
        />
      )}
    </div>
  )
}

const FULL_ROW: CSSProperties = {
  flexShrink: 0,
  height: TITLE_ROW_H,
  boxSizing: 'border-box',
  background: 'var(--tab-bar-bg)',
  fontFamily: 'var(--font-ui)',
  userSelect: 'none',
}

const COMPACT_GRAB_GAP: CSSProperties = {
  flex: `0 0 ${GRAB_MIN_W}px`,
  alignSelf: 'stretch',
  boxSizing: 'border-box',
}
const GRAB_GAP: CSSProperties = { ...COMPACT_GRAB_GAP, borderBottom: '1px solid var(--tab-bar-edge)' }
