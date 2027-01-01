//! The daemon connection driver on the transport crate. Every `DaemonClient` runs on it: production (`shell::Shell::connect`) on the ws dialer and the system clock; tests (`DaemonClient::new_on_link`) on a memory network and a manual clock.
//!
//! One actor task per client owns the routing: the registry's dialer registrations, [`RouteState`] and the inbox pumps meet on it, and it is the only place that applies what [`route`] returns (connection state · frontend broadcasts · replay events · daemon command requests · usage snapshots · output frames). Callers' round trips run on the callers' tasks through a registry clone, never on the actor.
//!
//! - ★The actor never awaits anything that waits on an inbox★ (transport invariant 1, transitively — see `link::pump`): no `Peer::request`, no `Peer::close_after_flush` future, no `Registry::close_all`. Its awaits are its two channels and its timers on the injected clock; it writes with `notify_in`, and the requests it makes (the registration, the `agent.list` ask) it only queues — the reply is awaited on another task.
//! - ★Every add is one actor step★: `register` (a fresh dial address) + `adopt` + `Registry::add` + `spawn_pump`, with `adopt`'s output applied; a re-add of the key takes the same step. Every `Ended` gives its dial registration back, current or replaced handle.
//! - ★Routing is the only source of connection state★: `close` removes the peer and shows nothing itself; the `Closed` that follows shows `Down`.
//! - ★Retries never run out★: network failures retry without limit on the capped backoff ([`link_policy`], ADR-0346). ★The link asks again after a refusal only by the runner's rule★ (`link::after_refusal`; module part "Refusals and the front" below) — on a PC none is retried: terminal ones stop in the transport (the dialer's version check and its "no PC added" · `ShellHandshake`), and a refusal code the transport would retry (every one but 4001 and 4007 – 4009; 0 · 1000 · 1001 · 4000 are not refusals) parks the peer there as well (`Policy::retry_refused` off), so no second dial depends on this actor; the actor removes that peer when it routes the `ConnectFailed`. A first connect shows its first failure as `Down` at once and keeps retrying in the background (`link::route`).
//! - ★Refusals and the front★: a terminal refusal parks the peer; when the rule says so the actor wakes it (`Peer::reconnect_now`) — after a wait, while the app is in front, and at once when the app comes back or the network changed ([`LinkClient::app_in_front`] · [`LinkClient::network_changed`]). Without a refusal those two go to the transport as "redial unless live", which looks at the state where it lives: a link that came up meanwhile stays. A refusal still on its way to the routing when they came is asked again as soon as it is routed (`Driver::woken`). A return after more than [`LINK_IDLE_LIMIT`] cuts the link that was up before it without waiting, because its other end may be long gone. ★An ordinary attach ([`LinkClient::ensure`]) joins what the handle is doing★ where the rule asks again: it gets a refusal's answer without a new dial, so pages that attach often neither knock nor move the rule's clock; [`LinkClient::connect`] is a person's retry and dials. A runner that never tells about the front is always in front, and one whose rule never asks again (a PC's) arms no timer.
//! - ★Another daemon under the same key is one actor step★ ([`LinkClient::replace_link`]): the link ends, its handle leaves routing so nothing the old daemon still sends is shown, what was kept of it goes and the frontend is told, then the caller's change makes the endpoint source name the next daemon, and that one is dialed. No add can fall in between. Answers of the old daemon that are applied later than they are read (`agent.list`) come back through the actor for this.
//! - ★Every decision that a close must order runs on the actor★: "already connected" and "was this connect overtaken by a close" are answered there, in channel order after any earlier `Close`. A close bumps the close epoch at once; a connect / ensure carries the epoch it began under, and an add older than the last close builds nothing (a close during a start's daemon search wins over that start's attach — the start reads the epoch before its search, `pc::daemon::start`).
//! - `connect` / `ensure` resolve on their handle's first answer: `Connected` (once shown: status watch and frontend event first — the frontend relies on that order), or its first failure; no live daemon (no or an unusable record) answers `NoLiveDaemon`. A connect that a re-add overtakes gets the new handle's answer; a close before the answer ends it with `ClosedBeforeHello`.
//! - ★The boot hold★: production (`LocalDaemon::on_link`; a client alone has none) holds every band of a never-connected handle from its construction until the app's launch start answers (its last attempt failed, or the attach after it answered; with `daemon.startOnLaunch` off it ends in setup — `pc::daemon::start`), or any handle connects, or [`BOOT_START_CAP`] passes from construction. A window opened later is never held. Its end is an actor step that shows what each current handle's last answer calls for (`RouteState::end_boot_start_hold`). The volume band (a start refused for the data folder's drive, ADR-0399) is not held: it is a start's own answer (`link::route`).
//! - ★Subscribe · Unsubscribe · RequestReplay go through this one actor, in order, onto one peer queue★. A replay request checks the window routing when the actor takes it, so an `Unsubscribe` queued before it is written first and the check sees the routing that `Unsubscribe` came from; the `Subscribe` of a merged request is checked again when the one before it resolves.
//! - ★Replay flights belong to the routed connection★ (`LinkUp` … `LinkDown`): every write goes out with `notify_in` on that connection only, and `LinkDown` clears the flights. A replay `Subscribe` that cannot be written, or an output frame too short to read, drops that connection (`Peer::drop_link_in`, back to the backoff); the actor clears its flights at once and handles none of its later output frames or driver events (its broadcasts and lifecycle events still pass).
//! - ★A connection is opened by the actor before any caller writes on it★: on `LinkUp` the actor queues the usage subscribe, the command registration (`RegisterCommands`, every connect), the `agent.list` ask, the user's `SetUiLanguage` and, while the app's UI is built, `PeerSubscribe`, then publishes the generation as opened, with the close epoch of its handle. Callers bind their writes to the connection live when they were called and write only once it is published, never on "the peer is live" alone: a round trip that comes while that connection is live but not yet opened waits for the publish (bounded by the request timeout) and fails if the connection ends meanwhile — it never moves on to a later connection (ADR-0195); a fire-and-forget waits in the gate's pending list, which the actor writes out when that connection opens (older ones dropped). So a command sent while a connection opens goes out after that connection's on-open writes, and a publish older than a close the caller saw counts as closed, so `close()` followed by a write fails at once.
//! - ★The gate★ (`Gate` — one leaf lock shared by the callers and the actor) holds the opened connection and the pending fire-and-forgets. A caller writes a fire-and-forget on an opened connection while holding it; the actor writes the pending ones and sets the opened connection while holding it; a round trip writes only after it saw the opened connection there. So ★one caller's fire-and-forget then round trip keep their order★; ★there is no order across callers★, nor between fire-and-forgets and Subscribe · Unsubscribe · RequestReplay (those go through the actor; fire-and-forgets go to the peer directly).
//! - ★The registration's reply is never awaited on the actor★: its request is queued in the `LinkUp` step and the reply is read on a spawned task, which logs it and shows a daemon refusal in the refusal box. The `agent.list` ask (every connect and after every profile list) goes the same way; its answer goes to the names port.
//! - ★A daemon command request is applied off the actor★ (`InboundReceiver::accept`) and its outcome goes back only on the connection it came on (`send_command_outcome` with the request's generation).
//! - ★What waits for the page goes out before anything else the page can see★: output frames and replay markers reach the windows through one batch that can hold them a few milliseconds (`output_batch`), and the page relies on their order against events — a view drops output once it heard that its agent or the connection is gone. So `flush_output` stands at the head of every path to the page or to a caller that is not a frame: each command and the end of the driver (`run`), each routed item but an output frame (`apply`), a first answer (`answer_first_with`), a dropped connection (`drop_connection`). A new path of that kind begins with it too. Two completions run on tasks of their own and have no order against output, before the batch or with it: the refusal box of the registration and the outcome of a daemon command request; neither makes a view stop listening.
//! - ★Usage subscribes are read and queued under the usage lock★ (the actor's open · nudge · snapshot resend and a caller's ⟳ pre-subscribe alike), so the order the interest is read in is the order the subscribes reach the peer queue and the last one on the wire is the latest interest. The usage socket epoch is the routed generation; it does not rewind across re-adds (`Registry::add`).
// ADR-0046
// ADR-0560
// ADR-0310
// ADR-0554
// ADR-0346 (TRD S21 trd-3 §6-2 U3; TRD S21 trd-3-2-u5; TRD §6-2 U3; TRD §3-7; TRD S21 usage-limit-slot §1-7)

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use engram_dashboard_base::sync;
use engram_dashboard_command::{CommandEnvelope, CommandError, CommandReply as BusReply};
use engram_dashboard_platform::process::ProcessIdentity;
use engram_dashboard_protocol::{
    AgentBackendKind, AgentCommand, AgentEvent, AgentId, UsageLimitSnapshot,
};
use engram_dashboard_transport::{
    mask_reason, Address, Clock, ConnectFailure, Dialer, DisconnectCause, Generation, Incoming,
    Peer, PeerState, Policy, Registry, RejectKind, RequestError, TransportEvent,
};
use futures_util::future::BoxFuture;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot, watch};

use super::events::DaemonEvents;
use super::frame_relay::{relay_binary_frame, FrameRelay, UnknownTagLog};
use super::inbound::{registration_command, InboundSlot};
use super::link::after_refusal::NextTry;
use super::link::dialer::{no_live_daemon_cause, LocalDaemonDialer, NO_PC_ADDED};
use super::link::endpoint::{Endpoint, EndpointSource};
use super::link::errors::{
    request_error_text, require_live, send_error_text, SEND_FAILED_PREFIX, UNSENT_ON_DISCONNECT,
};
use super::link::pump::{spawn_pump, Routable};
use super::link::route::{
    emit_broadcast, refusal_message, route, route_end, send_command_outcome, LinkNotice,
    RouteState, Routed,
};
use super::link::wire::{ShellIn, ShellWire};
use super::link::{DaemonKey, HandleToken};
use super::output_batch::OutputBatch;
use super::peer_cache::PeerStateCache;
use super::peer_watch::PeerWant;
use super::protocol_state::{self, CommandFailure, SubState};
use super::refusal::RefusalAlerts;
use super::replay_events::{
    apply_replay_event, known_epoch, ReplayFollowUp, REPLAY_DEADLINE, REPLAY_DEADLINE_TICK,
};
use super::replay_flight::{encode_marker_frame, ReplayFlightSet};
use super::{
    AgentNamesSink, ConnectionStatus, LinkRules, SharedUsageInterest, VolumeRefusal, CHANNEL_GONE,
    NOT_CONNECTED, NO_REQUEST_ID, REPLAY_UNSENT,
};
use crate::output_channel::{send_to_windows, WindowChannelRegistry};
use crate::output_router::{OutputRouter, WindowLabel};
use crate::terminals::Terminals;
use crate::ui_text::RefusalSite;

/// Why a `connect` / `ensure` failed — its `Display` is the text callers get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandshakeError {
    /// No live daemon to attach to — no endpoint record, or one that cannot be used. Carries a local diagnostic cause (no file content). The text names the cause and asks whether the daemon runs; it does not tell the caller to start one (ADR-0021: attaching never spawns).
    NoLiveDaemon(String),
    /// The daemon could not be reached (a network-class failure).
    Connect(String),
    /// The daemon refused the handshake (token · version · identity).
    AuthRejected(String),
    /// A close came before `Hello`.
    ClosedBeforeHello,
    /// No PC is added on this device, so there was nothing to dial.
    NoPcAdded,
    /// The driver ended or a close overtook the call before its first answer.
    TaskGone,
}

impl std::fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HandshakeError::NoLiveDaemon(cause) => {
                write!(f, "no live daemon ({cause}) — is the daemon running?")
            }
            HandshakeError::Connect(m) => write!(f, "daemon websocket connection failed: {m}"),
            HandshakeError::AuthRejected(m) => write!(f, "daemon auth failed: {m}"),
            HandshakeError::ClosedBeforeHello => {
                write!(f, "daemon websocket closed before handshake")
            }
            HandshakeError::NoPcAdded => f.write_str(NO_PC_ADDED),
            HandshakeError::TaskGone => write!(f, "the connection task ended before the handshake"),
        }
    }
}

impl std::error::Error for HandshakeError {}

pub(crate) const DAEMON: &str = "local";

/// Room in the pumps → actor channel. A full channel is backpressure, not loss (`link::pump`).
const ROUTABLE_QUEUE: usize = 256;

/// The boot hold's bound from the client's construction: "the launch start never answered". (TRD S21 trd-3-2-u5)
const BOOT_START_CAP: Duration = Duration::from_secs(60);

/// A link this long without its app in front is taken for dead on the return: the link adapter of a phone ends a silent one after the same time, but its clock
/// stands still while the phone sleeps.
// ADR-0554
pub(crate) const LINK_IDLE_LIMIT: Duration = Duration::from_secs(30);

/// Fire-and-forget commands pending in the gate for a connection not opened yet; past it the caller drops the command (logged).
const QUEUED_FIRES_MAX: usize = 512;

/// One ensure attempt's place in the client's start-attempt order (ADR-0399: the latest-started attempt's answer wins) — taken when the
///   attempt begins ([`LinkClient::begin_start_attempt`], called by `LocalDaemon::search` and `LinkClient::close`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartAttempt(u64);

/// A connection the actor opened, and the close epoch its handle was added under; a caller that read a later epoch (a close came since) does not write on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Opened {
    generation: Generation,
    closes: u64,
}

/// Why a bound round trip ([`LinkClient::send_command_on`]) ended without an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinnedFailure {
    /// The live connection is not the one asked for — nothing was written.
    LinkChanged,
    Failed(CommandFailure),
}

/// The callers' and the actor's shared view of the opened connection (module doc). ★A leaf lock★: no other lock is taken while it is held (the registry and the usage lock are read before it); under it only these fields and non-blocking `Peer::notify_in` writes. Log after releasing it.
#[derive(Default)]
struct Gate {
    /// The connection the actor opened; its on-open writes and pending fire-and-forgets are queued on the peer.
    opened: Option<Opened>,
    /// Fire-and-forget commands for a live connection the actor has not opened yet, in send order, each with that connection's generation.
    pending: VecDeque<(Generation, AgentCommand)>,
    /// The close epoch the current handle was added under, set before that handle's peer exists. A caller that read a newer epoch saw a close after it: its fire-and-forget is dropped, opened or not.
    handle_closes: u64,
}

