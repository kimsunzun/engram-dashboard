// AgentClient — the single control surface the frontend depends on (daemon-design §3-a).
//
// Agent and daemon traffic goes only through it: components and stores call no invoke/Channel/WS for that. What the shell owns (layout, windows, settings, restore, preset drafts) is no daemon traffic —
//   its modules call Tauri invoke/listen directly (`viewStore.ts` · `shellMirror.ts` · `presetDrafts.ts`; ADR-0011 · ADR-0035), and so does the explicit daemon start (`daemonControl.ts`).
// Single implementation: ProtocolClient (protocol semantics) + a carrier (TauriTransport, ADR-0020); daemon-only (ADR-0029).
// Transport and base64/decoding stay inside the transport — the interface exposes only decoded byte chunks.

import type { KillHeldReason } from '../../crates/engram-dashboard-protocol/bindings/KillHeldReason'
import type { QueuedInputRow } from '../../crates/engram-dashboard-protocol/bindings/QueuedInputRow'
import type { UsageLimitSnapshot } from '../../crates/engram-dashboard-protocol/bindings/UsageLimitSnapshot'
import type { PeerAgents } from '../../crates/engram-dashboard-protocol/bindings/PeerAgents'
import type { PeerState } from '../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PtyFacts } from '../../crates/engram-dashboard-protocol/bindings/PtyFacts'
import type { Band } from '../../src-tauri/bindings/Band'
import type { HostFoldersArgs, HostFoldersOk } from './hostFolders'
import type {
  HarnessListArgs,
  HarnessListOk,
  LaunchNoticeRow,
  ProblemRow,
  LibraryReferenceGraphArgs,
  LibraryReferenceGraphOk,
  LibraryRefreshArgs,
  LibraryRefreshOk,
  RuntimeStatusArgs,
  RuntimeStatusOk,
  LibraryAddMountArgs,
  LibraryAddMountOk,
  LibraryCopyArgs,
  LibraryCopyOk,
  LibraryDeleteArgs,
  LibraryDeleteOk,
  LibraryDeletePlanArgs,
  LibraryDeletePlanOk,
  LibraryEmptyTrashArgs,
  LibraryEmptyTrashOk,
  LibraryFoldersArgs,
  LibraryFoldersOk,
  LibraryListArgs,
  LibraryListOk,
  LibraryListTrashArgs,
  LibraryListTrashOk,
  LibraryMoveArgs,
  LibraryMoveOk,
  LibraryNewFileArgs,
  LibraryNewFileOk,
  LibraryNewFolderArgs,
  LibraryNewFolderOk,
  LibraryReadArgs,
  LibraryReadOk,
  LibraryRelinkArgs,
  LibraryRelinkOk,
  LibraryRelocateMountArgs,
  LibraryRelocateMountOk,
  LibraryRemoveMountArgs,
  LibraryRemoveMountOk,
  LibraryRenameArgs,
  LibraryRenameOk,
  LibraryRenameMountArgs,
  LibraryRenameMountOk,
  LibraryRestoreArgs,
  LibraryRestoreDefaultArgs,
  LibraryRestoreDefaultOk,
  LibraryRestoreDeletedDefaultsArgs,
  LibraryRestoreDeletedDefaultsOk,
  LibraryRestoreOk,
  LibrarySkillMemberArgs,
  LibrarySkillMemberOk,
  LibrarySkillMembersArgs,
  LibrarySkillMembersOk,
  LibraryStatusArgs,
  LibraryStatusOk,
  PresetAddArgs,
  PresetAddOk,
  PresetHarnessTagsArgs,
  PresetHarnessTagsOk,
  PresetCheckArgs,
  PresetCheckOk,
  PresetGetArgs,
  PresetGetOk,
  PresetPreviewFolderArgs,
  PresetPreviewFolderOk,
  PresetRemoveArgs,
  PresetRemoveOk,
  PresetReorderArgs,
  PresetReorderOk,
  PresetSaveArgs,
  PresetSaveOk,
  PresetSetHarnessArgs,
  PresetSetHarnessOk,
  AgentAttachPresetArgs,
  AgentAttachPresetOk,
  AgentDetachPresetArgs,
  AgentDetachPresetOk,
  AgentDuplicateArgs,
  AgentDuplicateOk,
  AgentLaunchBlocksArgs,
  AgentLaunchBlocksOk,
  AgentNewAgentPresetArgs,
  AgentNewAgentPresetOk,
  AgentNoticesShownArgs,
  AgentNoticesShownOk,
  AgentPresetsArgs,
  AgentPresetsOk,
  AgentReorderPresetsArgs,
  AgentReorderPresetsOk,
  AgentRosterSummaryArgs,
  AgentRosterSummaryOk,
  AgentSetNewAgentPresetArgs,
  AgentSetNewAgentPresetOk,
  AgentSetWorkspaceArgs,
  AgentSetWorkspaceOk,
} from './busTypes'
import type {
  AgentBackendKind,
  AgentInfo,
  AgentProfile,
  AgentStatus,
  AgentOutputFormat,
  RestoreReport,
  RuntimeSnapshot,
  TerminalInfo,
} from './types'

/** When a stop leaves the agent alone (WS `Kill`) — the daemon checks and stops in one request. */
// ADR-0576
export interface StopCondition {
  /** While it works: its turn runs, or an input waits to be sent and the queue is not stopped by an error, or it is a terminal agent whose
   *  output says it works. */
  unlessWorking?: boolean
  /** When another incarnation than this one stands for it; with none left there it counts as stopped. */
  epoch?: number
}

