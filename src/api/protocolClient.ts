// ProtocolClient — the carrier-independent implementation of AgentClient (ADR-0020, TRD Stage 3, ADR-0046 view-direct replay).
//
// View-direct replay (ADR-0046): progress state lives **per webview view (slot)**, so subs are keyed by viewId (slot id), not agentId — N views on the same agent keep independent progress.
// The replay boundary is the replayBoundary control event the transport raises (the normalized tag=255 marker); a view sort+dedup flushes only on a success marker at or above the myGen its own requestReplay returned.
//
// ★The attach trigger is the roster, not the socket (ADR-0046 amend)★: on disconnect a view only settles into `detached` (screen and cursor kept, no requests). The only trigger to request again is
// observing the agent in the authoritative roster (observeRoster). A restarted daemon's roster is empty; a socket re-transition trigger would fire a full Subscribe at agents that are not alive (refusal storm).
//
// "Same session" is checked against the incarnation marker the roster states, never inferred. The marker is a random number per incarnation, so its magnitude means nothing —
// ★never compare two markers by size here★ (it would invent "newer"). Frame side: mismatch = not mine (drop); only the authoritative roster decides that the incarnation changed.
// A dropped frame is not lost — the attach claims a full replay again.
//
// ★The next seq delivered to a view is always `last+1` (ADR-0231)★: the daemon issues seq and pushes the ring inside the replay lock but fans out outside it (ADR-0006), so N+1 can reach a view before N.
// Passing it and raising the cursor would make dedup permanently drop the late N (a pending list event would leave that window's list wrong). So frames after a gap are held and passed in order
// once the gap fills — in live and at the buffer→live boundary (flush); without a gap they pass at once.
// ★There is no time limit on waiting for a gap★ (a time limit is a magic number deciding the right answer — ADR-0038): the daemon sink and shell relay do not skip seqs (placeholder · interrupt),
// and the held amount is bounded only by the hold cap — on overflow it returns to the buffer phase and claims a full replay again (`holdLive`).

import type { Band } from '../../src-tauri/bindings/Band'
import {
  BusCommandError,
  CommandDeadlineError,
  LaunchRefusedError,
  OutcomeUnknownError,
  PEER_COMMAND_DEADLINE_MS,
  readLaunchBlocked,
  readLaunchNotices,
  readNoticeToken,
} from './agentClient'
import type {
  AgentClient,
  BusCommands,
  ConnectionState,
  HeldStop,
  OutputChunk,
  OutputSubscription,
  QueuedInputListing,
  ReplayLiveInfo,
  ReplaySizeFn,
  ReplayStartFn,
  RuntimeReading,
  PeerCommandName,
  SpawnAnswer,
  StopCondition,
  StreamOwner,
  TerminalList,
  UsageSnapshotPull,
  ViewOutputState,
  ViewPhase,
  ViewResetFn,
} from './agentClient'
import type { AgentCommand as WireCommand } from '../../crates/engram-dashboard-protocol/bindings/AgentCommand'
import type { QueuedInputRow } from '../../crates/engram-dashboard-protocol/bindings/QueuedInputRow'
import type { UsageLimitSnapshot } from '../../crates/engram-dashboard-protocol/bindings/UsageLimitSnapshot'
import type { RuntimeEntry } from '../../crates/engram-dashboard-protocol/bindings/RuntimeEntry'
import type { RuntimeEntryRow, RuntimeStatusOk } from './busTypes'
import type { PeerAgents } from '../../crates/engram-dashboard-protocol/bindings/PeerAgents'
import type { PeerState } from '../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PtyFacts } from '../../crates/engram-dashboard-protocol/bindings/PtyFacts'
import type { PtySizeFrom } from '../../crates/engram-dashboard-protocol/bindings/PtySizeFrom'
import { pcOnlyRefusal } from './pcOnly'
import type { InboundMessage, Transport } from './transport'
import type {
  AgentBackendKind,
  AgentInfo,
  AgentLaunch,
  AgentProfile,
  AgentStatus,
  AgentOutputFormat,
  RestoreReport,
  RuntimeSnapshot,
  TerminalInfo,
} from './types'

// ── replay state machine constants (ADR-0046 §2·§4) ────────────────────────────────────────────
/** Maximum attempts of the re-request ladder (bounded). When exhausted, the view transitions to the error state (no infinite runaway). */
const LADDER_MAX_ATTEMPTS = 3
const LADDER_BACKOFF_MS = [1000, 2000, 4000]
/** watchdog expiry (ms) — if no success marker arrives within this time while buffering, re-request (not flush, §2). */
const WATCHDOG_MS = 10_000
/**
 * Cap of a view's buffering buffer — twice the ring cap (§4). The buffer must be able to hold "the tail of the previous replay + its own whole replay".
 * On overflow, no partial keep (drop-oldest) → discard the buffer + re-request.
 */
const VIEW_BUFFER_MAX_BYTES = 4 * 1024 * 1024
const VIEW_BUFFER_MAX_FRAMES = 8192
/**
 * Cap of the live hold list (`SubState.heldFrames`) — kept smaller than the daemon ring cap (`output_core.rs` `REPLAY_MAX_EVENTS` 4096 · `REPLAY_MAX_BYTES` 2 MiB):
 * overflow recovery fills the gap with a full replay, and a larger hold would already be pushed out of the ring, so recovery would always truncate.
 */
// ADR-0231
const HELD_MAX_BYTES = 1024 * 1024
const HELD_MAX_FRAMES = 2048

interface BufferedFrame {
  tag: number
  seq: number
  bytes: Uint8Array
  /** Marker of the incarnation that emitted this frame. While buffering it may not be known which incarnation's replay is awaited, so two incarnations can mix in one buffer; flush keeps only the marker the success marker stated. */
  epoch: number
}

/** Minimal replayBoundary marker: while buffering with myGen unsettled, only the 1 highest gen is kept (§2). epoch is needed to re-evaluate the gen fence (old-epoch markers are invalid). */
interface HeldMarker {
  epoch: number
  gen: bigint
  truncated: boolean
  failed: boolean
  continuesConversation: boolean
  /** The head of this replay (the same field of the `InboundMessage` replayBoundary) — used as the flush starting point. */
  replayFrom: number
  /** The terminal of this replay (the same field of the `InboundMessage` replayBoundary). */
  pty: PtyFacts | null
  /** The sizes this replay was written at (the same field of the `InboundMessage` replayBoundary). */
  ptySizes: PtySizeFrom[]
}

// ── internal subscription state (per view, ADR-0046 F1) ──────────────────────────────────────────────
interface SubState {
  /** The agent's id, or the plain terminal's. */
  agentId: string
  /** Whose list says whether the stream is there (`rosters`). */
  owner: StreamOwner
  onChunk: (chunk: OutputChunk) => void
  onState?: (state: ViewPhase, info?: ReplayLiveInfo) => void
  onReset?: ViewResetFn
  onReplayStart?: ReplayStartFn
  onReplaySize?: ReplaySizeFn
  phase: ViewPhase
  buffer: BufferedFrame[]
  bufferBytes: number
  /** **Unsettled (undefined)**: before the invoke response (the Channel may come first). gen fence: flush only on a success marker at or above its own myGen (blocks an early flush on someone else's/a previous replay). */
  myGen: bigint | undefined
  /** The number of the latest replay request, one per request. A reply settles `myGen` only for this one: an older request's gen would let a replay flush whose frames were discarded. */
  replayAsk: number
  /** A marker that arrived while myGen was unsettled is kept (the 1 highest gen) and re-evaluated when myGen is settled (§2). */
  heldMarker: HeldMarker | undefined
  lastDeliveredSeq: number
  /** Frames that came first after a gap in live (`lastDeliveredSeq+1` not arrived), seq → frame; connected ones are passed in order when it arrives (`releaseHeld`). Always empty outside live: `startBuffering` and detached empty it, flush fills it anew. */
  heldFrames: Map<number, BufferedFrame>
  heldBytes: number
  /** Marker of the incarnation this view is reading (opaque — no magnitude comparison); undefined = not known yet. Only the success marker (flushToLive) adopts it — not frames (see handleOutput). */
  epoch: number | undefined
  /**
   * Whether the next flush should **drop the progress cursor and tell the consumer to clear the screen**. A new-incarnation attach sets it; the flush clears it.
   *
   * ★Clearing happens at result time, not request time (load-bearing)★: clearing at request time leaves the slot **permanently empty** when the replay is refused or times out (right after a daemon restart).
   * At result time a failed replay keeps the previous screen, and on success clearing and redrawing land on the same tick (no empty screen between).
   * ★Once set it does not come down before the flush★ — even a same-incarnation re-attach (newSession=false) cutting in must not cancel the cursor drop, or frames coming again from 0 would be buried under the old high-water.
   */
  restartPending: boolean
  token: number
  attempts: number
  backoffTimer: ReturnType<typeof setTimeout> | null
  watchdogTimer: ReturnType<typeof setTimeout> | null
}

