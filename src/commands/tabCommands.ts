// ADR-0055/0057: human clicks (TabBar), keys and the LLM (__engramCmd) pass through this same store action (§5 single control surface).
// ★Window resolution★: taken from the command args; when omitted, falls back to this webview window (readWindowLabelFromHash), so "focused window" consumers like Ctrl+Tab need no label.

import { invoke } from '@tauri-apps/api/core'

import { LaunchRefusedError, readLaunchBlocked, readLaunchNotices, readNoticeToken } from '../api/agentClient'
import type {
  LayoutNode,
  SlotContent,
  SpawnIntoAnswer,
  SpawnIntoRefusal,
  WindowCloseResult,
  WindowControlAction,
  WindowControlOutcome,
} from '../api/layoutTypes'
import { SLOT_CONTENT_KINDS, SLOT_CONTENT_TYPES, USAGE_SHOW_FIELDS } from '../api/slotContentKinds'
import { shellOutcomeUnknown } from '../api/tauriTransport'
import { closeAsking, tabCanvas } from '../components/preset/draftClose'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { receiveLaunchNotices, receiveLaunchRefusal } from '../lib/launchFeedback'
import { badArgument, isUuid, pageId, quoteArg, requireText } from './args'
import { closedIfNotFound, isAlreadyClosed, tabCloseRefusal } from './closeRefusal'
import { matchDeclaredSpelling, optionalModeArg } from './enumArg'
import { CommandFailure, register, type CommandArgs, type CommandArgSchema, type RunContext } from './registry'
import { shownSettingsTab } from '../slots/settings/settingsTabs'
import { MAIN_WINDOW_LABEL, readWindowLabelFromHash, tabSlotIds, useViewStore } from '../store/viewStore'
import type { WindowTabsPayload } from '../store/viewStore'

// Empty, blank-only or non-string values do not fold into the fallback — an empty argument is usually an unfilled shell variable and folding would touch another window (same clause as `text` in the bus `bus/args.rs`). Only undefined · null (as in optionalUuidArg) falls back to this webview window.
function resolveWindow(cmd: string, args?: Record<string, unknown>): string {
  const w = args?.window
  if (w === undefined || w === null) return readWindowLabelFromHash()
  if (typeof w !== 'string' || w.trim().length === 0) {
    throw badArgument(
      `[${cmd}] window must be a non-empty string — an empty argument is usually an unfilled shell variable (got: ${quoteArg(w)})`,
    )
  }
  return w
}

/**
 * Turns a shell refusal into an Error carrying the command name, so a bus answer's error text shows which command it belongs to. A refusal is a text, or
 * `{code, message}` (`list_tabs`), whose code the error keeps.
 */
export async function tagShellRejection<T>(cmd: string, call: Promise<T>): Promise<T> {
  try {
    return await call
  } catch (e) {
    if (isCodedRefusal(e)) throw new CommandFailure(e.code, `[${cmd}] ${e.message}`)
    throw new Error(`[${cmd}] ${e instanceof Error ? e.message : typeof e === 'string' ? e : quoteArg(e)}`)
  }
}

function isCodedRefusal(e: unknown): e is { code: string; message: string } {
  if (typeof e !== 'object' || e === null || e instanceof Error) return false
  const { code, message } = e as { code?: unknown; message?: unknown }
  return typeof code === 'string' && typeof message === 'string'
}

/**
 * Tab list of the `window` argument from the shell, which resolves it with the bus's resolver (takes window_id and a label in the same run, refuses numbers — TRD S26-window-chrome §4-5); the answer's `label` is the resolved window. ★Do not look it up in the web store (`windows`)★ — its key is the label only, so a window_id silently finds nothing. A shell refusal is thrown as a `CommandFailure` with the code the bus gives it:
 * `INVALID_ARGUMENT` for a number, `CONFLICT` for a window that is not there.
 */
export function listTabsOf(cmd: string, window: string): Promise<WindowTabsPayload> {
  return tagShellRejection(cmd, invoke<WindowTabsPayload>('list_tabs', { window }))
}

