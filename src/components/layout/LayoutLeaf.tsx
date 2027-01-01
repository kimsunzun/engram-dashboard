// ADR-0227: the leaf that draws one slot — the flat renderer (ViewLayoutRenderer) draws leaves side by side under a single root keyed by slot id.
//   Split, close and promote do not change the parent or key, so the leaf and its per-slot memory and terminal survive.
//   A popout has a new slot id and a new webview, so it mounts fresh.

import { memo, useCallback, useEffect, useRef, useState, type CSSProperties, type MouseEvent as ReactMouseEvent, type ReactElement } from 'react'
import { FileQuestionMark, Plus } from 'lucide-react'

import type { LayoutNode, SlotContent, SlotRect } from '../../api/layoutTypes'
import { SLOT_CONTENT_KINDS } from '../../api/slotContentKinds'
import type { AgentInfo, AgentProfile } from '../../api/types'
import { selectView, useCurrentViewId, useViewStore } from '../../store/viewStore'
import { useAgentStore } from '../../store/agentStore'
import TerminalSlot from '../slot/TerminalSlot'
import ShellTerminalSlot from '../slot/ShellTerminalSlot'
import RichSlot from '../slot/RichSlot'
import DomSlot from '../slot/DomSlot'
import UsageSlot from '../slot/UsageSlot'
import ReferenceGraphSlot from '../../slots/reference-graph/ReferenceGraphSlot'
import SettingsSlot from '../../slots/settings/SettingsSlot'
import LibrarySlot from '../../slots/library/LibrarySlot'
import AgentPresetsSlot from '../../slots/agent-presets/AgentPresetsSlot'
import { NoPcAdded } from '../../slots/settings/phoneLink/NoPcAdded'
import { hasNoPc, usePhoneLinkStore } from '../../store/phoneLinkStore'
import AgentList from '../agent/AgentList'
import { isContentSlot } from '../agent/selectOpenTarget'
import { agentPresence, agentTreeName } from '../agent/mergeTreeNodes'
import SlotContextMenu from '../slot/SlotContextMenu'
import { SlotErrorBoundary } from '../slot/SlotErrorBoundary'
import { SlotUnavailableVeil } from '../slot/SlotUnavailableVeil'
import { useUnshownTerminals } from '../slot/unshownTerminals'
import { RuntimeFailurePanel } from '../slot/RuntimePanels'
import { buildSlotMenu } from '../../commands/slotMenu'
import { defaultRenderMode, type RenderMode } from '../slot/renderMode'
import { TOUCH_ROW_PX, useCoarsePointer } from '../../device/pointer'
import { isPhone } from '../../device/phone'
import { longPressSelects } from '../../device/presses'
import SlotMoreButton from '../../device/SlotMoreButton'
import { POPUP_SELECTOR } from '../../keymap/areas'
import { isWindowsPlatform } from '../../keymap/platform'
import type { ContextMenuPlace } from '../ui/ContextMenu'
import { OwnerSlotContext } from '../ui/ownerSlot'
import { SLOT_ROOT_ATTR } from '../ui/returnFocus'
import { TabShownContext, useTabShown } from '../ui/tabShown'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { FAILED_START, giveFocus, terminalInput, textSelectedIn } from './terminalFocus'
import { reportUiMetrics, SLOT_FRAME_BORDER } from './uiMetricsReport'

type SlotNode = Extract<LayoutNode, { type: 'slot' }>
/** Display of an agent slot — the verdict is the ADR-0149 block in SlotBody. `view` = the concrete renderer (a view that is live or kept alive by memory). */
type AgentSlotState = 'view' | 'connecting' | 'stopped' | 'noTarget'

// memo: during a splitter preview a leaf whose rectangle did not change does not redraw its frame (the remap `remapRects` returns that rectangle object unchanged); a leaf with a changed rectangle redraws only the frame (SlotBody). The store subscription updates the leaf regardless of memo.
export default memo(LayoutLeaf)