/** A stop that left the agent alone (WS `KillHeld`); `epoch` = the incarnation that runs on. */
// ADR-0576
export interface HeldStop {
  reason: KillHeldReason
  epoch: number
}

/**
 * Answer of the queued input list query (ADR-0231) — same shape and words as the bus `agent.listQueuedInputs`. `inputs` = entries before their outcome, oldest first.
 * Word fields (`state` · `cancel.answer`) are strings — a newer daemon's words may come; an unknown value skips only that row.
 * `as_of_seq` = seq of the last list event the row reduced (`null` = none), matched against live events by the re-attach check and compared only within the `epoch` incarnation.
 * `stopped_after_error` = that incarnation is stopped after an error (mail is stopped).
 */
export interface QueuedInputListing {
  inputs: QueuedInputRow[]
  as_of_seq: number | null
  epoch: number
  stopped_after_error: boolean
}

/**
 * Input lease refusal text — **byte-identical** to `INPUT_LOCKED_REFUSAL` in the daemon `connection_core.rs` (a test measures it).
 * No `CODE:` prefix (same text as the `WriteStdin` refusal), so it is recognized by the text itself; the bus-side code of the same refusal is `CONFLICT`.
 */
// ADR-0231
export const INPUT_LOCKED_REFUSAL = 'input locked by another viewer; acquire first'

export type ConnectionState = 'connected' | 'reconnecting' | 'down'

/** A daemon `peer.*` or `phone.*` command name — the PC link UI's only daemon commands (ADR-0394, ADR-0553). */
export type PeerCommandName = `peer.${string}` | `phone.${string}`

/**
 * How long [`AgentClient.peerCommand`] waits for one reply before it rejects with [`CommandDeadlineError`] — per call, so an action of
 * several commands gives each its own wait. ★It must stay above the daemon's own answer★: the daemon seats an ordinary command for 7 s and
 * its 1 s sweep then answers `TIMEOUT`, so that answer normally comes first (about 8 s); this deadline covers a reply lost on the way, which
 * would otherwise wait for the shell's shared 30 s. Equal to the CLI's wait for the same seat (`CLI_CONTROL_READ_TIMEOUT_SECS`, agent
 * `types.rs`, which the daemon's compile-time check keeps above seat + sweep + margin — `docs/conventions/settings-ui-conventions.md`
 * rule 6); `protocolClient.test.ts` pins the two equal.
 */
// ADR-0369
export const PEER_COMMAND_DEADLINE_MS = 10_000

/**
 * The daemon bus commands [`AgentClient.busCommand`] sends, each with its arguments and its answer (the agent crate bindings — `busTypes.ts`).
 * Every library · preset · agent preset command is here, typed ahead of the screens that call it; any other command joins when a screen first calls it.
 */
