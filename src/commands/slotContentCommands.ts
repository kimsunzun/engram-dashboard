// ADR-0064 / ADR-0060 / ADR-0011: empty·agent are core content types with no separate feature module
//   (unlike agent_list=agentCommands, which has its own module), so their
//   dedicated commands and contributions are gathered here in one place. Every item attaches to the menu only by command id reference (ADR-0064 invariant —
//   no direct store calls from the menu).

import { t } from '../i18n'
import { agentClient } from '../api/clientFactory'
import { DEFAULT_HARNESS } from '../harness-display/harnessDisplay'
import { runLibraryScreenCommand } from '../api/libraryScreenCommand'
import { pickFolder } from '../api/localOs'
import { SLOT_CONTENT_KINDS, SLOT_CONTENT_TYPES } from '../api/slotContentKinds'
import { stopAsPerson } from '../components/agent/stopAgent'
import { slotFrame } from '../components/preset/draftClose'
import { terminalIn } from '../components/slot/terminalClose'
import { handOverLaunchAnswer } from '../lib/launchFeedback'
import { useMonitoringPickerStore } from '../store/monitoringPickerStore'
import { useViewStore } from '../store/viewStore'
import { requireCoords, requireText, SLOT_COORDS } from './args'
import { leavesSlot } from './leavesSlot'
import { register } from './registry'
import { replacing } from './slotCommands'
import { registerSlotMenu } from './slotMenu'
import { TERMINAL_PICK, TERMINAL_SUBMENU } from './terminalSlotCommands'

// ADR-0512: every command here that replaces the slot's content declares `leaves`, though no menu offers it on a slot that can hold edits —
//   a person's own key row can run it there.
// ADR-0603: a plain terminal in the slot ends with that too, and `replacing` asks the person about it.
// ── empty slot fill-ops ────────────────────────────────────────────────────────

register({
  id: 'slot.fill.agentList',
  title: () => t('slot.fillAgentList'),
  category: 'slot',
  requires: SLOT_COORDS,
  // ADR-0066: from a key, a frame that is not a content slot (the agent tree) is no target — the focused slot is used.
  placesContent: true,
  leaves: leavesSlot,
  // ADR-0063: setSlotContent → invoke(set_slot_content) → reflected by emit.
  run: (args, context) => {
    const { viewId, slotId } = requireCoords(args, 'slot.fill.agentList')
    return replacing(slotId, context, () => useViewStore.getState().setSlotContent(viewId, slotId, { type: 'agent_list' }))
  },
})

register({
  id: 'slot.fill.usage',
  title: () => t('slot.fillUsage'),
  category: 'slot',
  requires: SLOT_COORDS,
  // ADR-0066: from a key, a frame that is not a content slot (the agent tree) is no target — the focused slot is used.
  placesContent: true,
  leaves: leavesSlot,
  // Placed with both vendors on — turning one off is done by the popup's 「Show in slot」 row through `usageSlot.toggle*` (ADR-0258).
  run: (args, context) => {
    const { viewId, slotId } = requireCoords(args, 'slot.fill.usage')
    return replacing(slotId, context, () =>
      useViewStore.getState().setSlotContent(viewId, slotId, { type: 'usage', show_claude: true, show_codex: true }),
    )
  },
})

register({
  id: 'slot.fill.referenceGraph',
  title: () => t('slot.fillReferenceGraph'),
  category: 'slot',
  requires: SLOT_COORDS,
  // ADR-0066: from a key, a frame that is not a content slot (the agent tree) is no target — the focused slot is used.
  placesContent: true,
  leaves: leavesSlot,
  run: (args, context) => {
    const { viewId, slotId } = requireCoords(args, 'slot.fill.referenceGraph')
    return replacing(slotId, context, () => useViewStore.getState().setSlotContent(viewId, slotId, { type: 'reference_graph' }))
  },
})

// ADR-0428: "Library n" — the shell's `libraryView.open` (the LLM's bus command too): shows the area already holding that number, or
//   puts the number into the right-clicked area. The leave question comes either way: which one it will be is the shell's to know.
const LIBRARY_NUMBERS = [1, 2, 3, 4] as const
for (const number of LIBRARY_NUMBERS) {
  const id = `slot.fill.library${number}`
  register({
    id,
    title: () => t('slot.libraryTitle', { number: String(number) }),
    category: 'slot',
    requires: SLOT_COORDS,
    // ADR-0066: from a key, a frame that is not a content slot (the agent tree) is no target — the focused slot is used.
    placesContent: true,
    leaves: leavesSlot,
    run: async (args, context) => {
      const { viewId, slotId } = requireCoords(args, id)
      await replacing(slotId, context, () => runLibraryScreenCommand('libraryView.open', { number, view_id: viewId, slot_id: slotId }), number)
    },
  })
}