fn lock_gate(gate: &Mutex<Gate>) -> MutexGuard<'_, Gate> {
    sync::lock(gate)
}

/// The transport policy of the shell's daemon link: the crate defaults (TRD §7 — every other value there is the
/// default), except two. Network-class failures retry without limit (ADR-0346 decision 1 — production never reaches
/// `GaveUp(BudgetExhausted)`), and a reply is awaited [`REQUEST_TIMEOUT`] — the value of every round trip but a launch
/// ([`reply_deadline_of`]), the registration and the wait for a connection to open included.
pub(crate) fn link_policy() -> Policy {
    let mut policy = Policy::default();
    policy.reconnect.max_attempts = u32::MAX;
    policy.request_timeout = REQUEST_TIMEOUT;
    policy
}

// ADR-0181 · ADR-0310 (decision 21, D15 ①): one shared request timeout, 30 s rather than the crate's 8 s, keeping the frontend command path's former 30 s until agent spawn time is measured (ADR-0181 "Not verified" 1).
// ADR-0369: launch requests carry their own reply deadline (`reply_deadline_of`); every other request keeps this one.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The daemon's launch reply bound (agent `LAUNCH_REPLY_BOUND_SECS`), restated: the shell does not depend on agent
/// (ADR-0270 decision 1). `tests/layout_commands.rs` pins it equal to the daemon's re-export, so a budget change in
/// agent fails the shell's tests until this follows.
// ADR-0360
// ADR-0369
pub const LAUNCH_REPLY_BOUND_SECS: u64 = 103;

/// The one margin of the launch-wait chain (agent `LAUNCH_MARGIN_SECS`), restated and pinned like
/// [`LAUNCH_REPLY_BOUND_SECS`].
// ADR-0369
pub const LAUNCH_MARGIN_SECS: u64 = 3;

/// How long a launch request (`Spawn` · `SpawnByCwd` · `SpawnProfile`, and a bus envelope named in
/// [`LAUNCH_CLASS_ENVELOPES`]) waits for its reply once written: the launch bound + the margin, the same sum agent
/// derives — never a literal of its own.
// ADR-0369
pub const LAUNCH_CALLER_WAIT: Duration =
    Duration::from_secs(LAUNCH_REPLY_BOUND_SECS + LAUNCH_MARGIN_SECS);

/// The bus envelopes the shell gives the launch wait: the `library.*` file writes the agent crate declares with the
/// launch deadline class. Restated by name because the shell does not depend on agent (ADR-0270);
/// `tests/layout_commands.rs` pins the list to the agent's generated command schema. A launch-class envelope not
/// listed here waits only the shared timeout — the first caller of a launch-class envelope must add it.
// ADR-0369
// ADR-0419
pub const LAUNCH_CLASS_ENVELOPES: [&str; 8] = [
    "library.move",
    "library.rename",
    "library.copy",
    "library.delete",
    "library.restore",
    "library.emptyTrash",
    // ADR-0515 decision 4: the screen's "Restore default" · "Restore deleted defaults".
    "library.restoreDefault",
    "library.restoreDeletedDefaults",
];

/// The reply deadline `cmd` carries on the link: [`LAUNCH_CALLER_WAIT`] for a launch and for a bus envelope named in
/// [`LAUNCH_CLASS_ENVELOPES`], `None` (= [`REQUEST_TIMEOUT`]) for every other command — any other envelope included,
/// whatever name it carries: the shell learns no other daemon-owned name's class.
// ADR-0369
// ADR-0419
fn reply_deadline_of(cmd: &AgentCommand) -> Option<Duration> {
    let launch = match cmd {
        AgentCommand::Spawn { .. }
        | AgentCommand::SpawnByCwd { .. }
        | AgentCommand::SpawnProfile { .. } => true,
        AgentCommand::Command { envelope } => envelope_name(envelope)
            .is_some_and(|name| LAUNCH_CLASS_ENVELOPES.contains(&name.as_str())),
        _ => false,
    };
    launch.then_some(LAUNCH_CALLER_WAIT)
}

/// The `name` of a raw bus envelope; `None` when it does not read, so that envelope keeps the shared timeout.
fn envelope_name(envelope: &serde_json::value::RawValue) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Named {
        name: String,
    }
    serde_json::from_str::<Named>(envelope.get())
        .ok()
        .map(|named| named.name)
}

/// Where the actor hands what it routes.
pub(crate) struct Ports {
    pub events: Arc<dyn DaemonEvents>,
    pub names: Arc<dyn AgentNamesSink>,
    /// Which windows show which agent; the replay request check and every output frame read it.
    pub router: Arc<OutputRouter>,
    /// The windows' output channels. Output frames and replay markers share the channel so the frontend sees them in arrival order (ADR-0046).
    pub windows: WindowChannelRegistry,
    /// The command table slot — the `DaemonClient`'s own, so a table installed after the start is seen (daemon command requests, the registration on every connect).
    pub inbound: Arc<InboundSlot>,
    /// The refusal box filter — the `DaemonClient`'s own, so its repeat suppression spans connections.
    pub refusals: Arc<RefusalAlerts>,
    /// The usage interest — the `DaemonClient`'s own, which the layout recomputes and the webview pull reads.
    pub usage: SharedUsageInterest,
    /// The last relayed peer state — the `DaemonClient`'s own, which a page reads when it starts listening.
    pub peer_cache: Arc<PeerStateCache>,
    /// The daemon's plain terminals — the `DaemonClient`'s own; the lists of the open connection go in here.
    pub terminals: Arc<Terminals>,
    /// Gets the daemon each connection of the current handle reached ([`AttachedSink`]).
    pub attached: Arc<dyn AttachedSink>,
    /// What the runner decides about the link.
    pub rules: LinkRules,
}

/// Gets the daemon each connection of the current handle reached, as its dial resolved it (`LocalDaemonDialer::connected`), in the
///   actor step of its `LinkUp` — the one start's launch admission drops it from the spawned, not-published identities. Called on the
///   actor, so it never blocks beyond a leaf lock.
// ADR-0445
pub(crate) trait AttachedSink: Send + Sync {
    fn attached(&self, daemon: ProcessIdentity);
}

pub(crate) struct LinkClient {
    key: DaemonKey,
    registry: Registry<ShellWire>,
    /// The actor's dialer, held for tests of its registrations.
    #[cfg(test)]
    dialer: Arc<LocalDaemonDialer>,
    /// The pumps' channel into the actor — tests feed a replaced handle's tail through it.
    #[cfg(test)]
    routable_tx: mpsc::Sender<Routable>,
    /// Bumped by every `close` before it queues `Close`.
    closes: Arc<AtomicU64>,
    /// The start-attempt order (ADR-0399): every ensure attempt takes the next number when it begins ([`Self::begin_start_attempt`]),
    ///   and so does every `close`; the route applies only start answers no older than what it reflects.
    start_attempts: Arc<AtomicU64>,
    /// The actor's endpoint source — the start's attach builds its found endpoint through it ([`EndpointSource::endpoint_for`] —
    ///   the record carries no token, ADR-0395).
    source: Arc<dyn EndpointSource>,
    cmd_tx: mpsc::UnboundedSender<DriverCmd>,
    status_rx: watch::Receiver<ConnectionStatus>,
    gate: Arc<Mutex<Gate>>,
    /// Changes whenever the actor changes the gate's opened connection; wakes round trips waiting for it.
    opened_rx: watch::Receiver<()>,
    /// The ⟳ pre-subscribe reads the interest here.
    usage: SharedUsageInterest,
    /// Times the wait for an opened connection; the stop path's flights run on it too.
    clock: Arc<dyn Clock>,
}

/// Re-adds the link from outside the client (the stop path, `pc::daemon::shutdown::Stopper`). It does not keep the actor alive; after the client is gone it does nothing.
pub(crate) struct LinkControl {
    key: DaemonKey,
    cmd_tx: mpsc::WeakUnboundedSender<DriverCmd>,
    closes: Arc<AtomicU64>,
}

impl LinkControl {
    /// [`LinkClient::ensure`] without waiting for its answer.
    pub(crate) fn reattach(&self) {
        let closes = self.closes.load(Ordering::SeqCst);
        let Some(cmd_tx) = self.cmd_tx.upgrade() else {
            return;
        };
        tracing::info!(peer = %self.key.peer_id(), "re-attaching to the daemon after a stop");
        let _ = cmd_tx.send(DriverCmd::StopReAdded);
        // Nobody waits for the first answer — the actor ignores a gone caller.
        let (first, _answer) = oneshot::channel();
        let _ = cmd_tx.send(DriverCmd::Add {
            closes,
            found: None,
            joins: false,
            first,
        });
    }
}

/// The one start's steps to routing — "began" drops the previous failure cause, "failed" shows this one (ADR-0442). Does not keep
///   the actor alive; after the client is gone it does nothing. A start sends both while it holds the start serialization, so two
///   starts' steps reach routing in the starts' order.
pub(crate) struct StartSteps(mpsc::WeakUnboundedSender<DriverCmd>);

impl StartSteps {
    pub(crate) fn began(&self) {
        if let Some(cmd_tx) = self.0.upgrade() {
            let _ = cmd_tx.send(DriverCmd::StartBegan);
        }
    }

    /// Sent before the start's end of the boot hold, so the first band after the hold carries it.
    pub(crate) fn failed(&self, cause: String) {
        if let Some(cmd_tx) = self.0.upgrade() {
            let _ = cmd_tx.send(DriverCmd::StartFailed { cause });
        }
    }

    /// The search's answer about the data folder's drive (ADR-0399): `Some` = refused before a spawn (the volume band), `None` =
    ///   clears it. `attempt` = the place the start took in the start-attempt order before its search ([`LinkClient::set_start_refusal`]).
    pub(crate) fn volume(&self, attempt: StartAttempt, refusal: Option<VolumeRefusal>) {
        if let Some(cmd_tx) = self.0.upgrade() {
            let _ = cmd_tx.send(DriverCmd::StartRefusal { attempt, refusal });
        }
    }
}

/// Nudges the actor's usage interest without keeping the actor alive (held by the usage shrink timer, `DaemonClient::run_usage_action`); after the client is gone it does nothing.
pub(crate) struct UsageNudger(mpsc::WeakUnboundedSender<DriverCmd>);

impl UsageNudger {
    pub(crate) fn nudge(&self) {
        if let Some(cmd_tx) = self.0.upgrade() {
            let _ = cmd_tx.send(DriverCmd::UsageNudge);
        }
    }
}

/// Why the link is replaced ([`LinkClient::replace_link`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkChange {
    /// The key stands for another daemon: what was kept of the old one goes.
    AnotherDaemon,
    /// The same daemon is asked as if for the first time.
    AskAnew,
}

enum DriverCmd {
    /// The user's `ui.language` — kept and written on the open connection and every later one.
    UiLanguage(String),
    /// What the daemon is told about the app (`peer_watch`) — kept and written on the open connection and every later one.
    PeerWant(PeerWant),
    IsLive {
        reply: oneshot::Sender<bool>,
    },
    /// Start a handle for the key (the first one or a re-add) unless the current peer is live (`first` gets `Ok`) or a close came after `closes` was read (`first` gets an error); otherwise `first` gets the new handle's first answer.
    Add {
        closes: u64,
        /// The endpoint the one start's search found (`attach_found`) — the new registration's last-known endpoint.
        found: Option<Endpoint>,
        /// Joins the current handle instead of starting a new one, where the runner's rule asks refusals again (module doc).
        joins: bool,
        first: oneshot::Sender<Result<(), HandshakeError>>,
    },
    /// The explicit close (`daemon_close`): no band for the rest of the handle. `start` = the close's place in the start-attempt order —
    ///   no attempt that began before it shows a refusal.
    Close {
        start: StartAttempt,
    },
    /// An ensure attempt's answer about the data folder's drive ([`LinkClient::set_start_refusal`]), applied only when no newer attempt
    ///   or close is reflected yet.
    StartRefusal {
        attempt: StartAttempt,
        refusal: Option<VolumeRefusal>,
    },
    /// Write `Unsubscribe` on the open connection; with none open there is nothing to undo (the daemon drops a connection's subscriptions with it).
    Unsubscribe {
        agent_id: AgentId,
    },
    /// Start the agent's replay or join the one in flight (single flight — ADR-0046 M1); `reply` gets the generation assigned (a joined request writes nothing and still gets one), or [`REPLAY_UNSENT`] / [`NOT_CONNECTED`] when none can be served (no open connection, no window shows the agent, or its `Subscribe` could not be written).
    RequestReplay {
        agent_id: AgentId,
        reply: oneshot::Sender<Result<u64, String>>,
    },
    /// The usage interest may have changed; the set is read when the actor takes this, so the message carries none. (TRD S21 usage-limit-slot §1-7)
    UsageNudge,
    /// Start the boot hold (module doc) — bounded by [`BOOT_START_CAP`] from now.
    HoldForBootStart,
    /// The launch start answered — the hold ends now. Nothing when no hold is on.
    EndBootStartHold {
        why: &'static str,
    },
    /// A start attempt began: the previous start's failure cause goes (ADR-0442).
    StartBegan,
    /// A start failed with `cause` — shown with the status from now on (ADR-0442).
    StartFailed {
        cause: String,
    },
    /// A stop's re-add follows — a start that began before it reports a stale cause (`RouteState::stop_re_added`).
    StopReAdded,
    /// The app left the front.
    Hidden,
    /// The app is in front again. `stale` = the connection to cut, because it was up before a long absence.
    InFront {
        stale: Option<Generation>,
    },
    NetworkChanged,
    /// [`LinkClient::replace_link`]; `closes` = the close epoch it made.
    Replace {
        closes: u64,
        what: LinkChange,
        change: Box<dyn FnOnce() + Send>,
        done: oneshot::Sender<()>,
    },
    /// The answer to the `agent.list` ask `ask`, sent while `Driver::daemons` was `daemons`.
    Roster {
        ask: u64,
        generation: Generation,
        daemons: u64,
        answer: Result<ShellIn, RequestError>,
    },
    #[cfg(test)]
    CurrentHandle {
        reply: oneshot::Sender<Option<HandleToken>>,
    },
    #[cfg(test)]
    BootStartHeld {
        reply: oneshot::Sender<bool>,
    },
    #[cfg(test)]
    ToldInFront {
        reply: oneshot::Sender<bool>,
    },
}