export interface BusCommands {
  // ADR-0427
  'library.referenceGraph': { args: LibraryReferenceGraphArgs; ok: LibraryReferenceGraphOk }
  // ADR-0426: the reference graph's Refresh button — the scan's changed signal then re-fetches the graph.
  'library.refresh': { args: LibraryRefreshArgs; ok: LibraryRefreshOk }
  // ADR-0419 · ADR-0492: the library screen's commands. `library.move` · `rename` · `copy` · `delete` · `restore` ·
  //   `emptyTrash` wait the launch deadline on the shell link (`reply_deadline_of`).
  'library.addMount': { args: LibraryAddMountArgs; ok: LibraryAddMountOk }
  'library.copy': { args: LibraryCopyArgs; ok: LibraryCopyOk }
  'library.delete': { args: LibraryDeleteArgs; ok: LibraryDeleteOk }
  // ADR-0581: what a delete of the same paths would do; it changes nothing.
  'library.deletePlan': { args: LibraryDeletePlanArgs; ok: LibraryDeletePlanOk }
  'library.emptyTrash': { args: LibraryEmptyTrashArgs; ok: LibraryEmptyTrashOk }
  'library.folders': { args: LibraryFoldersArgs; ok: LibraryFoldersOk }
  'library.list': { args: LibraryListArgs; ok: LibraryListOk }
  'library.listTrash': { args: LibraryListTrashArgs; ok: LibraryListTrashOk }
  'library.move': { args: LibraryMoveArgs; ok: LibraryMoveOk }
  'library.newFile': { args: LibraryNewFileArgs; ok: LibraryNewFileOk }
  'library.newFolder': { args: LibraryNewFolderArgs; ok: LibraryNewFolderOk }
  'library.read': { args: LibraryReadArgs; ok: LibraryReadOk }
  'library.relink': { args: LibraryRelinkArgs; ok: LibraryRelinkOk }
  'library.relocateMount': { args: LibraryRelocateMountArgs; ok: LibraryRelocateMountOk }
  'library.removeMount': { args: LibraryRemoveMountArgs; ok: LibraryRemoveMountOk }
  'library.rename': { args: LibraryRenameArgs; ok: LibraryRenameOk }
  'library.renameMount': { args: LibraryRenameMountArgs; ok: LibraryRenameMountOk }
  'library.restore': { args: LibraryRestoreArgs; ok: LibraryRestoreOk }
  'library.restoreDefault': { args: LibraryRestoreDefaultArgs; ok: LibraryRestoreDefaultOk }
  'library.restoreDeletedDefaults': { args: LibraryRestoreDeletedDefaultsArgs; ok: LibraryRestoreDeletedDefaultsOk }
  'library.skillMember': { args: LibrarySkillMemberArgs; ok: LibrarySkillMemberOk }
  'library.skillMembers': { args: LibrarySkillMembersArgs; ok: LibrarySkillMembersOk }
  'library.status': { args: LibraryStatusArgs; ok: LibraryStatusOk }
  // The preset editor's commands.
  'preset.add': { args: PresetAddArgs; ok: PresetAddOk }
  'preset.harnessTags': { args: PresetHarnessTagsArgs; ok: PresetHarnessTagsOk }
  'preset.check': { args: PresetCheckArgs; ok: PresetCheckOk }
  'preset.get': { args: PresetGetArgs; ok: PresetGetOk }
  'preset.previewFolder': { args: PresetPreviewFolderArgs; ok: PresetPreviewFolderOk }
  'preset.remove': { args: PresetRemoveArgs; ok: PresetRemoveOk }
  'preset.reorder': { args: PresetReorderArgs; ok: PresetReorderOk }
  'preset.save': { args: PresetSaveArgs; ok: PresetSaveOk }
  'preset.setHarness': { args: PresetSetHarnessArgs; ok: PresetSetHarnessOk }
  // ADR-0348 · ADR-0490: the agent preset commands.
  'agent.attachPreset': { args: AgentAttachPresetArgs; ok: AgentAttachPresetOk }
  'agent.detachPreset': { args: AgentDetachPresetArgs; ok: AgentDetachPresetOk }
  'agent.duplicate': { args: AgentDuplicateArgs; ok: AgentDuplicateOk }
  'agent.launchBlocks': { args: AgentLaunchBlocksArgs; ok: AgentLaunchBlocksOk }
  'agent.newAgentPreset': { args: AgentNewAgentPresetArgs; ok: AgentNewAgentPresetOk }
  // ADR-0491: the launch-notice popup's acknowledgement (`src/lib/launchNoticeQueue.ts`).
  'agent.noticesShown': { args: AgentNoticesShownArgs; ok: AgentNoticesShownOk }
  'agent.presets': { args: AgentPresetsArgs; ok: AgentPresetsOk }
  'agent.reorderPresets': { args: AgentReorderPresetsArgs; ok: AgentReorderPresetsOk }
  'agent.rosterSummary': { args: AgentRosterSummaryArgs; ok: AgentRosterSummaryOk }
  'agent.setNewAgentPreset': { args: AgentSetNewAgentPresetArgs; ok: AgentSetNewAgentPresetOk }
  'agent.setWorkspace': { args: AgentSetWorkspaceArgs; ok: AgentSetWorkspaceOk }
  // ADR-0491: `agent.spawn` is not here — its bus answer records the launch notices as shown, and the shell link gives its
  //   envelope only the shared wait (`reply_deadline_of`).
  // The folders of the daemon's PC, for the phone's folder picker (ADR-0553).
  'host.folders': { args: HostFoldersArgs; ok: HostFoldersOk }
  // ADR-0441: the harness rows (`store/harnessStore.ts`).
  'harness.list': { args: HarnessListArgs; ok: HarnessListOk }
  // ADR-0469: the runtime store's progress — read through [`AgentClient.runtimeStatus`], which keeps the reply's socket marker.
  'runtime.status': { args: RuntimeStatusArgs; ok: RuntimeStatusOk }
}

/**
 * One reading of the runtime store — a `runtime.status` answer or a `RuntimeChanged` push — with `socketEpoch`, the shell's marker of the daemon socket it came on (ADR-0475;
 * the same marker as [`UsageSnapshotPull.socketEpoch`], ADR-0195 — it never rewinds within the shell process, so a larger one is a later socket).
 * The store's `revision` restarts at 0 when the daemon restarts, so revisions compare only within one socket. `0` = marker unknown (a carrier without a shell sends none).
 */
export interface RuntimeReading {
  snapshot: RuntimeSnapshot
  socketEpoch: number
}

/**
 * A bus command's refusal (the reply's `Err` — the command crate's `CommandError`). `message` = `CODE: text`, the shape the other refusals of this client take.
 * Every field may be missing on the wire (the edge accepts that — `AgentEvent::CommandReply` doc in messages.rs), so each is read defensively.
 * `args` = the code's arguments (absent = none); `retry` = the retry word (`never` · `same-request-id` · …) as sent.
 */
export class BusCommandError extends Error {
  readonly code: string
  readonly retry: string | null
  readonly args: Record<string, unknown> | null

  constructor(err: Record<string, unknown>) {
    const code = typeof err.code === 'string' ? err.code : 'INTERNAL'
    const text = typeof err.message === 'string' ? err.message : ''
    super(`${code}: ${text}`)
    this.name = 'BusCommandError'
    this.code = code
    this.retry = typeof err.retry === 'string' ? err.retry : null
    this.args = typeof err.args === 'object' && err.args !== null && !Array.isArray(err.args) ? (err.args as Record<string, unknown>) : null
  }
}

/**
 * The answer of an activation that started an agent (`Spawned`): the agent, and the launch notices of that start as the daemon sent them —
 * empty when there were none or this agent was already shown the same set. The webview's activations ask for popup-acknowledged
 * delivery, so the daemon records a changed set that is not empty only when the screen sends `noticeToken` back in
 * `agent.noticesShown` (ADR-0491); a changed empty set it records at once and gives no token (ADR-0503 d2). The receiver hands
 * all of it to the screen's consumer (`src/lib/launchFeedback.ts`).
 * `noticeToken` = `null` when there is nothing to acknowledge; `noticesChanged` = the set differs from the one recorded as
 * shown (also when it is empty, which the screen acknowledges nothing for), or this activation dropped the agent's set handed out
 * for acknowledgement and not acknowledged yet — either way the screen uses the flag to drop a set still waiting for that agent.
 */