register({
  id: 'tab.create',
  title: () => t('tab.create'),
  category: 'tab',
  oncePerPress: true,
  // name is trimmed like tab.rename, and blank-only throws before invoke — when omitted, an automatic name.
  run: args => {
    let name: string | undefined
    if (typeof args?.name === 'string') {
      name = args.name.trim()
      if (name.length === 0) throw badArgument('[tab.create] name cannot be blank')
    }
    return useViewStore.getState().createTab(resolveWindow('tab.create', args), name)
  },
})

register({
  id: 'tab.switch',
  title: () => t('tab.switch'),
  category: 'tab',
  requires: ['view'],
  run: args => {
    const view = args?.view
    if (typeof view !== 'string') throw badArgument('[tab.switch] view (tab id) required')
    return useViewStore.getState().switchTab(resolveWindow('tab.switch', args), view)
  },
})

/**
 * The run of `tab.close`, which `slot.closeOrTab` also closes a tab with (`slotCloseCommands.ts`). `view` omitted = the active tab of the
 * given window, not this webview's active one (S4-F1). ADR-0338 decision 10: a person's close, its view already resolved by `leaves`,
 * then asks about the dirty preset drafts that tab shows in this window, and is told in plain words of a tab that another window has now;
 * other callers close without asking and get the shell's refusal.
 */
export async function runTabClose(args?: CommandArgs, context?: RunContext): Promise<unknown> {
  const window = resolveWindow('tab.close', args)
  const view = args?.view
  if (typeof view === 'string') {
    const close = () => useViewStore.getState().closeTab(window, view)
    if (!context?.human) return close()
    try {
      return await closeAsking(tabCanvas(view), close)
    } catch (e) {
      throw await tabCloseRefusal(e, window, view)
    }
  }
  const tabs = await listTabsOf('tab.close', window)
  return useViewStore.getState().closeTab(tabs.label, tabs.active)
}

register({
  id: 'tab.close',
  title: () => t('tab.closeCmd'),
  category: 'tab',
  oncePerPress: true,
  quietKeyFailures: isAlreadyClosed,
  // ADR-0512: a person's close resolves the tab before the prompt and closes that tab after it, whichever is active by then.
  leaves: async args => {
    if (typeof args?.view === 'string') {
      const view = pageId(args.view)
      return { slots: tabSlotIds(view), args: { ...args, view } }
    }
    const window = resolveWindow('tab.close', args)
    const tabs = await listTabsOf('tab.close', window).catch(e => {
      // This pop-out went with the tab a press before closed.
      throw window === readWindowLabelFromHash() ? closedIfNotFound(e, 'window') : e
    })
    return { slots: tabSlotIds(tabs.active), args: { ...args, window: tabs.label, view: tabs.active } }
  },
  run: runTabClose,
})

// ★State exactly what changes when omitted★: a bus caller has no "own window"; the target is the destination window the shell picks (usually main), and resolveWindow's fallback reads that window's URL hash — so omitting means effectively main. This text is the LLM's only basis for passing window, so do not say "this window".
const SWITCH_WINDOW_ARG: CommandArgSchema = {
  type: 'string',
  description:
    'Target window — a window_id from window.list (the same window across restarts) or a label within the same run. Numbers are not accepted (they get reused — refused if given). When omitted it is effectively main — a bus call has no "calling window", so the hash of the destination window the shell picked is read, and that value falls to main.',
}

/**
 * Switches the window named by `args.window` to the tab at the place `pick` returns, in the shell's tab order (the tab bar's). `pick` gets
 * the tab count and the active tab's place (-1 = not in the list); places count from 0. `false` = no tab is there, nothing changed.
 */
async function switchToPlace(cmd: string, args: CommandArgs | undefined, pick: (count: number, active: number) => number): Promise<boolean> {
  const { label, tabs, active } = await listTabsOf(cmd, resolveWindow(cmd, args))
  const place = pick(tabs.length, tabs.findIndex(tab => tab.id === active))
  if (place < 0 || place >= tabs.length) return false
  await useViewStore.getState().switchTab(label, tabs[place].id)
  return true
}