register({
  id: 'slot.createAgentHere',
  title: () => t('agent.create'),
  category: 'slot',
  requires: SLOT_COORDS,
  // ADR-0066: from a key, a frame that is not a content slot (the agent tree) is no target — the focused slot is used.
  placesContent: true,
  leaves: leavesSlot,
  // ★spawn + assign to this slot★ (ADR-0011 + ADR-0035): spawnAgent is daemon authority, assignAgent is layout authority
  //   invoke — the two authorities are separate. async — passes the Promise on so the caller (cdp/menu) can await it.
  run: async (args, context) => {
    const { viewId, slotId } = requireCoords(args, 'slot.createAgentHere')
    // ADR-0492: the shell's native folder picker (outside the webview) — null = cancelled.
    const cwd = await pickFolder(t('dialog.pickAgentCwd'))
    if (!cwd) return // cancelled — no-op
    // ★The harness is named explicitly★ — the spawn packet has no default harness (ADR-0448 — the daemon refuses its absence),
    //   so the caller says what it picked: this window's default (`harness-display/`). That this command picks no other harness is not a
    //   blank but a placement matter — the door where a human picks the harness is on the tree side (`agentlist.create*`), and this command
    //   is out of the menu (ADR-0067 — comment below). The mode is the harness's default.
    // ADR-0491: the reply goes to the screen's launch consumer (popup + acknowledgement); the command answers `{agent, notices}`
    //   once the agent is placed — the rows a person sees (failure-reporting rule e).
    const letGo = terminalIn(slotFrame(slotId))
    return replacing(slotId, context, async () => {
      const { agent, notices } = await handOverLaunchAnswer(null, agentClient.spawnAgent(cwd, DEFAULT_HARNESS))
      // ADR-0035: assignment is a backend-authoritative invoke too (assign_agent) — reflected by emit with no optimistic update.
      // ADR-0603: the start took its time, and a terminal that came to the slot meanwhile stays.
      await useViewStore.getState().assignAgent(viewId, slotId, agent.id, letGo)
      return { agent, notices }
    })
  },
})

register({
  id: 'slot.assignRunningAgent',
  title: () => t('agent.monitor'),
  category: 'slot',
  requires: SLOT_COORDS,
  // ADR-0066: from a key, a frame that is not a content slot (the agent tree) is no target — the focused slot is used.
  placesContent: true,
  // ★Placement target = the right-clicked slot (explicit)★ (ADR-0067): ctx.viewId/slotId are the coordinates of the right-clicked slot (focus-independent
  //   — focus-steal blocked at the source). Here it only opens the popup at those coordinates; the actual placement (assign_agent) is passed by the popup's
  //   on-select to viewStore.assignAgent (§5 single control surface — no separate placement state). Opening the popup itself
  //   does not touch focused_slot_id (right-click focus invariant).
  // ADR-0512: no `leaves` — opening takes no panel away; the picker asks at the choice.
  run: args => {
    const { viewId, slotId } = requireCoords(args, 'slot.assignRunningAgent')
    useMonitoringPickerStore.getState().open(viewId, slotId)
  },
})

// group='content' — rendered above the common slot-ops.
// ★"New content ▶" submenu (ADR-0065)★: folds the content-filling items into one container to tidy the empty slot menu ("what goes
//   into this area" = separating the content plane). Child order = tree → usage → "Terminal ▶" (a phone: "Terminal…") → reference graph → "Library ▶".
// ADR-0514: Library 1–4 sit one level deeper under "Library ▶" so New content stays short.
//   The commands stay directly callable as the registry single source (§5 unchanged) — the submenu is presentation only.
//   An extension spot where future backend types (codex/gemini) attach as children.
// ADR-0067: `slot.createAgentHere` was removed from this menu — spawning lives in the tree (reserved profile double-click + agent_list menu `agentlist.createAgent`); the definition stays for direct calls · possible future reuse.
registerSlotMenu('empty', [
  {
    id: 'slot.newContent',
    title: () => t('slot.newContent'),
    group: 'content',
    order: 10,
    children: [
      { commandId: 'slot.fill.agentList', group: 'content', order: 10 },
      { commandId: 'slot.fill.usage', group: 'content', order: 30 },
      TERMINAL_SUBMENU,
      TERMINAL_PICK,
      { commandId: 'slot.fill.referenceGraph', group: 'content', order: 40 },
      {
        id: 'slot.newContent.library',
        title: () => t('slot.newContentLibrary'),
        group: 'content',
        order: 50,
        children: LIBRARY_NUMBERS.map(number => ({ commandId: `slot.fill.library${number}`, group: 'content', order: number })),
      },
    ],
  },
])

// ADR-0067: "Monitor agent" (assigns a running agent to the right-clicked slot) — taken out, by subtraction (ADR-0065 hideOn), of every slot
//   whose content is itself UI: "monitor an agent here" means nothing there.
registerSlotMenu('*', [
  {
    commandId: 'slot.assignRunningAgent',
    group: 'content',
    order: 5,
    hideOn: SLOT_CONTENT_TYPES.filter(type => !SLOT_CONTENT_KINDS[type].takesAgent),
  },
])

// ── agent slot only ────────────────────────────────────────────────────────────

register({
  id: 'agent.kill',
  title: () => t('agent.kill'),
  category: 'agent',
  requires: ['agentId'],
  // ADR-0011: the slot stays as is (layout unchanged) and only the agent is killed.
  //   agentId comes from the execution context (ctx) — the menu passes the slot's assigned agentId.
  // ADR-0576: a person is asked while the agent works; a program's one call stops it.
  run: (args, context) => {
    const agentId = requireText(args, 'agentId', 'agent.kill')
    if (!context?.human) return agentClient.killAgent(agentId)
    // Thrown for the band of a failed click or key (`dispatch.ts`), this place's line.
    return stopAsPerson(agentId).then(result => {
      if (result === 'replaced') throw new Error(t('agent.stopReplaced'))
    })
  },
})

registerSlotMenu('agent', [{ commandId: 'agent.kill', group: 'content', order: 10 }])