interface Pending {
  resolve: (v: unknown) => void
  reject: (e: unknown) => void
  /** Resolve a `CommandReply` as `{ ok, socketEpoch }` instead of the bare value (`runtimeStatus`). */
  withSocket?: boolean
  /**
   * Only on a `peerCommand` entry — what a connection drop must wait for. `done` = the transport's send has completed: at once for a
   * synchronous send (the socket carrier wrote it), at the end of the round trip for `TauriTransport` (its invoke resolves with the reply).
   * `lost` = the connection dropped before that; the send's own settlement then decides the outcome.
   */
  send?: { done: boolean; lost: boolean }
}

/** The shell's socket marker as the carrier passed it on; anything else (a direct carrier sends none) = 0, marker unknown. */
function socketMarker(raw: unknown): number {
  return typeof raw === 'number' ? raw : 0
}

type WireEvent = Record<string, unknown>

function isRecord(raw: unknown): raw is Record<string, unknown> {
  return typeof raw === 'object' && raw !== null
}

/** Band ②, the account band (ADR-0395), the volume band (ADR-0399), the no-PC band or ① `refused` — the bands a start attempt's cause never shows under (TRD S21 trd-3-2-u5 R21). */
function refusesCause(band: Band | null): boolean {
  return band !== null && (band.kind !== 'not_connected' || band.refused)
}

/** A harness launch as the create packets carry it. `mode` omitted = the key is left out, not sent empty — the daemon fills it per packet: `SpawnByCwd` the harness's default, `CreateProfile` `Terminal`. */
function harnessLaunch(harness: string, mode: AgentOutputFormat | undefined, extraArgs: string[]): AgentLaunch {
  return mode === undefined
    ? { kind: 'Harness', harness, extra_args: extraArgs }
    : { kind: 'Harness', harness, mode, extra_args: extraArgs }
}

/** The `Command` packet of one bus command (`busCommand`'s comment has the field meanings). */
function busEnvelope(name: string, request_id: string, args: unknown): WireCommand {
  return { Command: { envelope: { name, request_id, owner: '', proto_ver: 1, args } } } as WireCommand
}

/** One `runtime.status` row in the push's entry shape — the bus answer leaves out the fields its state does not name, and its u64 fields arrive as JSON numbers. */
function runtimeEntry(row: RuntimeEntryRow): RuntimeEntry {
  return {
    state: row.state,
    reason: row.reason ?? null,
    url: row.url ?? null,
    path: row.path ?? null,
    bytes: row.bytes == null ? null : Number(row.bytes),
    total: row.total == null ? null : Number(row.total),
  }
}

/** The `runtime.status` answer as the `RuntimeChanged` snapshot it mirrors (`runtime_status_ok` in the agent crate's commands/runtime_status.rs). */
function runtimeSnapshot(ok: RuntimeStatusOk): RuntimeSnapshot {
  return {
    revision: Number(ok.revision),
    node: runtimeEntry(ok.node),
    adapters: ok.adapters.map((a) => ({ plugin: a.plugin, adapter: a.adapter, entry: runtimeEntry(a.entry) })),
  }
}

// ViewOutputState (§5 LLM control surface — ADR-0046): the type lives in agentClient.ts (the LLM discovers it by type).

export class ProtocolClient implements AgentClient {
  private readonly transport: Transport

  private pending = new Map<string, Pending>()
  private subs = new Map<string, SubState>()
  private subSeq = 0

  /**
   * The last observed authoritative rosters (id → incarnation marker), the agents' and the plain terminals'. `null` = **not known yet**, not "empty": merging them would read the boot/reload/query-failure window as "agent does not exist" and block output. Back to `null` on disconnect (a dead daemon's roster is not a fact about a live one).
   * The terminals' has the ones with output to replay: one that ended keeps its output until it is started again or closed.
   */
  // ADR-0603
  private rosters: Record<StreamOwner, Map<string, number> | null> = { agent: null, terminal: null }
  /** Connection and revision of the newest terminal list of the open connection. */
  private terminalsSeen: Pick<TerminalList, 'socketEpoch' | 'rev'> | null = null

  private agentListCbs = new Set<(agents: AgentInfo[]) => void>()
  private statusCbs = new Set<(id: string, status: AgentStatus, epoch: number) => void>()
  private restoreCbs = new Set<(report: RestoreReport) => void>()
  private profileListCbs = new Set<(profiles: AgentProfile[]) => void>()
  private usageCbs = new Set<(snapshot: UsageLimitSnapshot, socketEpoch: number) => void>()
  private peerStateCbs = new Set<(state: PeerState) => void>()
  private peerAgentsCbs = new Set<(agents: PeerAgents) => void>()
  private terminalListCbs = new Set<(terminals: TerminalInfo[]) => void>()
  private libraryCbs = new Set<() => void>()
  private harnessCbs = new Set<(revision: number) => void>()
  private runtimeCbs = new Set<(reading: RuntimeReading) => void>()
  private replacedCbs = new Set<() => void>()

  /** Goes up when the shell's link stands for another daemon ([`daemonReplaced`]). */
  private daemon = 0

  private offMessage: (() => void) | null = null
  private offState: (() => void) | null = null

  private lastState: ConnectionState

  private stateCbs = new Set<(state: ConnectionState) => void>()

  constructor(transport: Transport) {
    this.transport = transport
    this.lastState = transport.connectionState
    this.offMessage = transport.onMessage((msg) => this.route(msg))
    this.offState = transport.onConnectionStateChange((s) => {
      const prev = this.lastState
      this.lastState = s
      if (s === 'connected' && prev !== 'connected') {
        // Views are not revived here: socket up ≠ agent exists. Re-requests come from the roster observation (observeRoster) — pushed by broadcast or pulled by getAgents of eventBus.resyncAfterReconnect.
      } else if (s !== 'connected' && prev === 'connected') {
        // Every entry is refused at once (a late reply then finds nothing — a stale roster pull must not land after the drop), except a
        //   `peerCommand` still sending: its send says whether the command went out (the shell's not-sent / not-connected rejection =
        //   failed, its sent-without-reply or reply timeout = outcome unknown — `TauriTransport.send`; completed with no reply matched = outcome unknown,
        //   `sendCompleted`), bounded by its deadline. A refused entry was handed to the transport, so its outcome is unknown.
        const lost = new OutcomeUnknownError('connection lost')
        for (const [id, p] of this.pending) {
          if (p.send !== undefined && !p.send.done) {
            p.send.lost = true
          } else {
            this.pending.delete(id)
            p.reject(lost)
          }
        }
        this.detachAllViews()
      }
      this.notifyState()
    })
  }

  // ── connection state (delegated to the transport) ───────────────────────────────────────────────────
  get connectionState(): ConnectionState {
    return this.transport.connectionState
  }

  get connectionBand(): Band | null {
    return this.transport.connectionBand
  }

  // ADR-0442: the shell is the one writer of the cause (its `ConnectionStatus`); it is read through, never kept here.
  get connectionError(): string | null {
    // TRD S21 trd-3-2-u5 R21: a cause never shows while connected, under band ②, the account band, the volume band, the no-PC band or under ① `refused`.
    if (this.transport.connectionState === 'connected' || refusesCause(this.transport.connectionBand)) return null
    return this.transport.connectionCause ?? null
  }

  onConnectionStateChange(cb: (state: ConnectionState) => void): () => void {
    this.stateCbs.add(cb)
    cb(this.transport.connectionState)
    return () => {
      this.stateCbs.delete(cb)
    }
  }

  private notifyState(): void {
    const s = this.transport.connectionState
    for (const cb of this.stateCbs) cb(s)
  }

  // ── explicit connect/disconnect (ADR-0021 §1·note3, delegated to the transport) ─────────────────────────────
  connect(): Promise<void> {
    return this.transport.start()
  }
  disconnect(): void {
    this.transport.close()
  }

  // ── inbound routing (normalized messages) ───────────────────────────────────────────────────
  private route(msg: InboundMessage): void {
    if (msg.kind === 'output') {
      this.handleOutput(msg)
      return
    }
    if (msg.kind === 'replayBoundary') {
      this.handleReplayBoundary(msg)
      return
    }
    this.handleEvent(msg.event)
  }

  private *viewsForAgent(agentId: string): Generator<SubState> {
    for (const st of this.subs.values()) {
      if (st.agentId === agentId) yield st
    }
  }

