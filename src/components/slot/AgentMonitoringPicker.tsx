// ADR-0067: agent-monitoring search popup (command-palette style) — assigns a running agent to the right-clicked slot.
// ★Role★: slot right-click "agent monitoring" (slot.assignRunningAgent) opens this popup, with monitoringPickerStore.open(viewId, slotId) carrying the target; it draws a search box + running-agent filter list, and picking one assigns it. No placement state of its own — on-select flows through viewStore.assignAgent (assign_agent), the §5 single control surface (ADR-0067 invariant).
// ★Target = the right-clicked slot (explicit)★: the (viewId, slotId) in the store, independent of focus (focus-steal blocked at the source); opening does not touch focused_slot_id (ADR-0067 focus invariant).
// ★No optimistic update (ADR-0035)★: assignAgent only invokes assign_agent; the popup closes at the choice and the slot swap is drawn by the backend-authoritative layout:updated emit.
// ★Single mount per window★: WindowLayout mounts one and it renders nothing when target is null. ★Style = variables only★ (same discipline as AgentList — e-ink contrast, zero color literals).
// ADR-0531: ★a modal through the shared `Modal`★ — Tab trap, the rest of the window blocked, the keymap paused — so its keys (arrows,
//   Enter, Esc) stay its own and are no keymap rows; it carries no overlay marker. ★Focus return★: after Esc or a press outside the box
//   (the title row too — ADR-0540), or a choice cancelled at the leave prompt (ADR-0512), focus goes back to the element the store recorded when the picker opened (else into the target slot's
//   frame); after a selection it goes into the filled slot, asked for through `slotFocusRequestStore.ts` (ADR-0577).

import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'