function LayoutLeaf({
  node,
  rect,
  hidden,
  ringed,
  isForeign,
  viewIdOverride,
}: {
  node: SlotNode
  /** This area's rectangle computed by the shell (normalized to the view) — a preview remap may have been applied; the whole canvas for the slot that fills the tab. */
  rect: SlotRect
  /** Another slot fills the tab: this one stays mounted and is not drawn, as in a hidden tab — its terminal keeps running at the size it has (ADR-0574, ADR-0056). */
  hidden: boolean
  /** The focused slot, if it is a content slot and the tab shows another one to tell it from (ADR-0588 decision 2). */
  ringed: boolean
  /** This slot is in the snapshot's `foreign_slots` — it holds content this version does not know and was loaded as `empty`, but it is not empty. */
  isForeign: boolean
  viewIdOverride?: string | null
}) {
  // ADR-0373: memo boundary over `t()` text — re-render on a language change.
  useLanguage()
  // ★Right-click slot menu state (§5)★: a leaf exists once per slot, so this is that slot's menu coordinates; when open, SlotContextMenu is mounted directly inside this leaf.
  const [contextMenu, setContextMenu] = useState<ContextMenuPlace | null>(null)
  const tabShown = useTabShown()
  // The reference must be stable for SlotBody's memo to hold.
  const closeMenu = useCallback(() => setContextMenu(null), [])
  // ★The View coordinates this menu operates on (ADR-0064)★: lifted here (where ctx is assembled) from the old SlotContextMenu internal fallback.
  const currentViewId = useCurrentViewId()
  const targetViewId = viewIdOverride ?? currentViewId

  // ★Split frame and border (ADR-0227)★: outer frame = the shell rectangle as is + overflow:hidden, no border; position/size rules are computed by `.engram-slot-frame` in index.css from these four custom properties (including rounding).
  //   A border on the frame would exceed the allotted width in a 0–1px area and overlap its neighbour — inner elements are clipped by the frame.
  //   ★Do not apply transform or contain★ — SlotContextMenu is position:fixed in here, so an ancestor's transform breaks their coordinate system.
  const frameStyle: CSSProperties & Record<`--${string}`, number> = {
    '--x0': rect.x0,
    '--y0': rect.y0,
    '--x1': rect.x1,
    '--y1': rect.y1,
    position: 'absolute',
    overflow: 'hidden',
    display: hidden ? 'none' : undefined,
  }
  // ★The ⋮ has a strip of its own above the slot, not a corner over it★: whatever a slot of any kind draws at its top right stays free to press,
  //   and the slot does not have to know. The frame keeps the shell's rectangle; only the border element inside it starts lower.
  const moreAbove = useCoarsePointer() && node.content.type !== 'empty'
  return (
    <div
      className="engram-slot-frame"
      style={frameStyle}
      // Data attributes to identify the slot (a cdp eval counts slots from the DOM). Placed on the frame with the events: cdp recipes and tests fire events at [data-slot-id], and inner clicks bubble here.
      // ADR-0526: `.engram-slot-frame[data-slot-id]` is also the keymap's `slot` area marker and its `slotId` (`src/keymap/areas.ts`).
      data-slot-id={node.id}
      // ADR-0066: content-slot marker for the keymap (`keymap/areas.ts` `chainTargetArgs`) — a key-run command that places content
      //   treats a frame without it (the agent tree) as no target, by the same classifier as the click gate below.
      data-content-slot={isContentSlot(node.content) ? '1' : undefined}
      // ADR-0603: a close of the slot or of what it is in may end the program of this plain terminal (`preset/draftClose.ts` asks).
      data-slot-terminal={node.content.type === 'terminal' ? node.content.terminal_id : undefined}
      // ADR-0066: click-to-focus — clicking the slot pane focuses this slot. viewStore.focusSlot → invoke(focus_slot) → emit(layout:updated), a single control surface (human click = LLM = slot.focus, §5).
      //   ★No optimistic update★: the ring is updated only by the backend emit snapshot (authority = src-tauri, ADR-0035).
      //   ★Bubbling allowed (no stopPropagation/preventDefault)★: do not intercept inner interactions (terminal focus, AgentList buttons, etc.).
      //   ★Control-slot focus excluded — allowlist (ADR-0066 refinement)★: focusSlot is called only for content slots (`isContentSlot`); the tree (agent_list) and later control variants are non-focusable.
      //   The gate is the classifier isContentSlot (allowlist); what "open" may replace is a part of it, in the same file (`selectOpenTarget.ts`).
      //   Without it a left-click on a tree node bubbles to the tree slot pane and focuses the tree slot, and the right-click "open" would overwrite the tree with an agent terminal.
      //   If targetViewId is not yet known (tab state not arrived right after boot) it is a no-op (prevents focus leaking to a wrong view).
      // ADR-0144: a left-click on an empty slot does not open the menu (focus only); the menu is right-click only (onContextMenu below).
      //   It reverted the ADR-0141/0143 left-click opener (a menu on every click was reported as a nuisance) — do not bring it back.
      onClick={e => {
        if (!isContentSlot(node.content)) return
        focusClickedTerminal(e)
        if (targetViewId) void useViewStore.getState().focusSlot(targetViewId, node.id)
      }}
      onMouseDown={focusPressedTerminal}
      // ADR-0064: menu items run only by command id — the menu does not call the store directly, so a human right-click and the LLM share one entry point (§5).
      onContextMenu={e => {
        if (longPressSelects(e)) return
        e.preventDefault()
        setContextMenu({ x: e.clientX, y: e.clientY })
      }}
    >
      {moreAbove && <SlotMoreButton open={contextMenu !== null} onOpen={setContextMenu} />}
      <OwnerSlotContext value={node.id}>
        {/* What a hidden slot has open in the window's top layer goes with it, as with a hidden tab. */}
        <TabShownContext value={tabShown && !hidden}>
          <SlotBody
            node={node}
            ringed={ringed}
            isForeign={isForeign}
            targetViewId={targetViewId}
            contextMenu={contextMenu}
            belowMore={moreAbove}
            onCloseMenu={closeMenu}
          />
        </TabShownContext>
      </OwnerSlotContext>
    </div>
  )
}