  /**
   * Normalized output frame — fan-out to every view watching the agent (ADR-0046 §2).
   * Tag-independent: epoch guard, seq dedup and hold do not look at the tag (0 terminal/1 structured) — both share the same seq space of OutputCore; the tag is only carried to onChunk.
   * So a tag1 placeholder sent in place of an event the daemon or shell could not carry also fills the gap of a terminal view.
   */
  private handleOutput(f: {
    tag: number
    agentId: string
    epoch: number
    seq: number
    bytes: Uint8Array
  }): void {
    for (const st of this.viewsForAgent(f.agentId)) {
      // detached = this view requested nothing. Another view's replay of the same agent arrives via fan-out, but taking it before the attach decision would shake the cursor without knowing the frame's incarnation.
      if (st.phase === 'error' || st.phase === 'detached') continue
      // Marker mismatch = not mine (live and buffering alike): the marker is random, so magnitude does not mean "newer"; incarnation rotation is declared only by the authoritative roster (observeRoster),
      //   whose attach claims a full replay again, so this frame is not lost.
      if (st.epoch !== undefined && f.epoch !== st.epoch) continue
      if (st.phase === 'live') {
        if (f.seq <= st.lastDeliveredSeq) continue
        // ADR-0231: frames after a gap are held, not passed (file head 「the next seq is always last+1」).
        if (f.seq > st.lastDeliveredSeq + 1) {
          this.holdLive(st, { tag: f.tag, seq: f.seq, bytes: f.bytes, epoch: f.epoch })
          continue
        }
        st.lastDeliveredSeq = f.seq
        st.onChunk({ tag: f.tag, seq: f.seq, bytes: f.bytes })
        this.releaseHeld(st)
        continue
      }
      // ★Markers are not adopted from frames (load-bearing)★: settling the incarnation from the first frame to arrive would let one late frame of the previous incarnation win, the mismatch guard above would drop
      //   every frame of the real new incarnation, and the view would exhaust the ladder and settle in error. Only the authority (the success marker, flushToLive) sets it, filtering other incarnations out of this buffer.
      this.pushBuffer(st, f)
    }
  }

  private pushBuffer(
    st: SubState,
    f: { tag: number; epoch: number; seq: number; bytes: Uint8Array },
  ): void {
    st.buffer.push({ tag: f.tag, seq: f.seq, bytes: f.bytes, epoch: f.epoch })
    st.bufferBytes += f.bytes.length
    if (st.bufferBytes > VIEW_BUFFER_MAX_BYTES || st.buffer.length > VIEW_BUFFER_MAX_FRAMES) {
      // ★No partial flush (§4)★: discard the whole buffer *then* re-request (pathological, normally unreachable). Discard comes first: otherwise the pre-overflow gen success marker flushes stale incomplete frames
      //   and the re-requested replay's complete content is trapped behind the dedup high-water (FIX-2).
      console.warn(`[ProtocolClient] view buffer cap exceeded (agent=${st.agentId}) — discarded, re-requesting`)
      st.buffer = []
      st.bufferBytes = 0
      // ★FIX-A: overflow also invalidates the gen fence★ (unlike the failure/watchdog paths, which keep the buffer so a late old-gen success marker may flush it — zombie recovery).
      //   Overflow discarded the whole buffer: an old-gen success marker arriving before the re-request backoff fires would flush an *empty* buffer to live (content lost) and cancel the scheduled re-request.
      //   So no marker may flush until the re-requested replay's new gen is settled — a reply still out for the old request settles nothing either.
      st.myGen = undefined
      st.replayAsk += 1
      st.heldMarker = undefined
      this.ladderRerequest(st)
    }
  }

  /**
   * Holds one frame after a gap in live. The same seq already held is dropped (same incarnation + seq = same event).
   *
   * ★On overflow it is `startBuffering`, not the re-request ladder (load-bearing)★: `ladderRerequest` drops the scheduled re-claim when `phase !== 'buffering'`, so in live the re-claim would never go out.
   * Same incarnation → `newSession=false`: the cursor is kept so dedup eats the overlapping front part and the new replay fills the gap by the flush rule (a gap pushed out of the ring skips from the replay head — truncation).
   */
  // ADR-0231
  private holdLive(st: SubState, f: BufferedFrame): void {
    if (st.heldFrames.has(f.seq)) return
    st.heldFrames.set(f.seq, f)
    st.heldBytes += f.bytes.length
    if (st.heldBytes > HELD_MAX_BYTES || st.heldFrames.size > HELD_MAX_FRAMES) {
      console.warn(`[ProtocolClient] live hold cap exceeded (agent=${st.agentId}) — back to the buffer phase, re-requesting`)
      this.startBuffering(st, st.epoch, /*resetLadder*/ false, /*newSession*/ false)
    }
  }

  /**
   * The daemon cut this agent's output off because this device fell too far behind; without a new replay the views stand still for good.
   * As at the hold cap, the same incarnation goes on: what the ring still has is drawn, what it lost is skipped. A buffering view asks again too —
   * the cut may have hit the subscription its replay is on. Output from before the cut may still arrive after this; it waits in the buffer.
   */
  // ADR-0563
  private outputLost(agentId: string): void {
    for (const st of this.viewsForAgent(agentId)) {
      if (st.phase !== 'live' && st.phase !== 'buffering') continue
      this.startBuffering(st, st.epoch, /*resetLadder*/ false, /*newSession*/ false)
    }
  }

  /** Passes the held frames connected from `lastDeliveredSeq+1` in order. */
  private releaseHeld(st: SubState): void {
    let next = st.heldFrames.get(st.lastDeliveredSeq + 1)
    while (next) {
      st.heldFrames.delete(next.seq)
      st.heldBytes -= next.bytes.length
      st.lastDeliveredSeq = next.seq
      st.onChunk({ tag: next.tag, seq: next.seq, bytes: next.bytes })
      next = st.heldFrames.get(st.lastDeliveredSeq + 1)
    }
  }

  private dropHeld(st: SubState): void {
    st.heldFrames = new Map()
    st.heldBytes = 0
  }

  /** Replay boundary marker (ADR-0046 §2) — the control event the transport raises after normalizing the tag=255 marker. */
  private handleReplayBoundary(m: {
    agentId: string
    epoch: number
    gen: bigint
    truncated: boolean
    failed: boolean
    continuesConversation: boolean
    replayFrom: number
    pty: PtyFacts | null
    ptySizes: PtySizeFrom[]
  }): void {
    for (const st of this.viewsForAgent(m.agentId)) {
      this.evalMarker(st, m)
    }
  }

  /** Marker decision for one view (§2 state transition table, every marker row), evaluated at marker arrival against the SubState of that moment (not registration time). */
  private evalMarker(st: SubState, m: HeldMarker): void {
    // live·error views: ignore markers (any gen) — someone else's replay boundary reaching via fan-out. For live, dedup and hold suffice (§2).
    if (st.phase !== 'buffering') return
    // myGen unsettled: the marker is not dropped; the 1 highest gen is kept and re-evaluated when myGen is settled (resolveHeldMarker).
    //   Replacement (FIX-3): replace if the gen is higher, or the gen is the same, the kept one failed and the new one succeeded. Without the second rule, when a gen's failure marker (deadline) precedes that gen's
    //   late success marker (zombie late-Complete recovery), the success is dropped, cannot flush, and falls to the ladder. Success wins.
    if (st.myGen === undefined) {
      const held = st.heldMarker
      const replace =
        held === undefined || m.gen > held.gen || (m.gen === held.gen && held.failed && !m.failed)
      if (replace) {
        st.heldMarker = {
          epoch: m.epoch,
          gen: m.gen,
          truncated: m.truncated,
          failed: m.failed,
          continuesConversation: m.continuesConversation,
          replayFrom: m.replayFrom,
          pty: m.pty,
          ptySizes: m.ptySizes,
        }
      }
      return
    }
    // ★Gen fence (ADR-0046)★: a marker below its own myGen = someone else's/a previous replay → ignored; an epoch mismatch is ignored too. Flush only on gen≥myGen: a later replay of the same agent
    //   is a cumulative superset of the previous (full-from-oldest), so sort+dedup of a late-mounted view's buffer on its own gen marker is complete, while an early flush on a previous gen's marker loses its own replay head to dedup (bug B).
    if (m.gen < st.myGen) return
    if (m.failed) {
      // ★Failure marker (§2)★: no flush — keep the buffer (sort+dedup absorbs duplicates; the next replay is full-from-oldest, so discarding would only lose frames to be received again) and run the re-request ladder.
      // ★It comes before the epoch fence (load-bearing)★: a failure marker's epoch is **not authoritative** — a failure has no SubscribeAck, so the sender carries the last known value (0 when none) as best effort
      //   (src-tauri plan_subscribe_refusal · deadline sweep). Fencing on it would drop the marker silently and the view would wait for the 10-second watchdog, defeating its purpose (push the ladder immediately).
      //   Misdelivery is already covered by the gen fence above.
      this.ladderRerequest(st)
      return
    }
    // A success marker adopts the epoch (flushToLive), so filter here — taking an old-generation/old-epoch replay's boundary as its own would flush an incomplete buffer.
    if (st.epoch !== undefined && m.epoch !== st.epoch) return
    this.flushToLive(st, m.epoch, m.truncated, m.continuesConversation, m.replayFrom, m.pty, m.ptySizes)
  }