/** `tab.next` and `tab.previous`: one tab along the order, wrapping at both ends. */
function registerTabStep(id: string, title: () => string, step: 1 | -1, summary: string): void {
  register({
    id,
    title,
    category: 'tab',
    help: { summary, effect: 'write', args: { window: SWITCH_WINDOW_ARG } },
    run: async args => {
      await switchToPlace(id, args, (count, active) => {
        if (count <= 1) return -1
        return active < 0 ? 0 : (active + step + count) % count
      })
    },
  })
}

registerTabStep(
  'tab.next',
  () => t('tab.next'),
  1,
  "Moves that window's active tab to the next tab (does nothing when there is only one tab).",
)
registerTabStep(
  'tab.previous',
  () => t('tab.previous'),
  -1,
  "Moves that window's active tab to the previous tab — from the first tab to the last (does nothing when there is only one tab).",
)

/** The place a call of `tab.switchByIndex` names: its `index` (from 1), or `'last'`. */
function readTabPlace(args: CommandArgs | undefined): number | 'last' {
  const invalid = (message: string) => badArgument(`[tab.switchByIndex] ${message}`)
  const index = args?.index ?? undefined
  const last = args?.last ?? undefined
  if (last !== undefined && typeof last !== 'boolean') throw invalid(`last must be true or false (got: ${quoteArg(last)})`)
  if (last === true) {
    if (index !== undefined) throw invalid('give index or last, not both')
    return 'last'
  }
  if (index === undefined) throw invalid('give index (the first tab is 1) or last: true')
  if (typeof index !== 'number' || !Number.isInteger(index) || index < 1) {
    throw invalid(`index must be a whole number from 1 (got: ${quoteArg(index)})`)
  }
  return index
}

register({
  id: 'tab.switchByIndex',
  title: () => t('tab.switchByIndex'),
  category: 'tab',
  help: {
    summary:
      "Switches that window to a tab by its place in the tab bar: index (the first tab is 1) or last. Give one of the two. Reply = {switched}: false when the window has no tab at that index (nothing changed).",
    effect: 'write',
    args: {
      index: { type: 'integer', description: 'The place of the tab in the tab bar, from 1. Not with last.' },
      last: { type: 'boolean', description: 'true = the last tab. Not with index.' },
      window: SWITCH_WINDOW_ARG,
    },
  },
  run: async args => {
    const place = readTabPlace(args)
    return { switched: await switchToPlace('tab.switchByIndex', args, count => (place === 'last' ? count : place) - 1) }
  },
})

// D-8 (Ctrl+Tab) · ADR-0057: `global` rows also run from a terminal or a text input (ADR-0505 decision 3). The keys = Chrome and Edge; Ctrl+9 is the last
//   tab there, not the ninth.
// ADR-0527 decision 3: in a terminal Ctrl+T and Ctrl+W belong to the program in it, so the app's new tab moves to Ctrl+Shift+T there
//   (Windows Terminal); the close is `slot.closeOrTab` (`slotCloseCommands.ts`).
registerDefaultKeybindings([
  { key: 'ctrl+t', area: AREA.global, command: 'tab.create' },
  { key: 'ctrl+w', area: AREA.global, command: 'tab.close' },
  { key: 'ctrl+tab', area: AREA.global, command: 'tab.next' },
  { key: 'ctrl+shift+tab', area: AREA.global, command: 'tab.previous' },
  ...[1, 2, 3, 4, 5, 6, 7, 8].map(index => ({
    key: `ctrl+${index}`,
    area: AREA.global,
    command: 'tab.switchByIndex',
    args: { index },
  })),
  { key: 'ctrl+9', area: AREA.global, command: 'tab.switchByIndex', args: { last: true } },
  { key: 'ctrl+t', area: AREA.terminal, command: null },
  { key: 'ctrl+w', area: AREA.terminal, command: null },
  { key: 'ctrl+shift+t', area: AREA.terminal, command: 'tab.create' },
])

