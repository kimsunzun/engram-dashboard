// ★Role★: human click, palette, keybinding and LLM all pass through the same command and id (§5 single control surface, ADR-0055); the menu never calls the store directly (ADR-0064 invariant).
// ★One menu component★ (ADR-0064 §5): content (AgentList, etc.) no longer owns its own pane menu.

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { CSSProperties, RefObject, SyntheticEvent } from 'react'

import type { KeybindingsClient } from '../../api/keybindingsClient'
import { fireAndForget } from '../../commands/dispatch'
import type { CommandArgs } from '../../commands/registry'
import type { ResolvedSlotMenuItem, SlotMenuCtx } from '../../commands/slotMenu'
import { useLanguage } from '../../i18n/react'
import { innermostAreaElement, SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { useKeyLabels, usePlaceChain, type PlaceTarget } from '../../keymap/labels'
import { registerOpenPopup } from '../../keymap/openPopups'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'

/** Keeps the menu from sitting flush against the window edge. */
const MENU_MARGIN = 4

/** The menu and the flyout are never wider than the window (their titles wrap), so placement can keep them inside it. */
const MENU_MAX_WIDTH = `calc(100vw - ${2 * MENU_MARGIN}px)`

/**
 * Gap between the anchor (opening point) and the menu rectangle — ★larger than the double-click recognition radius★ (ADR-0143 decision 4). Windows treats a second click inside a rectangle around the first as a double-click; its width/height are `SM_CXDOUBLECLK`/`SM_CYDOUBLECLK` (default 4px), so the radius is 2px — 4x here covers a user-doubled tolerance (registry `DoubleClickWidth`).
 * With gap 0 the anchor would sit flush against the menu corner, and double-clicking an empty slot would land the second click on an item and run it — in a lower slot the menu flips upward so `Close` ends up under the cursor, and the layout is not on disk so it cannot be undone.
 */
export const ANCHOR_GAP = 8

/**
 * Prevents the menu being cut off at the window edge (Bug1). The anchor stays `ANCHOR_GAP` outside the menu whichever way it is placed.
 */
export function clampMenuPosition(
  x: number,
  y: number,
  w: number,
  h: number,
  vw: number,
  vh: number,
): { top: number; left: number } {
  return { top: placeAlongAxis(y, h, vh), left: placeAlongAxis(x, w, vw) }
}

// ★Flip, do not push★: pushing moves the anchor *inside* the menu and puts an item under the cursor; an empty slot opens the same menu on left-click (ADR-0141·0142), so one double-click would run the item under the cursor (Close removes the slot). Flipping keeps the anchor outside in any direction.
// ★ANCHOR_GAP is added in both directions (ADR-0143 decision 4)★: merely touching the corner lets a double-click's second click land on an item — the gap is applied in this one helper so both axes and directions share the rule.
// Only when it still leaves the screen after flipping (menu larger than the viewport) does it fall back to pushing — "stays on screen" then beats the anchor rule.
function placeAlongAxis(anchor: number, size: number, viewport: number): number {
  const forward = anchor + ANCHOR_GAP
  if (forward + size <= viewport) return forward
  const flipped = anchor - ANCHOR_GAP - size
  if (flipped >= 0) return flipped
  return Math.max(MENU_MARGIN, Math.min(anchor, viewport - size - MENU_MARGIN))
}

export function flyoutPosition(
  anchorLeft: number,
  anchorRight: number,
  anchorTop: number,
  fw: number,
  fh: number,
  vw: number,
  vh: number,
): { top: number; left: number } {
  const fitsRight = anchorRight + fw <= vw
  const fitsLeft = anchorLeft - fw >= MENU_MARGIN
  // Neither side fits: the wider one, so that pulled into the window below it covers as little of its row as it can.
  const left = fitsRight
    ? anchorRight
    : fitsLeft || anchorLeft > vw - anchorRight
      ? anchorLeft - fw
      : anchorRight
  // Pulled into the window when it still overflows (its width is capped at the window's, `MENU_MAX_WIDTH`).
  const clampedLeft = Math.max(MENU_MARGIN, Math.min(left, Math.max(MENU_MARGIN, vw - fw - MENU_MARGIN)))
  const top =
    anchorTop + fh > vh ? Math.max(MENU_MARGIN, Math.min(anchorTop, vh - fh - MENU_MARGIN)) : anchorTop
  return { top, left: clampedLeft }
}

/**
 * ADR-0531: focus back to `opener` when it can take it — connected, not the body, no `[inert]` ancestor — and only if it did take it
 * (a disabled or hidden element refuses); otherwise to a `[tabindex="-1"]` descendant of `frame` (a rich slot's root), if any;
 * otherwise focus is left where it is. Shared by both menus and the agent monitoring picker.
 */
export function returnFocus(opener: Element | null, frame: Element | null): void {
  if (opener instanceof HTMLElement && opener !== document.body && opener.isConnected && opener.closest('[inert]') === null) {
    opener.focus()
    if (document.activeElement === opener) return
  }
  frame?.querySelector<HTMLElement>('[tabindex="-1"]')?.focus()
}

/**
 * ADR-0530, ADR-0533: a menu that takes the focus — the slot menu and the agent-tree row menu — and registers as an open popup while open. Call it in a component mounted only while the menu
 * is open, with `ref` on the menu element (`tabIndex` -1, carrying `data-engram-overlay`). On mount it focuses the menu itself, not its
 * first item (a container row opens its flyout on focus); a `focusin` outside the menu closes it; its `popup` area row runs
 * `popup.close`, which this provides; a press outside it closes it too. Once the focus has landed in it, it is also a registered open
 * popup (its own owner, no terminal or text input in it), so the `global` Esc row still closes it when its focused element went away
 * and focus fell to the body without a `focusin` (a removed row, a hidden tab); every close here leaves the registry at once, before
 * the parent's close commits. On unmount focus goes back to what had it before the menu opened ([`returnFocus`], the slot's frame as fallback) only while focus is still inside the menu or on
 * the body, so an item that moved focus itself (the rename field it mounted) keeps it. Returns that focus return, for an item to run
 * before it acts.
 */
export function useMenuFocus(ref: RefObject<HTMLElement | null>, onClose: () => void): () => void {
  // Read in render, before the menu takes the focus.
  const [opener] = useState(() => document.activeElement)
  const frame = useRef<Element | null>(null)
  const latestClose = useRef(onClose)
  latestClose.current = onClose
  useEffect(() => {
    const menu = ref.current
    if (!menu) return
    frame.current = menu.closest(SLOT_FRAME_SELECTOR)
    menu.focus()
    let unregister: (() => void) | null = null
    const dismiss = () => {
      unregister?.()
      latestClose.current()
    }
    // ADR-0533: only a menu the focus landed in meets the registration conditions (ADR-0530 C26).
    if (menu.contains(document.activeElement)) unregister = registerOpenPopup(menu, dismiss)
    const onFocusIn = (e: FocusEvent) => {
      if (!menu.contains(e.target as Node)) dismiss()
    }
    // Presses inside the menu are exempt, so an item's mousedown does not close it before its click runs. Capture phase — pressing the
    //   window-drag area never reaches the bubble phase (`layout/titleRow/dragRegion.ts`).
    const onDown = (e: MouseEvent) => {
      if (!menu.contains(e.target as Node)) dismiss()
    }
    document.addEventListener('focusin', onFocusIn)
    document.addEventListener('mousedown', onDown, true)
    const release = provideWidgetHandler(menu, 'popup.close', dismiss)
    return () => {
      document.removeEventListener('focusin', onFocusIn)
      document.removeEventListener('mousedown', onDown, true)
      release()
      unregister?.()
      // Runs after the menu left the DOM, so focus that was inside it is on the body by now.
      const active = document.activeElement
      if (active === null || active === document.body || menu.contains(active)) returnFocus(opener, frame.current)
    }
  }, [ref, opener])
  return () => returnFocus(opener, frame.current)
}

interface SlotContextMenuProps {
  x: number
  y: number
  /** Items already sorted by group·order and registry-resolved (buildSlotMenu output). */
  items: ResolvedSlotMenuItem[]
  ctx: SlotMenuCtx
  onClose: () => void
  /** The keybindings whose keys the items show — a test plugs in a fake here (ADR-0012); production uses the window's client. */
  keybindings?: KeybindingsClient
}

/** The leaf's border element (`LayoutLeaf.tsx` `data-slot-border`) — it holds the slot's content and then this menu. */
function slotBorderOf(menu: Element): Element | null {
  return menu.closest('[data-slot-border]')
}

/**
 * The place whose keys the items show (R12): the slot content's innermost keyboard area (a terminal's `.xterm`, the graph canvas, a
 * chat root, the agent tree), else the content root (the border's first child), else the slot's frame.
 */
function slotPlaceOf(menu: Element): Element | null {
  const first = slotBorderOf(menu)?.firstElementChild
  const content = first && first !== menu ? first : null
  return (content && innermostAreaElement(content)) ?? content ?? menu.closest(SLOT_FRAME_SELECTOR)
}

/** The slot (and its agent) the menu was opened on — a key acts on it only with these values, from the row or the slot's chain. */
function slotTarget(ctx: SlotMenuCtx): PlaceTarget {
  return {
    slotId: { value: ctx.slotId },
    ...(ctx.viewId ? { viewId: { value: ctx.viewId } } : {}),
    ...(ctx.agentId ? { agentId: { value: ctx.agentId } } : {}),
  }
}

export default function SlotContextMenu({ x, y, items, ctx, onClose, keybindings }: SlotContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null)
  const restoreFocus = useMenuFocus(ref, onClose)
  // R12: each item shows the key that would run its command in the slot the menu was opened on; a keybindings change redraws the
  //   open menu too (it subscribes as any reader does).
  const labels = useKeyLabels(keybindings)
  // The content can be replaced under the open menu (LayoutLeaf swaps it), so the place is read again when the border's tree changes.
  const chain = usePlaceChain(ref, slotPlaceOf, slotBorderOf)
  const target = slotTarget(ctx)
  const keyOf = (id: string) => labels(id, chain, target)
  const shownKeys = items.flatMap(item => item.children ?? [item]).map(item => keyOf(item.id) ?? '').join('\n')
  const run = (id: string) => runItem(id, ctx, onClose, restoreFocus)
  const [pos, setPos] = useState<{ top: number; left: number }>({ top: y, left: x })
  // ADR-0373: a language switch changes the titles and so the menu size — measure again.
  const lang = useLanguage()

  // ★Position correction before paint (Bug1)★: useLayoutEffect avoids a visual jump (measuring needs the mount, so up to one frame of re-layout is accepted).
  useLayoutEffect(() => {
    if (!ref.current) return
    const rect = ref.current.getBoundingClientRect()
    setPos(clampMenuPosition(x, y, rect.width, rect.height, window.innerWidth, window.innerHeight))
    // items.length is in deps: if the item count changes while the menu stays open at the same x/y, the height changes and needs re-measuring (`items` is a new array every render, so length is a stable trigger). The shown keys change the width.
  }, [x, y, items.length, lang, shownKeys])

  // ★Its role is drawing only — there is no keyboard navigation (arrows, Home/End, type-ahead)★ (known gap · this whole menu).
  return (
    <div
      ref={ref}
      role="menu"
      tabIndex={-1}
      // ADR-0526: the keymap's `popup` area marker (`src/keymap/areas.ts`) — Esc in the menu runs its `popup.close` row. ADR-0237: also
      //   keeps the chat area's Esc from interrupting the turn while the menu is up (`agent.interrupt`'s `when`, `agentCommands.ts`).
      data-engram-overlay="1"
      style={{
        position: 'fixed',
        top: pos.top,
        left: pos.left,
        background: 'var(--bg-secondary)',
        border: '1px solid var(--border)',
        borderRadius: '4px',
        zIndex: 1000,
        minWidth: '150px',
        // Its natural width wherever it sits: a fixed box with no width shrinks to the room left of the window edge, so a menu measured
        //   near the right edge would never flip (the keys widen it).
        width: 'max-content',
        maxWidth: MENU_MAX_WIDTH,
        boxShadow: '0 2px 8px rgba(0,0,0,0.3)',
        fontFamily: 'var(--font-ui)',
        fontSize: '12px',
        outline: 'none',
      }}
    >
      {items.map(item => (
        <div key={item.id} role="none">
          {item.separatorBefore && (
            <div role="separator" style={{ height: '1px', background: 'var(--border)', margin: '2px 0' }} />
          )}
          <MenuRow item={item} ctx={ctx} run={run} keyOf={keyOf} />
        </div>
      ))}
    </div>
  )
}