// ADR-0348
// ADR-0491
export interface SpawnAnswer {
  agent: AgentInfo
  notices: LaunchNoticeRow[]
  noticeToken: string | null
  noticesChanged: boolean
}

/** Why a launch was refused — `AgentEvent::Error.launch_blocked`, the same object as the bus `agent.spawn` refusal's `args`: one row per reason. */
export interface LaunchBlocked {
  reasons: ProblemRow[]
}

/**
 * An activation refusal that carries structure (ADR-0348). `blocked` = why the launch was refused (`null` = not a launch block);
 * `createdAgentId` = the activation created that agent and it did not start — it is asleep: wake it rather than create another
 * (`null` = none). `message` is the daemon's text as is.
 * `code` and `args` follow the bus `agent.spawn` refusal (failure-reporting rule e — an LLM that launched through a webview command
 * reads the same rows): `CONFLICT` with `{reasons}` when nothing was created (a blocked create or wake), `INTERNAL` with
 * `{agent_id, reasons?}` when the created agent is asleep (`spawn_create_refusal` in `crates/engram-dashboard-agent/src/commands/spawn.rs`).
 * Approximate: the bus answers a created-asleep store failure through `store_error`, whose code this class does not see.
 */
export class LaunchRefusedError extends Error {
  readonly blocked: LaunchBlocked | null
  readonly createdAgentId: string | null
  readonly code: string
  readonly args: Record<string, unknown> | null

  constructor(message: string, blocked: LaunchBlocked | null, createdAgentId: string | null) {
    super(message)
    this.name = 'LaunchRefusedError'
    this.blocked = blocked
    this.createdAgentId = createdAgentId
    this.code = createdAgentId === null ? 'CONFLICT' : 'INTERNAL'
    const args: Record<string, unknown> = {}
    if (blocked !== null) args.reasons = blocked.reasons
    if (createdAgentId !== null) args.agent_id = createdAgentId
    this.args = Object.keys(args).length === 0 ? null : args
  }
}

function isRecordValue(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v)
}

/** Absent, or a list of strings. */
function isTextList(v: unknown): boolean {
  return v === undefined || v === null || (Array.isArray(v) && v.every((item) => typeof item === 'string'))
}

/** A block reason row whose every field the wording reads has its documented type (`ProblemRow` · `ProblemItemRow`). */
function isProblemRow(row: unknown): boolean {
  if (!isRecordValue(row) || typeof row.kind !== 'string' || typeof row.code !== 'string') return false
  if (row.item != null && typeof row.item !== 'string') return false
  if (!isTextList(row.via)) return false
  if (row.line != null && typeof row.line !== 'number') return false
  if (row.items == null) return true
  return (
    Array.isArray(row.items) &&
    row.items.every((entry: unknown) => isRecordValue(entry) && typeof entry.item === 'string' && isTextList(entry.via))
  )
}

// The warnings below name no row content: a row's args are outside text, and a pass-through override can hold a credential.

/**
 * The launch notice rows of an activation reply (`Spawned.notices` · the `spawn_into` answer — free JSON on the wire). A row without a
 * string `code` and `text` is dropped with a warning; absent = `[]`.
 */
export function readLaunchNotices(raw: unknown): LaunchNoticeRow[] {
  if (raw === undefined || raw === null) return []
  if (!Array.isArray(raw)) {
    console.warn(`[launchReply] notices is not a list; dropped type=${typeof raw}`)
    return []
  }
  const rows: LaunchNoticeRow[] = []
  for (const row of raw) {
    if (isRecordValue(row) && typeof row.code === 'string' && typeof row.text === 'string') {
      rows.push({ code: row.code, args: row.args, line: typeof row.line === 'number' ? row.line : null, text: row.text })
    }
  }
  if (rows.length < raw.length) console.warn(`[launchReply] notice rows that do not read dropped count=${raw.length - rows.length}`)
  return rows
}

/**
 * The acknowledgement token of an activation reply (`Spawned.notice_token` · the `spawn_into` answer's `notice_token`): a string,
 * else `null` — absent means nothing to acknowledge; any other type is dropped with a warning.
 */
// ADR-0491
export function readNoticeToken(raw: unknown): string | null {
  if (typeof raw === 'string') return raw
  if (raw !== undefined && raw !== null) console.warn(`[launchReply] notice_token is not a string; dropped type=${typeof raw}`)
  return null
}

/**
 * The block object of a refused activation (`Error.launch_blocked` · the `spawn_into` refusal — free JSON on the wire), or `null` when
 * absent or not `{reasons: [...]}`. A reason whose `kind`, `code`, `item`, `via`, `items` or `line` does not have its documented type
 * is dropped with a warning — the wording reads them.
 */
export function readLaunchBlocked(raw: unknown): LaunchBlocked | null {
  if (raw === undefined || raw === null) return null
  if (!isRecordValue(raw) || !Array.isArray(raw.reasons)) {
    console.warn('[launchReply] launch_blocked without a reasons list; dropped')
    return null
  }
  const reasons = raw.reasons.filter(isProblemRow) as ProblemRow[]
  if (reasons.length < raw.reasons.length) {
    console.warn(`[launchReply] block reasons that do not read dropped count=${raw.reasons.length - reasons.length}`)
  }
  return { reasons }
}

/**
 * A command that was handed on for sending and then got no reply — ★the daemon may have applied it★. Raised when the connection drops while
 * the command waits (`ProtocolClient`), when its reply holds no outcome (`ProtocolClient`), when the shell reports it sent with no reply —
 * the link dropped or its wait ran out — (`shellOutcomeUnknown`, `tauriTransport.ts`), and past a caller's deadline ([`CommandDeadlineError`]). `message` keeps the text those paths always gave.
 */