  private flushToLive(
    st: SubState,
    epoch: number,
    truncated: boolean,
    continuesConversation: boolean,
    replayFrom: number,
    pty: PtyFacts | null,
    ptySizes: PtySizeFrom[],
  ): void {
    // Epoch adoption: settled with the success marker's epoch (passed the src-tauri decide_epoch filter — ADR-0046 amends ADR-0007 "epoch authority = SubscribeAck alone").
    st.epoch = epoch
    // Cleared now that the new incarnation's replay has actually arrived (not at request time — see `restartPending`): the cursor drop and consumer signal sit right before the delivery below, so clearing and redrawing land on the same tick.
    if (st.restartPending) {
      st.restartPending = false
      st.lastDeliveredSeq = -1
      st.onReset?.()
    }
    // Frames of other incarnations are dropped here: a buffer of a view attached with an unknown marker may hold late frames of the previous incarnation whose seq space overlaps (both from 0), so dedup cannot tell them apart.
    // Sort by seq ascending before flush (out-of-order defence): array order delivering a large seq first would raise the high-water and dedup would drop a small one.
    const ordered = st.buffer.filter((f) => f.epoch === epoch).sort((a, b) => a.seq - b.seq)
    st.buffer = []
    st.bufferBytes = 0
    this.dropHeld(st)
    // ADR-0231: sorts, but does not pass everything — passes only what is connected from `max(last+1, replay head)`; the first gap after it moves into the hold. The daemon puts `ReplayComplete` into the connection queue
    //   outside the subscribers lock, so inverted live frames split around the marker (`[…L, L+2, marker, L+1]`) — passing what follows the gap first would make live dedup drop the late L+1.
    //   Only the replay head may skip `last+1` (a replay is the whole ring, contiguous, so the empty space before the head is ring eviction). ★Do not estimate the head as the buffer's minimum seq★:
    //   an empty replay (new incarnation, seq 1 before the marker · 0 after) would pass from 1 and drop 0.
    const start = Math.max(st.lastDeliveredSeq + 1, replayFrom)
    st.lastDeliveredSeq = start - 1
    // ADR-0564: before the first chunk, also for an empty replay.
    // ADR-0567: with the size in force there — a view that goes on draws only the tail. Each later size goes out before the first chunk written at it, and one nothing was written at yet
    //   behind the last chunk. Such a one is right although frames may be held: the list and the replayed frames were read at one moment and have no gap, so only live frames, all behind it, are held.
    const sizes = pty ? ptySizes : []
    let ahead = sizes.findIndex((size) => size.from_seq > start)
    if (ahead < 0) ahead = sizes.length
    if (pty) {
      const first = sizes[ahead - 1]
      st.onReplayStart?.(first ? { ...pty, cols: first.cols, rows: first.rows } : pty)
    }
    const sizesUpTo = (seq: number): void => {
      for (; ahead < sizes.length && sizes[ahead].from_seq <= seq; ahead += 1) st.onReplaySize?.(sizes[ahead].cols, sizes[ahead].rows)
    }
    for (const frame of ordered) {
      if (frame.seq <= st.lastDeliveredSeq) continue
      if (frame.seq > st.lastDeliveredSeq + 1) {
        if (!st.heldFrames.has(frame.seq)) {
          st.heldFrames.set(frame.seq, frame)
          st.heldBytes += frame.bytes.length
        }
        continue
      }
      sizesUpTo(frame.seq)
      st.lastDeliveredSeq = frame.seq
      st.onChunk({ tag: frame.tag, seq: frame.seq, bytes: frame.bytes })
    }
    sizesUpTo(Infinity)
    if (truncated) console.warn('[ProtocolClient] output truncated for', st.agentId)
    st.phase = 'live'
    st.attempts = 0
    this.clearTimers(st)
    // ADR-0226: whether this is a resume incarnation is passed on exactly as the success marker carried it, not stored in the view state. `epoch` feeds the queued input re-attach check's incarnation filter (ADR-0231).
    st.onState?.('live', { continuesConversation, epoch })
  }

  /** Re-request ladder (bounded — §2·§4). When exhausted, transition to phase='error' and surface it through onState. A remount or connected transition resets the ladder. */
  private ladderRerequest(st: SubState): void {
    // If a backoff is in progress, do not schedule a duplicate (one ladder step is one timer).
    if (st.backoffTimer) return
    if (st.attempts >= LADDER_MAX_ATTEMPTS) {
      st.phase = 'error'
      st.buffer = []
      st.bufferBytes = 0
      this.clearTimers(st)
      st.onState?.('error')
      return
    }
    st.attempts += 1
    const delay = LADDER_BACKOFF_MS[Math.min(st.attempts - 1, LADDER_BACKOFF_MS.length - 1)]
    // The watchdog is meaningless during the backoff wait (a re-request is scheduled) → cleared, then re-armed after the re-request.
    this.clearWatchdog(st)
    st.backoffTimer = setTimeout(() => {
      st.backoffTimer = null
      // At re-request time, check this view is still buffering (it may have gone live meanwhile through a success marker).
      if (st.phase !== 'buffering') return
      this.issueReplay(st)
    }, delay)
  }

  /**
   * Turns the view back to buffering and reissues a full-from-oldest replay.
   *
   * `newSession` = whether this replay belongs to an **incarnation that numbers again from 0**. If true the progress cursor must be dropped — otherwise the new incarnation's frames are all buried under
   * the old high-water and dedup'd, and the view cannot draw a byte until relaunch. But the drop is only scheduled here; the actual drop and screen clearing happen at flush time (`restartPending` has the rationale).
   * If false (same incarnation), the cursor stays, dedup absorbs the overlapping front part, and only what was missed while disconnected is delivered.
   *
   * `epoch` = the marker this view accepts from now on. For a new incarnation `undefined` is passed so it is adopted from the new replay (self-corrects even if the roster stated another marker a beat late).
   */
  private startBuffering(
    st: SubState,
    epoch: number | undefined,
    resetLadder: boolean,
    newSession: boolean,
  ): void {
    st.phase = 'buffering'
    st.buffer = []
    st.bufferBytes = 0
    // ADR-0231: the held frames are dropped too — the full replay coming now fills their place again.
    this.dropHeld(st)
    if (newSession) st.restartPending = true
    st.epoch = epoch
    st.myGen = undefined
    st.heldMarker = undefined
    if (resetLadder) st.attempts = 0
    this.clearTimers(st)
    // ADR-0145: notify the buffering restart — otherwise the consumer's 'restore done' stays open and re-flushing the accumulated history flips the screen (empty state → conversation flicker). After the phase assignment, so a callback reading getViewOutputState is consistent.
    st.onState?.('buffering')
    // A roster attach re-requests immediately (no backoff).
    this.issueReplay(st)
  }

  private issueReplay(st: SubState): void {
    st.myGen = undefined
    st.heldMarker = undefined
    this.armWatchdog(st)
    const token = st.token
    const ask = ++st.replayAsk
    const viewId = this.findViewId(st)
    this.transport
      .requestReplay(st.agentId)
      .then((gen) => {
        // Token/liveness guard: if this SubState was replaced by unsubscribe/resubscribe between round trips, plant nothing.
        if (viewId === null || this.subs.get(viewId)?.token !== token) return
        if (ask !== st.replayAsk) return // a newer request is out, and the buffer starts with it.
        if (st.phase !== 'buffering') return // already transitioned to live/error (late return) — ignored.
        st.myGen = gen
        // Re-evaluate the held marker now that myGen is settled (a marker may have come before the invoke response).
        this.resolveHeldMarker(st)
      })
      .catch(() => {
        // requestReplay reject (not connected etc.): no marker comes; the watchdog drives the re-request. If really disconnected, the following detach clears this view's timers and settles it as detached; reviving is the roster attach's job.
      })
  }

  private resolveHeldMarker(st: SubState): void {
    const held = st.heldMarker
    if (!held || st.myGen === undefined) return
    st.heldMarker = undefined
    // The gen fence · failed · epoch rules apply to held as is (same order as evalMarker after myGen is settled — failure comes before the epoch fence).
    if (held.gen < st.myGen) return
    if (held.failed) {
      this.ladderRerequest(st)
      return
    }
    if (st.epoch !== undefined && held.epoch !== st.epoch) return
    this.flushToLive(st, held.epoch, held.truncated, held.continuesConversation, held.replayFrom, held.pty, held.ptySizes)
  }

  private armWatchdog(st: SubState): void {
    this.clearWatchdog(st)
    st.watchdogTimer = setTimeout(() => {
      st.watchdogTimer = null
      if (st.phase !== 'buffering') return
      // No flush: the watchdog re-requests (§2), through the ladder (new myGen).
      this.ladderRerequest(st)
    }, WATCHDOG_MS)
  }

  private clearWatchdog(st: SubState): void {
    if (st.watchdogTimer) {
      clearTimeout(st.watchdogTimer)
      st.watchdogTimer = null
    }
  }

  private clearTimers(st: SubState): void {
    this.clearWatchdog(st)
    if (st.backoffTimer) {
      clearTimeout(st.backoffTimer)
      st.backoffTimer = null
    }
  }

  /**
   * Whether a request may be sent to this view's agent or terminal now. ★An unknown roster (`null`) is **not absence** — send★: boot, webview reload and roster query failure land here; treating it as absence would block output
   * on one failed query and delay the first picture by a roster round trip. A wrong send costs at worst one refusal, already absorbed (refusal → failure marker → ladder; a daemon refusal does not leave the single-flight slot as a zombie).
   */
  private canAttach({ owner, agentId }: SubState): boolean {
    return this.rosters[owner]?.has(agentId) ?? true
  }

