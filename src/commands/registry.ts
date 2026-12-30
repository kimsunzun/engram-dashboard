// ADR-0055 ★Not a state authority★: holds only discovery/routing/meta. A handler routes to an existing entry point (store action / existing invoke) — 0 new singletons · 0 new arg parsing, ADR-0035 layout authority kept.
// Consumers (human clicks · global keydown · window.__engramCmd) all go through the single run(id, args, context?) (§5).
// ★Stay DOM-free★: a pure Map, unit-tested headless (vitest); DOM/Tauri dependence lives in adapters (*Commands.ts) and the keymap (`src/keymap/`). DOM types appear only in [`KeyContext`]'s type.

import { confirmLeave } from '../slots/settings/leaveCheck'

/** Each handler destructures only the keys it needs (no variadic arguments, ADR-0055). */
export type CommandArgs = Record<string, unknown>

/**
 * What a key press tells the command it runs (ADR-0505): built by the keymap's resolver for the row that matched, read by
 * [`Command.when`] and handed to the run through [`RunContext.key`].
 */
export interface KeyContext {
  /** The canonical key string of the row that matched (e.g. `ctrl+tab`). */
  key: string
  /** The area value of the row that matched. */
  area: string
  /**
   * Target arguments from the area chain (or the focused-slot fallback) with the row's `args` over them — what the run receives, except that
   * a command that declares `leaves` runs with the arguments its leave target resolved (ADR-0512).
   */
  args: CommandArgs
  /** The keydown's target (the focused element). */
  target: Element | null
  /** The matched area's element; `global`'s is the document. */
  areaElement: Element | Document
  /** The keydown is a repeat (key held). */
  repeat: boolean
}

/**
 * Who is asking, beside the arguments. `requestId` = the bus envelope's id when the call came through the bus bridge
 * (`viewCommandBridge`); absent for an in-window call (`__engramCmd`, keys, clicks). A handler that changes shell state
 * on its way passes it so the shell can refuse a change past that envelope's deadline; without it no caller waits on a
 * bridge deadline, so there is none to check.
 */
export interface RunContext {
  requestId?: string
  /**
   * Set by [`runAsHuman`] alone ([`run`] drops it from its caller's context) — the call is a person's click or key, or `dispatch.runAutomatic`'s. A handler whose shell action reads who started it passes
   * it on (`window.close` → the hide's `origin`, ADR-0456: only a person's hide may show the first-hide notice).
   */
  human?: true
  /** Set by [`runAsHuman`] alone, for a key run ([`run`] drops it, as it drops `human`) — the key context the row matched with. */
  key?: KeyContext
}

/**
 * A failure with a code the bus bridge carries to the caller (`report_command_outcome`) — the shell lets only the codes
 * it advertises for webview commands through (`WEBVIEW_ERROR_CODES` in `src-tauri/src/view_commands.rs`); any other
 * code, like a plain `Error`, reaches the caller as `INTERNAL`. `args` = the code's arguments (e.g. `candidates`).
 */
export class CommandFailure extends Error {
  readonly code: string
  readonly args: Record<string, unknown> | null

  constructor(code: string, message: string, args: Record<string, unknown> | null = null) {
    super(message)
    this.name = 'CommandFailure'
    this.code = code
    this.args = args
  }
}

/** The shape of one argument field — unfolds directly into a JSON Schema fragment (shell `view_commands.rs`). */
export interface CommandArgSchema {
  type?: 'string' | 'number' | 'integer' | 'boolean' | 'object' | 'array'
  enum?: string[]
  description?: string
}

/**
 * A description that makes this command callable from outside — ★if present it goes on the bus, if absent it stays only inside this window★.
 * Arguments cannot be filled from the name alone (ADR-0156 — removes the round trip of asking the owner back). On the Rust side the declaration macro fills it; TypeScript has no macro, so **this is the only place written by hand**.
 * The shell unfolds it into one daemon catalog entry (`src-tauri/src/view_commands.rs`).
 */