impl LinkClient {
    /// Starts the actor on `rt`. `inner` dials the resolved daemon address (the ws dialer in production, a memory network in tests); `clock` drives the registry, the failure log and the replay deadlines.
    pub(crate) fn start(
        rt: &Handle,
        inner: Arc<dyn Dialer>,
        source: Arc<dyn EndpointSource>,
        clock: Arc<dyn Clock>,
        ports: Ports,
    ) -> Self {
        let (client, driver, cmd_rx, routable_rx) = Self::build(inner, source, clock, ports);
        rt.spawn(driver.run(cmd_rx, routable_rx));
        client
    }

    /// The client and its actor, not yet running.
    fn build(
        inner: Arc<dyn Dialer>,
        source: Arc<dyn EndpointSource>,
        clock: Arc<dyn Clock>,
        ports: Ports,
    ) -> (
        Self,
        Driver,
        mpsc::UnboundedReceiver<DriverCmd>,
        mpsc::Receiver<Routable>,
    ) {
        let key = DaemonKey::new(DAEMON);
        let asks_again = ports.rules.refusals.asks_again();
        let dialer = Arc::new(LocalDaemonDialer::new(inner).waiting_for_codes(asks_again));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (status_tx, status_rx) = watch::channel(ConnectionStatus::DOWN);
        let (routable_tx, routable_rx) = mpsc::channel(ROUTABLE_QUEUE);
        let closes = Arc::new(AtomicU64::new(0));
        let (opened_tx, opened_rx) = watch::channel(());
        let gate = Arc::new(Mutex::new(Gate::default()));
        let Ports {
            events,
            names,
            router,
            windows,
            inbound,
            refusals,
            usage,
            peer_cache,
            terminals,
            attached,
            rules:
                LinkRules {
                    refusals: rule,
                    mut policy,
                },
        } = ports;
        policy.retry_refused = asks_again;
        let registry = Registry::new(Arc::new(ShellWire), dialer.clone(), clock.clone(), policy);
        let client = Self {
            key: key.clone(),
            registry: registry.clone(),
            #[cfg(test)]
            dialer: dialer.clone(),
            #[cfg(test)]
            routable_tx: routable_tx.clone(),
            closes: closes.clone(),
            start_attempts: Arc::new(AtomicU64::new(0)),
            source: source.clone(),
            cmd_tx: cmd_tx.clone(),
            status_rx,
            gate: gate.clone(),
            opened_rx,
            usage: usage.clone(),
            clock: clock.clone(),
        };
        let driver = Driver {
            key,
            source,
            registry,
            dialer,
            route: RouteState::new(clock.clone()).with_refusal_rule(rule),
            boot_deadline: None,
            asks_again,
            in_front: true,
            next_try: None,
            try_at: None,
            refused: None,
            woken: None,
            daemons: 0,
            cmd_tx: cmd_tx.downgrade(),
            clock,
            routable_tx,
            registrations: HashMap::new(),
            current: None,
            first: None,
            closes,
            status_tx,
            events,
            names,
            router,
            windows,
            open: None,
            subs: HashMap::new(),
            flight: ReplayFlightSet::new(REPLAY_DEADLINE),
            output: OutputBatch::default(),
            unknown_tags: UnknownTagLog::default(),
            dropping: None,
            inbound,
            refusals,
            usage,
            gate,
            opened_tx,
            ui_language: None,
            peer_want: PeerWant::default(),
            peer_cache,
            terminals,
            attached,
        };
        (client, driver, cmd_rx, routable_rx)
    }

    pub(crate) fn status_rx(&self) -> watch::Receiver<ConnectionStatus> {
        self.status_rx.clone()
    }

    /// Starts the boot hold; call at construction, before any window can attach.
    pub(crate) fn hold_bands_for_boot_start(&self) {
        let _ = self.cmd_tx.send(DriverCmd::HoldForBootStart);
    }

    /// The launch start answered (module doc) — `why` is logged.
    pub(crate) fn end_boot_start_hold(&self, why: &'static str) {
        let _ = self.cmd_tx.send(DriverCmd::EndBootStartHold { why });
    }

    /// The one start's steps to routing (ADR-0442).
    pub(crate) fn start_steps(&self) -> StartSteps {
        StartSteps(self.cmd_tx.downgrade())
    }

    /// The close epoch now — a start reads it before its search, so a close during the search wins over its attach.
    pub(crate) fn close_epoch(&self) -> u64 {
        self.closes.load(Ordering::SeqCst)
    }

    /// Whether the boot hold is on as the actor sees it (every command sent before is applied by then).
    #[cfg(test)]
    pub(crate) async fn boot_start_held(&self) -> bool {
        let (reply, answer) = oneshot::channel();
        self.cmd_tx
            .send(DriverCmd::BootStartHeld { reply })
            .expect("the actor runs");
        answer.await.expect("the actor answers")
    }

    /// Whether the app is in front as the actor was last told.
    #[cfg(test)]
    pub(crate) async fn told_in_front(&self) -> bool {
        let (reply, answer) = oneshot::channel();
        self.cmd_tx
            .send(DriverCmd::ToldInFront { reply })
            .expect("the actor runs");
        answer.await.expect("the actor answers")
    }

    /// The client's one clock — the stop path's flights run on it.
    pub(crate) fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    pub(crate) fn control(&self) -> LinkControl {
        LinkControl {
            key: self.key.clone(),
            cmd_tx: self.cmd_tx.downgrade(),
            closes: self.closes.clone(),
        }
    }

    /// Attach-only connect (ADR-0442 — the link never starts a daemon): "already live" answers `Ok` without a re-add; otherwise a handle is added, which reads `daemon.json` on every attempt.
    pub(crate) async fn connect(&self) -> Result<(), HandshakeError> {
        let closes = self.closes.load(Ordering::SeqCst);
        if self.is_live().await {
            return Ok(());
        }
        tracing::info!(peer = %self.key.peer_id(), "connecting to a running daemon");
        self.add(closes, None, false).await
    }

    /// The one start's attach to the daemon its search found (ADR-0442): [`Self::connect`] under the close epoch the start read before its search, with `found` as the new registration's last-known endpoint — a record held busy right after the search (a daemon it just spawned) still dials that daemon.
    pub(crate) async fn attach_found(
        &self,
        closes: u64,
        found: engram_dashboard_protocol::DaemonInfo,
    ) -> Result<(), HandshakeError> {
        if self.is_live().await {
            return Ok(());
        }
        tracing::info!(peer = %self.key.peer_id(), pid = found.pid, "attaching to the daemon the start found");
        let endpoint = self.source.endpoint_for(self.key.clone(), found);
        self.add(closes, Some(endpoint), false).await
    }

    /// An ensure attempt begins: its place in the start-attempt order. Take it before the search, so an attempt that started later — or a
    ///   close that came later — wins over this one's answer (ADR-0399).
    pub(crate) fn begin_start_attempt(&self) -> StartAttempt {
        StartAttempt(self.start_attempts.fetch_add(1, Ordering::SeqCst) + 1)
    }

    /// What ensure attempt `attempt` said about the data folder's drive (ADR-0399): `Some` = refused before a spawn — the band shows that
    ///   cause until a later-started attempt answers, a connect or a daemon's refusal replaces it, or a close; `None` = clears it. An
    ///   answer older than what the route reflects is ignored. An attach-only add leaves it.
    #[cfg(test)]
    pub(crate) fn set_start_refusal(&self, attempt: StartAttempt, refusal: Option<VolumeRefusal>) {
        let _ = self
            .cmd_tx
            .send(DriverCmd::StartRefusal { attempt, refusal });
    }

    /// Attach-only connect (ADR-0021 — never starts a daemon). Where the runner's rule asks refusals again it joins the current handle (module doc).
    pub(crate) async fn ensure(&self) -> Result<(), HandshakeError> {
        let closes = self.closes.load(Ordering::SeqCst);
        tracing::info!(peer = %self.key.peer_id(), "attaching to a running daemon");
        self.add(closes, None, true).await
    }

    /// The actor's answer — ordered after every `close` called before.
    async fn is_live(&self) -> bool {
        let (reply, answer) = oneshot::channel();
        if self.cmd_tx.send(DriverCmd::IsLive { reply }).is_err() {
            return false;
        }
        answer.await.unwrap_or(false)
    }

    /// Sends the add now and returns the wait for its first answer.
    fn add(
        &self,
        closes: u64,
        found: Option<Endpoint>,
        joins: bool,
    ) -> impl std::future::Future<Output = Result<(), HandshakeError>> {
        let (first, answer) = oneshot::channel();
        let sent = self.cmd_tx.send(DriverCmd::Add {
            closes,
            found,
            joins,
            first,
        });
        async move {
            if sent.is_err() {
                return Err(HandshakeError::TaskGone);
            }
            answer.await.unwrap_or(Err(HandshakeError::TaskGone))
        }
    }

    /// Explicit close: the link does not reconnect. Returns at once; the state follows through routing.
    ///
    /// ★Bump the epoch before queueing `Close`★: the actor reads the epoch after it takes `Close`, so an `Add` that captured the old epoch is seen as stale; the other order lets an `Add` queued behind `Close` still read the old value and revive the link.
    pub(crate) fn close(&self) {
        tracing::info!(peer = %self.key.peer_id(), "closing the daemon link");
        self.closes.fetch_add(1, Ordering::SeqCst);
        let start = self.begin_start_attempt();
        let _ = self.cmd_tx.send(DriverCmd::Close { start });
    }

    /// The app left the front: a refused link is not asked again until it is back.
    pub(crate) fn app_hidden(&self) {
        let _ = self.cmd_tx.send(DriverCmd::Hidden);
    }

    /// The app is in front again after `away` (module doc). ★Call it before anything may dial again★: the link up now is the one that may be long dead.
    pub(crate) fn app_in_front(&self, away: Duration) {
        let up = self
            .registry
            .get(self.key.peer_id())
            .filter(|peer| peer.peer_state().is_live())
            .map(|peer| peer.generation());
        let stale = up.filter(|_| away > LINK_IDLE_LIMIT);
        let _ = self.cmd_tx.send(DriverCmd::InFront { stale });
    }

    /// The device's network changed: what waits dials now, a live link is left to the link adapter. Nothing while the app is not in front — its return dials.
    pub(crate) fn network_changed(&self) {
        let _ = self.cmd_tx.send(DriverCmd::NetworkChanged);
    }

    /// Ends the link, runs `change` and dials what the endpoint source names then, all in one step of the actor (module doc). Every connect that began before is over. `change` runs on the
    ///   actor, so it must not block, nor wait for anything this client does. The receiver answers after the step.
    ///
    /// ★The epoch is bumped before the queueing★, as in [`Self::close`].
    pub(crate) fn replace_link(
        &self,
        what: LinkChange,
        change: Box<dyn FnOnce() + Send>,
    ) -> oneshot::Receiver<()> {
        tracing::info!(peer = %self.key.peer_id(), ?what, "replacing the daemon link");
        let closes = self.closes.fetch_add(1, Ordering::SeqCst) + 1;
        let (done, answer) = oneshot::channel();
        let sent = self.cmd_tx.send(DriverCmd::Replace {
            closes,
            what,
            change,
            done,
        });
        // The actor is gone: there is no link to replace.
        if let Err(mpsc::error::SendError(DriverCmd::Replace { change, done, .. })) = sent {
            change();
            let _ = done.send(());
        }
        answer
    }

    /// One command round trip on the caller's task, on the opened connection ([`Self::opened_generation`]); failure texts are `link::errors`', plus one for a connection that did not open in time.
    ///
    /// ★Two waits, one after the other★: the wait for the connection to open is the shared [`REQUEST_TIMEOUT`] for every
    /// command, then the reply is bounded by the command's own deadline ([`reply_deadline_of`]). Nothing is sent while it
    /// waits to open, so failing there is definite; a launch waits at most that + [`LAUNCH_CALLER_WAIT`].
    ///
    /// ★⟳ (`RefreshUsageLimits`) is one act with the usage subscribe★ (TRD S21 usage-limit-slot §1-7 "⟳"): the interest
    /// goes out first on the same connection, even when it equals what was sent; when it cannot be queued the refresh
    /// is not sent either.
    pub(crate) async fn send_command(
        &self,
        cmd: AgentCommand,
    ) -> Result<AgentEvent, CommandFailure> {
        self.send_command_on_sent(cmd, || ()).await
    }

    /// [`Self::send_command`], running `on_sent` once right before the command is handed to the opened connection's writer —
    /// after any wait for the connection to open; not at all when the call fails before that.
    pub(crate) async fn send_command_on_sent(
        &self,
        cmd: AgentCommand,
        on_sent: impl FnOnce() + Send,
    ) -> Result<AgentEvent, CommandFailure> {
        self.send_command_marked(cmd, on_sent)
            .await
            .map(|(event, _)| event)
    }

    /// [`Self::send_command_on_sent`] with the generation of the connection the reply came on — the socket marker a webview
    ///   reply carries (ADR-0195, as the usage push's).
    // ADR-0475
    pub(crate) async fn send_command_marked(
        &self,
        cmd: AgentCommand,
        on_sent: impl FnOnce() + Send,
    ) -> Result<(AgentEvent, Generation), CommandFailure> {
        match self.round_trip(cmd, on_sent, None).await {
            Ok((generation, event)) => Ok((event, generation)),
            Err(PinnedFailure::Failed(failure)) => Err(failure),
            // Only a bound call is refused this way.
            Err(PinnedFailure::LinkChanged) => {
                Err(CommandFailure::Local(UNSENT_ON_DISCONNECT.to_owned()))
            }
        }
    }