export class OutcomeUnknownError extends Error {
  private readonly bare: boolean

  /**
   * ★Its `String(e)` stays what the screens showed before it was typed★ (they show `String(e)` — `AgentList.tsx`): the name is left
   * `Error`, and `bare` gives the text alone, as the shell's rejection was a bare string.
   */
  constructor(message: string, opts: { bare?: boolean } = {}) {
    super(message)
    this.bare = opts.bare === true
  }

  override toString(): string {
    return this.bare ? this.message : super.toString()
  }
}

/**
 * A command that got no reply within its caller's deadline ([`PEER_COMMAND_DEADLINE_MS`]) — an outcome-unknown case; a reply that comes
 * later is dropped. `message` = `TIMEOUT: text`, the `CODE: text` shape of this client's other refusals.
 */
export class CommandDeadlineError extends OutcomeUnknownError {
  readonly command: string

  constructor(command: string, afterMs: number) {
    super(`TIMEOUT: no reply to ${command} within ${afterMs / 1000} s — it may or may not have been applied`)
    this.name = 'CommandDeadlineError'
    this.command = command
  }
}

/**
 * One copy of the shell usage cache (TRD S21 usage-limit-slot §1-8) — one highest revision per vendor received on the current socket, relative time fields moved by the time elapsed since receipt.
 * `socketEpoch` = that socket's marker (ADR-0195 — does not rewind within the shell process, so magnitude is socket order; unlike the incarnation marker, ADR-0163).
 * `0` = the shell has no socket: `snapshots` is empty and the receiver keeps the marker it holds.
 */
export interface UsageSnapshotPull {
  socketEpoch: number
  snapshots: UsageLimitSnapshot[]
}

/**
 * The daemon's plain terminals, every one in every state: an id that is not in it is a terminal that is gone. `rev` grows with every change and starts anew on
 * each connection, so lists compare by the pair. `socketEpoch` = the shell's marker of that connection; `0` = a carrier without a shell.
 */
// ADR-0603
export interface TerminalList {
  socketEpoch: number
  rev: number
  terminals: TerminalInfo[]
}

/** Which list says whether an output stream is there and which incarnation it has: the agents' or the plain terminals'. */
// ADR-0603
export type StreamOwner = 'agent' | 'terminal'

/** A decoded output chunk — transport-independent (base64/binary frames are already unpacked inside the client). */
export interface OutputChunk {
  /** seq issued by the agent OutputCore (monotonically increasing). */
  seq: number
  /**
   * frame kind (wsFrame.ts): 0=terminal raw bytes (xterm write) / 1=StructuredEvent JSON (ADR-0045 tag1).
   * A tag field, not a separate callback: seq dedup, the epoch guard and the pre-subscribe buffer then need not know the tag (one seq space, one delivery path).
   */
  tag: number
  /** raw payload — terminal bytes for tag0, StructuredEvent JSON UTF-8 bytes for tag1. */
  bytes: Uint8Array
}

/** Unsubscribe handle — must be called (on unmount/resubscribe). Internally it also cleans up the transport. */
export interface OutputSubscription {
  unsubscribe: () => void
}

/**
 * View output phase — the `onState` notification value and the value set of [`ViewOutputState.phase`].
 *
 * - `detached` — **no agent to attach to**: there is no connection, or the known roster does not have that id. Waits without sending requests; drawn content is **not erased**
 *   (the intent "this slot watches this agent" outlives the connection). "The roster itself is not known yet" (boot · webview reload · roster query failure) is not this value —
 *   there it just sends requests without a notification (unknown ≠ absent; merging them blocks output on one failed query).
 *   So receiving this while connected means the roster said that agent does not exist.
 * - `buffering` — accumulating (waiting for the replay boundary). Must not clear: it is not yet known what history will come. The same incarnation's overlap is absorbed by dedup;
 *   for a different incarnation the clear is issued separately by `onReset`.
 * - `live` — direct delivery.
 * - `error` — the re-request ladder is exhausted. Like `detached`, **nothing comes**, so the consumer must show it on screen — otherwise the slot stays a blank board with no signal.
 *   The screen content is not erased here either (clearing is `onReset` alone).
 */
export type ViewPhase = 'detached' | 'buffering' | 'live' | 'error'

/** An extra fact that comes only with the `'live'` notification (ADR-0226); when absent it reads as `continuesConversation: false`. */
export interface ReplayLiveInfo {
  /**
   * This incarnation was launched to resume a saved conversation — **not** that the resume succeeded (history may be 0 entries). Old daemons and shells do not carry it, so it is false.
   */
  continuesConversation: boolean
  /**
   * Marker of the incarnation that adopted this replay (opaque — match/mismatch only). ProtocolClient always carries it; without it the view skips the queued input re-attach check (ADR-0231).
   */
  epoch?: number
}

/**
 * View clear signal — **another incarnation's history is delivered from now on**.
 *
 * Receiver's duty: erase what is drawn and reset **its own seq guard too** — only the guard reset draws over, only the screen erased drops every new frame (a new incarnation numbers from 0 again).
 *
 * It comes at **arrival** time, not request time: the history follows on the same tick, so no empty screen shows. When the replay is refused or times out it does **not** come and the
 * previous incarnation's screen stays (intended — right after a daemon restart).
 */
export type ViewResetFn = () => void

/**
 * The terminal the replay that follows was drawn on, with the size its first chunk was written at. It comes after a clear signal and before the first replayed chunk, on the same tick; for
 * an empty replay too. It does not come when nothing is known of the terminal (a chat agent · an older daemon).
 */