const ROW_STYLE: CSSProperties = { padding: '6px 12px', cursor: 'pointer', color: 'var(--text)' }
function highlightOn(e: SyntheticEvent<HTMLElement>) {
  e.currentTarget.style.background = 'color-mix(in srgb, var(--accent) 20%, transparent)'
}
function highlightOff(e: SyntheticEvent<HTMLElement>) {
  e.currentTarget.style.background = 'transparent'
}

const DISABLED_ROW_STYLE: CSSProperties = { ...ROW_STYLE, cursor: 'default', opacity: 0.4 }

// ★The execution bag = slot coordinates + slot content only★ — pick fields so that fields added to ctx for menu-state verdicts are not passed on. The caller's identity is not carried either: `__engramCmd` can build the same bag, so the argument value cannot be the caller verdict (`registry.ts` `humanOnly` doc — the closing axis is the caller).
function commandArgs(ctx: SlotMenuCtx): CommandArgs {
  return { viewId: ctx.viewId, slotId: ctx.slotId, agentId: ctx.agentId, content: ctx.content }
}

function runItem(id: string, ctx: SlotMenuCtx, onClose: () => void, restoreFocus: () => void) {
  // ADR-0531: focus goes back to the menu's opener before the item runs, so a command that records the focused element (the agent
  //   monitoring picker's store) records the opener, not this menu.
  restoreFocus()
  // ADR-0064/0055: reuse the palette/keybinding/LLM helper — do not re-implement the sync throw, async reject and thenable-swallow safety net.
  fireAndForget(id, commandArgs(ctx))
  onClose()
}