    /// [`Self::send_command`] bound to the connection of generation `on` (`None` = the one live now): refused with
    /// [`PinnedFailure::LinkChanged`] before anything is written when the live connection is another one — a reconnect, maybe to
    /// another daemon. Answers the generation it went out on, so a caller binds its next request to the same connection.
    // ADR-0525 decision 2: the daemon-id check and the save it guards go out on one connection.
    pub(crate) async fn send_command_on(
        &self,
        cmd: AgentCommand,
        on: Option<u64>,
    ) -> Result<(u64, AgentEvent), PinnedFailure> {
        self.round_trip(cmd, || (), on)
            .await
            .map(|(generation, event)| (generation.0, event))
    }

    /// The generation of the connection the actor opened; `None` = none is open. It changes on every new connection, also when a
    /// drop and a reconnect fall between two reads of the status watch.
    pub(crate) fn opened_generation_now(&self) -> Option<u64> {
        lock_gate(&self.gate)
            .opened
            .map(|opened| opened.generation.0)
    }

    /// Changes whenever the opened connection changes ([`Self::opened_generation_now`]).
    pub(crate) fn opened_watch(&self) -> watch::Receiver<()> {
        self.opened_rx.clone()
    }

    async fn round_trip(
        &self,
        cmd: AgentCommand,
        on_sent: impl FnOnce() + Send,
        on: Option<u64>,
    ) -> Result<(Generation, AgentEvent), PinnedFailure> {
        use CommandFailure::Local;
        let failed = |text: String| PinnedFailure::Failed(Local(text));

        if protocol_state::command_request_id(&cmd).is_none() {
            return Err(failed(NO_REQUEST_ID.to_owned()));
        }
        // Read first — a close called before this call must be seen by every check below.
        let closes = self.closes.load(Ordering::SeqCst);
        let Some(peer) = self.registry.get(self.key.peer_id()) else {
            return Err(failed(NOT_CONNECTED.to_owned()));
        };
        require_live(peer.peer_state()).map_err(failed)?;
        // Read once: the pin check, the wait for the open and the write all use this one value — a second read could see the
        //   next connection (the peer outlives reconnects).
        let bound = peer.generation();
        if on.is_some_and(|on| bound.0 != on) {
            return Err(PinnedFailure::LinkChanged);
        }
        let generation = match self.opened_generation(&peer, bound, closes).await {
            Ok(generation) => generation,
            // A bound call whose connection ended while it waited was not sent: the connection changed.
            Err(_) if on.is_some() && peer.generation() != bound => {
                return Err(PinnedFailure::LinkChanged)
            }
            Err(text) => return Err(failed(text)),
        };
        if matches!(cmd, AgentCommand::RefreshUsageLimits { .. }) {
            self.write_refresh_subscribe(&peer, generation)
                .map_err(failed)?;
        }
        let reply_deadline = reply_deadline_of(&cmd);
        // `request_in` queues the command on its first poll, with no await between this call and that.
        on_sent();
        let reply = match peer.request_in(generation, cmd, reply_deadline).await {
            Ok(ShellIn::Event(event)) => protocol_state::classify_reply(Ok(event)),
            // `ShellWire::reply_tag` never tags an output frame, so none answers a request.
            Ok(ShellIn::Output(bytes)) => Err(Local(format!(
                "{SEND_FAILED_PREFIX}: an output frame answered the request ({} bytes)",
                bytes.len()
            ))),
            Err(e) => Err(Local(request_error_text(&e))),
        };
        reply
            .map(|event| (generation, event))
            .map_err(PinnedFailure::Failed)
    }

    /// A command without a reply, for the connection live now. Never blocks. Not live, or a close came → dropped (ADR-0195). On the opened connection it is written here under the gate; on a live connection the actor has not opened yet it waits in the gate's pending list (at most [`QUEUED_FIRES_MAX`], then dropped) and the actor writes it when that connection opens; either way ahead of any later round trip of this caller.
    pub(crate) fn send_fire_and_forget(&self, cmd: AgentCommand) {
        let closes = self.closes.load(Ordering::SeqCst);
        let peer = self
            .registry
            .get(self.key.peer_id())
            .filter(|peer| require_live(peer.peer_state()).is_ok());
        let Some(peer) = peer else {
            tracing::debug!(
                peer = %self.key.peer_id(),
                why = "not live",
                "fire-and-forget: dropped"
            );
            return;
        };
        let generation = peer.generation();
        let outcome = {
            let mut gate = lock_gate(&self.gate);
            match gate.opened {
                _ if gate.handle_closes < closes => FireOutcome::Closed,
                Some(opened) if opened.generation == generation => {
                    FireOutcome::Written(peer.notify_in(generation, cmd))
                }
                _ if gate.pending.len() < QUEUED_FIRES_MAX => {
                    gate.pending.push_back((generation, cmd));
                    FireOutcome::Pending
                }
                _ => FireOutcome::Full,
            }
        };
        match outcome {
            FireOutcome::Written(Ok(())) | FireOutcome::Pending => {}
            FireOutcome::Written(Err(e)) => tracing::debug!(
                peer = %self.key.peer_id(),
                generation = generation.0,
                error = %send_error_text(&e),
                "fire-and-forget: not sent"
            ),
            FireOutcome::Closed => tracing::debug!(
                peer = %self.key.peer_id(),
                why = "closed",
                "fire-and-forget: dropped"
            ),
            FireOutcome::Full => tracing::debug!(
                peer = %self.key.peer_id(),
                generation = generation.0,
                why = "pending full",
                "fire-and-forget: too many waiting for a connection that has not opened yet — dropped"
            ),
        }
    }

    /// The usage interest may have changed: the actor writes the interest of the moment on the open connection if it differs from what that connection got. Never blocks; with no connection open it does nothing (the next one gets the whole interest when it opens).
    pub(crate) fn nudge_usage(&self) {
        let _ = self.cmd_tx.send(DriverCmd::UsageNudge);
    }

    /// The user's `ui.language` (ADR-0372): the actor keeps the last value, writes it on the open connection now and on every
    ///   connection it opens. Never blocks.
    pub(crate) fn set_ui_language(&self, code: &str) {
        let _ = self.cmd_tx.send(DriverCmd::UiLanguage(code.to_owned()));
    }

    /// What the daemon is told about the app (`peer_watch`, ADR-0468): the actor keeps the last want, writes it on the open connection
    ///   now and on every connection it opens. Never blocks.
    pub(crate) fn set_peer_want(&self, want: PeerWant) {
        let _ = self.cmd_tx.send(DriverCmd::PeerWant(want));
    }

    pub(crate) fn usage_nudger(&self) -> UsageNudger {
        UsageNudger(self.cmd_tx.downgrade())
    }

    /// `bound` (the generation of `peer`'s live connection, read once by the caller) once the actor opened it; the generation a
    /// caller writes on.
    ///
    /// ★Bound to the connection live at the call★ (ADR-0195): waits while the actor has not opened it yet (routing trails the peer), bounded by the request timeout, and never moves on to a later connection (it may be another daemon). `closes` = the close epoch read on entry. `Err` = the text for a command that never went out: a close came ([`NOT_CONNECTED`]), the connection ended while waiting ([`UNSENT_ON_DISCONNECT`]), the actor is gone ([`CHANNEL_GONE`]), or it did not open in time (a text with [`SEND_FAILED_PREFIX`]).
    async fn opened_generation(
        &self,
        peer: &Peer<ShellWire>,
        bound: Generation,
        closes: u64,
    ) -> Result<Generation, String> {
        // Both receivers before the first check, so a change after it wakes the wait.
        let mut state = peer.state();
        let mut opened = self.opened_rx.clone();
        opened.borrow_and_update();
        if opened_now(peer, bound, closes, &self.gate)? {
            return Ok(bound);
        }
        let wait = async {
            loop {
                tokio::select! {
                    changed = opened.changed() => if changed.is_err() {
                        return Err(CHANNEL_GONE.to_owned());
                    },
                    changed = state.changed() => if changed.is_err() {
                        return Err(UNSENT_ON_DISCONNECT.to_owned());
                    },
                }
                if opened_now(peer, bound, closes, &self.gate)? {
                    return Ok(bound);
                }
            }
        };
        let after = link_policy().request_timeout;
        tokio::select! {
            // An outcome of the connection itself wins over a timeout that is due at the same poll.
            biased;
            opened = wait => opened,
            () = self.clock.sleep(after) => {
                tracing::warn!(
                    peer = %self.key.peer_id(),
                    generation = bound.0,
                    after_secs = after.as_secs(),
                    "a command waited for its daemon connection to open and gave up — not sent"
                );
                Err(format!(
                    "{SEND_FAILED_PREFIX}: the daemon connection did not finish opening within {}s",
                    after.as_secs()
                ))
            }
        }
    }

    /// Queues the ⟳ pre-subscribe on `generation`, read and queued under the usage lock (module doc). Nothing to queue when the usage state does not see `generation` as its socket (it ended meanwhile).
    // Known untested: the `Err` branch (subscribe could not be queued, so the ⟳ is not sent and fails with the send text) needs `notify_in` to refuse on an opened connection (full queue · lost link).
    fn write_refresh_subscribe(
        &self,
        peer: &Peer<ShellWire>,
        generation: Generation,
    ) -> Result<(), String> {
        let mut usage = self.usage.lock();
        let Some(vendors) = usage.sync(generation.0, true) else {
            return Ok(());
        };
        peer.notify_in(generation, usage_subscribe(vendors))
            .map_err(|e| {
                tracing::debug!(
                    peer = %self.key.peer_id(),
                    generation = generation.0,
                    error = %e,
                    "the usage subscribe ahead of a refresh was not queued — the refresh is not sent"
                );
                send_error_text(&e)
            })
    }

    /// Queues the unsubscribe on the actor, behind every earlier unsubscribe and replay request. Never blocks (the layout calls it under its lock).
    pub(crate) fn unsubscribe(&self, agent_id: AgentId) {
        let _ = self.cmd_tx.send(DriverCmd::Unsubscribe { agent_id });
    }

    /// The generation the frontend fences this replay with (ADR-0046 M1). `Err` = no open connection ([`NOT_CONNECTED`]), or no window shows the agent / its `Subscribe` could not be written ([`REPLAY_UNSENT`]).
    pub(crate) async fn request_replay(&self, agent_id: AgentId) -> Result<u64, String> {
        let (reply, answer) = oneshot::channel();
        if self
            .cmd_tx
            .send(DriverCmd::RequestReplay { agent_id, reply })
            .is_err()
        {
            return Err(NOT_CONNECTED.to_owned());
        }
        answer
            .await
            .unwrap_or_else(|_| Err(REPLAY_UNSENT.to_owned()))
    }
}

struct Driver {
    key: DaemonKey,
    source: Arc<dyn EndpointSource>,
    registry: Registry<ShellWire>,
    dialer: Arc<LocalDaemonDialer>,
    route: RouteState,
    clock: Arc<dyn Clock>,
    routable_tx: mpsc::Sender<Routable>,
    registrations: HashMap<HandleToken, Address>,
    /// The newest handle, the key's current one. `None` after a user close or a refusal stop, so a late event of that handle cannot act on the key again.
    current: Option<HandleToken>,
    /// When the boot hold ends by itself — `None` while no hold is on.
    boot_deadline: Option<std::time::Instant>,
    /// The runner's rule asks some refusals again (`RefusalRule::asks_again`).
    asks_again: bool,
    /// Whether the app is in front, as last told.
    in_front: bool,
    /// The current handle was refused and may ask again — what the rule said. Cleared by the next ask, a connection, a close and an add.
    next_try: Option<NextTry>,
    /// When it asks again by itself.
    try_at: Option<std::time::Instant>,
    /// What a connect gets while the current handle stands refused. Cleared with [`Self::next_try`].
    refused: Option<HandshakeError>,
    /// The dials the current handle had begun when a return or a network change came with no refusal routed. A refusal of that very dial was given before the return, so the return is
    /// still to be used.
    woken: Option<u64>,
    /// Goes up with each [`LinkChange::AnotherDaemon`].
    daemons: u64,
    cmd_tx: mpsc::WeakUnboundedSender<DriverCmd>,
    /// The current handle and the callers waiting for its first answer, including callers of a handle it replaced.
    first: Option<(
        HandleToken,
        Vec<oneshot::Sender<Result<(), HandshakeError>>>,
    )>,
    closes: Arc<AtomicU64>,
    status_tx: watch::Sender<ConnectionStatus>,
    events: Arc<dyn DaemonEvents>,
    names: Arc<dyn AgentNamesSink>,
    router: Arc<OutputRouter>,
    windows: WindowChannelRegistry,
    /// The connection routed as `LinkUp` and not yet as `LinkDown`; replay flights and callers' writes belong to it.
    open: Option<Generation>,
    /// The last known epoch of each agent (ADR-0046 T5); kept across connections.
    subs: HashMap<AgentId, SubState>,
    /// Single-flight replay bookkeeping. Its generation counters live as long as the actor; its flights end with their connection.
    flight: ReplayFlightSet,
    /// The output frames and markers waiting for the windows; ended by the loop's timer, sent early by [`Self::flush_output`].
    // ADR-0560
    output: OutputBatch,
    unknown_tags: UnknownTagLog,
    /// A connection this actor decided to drop whose `LinkDown` has not come yet: its later output frames and driver events are not handled (`drop_connection`); broadcasts and lifecycle events still pass.
    dropping: Option<Generation>,
    inbound: Arc<InboundSlot>,
    refusals: Arc<RefusalAlerts>,
    usage: SharedUsageInterest,
    /// Shared with the callers (module doc): its opened connection is set at the end of a `LinkUp` step and cleared by that connection's `LinkDown`, its drop and a close.
    gate: Arc<Mutex<Gate>>,
    opened_tx: watch::Sender<()>,
    /// The user's `ui.language` as last set — sent on every connection opened, so the daemon's own dialogs follow it (ADR-0372).
    ui_language: Option<String>,
    /// What the daemon was last told about the app — sent again on every connection opened (ADR-0468).
    peer_want: PeerWant,
    /// [`Ports::peer_cache`] — written on the relay, cleared by the connection's `LinkDown`.
    peer_cache: Arc<PeerStateCache>,
    /// [`Ports::terminals`].
    terminals: Arc<Terminals>,
    /// [`Ports::attached`]
    attached: Arc<dyn AttachedSink>,
}