register({
  id: 'tab.rename',
  title: () => t('tab.rename'),
  category: 'tab',
  requires: ['view', 'name'],
  // ★rename (ADR-0057)★: one surface with human double-click inline edit (§5). An empty/blank name throws before invoke (same normalization as the TabBar boundary); view comes from the backend view_owner, so no window is needed.
  run: args => {
    const view = args?.view
    if (typeof view !== 'string' || view.length === 0) throw badArgument('[tab.rename] view (tab id) required')
    const name = args?.name
    if (typeof name !== 'string') throw badArgument('[tab.rename] name (string) required')
    const trimmed = name.trim()
    if (trimmed.length === 0) throw badArgument('[tab.rename] name cannot be blank')
    return useViewStore.getState().renameTab(view, trimmed)
  },
})

register({
  id: 'window.create',
  title: () => t('window.create'),
  category: 'window',
  // New empty window (1 empty tab) (D-6) → {window, window_id, number}, same set as the shell bus `window.create` answer (TRD S26-window-chrome §5-3).
  run: () => useViewStore.getState().createWindow(),
})

// ── Window state commands (TRD S26-window-chrome §6-4) ──
// Same ids as the shell bus table — ★no `help`★ (the same name on the daemon roster again bounces the whole registration packet — `offeredCommands` in `viewCommandBridge.ts`). All go to the single invoke `window_control`; each `answer` keeps exactly the fields of that bus answer (`bus/mod.rs` declarations) so both surfaces return the same fields.

// The `outcome` spelling of the bus `window.close` — the invoke answer's `close` is snake_case.
const CLOSE_OUTCOME: Record<WindowCloseResult, 'Closed' | 'HiddenAll' | 'Kept'> = {
  closed: 'Closed',
  hidden_all: 'HiddenAll',
  kept: 'Kept',
}

function registerWindowControl(
  id: string,
  title: () => string,
  action: WindowControlAction,
  answer: (outcome: WindowControlOutcome) => Record<string, unknown>,
): void {
  // The all-windows verbs (`hide_all` · `show_all`) ignore the `window` argument like the bus — the field invoke requires gets this window's label (the shell does not pick by it). A given `window` is still shape-checked with resolveWindow (an empty argument is usually an unfilled shell variable).
  const allWindows = action === 'hide_all' || action === 'show_all'
  register({
    id,
    title,
    category: 'window',
    run: args => {
      const target = resolveWindow(id, args)
      return tagShellRejection(
        id,
        useViewStore.getState().controlWindow(allWindows ? readWindowLabelFromHash() : target, action),
      ).then(answer)
    },
  })
}

registerWindowControl('window.minimize', () => t('window.minimize'), 'minimize', () => ({}))
registerWindowControl('window.maximize', () => t('window.maximize'), 'maximize', o => ({ deferred: o.deferred }))
registerWindowControl('window.unmaximize', () => t('window.unmaximize'), 'unmaximize', o => ({ deferred: o.deferred }))
registerWindowControl('window.raise', () => t('window.raise'), 'raise', o => ({
  shown_all: o.shown_all,
  focused: o.focused,
  pending: o.pending,
}))
registerWindowControl('window.hideAll', () => t('window.hideAll'), 'hide_all', () => ({}))
// ADR-0443: `ui` (shown · building) is part of the bus `window.showAll` answer — dropping it here would hide a UI still being built.
registerWindowControl('window.showAll', () => t('window.showAll'), 'show_all', o => ({ focused: o.focused, ui: o.ui }))