/** In a terminal's slot but not its margin: xterm focuses itself, a button takes the focus, the reason of a failed start is text to select, the slot's menu keeps the focus. */
const NO_MARGIN = `.xterm, button, [data-runtime-failure-reason], ${POPUP_SELECTOR}`

/**
 * A press on a terminal's margin — its padding, the rest of a row under its last line, the slot's border — is a press on the terminal: the browser would put the focus
 * on the body. On the press, not the click: the menu a right press opens gives the focus back to what had it then.
 */
function focusPressedTerminal(e: ReactMouseEvent<HTMLElement>): void {
  if ((e.target as Element).closest(NO_MARGIN) !== null) return
  if (giveFocus(terminalInput(e.currentTarget))) e.preventDefault()
}

/**
 * The click of a press that did not give the terminal the focus, though its slot becomes the focused one: xterm's scroll bar makes no mousedown, the reason text of a failed
 * start is left to be selected, and its [Start], also by Enter, stands over the terminal only until the agent runs.
 */
function focusClickedTerminal(e: ReactMouseEvent<HTMLElement>): void {
  const frame = e.currentTarget
  const active = document.activeElement
  if ((frame.contains(active) && active?.closest(FAILED_START) === null) || textSelectedIn(frame)) return
  giveFocus(terminalInput(frame))
}