impl Driver {
    async fn run(
        mut self,
        mut cmd_rx: mpsc::UnboundedReceiver<DriverCmd>,
        mut routable_rx: mpsc::Receiver<Routable>,
    ) {
        // Armed only while a replay waits for its deadline — an idle actor (no daemon, no replay) does not wake.
        let mut sweep: Option<BoxFuture<'static, ()>> = None;
        // Armed for the boot hold's deadline, re-armed when it moves.
        let mut boot_timer: DeadlineTimer = None;
        // The same for the next try after a refusal.
        let mut try_timer: DeadlineTimer = None;
        // Armed for the end of the earliest output wait — without output there is none.
        let mut output_timer: DeadlineTimer = None;
        loop {
            if !self.flight.awaits_deadline() {
                sweep = None;
            } else if sweep.is_none() {
                sweep = Some(self.clock.sleep(REPLAY_DEADLINE_TICK));
            }
            rearm(&mut boot_timer, self.boot_deadline, self.clock.as_ref());
            rearm(&mut try_timer, self.try_at, self.clock.as_ref());
            rearm(
                &mut output_timer,
                self.output.next_due(),
                self.clock.as_ref(),
            );
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    // Before any answer to a caller, and the last call when the client is gone (`None`).
                    self.flush_output();
                    match cmd {
                        Some(DriverCmd::IsLive { reply }) => {
                            let _ = reply.send(self.is_live());
                        }
                        Some(DriverCmd::Add {
                            closes,
                            found,
                            joins,
                            first,
                        }) => self.add(closes, found, joins, first),
                        Some(DriverCmd::Close { start }) => self.close_explicitly(start),
                        Some(DriverCmd::StartRefusal { attempt, refusal }) => {
                            let out = self.route.set_start_refusal(&self.key, attempt.0, refusal);
                            self.apply(out);
                        }
                        Some(DriverCmd::Unsubscribe { agent_id }) => self.unsubscribe(agent_id),
                        Some(DriverCmd::RequestReplay { agent_id, reply }) => {
                            let _ = reply.send(self.request_replay(agent_id));
                        }
                        Some(DriverCmd::UsageNudge) => self.nudge_usage(),
                        Some(DriverCmd::UiLanguage(code)) => self.set_ui_language(code),
                        Some(DriverCmd::PeerWant(want)) => self.set_peer_want(want),
                        Some(DriverCmd::HoldForBootStart) => self.hold_for_boot_start(),
                        Some(DriverCmd::EndBootStartHold { why }) => self.end_boot_start_hold(why),
                        Some(DriverCmd::StartBegan) => {
                            let out = self.route.start_began();
                            self.apply(out);
                        }
                        Some(DriverCmd::StartFailed { cause }) => {
                            let out = self.route.start_failed(cause);
                            self.apply(out);
                        }
                        Some(DriverCmd::StopReAdded) => self.route.stop_re_added(),
                        Some(DriverCmd::Hidden) => {
                            self.in_front = false;
                            self.try_at = None;
                            self.woken = None;
                        }
                        Some(DriverCmd::InFront { stale }) => {
                            self.in_front = true;
                            self.look_again(stale, "the app is in front again");
                        }
                        Some(DriverCmd::NetworkChanged) => {
                            if self.in_front {
                                self.look_again(None, "the network changed");
                            }
                        }
                        Some(DriverCmd::Replace { closes, what, change, done }) => {
                            self.replace(closes, what, change);
                            let _ = done.send(());
                        }
                        Some(DriverCmd::Roster { ask, generation, daemons, answer }) => {
                            self.roster(ask, generation, daemons, answer);
                        }
                        #[cfg(test)]
                        Some(DriverCmd::CurrentHandle { reply }) => {
                            let _ = reply.send(self.current);
                        }
                        #[cfg(test)]
                        Some(DriverCmd::BootStartHeld { reply }) => {
                            let _ = reply.send(self.route.boot_start_held());
                        }
                        #[cfg(test)]
                        Some(DriverCmd::ToldInFront { reply }) => {
                            let _ = reply.send(self.in_front);
                        }
                        None => break,
                    }
                }
                // Never `None` — `self.routable_tx` is a sender.
                Some(routable) = routable_rx.recv() => self.on_routable(routable),
                () = async {
                    match sweep.as_mut() {
                        Some(tick) => tick.await,
                        None => std::future::pending().await,
                    }
                } => {
                    self.sweep_replay_deadlines();
                    sweep = None;
                }
                () = async {
                    match boot_timer.as_mut() {
                        Some((_, timer)) => timer.await,
                        None => std::future::pending().await,
                    }
                } => {
                    boot_timer = None;
                    self.end_boot_start_hold("its bound passed");
                }
                () = async {
                    match try_timer.as_mut() {
                        Some((_, timer)) => timer.await,
                        None => std::future::pending().await,
                    }
                } => {
                    try_timer = None;
                    self.ask_now("its wait after a refusal is over");
                }
                () = async {
                    match output_timer.as_mut() {
                        Some((_, timer)) => timer.await,
                        None => std::future::pending().await,
                    }
                } => {
                    output_timer = None;
                    let now = self.clock.now();
                    self.output.send_due(now, &mut to_channel(&self.windows));
                }
            }
        }
        tracing::debug!(peer = %self.key.peer_id(), "the daemon client is gone — closing its link");
        // Dropping `routable_rx` with the actor makes every pump close its inbox and drain it (`link::pump`).
        self.registry.remove(self.key.peer_id());
        for address in self.registrations.values() {
            self.dialer.unregister(address);
        }
    }

    /// The current handle's peer is live, or its connection is still open as routed. Routing trails the peer (the supervisor publishes `Live` before it queues `Connected`), so a connection that ended but whose `Disconnected` is not routed yet still counts; a connect then answers `Ok` instead of re-adding behind its loss.
    fn is_live(&self) -> bool {
        self.current
            .is_some_and(|token| self.route.is_open(&self.key, token))
            || self
                .registry
                .get(self.key.peer_id())
                .is_some_and(|peer| peer.peer_state().is_live())
    }

    fn hold_for_boot_start(&mut self) {
        tracing::info!(peer = %self.key.peer_id(), "holding connection bands until the launch start answers");
        self.route.hold_for_boot_start();
        self.boot_deadline = Some(self.clock.now() + BOOT_START_CAP);
    }

    fn end_boot_start_hold(&mut self, why: &'static str) {
        self.boot_deadline = None;
        if !self.route.boot_start_held() {
            return;
        }
        tracing::info!(peer = %self.key.peer_id(), why, "the boot hold of connection bands ended");
        let out = self.route.end_boot_start_hold();
        self.apply(out);
    }

    /// The rule's answer to a refusal of the current handle.
    fn ask_again(&mut self, next: NextTry) {
        // Closed meanwhile.
        if self.current.is_none() {
            return;
        }
        self.next_try = Some(next);
        self.try_at = match next {
            NextTry::After(wait) if self.in_front => Some(self.clock.now() + wait),
            _ => None,
        };
        let refused_dial = self.dials();
        if self.woken.take().is_some_and(|dials| dials == refused_dial) {
            self.ask_now("the refusal was older than the return");
        }
    }

    fn no_next_try(&mut self) {
        self.next_try = None;
        self.try_at = None;
        self.refused = None;
    }

    /// How many dials the current handle has begun.
    fn dials(&self) -> u64 {
        self.current
            .and_then(|token| self.registrations.get(&token))
            .map_or(0, |address| self.dialer.dials(address))
    }

    /// Asks a daemon again that refused, when its answer allows another try.
    fn ask_now(&mut self, why: &'static str) {
        if self.next_try.is_none() {
            return;
        }
        self.no_next_try();
        if let Some(peer) = self.registry.get(self.key.peer_id()) {
            tracing::info!(peer = %self.key.peer_id(), why, "asking the daemon again now");
            peer.reconnect_now();
        }
    }

    /// The way to the daemon may be open again: a refusal that may be asked again is, and without one the transport redials unless the link is live. A final refusal stays.
    fn look_again(&mut self, stale: Option<Generation>, why: &'static str) {
        if self.current.is_none() {
            return;
        }
        if self.next_try.is_some() {
            self.ask_now(why);
            return;
        }
        let Some(peer) = self.registry.get(self.key.peer_id()) else {
            return;
        };
        tracing::debug!(peer = %self.key.peer_id(), why, ?stale, "redialing the daemon unless its link is up");
        self.woken = Some(self.dials());
        peer.reconnect_unless_live(stale);
    }

    /// [`LinkClient::replace_link`]. The layout is not told: tabs do not belong to a daemon.
    fn replace(&mut self, closes: u64, what: LinkChange, change: Box<dyn FnOnce() + Send>) {
        self.close();
        match what {
            LinkChange::AnotherDaemon => {
                self.daemons += 1;
                let out = self.route.forget(&self.key);
                self.apply(out);
                self.subs.clear();
                self.terminals.forget();
                self.events.daemon_replaced();
            }
            LinkChange::AskAnew => self.route.ask_anew(&self.key),
        }
        change();
        // Nobody waits for the first answer; it shows as the status.
        let (first, _answer) = oneshot::channel();
        self.add(closes, None, false, first);
    }

    /// A queued explicit close. ★Routing hears it before the peer goes★ — what the removal routes later shows no band.
    fn close_explicitly(&mut self, start: StartAttempt) {
        let out = self.route.close(&self.key, start.0);
        self.close();
        self.apply(out);
    }

    /// The link does not reconnect; a late item of the handle no longer counts as the current one's (no refusal stops it, no notice follows the close). Callers still waiting for the first answer get `ClosedBeforeHello` now; a later handle's answer is not theirs.
    fn close(&mut self) {
        self.current = None;
        self.no_next_try();
        self.woken = None;
        self.registry.remove(self.key.peer_id());
        {
            let mut gate = lock_gate(&self.gate);
            gate.opened = None;
            gate.pending.clear();
        }
        self.opened_tx.send_replace(());
        if let Some((_, waiting)) = self.first.take() {
            for caller in waiting {
                let _ = caller.send(Err(HandshakeError::ClosedBeforeHello));
            }
        }
    }

    fn add(
        &mut self,
        closes: u64,
        found: Option<Endpoint>,
        joins: bool,
        first: oneshot::Sender<Result<(), HandshakeError>>,
    ) {
        if closes != self.closes.load(Ordering::SeqCst) {
            tracing::info!(
                peer = %self.key.peer_id(),
                "a close came after this connect began — not connecting"
            );
            let _ = first.send(Err(HandshakeError::TaskGone));
            return;
        }
        if self.is_live() {
            let _ = first.send(Ok(()));
            return;
        }
        if joins && self.asks_again {
            // A handle whose supervisor ended has no registration any more, and nothing to join.
            let running = self
                .current
                .filter(|token| self.registrations.contains_key(token));
            if let Some(token) = running {
                self.join(token, first);
                return;
            }
        }
        // Before the peer exists — a caller that sees it live must not read the previous handle's epoch.
        lock_gate(&self.gate).handle_closes = closes;
        let token = HandleToken::mint();
        let (address, handshake, refusal) =
            self.dialer.register(&self.key, self.source.clone(), found);
        let ended = self.route.adopt(self.key.clone(), token, refusal);
        let (_peer, inbox) =
            self.registry
                .add(self.key.peer_id().clone(), address.clone(), handshake);
        spawn_pump(inbox, self.key.clone(), token, self.routable_tx.clone());
        self.registrations.insert(token, address);
        self.current = Some(token);
        self.no_next_try();
        self.woken = None;
        // Callers of the replaced handle had no answer yet (no close came — it would have answered them): this handle
        // carries on their connect.
        let mut waiting = self
            .first
            .take()
            .map(|(_, waiting)| waiting)
            .unwrap_or_default();
        waiting.push(first);
        self.first = Some((token, waiting));
        self.apply(ended);
    }

    /// An ordinary attach while handle `token` runs: the refusal it stands at, or its next answer. A backoff ends for it, as somebody wants the link now.
    // ADR-0554
    fn join(&mut self, token: HandleToken, first: oneshot::Sender<Result<(), HandshakeError>>) {
        if let Some(refused) = &self.refused {
            let _ = first.send(Err(refused.clone()));
            return;
        }
        match &mut self.first {
            Some((_, waiting)) => waiting.push(first),
            None => self.first = Some((token, vec![first])),
        }
        if let Some(peer) = self.registry.get(self.key.peer_id()) {
            peer.reconnect_if_waiting();
        }
    }

    fn on_routable(&mut self, routable: Routable) {
        match routable {
            Routable::Item { key, token, item } => {
                let connected = matches!(item, Incoming::Event(TransportEvent::Connected { .. }));
                let out = self.route_item(&key, token, item);
                let linked = out.iter().any(|r| matches!(r, Routed::LinkUp { .. }));
                // ADR-0445: before `apply` publishes `Connected` — a Quit that sees the link connected must not find the daemon it
                //   reached still in the not-published list (it would kill an attached daemon whose record it cannot read).
                if linked {
                    self.report_attached(token);
                }
                self.apply(out);
                // A link that connected ends a cold boot; the boot hold has nothing left to wait for.
                if linked {
                    self.end_boot_start_hold("a daemon link connected");
                }
                // After the status watch and the frontend's `connected` — the frontend registers its listeners before
                //   it calls connect and relies on that order (`src/api/tauriTransport.ts` `doConnect`).
                if connected {
                    self.answer_first_with(token, Ok(()));
                }
            }
            Routable::Ended { key, token } => {
                if let Some(address) = self.registrations.remove(&token) {
                    self.dialer.unregister(&address);
                }
                self.answer_first_with(token, Err(HandshakeError::TaskGone));
                let out = route_end(&mut self.route, &key, token);
                self.apply(out);
            }
        }
    }

    /// Hands the daemon `token`'s connection reached to [`Ports::attached`] — the one that connection's own dial resolved (taken in
    ///   `Connected` order, `LocalDaemonDialer::connected`), never a fresh read of `daemon.json`, so a record that is busy or gone by
    ///   now cannot keep a daemon the link reached in the not-published list. Call once per `LinkUp` of `token`. The queue pairs one
    ///   `Hello` with one routed `LinkUp`; a `LinkUp` that finds it empty breaks that pairing and is logged.
    // ADR-0445
    fn report_attached(&self, token: HandleToken) {
        let daemon = self
            .registrations
            .get(&token)
            .and_then(|address| self.dialer.connected(address));
        match daemon {
            Some(daemon) => self.attached.attached(daemon),
            None => tracing::warn!(
                peer = %self.key.peer_id(),
                "a daemon link came up with no daemon identity queued for it — not settling a spawned daemon"
            ),
        }
    }

    /// What one inbox item becomes. A refusal the transport would retry stops the peer here unless the runner's rule asks again (then the transport's own backoff goes on), its notice ahead of what routing returns (the order of a terminal refusal: `Notice`, then `Down`).
    fn route_item(
        &mut self,
        key: &DaemonKey,
        token: HandleToken,
        item: Incoming<ShellWire>,
    ) -> Vec<Routed> {
        self.answer_first(token, &item);
        let mut out = Vec::new();
        let stops = |event: &TransportEvent<ShellWire>| self.route.stops_at(event.refusal());
        let refused = self
            .retryable_refusal(token, &item)
            .filter(|_| matches!(&item, Incoming::Event(event) if stops(event)));
        if let Some(code) = refused {
            self.stop_refused(code);
            out.push(Routed::Notice(LinkNotice::Refused { code }));
        }
        out.extend(route(&mut self.route, key, token, item));
        out
    }

    /// The close code of a refusal the transport would retry, on the current handle.
    fn retryable_refusal(
        &self,
        token: HandleToken,
        item: &Incoming<ShellWire>,
    ) -> Option<engram_dashboard_transport::CloseCode> {
        match item {
            Incoming::Event(TransportEvent::ConnectFailed {
                cause:
                    ConnectFailure::Rejected {
                        kind: RejectKind::Retryable,
                        code,
                        ..
                    },
                ..
            }) if self.current == Some(token) => Some(*code),
            _ => None,
        }
    }

    /// Ends the current peer after a refusal, as the transport ends a terminal one; the `Closed` the removal produces shows `Down` (the caller sends the notice).
    fn stop_refused(&mut self, code: engram_dashboard_transport::CloseCode) {
        tracing::warn!(
            peer = %self.key.peer_id(),
            code = code.0,
            "the daemon refused the connection — not retrying"
        );
        self.close();
    }

    /// The first answer of the newest handle, when it is a failure. Only that handle is the key's current one (`adopt` in the same step as the add), so the handle check is routing's rule ①; items before it carry no older generation of it. A `Connected` is answered by [`Self::on_routable`] after it is applied.
    fn answer_first(&mut self, token: HandleToken, item: &Incoming<ShellWire>) {
        let Incoming::Event(event) = item else {
            return;
        };
        let answer = match event {
            TransportEvent::ConnectFailed {
                cause: ConnectFailure::Unreachable(e),
                ..
            } => Err(match no_live_daemon_cause(&e.message) {
                Some(cause) => HandshakeError::NoLiveDaemon(cause),
                None => HandshakeError::Connect(e.to_string()),
            }),
            // The refusal's own text can be the daemon's, so use the fixed local text instead (ADR-0342), from the same decision routing makes for the band. (TRD S21 trd-3-2-u5 §4-3)
            TransportEvent::ConnectFailed {
                cause: ConnectFailure::Rejected { code, .. },
                ..
            } => Err(HandshakeError::AuthRejected(
                refusal_message(*code, false).to_owned(),
            )),
            TransportEvent::Rejected { .. } if self.route.no_pc_added(&self.key, token) => {
                Err(HandshakeError::NoPcAdded)
            }
            TransportEvent::Rejected { code, .. } => {
                let version = self.route.version_refusal(&self.key, token).is_some();
                // ADR-0395: the shell's own refusal of the listener's OS account names that cause.
                let text = match self.route.account_refusal(&self.key, token) {
                    Some(account) if !version => account.message(),
                    _ => refusal_message(*code, version),
                };
                Err(HandshakeError::AuthRejected(text.to_owned()))
            }
            TransportEvent::GaveUp { .. } | TransportEvent::Closed { .. } => {
                Err(HandshakeError::ClosedBeforeHello)
            }
            _ => return,
        };
        if let (TransportEvent::Rejected { .. }, Err(why)) = (event, &answer) {
            if self.current == Some(token) {
                self.refused = Some(why.clone());
            }
        }
        self.answer_first_with(token, answer);
    }

    fn answer_first_with(&mut self, token: HandleToken, answer: Result<(), HandshakeError>) {
        self.flush_output();
        if self
            .first
            .as_ref()
            .is_some_and(|(newest, _)| *newest == token)
        {
            if let Some((_, waiting)) = self.first.take() {
                for caller in waiting {
                    // The caller may have stopped waiting.
                    let _ = caller.send(answer.clone());
                }
            }
        }
    }

    /// The open connection and the peer to write on; `None` before `LinkUp`, after `LinkDown`, and once a close removed the peer.
    fn open_peer(&self) -> Option<(Peer<ShellWire>, Generation)> {
        let generation = self.open?;
        let peer = self.registry.get(self.key.peer_id())?;
        Some((peer, generation))
    }

    fn unsubscribe(&self, agent_id: AgentId) {
        let Some((peer, generation)) = self.open_peer() else {
            tracing::debug!(
                peer = %self.key.peer_id(),
                %agent_id,
                "unsubscribe: no open daemon connection — nothing to undo"
            );
            return;
        };
        if let Err(e) = peer.notify_in(generation, AgentCommand::Unsubscribe { agent_id }) {
            tracing::debug!(
                peer = %self.key.peer_id(),
                %agent_id,
                generation = generation.0,
                error = %e,
                "unsubscribe: not written"
            );
        }
    }

    fn request_replay(&mut self, agent_id: AgentId) -> Result<u64, String> {
        let Some((peer, generation)) = self.open_peer() else {
            return Err(NOT_CONNECTED.to_owned());
        };
        // The window check: a `Subscribe` for an agent no window shows would leave a subscription no `Unsubscribe` ever undoes. Running it when the actor takes the request orders it after an earlier `Unsubscribe`.
        if self.router.targets(agent_id).is_empty() {
            tracing::debug!(
                peer = %self.key.peer_id(),
                %agent_id,
                "replay request: no window shows the agent — no Subscribe"
            );
            return Err(REPLAY_UNSENT.to_owned());
        }
        let epoch = known_epoch(&self.subs, agent_id);
        let outcome = self.flight.request_replay(agent_id, self.clock.now());
        tracing::debug!(
            peer = %self.key.peer_id(),
            %agent_id,
            gen = outcome.generation,
            send_now = outcome.send_now,
            "replay request"
        );
        if outcome.send_now && !self.write_subscribe(&peer, generation, agent_id, epoch) {
            return Err(REPLAY_UNSENT.to_owned());
        }
        Ok(outcome.generation)
    }

    /// Writes a replay `Subscribe` on connection `generation`; returns whether it went into the peer queue. Its generation is already in flight, and a `Subscribe` that never went out gets no answer, so the slot would stay taken and every later request of the agent would merge into it. Hence a failed write drops the connection, which clears every flight (`drop_connection`).
    fn write_subscribe(
        &mut self,
        peer: &Peer<ShellWire>,
        generation: Generation,
        agent_id: AgentId,
        epoch: Option<u32>,
    ) -> bool {
        let subscribe = AgentCommand::Subscribe {
            agent_id,
            epoch,
            after_seq: None,
        };
        match peer.notify_in(generation, subscribe) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(
                    peer = %self.key.peer_id(),
                    %agent_id,
                    generation = generation.0,
                    error = %e,
                    "a replay Subscribe was not written"
                );
                self.drop_connection(generation, DisconnectCause::WriteFailed);
                false
            }
        }
    }

    /// Ends connection `generation` as a lost link (`Peer::drop_link_in`): the handle stays, `Reconnecting` follows from the `Disconnected`, and the next dial waits the usual backoff, so a daemon that keeps sending what made us drop cannot drive a reconnect loop. ★Bound to that connection★: when it already ended, the transport does nothing (its `LinkDown` is on the way) and never drops a newer connection.
    ///
    /// ★The connection is over for this actor at once★: its flights are cleared now and `open` goes; its output frames and replay events still in the inbox (or salvaged before its `Disconnected`) are not relayed until its `LinkDown`, since a later `ReplayComplete` would mark a replay complete that is missing the frame we could not read. The actor-side part runs with or without a peer (after a close the registry holds none, but the connection's tail is still routed until its `LinkDown`).
    // A drop lost in the transport would leave a live connection blacked out here; `link_policy` keeps `QueueFullPolicy::Disconnect`, under which a drop that meets a full queue drops the link anyway.
    fn drop_connection(&mut self, generation: Generation, cause: DisconnectCause) {
        self.flush_output();
        tracing::info!(
            peer = %self.key.peer_id(),
            generation = generation.0,
            ?cause,
            "dropping the daemon connection if it is still the live one — the link reconnects after its backoff"
        );
        if let Some(peer) = self.registry.get(self.key.peer_id()) {
            peer.drop_link_in(generation, cause);
        }
        self.dropping = Some(generation);
        if self.open == Some(generation) {
            self.open = None;
            self.flight.on_disconnect();
            self.close_gate();
        }
    }

    /// An item of a connection being dropped — not relayed.
    fn is_dropping(&self, generation: Generation, what: &'static str) -> bool {
        let dropping = self.dropping == Some(generation);
        if dropping {
            tracing::debug!(
                peer = %self.key.peer_id(),
                generation = generation.0,
                what,
                "an item of a daemon connection being dropped — not relayed"
            );
        }
        dropping
    }

    /// The `Subscribe` of a merged replay request, released by the resolution of the one before it. ★The window check runs again★: the agent's last window may have closed since the request merged and its `Unsubscribe` is already written, so a `Subscribe` now would leak the subscription (the A1 shape). Then nothing is written and the slot is released as a refusal releases it (no answer can come for a `Subscribe` that never went out).
    fn write_follow_up(&mut self, generation: Generation, agent_id: AgentId, epoch: Option<u32>) {
        if self.router.targets(agent_id).is_empty() {
            tracing::debug!(
                peer = %self.key.peer_id(),
                %agent_id,
                "no window shows the agent any more — its merged replay request is dropped"
            );
            // Nothing is merged behind it — the resolution just promoted it; its failure marker has no window to go to.
            let _ = self.flight.on_refused(agent_id, self.clock.now());
            return;
        }
        match self.registry.get(self.key.peer_id()) {
            Some(peer) => {
                self.write_subscribe(&peer, generation, agent_id, epoch);
            }
            // Closed — the `LinkDown` before its `Closed` clears the flight.
            None => tracing::debug!(
                peer = %self.key.peer_id(),
                generation = generation.0,
                "the next replay Subscribe has no peer to go to — the link was closed"
            ),
        }
    }

    /// An event of connection `generation` the driver handles itself: a replay event (`SubscribeAck` · `ReplayComplete` · `SubscribeFailed`; the follow-up `Subscribe` goes out on that connection), a daemon command request, a command reply too broken to match a request, a usage snapshot, a runtime store push.
    fn on_driver_event(&mut self, generation: Generation, event: AgentEvent) {
        let now = self.clock.now();
        let follow_up = apply_replay_event(
            &event,
            &mut self.flight,
            &mut self.subs,
            &self.router,
            now,
            &mut into_batch(&mut self.output, &self.windows, now),
        );
        match follow_up {
            ReplayFollowUp::Handled(None) => {}
            ReplayFollowUp::Handled(Some(AgentCommand::Subscribe {
                agent_id, epoch, ..
            })) => self.write_follow_up(generation, agent_id, epoch),
            ReplayFollowUp::Handled(Some(other)) => tracing::warn!(
                peer = %self.key.peer_id(),
                ?other,
                "a replay follow-up that is not a Subscribe — not written"
            ),
            ReplayFollowUp::NotHandled => match event {
                // ADR-0272 decision 6: an envelope that does not parse has no request id to answer with — it is
                //   neither run nor answered; the daemon ends that round trip by its own deadline.
                AgentEvent::CommandRequest { envelope } => {
                    match protocol_state::envelope_from_wire(&envelope) {
                        Ok(envelope) => self.accept_inbound(generation, envelope),
                        Err(e) => tracing::warn!(
                            peer = %self.key.peer_id(),
                            generation = generation.0,
                            event = "CommandRequest",
                            class = ?e.classify(),
                            line = e.line(),
                            column = e.column(),
                            "a daemon command envelope does not parse — no request id to answer with; dropped"
                        ),
                    }
                }
                // ADR-0272 decision 6: a reply reaches the driver only when its request id cannot be read (a readable
                //   one is matched in the transport, or reported there as unmatched) — no waiter to wake, log only.
                AgentEvent::CommandReply { reply } => match protocol_state::reply_from_wire(&reply)
                {
                    Err(e) => tracing::warn!(
                        peer = %self.key.peer_id(),
                        generation = generation.0,
                        event = "CommandReply",
                        class = ?e.classify(),
                        line = e.line(),
                        column = e.column(),
                        "a daemon command reply does not parse — no request id to wake; dropped"
                    ),
                    Ok(reply) => tracing::debug!(
                        peer = %self.key.peer_id(),
                        generation = generation.0,
                        request_id = %reply.request_id,
                        "a daemon command reply reached the driver — dropped"
                    ),
                },
                AgentEvent::UsageLimitsUpdated {
                    snapshot,
                    subscribed,
                } => self.relay_usage_snapshot(generation, &snapshot, &subscribed),
                // ADR-0475: to every window, stamped with the socket it came on — the store's revision restarts per daemon run.
                AgentEvent::RuntimeChanged { snapshot } => {
                    self.events.runtime_changed(&snapshot, generation.0)
                }
                // ADR-0603: taken in before it is emitted, so a page's read is never older than a copy it already saw. One of a connection that is
                //   ending is dropped: the next one starts with a list of its own.
                AgentEvent::TerminalListUpdated { rev, terminals } => {
                    if self.open == Some(generation) {
                        if let Some(list) = self.terminals.listed(generation.0, rev, &terminals) {
                            self.events.terminal_list_updated(&list);
                        }
                    }
                }
                other => tracing::debug!(
                    peer = %self.key.peer_id(),
                    event = event_kind(&other),
                    "a daemon event this driver does not handle — dropped"
                ),
            },
        }
    }

    /// Hands a daemon command request to the command table, off the actor (ADR-0155 decision 4); its outcome goes back
    /// only on connection `generation`, the one it came on.
    fn accept_inbound(&self, generation: Generation, envelope: CommandEnvelope) {
        let request_id = envelope.request_id;
        let deliver = self.outcome_sink(generation);
        match self.inbound.get() {
            Some(receiver) => receiver.accept(envelope, deliver),
            // Not dropped silently — the daemon would hold the round trip until its deadline. A missing table is an
            //   assembly miss (`install_command_table` not called), so a retry would not help.
            None => {
                tracing::error!(
                    peer = %self.key.peer_id(),
                    %request_id,
                    "a daemon command request came before a command table was installed — assembly miss \
                     (install_command_table)"
                );
                deliver(BusReply::err(
                    request_id,
                    CommandError::internal("this client has no command table installed"),
                ));
            }
        }
    }

    /// Where a command outcome goes — connection `generation` of the key's peer at the time the outcome is ready, never
    /// a later connection (`send_command_outcome`).
    fn outcome_sink(&self, generation: Generation) -> impl FnOnce(BusReply) + Send + 'static {
        let registry = self.registry.clone();
        let peer_id = self.key.peer_id().clone();
        move |reply: BusReply| match registry.get(&peer_id) {
            Some(peer) => send_command_outcome(&peer, generation, &reply),
            None => tracing::warn!(
                peer = %peer_id,
                request_id = %reply.request_id,
                generation = generation.0,
                "a command outcome has no peer to go to — the link was closed; dropped"
            ),
        }
    }

    /// A usage snapshot of connection `generation`: matched against the interest, a resend queued on that connection when the daemon's set differs, then handed to the windows with a usage slot (`UsageInterest::on_snapshot`). ★The resend is queued under the usage lock★ (module doc), so ahead of the frontend notice, which goes out with no lock held (ADR-0006).
    fn relay_usage_snapshot(
        &self,
        generation: Generation,
        snapshot: &UsageLimitSnapshot,
        subscribed: &[AgentBackendKind],
    ) {
        // Before the usage lock — the registry takes its own lock.
        let peer = self.registry.get(self.key.peer_id());
        let labels = {
            let mut usage = self.usage.lock();
            // The real clock, not the injected one — the webview pull ages the cache against `Instant::now()`.
            let outcome = usage.on_snapshot(
                generation.0,
                snapshot,
                subscribed,
                std::time::Instant::now(),
            );
            if let Some(vendors) = outcome.resend {
                match &peer {
                    Some(peer) => write_usage_subscribe(peer, generation, vendors, "resend"),
                    None => tracing::debug!(
                        peer = %self.key.peer_id(),
                        generation = generation.0,
                        "a usage resend has no peer to go to — the link was closed"
                    ),
                }
            }
            outcome.labels
        };
        // No window to receive it: a snapshot of a socket that is no longer current, or no window has a usage slot.
        if !labels.is_empty() {
            self.events
                .usage_limits_updated(snapshot, &labels, generation.0);
        }
    }

    /// Writes the interest of the moment on the open connection when it differs from what that connection got.
    fn nudge_usage(&self) {
        let Some((peer, generation)) = self.open_peer() else {
            tracing::debug!(
                peer = %self.key.peer_id(),
                "usage nudge: no open daemon connection — the next one gets the interest when it opens"
            );
            return;
        };
        let mut usage = self.usage.lock();
        if let Some(vendors) = usage.sync(generation.0, false) {
            write_usage_subscribe(&peer, generation, vendors, "nudge");
        }
    }

    /// Keeps the user's language and writes it on the open connection (a later connection gets it when it opens).
    fn set_ui_language(&mut self, code: String) {
        if let Some((peer, generation)) = self.open_peer() {
            write_ui_language(&peer, generation, &code, "change");
        }
        self.ui_language = Some(code);
    }

    /// Keeps the peer want and writes it on the open connection (a later connection gets it when it opens).
    fn set_peer_want(&mut self, want: PeerWant) {
        if let Some((peer, generation)) = self.open_peer() {
            write_peer_want(&peer, generation, want, "change");
        }
        self.peer_want = want;
    }

    /// No connection is opened any more — callers wait or fail; pending fire-and-forgets stay for a later connection.
    fn close_gate(&self) {
        lock_gate(&self.gate).opened = None;
        self.opened_tx.send_replace(());
    }

    /// Opens connection `generation` (module doc): queues the usage subscribe, the command registration, the `agent.list` ask, the user's `SetUiLanguage` and, while the app's UI is built, `PeerSubscribe`, then, under the gate, writes this connection's pending fire-and-forgets (older ones dropped, newer kept) and sets it as opened. With no peer (the user closed; the connection's tail is still routed) nothing is written or opened, but the usage state still pairs this open with the `LinkDown` to come.
    fn on_link_up(&mut self, generation: Generation) {
        self.open = Some(generation);
        self.no_next_try();
        self.woken = None;
        let peer = self.registry.get(self.key.peer_id());
        // The interest first, then the registration.
        {
            let mut usage = self.usage.lock();
            let opened = usage.on_socket_open(generation.0);
            if let (Some(vendors), Some(peer)) = (opened, &peer) {
                write_usage_subscribe(peer, generation, vendors, "open");
            }
        }
        let Some(peer) = peer else {
            return;
        };
        self.register_commands(&peer, generation);
        self.ask_agent_names(&peer, generation, true);
        if let Some(code) = &self.ui_language {
            write_ui_language(&peer, generation, code, "open");
        }
        // A new daemon connection starts unsubscribed; nothing to say while the app's UI is not built.
        if self.peer_want != PeerWant::default() {
            write_peer_want(&peer, generation, self.peer_want, "open");
        }
        let (mut failed, mut dropped) = (Vec::new(), 0usize);
        // ★The drain and the publish stay one critical section, before the signal★ — a caller's round trip writes
        // only after it saw `opened` under the gate, so its own pending fire-and-forgets are already on the peer
        // queue. Draining after the publish (or after the signal) lets that round trip overtake them.
        {
            let mut gate = lock_gate(&self.gate);
            for (pending, cmd) in std::mem::take(&mut gate.pending) {
                if pending == generation {
                    if let Err(e) = peer.notify_in(generation, cmd) {
                        failed.push(e);
                    }
                } else if pending > generation {
                    gate.pending.push_back((pending, cmd));
                } else {
                    dropped += 1;
                }
            }
            gate.opened = Some(Opened {
                generation,
                closes: gate.handle_closes,
            });
        }
        self.opened_tx.send_replace(());
        if dropped > 0 {
            tracing::debug!(
                peer = %self.key.peer_id(),
                generation = generation.0,
                dropped,
                "fire-and-forget: pending for a connection that never opened — dropped"
            );
        }
        for e in failed {
            tracing::debug!(
                peer = %self.key.peer_id(),
                generation = generation.0,
                error = %send_error_text(&e),
                "fire-and-forget: not sent"
            );
        }
    }

    /// Sends this shell's command names to the daemon roster on connection `generation` (TRD §3-7 clause 1 — every
    /// connect; a resend replaces the names, as the daemon roster is last-wins per name — ADR-0150 decision 3). The
    /// request is queued in this step; the reply is read on a spawned task (module doc).
    ///
    /// ★A refusal is not retried on this connection★ — the names stay off the roster until the next one. Known limit:
    /// the reply has the transport's request timeout ([`link_policy`]) — a daemon slower than that leaves a warn and no
    /// refusal box.
    fn register_commands(&self, peer: &Peer<ShellWire>, generation: Generation) {
        let Some(receiver) = self.inbound.get() else {
            tracing::debug!(
                peer = %self.key.peer_id(),
                generation = generation.0,
                "no command table installed — nothing to register"
            );
            return;
        };
        let Some(cmd) = registration_command(receiver) else {
            return;
        };
        let names = match &cmd {
            AgentCommand::RegisterCommands { decls, .. } => {
                // Just encoded by `registration_command` — failing to decode means that function changed.
                match protocol_state::decls_from_wire(decls) {
                    Ok(decls) => decls.len(),
                    Err(e) => {
                        tracing::error!(
                            error = %e,
                            "the registration packet carries a declaration list that does not decode"
                        );
                        return;
                    }
                }
            }
            other => {
                tracing::error!(?other, "the registration packet is not RegisterCommands");
                return;
            }
        };
        let refusals = self.refusals.clone();
        let peer = peer.clone();
        match start_now(async move { peer.request_in(generation, cmd, None).await }) {
            Ok(answer) => report_registration(answer, names, generation, &refusals),
            Err(reply) => {
                tokio::spawn(async move {
                    report_registration(reply.await, names, generation, &refusals);
                });
            }
        }
    }

    /// Asks the daemon's `agent.list` on connection `generation` and hands its (id, name) rows to the names port — the only
    /// source of names for agents that are not live (the live list names live ones only). Asked on every connect and after
    /// every profile list; the ask is numbered and queued in this step, the answer read on a spawned task (module doc), so
    /// the port can drop an answer older than one it applied. `new_link` = the connect's ask (the port forgets the old link's live agents).
    fn ask_agent_names(&self, peer: &Peer<ShellWire>, generation: Generation, new_link: bool) {
        let Some(ask) = self.names.ask_roster(new_link) else {
            return;
        };
        let cmd = match agent_list_command() {
            Ok(cmd) => cmd,
            Err(e) => {
                tracing::error!(error = %e, "agent.list ask not encoded (agent_list_command)");
                return;
            }
        };
        let peer = peer.clone();
        match start_now(async move { peer.request_in(generation, cmd, None).await }) {
            Ok(answer) => apply_agent_list(answer, ask, self.names.as_ref(), generation),
            Err(reply) => {
                let (driver, daemons) = (self.cmd_tx.clone(), self.daemons);
                tokio::spawn(async move {
                    let answer = reply.await;
                    // Back through the actor, so an answer of a daemon that was left in the meantime is not applied.
                    if let Some(driver) = driver.upgrade() {
                        let _ = driver.send(DriverCmd::Roster {
                            ask,
                            generation,
                            daemons,
                            answer,
                        });
                    }
                });
            }
        }
    }

    /// The answer to an `agent.list` ask sent while [`Self::daemons`] was `daemons`.
    fn roster(
        &self,
        ask: u64,
        generation: Generation,
        daemons: u64,
        answer: Result<ShellIn, RequestError>,
    ) {
        if daemons == self.daemons {
            apply_agent_list(answer, ask, self.names.as_ref(), generation);
        }
    }

    /// One output frame of connection `generation` to the windows that show its agent (`frame_relay`).
    fn relay_output(&mut self, generation: Generation, bytes: &[u8]) {
        let now = self.clock.now();
        let relayed = relay_binary_frame(
            bytes,
            &mut self.flight,
            &mut self.subs,
            &self.router,
            &mut self.unknown_tags,
            now,
            &mut into_batch(&mut self.output, &self.windows, now),
        );
        if relayed == FrameRelay::Disconnect {
            self.drop_connection(generation, DisconnectCause::ReadFailed);
        }
    }

    /// Fails every replay that made no progress within [`REPLAY_DEADLINE`]: one failure marker each, the slot kept (why = `ReplayFlightSet::check_deadlines`).
    fn sweep_replay_deadlines(&mut self) {
        let now = self.clock.now();
        for (agent_id, marker) in self.flight.check_deadlines(now) {
            tracing::warn!(
                peer = %self.key.peer_id(),
                %agent_id,
                gen = marker.generation,
                "a replay made no progress before its deadline — failure marker sent; its Subscribe slot stays taken \
                 until a late answer or the connection ends"
            );
            // Best effort — a failure has no Ack to take the epoch from; the view does not fence failure markers.
            let epoch = known_epoch(&self.subs, agent_id).unwrap_or(0);
            let frame = encode_marker_frame(agent_id, epoch, marker);
            into_batch(&mut self.output, &self.windows, now)(
                &self.router.targets(agent_id),
                &frame,
            );
        }
    }

    /// Sends every output frame and marker that still waits. ★The head of each path to the page or to a caller that is not a frame★ (module doc) — an event sent first makes a view stop listening before the last output of its agent.
    fn flush_output(&mut self) {
        self.output.flush(&mut to_channel(&self.windows));
    }

    fn apply(&mut self, out: Vec<Routed>) {
        for routed in out {
            if !matches!(routed, Routed::Output { .. }) {
                self.flush_output();
            }
            match routed {
                Routed::Status(status) => {
                    self.status_tx.send_replace(status.clone());
                    self.events.connection_status(&status);
                }
                Routed::Broadcast { generation, event } => {
                    relay_broadcast(
                        &self.peer_cache,
                        self.open,
                        self.events.as_ref(),
                        self.names.as_ref(),
                        generation,
                        &event,
                    );
                    // A profile list follows every roster change (created · renamed · deleted agent), which changes what `agent.list` answers.
                    if matches!(event, AgentEvent::ProfileListUpdated { .. })
                        && self.open == Some(generation)
                    {
                        if let Some(peer) = self.registry.get(self.key.peer_id()) {
                            self.ask_agent_names(&peer, generation, false);
                        }
                    }
                }
                // Notices stay log-only — bands come from `Routed::Status`; routing already logged the refusal.
                Routed::Notice(notice) => {
                    tracing::debug!(peer = %self.key.peer_id(), ?notice, "daemon link notice")
                }
                Routed::NextTry(next) => self.ask_again(next),
                Routed::LinkUp { generation } => self.on_link_up(generation),
                // The per-connection reset: flights cleared without markers (the frontend re-requests on its
                //   `connected` edge), unknown tags warned again on the next connection, the usage state forgets the
                //   socket. Publishing `None` always wakes callers waiting for an opened connection, so they see the
                //   loss now.
                Routed::LinkDown { generation } => {
                    self.open = None;
                    self.flight.on_disconnect();
                    self.unknown_tags = UnknownTagLog::default();
                    if self.dropping == Some(generation) {
                        self.dropping = None;
                    }
                    self.usage.lock().on_socket_lost(generation.0);
                    self.peer_cache.link_down(generation);
                    self.close_gate();
                }
                // ★A daemon command request on a connection being dropped is skipped too — not run, not answered★. The
                //   daemon does not fail it when the link closes: its delivery table reaps only
                //   the round trips the closing connection started (`command_delivery.rs` `drop_origin` doc), so the
                //   round trip ends at its delivery deadline as `TIMEOUT` (`CommandDeliveries::expire`). Running it
                //   here would apply its side effects with an outcome that can never reach the daemon — the drop is
                //   queued ahead of it and the connection is gone after.
                Routed::ToDriver { generation, .. } if self.is_dropping(generation, "event") => {}
                // ★Likewise a daemon command request in a closed link's tail★ (`close` leaves the old handle routed
                //   until its `LinkDown`): its outcome can never reach the daemon — the peer is removed — so running it
                //   would apply side effects for nothing; the daemon ends the round trip at its delivery deadline as
                //   `TIMEOUT`, as above.
                Routed::ToDriver {
                    generation,
                    event: AgentEvent::CommandRequest { .. },
                } if self.current.is_none() => tracing::debug!(
                    peer = %self.key.peer_id(),
                    generation = generation.0,
                    "a daemon command request of a closed link — not run"
                ),
                Routed::ToDriver { generation, event } => self.on_driver_event(generation, event),
                Routed::Output { generation, .. } if self.is_dropping(generation, "output") => {}
                Routed::Output { generation, bytes } => self.relay_output(generation, &bytes),
            }
        }
    }
}