// ADR-0564
export type ReplayStartFn = (pty: PtyFacts) => void

/**
 * The replayed chunks that follow were written at this size: the terminal's size changed there. Between two chunks of a replay, or behind the last one, on the same tick; never without a
 * [`ReplayStartFn`] call before. An older daemon does not say where the size changed: then only that call comes, with the size the terminal has now.
 */
// ADR-0567
export type ReplaySizeFn = (cols: number, rows: number) => void

/**
 * Per-view replay state snapshot (§5 LLM control surface — ADR-0046): lets the LLM/automation find error (ladder exhausted), detached etc. by type and decide on restarting. Minimal exposure.
 */
export interface ViewOutputState {
  agentId: string
  phase: ViewPhase
  /** Number of frames accumulated while buffering (debug · observation). */
  buffered: number
  /** Frames held after a gap in live (ADR-0231). Non-zero = the view waits for a seq that has not come and draws nothing after it; the wait has no time limit, so this is the only window onto the stall. */
  held: number
  /** Number of re-request ladder attempts (0 = no re-request yet). */
  attempts: number
}

/** The single surface for agent control/subscription: human UI clicks and (future) LLM calls share one entry point (§5). The implementation owns idempotency and retry policy of every side-effect method. */
export interface AgentClient {
  // ── connection state ──────────────────────────────────────────────────────────────
  readonly connectionState: ConnectionState
  /** The shell's connection band (TRD S21 trd-3-2-u5 §4-1) — `null` = none. The shell decides it; the frontend only renders it. A carrier without a shell never has one. */
  readonly connectionBand: Band | null
  /**
   * Cause text of the shell's last failed daemon start (human-readable, e.g. the unwritable data folder of ADR-0134), or null — whichever start failed:
   * the app's launch start, the tray item or an explicit request (ADR-0442). Only a cause shown under band ① (TRD S21 trd-3-2-u5 R14): it never raises a band.
   * It rides the connection state surface because a daemon that cannot start (data folder not writable) is otherwise indistinguishable from a causeless timeout (ADR-0134; §5 one control surface).
   * The shell writes it (`ConnectionStatus.cause`) and clears it when a new start attempt begins or a link connects; read as null while connected, under band ② (`version`),
   * the account band (ADR-0395), the volume band (ADR-0399), the no-PC band and under band ① `refused`.
   */
  readonly connectionError: string | null
  /**
   * Subscribes to state changes; returns the release function. Also notified when [`connectionBand`] or [`connectionError`] changes with the state word unchanged, so the subscriber can redraw.
   */
  onConnectionStateChange(cb: (state: ConnectionState) => void): () => void

  /**
   * **Explicit connection** — ADR-0021 §1. Called after the user's start (`DaemonControl.start`); attach-only over the shell: only the shell's
   * one start brings the daemon up (ADR-0442). Resets the state stopped by reconnecting (closedByUser/attempt).
   */
  connect(): Promise<void>
  /**
   * **Explicit disconnect (stops reconnecting, ADR-0021 note3)** — closedByUser=true settles on 'down' at once so the transport does not keep retrying a gone daemon (the shell link retries
   * without limit — ADR-0346). ProtocolClient itself (subscription router, callback registry) stays, so a later connect revives it (unlike close).
   */
  disconnect(): void

  // ── output subscription ──────────────────────────────────────────────────────────────
  /**
   * Per-view (slot) output subscription (ADR-0046). viewId = slot id — N views on the same agentId each have independent progress. Decoded bytes go to onChunk.
   * onState (optional) = phase notification ([`ViewPhase`]), with [`ReplayLiveInfo`] as the second argument only for `'live'`. onReset (optional) = clear signal ([`ViewResetFn`]).
   * onReplayStart (optional) = the terminal a replay was drawn on ([`ReplayStartFn`]). onReplaySize (optional) = its size changed inside the replay ([`ReplaySizeFn`]).
   * Released with the returned handle's unsubscribe. A missing connection does not reject: the view starts as `detached` and attaches when the agent list comes.
   */
  subscribeOutput(
    viewId: string,
    agentId: string,
    onChunk: (chunk: OutputChunk) => void,
    onState?: (state: ViewPhase, info?: ReplayLiveInfo) => void,
    onReset?: ViewResetFn,
    onReplayStart?: ReplayStartFn,
    onReplaySize?: ReplaySizeFn,
    /** Absent = an agent's; for a plain terminal `agentId` is the terminal's id. */
    owner?: StreamOwner,
  ): Promise<OutputSubscription>

  /**
   * Asks for the whole output of a view again, as if nothing of it had been drawn: `onReset` comes right before it. For a view that draws the same bytes differently now (a
   * terminal of another size). An unknown or detached view does nothing — a detached one gets everything when it attaches.
   */
  // ADR-0555
  replayView(viewId: string): void

  /** Per-view replay state query (§5 LLM control surface — ADR-0046), to observe error exhaustion (3 failed re-requests), stuck buffering etc. null for an unknown viewId. */
  getViewOutputState(viewId: string): ViewOutputState | null