// ★Does not take the rectangle★: while dragging the splitter only the frame's four custom properties change per frame; taking the rectangle would redraw the slot renderer (terminal, chat) on every change.
const SlotBody = memo(function SlotBody({
  node,
  ringed,
  isForeign,
  targetViewId,
  contextMenu,
  belowMore,
  onCloseMenu,
}: {
  node: SlotNode
  ringed: boolean
  isForeign: boolean
  targetViewId: string | null
  contextMenu: ContextMenuPlace | null
  /** The ⋮ stands above: leave its strip free. */
  belowMore: boolean
  onCloseMenu: () => void
}) {
  // ADR-0373: memo boundary over `t()` text, the slot menu titles included — re-render on a language change.
  useLanguage()
  const renderModeOverride = useViewStore(s => s.renderModeOverride)
  // ★M2 caps branch (ADR-0044)★: the renderer of an agent-assigned slot is chosen by that agent's output caps (already in AgentInfo in the store — a lookup only).
  const agents = useAgentStore(s => s.agents)
  // ADR-0148: an agent reaped from the roster on exit must be told apart from "roster not received yet" — these are the signals.
  const agentsLoaded = useAgentStore(s => s.agentsLoaded)
  // profiles is always an array in the real store, but some unit-test mocks do not fill it → defensive default (same as RichSlot).
  const profiles = useAgentStore(s => s.profiles) ?? []
  const profilesLoaded = useAgentStore(s => s.profilesLoaded) ?? false
  // ★The render target this slot last mounted★ (ADR-0148): after the agent disappears from the roster the same component must keep rendering so the screen stays, but the mode is derived from caps (AgentInfo) and cannot be recomputed then.
  //   A leaf is keyed by slot id, one per slot, so this ref is that slot's memory.
  //   ★The daemon discards the replay ring together with the session on exit★ — once the view is torn down that conversation cannot be revived even by resubscribing; this memory is data preservation, not convenience.
  //   ★Keyed by agentId and dropped on mismatch★ (effect below): merely ignored and left, re-assigning that agent would revive it — remounting an already-unmounted empty view dimmed and subscribing with a reaped agent
  //   (a stopped slot without memory brings up no slot component and draws only the veil — verdict below).
  //   ★It holds only the render mode (ADR-0149 decision 5)★ — no epoch, neither here nor in slot props: the incarnation was removed from the slot's resubscribe trigger (clearing is the subscription's onReset alone).
  //   ★Known limitation★: in the absence span there is no mode derivation, so setRenderMode/clearRenderMode are silently ineffective (the call looks successful).
  //   ★It is of one daemon (ADR-0554)★ — a phone given another PC keeps no view of the first one's agent.
  const lastMountRef = useRef<{ agentId: string; mode: RenderMode; daemon: number } | null>(null)
  const daemon = useAgentStore(s => s.daemon) ?? 0
  const noPc = usePhoneLinkStore(hasNoPc)

  // The slot frame base metrics (TRD §2d) are measured from this leaf's border element — shell area content = frame − this border width. Sent once per webview, and again with another main pointer.
  const borderRef = useRef<HTMLDivElement>(null)
  const coarse = useCoarsePointer()
  useEffect(() => {
    if (borderRef.current !== null) void reportUiMetrics(borderRef.current)
  }, [coarse])

  // ADR-0060: slot occupant = SlotContent tagged union.
  const slotAgentId = node.content.type === 'agent' ? node.content.agent_id : null
  const agent = slotAgentId != null ? (agents.find(a => a.id === slotAgentId) ?? null) : null
  const mode = agent != null ? (renderModeOverride[node.id] ?? defaultRenderMode(agent)) : null

  // ★Write the memory only after commit (effect)★: writing during render lets a **discarded concurrent render** leave an uncommitted mode, and if the agent later disappears the child remounts with that polluted identity, erasing the committed conversation.
  // ★A mismatched memory is dropped here (G2)★: cleared the moment the assignment is no longer this memory's agent — otherwise re-assigning the same agent revives an already-unmounted empty view dimmed.
  // deps are primitives only — the agent object's identity changes on every store update (the written values are the same).
  useEffect(() => {
    if (agent != null && mode != null) {
      lastMountRef.current = { agentId: agent.id, mode, daemon }
      return
    }
    if (lastMountRef.current != null && lastMountRef.current.agentId !== slotAgentId) {
      lastMountRef.current = null
    }
  }, [agent?.id, mode, slotAgentId, daemon]) // eslint-disable-line react-hooks/exhaustive-deps

  // ★Mount a concrete renderer only after caps arrive (ADR-0041 replay ownership)★: the daemon replay fires exactly once from the slot-assign delta (keyed (window,agent)) and not again on a component swap (TerminalSlot→RichSlot).
  //   Showing TerminalSlot before caps and swapping to RichSlot after would mount RichSlot empty and lose the pre-swap bytes forever. So before caps (=AgentInfo) only a neutral placeholder shows (connecting / absence veil / no target below)
  //   and the first concrete renderer mounts after caps are fixed, receiving the assign-time replay intact. (A terminal agent usually has AgentInfo before assign, so this is a transient edge state.)
  // Branch: structured output (NDJSON) = live RichSlot, otherwise TerminalSlot (xterm) (ADR-0002/0044).
  const capsReady = slotAgentId != null && agent != null
  // ★The memory is valid only for the same agent★ — void when the assignment changes (an old mode must not draw a new agent); the actual discard is the effect above (this verdict alone would let it revive on re-assignment).
  const kept =
    lastMountRef.current != null && lastMountRef.current.agentId === slotAgentId && lastMountRef.current.daemon === daemon
      ? lastMountRef.current
      : null
  const renderAs = mode ?? kept?.mode
  const presence = slotAgentId != null ? agentPresence(slotAgentId, agents, profiles) : 'unknown'
  // ADR-0475: a 'stopped' slot whose profile's last failure is a runtime failure shows its reason and a start action instead of the bare veil — with or without a
  //   mount memory (a slot that kept its view draws the same panel inside its renderer — `SlotAbsenceCover`, shared by the terminal, DOM and chat slots).
  const slotProfile = slotAgentId != null ? (profiles.find(p => p.id === slotAgentId) ?? null) : null
  // ★ADR-0149 state verdict — the axis for keeping the view is "has memory"; the display is the table in TRD S21-storage §6-8★
  //   agent present                → as before (caps decide the renderer)
  //   memory + absent              → keep the view (= keepDeadView). Dimming, symbol and input block are the slot component's job.
  //   roster/profile list not received → 「connecting」 — ★only in this case★. Once the list arrives it must move to one of the two below.
  //   profile present + no memory  → absence veil over an empty slot (`SlotUnavailableVeil` — dim + symbol, no text or button); once activated in the tree and listed in the roster it turns into the usual screen.
  //                                  ★Only this no-memory case overturns ADR-0149's reason for rejecting 「unify delete into dimming too」 (「an empty-screen dim is misread」)★ — delete (「no target」) keeps its text.
  //                                  The leaf draws the veil only when it does not bring up the slot component, so there is neither covered content nor duplicated per-slot verdicts (ADR-0149's rejection of a layout-wrapper veil still stands).
  //                                  ADR-0149 (A)'s 「spawn pending is also connecting」 is replaced: right after activation the veil shows briefly before the agent reaches the roster (accepted).
  //   no profile                   → 「no target」. The assignment is left and the menu stays the agent slot menu (「clear」 and 「agent monitoring」 put other content).
  // ★Trust "no profile" only after the list has been received★: refreshProfiles is a one-shot pull with no retry, so failure or delay is possible and presence shows 'unknown'; tearing the view down then while memory exists
  //   would permanently lose the conversation we meant to preserve (the daemon ring is already gone).
  const keepDeadView = agent == null && kept != null && (presence === 'reserved' || !profilesLoaded)
  // ADR-0149
  // ADR-0280
  const agentSlot: AgentSlotState | null =
    slotAgentId == null
      ? null
      : capsReady || keepDeadView
        ? 'view'
        : !agentsLoaded || !profilesLoaded
          ? 'connecting'
          : presence === 'reserved'
            ? 'stopped'
            : 'noTarget'
  const filled = filledSlot(node.content, { slotId: node.id, viewId: targetViewId, daemon, agents, profiles })
  // `?.`: a kind of a later version has no row — it is drawn as an empty slot.
  const lacksPc = noPc && SLOT_CONTENT_KINDS[node.content.type]?.readsPc === true
  // What fills the slot 100% — the centering placeholder style must not break it (ADR-0060/0062).
  const hasContent = agentSlot === 'view' || (filled !== null && !lacksPc)
  return (
    <div
      ref={borderRef}
      // The slot menu reads its key labels' place from the content here, its first child, before the menu (`SlotContextMenu.tsx`).
      data-slot-border=""
      style={{
        position: 'absolute',
        inset: belowMore ? `${TOUCH_ROW_PX}px 0 0` : 0,
        background: 'var(--bg)',
        // Border width always fixed at 1px to remove layout shift on focus move.
        ...SLOT_FRAME_BORDER,
        // ★The focus ring is drawn by the absolute overlay below, not here★: an inset box-shadow on this element was covered by children filling 100% of an overflow:hidden slot (terminal canvas, RichSlot) — only the empty slot showed it. This element is absolute, so it also anchors the overlay.
        boxSizing: 'border-box',
        // With content (terminal/rich): remove margin and alignment so the slot is filled 100% (center alignment would break it).
        // Empty slot: keep the flex that centers the placeholder.
        ...(hasContent
          ? { overflow: 'hidden' }
          : {
              display: 'flex',
              flexDirection: 'column',
              alignItems: 'center',
              justifyContent: 'center',
              color: 'var(--text-muted)',
              fontFamily: 'var(--font-ui)',
              fontSize: '12px',
              gap: '4px',
            }),
      }}
    >
      <SlotErrorBoundary
        slotId={node.id}
        resetKey={`${node.id}:${node.content.type}:${slotAgentId ?? ''}:${renderAs ?? ''}`}
      >
        {node.content.type === 'agent' ? (
          agentSlot === 'connecting' ? noPc ? (
            <NoPcAdded />
          ) : (
            <span className="engram-status-text">{t('agent.connecting')}</span>
          ) : agentSlot === 'stopped' ? (
            // Do not bring up the slot component — no mount memory of that agent (never mounted, or dropped on re-assignment), so nothing to subscribe to or keep. Restart/restore, popout/slot-id remount and A→B→A re-assignment all come here.
            slotProfile?.last_failure === 'RuntimeFailed' ? (
              <RuntimeFailurePanel agentId={slotProfile.id} reason={slotProfile.last_failure_reason} />
            ) : (
              <SlotUnavailableVeil />
            )
          ) : agentSlot === 'noTarget' ? (
            // No profile either (deleted in the tree) — an invalid assignment. ★The conversation being preserved disappearing here is intended★: profile deletion is the user's explicit cleanup, and ADR-0149 fixed the display for that case as text.
            <span className="engram-status-text">{t('agent.noTarget')}</span>
          ) : (
            (() => {
              // ★viewId = node.id (slot id, ADR-0046)★: the slot subscribes by its own slot id — two slots with the same agentId progress independently (bug B). The key is the slot id too (an agent_id key made two slots of one agent share a React key and tangled remounts).
              // ★Do not pass the epoch down here★: the incarnation was removed from the slot's resubscribe trigger; a value passed here would itself be a remount trigger, so the moment the roster reaps on exit it would drop and erase the preserved
              //   conversation **before the replay arrives** (the daemon ring is already gone). Incarnation rotation is judged by the subscription against the authoritative roster and emitted as a clear signal (protocolClient.observeRoster).
              switch (renderAs) {
                case 'dom':
                  // ★DOM mode (§5 observation)★: draws the same output stream as a plain <pre> so CDP eval/innerText can read it (xterm is a canvas).
                  return <DomSlot key={node.id} viewId={node.id} agentId={slotAgentId!} />
                case 'rich':
                  return <RichSlot key={node.id} viewId={node.id} agentId={slotAgentId!} />
                case 'terminal':
                default:
                  return <TerminalSlot key={node.id} viewId={node.id} agentId={slotAgentId!} />
              }
            })()
          )
        ) : lacksPc ? (
          <NoPcAdded />
        ) : filled !== null ? (
          filled
        ) : isForeign ? (
          // TRD S21-storage §6-2: only the shell holds the original — the menu is the empty-slot menu as is, and placing content there erases the original.
          // ADR-0280
          // ★One icon with no text, no veil (ADR-0280 decision 7)★: does not distinguish 「saved by a newer version」 and shows no notice line — like the absence veil's symbol, but this is not a dead agent so no dimming.
          //   The meaning is kept in the name (`aria-label`), the hover tooltip (`title`) and the automation marker (`data-slot-foreign`).
          // Does not cut pointer-events (unlike the `+` below) — the `title` tooltip must receive hover. Click and right-click bubble to the frame; a `role="img"` with no handler or tabIndex is not an interactive role ADR-0143 blocks.
          <span
            data-slot-foreign=""
            role="img"
            aria-label={t('slot.foreignContent')}
            title={t('slot.foreignContent')}
            className="flex"
          >
            <FileQuestionMark className="size-10 text-muted" />
          </span>
        ) : noPc ? (
          <NoPcAdded />
        ) : (
          // ★Pure picture (ADR-0143)★: the target is the slot container. A handler, tabIndex or role on the icon would overlap the container's left-click so the menu opens twice, and revive a menu path that cannot be left by keyboard.
          //   pointer-events is cut so a click on the icon also reaches the slot — inline rather than a utility class because this cut is a behavior contract (a class rule cannot override it, and it is verified as a computed value even without Tailwind).
          <Plus className="size-11 text-muted" style={{ pointerEvents: 'none', opacity: 'var(--empty-slot-icon-opacity)' }} />
        )}
      </SlotErrorBoundary>
      {/* ADR-0571 decision 4: the slot's own root, F6's last resort (`enterSlot`) — whatever the slot shows, or fails to show, the focus can be here.
          ADR-0143: not on the empty slot's icon, and it takes no pointer, so a press falls through to the slot and puts the focus nowhere.
          The key: other content is another root, so an agent that a command puts into an empty slot gets no focus (ADR-0577 decision 3); for one a person
          chose `ShownTabFocus` gives it. */}
      <div
        key={node.content.type}
        tabIndex={-1}
        {...{ [SLOT_ROOT_ATTR]: node.content.type }}
        style={{
          position: 'absolute',
          inset: 0,
          pointerEvents: 'none',
          ...(isContentSlot(node.content) ? { outline: 'none' } : {}),
        }}
        // A control slot never has the ring (ADR-0588), so there the lists' focus line shows, inside the slot's clipped edge. A content slot has no line
        //   of its own: the ring marks it where there is another to tell it from, and alone it shows nothing.
        className="-outline-offset-2 focus-visible:[outline:var(--row-focus-outline)]"
      />
      {contextMenu && (
        // ADR-0064: unified slot menu — buildSlotMenu(content.type) deterministically sorts and resolves command references (content-specific ∪ common '*') into items and passes ctx (viewId/slotId/agentId/content);
        //   command.run flows through those to the backend-authoritative path (viewStore/agentClient) (§5). The content kind is the visibility gate.
        <SlotMenu
          anchor={contextMenu}
          node={node}
          targetViewId={targetViewId}
          slotAgentId={slotAgentId}
          onClose={onCloseMenu}
        />
      )}
      {ringed && (
        // ADR-0588: its colours are `--slot-focus-ring` (theme.css), 3:1 or more on the page and on a terminal in every theme.
        // ADR-0280
        // ★The ring color must not vary with slot state★ — so the ring stands above the absence veil (z-20, whether the leaf or the slot component draws it) and the veil does not dim it. Two premises: no ancestor of the veil under this element has a z-index above 20,
        //   and the ring is this element's last child — then z is equal and the ring, later in tree order, is on top. Below the connection notice (z 40) and menus (`components/ui/layers.ts`).
        // pointer-events is cut so clicks and menus still reach the slot.
        <div
          data-slot-focus-ring=""
          style={{
            position: 'absolute',
            inset: 0,
            pointerEvents: 'none',
            boxShadow: 'var(--slot-focus-ring)',
            zIndex: 20,
          }}
        />
      )}
    </div>
  )
})

