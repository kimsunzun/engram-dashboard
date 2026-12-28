// ADR-0055 / ADR-0011: only routes to the agentClient (single control surface) spawn path (zero new state paths).
//
// ★ADR-0064 slot menu contribution co-location★: knowledge of the tree (agent_list) content is gathered in this module (the common part is owned by '*').

import { t } from '../i18n'
import type { AgentOutputFormat } from '../api/types'
import { agentClient } from '../api/clientFactory'
import { INPUT_LOCKED_REFUSAL, LaunchRefusedError } from '../api/agentClient'
import { AREA, POPUP_SELECTOR } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { pickFolder } from '../api/localOs'
import { clearCreateFailures, reportCreateFailure } from '../lib/createFailures'
import { announceCreate, handOverLaunchAnswer, reportRefusedCreate } from '../lib/launchFeedback'
import { isNoAnswer } from '../lib/refusalCode'
import { useAgentStore } from '../store/agentStore'
import { refreshProfiles } from '../store/eventBus'
import { pendingInterrupt, useInterruptStore } from '../store/interruptStore'
import { BUILTIN_HARNESS } from '../harness-display/harnessDisplay'
import { optionalModeArg } from './enumArg'
import { register, type KeyContext } from './registry'
import { registerSlotMenu } from './slotMenu'

// ★ADR-0078★: the render mode (Terminal=xterm PTY / StreamJson=headless NDJSON→RichSlot) is fixed at creation time and
//   immutable afterwards — the mode is picked in the pane "Create agent" submenu (an activation-time override was rejected: the
//   activation row menu keeps a single "Activate").
// ADR-0550 decision 1: picks a folder, makes a saved agent there and starts it; registering without starting is `agent.new`'s. A failure
//   rejects and is shown: a start refused once the agent was saved leaves it asleep, with the reason at its row (`reportRefusedCreate`);
//   one refused before that (its launch material or its chat program is checked first) saves nothing, so it goes on a band
//   (`createFailures.ts`), as does one whose row no tree here shows.
async function createAndStart(harness: string, outputFormat: AgentOutputFormat) {
  let made: (() => boolean) | undefined
  const { daemon } = useAgentStore.getState()
  try {
    const cwd = await pickFolder(t('dialog.pickAgentCwd'))
    if (!cwd) return // cancelled — no-op
    clearCreateFailures()
    made = newAgentIn(cwd)
    return await announceCreate(cwd, startNew(cwd, harness, outputFormat))
  } catch (e) {
    // ADR-0554: the phone was given another PC meanwhile — a failure of the old one says nothing about it.
    if (useAgentStore.getState().daemon === daemon) {
      const atRow = e instanceof LaunchRefusedError && e.createdAgentId !== null && reportRefusedCreate(e.createdAgentId, e)
      if (!atRow) reportCreateFailure(e, isNoAnswer(e) ? made : undefined)
    }
    throw e
  }
}

/**
 * Tells whether an agent that is not there now has appeared in folder `cwd` — a lost answer names none. `undefined` while the list has not
 * been received: an agent of before could not be told from a new one.
 */
function newAgentIn(cwd: string): (() => boolean) | undefined {
  const { profiles, profilesLoaded } = useAgentStore.getState()
  if (!profilesLoaded) return undefined
  const before = new Set(profiles.map(profile => profile.id))
  // The daemon keeps a folder with "/" (`normalize_spelling`).
  const slashed = (path: string) => path.replace(/\\/g, '/')
  return () => useAgentStore.getState().profiles.some(({ id, cwd: at }) => !before.has(id) && slashed(at) === slashed(cwd))
}

async function startNew(cwd: string, harness: string, outputFormat: AgentOutputFormat) {
  try {
    const { agent, notices } = await handOverLaunchAnswer(null, agentClient.spawnAgent(cwd, harness, outputFormat))
    return { agent, notices }
  } finally {
    // The profile broadcast can be lost (a full send queue), so the list is read again whichever way the start went.
    await refreshProfiles()
  }
}

// ★Every create door here is open to the LLM as to a human★ — ADR-0448 removed the per-harness LLM creation policy: no creation door
//   closes on who calls it. A harness the daemon cannot start now is refused there (an unknown or not-yet-supported id), the same for
//   every caller. The `humanOnly` gate the two codex doors once carried was lifted on 2026-09-22, when its premise (codex's folder
//   trust modal blocks a non-human caller) died by measurement — that modal is TUI-only. `agentCommands.test.ts` measures that both
//   entry points make the same agent.
// The gate itself is in use again elsewhere — the PC link UI's trust actions (`peerCommands.ts`, ADR-0394); it is just not a spawn door.