  /** subs is small, so a linear search is harmless. */
  private findViewId(target: SubState): string | null {
    for (const [viewId, st] of this.subs) {
      if (st === target) return viewId
    }
    return null
  }

  /**
   * When the connection drops, every view settles into detached — **neither the screen nor the progress cursor is touched** (only the pipe is gone; the intent "this slot watches this agent" stays).
   * Only the buffer is dropped: it is an incomplete replay fragment of the disconnected generation and would mix in among new frames if the next attach is a new incarnation. epoch is kept — it is "the incarnation I was reading" for the next roster check.
   * The rosters are dropped too: they belong to the daemon that just disconnected, and used for a live one they would read agents and terminals that vanished after a restart as alive.
   */
  private detachAllViews(): void {
    this.rosters = { agent: null, terminal: null }
    this.terminalsSeen = null
    for (const st of this.subs.values()) this.detachView(st)
  }

  /** Settles one view into detached (idempotent). Screen, progress cursor and marker stay as they are — the detachAllViews comment above. */
  private detachView(st: SubState): void {
    if (st.phase === 'detached') return
    st.phase = 'detached'
    st.buffer = []
    st.bufferBytes = 0
    this.dropHeld(st)
    st.myGen = undefined
    st.heldMarker = undefined
    this.clearTimers(st)
    st.onState?.('detached')
  }

  /**
   * One observation of the authoritative roster — **the only trigger of attach and incarnation rotation** (ADR-0046 amend).
   *
   * Both the broadcast (AgentListUpdated) and the query (getAgents) must converge here: the first roster after a reconnect comes through the query (eventBus.resyncAfterReconnect), so omitting it means the main recovery path never attaches.
   *
   * An agent not in the roster settles the view into `detached` — nothing sent (cuts the refusal storm of a full Subscribe at a restarted daemon's empty roster). An attached view is lowered too:
   * otherwise a slot watching a reaped agent stays `live` in `getViewOutputState` while the screen has stopped (a §5 control contract).
   *
   * The rotation of an attached view is issued here too: the frame side only drops a marker mismatch (handleOutput), so nothing else recognizes a re-spawn — removing this branch leaves a live slot blank after a re-spawn.
   */
  private observeRoster(agents: AgentInfo[]): void {
    // ADR-0475: a preparing agent has no session to replay yet, so it counts as absent here — its views stay detached and send nothing (a Subscribe would be refused
    //   and run the ladder for as long as the download takes). The roster that lists it opened attaches them by the rule below.
    this.observe('agent', new Map(agents.filter((a) => a.status?.type !== 'Preparing').map((a) => [a.id, a.epoch])))
  }

  /** The same for the plain terminals. One that never ran on this daemon, or whose shell did not start, has no output: its views wait as detached. */
  // ADR-0603
  private observeTerminals(terminals: TerminalInfo[]): void {
    this.observe(
      'terminal',
      new Map(terminals.flatMap(({ id, state }) => (state.type === 'Running' || state.type === 'Ended' ? [[id, state.epoch] as const] : []))),
    )
  }

  private observe(owner: StreamOwner, roster: Map<string, number>): void {
    this.rosters[owner] = roster
    for (const st of this.subs.values()) {
      if (st.owner !== owner) continue
      // Existence is decided by `has`, the marker by `get`: `get() !== undefined` would read an entry that could not carry a marker as "agent does not exist" and the slot would never attach.
      if (!roster.has(st.agentId)) {
        this.detachView(st)
        continue
      }
      const tag = roster.get(st.agentId)
      // A changed marker = a different incarnation (magnitude is not looked at). A view that does not yet know its incarnation (undefined) has no progress to keep, so it is "continuing the same incarnation".
      // ★A roster entry with no marker is **not assumed the same incarnation**★: that assumption was the original defect (the kept cursor dedups away the whole new incarnation from 0 and the slot stays empty forever).
      //   A wrong rotation costs one unneeded full replay with clearing and redrawing on the same tick — a noisy re-replay is chosen over a silent permanent stop.
      const newSession = st.epoch !== undefined && tag !== st.epoch
      // error attaches like detached: the only recovery trigger for a view that exhausted the ladder (error can be reached without a disconnect, so checking only detached would never revive it).
      if (st.phase === 'detached' || st.phase === 'error' || newSession) {
        this.startBuffering(st, newSession ? undefined : st.epoch, /*resetLadder*/ true, newSession)
      }
    }
  }

  /** A terminal list of the open connection, pushed or read: an older one than the newest is dropped, since the two can cross. */
  // ADR-0603
  private takeTerminals({ socketEpoch, rev, terminals }: TerminalList): void {
    const seen = this.terminalsSeen
    if (seen !== null && (socketEpoch < seen.socketEpoch || (socketEpoch === seen.socketEpoch && rev < seen.rev))) return
    this.terminalsSeen = { socketEpoch, rev }
    for (const cb of this.terminalListCbs) cb(terminals)
    this.observeTerminals(terminals)
  }