/**
 * What a slot of this kind draws — null for an empty slot and for an agent slot, which `SlotBody` draws itself. A kind without a case here does
 * not compile; one this page does not know (a later version's) is null too.
 */
// ADR-0060
function filledSlot(
  content: SlotContent,
  at: { slotId: string; viewId: string | null; daemon: number; agents: AgentInfo[]; profiles: AgentProfile[] },
): ReactElement | null {
  switch (content.type) {
    case 'empty':
    case 'agent':
      return null
    case 'agent_list':
      // Actions flow inside AgentList through agentClient/viewStore (single control surface) (§5).
      return <AgentList />
    case 'usage':
      // The value is read only from the usageStore mirror — the shell computes query demand from this slot's content (show_*) (TRD §1-7).
      return <UsageSlot content={content} viewId={at.viewId} slotId={at.slotId} />
    case 'reference_graph':
      return <ReferenceGraphSlot key={at.daemon} slotId={at.slotId} />
    case 'settings':
      // ADR-0462: the tab it holds may be one this version does not know — the slot then shows its first openable tab.
      return <SettingsSlot viewId={at.viewId} slotId={at.slotId} tab={content.tab} />
    case 'library':
      return <LibrarySlot key={at.daemon} slotId={at.slotId} number={content.number} />
    case 'agent_presets':
      return (
        <AgentPresetsSlot
          key={at.daemon}
          slotId={at.slotId}
          agentId={content.agent_id}
          title={t('slot.presetsTitle', { agent: presetsAgentName(content.agent_id, at.agents, at.profiles) })}
        />
      )
    case 'terminal':
      return <ShellTerminalSlot key={`${at.daemon}:${content.terminal_id}`} viewId={at.slotId} terminalId={content.terminal_id} shell={content.shell} />
    default: {
      const unhandled: never = content
      void unhandled
      return null
    }
  }
}