export interface CommandHelp {
  /** What this command does — one line. */
  summary: string
  /**
   * Read or write — ★it cannot be omitted★. Rust decides this next to compilation with `#[effect(..)]`; TypeScript has no such place, and a shell default would advertise a false marker the day the first query command is attached — this value feeds the daemon's write-retention accounting,
   * so whoever attaches `help` must answer every time (the shell drops an entry lacking this field from registration).
   */
  effect: 'read' | 'write'
  /** Argument name → shape. Omit if there are no arguments. */
  args?: Record<string, CommandArgSchema>
  /** Argument names that must be present. */
  required?: string[]
  /**
   * Argument names that take an agent — the webview's `#[agent_ref]` (ADR-0308): on the bus the daemon turns a name there into the
   * agent id before the call reaches `run`, answering `NOT_FOUND` / `CONFLICT` itself. An in-window call (`__engramCmd`) skips the
   * daemon, so the handler still gets whatever was passed and must check it is an id. Only declared `args` count (shell
   * `ViewCommandHelp::agent_args` in `src-tauri/src/view_commands.rs`).
   */
  // ADR-0503 d6
  agentArgs?: string[]
}

/** What a person's call of a command removes from the page ([`Command.leaves`]). */
export interface LeaveTarget {
  /** The slots whose panels the call removes. */
  slots: string[]
  /** The call's arguments with every target the command would resolve when it runs made explicit. */
  args: CommandArgs
}

export interface Command {
  /** Globally unique id (e.g. 'tab.next'). Consumers direct execution by this id alone. */
  id: string
  /** Human-readable name (menu display · `list()`), a function called each time it is shown so it follows the current UI language. Do not call `t()` at registration and close over the result (ADR-0373). */
  title: () => string
  /** Category for grouping (palette sections, etc.). */
  category?: string
  /** A description that makes it callable from outside (LLM · CLI). ★Omitted = runs only inside this window★ — the shell puts on the daemon registry only commands that have it (`offeredCommands` in `commands/viewCommandBridge.ts`). */
  help?: CommandHelp
  /**
   * ★If present, this command runs **only on the human path** — the value is the reason (carried as is in the rejection wording)★.
   *
   * One registry entry **serves two consumers**: human clicks (`dispatch.fireAndForget` → [`runAsHuman`]) · keys (`dispatch.runFromKey` → [`runAsHuman`]) and the LLM surface (`window.__engramCmd` · the bus bridge → [`run`]) — mostly an advantage (§5 「drive the same handle」),
   * but an **action that must be open to only one of the two** makes that dual role a hole. The closing axis is **the caller, not an argument value**, so `when` cannot tell them apart (it is a UI context gate read only by the keybinding consumer; neither [`run`] nor [`runAsHuman`] reads it).
   *
   * ★Check before writing — this field is an exception to §5, and an exception needs a reason★: 「a UI the LLM cannot get past is in the way」 is **not** a reason (a defect to fix). A legitimate reason is 「a **policy decision** that a human must be there, whose canonical source lives elsewhere」.
   *
   * ★Today's users = the PC link UI's trust actions (`peers.*` in `peerCommands.ts`)★ — canonical source = ADR-0394 (humans approve trust changes): those commands call the daemon's `peer.*` on the shell's own connection, which the daemon types as the human, so a relayed run would turn an agent's call into a human one. (The two codex creation doors once used it and lifted the gate, and ADR-0448 removed the per-harness LLM creation policy — the head comment of `agentCommands`.)
   * The gate's behavior is measured by `registry.test.ts` with a synthetic command and by `peerCommands.test.ts`.
   *
   * ★On a different axis from `help`★ — no `help` = **not advertised** on the daemon registry, and that does not block execution (the bus bridge's `settle` calls `run` as long as there is a name). Removing the advertisement is not closing it.
   */
  humanOnly?: string
  /**
   * If present, no file row may bind this command to a key — the value is the reason, carried in the refusal (`keybindings.set`) and
   * in the file row's problem (`keymap/rows.ts`). For commands whose arguments only an explicit caller can give.
   */
  noKeyRows?: string
  /**
   * The key gate (ADR-0055, ADR-0527): read only by the keymap, never by [`run`] or [`runAsHuman`] — an explicit call has already
   * decided. False (or a throw) = the row is skipped and the next row, then outer areas, are tried; the key flows on if none applies.
   */
  when?: (ctx: KeyContext) => boolean
  /**
   * Argument names the run throws without, for a window-only command (no `help`; a bus command states them in `help.required`). The
   * keymap reports a user row that neither its `args` nor a key press can fill (the target names `slotId`, `viewId`, `agentId`,
   * `window`) instead of letting the key fail on every press.
   */
  requires?: readonly string[]
  /**
   * One press of its key runs it once: a repeat of a held key is taken and runs nothing, wherever it arrives (`handleKeydown`; when a repeat of any other key is
   * taken stands there) — for what opens or closes something (Chromium `accelerator_table.cc` lets only next / previous tab, pane and find result and move tab repeat). Not a `when`: a false `when` lets the key go on.
   */
  oncePerPress?: true
  /**
   * The browser still does what it does by itself on the key, because that is what the command is for (a paste). The key goes neither to the element nor
   * to outer areas, as for every command.
   */
  // ADR-0584
  keepsDefault?: true
  /**
   * Its key also runs it while an IME composes, when every other key is the IME's (`classifyKeydown`); a key the IME takes itself (229) stays the IME's.
   * Unbound, the key is noted then as well (`heldKeyIsUnbound`).
   * ★Only for a command that leaves the composition alone and puts what it does after it★ (`components/slot/terminal/useTerminalPaste.tsx`).
   */
  whileComposing?: true
  /**
   * Its key also runs it while a dialog is open, when every other row waits (`handleKeydown`). ★Only for what a person needs to get the window itself
   * back★: a dialog is answered before anything beneath it changes (ADR-0484).
   */
  // ADR-0580
  underModal?: true
  /**
   * A key run's failure this command expects (ADR-0237): matched failures keep only the warn line; any other failure of a key run
   * shows the key-run failure band (`dispatch.runFromKey`).
   */
  quietKeyFailures?: (err: unknown) => boolean
  /** The run shows its own failures to the person who started it: a failure of a click or a key run keeps the warn line and adds no band (`dispatch.ts`). */
  showsFailures?: true
  /**
   * ADR-0066: this command places content in a slot — from a key, a frame that is not a content slot (the agent tree) is no target and
   * the window's focused slot is used instead. Other slot commands take the frame the key was pressed in.
   */
  placesContent?: true
  /**
   * ADR-0512: the slots a person's call would remove from the page — [`runAsHuman`] asks the in-page leave seam (`confirmLeave`) about
   * them first and then runs the command with the `args` resolved here, so the prompt cannot change the target. `null` = this call
   * removes none. Only [`runAsHuman`] reads it; [`run`] (agents, the bus) never asks.
   */
  leaves?: (args?: CommandArgs) => LeaveTarget | null | Promise<LeaveTarget | null>
  /** Route to an existing store action/invoke. The return is passed through as is — some are Promises (e.g. layout createTab → Promise<id>), so cdp/call sites must be able to await. */
  run: (args?: CommandArgs, context?: RunContext) => unknown
}