// F11 (ADR-0580). The shell reads which of the two it is, so two quick presses end where they began; an LLM names the state it wants with the bus's
//   `window.enterFullScreen` · `window.exitFullScreen`.
register({
  id: 'window.toggleFullScreen',
  title: () => t('window.toggleFullScreen'),
  category: 'window',
  oncePerPress: true,
  underModal: true,
  help: {
    summary:
      'Lets the dashboard window the call reaches cover its whole screen without its title row and tabs, or ends that when it does already. Refused with the reason when that window is not the one in front. For another window or the state you name, window.enterFullScreen · window.exitFullScreen.',
    effect: 'write',
    args: {},
  },
  run: () =>
    tagShellRejection(
      'window.toggleFullScreen',
      useViewStore.getState().controlWindow(readWindowLabelFromHash(), 'toggle_full_screen'),
    ).then(() => ({})),
})
// Chrome, Edge, VS Code and Windows Terminal; from a terminal too, as in VS Code and Windows Terminal.
registerDefaultKeybindings([{ key: 'f11', area: AREA.global, command: 'window.toggleFullScreen' }])

register({
  id: 'window.close',
  title: () => t('window.close'),
  category: 'window',
  // Popout = close · main = hide all windows (shell decides — TRD §5-4). `if_empty` matches the bus (§5-5); with it, omitting `window` falls back to this window's label, which the shell (finding only by window_id) cannot match — it closes nothing (`Kept`), so it throws.
  // ADR-0512: a person's close of a pop-out removes every panel in it — asked first, then that window closed by its id. Main's close
  //   hides the windows and removes nothing; the automatic `if_empty` close (a pop-out with no tab left) declares nothing.
  leaves: args => {
    if (args?.if_empty === true) return null
    const target = resolveWindow('window.close', args)
    const { windows } = useViewStore.getState()
    const label = windows[target] !== undefined ? target : Object.keys(windows).find(l => pageId(windows[l].windowId) === pageId(target))
    if (label === undefined || label === MAIN_WINDOW_LABEL) return null
    const win = windows[label]
    return { slots: win.tabs.flatMap(tab => tabSlotIds(tab.id)), args: { ...args, window: win.windowId } }
  },
  // ADR-0456: a person's call (`runAsHuman` — the title-bar button) hides as `user`; every other caller as `command`.
  run: (args, context) => {
    const raw = args?.if_empty
    if (raw !== undefined && raw !== null && typeof raw !== 'boolean') {
      throw badArgument(`[window.close] if_empty must be a boolean (got: ${quoteArg(raw)})`)
    }
    const ifEmpty = raw === true
    if (ifEmpty && (args?.window === undefined || args.window === null)) {
      throw badArgument('[window.close] if_empty requires window (the window_id of that window)')
    }
    const target = resolveWindow('window.close', args)
    const close = () =>
      tagShellRejection(
        'window.close',
        useViewStore.getState().controlWindow(target, 'close', ifEmpty, context?.human ? 'user' : 'command'),
      ).then(o => ({ outcome: o.close === null ? null : CLOSE_OUTCOME[o.close] }))
    // ADR-0338 decision 10: a person closing this pop-out (its title-bar ✕) is asked about its dirty preset drafts first; main's ✕
    //   only hides, and other callers close without asking. `leaves` has turned a known window's label into its window_id.
    const own = readWindowLabelFromHash()
    const isOwn = target === own || target === useViewStore.getState().windows[own]?.windowId
    const asking = context?.human && !ifEmpty && isOwn && own !== MAIN_WINDOW_LABEL
    return asking ? Promise.resolve(closeAsking('window', close)).then(done => done ?? { outcome: null }) : close()
  },
})

/**
 * ★spawn_into argument normalization (FIX 5)★: tab/slot = a UUID string or unspecified (null). A wrong type (a number etc.) used to degrade silently to null ("spawned but placed wrong"), so present-but-invalid throws **before** invoke to block the side-effecting spawn.
 */
function optionalUuidArg(v: unknown, name: string): string | null {
  if (v === undefined || v === null) return null
  if (!isUuid(v)) {
    throw badArgument(`[agent.spawnInto] ${name} must be a UUID string (got: ${quoteArg(v)})`)
  }
  return v
}