// ★ADR-0078★: the outputFormat of `agentlist.createAgent` — a compile-time union is no runtime defence, so the shared check narrows it
//   (`optionalModeArg`: any letter case in, the declared spelling out — user decision 2026-09-23; a bad value throws, naming the argument).
//   Unspecified defaults to 'StreamJson' (back-compat). A bad value shows where its caller looks (failure-reporting rules a · b): a person's
//   (a key row's `args`) on a band, any other caller's in the error reply and the log only.
function createAgentMode(raw: unknown, human: boolean): AgentOutputFormat {
  try {
    return optionalModeArg('agentlist.createAgent:', 'outputFormat', raw) ?? 'StreamJson'
  } catch (e) {
    if (human) reportCreateFailure(e)
    else console.warn("[commands] 'agentlist.createAgent' refused:", JSON.stringify(e instanceof Error ? e.message : String(e)))
    throw e
  }
}

register({
  id: 'agent.spawn',
  title: () => t('agent.spawn'),
  category: 'agent',
  requires: ['cwd', 'harness'],
  //   - parent is SIGNATURE-ONLY: nesting (spawning under a parent) is not supported yet — when set, an explicit throw (no silent
  //     ignoring, for LLM/cdp debugging). Wire it here when tree nesting is introduced.
  run: (args) => {
    const cwd = args?.cwd as string | undefined
    const parent = args?.parent as string | undefined

    if (parent !== undefined && parent !== null) {
      throw new Error('agent.spawn: parent nesting not supported')
    }

    if (!cwd || !cwd.trim()) {
      throw new Error(`agent.spawn: cwd is empty: ${String(cwd)}`)
    }
    // ★The same vocabulary as the bus verb with the same id★ (`agent.spawn --cwd` in `engram-dashboard-agent`): a required `harness`
    //   (any id — the daemon refuses one it does not accept) and an optional `mode` (omitted = the harness's default). No default
    //   harness — ADR-0448: no creation door picks the harness.
    const harness = args?.harness
    if (typeof harness !== 'string' || !harness.trim()) {
      throw new Error(`agent.spawn: harness is required: ${String(harness)}`)
    }
    const mode = optionalModeArg('agent.spawn:', 'mode', args?.mode)
    // ADR-0491: the reply goes to the screen's launch consumer (popup + acknowledgement); the command answers `{agent, notices}` —
    //   the rows a person sees (failure-reporting rule e). A refusal is a `LaunchRefusedError` with `code` / `args`.
    return handOverLaunchAnswer(null, agentClient.spawnAgent(cwd.trim(), harness.trim(), mode)).then(({ agent, notices }) => ({
      agent,
      notices,
    }))
  },
})

register({
  id: 'agent.rename',
  title: () => t('agent.rename'),
  category: 'agent',
  requires: ['id'],
  // ADR-0061 enrichment (§5 LLM control): set/clear the agent (profile) display-name override.
  //   - name string → store the override. name null/empty string/unspecified → clear the override (back to the cwd basename derivation).
  //   Reflected through the ProfileListUpdated broadcast (no optimistic update). An unknown id is a backend Error. This is why rename is
  //   a backend save rather than frontend-only — the LLM can change the tree display name through the same surface (command).
  run: (args) => {
    const id = args?.id as string | undefined
    if (!id || !id.trim()) {
      throw new Error(`[agent.rename] id is empty: ${String(id)}`)
    }
    const raw = args?.name
    const name = typeof raw === 'string' && raw.trim().length > 0 ? raw.trim() : null
    return agentClient.renameProfile(id.trim(), name)
  },
})

// ADR-0231 · ADR-0237: calls the WS commands that affect input (cancel queued input · interrupt) and unfolds their refusals into
//   the same code as the same refusal on the bus side. ★Only the input lease refusal comes without a code★ (the WS text is the same as the `WriteStdin` refusal) — only that one gets
//   `CONFLICT`. It is recognized by the text: telling them apart by the presence of a prefix would also catch code-less failures such as a disconnect.
// ★The operating carrier (the shell's `forward_daemon_command`) returns refusals as bare strings, not `Error`★ — telling them apart only by `instanceof
//   Error` never matches in operation. Both are unfolded to text and then compared; the rest is thrown in its original shape.
// The argument is a function rather than a promise so that a synchronous throw on the caller side passes the same mapping too.
async function withLeaseConflict<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call()
  } catch (e) {
    const message = e instanceof Error ? e.message : typeof e === 'string' ? e : null
    if (message === INPUT_LOCKED_REFUSAL) {
      throw new Error(`CONFLICT: ${message}`)
    }
    throw e
  }
}