// ★Called during render, so a throw must not escape★ (fail-loud but crash-free, as slotMenu FIX-1) — without an error boundary one contribution's throw blanks the screen. Verdict failure = off · disabled.
function evaluate(item: ResolvedSlotMenuItem, what: 'checked' | 'enabled', fn: () => boolean): boolean {
  try {
    return fn()
  } catch (err) {
    console.error(`[SlotContextMenu] ${what} verdict failed — drawing "${item.id}" as ${what === 'checked' ? 'off' : 'disabled'}:`, err)
    return false
  }
}

interface RowProps {
  item: ResolvedSlotMenuItem
  ctx: SlotMenuCtx
  run: (id: string) => void
  /** The key label an item's command shows (`null` = none). */
  keyOf: (id: string) => string | null
}

/** One action row — top level and submenu children draw the same thing; its key, if any, right-aligned (VS Code). */
function LeafRow({ item, ctx, run, keyOf }: RowProps) {
  const checkedFn = item.checked
  const enabledFn = item.enabled
  const checked = checkedFn ? evaluate(item, 'checked', () => checkedFn(ctx)) : undefined
  const enabled = enabledFn ? evaluate(item, 'enabled', () => enabledFn(ctx)) : true
  const key = keyOf(item.id)
  return (
    <div
      data-slot-menu-item={item.id}
      {...(checked === undefined ? { role: 'menuitem' } : { role: 'menuitemcheckbox', 'aria-checked': checked })}
      {...(enabled ? {} : { 'aria-disabled': true, 'data-slot-menu-disabled': '' })}
      style={{ ...(enabled ? ROW_STYLE : DISABLED_ROW_STYLE), display: 'flex', alignItems: 'center', gap: '12px' }}
      onMouseEnter={enabled ? highlightOn : undefined}
      onMouseLeave={enabled ? highlightOff : undefined}
      onClick={e => {
        e.stopPropagation()
        if (enabled) run(item.id)
      }}
    >
      <span>
        {checked !== undefined && (
          <span aria-hidden="true" style={{ display: 'inline-block', width: '1.2em' }}>
            {checked ? '✓' : ''}
          </span>
        )}
        {item.title}
      </span>
      {key !== null && (
        <span data-slot-menu-key="" style={{ marginLeft: 'auto', opacity: 0.6, whiteSpace: 'nowrap' }}>
          {key}
        </span>
      )}
    </div>
  )
}