  // ── status/list/restore events ─────────────────────────────────────────────────────
  /** Replaces the authoritative agent list (the basis for existence/removal decisions). */
  onAgentListUpdated(cb: (agents: AgentInfo[]) => void): () => void
  /** Individual status update (does not remove from the list). */
  onStatusChanged(cb: (id: string, status: AgentStatus, epoch: number) => void): () => void
  /** Boot restore result (S9). */
  onRestoreResult(cb: (report: RestoreReport) => void): () => void
  /** Live update of the profile list (create/delete/activate broadcast, AgentEvent::ProfileListUpdated routing); the store mirror is updated. */
  onProfileListUpdated(cb: (profiles: AgentProfile[]) => void): () => void
  /**
   * Usage snapshot broadcast (TRD S21 usage-limit-slot §1-8). Only the ones the shell picked for this window come. `socketEpoch` = that of [`UsageSnapshotPull`]; daemon frames of the direct carrier (no shell) carry none and come as `0`.
   * An old copy of the same vendor can come late (no ordering guarantee vs the pull) — telling them apart is the receiver's job.
   */
  onUsageLimitsUpdated(cb: (snapshot: UsageLimitSnapshot, socketEpoch: number) => void): () => void
  /**
   * The library changed (the daemon's bare `LibraryChanged` broadcast — ADR-0426): no payload; a view showing library data asks again. Bursts come — the receiver coalesces.
   * A connection the daemon skipped while its queue was full gets none, so a view also asks again on its own triggers.
   */
  onLibraryChanged(cb: () => void): () => void
  /**
   * An agent harness changed state (the daemon's `HarnessesChanged`) — `revision` only; a view showing harnesses asks `harness.list` again. A connection the daemon skipped while its queue was full gets none.
   */
  onHarnessesChanged(cb: (revision: number) => void): () => void
  /** The runtime store changed (the daemon's `RuntimeChanged`, relayed by the shell to every window) — the whole snapshot with the shell's socket marker ([`RuntimeReading`]). */
  onRuntimeChanged(cb: (reading: RuntimeReading) => void): () => void
  /**
   * The connection stands for another daemon from now on (a phone was given another PC): every copy of the old one's agents, output, library and
   * settings goes, with every mark that they were loaded. It comes after the old connection's end and before anything of the new daemon.
   */
  // ADR-0554
  onDaemonReplaced(cb: () => void): () => void
  /**
   * Peer-state broadcast (ADR-0394) — the daemon sends it while the app's UI is built (ADR-0468), on every change; the copies of one
   * connection come in order, so the last one is the current state. Same shape as the `peer.list` answer.
   */
  onPeerStateUpdated(cb: (state: PeerState) => void): () => void
  /**
   * The shell's copy of the last peer-state broadcast on the open connection, or `null` (none open, no push yet) — no daemon round
   * trip and no `peer.*` call, so it never makes this PC's ID (ADR-0389 d3 · ADR-0468). Call it **after** [`onPeerStateUpdated`] is set
   * up: the shell writes the copy before it emits the same event, so the answer is never older than an event already received.
   * On a carrier without a shell, always `null`.
   */
  getCachedPeerState(): Promise<PeerState | null>
  /**
   * The other PCs' agent rows (ADR-0550) — a whole snapshot of every listed PC that replaces the one before; same delivery as
   * [`onPeerStateUpdated`], in a message of its own.
   */
  onPeerAgentsUpdated(cb: (agents: PeerAgents) => void): () => void
  /** [`getCachedPeerState`] for the last agent rows — the same rule: call it **after** [`onPeerAgentsUpdated`] is set up. */
  getCachedPeerAgents(): Promise<PeerAgents | null>

  // ── plain terminals (ADR-0603) ──────────────────────────────────────────────
  /** The terminals changed: the whole new list. One older than the newest of its connection is not handed on. */
  onTerminalListUpdated(cb: (terminals: TerminalInfo[]) => void): () => void
  /**
   * Takes in the shell's copy of the list, for a page that came up after the daemon sent it: it comes through [`onTerminalListUpdated`], so set that up first.
   * Nothing is read without a connection: the next one begins with a list. Never rejects.
   */
  pullTerminals(): Promise<void>
  /** Asks the daemon for the list; it comes through [`onTerminalListUpdated`]. */
  requestTerminals(): Promise<void>
  /**
   * Starts the shell of a terminal that does not run, in its folder. One that ended is started only if `afterEpoch` is that end, so that two devices start it once.
   * resolve = its row, also when the shell did not start (its `state` says why); reject = the daemon refused it or the connection failed.
   */
  startTerminal(terminalId: string, afterEpoch?: number): Promise<TerminalInfo>

  // ── peer (ADR-0394) ─────────────────────────────────────────────────────────
  /**
   * Runs a daemon `peer.*` command on this app's own daemon connection — the daemon types that caller as the human (ADR-0394). resolve = the
   * command's answer object; reject = [`BusCommandError`] (the daemon refused), [`CommandDeadlineError`] when no reply came within
   * [`PEER_COMMAND_DEADLINE_MS`] of the call (a later reply is dropped; a command still waiting for the connection then is not sent), or a
   * connection error.
   * ★Callers are the PC link UI's human-only commands (`commands/peerCommands.ts`) and its reads★: `peers.read` (open on the LLM
   * surface) calls only `peer.list`, which answers the same whoever asks; every write goes through a `humanOnly` command, which the
   * relayable paths (`__engramCmd.run`, the bus bridge) refuse — a relayed agent call must never reach the daemon as the human.
   * Accepted bypass: this client object is also on `window.__ENGRAM_AGENT__` (the cdp surface — `clientFactory.ts`), so a process of
   * this OS account driving the WebView debugging port can call it directly; same-account processes are inside the trust boundary
   * (ADR-0395), and such a process could click the DOM anyway.
   */
  peerCommand(name: PeerCommandName, args: Record<string, unknown>): Promise<unknown>