/**
 * ADR-0237: the refusal of an Esc before the turn opens — the error text `unsupported: <Transport>::interrupt (no turn to interrupt)`, an
 * `Error` or a bare string depending on the carrier. A key run keeps it as a warn line; every other failure shows the band. Matched by
 * text — it has no code. No link of this source tree sends it: the ACP link answers an interrupt with no prompt in flight with success
 * (`acp/turn.rs` `cancel`, ADR-0475 decision 14), and a terminal's refusal has another text.
 */
function isTurnNotOpenRefusal(err: unknown): boolean {
  const message = err instanceof Error ? err.message : typeof err === 'string' ? err : null
  return message !== null && /^unsupported: \w+::interrupt \(no turn to interrupt\)$/.test(message)
}

/**
 * ADR-0237 · ADR-0244: may this key interrupt? Not while a popup is open in this window (Esc is its key), and not on a repeat — a held
 * Esc whose first press closed a menu must not go on to interrupt. In the chat of the agent to interrupt, only while the chat root says
 * its turn can be interrupted now (`data-rich-interruptible`, `RichSlot.tsx` — read at key time). Anywhere else — outside a chat, or in
 * the chat of another agent than the one a user row pins — nothing here tells that agent's state, so the key runs and a refusal is
 * reported as for any key run.
 */
function keyMayInterrupt(ctx: KeyContext): boolean {
  if (ctx.repeat || document.querySelector(POPUP_SELECTOR) !== null) return false
  const chat = ctx.target?.closest('[data-rich-interruptible]')
  if (!chat || chat.getAttribute('data-agent-id') !== ctx.args.agentId) return true
  return chat.getAttribute('data-rich-interruptible') === '1'
}

register({
  id: 'agent.cancelQueuedInput',
  title: () => t('agent.cancelQueuedInput'),
  category: 'agent',
  requires: ['agentId', 'inputId'],
  // ★Do not attach `help`★ — the daemon already answers the same name on the bus (the declaration in `engram-dashboard-agent`). With help
  //   the shell puts this name into the window command registration bundle, and its name collision check refuses **the whole bundle**, so every
  //   command of this window drops off the bus. It is for inside the window only (✕ · `window.__engramCmd`).
  // ADR-0231: the list ✕ and the LLM shake the same handle. It does not hide itself — the outcome comes back to the list as a ring event.
  run: async (args) => {
    const agentId = args?.agentId
    const inputId = args?.inputId
    if (typeof agentId !== 'string' || !agentId.trim()) {
      throw new Error(`[agent.cancelQueuedInput] agentId is empty: ${String(agentId)}`)
    }
    if (typeof inputId !== 'string' || !inputId) {
      throw new Error(`[agent.cancelQueuedInput] inputId is empty: ${String(inputId)}`)
    }
    // The outcome word is returned as a string as is — a newer daemon's words are not dropped either.
    return { outcome: await withLeaseConflict(() => agentClient.cancelQueuedInput(agentId.trim(), inputId)) }
  },
})

register({
  id: 'agent.interrupt',
  title: () => t('agent.interrupt'),
  category: 'agent',
  requires: ['agentId'],
  when: keyMayInterrupt,
  quietKeyFailures: isTurnNotOpenRefusal,
  // ★Do not attach `help`★ — same reason as `agent.cancelQueuedInput` above (the daemon answers the same name on the bus).
  // ADR-0237: the chat area's Esc and the LLM shake the same handle. `requested` = the interrupt was sent — whether the turn actually stopped is told by the turn-end
  //   event (the same as the outcome word of the bus-side command with the same name).
  // ADR-0244: as soon as it sends, it marks that agent as 「interrupting」 — the area draws that and ignores Esc meanwhile. If refused,
  //   it is cleared here; clearing it at turn end is the area's job (`store/interruptStore.ts`).
  //   ★While interrupting, it does not send again and returns the outcome of the held request★ — a second interrupt could land on the turn opened by
  //   the next queued message. It does not answer with a refusal because the interrupt is already out, so `requested` is true. If that request is still waiting for an answer,
  //   it follows that outcome (refusal included) as is.
  run: async (args) => {
    const agentId = args?.agentId
    if (typeof agentId !== 'string' || !agentId.trim()) {
      throw new Error(`[agent.interrupt] agentId is empty: ${String(agentId)}`)
    }
    const id = agentId.trim()
    const inFlight = pendingInterrupt(useInterruptStore.getState(), id)
    if (inFlight !== undefined) {
      await inFlight
      return { outcome: 'requested' }
    }
    const request = withLeaseConflict(() => agentClient.interruptAgent(id))
    useInterruptStore.getState().begin(id, request)
    try {
      await request
    } catch (e) {
      useInterruptStore.getState().end(id, request)
      throw e
    }
    return { outcome: 'requested' }
  },
})

// ADR-0237 U6: Esc anywhere in a chat area — the input box and the conversation body.
registerDefaultKeybindings([{ key: 'escape', area: AREA.chat, command: 'agent.interrupt' }])