const registry = new Map<string, Command>()

/** A duplicate id is warned about, then registered (dev safety — reveals adapter double loads and typos); the last registration wins (so HMR re-evaluation updates to the latest definition). */
export function register(cmd: Command): void {
  if (registry.has(cmd.id)) {
    console.warn(`[commands] duplicate id re-registered — overwrote the existing command: '${cmd.id}'`)
  }
  registry.set(cmd.id, cmd)
}

/** The common part of the two entry points — only resolves the id (the gate differs per caller). */
function resolve(id: string): Command {
  const cmd = registry.get(id)
  if (!cmd) {
    throw new Error(`[commands] unknown command id: '${id}'`)
  }
  return cmd
}

/**
 * ★The entry point of the LLM surface★ — `window.__engramCmd.run` · the bus bridge (`viewCommandBridge`) · cdp eval come here; human clicks and keys go to [`runAsHuman`] (via `dispatch.fireAndForget` and `dispatch.runFromKey`).
 * An unknown id clearly throws (a silent no-op makes LLM/cdp debugging hard). The handler return is returned as is → call sites can await a Promise.
 * ★`humanOnly` blocks only here★ — see that field's doc. The rejection is not silent (it throws carrying the reason), so the LLM does not read it as 「pressed, but nothing happened」 and circle the same spot.
 */
export function run(id: string, args?: CommandArgs, context?: RunContext): unknown {
  const cmd = resolve(id)
  if (cmd.humanOnly) {
    throw new Error(
      `[commands] '${id}' is not run through this surface (LLM · bus) — ${cmd.humanOnly}`,
    )
  }
  if (context === undefined) return cmd.run(args)
  // ADR-0456: the human mark and the key context belong to `runAsHuman` alone — a caller of this surface (`__engramCmd.run` passes
  //   its third argument here) cannot claim either.
  const passed: RunContext = { ...context }
  delete passed.human
  delete passed.key
  return cmd.run(args, passed)
}