  // ── JSON control event handling ────────────────────────────────────────────────────
  private handleEvent(msg: WireEvent): void {
    if ('Ack' in msg) {
      this.resolvePending((msg.Ack as { request_id: string }).request_id, undefined)
      return
    }
    // ADR-0576: the other answer of `killAgent` — without this branch that promise never settles.
    if ('KillHeld' in msg) {
      const k = msg.KillHeld as HeldStop & { request_id: string }
      const held: HeldStop = { reason: k.reason, epoch: k.epoch }
      this.resolvePending(k.request_id, held)
      return
    }
    if ('Created' in msg) {
      const c = msg.Created as { request_id: string; profile: AgentProfile }
      this.resolvePending(c.request_id, c.profile)
      return
    }
    // ADR-0348 · ADR-0491: an activation's answer carries its launch notices and the token that acknowledges them; the caller
    //   hands them to the screen's consumer.
    if ('Spawned' in msg) {
      const s = msg.Spawned as {
        request_id: string
        agent: AgentInfo
        notices?: unknown
        notice_token?: unknown
        notices_changed?: unknown
      }
      const answer: SpawnAnswer = {
        agent: s.agent,
        notices: readLaunchNotices(s.notices),
        noticeToken: readNoticeToken(s.notice_token),
        noticesChanged: s.notices_changed === true,
      }
      this.resolvePending(s.request_id, answer)
      return
    }
    // ADR-0348: a refused activation's block reasons and created-asleep id ride the same `Error` — kept as a typed rejection.
    if ('Error' in msg) {
      const e = msg.Error as {
        request_id?: string | null
        message: string
        launch_blocked?: unknown
        created_agent_id?: unknown
      }
      const structured = e.launch_blocked != null || e.created_agent_id != null
      const err = structured
        ? new LaunchRefusedError(
            e.message,
            readLaunchBlocked(e.launch_blocked),
            typeof e.created_agent_id === 'string' ? e.created_agent_id : null,
          )
        : new Error(e.message)
      if (e.request_id) this.rejectPending(e.request_id, err)
      else console.warn('[ProtocolClient] backend error:', e.message)
      return
    }
    if ('SubscribeFailed' in msg) {
      // ★Only a diagnostic is left — the state machine is not touched★: the carrier normalizes this refusal into a replay boundary (failure marker; Tauri = src-tauri single-flight, direct WS = wsTransport.observeReplayWire),
      //   so touching the view here would bring one event in through two paths and push the ladder twice. ★Do not remove the log★: once the refusal leaves `Error`, the backend error warn below cannot catch it.
      const s = msg.SubscribeFailed as { agent_id: string; reason: string }
      console.warn('[ProtocolClient] subscribe refused:', s.agent_id, s.reason)
      return
    }
    if ('SubscribeAck' in msg) {
      // ADR-0046: epoch authority moved to the src-tauri decide_epoch filter + success marker epoch adoption. SubscribeAck is not an input to the state machine (the marker carries boundary and epoch); `truncated` arrives via marker flags.
      return
    }
    if ('ReplayComplete' in msg) {
      // ADR-0046: the boundary decision is replayBoundary (marker) alone. This control is ignored (the carrier normalizes it into a marker).
      return
    }
    if ('AgentList' in msg) {
      const a = msg.AgentList as { request_id: string; agents: AgentInfo[] }
      this.resolvePending(a.request_id, a.agents)
      return
    }
    if ('AgentListUpdated' in msg) {
      const agents = (msg.AgentListUpdated as { agents: AgentInfo[] }).agents
      for (const cb of this.agentListCbs) cb(agents)
      // The roster door that pushes; the door that pulls is getAgents (not through this routing).
      this.observeRoster(agents)
      return
    }
    if ('TerminalListUpdated' in msg) {
      const l = msg.TerminalListUpdated as { rev: number; terminals: TerminalInfo[]; socketEpoch?: unknown }
      this.takeTerminals({ socketEpoch: socketMarker(l.socketEpoch), rev: l.rev, terminals: l.terminals })
      return
    }
    // ADR-0603: the answer of `startTerminal`. Its row is in the list too, which is what the screens read.
    if ('TerminalOpened' in msg) {
      const o = msg.TerminalOpened as { request_id: string; terminal: TerminalInfo }
      this.resolvePending(o.request_id, o.terminal)
      return
    }
    if ('ProfileList' in msg) {
      const p = msg.ProfileList as { request_id: string; profiles: AgentProfile[] }
      this.resolvePending(p.request_id, p.profiles)
      return
    }
    if ('ProfileListUpdated' in msg) {
      const profiles = (msg.ProfileListUpdated as { profiles: AgentProfile[] }).profiles
      for (const cb of this.profileListCbs) cb(profiles)
      return
    }
    if ('OutputLost' in msg) {
      this.outputLost((msg.OutputLost as { agent_id: string }).agent_id)
      return
    }
    // ADR-0426: bare — nothing to read.
    if ('LibraryChanged' in msg) {
      for (const cb of this.libraryCbs) cb()
      return
    }
    if ('HarnessesChanged' in msg) {
      const revision = (msg.HarnessesChanged as { revision: number }).revision
      for (const cb of this.harnessCbs) cb(revision)
      return
    }
    // ADR-0469: the runtime store's push. `socketEpoch` is added by the shell carrier (ADR-0475) — daemon frames of the direct carrier have none, so 0 (= marker unknown).
    if ('RuntimeChanged' in msg) {
      const r = msg.RuntimeChanged as { snapshot: RuntimeSnapshot; socketEpoch?: unknown }
      const reading: RuntimeReading = { snapshot: r.snapshot, socketEpoch: socketMarker(r.socketEpoch) }
      for (const cb of this.runtimeCbs) cb(reading)
      return
    }
    // ADR-0272: the reply of `busCommand` and `peerCommand` (ADR-0394), the pair of the `Command` envelope they send — without this branch that promise never resolves
    //   (`AgentEvent::CommandReply` doc in messages.rs). The correlation key is inside `reply`: the envelope's `request_id`.
    if ('CommandReply' in msg) {
      const c = msg.CommandReply as { reply?: unknown; socketEpoch?: unknown }
      this.settleCommandReply(c.reply, socketMarker(c.socketEpoch))
      return
    }
    if ('UsageLimitsUpdated' in msg) {
      // `socketEpoch` is added by the shell carrier — daemon frames raised by the direct carrier do not have it, so 0 (= marker unknown) is passed.
      const u = msg.UsageLimitsUpdated as { snapshot: UsageLimitSnapshot; socketEpoch?: unknown }
      const socketEpoch = typeof u.socketEpoch === 'number' ? u.socketEpoch : 0
      for (const cb of this.usageCbs) cb(u.snapshot, socketEpoch)
      return
    }
    if ('PeerStateUpdated' in msg) {
      const p = msg.PeerStateUpdated as { state: PeerState }
      for (const cb of this.peerStateCbs) cb(p.state)
      return
    }
    if ('DaemonReplaced' in msg) {
      this.daemonReplaced()
      return
    }
    if ('PeerAgentsUpdated' in msg) {
      const p = msg.PeerAgentsUpdated as { agents: PeerAgents }
      for (const cb of this.peerAgentsCbs) cb(p.agents)
      return
    }
    if ('Snapshot' in msg) {
      const s = msg.Snapshot as { request_id: string; agent_id: string; chunks: unknown[] }
      this.resolvePending(s.request_id, s.chunks)
      return
    }
    // ADR-0231: the dedicated reply of the two queued input commands, paired with the sending method (without this branch the promise never resolves). A refusal is rejected by the `Error` branch above with the same request_id.
    if ('QueuedInputs' in msg) {
      const q = msg.QueuedInputs as {
        request_id: string
        inputs?: QueuedInputRow[]
        as_of_seq?: number | null
        epoch: number
        stopped_after_error?: boolean
      }
      const listing: QueuedInputListing = {
        inputs: Array.isArray(q.inputs) ? q.inputs : [],
        as_of_seq: typeof q.as_of_seq === 'number' ? q.as_of_seq : null,
        epoch: q.epoch,
        stopped_after_error: q.stopped_after_error === true,
      }
      this.resolvePending(q.request_id, listing)
      return
    }
    if ('QueuedInputCancelReply' in msg) {
      const c = msg.QueuedInputCancelReply as { request_id: string; outcome: string }
      this.resolvePending(c.request_id, c.outcome)
      return
    }
    if ('StatusChanged' in msg) {
      const s = msg.StatusChanged as { agent_id: string; status: AgentStatus; epoch: number }
      for (const cb of this.statusCbs) cb(s.agent_id, s.status, s.epoch)
      return
    }
    if ('RestoreResult' in msg) {
      const r = (msg.RestoreResult as { report: RestoreReport }).report
      for (const cb of this.restoreCbs) cb(r)
      return
    }
    // Hello/InputLeaseChanged etc. are not consumed here. Ignored.
  }

  /**
   * Settles the `busCommand` waiting on one `CommandReply`: `Ok` resolves its value, `Err` rejects a [`BusCommandError`]. A reply whose shape does not read
   * still rejects its waiter when the number reads, so it does not hang — as an [`OutcomeUnknownError`]: no outcome does not say the command
   * was not applied. One without a number wakes nothing and is logged — the shell never passes one
   * (its pairing gives such a reply no number, and that wait ends at the shell's reply limit).
   */
  private settleCommandReply(reply: unknown, socketEpoch: number): void {
    const r = isRecord(reply) ? reply : {}
    if (typeof r.request_id !== 'string') {
      console.warn('[ProtocolClient] command reply without a request_id — dropped')
      return
    }
    const outcome = isRecord(r.outcome) ? r.outcome : {}
    if ('Ok' in outcome) {
      // A waiter that asked for the socket marker (`runtimeStatus`) gets it with the value.
      const value = this.pending.get(r.request_id)?.withSocket ? { ok: outcome.Ok, socketEpoch } : outcome.Ok
      this.resolvePending(r.request_id, value)
    } else if (isRecord(outcome.Err)) {
      this.rejectPending(r.request_id, new BusCommandError(outcome.Err))
    } else {
      // ADR-0519
      this.rejectPending(r.request_id, new OutcomeUnknownError('INTERNAL: a command reply with no outcome'))
    }
  }

  /**
   * The link stands for another daemon from now on; its `down` came before this, so nothing of the old one is under way on it. What the views
   * hold of the old one goes, screen included: the same agent id read from the new daemon would otherwise continue the old one's sequence.
   */
  // ADR-0554
  private daemonReplaced(): void {
    this.daemon += 1
    this.detachAllViews()
    for (const st of this.subs.values()) {
      st.epoch = undefined
      st.restartPending = false
      st.lastDeliveredSeq = -1
      st.onReset?.()
    }
    for (const cb of this.replacedCbs) cb()
  }

  // ── request_id pending helpers ──────────────────────────────────────────────────────
  private resolvePending(requestId: string, value: unknown): void {
    const p = this.pending.get(requestId)
    if (p) {
      this.pending.delete(requestId)
      p.resolve(value)
    }
  }
  private rejectPending(requestId: string, err: unknown): void {
    const p = this.pending.get(requestId)
    if (p) {
      this.pending.delete(requestId)
      p.reject(err)
    }
  }

  /**
   * `opts.withSocket` = resolve a `CommandReply` as `{ ok, socketEpoch }` (`runtimeStatus`); `opts.waitForSend` = a `peerCommand`
   * entry: a connection drop waits for its send (`Pending.send`).
   */
  private async sendCommand<T>(
    build: (requestId: string) => unknown,
    opts: { withSocket?: boolean; waitForSend?: boolean } = {},
  ): Promise<T> {
    const daemon = this.daemon
    await this.transport.ensureReady()
    // Asked of the daemon the link stood for then: the same path or name can mean another thing on the next one.
    if (daemon !== this.daemon) throw new Error('not sent: the connection now goes to another daemon')
    const requestId = crypto.randomUUID()
    return new Promise<T>((resolve, reject) => {
      const entry: Pending = { resolve: resolve as (v: unknown) => void, reject, withSocket: opts.withSocket }
      if (opts.waitForSend) entry.send = { done: false, lost: false }
      this.pending.set(requestId, entry)
      try {
        const r = this.transport.send(build(requestId))
        if (r && typeof (r as Promise<void>).then === 'function') {
          ;(r as Promise<void>).then(
            () => this.sendCompleted(requestId, entry),
            (e) => {
              this.pending.delete(requestId)
              reject(e)
            },
          )
        } else if (entry.send) {
          entry.send.done = true
        }
      } catch (e) {
        this.pending.delete(requestId)
        reject(e)
      }
    })
  }

  /** A `peerCommand` send that resolved after the connection dropped, its reply not matched by then: it went out, so outcome unknown. */
  private sendCompleted(requestId: string, entry: Pending): void {
    if (!entry.send) return
    entry.send.done = true
    if (entry.send.lost && this.pending.get(requestId) === entry) {
      this.pending.delete(requestId)
      entry.reject(new OutcomeUnknownError('connection lost'))
    }
  }