/** Children run through the same dispatch path as a leaf (§5 — a submenu is presentation only). */
function MenuRow({ item, ctx, run, keyOf }: RowProps) {
  const isContainer = !!item.children && item.children.length > 0
  const rowRef = useRef<HTMLDivElement>(null)
  const flyoutRef = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)
  const [flyoutPos, setFlyoutPos] = useState<{ top: number; left: number } | null>(null)
  // ADR-0373: a language switch redraws the row, so the flyout below is measured again.
  useLanguage()

  // Measured after every render, not on chosen deps: the row moves and widens with the parent menu (its re-clamp, its keys, its titles)
  //   and the flyout with its children's keys. Equal coordinates keep the state, so this settles.
  useLayoutEffect(() => {
    if (!isContainer || !open || !rowRef.current || !flyoutRef.current) return
    const anchor = rowRef.current.getBoundingClientRect()
    const fly = flyoutRef.current.getBoundingClientRect()
    const next = flyoutPosition(anchor.left, anchor.right, anchor.top, fly.width, fly.height, window.innerWidth, window.innerHeight)
    setFlyoutPos(prev => (prev !== null && prev.top === next.top && prev.left === next.left ? prev : next))
  })

  if (!isContainer) return <LeafRow item={item} ctx={ctx} run={run} keyOf={keyOf} />

  return (
    <div
      ref={rowRef}
      // cdp/tests identify the container by data-attr.
      data-slot-menu-container={item.id}
      role="none"
      style={{ position: 'relative' }}
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => {
        setOpen(false)
        setFlyoutPos(null)
      }}
    >
      <div
        role="menuitem"
        aria-haspopup="menu"
        aria-expanded={open}
        style={{ ...ROW_STYLE, display: 'flex', justifyContent: 'space-between', gap: '12px', alignItems: 'center' }}
        tabIndex={0}
        onFocus={() => setOpen(true)}
        onMouseEnter={highlightOn}
        onMouseLeave={highlightOff}
      >
        <span>{item.title}</span>
        <span style={{ opacity: 0.6 }}>▶</span>
      </div>
      {open && (
        <div
          ref={flyoutRef}
          data-slot-menu-flyout={item.id}
          role="menu"
          style={{
            position: 'fixed',
            top: flyoutPos?.top ?? 0,
            left: flyoutPos?.left ?? 0,
            // Hidden before measuring (flyoutPos=null) to hide the jump (shown after clamping).
            visibility: flyoutPos ? 'visible' : 'hidden',
            background: 'var(--bg-secondary)',
            border: '1px solid var(--border)',
            borderRadius: '4px',
            zIndex: 1001,
            minWidth: '150px',
            width: 'max-content',
            maxWidth: MENU_MAX_WIDTH,
            boxShadow: '0 2px 8px rgba(0,0,0,0.3)',
          }}
        >
          {item.children!.map(child => (
            <LeafRow key={child.id} item={child} ctx={ctx} run={run} keyOf={keyOf} />
          ))}
        </div>
      )}
    </div>
  )
}