function findSlotContent(node: LayoutNode, slotId: string): SlotContent | null {
  if (node.type === 'slot') return node.id === slotId ? node.content : null
  return findSlotContent(node.a, slotId) ?? findSlotContent(node.b, slotId)
}

/**
 * A missing show field of a usage slot = the slot's current value if it is already usage (TRD §3 #20). The shell bus `layout.setSlotContent` merges inside the lock; this path does the same so both LLM paths agree. Not usage yet or view unknown → passed missing (shell serde default reads a missing field as true, `SlotContent::Usage`).
 * ★Based on the layout the webview received★ — it can drift from the shell's authoritative value (consecutive calls before the broadcast). The atomic merge is the shell's `set_usage_slot` (bus and `usageSlot.toggle*`). ★So an LLM sending usage content through this path (`__engramCmd`·cdp) gets both show_claude and show_codex★ — to keep a missing field at its current value use the bus `layout.setSlotContent`. This note is not in `prompts/engram-help.md` because that reader is a CLI agent that cannot call window JS.
 */
function mergeUsageShows(viewId: string, slotId: string, content: Record<string, unknown>): Record<string, unknown> {
  const layout = useViewStore.getState().layouts[viewId]?.layout
  const current = layout ? findSlotContent(layout, slotId) : null
  if (current?.type !== 'usage') return content
  const merged = { ...content }
  for (const field of USAGE_SHOW_FIELDS) if (merged[field] === undefined) merged[field] = current[field]
  return merged
}

register({
  id: 'layout.setSlotContent',
  title: () => t('slot.setContent'),
  category: 'layout',
  requires: ['viewId', 'slotId', 'content'],
  // ★set_slot_content (ADR-0063)★: human right-click = one surface with the LLM (§5).
  // ADR-0512: a person's switch of a settings slot to anything that does not show the same panel removes that panel — the settings tab
  //   list's choice; choosing the shown tab again removes nothing.
  leaves: args => {
    if (typeof args?.viewId !== 'string' || typeof args.slotId !== 'string') return null
    const slotId = pageId(args.slotId)
    const layout = useViewStore.getState().layouts[pageId(args.viewId)]?.layout
    const current = layout === undefined ? null : findSlotContent(layout, slotId)
    if (current?.type !== 'settings') return null
    const next = args.content as { type?: unknown; tab?: unknown } | undefined
    const same = next?.type === 'settings' && typeof next.tab === 'string' && shownSettingsTab(next.tab)?.id === shownSettingsTab(current.tab)?.id
    return same ? null : { slots: [slotId], args: { ...args } }
  },
  run: args => {
    const raw = args?.content
    if (typeof args?.viewId !== 'string') throw badArgument('[layout.setSlotContent] viewId required')
    if (typeof args.slotId !== 'string') throw badArgument('[layout.setSlotContent] slotId required')
    const viewId = pageId(args.viewId)
    const slotId = pageId(args.slotId)
    // The tag folds to the spelling declared in `SLOT_CONTENT_TYPES`, whatever letter case the caller used (ADR-0060/0063) — the CLI and this surface must agree.
    const type = matchDeclaredSpelling((raw as { type?: unknown } | undefined)?.type, SLOT_CONTENT_TYPES)
    if (!type) {
      throw badArgument(
        `[layout.setSlotContent] content.type must be a SlotContent variant (got: ${quoteArg(raw)})`,
      )
    }
    // The folded tag is put back — extra fields (agent_id etc.) pass through as the caller gave them, and only the tag is swapped.
    const content = { ...(raw as Record<string, unknown>), type }
    // Checked before the invoke: `{type:'agent'}` without its agent_id would fail late, in the shell's deserialization.
    const fieldError = SLOT_CONTENT_KINDS[type].fieldError?.(content) ?? null
    if (fieldError !== null) throw badArgument(`[layout.setSlotContent] ${fieldError} (got: ${quoteArg(content)})`)
    const sent = type === 'usage' ? mergeUsageShows(viewId, slotId, content) : content
    return useViewStore.getState().setSlotContent(viewId, slotId, sent as SlotContent)
  },
})