  // ── output subscription (per view, ADR-0046 F1) ─────────────────────────────────────────────────
  async subscribeOutput(
    viewId: string,
    agentId: string,
    onChunk: (chunk: OutputChunk) => void,
    onState?: (state: ViewPhase, info?: ReplayLiveInfo) => void,
    onReset?: ViewResetFn,
    onReplayStart?: ReplayStartFn,
    onReplaySize?: ReplaySizeFn,
    owner: StreamOwner = 'agent',
  ): Promise<OutputSubscription> {
    const token = ++this.subSeq
    const st: SubState = {
      agentId,
      owner,
      onChunk,
      onState,
      onReset,
      onReplayStart,
      onReplaySize,
      phase: 'buffering',
      buffer: [],
      bufferBytes: 0,
      myGen: undefined,
      replayAsk: 0,
      heldMarker: undefined,
      lastDeliveredSeq: -1,
      heldFrames: new Map(),
      heldBytes: 0,
      epoch: undefined,
      restartPending: false,
      token,
      attempts: 0,
      backoffTimer: null,
      watchdogTimer: null,
    }
    // ★Clean up the old SubState's timers (FIX-1)★: a resubscription of the same viewId replaces it in the map, but its watchdog/backoff timers survive unless cleared and on expiry issue a stray requestReplay
    //   through ladderRerequest (issueReplay's token guard does not stop an already scheduled callback) — a re-request storm.
    const prev = this.subs.get(viewId)
    if (prev) this.clearTimers(prev)
    // ★subs.set runs synchronously *before* the await (blocks the StrictMode double-subscribe race)★: this function is async and yields at `await ensureReady()`; StrictMode runs the subscribe effect twice in quick succession —
    //   different viewIds are different SubStates (normal), the same viewId (resubscribe) needs the set hoisted so the final surviving SubState is settled. Premise of the replay issue guard below.
    this.subs.set(viewId, st)
    // ★A failed connection wait does not remove the view and does not throw★: the slot stays mounted and nothing subscribes it again, so it would stay empty after the reconnect. It waits as `detached`, as a view whose
    //   connection dropped: no frame reaches it, and the next agent list attaches it (observeRoster). The caller gets its handle, so its unsubscribe removes the view.
    let linked = true
    try {
      await this.transport.ensureReady()
    } catch (e) {
      // The connection can be back before the rejection lands here.
      linked = this.transport.connectionState === 'connected'
      console.warn(`[ProtocolClient] subscribe without a connection (agent=${agentId}):`, e)
    }
    // ★Only the surviving subscriber issues the replay (suppresses StrictMode duplicate invokes)★: a replaced old st is skipped (no duplicate re-request storm); single-flight merges overlap with the assignment-triggered replay of a normal mount.
    if (this.subs.get(viewId)?.token === token) {
      // Mount uses the same rule as re-attach (all in `canAttach`, so one question has one answer): the old unconditional fire at a missing agent hardened into refusal → ladder → error.
      // While there is no connection or the roster says "absent", nothing is sent. Reviving is the roster observation's job (observeRoster).
      if (!linked || !this.canAttach(st)) this.detachView(st)
      // A drop and a reconnect during the wait above hand the view to observeRoster, which asks by itself. Without a drop it passes over a buffering view, so the first request is sent here.
      else if (st.phase === 'buffering' && st.replayAsk === 0) this.issueReplay(st)
    } else {
      // A replaced old st drops out quietly without timers (the surviving subscriber issues); its buffer does not fill either (fan-out hits only live sts and viewsForAgent does not catch it).
      this.clearTimers(st)
    }
    return {
      unsubscribe: () => {
        // ★Delete only when the current subs entry is my token (stale-unsubscribe guard)★: a late old unsubscribe must not delete the live subscription of a resubscribe.
        if (this.subs.get(viewId)?.token === token) {
          this.clearTimers(st)
          this.subs.delete(viewId)
        }
        // BLOCK-1 (ADR-0046): wire Subscribe/Unsubscribe is not sent by any path; daemon subscription cleanup is the router Unsubscribe (prune) alone. Here only the JS callback is detached.
      },
    }
  }

  replayView(viewId: string): void {
    const st = this.subs.get(viewId)
    if (st === undefined || st.phase === 'detached') return
    // The same incarnation, but the cursor goes too: every frame of it has to be drawn again.
    this.startBuffering(st, st.epoch, /*resetLadder*/ true, /*newSession*/ true)
  }

  /** LLM control surface (§5) — per-view replay state query, to observe error exhaustion (3 failed re-requests) etc. and decide on restarting. */
  getViewOutputState(viewId: string): ViewOutputState | null {
    const st = this.subs.get(viewId)
    if (!st) return null
    return {
      agentId: st.agentId,
      phase: st.phase,
      buffered: st.buffer.length,
      held: st.heldFrames.size,
      attempts: st.attempts,
    }
  }

  // ── commands (interface → wire) ───────────────────────────────────────────────────────
  /**
   * ★Activation (the spawn family) uses that agent id only after awaiting this Promise★ — same for `spawnProfile`. The daemon takes activation commands off that connection's arrival-order lane and runs them as separate tasks
   * (activation alone waits for the outcome; keeping it in the lane would delay every other command), so a follow-up sent without waiting **runs first** and fails with 「agent not found」.
   * Resending an activation of the same id before the answer arrives is forbidden too (two requests land together in the daemon's check/register window).
   * Canonical contract: 「the call contract of the activation set」 at the head of `AgentCommand` in `crates/engram-dashboard-protocol/src/messages.rs`.
   */
  // ADR-0491: the screen's launch-notice popup records the set by acknowledging it (`agent.noticesShown`).
  spawnAgent(cwd: string, harness: string, mode?: AgentOutputFormat): Promise<SpawnAnswer> {
    return this.sendCommand<SpawnAnswer>((request_id): WireCommand => ({
      SpawnByCwd: { cwd, launch: harnessLaunch(harness, mode, []), request_id, delivery: 'PopupAcknowledged' },
    }))
  }
  killAgent(agentId: string, { unlessWorking, epoch }: StopCondition = {}): Promise<HeldStop | undefined> {
    return this.sendCommand<HeldStop | undefined>((request_id): WireCommand => ({
      Kill: {
        agent_id: agentId,
        request_id,
        ...(unlessWorking ? { unless_working: true } : {}),
        ...(epoch === undefined ? {} : { epoch }),
      },
    }))
  }
  interruptAgent(agentId: string): Promise<void> {
    return this.sendCommand<void>((request_id) => ({
      Interrupt: { agent_id: agentId, request_id },
    }))
  }
  writeStdin(agentId: string, data: Uint8Array): Promise<void> {
    return this.sendCommand<void>((request_id) => ({
      WriteStdin: { agent_id: agentId, data: Array.from(data), request_id },
    }))
  }
  async resizePty(agentId: string, cols: number, rows: number): Promise<void> {
    await this.transport.ensureReady()
    await this.transport.send({ Resize: { agent_id: agentId, cols, rows, viewport_id: null } })
  }
  async getAgents(): Promise<AgentInfo[]> {
    const agents = await this.sendCommand<AgentInfo[]>((request_id) => ({ ListAgents: { request_id } }))
    // The roster door that pulls: the reply is collected by the request_id pending and does not pass handleEvent's broadcast branch; the first roster after a reconnect comes this way, so feed it here (see observeRoster).
    this.observeRoster(agents)
    return agents
  }
  getSnapshot(agentId: string): Promise<unknown[]> {
    return this.sendCommand<unknown[]>((request_id) => ({
      GetSnapshot: { agent_id: agentId, request_id },
    }))
  }
  listQueuedInputs(agentId: string): Promise<QueuedInputListing> {
    return this.sendCommand<QueuedInputListing>((request_id) => ({
      ListQueuedInputs: { agent_id: agentId, request_id },
    }))
  }
  cancelQueuedInput(agentId: string, inputId: string): Promise<string> {
    return this.sendCommand<string>((request_id) => ({
      CancelQueuedInput: { agent_id: agentId, input_id: inputId, request_id },
    }))
  }