/// A timer of the driver's loop and the deadline it is armed for.
type DeadlineTimer = Option<(std::time::Instant, BoxFuture<'static, ()>)>;

/// Arms `timer` for `deadline`, again when it moved; `None` disarms it.
fn rearm(timer: &mut DeadlineTimer, deadline: Option<std::time::Instant>, clock: &dyn Clock) {
    match deadline {
        None => *timer = None,
        Some(at) if timer.as_ref().is_some_and(|(armed, _)| *armed == at) => {}
        Some(at) => {
            let left = at.saturating_duration_since(clock.now());
            *timer = Some((at, clock.sleep(left)));
        }
    }
}

/// Where the frames of an agent go: the batch, which sends through [`to_channel`].
fn into_batch<'a>(
    output: &'a mut OutputBatch,
    windows: &'a WindowChannelRegistry,
    now: std::time::Instant,
) -> impl FnMut(&[WindowLabel], &[u8]) + 'a {
    move |labels, frame| output.push(labels, frame, now, &mut to_channel(windows))
}

/// Where a message of the batch goes: the output Channel its window has now.
fn to_channel(windows: &WindowChannelRegistry) -> impl FnMut(&WindowLabel, &[u8]) + '_ {
    move |label, message| send_to_windows(windows, std::slice::from_ref(label), message)
}