function isSpawnIntoRefusal(e: unknown): e is SpawnIntoRefusal {
  return typeof e === 'object' && e !== null && typeof (e as { message?: unknown }).message === 'string'
}

/**
 * A `spawn_into` refusal handed to the screen's launch consumer, then made the thrown error: a launch block or a created-asleep agent
 * is a [`LaunchRefusedError`]; a start that was not placed is a `CONFLICT` [`CommandFailure`] with `{agent_id, notices}` — the shell
 * bus `agent.spawnInto`'s placement refusal — and its notices reach the consumer too, shown and never acknowledged (a refusal
 * carries no token, so the set shows again on the next launch); a lost answer is an `OutcomeUnknownError`. Any other rejection passes as is.
 */
// ADR-0348
// ADR-0491
function spawnIntoFailure(e: unknown): unknown {
  if (!isSpawnIntoRefusal(e)) return e
  if (e.live_agent_id) {
    const notices = readLaunchNotices(e.notices)
    receiveLaunchNotices(e.live_agent_id, notices, null, false)
    return new CommandFailure('CONFLICT', e.message, { agent_id: e.live_agent_id, notices })
  }
  if (e.launch_blocked == null && e.created_agent_id == null) return shellOutcomeUnknown(e.message) ?? new Error(e.message)
  const refusal = new LaunchRefusedError(e.message, readLaunchBlocked(e.launch_blocked), e.created_agent_id)
  receiveLaunchRefusal(null, refusal)
  return refusal
}

register({
  id: 'agent.spawnInto',
  title: () => t('agent.spawnInto'),
  category: 'agent',
  requires: ['cwd', 'harness'],
  // ★spawn_into (D-7, TRD §6 G9)★: invokes the backend composite command (spawn + tab creation if needed + slot assignment; backend authority without store state — ADR-0057). Slot policy and failure visibility are the backend's.
  // ADR-0491: answers `{agent_id, notices}` like the shell bus `agent.spawnInto` — the notice rows a person sees in the popup
  //   (failure-reporting rule e); they and a refusal's block reasons also go to the screen's launch consumer, which shows them
  //   and acknowledges the answer's token, and drops a waiting set when the answer's set changed to empty (ADR-0503 d2). A refusal carries `code` / `args` on the thrown error (`spawnIntoFailure`). This
  //   command has no `help`, so it is not on the bus — an in-window caller (`__engramCmd`) reads them; were it relayed, the
  //   shell would keep `args` only for the codes of `WEBVIEW_ERROR_CODES`.
  // ★FIX 5★: tab/slot get UUID validation before invoke (bad value → throw before the spawn).
  run: args => {
    const cwd = requireText(args, 'cwd', 'agent.spawnInto')
    const tab = optionalUuidArg(args?.tab, 'tab')
    const slot = optionalUuidArg(args?.slot, 'slot')
    // ADR-0448: the harness and mode words of the bus `agent.spawnInto --harness --mode`. The harness is required, as in `agent.spawn` — no
    //   creation door picks one, and the daemon refuses an id it does not accept; the mode folds to its declared spelling here (the shell
    //   reads it as an enum).
    const harness = args?.harness
    if (typeof harness !== 'string' || !harness.trim()) throw badArgument(`[agent.spawnInto] harness is required: ${quoteArg(harness)}`)
    const mode = optionalModeArg('[agent.spawnInto]', 'mode', args?.mode) ?? null
    return invoke<SpawnIntoAnswer>('spawn_into', {
      window: resolveWindow('agent.spawnInto', args),
      tab,
      slot,
      harness: harness.trim(),
      mode,
      cwd,
    }).then(
      (answer) => {
        const notices = readLaunchNotices(answer.notices)
        receiveLaunchNotices(answer.agent_id, notices, readNoticeToken(answer.notice_token), answer.notices_changed === true)
        return { agent_id: answer.agent_id, notices }
      },
      (e: unknown) => {
        throw spawnIntoFailure(e)
      },
    )
  },
})