  // ── profile CRUD ────────────────────────────────────────────────────────────────
  listProfiles(): Promise<AgentProfile[]> {
    return this.sendCommand<AgentProfile[]>((request_id) => ({ ListProfiles: { request_id } }))
  }
  createHarnessProfile(
    name: string,
    cwd: string,
    harness: string,
    extraArgs: string[],
    env: [string, string][],
    autoRestore: boolean,
    mode?: AgentOutputFormat,
  ): Promise<AgentProfile> {
    return this.sendCommand<AgentProfile>((request_id): WireCommand => ({
      CreateProfile: {
        name,
        cwd,
        env,
        auto_restore: autoRestore,
        launch: harnessLaunch(harness, mode, extraArgs),
        request_id,
      },
    }))
  }
  deleteProfile(agentId: string): Promise<void> {
    return this.sendCommand<void>((request_id) => ({
      DeleteProfile: { profile_id: agentId, request_id },
    }))
  }
  /** Use that agent id only after awaiting the answer — contract on `spawnAgent`'s doc. */
  spawnProfile(agentId: string, resume: boolean): Promise<SpawnAnswer> {
    return this.sendCommand<SpawnAnswer>((request_id) => ({
      SpawnProfile: { profile_id: agentId, resume, request_id },
    }))
  }
  setProfileAutoRestore(agentId: string, autoRestore: boolean): Promise<void> {
    return this.sendCommand<void>((request_id) => ({
      SetProfileAutoRestore: { profile_id: agentId, auto_restore: autoRestore, request_id },
    }))
  }
  renameProfile(agentId: string, name: string | null): Promise<void> {
    // Reply=Ack(void). The display name update comes with the next ProfileListUpdated broadcast (no optimistic update, ADR-0061).
    return this.sendCommand<void>((request_id) => ({
      RenameProfile: { profile_id: agentId, name, request_id },
    }))
  }
  reparentProfile(childId: string, parentId: string | null): Promise<void> {
    // Reply=Ack(void); the hierarchy update comes with the next ProfileListUpdated broadcast (no optimistic update, ADR-0072). An invalid move (cycle/self/2 levels/non-existent parent) is a backend Error → reject.
    return this.sendCommand<void>((request_id) => ({
      ReparentProfile: { child_id: childId, parent_id: parentId, request_id },
    }))
  }

  // ── daemon bus commands (ADR-0155 · ADR-0272) ────────────────────────────────────────────
  // `owner` is the destination token, which the daemon fills from its own roster by `name`, so the webview leaves it empty; `proto_ver` is the
  //   sender's declaration generation, for diagnostics only (`CommandEnvelope`) — the webview declares nothing it sends here, so 1.
  busCommand<N extends keyof BusCommands>(name: N, args: BusCommands[N]['args']): Promise<BusCommands[N]['ok']> {
    return this.sendCommand<BusCommands[N]['ok']>((request_id) => busEnvelope(name, request_id, args))
  }

  async runtimeStatus(): Promise<RuntimeReading> {
    const { ok, socketEpoch } = await this.sendCommand<{ ok: RuntimeStatusOk; socketEpoch: number }>(
      (request_id) => busEnvelope('runtime.status', request_id, {}),
      { withSocket: true },
    )
    return { snapshot: runtimeSnapshot(ok), socketEpoch }
  }

  // ── usage (TRD S21 usage-limit-slot §1-8) ──────────────────────────────────────
  refreshUsageLimits(vendor: AgentBackendKind): Promise<void> {
    return this.sendCommand<void>((request_id) => ({ RefreshUsageLimits: { vendor, request_id } }))
  }
  getUsageSnapshot(): Promise<UsageSnapshotPull> {
    return this.transport.getUsageSnapshot()
  }
  getCachedPeerState(): Promise<PeerState | null> {
    return this.transport.getCachedPeerState()
  }
  getCachedPeerAgents(): Promise<PeerAgents | null> {
    return this.transport.getCachedPeerAgents()
  }

  // ── plain terminals (ADR-0603) ──────────────────────────────────────────────────
  async pullTerminals(): Promise<void> {
    if (this.transport.connectionState !== 'connected') return
    const daemon = this.daemon
    try {
      const list = await this.transport.getCachedTerminals()
      // A connection that ended meanwhile: its list says nothing about the next one, which begins with its own.
      if (list !== null && daemon === this.daemon && this.transport.connectionState === 'connected') this.takeTerminals(list)
    } catch (e) {
      console.warn('[ProtocolClient] terminal list not read:', e)
    }
  }
  async requestTerminals(): Promise<void> {
    await this.transport.ensureReady()
    await this.transport.send({ ListTerminals: {} })
  }
  startTerminal(terminalId: string, afterEpoch?: number): Promise<TerminalInfo> {
    return this.sendCommand<TerminalInfo>((request_id): WireCommand => ({
      StartTerminal: { id: terminalId, ...(afterEpoch === undefined ? {} : { after_epoch: afterEpoch }), request_id },
    }))
  }

  // ── peer (ADR-0394) ─────────────────────────────────────────────────────────────
  // The envelope's `owner` is the destination token; the daemon answers its own table by name, so any token reaches it (`command_delivery`).
  peerCommand(name: PeerCommandName, args: Record<string, unknown>): Promise<unknown> {
    if (!/^(peer|phone)\./.test(name)) return Promise.reject(new Error(`[ProtocolClient] not a peer command: ${name}`))
    const refusal = pcOnlyRefusal(name)
    if (refusal !== null) return Promise.reject(refusal)
    // ★The deadline is elapsed time, not the timer having run★: a connection or a reply settled in the same turn as the overdue timer, but
    //   before its callback, must already see the deadline as passed.
    const deadlineAt = performance.now() + PEER_COMMAND_DEADLINE_MS
    let expired = false
    // `expired` makes "after the timer ran" hold even if `performance.now()` is coarsened below the deadline then.
    const overdue = () => expired || performance.now() >= deadlineAt
    let requestId: string | null = null
    const reply = this.sendCommand<unknown>((request_id) => {
      // Past the deadline the caller was told "no answer" — a send still waiting for the connection must not go out after that.
      if (overdue()) throw new Error(`[ProtocolClient] ${name} not sent: its deadline passed while connecting`)
      requestId = request_id
      return { Command: { envelope: { name, request_id, owner: 'daemon', proto_ver: 1, args } } }
    }, { waitForSend: true })
    return new Promise<unknown>((resolve, reject) => {
      const expire = () => {
        expired = true
        // Without its pending entry a late `CommandReply` finds nothing to settle and is dropped.
        if (requestId !== null) this.pending.delete(requestId)
        reject(new CommandDeadlineError(name, PEER_COMMAND_DEADLINE_MS))
      }
      const timer = setTimeout(expire, PEER_COMMAND_DEADLINE_MS)
      const settle = (done: () => void) => {
        clearTimeout(timer)
        if (overdue()) expire()
        else done()
      }
      reply.then(
        (v) => settle(() => resolve(v)),
        (e) => settle(() => reject(e)),
      )
    })
  }

  // ── status/list/restore/profile events — registry registration + remove disposer ──────────────────
  onAgentListUpdated(cb: (agents: AgentInfo[]) => void): () => void {
    this.agentListCbs.add(cb)
    return () => {
      this.agentListCbs.delete(cb)
    }
  }
  onStatusChanged(cb: (id: string, status: AgentStatus, epoch: number) => void): () => void {
    this.statusCbs.add(cb)
    return () => {
      this.statusCbs.delete(cb)
    }
  }
  onRestoreResult(cb: (report: RestoreReport) => void): () => void {
    this.restoreCbs.add(cb)
    return () => {
      this.restoreCbs.delete(cb)
    }
  }
  onProfileListUpdated(cb: (profiles: AgentProfile[]) => void): () => void {
    this.profileListCbs.add(cb)
    return () => {
      this.profileListCbs.delete(cb)
    }
  }
  onUsageLimitsUpdated(cb: (snapshot: UsageLimitSnapshot, socketEpoch: number) => void): () => void {
    this.usageCbs.add(cb)
    return () => {
      this.usageCbs.delete(cb)
    }
  }
  onPeerStateUpdated(cb: (state: PeerState) => void): () => void {
    this.peerStateCbs.add(cb)
    return () => {
      this.peerStateCbs.delete(cb)
    }
  }
  onPeerAgentsUpdated(cb: (agents: PeerAgents) => void): () => void {
    this.peerAgentsCbs.add(cb)
    return () => {
      this.peerAgentsCbs.delete(cb)
    }
  }

  onTerminalListUpdated(cb: (terminals: TerminalInfo[]) => void): () => void {
    this.terminalListCbs.add(cb)
    return () => {
      this.terminalListCbs.delete(cb)
    }
  }

  onLibraryChanged(cb: () => void): () => void {
    this.libraryCbs.add(cb)
    return () => {
      this.libraryCbs.delete(cb)
    }
  }
  onHarnessesChanged(cb: (revision: number) => void): () => void {
    this.harnessCbs.add(cb)
    return () => {
      this.harnessCbs.delete(cb)
    }
  }
  onRuntimeChanged(cb: (reading: RuntimeReading) => void): () => void {
    this.runtimeCbs.add(cb)
    return () => {
      this.runtimeCbs.delete(cb)
    }
  }
  onDaemonReplaced(cb: () => void): () => void {
    this.replacedCbs.add(cb)
    return () => {
      this.replacedCbs.delete(cb)
    }
  }

  // ── explicit shutdown ───────────────────────────────────────────────────────────────────
  close(): void {
    const closed = new Error('client closed')
    for (const p of this.pending.values()) p.reject(closed)
    this.pending.clear()
    for (const st of this.subs.values()) this.clearTimers(st)
    this.subs.clear()
    if (this.offMessage) {
      this.offMessage()
      this.offMessage = null
    }
    if (this.offState) {
      this.offState()
      this.offState = null
    }
    this.transport.close()
  }
}