/// Whether connection `bound` of `peer` is opened for a caller that read close epoch `closes`; `false` while the actor
/// has not opened it yet. `Err`: the peer was closed, or a close came after the connection was opened
/// ([`NOT_CONNECTED`]), or connection `bound` is no longer the live one
/// ([`UNSENT_ON_DISCONNECT`]).
fn opened_now(
    peer: &Peer<ShellWire>,
    bound: Generation,
    closes: u64,
    gate: &Mutex<Gate>,
) -> Result<bool, String> {
    match peer.peer_state() {
        PeerState::Closed => return Err(NOT_CONNECTED.to_owned()),
        state if !state.is_live() => return Err(UNSENT_ON_DISCONNECT.to_owned()),
        _ if peer.generation() != bound => return Err(UNSENT_ON_DISCONNECT.to_owned()),
        _ => {}
    }
    let opened = lock_gate(gate).opened;
    match opened {
        Some(opened) if opened.generation == bound && opened.closes < closes => {
            Err(NOT_CONNECTED.to_owned())
        }
        Some(opened) => Ok(opened.generation == bound),
        None => Ok(false),
    }
}

/// What became of a fire-and-forget at the caller.
enum FireOutcome {
    Written(Result<(), engram_dashboard_transport::SendError>),
    Pending,
    Closed,
    Full,
}