/**
 * ★The entry point of the human path★ — only clicks · keybindings · what the screen itself starts for the person call it (`dispatch.fireAndForget`, for keys `dispatch.runFromKey`, for the last `dispatch.runAutomatic`, the copy template, the PC link buttons of the PC connection tab, its dialogs and main's approval popup, which await the answer to show it — `useHumanAct` in `slots/settings/pcLink/peerUi.tsx` — and the screen's link helpers `showInReferenceGraph` in `commands/referenceGraphCommands.ts` and `showAgentLink` in `commands/agentLinks.ts`); not passing the `humanOnly` gate is why it exists.
 * ★Do not expose this to `__engramCmd` (`store/eventBus.ts`) or the bus bridge (`commands/viewCommandBridge.ts`)★ — exposing it gives the gate of [`run`] a bypass. ★No gate measures that prohibition (call-site discipline)★ — `commands/registry.test.ts` only shows the two entry points behave differently.
 * ★A command that declares [`Command.leaves`] waits for the in-page leave seam★ (ADR-0512) and so returns a Promise — of its result, or
 * `undefined` when the person cancels (a resolve, not a rejection: `fireAndForget` reports nothing). For every other command it returns
 * the handler's own result unchanged, at once — a Promise only when the handler itself returns one.
 */
export function runAsHuman(id: string, args?: CommandArgs, key?: KeyContext): unknown {
  const cmd = resolve(id)
  const context: RunContext = key === undefined ? { human: true } : { human: true, key }
  const leaves = cmd.leaves
  if (leaves === undefined) return cmd.run(args, context)
  return (async () => {
    // The targets are resolved once, before the prompt, and the command runs with them after it.
    const target = await leaves(args)
    if (target !== null && !(await confirmLeave(target.slots))) return undefined
    return cmd.run(target === null ? args : target.args, context)
  })()
}

/**
 * ★Give `help` as a value copy — a shallow copy is not enough★: the snapshot contract of the two functions below broke at that field once `help` became an object (`list().find(...)!.help.summary = 'x'` directly changed a registered command, bypassing the Map entry).
 * Split down through the nested levels (each field of `args`, the `enum` array, `required`, `agentArgs`) so no alias remains.
 */
function copyHelp(help: CommandHelp | undefined): CommandHelp | undefined {
  if (!help) return undefined
  const args = help.args
    ? Object.fromEntries(
        Object.entries(help.args).map(([field, schema]) => [
          field,
          { ...schema, ...(schema.enum ? { enum: [...schema.enum] } : {}) },
        ]),
      )
    : undefined
  return {
    ...help,
    ...(args ? { args } : {}),
    ...(help.required ? { required: [...help.required] } : {}),
    ...(help.agentArgs ? { agentArgs: [...help.agentArgs] } : {}),
  }
}

/**
 * undefined if absent. ★Differs from run()★: run executes (throws on an unknown id), get is a pure lookup (discovery/meta). Not a state authority.
 * ★Returns a copy★ (FIX-C): handing over the stored original would let a caller swap the registry Map entry with getCommand(id)!.run = evil and bypass the register()/duplicate-warning invariant. list() gives the same copy. `help` needs the nested split ([`copyHelp`]). No hot path → copy cost ignored.
 */
export function getCommand(id: string): Command | undefined {
  const cmd = registry.get(id)
  return cmd
    ? { ...cmd, help: copyHelp(cmd.help), ...(cmd.requires ? { requires: [...cmd.requires] } : {}) }
    : undefined
}

/** A command as `list()` gives it — the title resolved to text. */
type CommandSummary = Pick<Command, 'id' | 'category' | 'help' | 'humanOnly'> & { title: string }

/**
 * A meta snapshot of registered commands (for discovery — palette · LLM introspection). Titles are resolved at the call, in the current UI language (ADR-0373).
 * ★`humanOnly` is carried too★ — the reader of this list is exactly who [`run`] will block; without it the LLM learns it is closed only after calling what it saw in the list (the asking-back round trip §5 meant to remove).
 */
export function list(): CommandSummary[] {
  return Array.from(registry.values()).map(
    ({ id, title, category, help, humanOnly }) => ({
      id,
      title: title(),
      category,
      help: copyHelp(help),
      humanOnly,
    }),
  )
}

/** Test only — registry reset (isolation between tests). Do not call from production code. */
export function __resetRegistryForTest(): void {
  registry.clear()
}