/**
 * The agent an agent preset slot edits, by the tree's name (`agentTreeName`). It must equal the shell's tab name for the slot
 * (`src-tauri/src/layout/tab_name.rs` `slot_label`), which is the daemon's display name — rename, else folder name (ADR-0101).
 */
function presetsAgentName(agentId: string, agents: AgentInfo[], profiles: AgentProfile[]): string {
  const name = agentTreeName(agentId, agents, profiles)
  return name !== null && name.trim() !== '' ? name : t('slot.presetsAgentUnknown')
}

/**
 * The open slot menu — assembles the menu ctx. ★If the menu gains store state to show, subscribe here and carry it in ctx (ADR-0252)★ — menu contributions read only ctx (ADR-0064), and subscribing here makes the open menu redraw with that state, the subscription living only while the menu is open.
 */
function SlotMenu({
  anchor,
  node,
  targetViewId,
  slotAgentId,
  onClose,
}: {
  anchor: ContextMenuPlace
  node: SlotNode
  targetViewId: string | null
  slotAgentId: string | null
  onClose: () => void
}) {
  const content = node.content
  const expanded = useViewStore(s => {
    const view = selectView(s, targetViewId)
    return view !== null && view.expanded && view.focusedSlotId === node.id
  })
  const alone = useViewStore(s => selectView(s, targetViewId)?.layout.type === 'slot')
  const phone = isPhone()
  // ADR-0603: only an empty slot offers them, and a phone's offers the picker in any case.
  const unshown = useUnshownTerminals(phone || content.type !== 'empty')
  return (
    <SlotContextMenu
      {...anchor}
      items={buildSlotMenu(content.type)}
      ctx={{
        viewId: targetViewId,
        slotId: node.id,
        agentId: slotAgentId,
        content,
        expanded,
        alone,
        // The daemon of an app runs on the same system; a phone's is another PC, which takes no new terminal from it.
        opensShells: isWindowsPlatform() && !phone,
        phone,
        unshownTerminals: unshown !== null && unshown.length > 0,
      }}
      onClose={onClose}
    />
  )
}