/// Queues the user's language on connection `generation` — no answer is awaited; a failure is only logged (the next connection sends it
///   again).
fn write_ui_language(
    peer: &Peer<ShellWire>,
    generation: Generation,
    code: &str,
    why: &'static str,
) {
    let cmd = AgentCommand::SetUiLanguage {
        language: code.to_owned(),
    };
    if let Err(e) = peer.notify_in(generation, cmd) {
        tracing::debug!(
            peer = %peer.id(),
            generation = generation.0,
            why,
            error = %e,
            "the UI language was not queued"
        );
    }
}

/// Relays one frontend broadcast of connection `generation`. A peer state and the other PCs' agent rows are relayed only from the `open`
///   connection and are cached before they are emitted, so a page's read of the cache is never older than a copy it already saw
///   (`super::peer_cache`, ADR-0468, ADR-0550); one from any other connection is dropped — its connection is ending, and the next one
///   starts from a push of its own.
pub(crate) fn relay_broadcast(
    cache: &PeerStateCache,
    open: Option<Generation>,
    events: &dyn DaemonEvents,
    names: &dyn super::AgentNamesSink,
    generation: Generation,
    event: &AgentEvent,
) {
    if matches!(
        event,
        AgentEvent::PeerStateUpdated { .. } | AgentEvent::PeerAgentsUpdated { .. }
    ) && open != Some(generation)
    {
        tracing::debug!(
            generation = generation.0,
            "peer state or agent rows from a connection that is not the open one — not relayed"
        );
        return;
    }
    match event {
        AgentEvent::PeerStateUpdated { state } => cache.relayed(open, generation, state),
        AgentEvent::PeerAgentsUpdated { agents } => cache.relayed_agents(open, generation, agents),
        _ => {}
    }
    emit_broadcast(events, names, event);
}

/// Queues the peer want on connection `generation` — no answer is awaited; a failure is only logged (the next connection sends it again).
fn write_peer_want(
    peer: &Peer<ShellWire>,
    generation: Generation,
    want: PeerWant,
    why: &'static str,
) {
    let cmd = AgentCommand::PeerSubscribe {
        subscribed: want.subscribed,
        agents: want.agents,
    };
    if let Err(e) = peer.notify_in(generation, cmd) {
        tracing::debug!(
            peer = %peer.id(),
            generation = generation.0,
            why,
            error = %e,
            "the peer subscription was not queued"
        );
    }
}

fn usage_subscribe(vendors: BTreeSet<AgentBackendKind>) -> AgentCommand {
    AgentCommand::UsageSubscribe {
        vendors: vendors.into_iter().collect(),
    }
}

/// Queues the usage subscribe on connection `generation`. ★A failure does not drop the connection★ — unlike a replay
/// `Subscribe` no slot waits on it, and a connection that ended sends the whole interest again on its successor.
fn write_usage_subscribe(
    peer: &Peer<ShellWire>,
    generation: Generation,
    vendors: BTreeSet<AgentBackendKind>,
    why: &'static str,
) {
    if let Err(e) = peer.notify_in(generation, usage_subscribe(vendors)) {
        tracing::debug!(
            peer = %peer.id(),
            generation = generation.0,
            why,
            error = %e,
            "a usage subscribe was not queued"
        );
    }
}

/// Polls `future` once on this task, so what it does before its first wait happens in this step (a request is queued
/// on the peer); the rest is handed back to run elsewhere. Polled with a no-op waker: the next poll, on the task that
/// takes it, registers that task's waker.
fn start_now<F: Future>(future: F) -> Result<F::Output, Pin<Box<F>>> {
    let mut future = Box::pin(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => Ok(output),
        Poll::Pending => Err(future),
    }
}

/// The daemon's `agent.list` as a bus command.
fn agent_list_command() -> Result<AgentCommand, serde_json::Error> {
    protocol_state::daemon_command("agent.list", serde_json::json!({}))
}

/// Hands the rows of an `agent.list` answer to the names port; an answer that does not read as a roster is logged and dropped —
/// the ledger keeps what it had and the next ask reads again.
fn apply_agent_list(
    answer: Result<ShellIn, RequestError>,
    ask: u64,
    names: &dyn AgentNamesSink,
    generation: Generation,
) {
    match answer {
        // A link drop on a normal reconnect — the next connection asks again.
        Err(RequestError::Disconnected { sent, .. }) => tracing::debug!(
            generation = generation.0,
            ask,
            sent,
            "agent.list ask lost to a link drop; next connection asks again"
        ),
        answer => match agent_list_names(answer) {
            Ok(rows) => names.roster(ask, &rows),
            Err(e) => tracing::warn!(
                generation = generation.0,
                ask,
                error = %e,
                "agent.list answer not applied; agent names unchanged (agent_list_names)"
            ),
        },
    }
}

/// The (agent id, name) rows of an `agent.list` answer.
// Reads only `agents[].id` and `agents[].name`; the producer is `verb_list` (`crates/engram-dashboard-agent/src/commands/roster_queries.rs`,
//   row `AgentRow`). The shell does not depend on that crate, so a field renamed there compiles and every answer is dropped here (logged).
pub(crate) fn agent_list_names(
    answer: Result<ShellIn, RequestError>,
) -> Result<Vec<(String, String)>, String> {
    #[derive(serde::Deserialize)]
    struct Answer {
        agents: Vec<Row>,
    }
    #[derive(serde::Deserialize)]
    struct Row {
        id: String,
        name: String,
    }
    let raw = match answer {
        Ok(ShellIn::Event(AgentEvent::CommandReply { reply })) => reply,
        Ok(ShellIn::Event(AgentEvent::Error { message, .. })) => {
            return Err(format!("daemon error: {}", mask_reason(&message)))
        }
        Ok(ShellIn::Event(_)) => return Err("an event that is not a command reply".to_owned()),
        Ok(ShellIn::Output(_)) => return Err("an output frame".to_owned()),
        Err(e) => return Err(request_error_text(&e)),
    };
    let reply = protocol_state::reply_from_wire(&raw).map_err(|e| e.to_string())?;
    let value = reply
        .outcome
        .map_err(|e| format!("refused: {}", mask_reason(&e.to_string())))?;
    let answer: Answer = serde_json::from_value(value).map_err(|e| e.to_string())?;
    Ok(answer
        .agents
        .into_iter()
        .map(|row| (row.id, row.name))
        .collect())
}

/// Logs the registration's answer; a daemon refusal also goes to the refusal box (ADR-0281 — a local failure does not).
fn report_registration(
    answer: Result<ShellIn, RequestError>,
    names: usize,
    generation: Generation,
    refusals: &RefusalAlerts,
) {
    let generation = generation.0;
    match answer {
        // A daemon `Error` reply is the daemon's refusal (ADR-0281 — `protocol_state::classify_reply`).
        Ok(ShellIn::Event(AgentEvent::Error { message, .. })) => {
            tracing::warn!(
                names,
                generation,
                reason = %mask_reason(&message),
                "the daemon refused the shell's command registration — its commands stay off the daemon roster \
                 until the next connection"
            );
            refusals.surface(RefusalSite::Register, &message);
        }
        Ok(ShellIn::Event(_)) => {
            tracing::info!(names, generation, "shell commands registered with the daemon")
        }
        // `ShellWire::reply_tag` never tags an output frame.
        Ok(ShellIn::Output(bytes)) => tracing::warn!(
            names,
            generation,
            bytes = bytes.len(),
            "an output frame answered the shell's command registration"
        ),
        Err(RequestError::TimedOut { after }) => tracing::warn!(
            names,
            generation,
            after_secs = after.as_secs(),
            "the daemon did not answer the shell's command registration within the request timeout — its commands \
             may be off the daemon roster until the next connection"
        ),
        Err(RequestError::Disconnected { sent: false, .. }) => tracing::debug!(
            names,
            generation,
            "the shell's command registration was not sent — its connection already ended; a next connection, if \
             any, registers again"
        ),
        Err(e) => tracing::warn!(
            names,
            generation,
            error = %request_error_text(&e),
            "the shell's command registration failed — its commands stay off the daemon roster until the next \
             connection"
        ),
    }
}

fn event_kind(event: &AgentEvent) -> &'static str {
    match event {
        AgentEvent::SubscribeAck { .. } => "SubscribeAck",
        AgentEvent::ReplayComplete { .. } => "ReplayComplete",
        AgentEvent::SubscribeFailed { .. } => "SubscribeFailed",
        AgentEvent::CommandRequest { .. } => "CommandRequest",
        AgentEvent::CommandReply { .. } => "CommandReply",
        AgentEvent::UsageLimitsUpdated { .. } => "UsageLimitsUpdated",
        _ => "other",
    }
}

#[cfg(test)]
mod tests;