import { reportClickFailure } from '../../commands/dispatch'
import { confirmLeave } from '../../slots/settings/leaveCheck'
import { SearchField } from '../ui/Field'
import { Modal } from '../ui/Modal'
import { returnFocus } from '../ui/returnFocus'
import { ScrollArea } from '../ui/scroll-area'
import { useAgentStore } from '../../store/agentStore'
import { useMonitoringPickerStore, type MonitoringPickerTarget } from '../../store/monitoringPickerStore'
import { useSlotFocusRequest } from '../../store/slotFocusRequestStore'
import { useViewStore } from '../../store/viewStore'
import { filterMonitoringCandidates } from './monitoringPickerFilter'
import { t } from '../../i18n'
import { SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { cn } from '../../lib/utils'

/** The frame of slot `slotId` in tab `viewId` (`LayoutLeaf.tsx`, under the tab canvas's `[data-view-id]` in `WindowLayout.tsx`). */
function slotFrame({ viewId, slotId }: MonitoringPickerTarget): Element | null {
  for (const frame of document.querySelectorAll<HTMLElement>(SLOT_FRAME_SELECTOR)) {
    if (frame.dataset.slotId === slotId && frame.closest('[data-view-id]')?.getAttribute('data-view-id') === viewId) return frame
  }
  return null
}

export default function AgentMonitoringPicker() {
  const target = useMonitoringPickerStore(s => s.target)
  const opener = useMonitoringPickerStore(s => s.opener)
  const close = useMonitoringPickerStore(s => s.close)
  const agents = useAgentStore(s => s.agents)
  // ADR-0061: the display name derives from the profile's display_name like the tree (filterMonitoringCandidates joins); profiles come from the same store as agents (single source with mergeTreeNodes).
  const profiles = useAgentStore(s => s.profiles)

  const [query, setQuery] = useState('')
  // Keyboard-selection highlight (Enter to assign) — a list index. Reset to 0 when the query changes.
  const [activeIndex, setActiveIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const labelId = useId()
  // ADR-0531: set by a dismissal (Esc, a press outside the box) or a cancelled choice only — a selection asks for the focus in the filled slot (ADR-0577).
  const returnTo = useRef<{ opener: Element | null; target: MonitoringPickerTarget } | null>(null)

  // Counts the choices the leave prompt cancelled — the picker is closed by then, so `target` alone would not run the focus return.
  const [cancelled, setCancelled] = useState(0)

  const candidates = filterMonitoringCandidates(agents, profiles, query)

  /** Brings a row into view: the keys can select one the list does not show, the pointer cannot. */
  const reveal = (index: number) => {
    listRef.current?.querySelectorAll('[data-monitoring-candidate]')[index]?.scrollIntoView?.({ block: 'nearest' })
  }

  useEffect(() => {
    setActiveIndex(0)
    reveal(0)
  }, [query])

  // ADR-0531: a passive effect after the close — the `Modal` has unmounted by now and `modalStack.ts`'s layout cleanup has lifted the
  //   window's inert, which would otherwise refuse the focus.
  useEffect(() => {
    if (target || returnTo.current === null) return
    const shown = returnTo.current
    returnTo.current = null
    returnFocus(shown.opener, slotFrame(shown.target))
  }, [target, cancelled])

  if (!target) return null

  const dismiss = () => {
    returnTo.current = { opener, target }
    close()
  }

  // ADR-0067: on-select placement = viewStore.assignAgent (right-clicked slot coordinates) → invoke(assign_agent) → emit; no optimistic update. A failure shows this window's failure band; the popup closes either way.
  // ADR-0512: the choice is what takes the slot's panel away, so the leave question is asked here; Cancel assigns nothing and gives the focus back as a dismissal does.
  const selectAgent = (agentId: string) => {
    void confirmLeave([target.slotId])
      .then(leave => {
        if (leave) {
          const { slotGenerations, assignAgent } = useViewStore.getState()
          const request = { ...target, agentId, generation: slotGenerations[target.slotId] ?? 0 }
          const { ask, drop } = useSlotFocusRequest.getState()
          // Before the call: the slot can show the agent before the shell answers.
          ask(request)
          return assignAgent(target.viewId, target.slotId, agentId).catch(e => {
            drop(request)
            throw e
          })
        }
        returnTo.current = { opener, target }
        setCancelled(n => n + 1)
      })
      .catch(e => reportClickFailure('slot.assignRunningAgent', e))
    close()
  }

  const moveTo = (index: number) => {
    setActiveIndex(index)
    reveal(index)
  }

  const onInputKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      moveTo(Math.min(activeIndex + 1, Math.max(0, candidates.length - 1)))
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      moveTo(Math.max(activeIndex - 1, 0))
    } else if (e.key === 'Enter') {
      e.preventDefault()
      const chosen = candidates[activeIndex]
      if (chosen) selectAgent(chosen.id)
    }
    // Esc is the Modal's (`onEscape`).
  }

  return (
    <Modal
      testId="agent-monitoring-picker"
      labelledBy={labelId}
      maxWidth={480}
      fill
      padding={12}
      onEscape={dismiss}
      onBack={dismiss}
      lightDismiss={dismiss}
      initialFocus={inputRef}
      // When a modal stacked over the picker closes, put the focus back on the search input — a stacked modal whose host returns no
      //   focus would otherwise leave it on the body.
      onTopAgain={() => inputRef.current?.focus()}
    >
      <div
        data-monitoring-picker="1"
        style={{ maxHeight: '60vh', display: 'flex', flexDirection: 'column', fontSize: '13px' }}
      >
        {/* The dialog's name (`labelledBy`), read and not drawn: a picker opens with its field and list alone (ui-rules R28, ADR-0546). */}
        <div id={labelId} className="sr-only">
          {t('agent.monitoringLabel')}
        </div>

        {/* Search box — takes the focus when the picker opens (`initialFocus`) */}
        <SearchField
          ref={inputRef}
          data-monitoring-picker-search="1"
          label={t('agent.monitoringSearch')}
          value={query}
          onChange={setQuery}
          onKeyDown={onInputKeyDown}
        />

        {/* Candidate list — running filter + query narrowing. Flat list scrolled through the shared ScrollArea seam (ADR-0053).
            ★`flex flex-col` is what makes it scroll★: the box has a max-height only, so the viewport's own `h-full` is no height here and it
            grows to its content; as a flex item it shrinks to the list's place. */}
        <ScrollArea ref={listRef} barInView className="flex flex-col" style={{ flex: 1, minHeight: 0, marginTop: '4px' }}>
          {/* ADR-0602: as wide as the list, or Radix's `display: table` wrapper grows to the longest path and its end lies under the bar. */}
          <div className="contain-inline-size">
            {candidates.length === 0 ? (
              <div
                data-monitoring-picker-empty="1"
                style={{ padding: '12px', color: 'var(--text-muted)', fontSize: '12px' }}
              >
                {agents.some(a => a.status.type === 'Running')
                  ? t('agent.noCandidates')
                  : t('agent.noRunning')}
              </div>
            ) : (
              candidates.map((c, i) => (
                <div
                  key={c.id}
                  data-monitoring-candidate={c.id}
                  className={cn('mt-1 flex cursor-pointer items-baseline justify-between gap-4 rounded-[var(--radius-control)] px-2.5 py-2', i === activeIndex && 'row-selected')}
                  onClick={() => selectAgent(c.id)}
                  // Not mouseenter: a browser sends that also when the keys scroll the list under a still pointer.
                  onMouseMove={() => setActiveIndex(i)}
                  title={c.cwd}
                >
                  <div className="max-w-[60%] flex-none truncate font-semibold">{c.name}</div>
                  <div className="min-w-0 truncate text-muted">{c.cwd}</div>
                </div>
              ))
            )}
          </div>
        </ScrollArea>
      </div>
    </Modal>
  )
}