  // ── usage ────────────────────────────────────────────────────────────────
  /**
   * ⟳ — makes that vendor's usage be queried again now. resolve = the daemon received it (`Ack`), not that a value came (it comes via [`onUsageLimitsUpdated`]).
   * The daemon merges overlapping requests into one and does not query within a refusal (429) deadline. Rejects when the connection drops.
   */
  refreshUsageLimits(vendor: AgentBackendKind): Promise<void>
  /**
   * Pulls the shell usage cache (no daemon round trip). Call it **after** setting up [`onUsageLimitsUpdated`] — calling first misses the broadcasts in between.
   * On a carrier without a shell, always `{socketEpoch: 0, snapshots: []}`.
   */
  getUsageSnapshot(): Promise<UsageSnapshotPull>

  // ── commands ──────────────────────────────────────────────────────────────────
  /**
   * ad-hoc spawn — only cwd and harness, no profile beforehand (the daemon makes a profile on the spot and puts it on the roster). `harness` is **required**
   * (ADR-0448 — no creation door picks one); `mode` omitted = the harness's default.
   * resolve = the agent and its launch notices ([`SpawnAnswer`]); a refusal with block reasons or a created-asleep agent rejects with [`LaunchRefusedError`].
   */
  spawnAgent(cwd: string, harness: string, mode?: AgentOutputFormat): Promise<SpawnAnswer>
  /**
   * Stops the agent. resolve = `undefined` once it is stopped, or what `condition` left running ([`HeldStop`]). Without one it stops whatever stands for
   * the agent and always resolves `undefined` — a person's stop goes through `stopAsPerson` (`components/agent/stopAgent.ts`), which asks.
   */
  // ADR-0576
  killAgent(agentId: string, condition?: StopCondition): Promise<HeldStop | undefined>
  interruptAgent(agentId: string): Promise<void>
  writeStdin(agentId: string, data: Uint8Array): Promise<void>
  resizePty(agentId: string, cols: number, rows: number): Promise<void>
  getAgents(): Promise<AgentInfo[]>
  getSnapshot(agentId: string): Promise<unknown[]>
  /** Queued input list query (ADR-0231 — WS `ListQueuedInputs`). Does not look at the input lease. A sleeping agent rejects with `NOT_FOUND: …`. */
  listQueuedInputs(agentId: string): Promise<QueuedInputListing>
  /**
   * Cancels one queued input — same command as the on-screen ✕ (WS `CancelQueuedInput`). resolve = outcome word (`requested` = passed on, the outcome comes as a list event ·
   * `cancelled` = cancelled right away · a newer daemon may send an unknown word). reject = `NOT_FOUND: …` (unknown or already settled id) · `INTERNAL: …` ·
   * the input lease refusal is the [`INPUT_LOCKED_REFUSAL`] text as is, with no code prefix (same as `WriteStdin`).
   */
  cancelQueuedInput(agentId: string, inputId: string): Promise<string>
  /**
   * Sends one daemon bus command (WS `Command{envelope}`, answered by `CommandReply`) and resolves its `Ok` value as the typed answer of [`BusCommands`].
   * Rejects with [`BusCommandError`] on the command's refusal; with the carrier's error when the connection drops or the shell's reply limit passes.
   * The daemon finds the command's owner by name — a command another client owns is delivered there.
   */
  busCommand<N extends keyof BusCommands>(name: N, args: BusCommands[N]['args']): Promise<BusCommands[N]['ok']>
  /** Asks the bus `runtime.status` and answers it in the push's shape with the socket marker the shell put on the reply ([`RuntimeReading`]). Rejects like [`busCommand`]. */
  runtimeStatus(): Promise<RuntimeReading>

  // ── profile CRUD ────────────────────────────────────────────────────────────
  listProfiles(): Promise<AgentProfile[]>
  /**
   * Registers a profile that launches agent harness `harness` (any id — the daemon refuses one it does not accept) and does not spawn it.
   * `mode` picks the render mode, fixed at creation (ADR-0044 · ADR-0078): 'Terminal'=PTY (xterm), 'StreamJson'=headless NDJSON (RichSlot). Omitted = `'Terminal'` (the daemon's default for `CreateProfile` — unlike `spawnAgent`, whose omitted mode is the harness's default).
   * No caller in the app: creating an agent there starts it (ADR-0550, `spawnAgent`). Kept for a caller of this client that only registers one (`window.__ENGRAM_AGENT__`).
   */
  createHarnessProfile(
    name: string,
    cwd: string,
    harness: string,
    extraArgs: string[],
    env: [string, string][],
    autoRestore: boolean,
    mode?: AgentOutputFormat,
  ): Promise<AgentProfile>
  deleteProfile(agentId: string): Promise<void>
  /** Activates a reserved agent. resolve = the agent and its launch notices ([`SpawnAnswer`]); a refusal with block reasons rejects with [`LaunchRefusedError`]. */
  spawnProfile(agentId: string, resume: boolean): Promise<SpawnAnswer>
  setProfileAutoRestore(agentId: string, autoRestore: boolean): Promise<void>
  /**
   * Set/clear the profile display-name override (ADR-0061, §5): string → store, null → clear (back to the cwd basename). trim, empty-string refusal and unchanged-value skipping are the caller's (UI)
   * job — only a valid value or explicit null comes here. Reply=Ack(void); the display name update comes with the next ProfileListUpdated broadcast (no optimistic update). Error for an unknown id.
   */
  renameProfile(agentId: string, name: string | null): Promise<void>
  /**
   * Re-parent a profile (ADR-0072, §5). Moves childId under parentId (null → root). One level only — the backend refuses cycle/self/2 levels/non-existent parent (Error).
   * Reply=Ack(void); the hierarchy update comes with the next ProfileListUpdated broadcast (no optimistic update). Human drag and LLM calls share the entry point.
   */
  reparentProfile(childId: string, parentId: string | null): Promise<void>
}