register({
  id: 'agentlist.createAgent',
  title: () => t('agent.create'),
  category: 'agent',
  showsFailures: true, // `createAndStart`, `createAgentMode`
  // ★ADR-0064★: parametric §5 LLM primitive of the agent_list (tree) slot pane menu "Create agent" family — picks a cwd with the folder
  //   dialog, then makes a claude agent there and starts it. `agent.spawn` is the same without a dialog.
  // ★ADR-0078★: outputFormat is taken from args.outputFormat, defaulting to 'StreamJson' when unspecified (back-compat — old
  //   calls, tests and LLM references calling without the argument keep the previous behaviour). The human menu path has the two leaf commands below
  //   (createTerminal/createJson) fix the mode explicitly. The command id is preserved (backward compatibility).
  //   ★Boundary validation (§5 LLM/cdp primitive)★: outputFormat is external input, so no unvalidated cast — it is filtered by a runtime
  //   allowlist (AgentOutputFormat is a compile-time union, no runtime enum): unspecified → default,
  //   a bad value → an explicit throw instead of silently flowing to the backend (the same fail-loud as agent.spawn/rename — includes the bad value
  //   for LLM/cdp debugging).
  run: async (args, context) => createAndStart(BUILTIN_HARNESS.claude, createAgentMode(args?.outputFormat, context?.human === true)),
})

register({
  id: 'agentlist.createTerminal',
  title: () => t('agent.createTerminal'),
  category: 'agent',
  showsFailures: true, // `createAndStart`
  // ★ADR-0078★: creation with the render mode fixed to Terminal (xterm PTY) — submenu leaf. The mode is settled at creation time and immutable afterwards.
  run: async () => createAndStart(BUILTIN_HARNESS.claude, 'Terminal'),
})

register({
  id: 'agentlist.createCodex',
  title: () => t('agent.createCodex'),
  category: 'agent',
  showsFailures: true, // `createAndStart`
  // ★The door where a human picks the codex interactive TUI★ — it launches codex in the picked folder.
  //   ★In a first-visit folder, codex's own trust confirmation modal shows on screen as is and the human gets past it (user decision 2026-09-07 — we do not plant trust ahead to bypass it). That modal exists **only on the TUI
  //   path** — so it was no reason to keep this door closed to the LLM, and on 2026-09-22
  //   `humanOnly` was lifted (the head comment above points to where the rationale lives).
  run: async () => createAndStart(BUILTIN_HARNESS.codex, 'Terminal'),
})

register({
  id: 'agentlist.createCodexJson',
  title: () => t('agent.createCodexJson'),
  category: 'agent',
  showsFailures: true, // `createAndStart`
  // ★The door where a human picks codex chat★ — the same harness as the sibling `createCodex`; only the output mode tells them
  //   apart. Chat mode runs over ACP: the agent crate's `acp/` (`engram-dashboard-agent`) carries the link, the input framing and
  //   the output mapping.
  // ★Same contract as ADR-0078★: the mode is fixed at creation time and immutable afterwards (no activation-time override).
  // ★`humanOnly` was lifted the same day as the sibling `createCodex` (2026-09-22)★ — the two doors carry the same gate, so
  //   opening only one of them is itself a regression (where that is measured = `agentCommands.test.ts`).
  run: async () => createAndStart(BUILTIN_HARNESS.codex, 'StreamJson'),
})

register({
  id: 'agentlist.createJson',
  title: () => t('agent.createJson'),
  category: 'agent',
  showsFailures: true, // `createAndStart`
  // ★ADR-0078★: creation with the render mode fixed to StreamJson (headless NDJSON→RichSlot) — submenu leaf. Settled at creation time, immutable.
  run: async () => createAndStart(BUILTIN_HARNESS.claude, 'StreamJson'),
})

// ★ADR-0078★: the agent_list pane menu "Create agent" as a one-level submenu container — the render mode is picked *at creation time*
//   (immutable afterwards). children are flat leaves (declaration order kept, ADR-0065) — an activation-time override was rejected.
// ADR-0064: group='content' — rendered above the common slot-ops.
registerSlotMenu('agent_list', [
  {
    id: 'agentlist.create',
    title: () => t('agent.create'),
    group: 'content',
    order: 10,
    children: [
      { commandId: 'agentlist.createJson', group: 'content', order: 10 },
      { commandId: 'agentlist.createTerminal', group: 'content', order: 20 },
      // harness-word-gate-begin create-menu
      { commandId: 'agentlist.createCodex', group: 'content', order: 30 },
      { commandId: 'agentlist.createCodexJson', group: 'content', order: 40 },
      // harness-word-gate-end create-menu
    ],
  },
])
