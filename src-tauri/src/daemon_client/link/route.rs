//! What one daemon's inbox items become for the shell (TRD S21 trd-3 §3-3 · §6-2 U2): key filter, connection-state edges, notice values, and the split between the frontend and the driver.
//!
//! Owned by the driver actor: [`RouteState`] is `&mut`, never behind a lock, and [`emit_broadcast`] takes no routing state, so no routing lock is held while a port runs (the real `AgentNamesSink` takes the layout lock). The driver task never awaits anything that waits on an inbox (transport invariant 1, transitively) — `Peer::request`, a `Peer::close_after_flush` future, `Registry::close_all`: when the driver lags the pump waits on it, the inbox fills and the transport stops reading that daemon, so the reply (or end) those waits need could not arrive. Run them on another task.
//! This is the only place the link's connection state and lifecycle are logged (the transport logs nothing). Lifecycle and refusal logging never carries the daemon's text and no daemon text reaches the UI from here; the one exception is `emit_broadcast`, which warn-logs a daemon `Error` broadcast's message.
//!
//! ## Key filter — every item of a key (§3-3, three rules)
//! 1. Handle — an item from a handle that is not the key's current one is dropped (the old supervisor's tail after a re-add).
//! 2. Generation — an item carrying a connection generation (messages · `Connected` · `Disconnected` · `Closed` · `DecodeFailed`) older than the newest `Connected` this handle's inbox delivered is dropped. The watermark is what this inbox showed, never `Peer::generation()` — the live counter runs ahead of a lagging inbox and would drop in-order messages, including the read-ahead queued just before `Disconnected`.
//! 3. Generation-less lifecycle events (`ConnectFailed` · `Rejected` · `GaveUp`) of the current handle always pass, also for a handle that never connected.
//! Dropped items are logged only.
//!
//! ## Connection failures
//! A handle that has not connected shows its first failed attempt as `Down` at once — no `Reconnecting` phase on a first connect (TRD revision 9 ①); the transport retries in the background and a later `Connected` is an edge. Failed attempts are logged throttled (`FailureLog` — ADR-0346 decision 5): retries never run out, so a line per attempt would repeat as long as the daemon is away. A refusal that the runner's rule asks again goes through the same log.
//!
//! ## Bands (TRD S21 trd-3-2-u5 §4 · R7)
//! The shown status is `(state, band, cause)`, emitted when any changes; `cause` = the last failed start's cause (ADR-0442), cleared by a new start attempt, by a link that connects and by a refusal (band ② or ① `refused` — the band is the signal there, and a later plain ① must not bring the old cause back); a start failure that comes while a handle's answer is a refusal is not kept, for the same reason, nor one of a start that began before a stop's re-add (the handle it failed against is gone). The band comes from the current handle's last answer: `Connected` · `Disconnected` → none; `ConnectFailed` → ① (for a handle that connected before, the first failed reconnect: ① appears while `state` stays `reconnecting`, D1); `Rejected` → ② when the handle's dial refused the daemon's version ([`RefusalSlot`]), the account band when it refused the listener's OS account (ADR-0395), the no-PC band when there is no PC to dial, else the band the runner's rule gives that refusal (`super::after_refusal`; on a PC ① `refused`); an explicit frontend close ([`RouteState::close`]) → none for the rest of that handle. Two holds on top: a never-connected handle shows none while a cold boot's start has not answered (R20); a re-add keeps the shown band until the new handle's first answer. A daemon stop holds nothing.
//! The volume band (ADR-0399) is no handle's answer: an ensure attempt refused before a spawn ([`RouteState::set_start_refusal`]) holds it on the key — over every handle answer except an explicit close, across re-adds and the background retries' `ConnectFailed`, and through the boot hold (it is the start's own answer) — until a later ensure attempt's answer, a `Connected` or a `Rejected` replaces it or an explicit close drops it. One ordering rule decides between start answers: the latest-started attempt wins — each answer carries the place its attempt took in the client's start-attempt order when it began, a close takes a place too, and an answer older than the newest answer or close applied is ignored. Cleared before any handle answer, it leaves ① as that route's answer (held by the boot hold like any answer), never the old volume band. A refusal while the connection is open is ignored. A key with no handle yet gets a handle-less route to show it.
//!
//! ## Replies skip this path (§3-3 B2)
//! A reply wakes its `request` inside the transport and never reaches the inbox, so it can resolve before events the daemon sent ahead of it are routed (pinned by a test below; caller survey in the TRD §6-2 U2 C note).
// ADR-0310 · ADR-0342 · ADR-0346 · ADR-0554

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_command::CommandReply as BusReply;
use engram_dashboard_protocol::{AgentCommand, AgentEvent};
use engram_dashboard_transport::{
    Arrival, Clock, CloseCode, ConnectFailure, GaveUpReason, Generation, Incoming, LinkRefusal,
    Peer, TransportEvent,
};

use engram_dashboard_protocol::PROTOCOL_VERSION;

use super::account::{AccountRefusal, LISTENER_GONE};
use super::after_refusal::{AfterRefusal, NextTry, RefusalRule, StopAtOnce};
use super::dialer::{
    RefusalSlot, VersionRefusal, BUSY_UNKNOWN, NOT_REGISTERED, NO_RECORD, NO_TOKEN, READ_FAILED,
    UNUSABLE,
};
use super::wire::{ShellIn, ShellWire};
use super::{DaemonKey, HandleToken};
use crate::daemon_client::events::DaemonEvents;
use crate::daemon_client::protocol_state;
use crate::daemon_client::{
    AgentNamesSink, Band, ConnectionState, ConnectionStatus, VolumeRefusal,
};

/// One routed result, in the order the driver applies them.
#[cfg_attr(test, derive(Debug))]
pub enum Routed {
    /// Connection `generation` of the current handle is live — the driver opens its per-connection state.
    LinkUp { generation: Generation },
    /// Connection `generation` ended — the driver drops its per-connection state (replay flights, usage socket). Exactly one per `LinkUp`, also when a re-add ([`RouteState::adopt`]) or an abnormal inbox end ([`route_end`]) ends it.
    LinkDown { generation: Generation },
    /// A status for the frontend and the status watch, emitted only when the shown `(state, band, cause)` changes. Routing is the only emitter of the link's connection status — a driver also emitting (e.g. `Down` from its own `close()`) would double the edges; a close shows `Down` through the `Closed` it produces.
    Status(ConnectionStatus),
    /// A connection-failure notice — log-only: the driver debug-logs it; the UI band comes from [`Routed::Status`].
    Notice(LinkNotice),
    /// The daemon refused the current handle and the runner's rule asks again — the driver dials then. Not given for [`NextTry::Never`].
    NextTry(NextTry),
    /// An event for the frontend from connection `generation` — the driver hands it to [`emit_broadcast`].
    Broadcast {
        generation: Generation,
        event: AgentEvent,
    },
    /// An event the driver handles itself (replay · daemon requests · broken replies · usage).
    ToDriver {
        generation: Generation,
        event: AgentEvent,
    },
    /// A binary output frame for the output relay, undecoded.
    Output {
        generation: Generation,
        bytes: Vec<u8>,
    },
}

/// A connection-failure notice. Log-only — no UI reads it; the band comes from [`Routed::Status`] (ADR-0342).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkNotice {
    /// The daemon refused and the transport asks no more — `GaveUp(Rejected)` follows; for a refusal that is not terminal the driver removes the peer as well (`Closed` comes last). Log-only: UI text comes from the band and [`refusal_message`] (needs the handle's refusal slot: token vs version) — never the daemon's own text (ADR-0342).
    Refused { code: CloseCode },
    /// The reconnect budget ran out (`GaveUp(BudgetExhausted)`); `last` = cause of the last failed attempt since the handle's last `Connected` (`None` = none failed). The shell's driver never reaches it (it retries network failures without limit, ADR-0346); only a registry built with a finite budget produces it.
    BudgetExhausted { last: Option<FailureCause> },
}

/// Why one connection attempt failed — the daemon's text is not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureCause {
    Unreachable,
    Refused { code: CloseCode },
}

impl FailureCause {
    fn of(failure: &ConnectFailure) -> Self {
        match failure {
            ConnectFailure::Unreachable(_) => FailureCause::Unreachable,
            ConnectFailure::Rejected { code, .. } => FailureCause::Refused { code: *code },
        }
    }
}

/// What the failure log tells apart — [`FailureCause`] with the kind of an unreachable daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    Unreachable(UnreachableClass),
    Refused { code: CloseCode },
}

impl FailureKind {
    fn of(failure: &ConnectFailure) -> Self {
        match failure {
            ConnectFailure::Unreachable(e) => {
                FailureKind::Unreachable(UnreachableClass::of(&e.message))
            }
            ConnectFailure::Rejected { code, .. } => FailureKind::Refused { code: *code },
        }
    }
}

/// Why a daemon could not be reached, as far as a stable log key goes. Read from the failure text and used only to throttle the log — a class is never a decision, and unknown text is `Other`. Not the raw text: ports and OS detail change per attempt and would defeat the throttle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnreachableClass {
    /// No `daemon.json` (`link::dialer`).
    NoRecord,
    /// A `daemon.json` that cannot be used — broken · dead pid · access denied (`link::dialer`).
    RecordUnusable,
    /// The record is held by another process and no address is known (`link::dialer`).
    RecordBusy,
    /// This account's token file could not be read (`link::dialer`).
    TokenUnreadable,
    /// The listener went away during its account check (`link::account`).
    ListenerGone,
    /// The registration or its endpoint read is gone (`link::dialer`).
    Registration,
    /// The dial or the handshake ran out of time (the transport's texts).
    TimedOut,
    /// The daemon closed the link during the handshake (the transport's text).
    ClosedInHandshake,
    /// The ws dial itself failed — refused, reset, … (the transport's ws dialer).
    Dial,
    Other,
}

impl UnreachableClass {
    fn of(text: &str) -> Self {
        let starts = |prefix: &str| text.starts_with(prefix);
        if starts(NO_RECORD) {
            UnreachableClass::NoRecord
        } else if starts(UNUSABLE) {
            UnreachableClass::RecordUnusable
        } else if starts(BUSY_UNKNOWN) {
            UnreachableClass::RecordBusy
        } else if starts(NO_TOKEN) {
            UnreachableClass::TokenUnreadable
        } else if starts(LISTENER_GONE) {
            UnreachableClass::ListenerGone
        } else if starts(NOT_REGISTERED) || starts(READ_FAILED) {
            UnreachableClass::Registration
        } else if matches!(
            text,
            "connect timed out" | "handshake timed out" | "handshake write timed out"
        ) {
            UnreachableClass::TimedOut
        } else if text == "peer closed during handshake" {
            UnreachableClass::ClosedInHandshake
        } else if starts("ws connect ") {
            UnreachableClass::Dial
        } else {
            UnreachableClass::Other
        }
    }
}

/// The text for a version refusal — the dial refused the daemon's protocol version (`link::dialer`).
pub const VERSION_REFUSED: &str = "the running daemon's version differs from this app's";
/// The text for any other 4001 refusal (TRD S21 trd-3-2-u5 U2): the daemon refused this app's handshake — a token
/// refusal as far as the shell can tell (it never reads the daemon's text — `ShellHandshake`).
pub const AUTH_REFUSED: &str = "the daemon refused this app's authentication";

/// The fixed local text for a refusal with `code` — the one place a refusal becomes UI text (ADR-0342). `version` = the handle's dial refused the daemon's version ([`RefusalSlot`] holds a record), decided from what the shell did, never the daemon's text (TRD S21 trd-3-2-u5 §4-3). Otherwise 4001 is the handshake refusal and reads as the token text; 3-3 U7's identity refusal will close with 4001 too.
pub fn refusal_message(code: CloseCode, version: bool) -> &'static str {
    match code {
        _ if version => VERSION_REFUSED,
        CloseCode::HANDSHAKE_REJECTED => AUTH_REFUSED,
        CloseCode::NOT_ADDED => "this device is not on the PC's list",
        CloseCode::ACCESS_OFF => "the PC does not let phones connect now",
        CloseCode::VERSION_MISMATCH => VERSION_REFUSED,
        _ => "the daemon refused the connection",
    }
}

/// Whether a stop applies to band ②'s daemon (TRD S21 trd-3-2-u5 §4-2; no frontend reads it since ADR-0356): the daemon is older than this app and did not start after this app's process (one that did is an old exe run by hand — `stale_exe`). `own_start` = this process's creation time; `None` (OS gives none) → `false`. A record without start time (0) is not stale.
pub fn can_stop(refusal: &VersionRefusal, own_start: Option<u64>) -> bool {
    let Some(own_start) = own_start else {
        return false;
    };
    let stale_exe = refusal.start_time != 0 && refusal.start_time > own_start;
    refusal.daemon < PROTOCOL_VERSION && !stale_exe
}

/// The routing state of every key — see the module doc. `clock` times the failure log only — pass the registry's.
pub struct RouteState {
    keys: HashMap<DaemonKey, KeyRoute>,
    clock: Arc<dyn Clock>,
    rule: Arc<dyn RefusalRule>,
    view: BandView,
    /// Per key, the start-attempt order of the newest start answer or close taken (ADR-0399) — a refusal ignored because the link is
    ///   open is recorded too. Kept even with no route, so a close before any handle still orders the answers after it.
    start_order: HashMap<DaemonKey, u64>,
}

/// What a status depends on besides the handle's own answers.
struct BandView {
    /// TRD R20 — the launch start has not answered yet (ADR-0442).
    boot_pending: bool,
    /// This app process's creation time ([`can_stop`]).
    own_start: Option<u64>,
    /// The cause of the last failed start — every status carries it (ADR-0442).
    start_cause: Option<String>,
    /// Stop re-adds routed so far ([`RouteState::stop_re_added`]).
    stop_re_adds: u64,
    /// `stop_re_adds` when the last start began.
    start_began_at: u64,
}

impl RouteState {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            keys: HashMap::new(),
            clock,
            rule: Arc::new(StopAtOnce),
            view: BandView {
                boot_pending: false,
                own_start: engram_dashboard_platform::process::current_process_start_time(),
                start_cause: None,
                stop_re_adds: 0,
                start_began_at: 0,
            },
            start_order: HashMap::new(),
        }
    }

    /// With the runner's rule for refusals instead of [`StopAtOnce`].
    pub fn with_refusal_rule(mut self, rule: Arc<dyn RefusalRule>) -> Self {
        self.rule = rule;
        self
    }

    /// Whether the runner's rule gives up at `refusal`.
    pub fn stops_at(&self, refusal: Option<LinkRefusal>) -> bool {
        self.rule.after(refusal, Duration::ZERO).next == NextTry::Never
    }

    /// Whether a start answer or close at `order` is no older than what `key` reflects; records it when it is.
    fn start_order_takes(&mut self, key: &DaemonKey, order: u64) -> bool {
        let reflected = self.start_order.entry(key.clone()).or_insert(0);
        if order < *reflected {
            return false;
        }
        *reflected = order;
        true
    }

    /// [`can_stop`] measured against `own_start` instead of this process's creation time.
    #[cfg(test)]
    pub fn with_own_start(mut self, own_start: Option<u64>) -> Self {
        self.view.own_start = own_start;
        self
    }

    /// `token` is now the key's current handle (one `Registry::add`): every later item of an earlier handle of the key is dropped, and the handle's generation watermark and failure memory start over. How long the daemon has been refusing goes on: a new handle asks the same daemon the same thing ([`RouteState::ask_anew`] ends it). `refusal` = the slot of the handle's dial registration (`LocalDaemonDialer::register`).
    /// Call in the same driver step as `Registry::add` and its `spawn_pump`, before any item of `token` is routed (an earlier item is dropped as foreign), and apply what it returns: the earlier handle's open connection ends here (`LinkDown` — its own `Disconnected` is now foreign and dropped; `Registry::add` closes the displaced supervisor only after the new one is in the roster), and a shown `Connected` turns `Reconnecting` so the new handle's `Connected` is an edge the frontend resyncs on. The shown band stays until the new handle's first answer.
    #[must_use]
    pub fn adopt(
        &mut self,
        key: DaemonKey,
        token: HandleToken,
        refusal: Arc<RefusalSlot>,
    ) -> Vec<Routed> {
        let mut out = Vec::new();
        let mut shown = None;
        let mut start_refusal = None;
        let mut refused_since = None;
        if let Some(old) = self.keys.remove(&key) {
            if old.token.is_some() {
                tracing::info!(peer = %key.peer_id(), "a new handle replaces the daemon link");
            } else {
                tracing::info!(peer = %key.peer_id(), "the daemon link's first handle takes over the shown start refusal");
            }
            if let Some(generation) = old.open {
                out.push(Routed::LinkDown { generation });
            }
            shown = old.shown;
            start_refusal = old.start_refusal;
            refused_since = old.refused_since;
            if let Some(status) = shown.as_mut() {
                if status.state == ConnectionState::Connected {
                    status.state = ConnectionState::Reconnecting;
                    out.push(Routed::Status(status.clone()));
                }
            }
        }
        self.keys.insert(
            key,
            KeyRoute {
                token: Some(token),
                refusal,
                start_refusal,
                seen: None,
                open: None,
                last_failure: None,
                failures: FailureLog::default(),
                refused_since,
                answer: Answer::None,
                closed_by_user: false,
                shown,
                closed: false,
            },
        );
        out
    }

    /// The answer of the ensure attempt at `order` in the start-attempt order about the data folder's drive (ADR-0399): `Some` = refused
    ///   before a spawn — `key` shows the volume band (module doc); `None` = the hold ends and the handle's own answer shows again (①
    ///   when it has none yet). The latest-started attempt wins: an answer older than the newest answer or close applied is ignored. A
    ///   key with no route yet gets a handle-less one showing `Down` with the band; with nothing held there is nothing to clear. A
    ///   refusal while the key's connection is open is ignored — a daemon is up, so it cannot describe the link.
    #[must_use]
    pub fn set_start_refusal(
        &mut self,
        key: &DaemonKey,
        order: u64,
        refusal: Option<VolumeRefusal>,
    ) -> Vec<Routed> {
        if !self.start_order_takes(key, order) {
            tracing::info!(
                peer = %key.peer_id(),
                ?refusal,
                "an answer of a start attempt older than a later attempt or close — ignored"
            );
            return Vec::new();
        }
        if refusal.is_some() && self.keys.get(key).is_some_and(|route| route.open.is_some()) {
            tracing::info!(
                peer = %key.peer_id(),
                ?refusal,
                "a start refusal came while the daemon link is open — not shown"
            );
            return Vec::new();
        }
        let route = match (self.keys.get_mut(key), refusal) {
            (Some(route), _) => route,
            (None, None) => return Vec::new(),
            (None, Some(_)) => self.keys.entry(key.clone()).or_insert(KeyRoute {
                token: None,
                refusal: Arc::default(),
                start_refusal: None,
                seen: None,
                open: None,
                last_failure: None,
                failures: FailureLog::default(),
                refused_since: None,
                answer: Answer::None,
                closed_by_user: false,
                shown: None,
                closed: false,
            }),
        };
        if route.start_refusal != refusal {
            match refusal {
                Some(refusal) => tracing::warn!(
                    peer = %key.peer_id(),
                    ?refusal,
                    "the daemon start was refused for the data folder's drive — showing the volume band"
                ),
                None => {
                    tracing::info!(peer = %key.peer_id(), "a new daemon start attempt cleared the volume band")
                }
            }
        }
        // ADR-0399: a cleared refusal on a route no handle has answered yet leaves ① as its answer — a band of its own, so the boot
        //   hold and its end derive it like any answer instead of falling back to what was shown.
        if refusal.is_none() && route.start_refusal.is_some() && route.answer == Answer::None {
            route.answered(Some(NOT_CONNECTED));
        }
        route.start_refusal = refusal;
        let state = route
            .shown
            .as_ref()
            .map_or(ConnectionState::Down, |s| s.state);
        route.show(state, &self.view).into_iter().collect()
    }

    /// Holds every band of a never-connected handle until [`Self::end_boot_start_hold`] (TRD R20). Call before any handle is added.
    pub fn hold_for_boot_start(&mut self) {
        self.view.boot_pending = true;
    }

    pub fn boot_start_held(&self) -> bool {
        self.view.boot_pending
    }

    /// Ends the boot hold and shows what each current handle's last answer calls for — a refusal routed while it held
    /// shows now. Nothing when no hold is on.
    #[must_use]
    pub fn end_boot_start_hold(&mut self) -> Vec<Routed> {
        if !self.view.boot_pending {
            return Vec::new();
        }
        self.view.boot_pending = false;
        self.refresh_all()
    }

    /// A start attempt began — the previous start's cause goes (ADR-0442).
    #[must_use]
    pub fn start_began(&mut self) -> Vec<Routed> {
        self.view.start_began_at = self.view.stop_re_adds;
        self.set_start_cause(None)
    }

    /// A start failed — its cause shows with every status until a new attempt begins, a link connects or a handle is refused. Not
    ///   kept while a handle's last answer is a refusal: that band shows no cause, and the plain ① of its re-add must not bring it.
    #[must_use]
    pub fn start_failed(&mut self, cause: String) -> Vec<Routed> {
        // ADR-0442
        if self.keys.values().any(KeyRoute::refused) {
            tracing::debug!("a start failure cause under a refusal band — not kept");
            return Vec::new();
        }
        // ADR-0442: the re-add replaced the handle whose answer (a refusal, say) the start failed against, and the new handle has no
        //   answer yet — a cause from before it would ride on the re-add's first plain ①.
        // ADR-0446 accepted limit: a tray Start that began before a stop's re-add (a tray Stop whose worker was still queued can land
        //   during it) loses its cause here and, with a window visible, opens no box; the cause is in the log.
        if self.view.start_began_at != self.view.stop_re_adds {
            tracing::debug!("a start failure from before a stop's re-add — not kept");
            return Vec::new();
        }
        self.set_start_cause(Some(cause))
    }

    /// A stop's re-add is about to be added: a start that began before it reports against the world before the stop, so its failure
    ///   is not kept.
    pub fn stop_re_added(&mut self) {
        self.view.stop_re_adds += 1;
    }

    fn set_start_cause(&mut self, cause: Option<String>) -> Vec<Routed> {
        if self.view.start_cause == cause {
            return Vec::new();
        }
        self.view.start_cause = cause;
        self.refresh_all()
    }

    /// Every current handle's shown status again, with the view of now — only what changed.
    fn refresh_all(&mut self) -> Vec<Routed> {
        let view = &self.view;
        self.keys
            .values_mut()
            .filter_map(|route| route.refresh(view))
            .collect()
    }

    /// An explicit frontend close of `key`'s link (`daemon_close`): its current handle shows no band from now on,
    /// whatever else of it is still routed. `order` = the close's place in the start-attempt order: a held start refusal is dropped and
    /// no attempt that began before the close shows one later (ADR-0399).
    #[must_use]
    pub fn close(&mut self, key: &DaemonKey, order: u64) -> Vec<Routed> {
        self.start_order_takes(key, order);
        let Some(route) = self.keys.get_mut(key) else {
            return Vec::new();
        };
        route.start_refusal = None;
        route.answer = Answer::Band(None);
        route.closed_by_user = true;
        route.refresh(&self.view).into_iter().collect()
    }

    /// `key` stands for another daemon from now on: whatever its handle still brings is dropped (rule ①), so nothing of the old daemon reaches the frontend after
    ///   this. The open connection ends and `Down` shows without a band.
    #[must_use]
    pub fn forget(&mut self, key: &DaemonKey) -> Vec<Routed> {
        let Some(old) = self.keys.remove(key) else {
            return Vec::new();
        };
        tracing::info!(peer = %key.peer_id(), "the daemon link is given up for another daemon");
        let mut out = Vec::new();
        if let Some(generation) = old.open {
            out.push(Routed::LinkDown { generation });
        }
        if old
            .shown
            .is_some_and(|shown| shown != ConnectionStatus::DOWN)
        {
            out.push(Routed::Status(ConnectionStatus::DOWN));
        }
        out
    }

    /// The same daemon is asked as if for the first time from now on: what its rule measures from the first refusal starts over.
    // ADR-0554
    pub fn ask_anew(&mut self, key: &DaemonKey) {
        if let Some(route) = self.keys.get_mut(key) {
            route.refused_since = None;
        }
    }

    /// The version refusal `token`'s dial recorded, when `token` is `key`'s current handle.
    pub fn version_refusal(&self, key: &DaemonKey, token: HandleToken) -> Option<VersionRefusal> {
        of_current_handle(self.keys.get(key), token).and_then(|route| route.refusal.get())
    }

    /// Whether `token`'s dial found no PC added, when `token` is `key`'s current handle.
    pub fn no_pc_added(&self, key: &DaemonKey, token: HandleToken) -> bool {
        of_current_handle(self.keys.get(key), token)
            .is_some_and(|route| route.refusal.no_pc_added())
    }

    /// The account refusal `token`'s dial recorded (ADR-0395), when `token` is `key`'s current handle.
    pub fn account_refusal(&self, key: &DaemonKey, token: HandleToken) -> Option<AccountRefusal> {
        of_current_handle(self.keys.get(key), token).and_then(|route| route.refusal.account())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    None,
    Band(Option<Band>),
}

const NOT_CONNECTED: Band = Band::NotConnected { refused: false };

struct KeyRoute {
    /// The key's current handle; `None` = none yet — a route made only to show a start refusal ([`RouteState::set_start_refusal`]).
    token: Option<HandleToken>,
    /// TRD §4-3
    refusal: Arc<RefusalSlot>,
    /// The last ensure attempt's refusal before a spawn (ADR-0399) — the key's, carried across re-adds; see the module doc.
    start_refusal: Option<VolumeRefusal>,
    /// The newest `Connected` generation this handle's inbox delivered (rule ②).
    seen: Option<Generation>,
    /// The connection given to the driver as `LinkUp` and not yet as `LinkDown`.
    open: Option<Generation>,
    last_failure: Option<FailureCause>,
    failures: FailureLog,
    /// What the daemon has been refusing with, and since when — carried across a re-add, cleared by a connection and by [`RouteState::ask_anew`].
    refused_since: Option<(CloseCode, Instant)>,
    answer: Answer,
    /// [`RouteState::close`] came — the answer stays "no band".
    closed_by_user: bool,
    /// What routing last emitted for the key (carried across a re-add); `None` = nothing yet.
    shown: Option<ConnectionStatus>,
    closed: bool,
}

/// Throttles the log of one handle's failed attempts (ADR-0346 decision 5): the first failure and every change of
/// cause get a line; while the same cause repeats, one summary line at most every [`FailureLog::SUMMARY_EVERY`], with
/// the count since the previous line. A `Connected` starts it over.
#[derive(Default)]
struct FailureLog {
    cause: Option<FailureKind>,
    /// Failures of `cause` since the last line.
    unlogged: u32,
    line_at: Option<Instant>,
}

/// What [`FailureLog::record`] says to log.
#[derive(Debug, PartialEq, Eq)]
enum FailureLine {
    /// The first failure, or another cause than the previous one. `unlogged` = failures of the previous cause that no
    /// line counted yet.
    New { unlogged: u32 },
    /// The same cause, [`FailureLog::SUMMARY_EVERY`] after the last line: `count` failures since that line.
    Repeated { count: u32 },
    /// The same cause, within [`FailureLog::SUMMARY_EVERY`] of the last line.
    Quiet,
}

impl FailureLog {
    const SUMMARY_EVERY: Duration = Duration::from_secs(60);

    fn record(&mut self, cause: FailureKind, now: Instant) -> FailureLine {
        if self.cause != Some(cause) {
            let unlogged = std::mem::take(&mut self.unlogged);
            self.cause = Some(cause);
            self.line_at = Some(now);
            return FailureLine::New { unlogged };
        }
        self.unlogged = self.unlogged.saturating_add(1);
        let due = self
            .line_at
            .is_none_or(|at| now.saturating_duration_since(at) >= Self::SUMMARY_EVERY);
        if !due {
            return FailureLine::Quiet;
        }
        self.line_at = Some(now);
        FailureLine::Repeated {
            count: std::mem::take(&mut self.unlogged),
        }
    }

    /// Starts over; returns the failures no line counted.
    fn reset(&mut self) -> u32 {
        std::mem::take(self).unlogged
    }
}

/// Routes one item of `key`'s handle `token` (the pump's tag). Returns nothing for a dropped or log-only item.
pub fn route(
    st: &mut RouteState,
    key: &DaemonKey,
    token: HandleToken,
    item: Incoming<ShellWire>,
) -> Vec<Routed> {
    let RouteState {
        keys,
        clock,
        view,
        rule,
        ..
    } = st;
    let Some(route) = of_current_handle(keys.get_mut(key), token) else {
        tracing::debug!(
            peer = %key.peer_id(),
            item = item_kind(&item),
            "dropped an item of a handle that is not the key's current one"
        );
        return Vec::new();
    };
    match item {
        Incoming::Message(arrival) => route.message(key, arrival),
        Incoming::Event(event) => route.event(key, event, clock.as_ref(), view, rule.as_ref()),
    }
}

/// Routes the end of `key`'s handle `token` inbox (the pump's `Routable::Ended`, after the last item). After `Closed` that is the clean end and routes nothing; without `Closed` the supervisor ended abnormally (transport invariant 5 — cleanup over its bound, a panic, runtime shutdown): the open connection ends (`LinkDown`) and `Down` shows with band ① — nothing retries that handle. The driver unregisters the handle's dial registration on every `Ended` (current or replaced handle), not only when this returns something (3-2 U3).
pub fn route_end(st: &mut RouteState, key: &DaemonKey, token: HandleToken) -> Vec<Routed> {
    let RouteState { keys, view, .. } = st;
    let Some(route) = of_current_handle(keys.get_mut(key), token) else {
        tracing::debug!(peer = %key.peer_id(), "the inbox of a replaced handle ended");
        return Vec::new();
    };
    if route.closed {
        tracing::debug!(peer = %key.peer_id(), "the daemon link inbox ended");
        return Vec::new();
    }
    tracing::warn!(
        peer = %key.peer_id(),
        open = ?route.open.map(|g| g.0),
        "the daemon link inbox ended without Closed — the transport supervisor stopped abnormally"
    );
    let mut out: Vec<Routed> = route.link_down().into_iter().collect();
    route.answered(Some(NOT_CONNECTED));
    out.extend(route.show(ConnectionState::Down, view));
    out
}

impl RouteState {
    /// `token` is `key`'s current handle and its connection is open as routed (`LinkUp` given, `LinkDown` not yet).
    pub fn is_open(&self, key: &DaemonKey, token: HandleToken) -> bool {
        of_current_handle(self.keys.get(key), token).is_some_and(|r| r.open.is_some())
    }
}

/// Rule ①: a key's route, kept only while `token` is that key's current handle.
fn of_current_handle<R: std::borrow::Borrow<KeyRoute>>(
    route: Option<R>,
    token: HandleToken,
) -> Option<R> {
    route.filter(|r| r.borrow().token == Some(token))
}

fn item_kind(item: &Incoming<ShellWire>) -> &'static str {
    match item {
        Incoming::Message(_) => "message",
        Incoming::Event(event) => event.kind(),
    }
}

impl KeyRoute {
    fn is_stale(&self, generation: Generation) -> bool {
        self.seen.is_some_and(|seen| generation < seen)
    }

    fn drop_stale(&self, key: &DaemonKey, what: &str, generation: Generation) -> Vec<Routed> {
        tracing::debug!(
            peer = %key.peer_id(),
            what,
            generation = generation.0,
            seen = ?self.seen.map(|g| g.0),
            "dropped an item of an older connection"
        );
        Vec::new()
    }

    /// The handle's last answer is a refusal — band ② or ① `refused`.
    fn refused(&self) -> bool {
        matches!(
            self.answer,
            Answer::Band(Some(
                Band::Version { .. } | Band::NotConnected { refused: true }
            ))
        )
    }

    /// Records the band the handle's last answer calls for — not after an explicit close.
    fn answered(&mut self, band: Option<Band>) {
        if !self.closed_by_user {
            self.answer = Answer::Band(band);
        }
    }

    /// The band to show now (module doc).
    fn band(&self, view: &BandView) -> Option<Band> {
        if let (Some(refusal), false) = (self.start_refusal, self.closed_by_user) {
            return Some(Band::Volume {
                unreadable: refusal == VolumeRefusal::Unreadable,
            });
        }
        let shown = self.shown.as_ref().and_then(|status| status.band);
        match self.answer {
            Answer::Band(_) if view.boot_pending && self.seen.is_none() => None,
            Answer::Band(band) => band,
            Answer::None => shown,
        }
    }

    fn show(&mut self, state: ConnectionState, view: &BandView) -> Option<Routed> {
        let status = ConnectionStatus {
            state,
            band: self.band(view),
            cause: view.start_cause.clone(),
        };
        if self.shown.as_ref() == Some(&status) {
            return None;
        }
        self.shown = Some(status.clone());
        Some(Routed::Status(status))
    }

    /// The shown state again, with the band and cause of now — nothing when nothing was shown yet or nothing changed.
    fn refresh(&mut self, view: &BandView) -> Option<Routed> {
        let state = self.shown.as_ref()?.state;
        self.show(state, view)
    }

    fn link_down(&mut self) -> Option<Routed> {
        self.open
            .take()
            .map(|generation| Routed::LinkDown { generation })
    }

    fn message(&mut self, key: &DaemonKey, arrival: Arrival<ShellWire>) -> Vec<Routed> {
        let generation = arrival.generation;
        if self.is_stale(generation) {
            return self.drop_stale(key, "message", generation);
        }
        vec![match arrival.msg {
            ShellIn::Output(bytes) => Routed::Output { generation, bytes },
            ShellIn::Event(event) if for_driver(&event) => Routed::ToDriver { generation, event },
            ShellIn::Event(event) => Routed::Broadcast { generation, event },
        }]
    }

    fn event(
        &mut self,
        key: &DaemonKey,
        event: TransportEvent<ShellWire>,
        clock: &dyn Clock,
        view: &mut BandView,
        rule: &dyn RefusalRule,
    ) -> Vec<Routed> {
        let peer = key.peer_id();
        let refusal = event.refusal();
        match event {
            TransportEvent::Connected { generation, .. } => {
                if self.is_stale(generation) {
                    return self.drop_stale(key, "Connected", generation);
                }
                // ADR-0442: a link that connects ends what a failed start reported.
                view.start_cause = None;
                let unlogged_failures = self.failures.reset();
                self.refused_since = None;
                tracing::info!(
                    %peer,
                    generation = generation.0,
                    unlogged_failures,
                    "daemon link connected"
                );
                self.seen = Some(generation);
                self.open = Some(generation);
                self.last_failure = None;
                self.start_refusal = None;
                self.answered(None);
                let mut out = vec![Routed::LinkUp { generation }];
                out.extend(self.show(ConnectionState::Connected, view));
                out
            }
            // Every loss of a live connection shows `Reconnecting`, our own included (`cause` `Explicit`): after `reconnect_now` a redial follows, after `close` the `Closed` that follows shows `Down` — the frontend acts only on reaching or leaving `connected` (`tauriTransport.ts` `applyConnectionState` · `eventBus.ts` resync), so the brief `reconnecting` before `down` changes nothing there.
            TransportEvent::Disconnected {
                generation, cause, ..
            } => {
                if self.is_stale(generation) {
                    return self.drop_stale(key, "Disconnected", generation);
                }
                tracing::info!(%peer, generation = generation.0, ?cause, "daemon link lost");
                let mut out: Vec<Routed> = self.link_down().into_iter().collect();
                // No band until a reconnect attempt fails (D1).
                self.answered(None);
                out.extend(self.show(ConnectionState::Reconnecting, view));
                out
            }
            // No state edge per attempt — only a handle that never connected shows its first failure as `Down`; every
            //   failure calls for band ① (module doc).
            TransportEvent::ConnectFailed {
                attempt,
                cause,
                retry_in,
                ..
            } => {
                let failure = FailureCause::of(&cause);
                let kind = FailureKind::of(&cause);
                // The failure's text can carry the daemon's words — kind and close code only.
                match self.failures.record(kind, clock.now()) {
                    FailureLine::New { unlogged } => tracing::warn!(
                        %peer,
                        attempt,
                        ?kind,
                        ?retry_in,
                        unlogged_before = unlogged,
                        "a daemon connection attempt failed"
                    ),
                    FailureLine::Repeated { count } => tracing::warn!(
                        %peer,
                        attempt,
                        ?kind,
                        ?retry_in,
                        count,
                        "daemon connection attempts keep failing with the same cause"
                    ),
                    FailureLine::Quiet => tracing::debug!(
                        %peer,
                        attempt,
                        ?kind,
                        ?retry_in,
                        "the daemon connection failed again with the same cause"
                    ),
                }
                self.last_failure = Some(failure);
                self.answered(Some(NOT_CONNECTED));
                if self.seen.is_none() {
                    self.show(ConnectionState::Down, view).into_iter().collect()
                } else {
                    self.refresh(view).into_iter().collect()
                }
            }
            // The band shows with the `Down` of the `GaveUp(Rejected)` that follows.
            TransportEvent::Rejected { code, reason, .. } => {
                // ADR-0442: a refusal ends what a failed start reported — ② or ① `refused` shows no cause, and the plain ① of a
                //   later handle (a stop's re-add) must not carry it.
                view.start_cause = None;
                let version = self.refusal.get();
                let account = self.refusal.account();
                let no_pc_added = self.refusal.no_pc_added();
                if no_pc_added {
                    tracing::info!(%peer, "no PC added; not dialing");
                } else {
                    // The daemon's text can echo what we sent (the Auth token) — its length only.
                    match self
                        .failures
                        .record(FailureKind::Refused { code }, clock.now())
                    {
                        FailureLine::New { .. } => tracing::warn!(
                            %peer,
                            code = code.0,
                            reason_bytes = reason.len(),
                            ?version,
                            ?account,
                            "the daemon refused the connection"
                        ),
                        FailureLine::Repeated { count } => tracing::warn!(
                            %peer,
                            code = code.0,
                            count,
                            "the daemon keeps refusing the connection"
                        ),
                        FailureLine::Quiet => tracing::debug!(
                            %peer,
                            code = code.0,
                            "the daemon refused the connection again"
                        ),
                    }
                }
                // ADR-0399: a daemon answered — its refusal replaces an earlier start refusal.
                self.start_refusal = None;
                let own = match (version, account) {
                    (Some(refusal), _) => Some(Band::Version {
                        can_stop: can_stop(&refusal, view.own_start),
                    }),
                    // ADR-0395: the shell refused the listener's OS account itself.
                    (None, Some(account)) => Some(Band::Account {
                        unverified: account == AccountRefusal::Unverified,
                    }),
                    (None, None) => no_pc_added.then_some(Band::NoPcAdded),
                };
                let AfterRefusal { band, next } = match own {
                    Some(band) => AfterRefusal {
                        band,
                        next: NextTry::Never,
                    },
                    None => {
                        let now = clock.now();
                        let since = match self.refused_since {
                            Some((same, since)) if same == code => since,
                            _ => now,
                        };
                        self.refused_since = Some((code, since));
                        rule.after(refusal, now.saturating_duration_since(since))
                    }
                };
                self.answered(Some(band));
                let mut out = vec![Routed::Notice(LinkNotice::Refused { code })];
                if next != NextTry::Never {
                    out.push(Routed::NextTry(next));
                }
                out
            }
            TransportEvent::GaveUp { reason, .. } => {
                // The line of the refusal before this one said it: a `Rejected`, or the `ConnectFailed` of one the transport would otherwise retry.
                if reason != GaveUpReason::Rejected {
                    tracing::warn!(%peer, ?reason, last = ?self.last_failure, "daemon link gave up — it stays down");
                }
                let mut out = Vec::new();
                if reason == GaveUpReason::BudgetExhausted {
                    out.push(Routed::Notice(LinkNotice::BudgetExhausted {
                        last: self.last_failure,
                    }));
                    self.answered(Some(NOT_CONNECTED));
                }
                out.extend(self.show(ConnectionState::Down, view));
                out
            }
            TransportEvent::Closed {
                generation, cause, ..
            } => {
                if self.is_stale(generation) {
                    return self.drop_stale(key, "Closed", generation);
                }
                tracing::info!(%peer, generation = generation.0, ?cause, "daemon link closed");
                self.closed = true;
                self.show(ConnectionState::Down, view).into_iter().collect()
            }
            TransportEvent::DecodeFailed {
                generation, reason, ..
            } => {
                if self.is_stale(generation) {
                    return self.drop_stale(key, "DecodeFailed", generation);
                }
                tracing::warn!(%peer, generation = generation.0, reason, "a daemon text frame did not decode — dropped");
                Vec::new()
            }
            // Log only, never a UI warning: the count mixes real loss with replies we bound to a connection that ended
            //   before they were written (`notify_in` after a reconnect — transport `Direction::Outbound`).
            TransportEvent::Dropped {
                direction, count, ..
            } => {
                tracing::info!(%peer, ?direction, count, "frames to the daemon were not written");
                Vec::new()
            }
            // The waiting caller already got the error.
            TransportEvent::RequestTimedOut { tag, after, .. } => {
                tracing::debug!(%peer, request_id = %tag.0, ?after, "a daemon request timed out");
                Vec::new()
            }
            TransportEvent::UnmatchedReply { tag, .. } => {
                tracing::debug!(%peer, request_id = %tag.0, "a daemon reply matched no waiting request — dropped");
                Vec::new()
            }
            TransportEvent::AmbiguousRole { .. } => {
                tracing::warn!(%peer, "the shell wire called one frame a reply and a stream fragment");
                Vec::new()
            }
            // The stream variants cannot occur (`ShellWire::StreamKey` is uninhabited); a variant the transport adds
            //   later lands here (`#[non_exhaustive]`).
            other => {
                tracing::debug!(%peer, kind = other.kind(), "an unrouted transport event");
                Vec::new()
            }
        }
    }
}

fn for_driver(event: &AgentEvent) -> bool {
    matches!(
        event,
        AgentEvent::SubscribeAck { .. }
            | AgentEvent::ReplayComplete { .. }
            | AgentEvent::SubscribeFailed { .. }
            | AgentEvent::CommandRequest { .. }
            | AgentEvent::CommandReply { .. }
            | AgentEvent::UsageLimitsUpdated { .. }
            | AgentEvent::RuntimeChanged { .. }
            | AgentEvent::TerminalListUpdated { .. }
    )
}

/// Sends the outcome of a daemon `CommandRequest` back on the connection the request arrived on (`generation` = that request's `Arrival.generation`). Never `notify`: after a reconnect the outcome would reach a connection that never sent the request (TRD §3-0 ③ · ADR-0195). An outcome that cannot go is logged and dropped; the daemon reclaims its slot by its own deadline.
// ADR-0272
pub fn send_command_outcome(peer: &Peer<ShellWire>, generation: Generation, reply: &BusReply) {
    let raw = match protocol_state::reply_to_wire(reply) {
        Ok(raw) => raw,
        Err(e) => {
            tracing::warn!(
                request_id = %reply.request_id,
                error = %e,
                "a command outcome did not fit the raw slot — dropped"
            );
            return;
        }
    };
    if let Err(e) = peer.notify_in(generation, AgentCommand::CommandOutcome { reply: raw }) {
        tracing::warn!(
            request_id = %reply.request_id,
            generation = generation.0,
            error = %e,
            "a command outcome was not sent — it goes only to the connection its request came on"
        );
    }
}

/// Hands one frontend event to the ports (T7c — a broadcast without `request_id` goes to every webview). Which variant reaches the frontend is decided here, not in the port: `events.rs` knows only what happened and which Tauri event name carries it, and the `Error` arm logs instead of emitting — moving it into the adapter would lose that trace in the no-op assembly. A variant that ends here without a frontend effect is named in the last arm. Names go after the frontend event with no lock held (TRD S26-window-chrome §4-3) — the real `AgentNamesSink` takes the layout lock and this function takes no state.
pub(crate) fn emit_broadcast(
    events: &dyn DaemonEvents,
    names: &dyn AgentNamesSink,
    ev: &AgentEvent,
) {
    match ev {
        AgentEvent::AgentListUpdated { agents } => {
            events.agent_list_updated(agents);
            names.agents(agents);
        }
        AgentEvent::StatusChanged {
            agent_id,
            status,
            epoch,
        } => {
            events.status_changed(agent_id, status, *epoch);
        }
        AgentEvent::RestoreResult { report } => {
            events.restore_result(report);
        }
        AgentEvent::ProfileListUpdated { profiles } => {
            events.profile_list_updated(profiles);
        }
        // Not the driver's: no replay flight ends with it, and only a view can ask for its next replay.
        // ADR-0563
        AgentEvent::OutputLost { agent_id } => {
            events.output_lost(agent_id);
        }
        // ADR-0426
        AgentEvent::LibraryChanged {} => {
            events.library_changed();
        }
        // ADR-0441
        AgentEvent::HarnessesChanged { revision } => {
            events.harnesses_changed(*revision);
        }
        // ADR-0394 · ADR-0468: the peer state — a 1:1 relay; the pages keep the last one (copies of one connection come in order).
        AgentEvent::PeerStateUpdated { state } => {
            events.peer_state_updated(state);
        }
        // ADR-0550: the other PCs' agent rows — the same relay; each is a whole snapshot.
        AgentEvent::PeerAgentsUpdated { agents } => {
            events.peer_agents_updated(agents);
        }
        // A failure outside every round trip — a reply-tagged `Error` never gets here (the reply path takes it first),
        //   so `request_id` is always `None`. Not emitted: no field says which view it belongs to.
        AgentEvent::Error {
            request_id: None,
            message,
            ..
        } => {
            tracing::warn!(%message, "daemon error event (outside a command round trip)");
        }
        // ★No `_ =>`★: a new event stops the build here until it is placed — a broadcast gets an arm above and a route test. What
        //   follows is dropped on purpose.
        // ADR-0426
        //
        // The driver's (`for_driver` sends them there, so they do not come here): one added here is added there and in
        //   `connection.rs` `on_driver_event` too, or it is lost.
        AgentEvent::SubscribeAck { .. }
        | AgentEvent::ReplayComplete { .. }
        | AgentEvent::SubscribeFailed { .. }
        | AgentEvent::CommandRequest { .. }
        | AgentEvent::CommandReply { .. }
        | AgentEvent::UsageLimitsUpdated { .. }
        | AgentEvent::RuntimeChanged { .. }
        | AgentEvent::TerminalListUpdated { .. }
        // The answer to one request (`protocol_state::event_reply_request_id`): the transport hands it to its caller, so it does not come
        //   here. With nobody waiting it is reported as unmatched, but a late one to a retired request goes without a trace (ADR-0181).
        | AgentEvent::Ack { .. }
        | AgentEvent::AgentList { .. }
        | AgentEvent::ProfileList { .. }
        | AgentEvent::Snapshot { .. }
        | AgentEvent::Created { .. }
        | AgentEvent::Spawned { .. }
        | AgentEvent::CommandList { .. }
        | AgentEvent::QueuedInputs { .. }
        | AgentEvent::QueuedInputCancelReply { .. }
        | AgentEvent::KillHeld { .. }
        | AgentEvent::TerminalOpened { .. }
        | AgentEvent::TerminalsBusy { .. }
        | AgentEvent::Error {
            request_id: Some(_),
            ..
        }
        // The handshake's (`handshake.rs`).
        | AgentEvent::Hello { .. }
        // The daemon never sends it: live output comes as binary frames.
        | AgentEvent::Output { .. }
        // A real broadcast, and no window shows who holds an agent's input.
        | AgentEvent::InputLeaseChanged { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use engram_dashboard_protocol::{
        AgentBackendKind, AgentId, AgentInfo, AgentProfile, AgentStatus, RequestId, RestoreReport,
        SubscribeAction, UsageLimitSnapshot, UsageVendorState,
    };
    use engram_dashboard_transport::testing::{
        settle, settle_until, ImmediateHandshake, ManualClock, MemoryNetwork,
    };
    use engram_dashboard_transport::{
        Address, Direction, DisconnectCause, Frame, LinkError, PeerId, PeerState, Policy, Registry,
        RejectKind,
    };
    use serde_json::value::RawValue;

    use super::super::test_log::capture;
    use crate::daemon_client::replay_flight::ReplayFlightSet;
    use crate::daemon_client::test_support::wire_agent;

    // ── item builders ──────────────────────────────────────────────────────────────────────────

    fn key() -> DaemonKey {
        DaemonKey::new("daemon")
    }

    fn peer_id() -> PeerId {
        key().peer_id().clone()
    }

    fn connected(generation: u64) -> Incoming<ShellWire> {
        Incoming::Event(TransportEvent::Connected {
            peer: peer_id(),
            generation: Generation(generation),
        })
    }

    fn disconnected(generation: u64, cause: DisconnectCause) -> Incoming<ShellWire> {
        Incoming::Event(TransportEvent::Disconnected {
            peer: peer_id(),
            generation: Generation(generation),
            cause,
        })
    }

    fn closed(generation: u64) -> Incoming<ShellWire> {
        Incoming::Event(TransportEvent::Closed {
            peer: peer_id(),
            generation: Generation(generation),
            cause: DisconnectCause::Explicit,
        })
    }

    fn connect_failed(cause: ConnectFailure) -> Incoming<ShellWire> {
        Incoming::Event(TransportEvent::ConnectFailed {
            peer: peer_id(),
            attempt: 1,
            of: 5,
            cause,
            retry_in: Some(Duration::from_millis(500)),
        })
    }

    fn unreachable() -> ConnectFailure {
        ConnectFailure::Unreachable(LinkError::new("connection refused"))
    }

    fn retryable_refusal() -> ConnectFailure {
        ConnectFailure::Rejected {
            kind: RejectKind::Retryable,
            code: CloseCode::HANDSHAKE_RETRYABLE,
            reason: "bad token".into(),
        }
    }

    fn rejected(reason: &str) -> Incoming<ShellWire> {
        Incoming::Event(TransportEvent::Rejected {
            peer: peer_id(),
            code: CloseCode::HANDSHAKE_REJECTED,
            reason: reason.into(),
        })
    }

    fn gave_up(reason: GaveUpReason) -> Incoming<ShellWire> {
        Incoming::Event(TransportEvent::GaveUp {
            peer: peer_id(),
            reason,
        })
    }

    fn message(generation: u64, msg: ShellIn) -> Incoming<ShellWire> {
        Incoming::Message(Arrival {
            peer: peer_id(),
            generation: Generation(generation),
            msg,
        })
    }

    fn event(generation: u64, ev: AgentEvent) -> Incoming<ShellWire> {
        message(generation, ShellIn::Event(ev))
    }

    fn list(agents: Vec<AgentInfo>) -> AgentEvent {
        AgentEvent::AgentListUpdated { agents }
    }

    fn raw(json: &str) -> Box<RawValue> {
        RawValue::from_string(json.to_owned()).unwrap()
    }

    fn command_request() -> AgentEvent {
        AgentEvent::CommandRequest {
            envelope: raw(&format!(
                r#"{{"name":"x","request_id":"{}","owner":"o","proto_ver":1,"args":null}}"#,
                uuid::Uuid::new_v4()
            )),
        }
    }

    /// The state edges among the statuses in `out` — a status that changed only its band repeats no state here.
    fn states(out: &[Routed]) -> Vec<ConnectionState> {
        let mut edges: Vec<ConnectionState> = Vec::new();
        for status in statuses(out) {
            if edges.last() != Some(&status.state) {
                edges.push(status.state);
            }
        }
        edges
    }

    fn statuses(out: &[Routed]) -> Vec<ConnectionStatus> {
        out.iter()
            .filter_map(|r| match r {
                Routed::Status(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    fn status(state: ConnectionState, band: Option<Band>) -> ConnectionStatus {
        ConnectionStatus {
            state,
            band,
            cause: None,
        }
    }

    const REFUSED: Band = Band::NotConnected { refused: true };

    fn slot() -> Arc<RefusalSlot> {
        Arc::default()
    }

    fn route_state() -> RouteState {
        route_state_on(&ManualClock::new())
    }

    fn route_state_on(clock: &ManualClock) -> RouteState {
        RouteState::new(clock.handle())
    }

    fn adopted() -> (RouteState, HandleToken) {
        let mut st = route_state();
        let token = HandleToken::mint();
        assert!(
            st.adopt(key(), token, slot()).is_empty(),
            "a first handle ends nothing"
        );
        (st, token)
    }

    /// Routes `items` of one handle and returns everything routed, in order.
    fn run(
        st: &mut RouteState,
        token: HandleToken,
        items: impl IntoIterator<Item = Incoming<ShellWire>>,
    ) -> Vec<Routed> {
        items
            .into_iter()
            .flat_map(|item| route(st, &key(), token, item))
            .collect()
    }

    // ── handle token ───────────────────────────────────────────────────────────────────────────

    #[test]
    fn every_mint_is_a_different_handle() {
        let a = HandleToken::mint();
        let b = HandleToken::mint();
        assert_ne!(a, b);
        assert_eq!(a, a);
    }

    // ── the three filter rules ─────────────────────────────────────────────────────────────────

    #[test]
    fn rule_1_drops_every_item_of_a_handle_that_is_not_the_keys_current_one() {
        let (mut st, old) = adopted();
        assert!(!run(&mut st, old, [connected(1)]).is_empty());
        // Re-add: the new handle has not connected yet, so only the handle tells the old tail apart.
        let new = HandleToken::mint();
        let ended = st.adopt(key(), new, slot());
        assert!(
            matches!(
                ended.as_slice(),
                [
                    Routed::LinkDown { generation },
                    Routed::Status(ConnectionStatus {
                        state: ConnectionState::Reconnecting,
                        band: None,
                        cause: None,
                    })
                ] if generation.0 == 1
            ),
            "the re-add ends the old connection: {ended:?}"
        );
        let tail = run(
            &mut st,
            old,
            [
                event(1, list(vec![])),
                disconnected(1, DisconnectCause::PeerClosed),
                connect_failed(unreachable()),
                gave_up(GaveUpReason::BudgetExhausted),
                closed(1),
            ],
        );
        assert!(tail.is_empty(), "the old tail must be dropped: {tail:?}");
        // A key nobody adopted routes nothing either.
        let other = DaemonKey::new("other");
        assert!(route(&mut st, &other, new, connected(1)).is_empty());
    }

    #[test]
    fn rule_2_drops_an_older_connection_and_keeps_the_read_ahead_before_disconnected() {
        let (mut st, token) = adopted();
        run(&mut st, token, [connected(2)]);
        // The read-ahead the transport queues just before `Disconnected` — routed when the transport may already be
        //   on connection 3 (a lagging inbox); only what this inbox delivered counts.
        let out = run(
            &mut st,
            token,
            [
                event(2, list(vec![])),
                disconnected(2, DisconnectCause::PeerClosed),
            ],
        );
        assert!(
            matches!(out.first(), Some(Routed::Broadcast { .. })),
            "in-order messages pass: {out:?}"
        );
        run(&mut st, token, [connected(3)]);
        let old = run(
            &mut st,
            token,
            [
                event(2, list(vec![])),
                message(2, ShellIn::Output(vec![1])),
                disconnected(2, DisconnectCause::PeerClosed),
                closed(2),
            ],
        );
        assert!(old.is_empty(), "connection 2 is over: {old:?}");
    }

    #[test]
    fn rule_3_lets_the_lifecycle_of_a_handle_that_never_connected_pass() {
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [
                connect_failed(unreachable()),
                rejected("from the daemon"),
                gave_up(GaveUpReason::Rejected),
            ],
        );
        assert!(
            matches!(
                out.as_slice(),
                [
                    Routed::Status(ConnectionStatus {
                        state: ConnectionState::Down,
                        band: Some(NOT_CONNECTED),
                        cause: None,
                    }),
                    Routed::Notice(LinkNotice::Refused {
                        code: CloseCode::HANDSHAKE_REJECTED
                    }),
                    Routed::Status(ConnectionStatus {
                        state: ConnectionState::Down,
                        band: Some(REFUSED),
                        cause: None,
                    }),
                ]
            ),
            "{out:?}"
        );

        // `Closed` of a handle that never connected carries the registry's floor — the previous handle's last
        //   generation — and still passes.
        let (mut st, first) = adopted();
        run(&mut st, first, [connected(7)]);
        let second = HandleToken::mint();
        let _ = st.adopt(key(), second, slot());
        let out = run(&mut st, second, [closed(7)]);
        assert_eq!(states(&out), [ConnectionState::Down]);
    }

    // ── lifecycle mapping ──────────────────────────────────────────────────────────────────────

    #[test]
    fn states_are_emitted_on_edges_only() {
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [
                connected(1),
                disconnected(1, DisconnectCause::Idle),
                connect_failed(unreachable()),
                connect_failed(unreachable()),
                connected(2),
                disconnected(2, DisconnectCause::ReadFailed),
                connect_failed(retryable_refusal()),
                connect_failed(unreachable()),
                gave_up(GaveUpReason::BudgetExhausted),
                closed(2),
            ],
        );
        use ConnectionState::*;
        assert_eq!(
            states(&out),
            [Connected, Reconnecting, Connected, Reconnecting, Down]
        );
        let links: Vec<String> = out
            .iter()
            .filter_map(|r| match r {
                Routed::LinkUp { generation } => Some(format!("up{}", generation.0)),
                Routed::LinkDown { generation } => Some(format!("down{}", generation.0)),
                _ => None,
            })
            .collect();
        assert_eq!(links, ["up1", "down1", "up2", "down2"]);
    }

    #[test]
    fn a_handle_that_never_connected_shows_its_first_failure_as_down_and_a_later_connect_as_connected(
    ) {
        use ConnectionState::*;
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [
                connect_failed(unreachable()),
                connect_failed(unreachable()),
                connect_failed(retryable_refusal()),
                connected(1),
                disconnected(1, DisconnectCause::PeerClosed),
                connect_failed(unreachable()),
            ],
        );
        assert_eq!(
            states(&out),
            [Down, Connected, Reconnecting],
            "no Reconnecting before the first Connected, no Down after it"
        );
    }

    #[test]
    fn a_re_add_of_a_connected_key_shows_the_new_handles_first_failure_as_down() {
        use ConnectionState::*;
        let (mut st, old) = adopted();
        assert_eq!(states(&run(&mut st, old, [connected(1)])), [Connected]);

        let new = HandleToken::mint();
        assert_eq!(states(&st.adopt(key(), new, slot())), [Reconnecting]);
        let out = run(
            &mut st,
            new,
            [
                connect_failed(unreachable()),
                connect_failed(unreachable()),
                connected(2),
            ],
        );
        assert_eq!(
            states(&out),
            [Down, Connected],
            "an explicit connect that fails shows Down, as a first connect does"
        );
    }

    #[test]
    fn repeated_failures_get_one_line_per_cause_change_and_a_summary_at_most_every_minute() {
        let mut log = FailureLog::default();
        let t0 = Instant::now();
        let at = |secs| t0 + Duration::from_secs(secs);
        let unreachable = FailureKind::Unreachable(UnreachableClass::NoRecord);
        let refused = FailureKind::Refused {
            code: CloseCode::HANDSHAKE_RETRYABLE,
        };
        assert_eq!(
            log.record(unreachable, at(0)),
            FailureLine::New { unlogged: 0 }
        );
        for secs in [10, 20, 59] {
            assert_eq!(log.record(unreachable, at(secs)), FailureLine::Quiet);
        }
        assert_eq!(
            log.record(unreachable, at(60)),
            FailureLine::Repeated { count: 4 },
            "a minute after the first line, counting every failure since it"
        );
        assert_eq!(log.record(unreachable, at(70)), FailureLine::Quiet);
        assert_eq!(
            log.record(unreachable, at(119)),
            FailureLine::Quiet,
            "the minute runs from the summary line"
        );
        assert_eq!(
            log.record(refused, at(121)),
            FailureLine::New { unlogged: 2 },
            "a new cause logs at once and carries what no line counted"
        );
        assert_eq!(
            log.record(unreachable, at(122)),
            FailureLine::New { unlogged: 0 }
        );
        assert_eq!(log.record(unreachable, at(123)), FailureLine::Quiet);
        assert_eq!(log.reset(), 1);
        assert_eq!(
            log.record(unreachable, at(124)),
            FailureLine::New { unlogged: 0 },
            "after a connect the next failure is a first one again"
        );
    }

    fn unreachable_with(text: &str) -> Incoming<ShellWire> {
        connect_failed(ConnectFailure::Unreachable(LinkError::new(text)))
    }

    #[test]
    fn a_change_in_why_the_daemon_is_unreachable_is_logged_at_once() {
        let (mut st, token) = adopted();
        let lines = Arc::new(Mutex::new(Vec::new()));
        capture(lines.clone(), || {
            run(
                &mut st,
                token,
                [
                    unreachable_with(NO_RECORD),
                    unreachable_with(&format!(
                        "{UNUSABLE}: daemon.json read failed: access denied"
                    )),
                    // The same class with other detail is the same cause.
                    unreachable_with(&format!(
                        "{UNUSABLE}: daemon.json names pid 7 which is not alive"
                    )),
                    unreachable_with("ws connect ws://127.0.0.1:5123: connection refused"),
                    unreachable_with("ws connect ws://127.0.0.1:6000: connection refused"),
                ],
            )
        });
        let lines = lines.lock().unwrap();
        let failures = failure_lines(&lines);
        assert_eq!(
            levels(&failures),
            ["WARN", "WARN", "DEBUG", "WARN", "DEBUG"],
            "{lines:?}"
        );
        assert!(
            failures[0].contains(" kind=Unreachable(NoRecord) "),
            "{failures:?}"
        );
        assert!(
            failures[1].contains(" kind=Unreachable(RecordUnusable) "),
            "{failures:?}"
        );
        assert!(
            failures[3].contains(" kind=Unreachable(Dial) "),
            "{failures:?}"
        );
    }

    /// The failure log's lines — the events with a `kind` field.
    fn failure_lines(lines: &[String]) -> Vec<&String> {
        lines
            .iter()
            .filter(|line| line.contains(" kind="))
            .collect()
    }

    fn levels<'a>(lines: &[&'a String]) -> Vec<&'a str> {
        lines
            .iter()
            .map(|line| {
                line.strip_prefix("level=")
                    .and_then(|rest| rest.split(' ').next())
                    .unwrap_or("")
            })
            .collect()
    }

    #[test]
    fn a_repeated_cause_is_debug_until_a_minute_passed_and_a_connect_reports_what_no_line_counted()
    {
        let clock = ManualClock::new();
        let mut st = route_state_on(&clock);
        let token = HandleToken::mint();
        let _ = st.adopt(key(), token, slot());
        let lines = Arc::new(Mutex::new(Vec::new()));
        capture(lines.clone(), || {
            run(&mut st, token, [unreachable_with(NO_RECORD)]);
            for _ in 0..3 {
                clock.advance(Duration::from_secs(15));
                run(&mut st, token, [unreachable_with(NO_RECORD)]);
            }
            clock.advance(Duration::from_secs(15));
            run(&mut st, token, [unreachable_with(NO_RECORD)]);
            clock.advance(Duration::from_secs(5));
            run(&mut st, token, [unreachable_with(NO_RECORD)]);
            run(&mut st, token, [connected(1)]);
            run(&mut st, token, [unreachable_with(NO_RECORD)]);
        });
        let lines = lines.lock().unwrap();
        let failures = failure_lines(&lines);
        assert_eq!(
            levels(&failures),
            ["WARN", "DEBUG", "DEBUG", "DEBUG", "WARN", "DEBUG", "WARN"],
            "within a minute the same cause is debug only: {lines:?}"
        );
        assert!(
            failures[4].contains(" count=4 "),
            "the summary a minute after the first line counts every failure since it: {failures:?}"
        );
        let connected_line = lines
            .iter()
            .find(|line| line.contains(" unlogged_failures="))
            .expect("the connect line");
        assert!(
            connected_line.starts_with("level=INFO ")
                && connected_line.contains(" unlogged_failures=1 "),
            "{connected_line}"
        );
        assert!(
            failures[6].contains(" unlogged_before=0 "),
            "after a connect the next failure is a first one again: {failures:?}"
        );
    }

    // `UnreachableClass` reads texts the transport writes — a rewording there must break this, not fall into `Other`.
    #[tokio::test]
    async fn the_transport_texts_the_failure_classes_read_are_the_ones_it_writes() {
        use engram_dashboard_transport::testing::HelloHandshake;
        use engram_dashboard_transport::ws::WsDialer;
        use engram_dashboard_transport::{DialFailure, Dialer};

        let net = MemoryNetwork::new();
        let clock = ManualClock::new();
        let registry = registry(&net, &clock);
        let (peer, mut inbox) =
            registry.add(peer_id(), Address::new("mem"), Arc::new(HelloHandshake));
        settle_until("a link", || net.open_endpoints() > 0).await;
        // A close without a code during the handshake.
        net.accept().unwrap().close();
        settle_until("backoff", || peer.peer_state() == PeerState::Backoff).await;
        settle().await;
        clock.advance(Duration::from_secs(1));
        settle_until("a second link", || net.open_endpoints() > 0).await;
        // Held and never answered — the attempt runs out of time.
        let _silent = net.accept().unwrap();
        settle().await;
        clock.advance(Duration::from_secs(11));
        settle_until("backoff again", || peer.peer_state() == PeerState::Backoff).await;

        let mut classes = Vec::new();
        while let Some(item) = inbox.try_recv() {
            if let Incoming::Event(TransportEvent::ConnectFailed {
                cause: ConnectFailure::Unreachable(e),
                ..
            }) = item
            {
                classes.push(UnreachableClass::of(&e.message));
            }
        }
        assert_eq!(
            classes,
            [
                UnreachableClass::ClosedInHandshake,
                UnreachableClass::TimedOut
            ]
        );

        let failure = WsDialer::new(1024)
            .dial(&Address::new("not a url"))
            .await
            .err();
        match failure {
            Some(DialFailure::Unreachable(e)) => {
                assert_eq!(
                    UnreachableClass::of(&e.message),
                    UnreachableClass::Dial,
                    "{e}"
                )
            }
            _ => panic!("the ws dialer refuses a bad address as unreachable"),
        }
    }

    #[test]
    fn our_own_disconnect_leaves_connected_and_what_follows_decides_the_rest() {
        use ConnectionState::*;
        // `close`: `Disconnected{Explicit}` then `Closed`.
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [
                connected(1),
                disconnected(1, DisconnectCause::Explicit),
                closed(1),
            ],
        );
        assert_eq!(states(&out), [Connected, Reconnecting, Down]);
        assert!(out
            .iter()
            .any(|r| matches!(r, Routed::LinkDown { generation } if generation.0 == 1)));

        // `reconnect_now` on a live peer: `Disconnected{Explicit}` then a redial — the new `Connected` is an edge.
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [
                connected(1),
                disconnected(1, DisconnectCause::Explicit),
                connected(2),
            ],
        );
        assert_eq!(states(&out), [Connected, Reconnecting, Connected]);
    }

    #[test]
    fn an_inbox_end_without_closed_ends_the_open_connection_and_shows_down() {
        let (mut st, token) = adopted();
        run(&mut st, token, [connected(3)]);
        let out = route_end(&mut st, &key(), token);
        assert!(
            matches!(
                out.as_slice(),
                [
                    Routed::LinkDown { generation },
                    Routed::Status(ConnectionStatus {
                        state: ConnectionState::Down,
                        band: Some(NOT_CONNECTED),
                        cause: None,
                    })
                ] if generation.0 == 3
            ),
            "{out:?}"
        );

        // After `Closed` the end is clean.
        let (mut st, token) = adopted();
        run(
            &mut st,
            token,
            [
                connected(1),
                disconnected(1, DisconnectCause::Explicit),
                closed(1),
            ],
        );
        let out = route_end(&mut st, &key(), token);
        assert!(out.is_empty(), "{out:?}");

        // The end of a replaced handle routes nothing.
        let (mut st, old) = adopted();
        run(&mut st, old, [connected(1)]);
        let _ = st.adopt(key(), HandleToken::mint(), slot());
        assert!(route_end(&mut st, &key(), old).is_empty());
    }

    #[test]
    fn budget_exhaustion_carries_the_cause_of_the_last_attempt() {
        for (attempts, last) in [
            (
                vec![retryable_refusal(), unreachable()],
                Some(FailureCause::Unreachable),
            ),
            (
                vec![unreachable(), retryable_refusal()],
                Some(FailureCause::Refused {
                    code: CloseCode::HANDSHAKE_RETRYABLE,
                }),
            ),
        ] {
            let (mut st, token) = adopted();
            let mut items: Vec<_> = attempts.into_iter().map(connect_failed).collect();
            items.push(gave_up(GaveUpReason::BudgetExhausted));
            let out = run(&mut st, token, items);
            assert!(
                matches!(
                    out.as_slice(),
                    [
                        Routed::Status(ConnectionStatus {
                            state: ConnectionState::Down,
                            band: Some(NOT_CONNECTED),
                            cause: None,
                        }),
                        Routed::Notice(LinkNotice::BudgetExhausted { last: got }),
                    ] if *got == last
                ),
                "{out:?}"
            );
        }

        // A `Connected` forgets the failures before it.
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [
                connect_failed(retryable_refusal()),
                connected(1),
                disconnected(1, DisconnectCause::PeerClosed),
                gave_up(GaveUpReason::BudgetExhausted),
            ],
        );
        assert!(
            out.iter().any(|r| matches!(
                r,
                Routed::Notice(LinkNotice::BudgetExhausted { last: None })
            )),
            "{out:?}"
        );
    }

    #[test]
    fn a_version_refusal_after_a_reconnect_reaches_the_fixed_refusal_text() {
        let mut st = route_state().with_own_start(Some(1_000));
        let token = HandleToken::mint();
        let version = slot();
        let _ = st.adopt(key(), token, version.clone());
        version.set(Some(VersionRefusal {
            daemon: PROTOCOL_VERSION + 1,
            pid: 7,
            start_time: 0,
        }));
        let out = run(
            &mut st,
            token,
            [
                connected(1),
                disconnected(1, DisconnectCause::PeerClosed),
                rejected("protocol mismatch, try version 999"),
                gave_up(GaveUpReason::Rejected),
            ],
        );
        let notices: Vec<LinkNotice> = out
            .iter()
            .filter_map(|r| match r {
                Routed::Notice(n) => Some(*n),
                _ => None,
            })
            .collect();
        assert_eq!(
            notices,
            [LinkNotice::Refused {
                code: CloseCode::HANDSHAKE_REJECTED
            }]
        );
        assert_eq!(
            states(&out),
            [
                ConnectionState::Connected,
                ConnectionState::Reconnecting,
                ConnectionState::Down
            ]
        );
        assert_eq!(
            statuses(&out).last().and_then(|s| s.band),
            Some(Band::Version { can_stop: false }),
            "a newer daemon: band ② without the stop button"
        );
        // The text is the local one for the refusal — it names the cause and quotes nothing the daemon sent.
        let text = refusal_message(CloseCode::HANDSHAKE_REJECTED, true);
        assert!(text.contains("version"), "{text}");
        assert!(!text.contains("999"));
        assert_eq!(
            refusal_message(CloseCode::HANDSHAKE_REJECTED, false),
            AUTH_REFUSED
        );
        assert_ne!(text, refusal_message(CloseCode(4100), false));
        assert_ne!(AUTH_REFUSED, refusal_message(CloseCode(4100), false));
    }

    /// ADR-0395: a dial that refused the listener's OS account shows the account band (each refusal its own flag), not the token
    ///   refusal band.
    #[test]
    fn an_account_refusal_shows_the_account_band() {
        for (refusal, unverified) in [
            (AccountRefusal::OtherAccount, false),
            (AccountRefusal::Unverified, true),
        ] {
            let mut st = route_state();
            let token = HandleToken::mint();
            let refusals = slot();
            let _ = st.adopt(key(), token, refusals.clone());
            refusals.set_account(Some(refusal));
            let out = run(
                &mut st,
                token,
                [
                    rejected("this daemon belongs to another Windows account"),
                    gave_up(GaveUpReason::Rejected),
                ],
            );
            assert_eq!(
                statuses(&out).last().and_then(|s| s.band),
                Some(Band::Account { unverified }),
                "{refusal:?}"
            );
            assert_eq!(st.account_refusal(&key(), token), Some(refusal));
            assert_eq!(st.account_refusal(&key(), HandleToken::mint()), None);
        }
    }

    // ── bands (TRD S21 trd-3-2-u5 §4 · R7) ─────────────────────────────────────────────────────

    #[test]
    fn a_runtime_loss_shows_band_one_after_the_first_failed_reconnect_with_the_state_unchanged() {
        use ConnectionState::*;
        let (mut st, token) = adopted();
        run(&mut st, token, [connected(1)]);
        let lost = run(
            &mut st,
            token,
            [disconnected(1, DisconnectCause::PeerClosed)],
        );
        assert_eq!(
            statuses(&lost),
            [status(Reconnecting, None)],
            "no band before a reconnect attempt failed"
        );
        let failed = run(&mut st, token, [connect_failed(unreachable())]);
        assert_eq!(
            statuses(&failed),
            [status(Reconnecting, Some(NOT_CONNECTED))]
        );
        let again = run(&mut st, token, [connect_failed(unreachable())]);
        assert!(statuses(&again).is_empty(), "deduped: {again:?}");
        let back = run(&mut st, token, [connected(2)]);
        assert_eq!(statuses(&back), [status(Connected, None)]);
    }

    #[test]
    fn a_first_failure_shows_band_one_and_a_refusal_reads_the_handles_slot() {
        use ConnectionState::*;
        let (mut st, token) = adopted();
        let out = run(&mut st, token, [connect_failed(unreachable())]);
        assert_eq!(statuses(&out), [status(Down, Some(NOT_CONNECTED))]);

        // A wire refusal — the slot is empty: ① refused (the token text).
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [rejected("bad token"), gave_up(GaveUpReason::Rejected)],
        );
        assert_eq!(statuses(&out), [status(Down, Some(REFUSED))]);

        // The dial refused the version — ②.
        let mut st = route_state().with_own_start(Some(1_000));
        let token = HandleToken::mint();
        let version = slot();
        let _ = st.adopt(key(), token, version.clone());
        version.set(Some(VersionRefusal {
            daemon: PROTOCOL_VERSION - 1,
            pid: 7,
            start_time: 999,
        }));
        let out = run(
            &mut st,
            token,
            [rejected("whatever"), gave_up(GaveUpReason::Rejected)],
        );
        assert_eq!(
            statuses(&out),
            [status(Down, Some(Band::Version { can_stop: true }))]
        );
        assert_eq!(
            st.version_refusal(&key(), token).map(|r| r.pid),
            Some(7),
            "the driver reads the same record for connect()'s text"
        );
        assert_eq!(st.version_refusal(&key(), HandleToken::mint()), None);
    }

    #[test]
    fn statuses_are_deduped_on_state_and_band() {
        use ConnectionState::*;
        let (mut st, token) = adopted();
        let out = run(
            &mut st,
            token,
            [
                connect_failed(unreachable()),
                connect_failed(unreachable()),
                connect_failed(retryable_refusal()),
                closed(0),
            ],
        );
        assert_eq!(
            statuses(&out),
            [status(Down, Some(NOT_CONNECTED))],
            "the same (state, band) is emitted once"
        );
        // A band-only change is emitted although the state word stays.
        let out = run(
            &mut st,
            token,
            [rejected("x"), gave_up(GaveUpReason::Rejected)],
        );
        assert_eq!(statuses(&out), [status(Down, Some(REFUSED))]);
    }

    #[test]
    fn an_explicit_close_shows_no_band_for_the_rest_of_that_handle() {
        use ConnectionState::*;
        let (mut st, token) = adopted();
        run(&mut st, token, [connect_failed(unreachable())]);
        assert_eq!(statuses(&st.close(&key(), 1)), [status(Down, None)]);
        // A failure of that handle still in its inbox, and its `Closed`, change nothing.
        let late = run(&mut st, token, [connect_failed(unreachable()), closed(0)]);
        assert!(statuses(&late).is_empty(), "{late:?}");

        // From connected: the close's own `Disconnected` · `Closed` show no band.
        let (mut st, token) = adopted();
        run(&mut st, token, [connected(1)]);
        assert!(st.close(&key(), 1).is_empty(), "nothing to change yet");
        let out = run(
            &mut st,
            token,
            [disconnected(1, DisconnectCause::Explicit), closed(1)],
        );
        assert_eq!(
            statuses(&out),
            [status(Reconnecting, None), status(Down, None)]
        );
    }

    #[test]
    fn a_re_add_keeps_the_shown_band_until_the_new_handles_first_answer() {
        use ConnectionState::*;
        let (mut st, old) = adopted();
        run(&mut st, old, [connect_failed(unreachable())]);
        let new = HandleToken::mint();
        assert!(st.adopt(key(), new, slot()).is_empty());
        assert!(
            st.end_boot_start_hold().is_empty(),
            "no hold, nothing re-derived"
        );
        let out = run(&mut st, new, [connected(1)]);
        assert_eq!(statuses(&out), [status(Connected, None)]);

        // ② shown, then a re-add: ② stays until the new handle fails, which shows ①.
        let mut st = route_state().with_own_start(Some(1_000));
        let old = HandleToken::mint();
        let version = slot();
        let _ = st.adopt(key(), old, version.clone());
        version.set(Some(VersionRefusal {
            daemon: PROTOCOL_VERSION - 1,
            pid: 7,
            start_time: 0,
        }));
        let out = run(
            &mut st,
            old,
            [rejected("x"), gave_up(GaveUpReason::Rejected)],
        );
        assert_eq!(
            statuses(&out),
            [status(Down, Some(Band::Version { can_stop: true }))]
        );
        let new = HandleToken::mint();
        assert!(st.adopt(key(), new, slot()).is_empty(), "② stays");
        let out = run(&mut st, new, [connect_failed(unreachable())]);
        assert_eq!(statuses(&out), [status(Down, Some(NOT_CONNECTED))]);
    }

    // ADR-0442 — a refusal (② or ① `refused`) ends a failed start's cause, so the plain ① of a later handle (a stop's re-add)
    //   carries none.
    #[test]
    fn shows_a_plain_one_with_no_stale_cause_after_a_refusal_and_a_stop() {
        use ConnectionState::*;
        for version in [true, false] {
            let mut st = route_state().with_own_start(Some(1_000));
            let old = HandleToken::mint();
            let refusal = slot();
            let _ = st.adopt(key(), old, refusal.clone());
            assert!(st
                .start_failed("protocol version mismatch".to_owned())
                .is_empty());
            if version {
                refusal.set(Some(VersionRefusal {
                    daemon: PROTOCOL_VERSION - 1,
                    pid: 7,
                    start_time: 0,
                }));
            }
            let band = if version {
                Band::Version { can_stop: true }
            } else {
                REFUSED
            };
            let out = run(
                &mut st,
                old,
                [rejected("x"), gave_up(GaveUpReason::Rejected)],
            );
            assert_eq!(
                statuses(&out),
                [status(Down, Some(band))],
                "version refusal {version}: the refusal shows without the cause"
            );
            let new = HandleToken::mint();
            let _ = st.adopt(key(), new, slot());
            let out = run(&mut st, new, [connect_failed(unreachable())]);
            assert_eq!(
                statuses(&out),
                [status(Down, Some(NOT_CONNECTED))],
                "version refusal {version}: a plain ① with no stale cause"
            );
        }
    }

    // ADR-0442 — a start that began before a stop's re-add and fails after it (its failure delayed past the re-add, whose handle has
    //   no answer yet) leaves no cause on the re-add's first plain ①; a start that began after the re-add keeps its cause.
    #[test]
    fn a_start_failure_from_before_a_stops_re_add_is_not_kept() {
        use ConnectionState::*;
        let mut st = route_state().with_own_start(Some(1_000));
        let old = HandleToken::mint();
        let _ = st.adopt(key(), old, slot());
        let _ = run(
            &mut st,
            old,
            [rejected("x"), gave_up(GaveUpReason::Rejected)],
        );
        let _ = st.start_began();
        st.stop_re_added();
        let new = HandleToken::mint();
        let _ = st.adopt(key(), new, slot());
        assert!(
            st.start_failed("protocol version mismatch".to_owned())
                .is_empty(),
            "the stale failure changes nothing"
        );
        let out = run(&mut st, new, [connect_failed(unreachable())]);
        assert_eq!(statuses(&out), [status(Down, Some(NOT_CONNECTED))]);

        let _ = st.start_began();
        let out = st.start_failed("cannot write to the data folder".to_owned());
        assert_eq!(
            statuses(&out),
            [ConnectionStatus {
                state: Down,
                band: Some(NOT_CONNECTED),
                cause: Some("cannot write to the data folder".to_owned()),
            }],
            "a start after the re-add reports its cause"
        );
    }

    // ADR-0442 — a start failure that comes while the handle's answer is a refusal is not kept: the refusal shows without it, and
    //   the plain ① of the re-add that follows carries none.
    #[test]
    fn a_start_failure_under_a_refusal_is_not_kept_for_the_re_adds_plain_one() {
        use ConnectionState::*;
        for version in [true, false] {
            let mut st = route_state().with_own_start(Some(1_000));
            let old = HandleToken::mint();
            let refusal = slot();
            let _ = st.adopt(key(), old, refusal.clone());
            if version {
                refusal.set(Some(VersionRefusal {
                    daemon: PROTOCOL_VERSION - 1,
                    pid: 7,
                    start_time: 0,
                }));
            }
            let _ = run(
                &mut st,
                old,
                [rejected("x"), gave_up(GaveUpReason::Rejected)],
            );
            assert!(
                st.start_failed("protocol version mismatch".to_owned())
                    .is_empty(),
                "version refusal {version}: the refusal band shows no cause"
            );
            let new = HandleToken::mint();
            let _ = st.adopt(key(), new, slot());
            let out = run(&mut st, new, [connect_failed(unreachable())]);
            assert_eq!(
                statuses(&out),
                [status(Down, Some(NOT_CONNECTED))],
                "version refusal {version}: a plain ① with no stale cause"
            );
        }
    }

    #[test]
    fn the_stop_button_is_offered_for_an_older_daemon_that_did_not_start_after_this_app() {
        let refusal = |daemon, start_time| VersionRefusal {
            daemon,
            pid: 1,
            start_time,
        };
        let own = Some(1_000);
        assert!(can_stop(&refusal(PROTOCOL_VERSION - 1, 999), own), "older");
        assert!(
            can_stop(&refusal(PROTOCOL_VERSION - 1, 0), own),
            "start_time 0 is not stale"
        );
        assert!(
            !can_stop(&refusal(PROTOCOL_VERSION - 1, 1_001), own),
            "stale exe: started after this app"
        );
        assert!(!can_stop(&refusal(PROTOCOL_VERSION + 1, 999), own), "newer");
        assert!(
            !can_stop(&refusal(PROTOCOL_VERSION - 1, 999), None),
            "this app's own start time unknown"
        );
    }

    // R20 — a cold boot: the spare's attach fails before main's start answers.
    #[test]
    fn the_boot_hold_keeps_a_never_connected_handle_bandless_and_its_end_shows_the_last_answer() {
        use ConnectionState::*;
        let mut st = route_state();
        st.hold_for_boot_start();
        assert!(st.boot_start_held());
        let token = HandleToken::mint();
        let _ = st.adopt(key(), token, slot());
        let out = run(&mut st, token, [connect_failed(unreachable())]);
        assert_eq!(statuses(&out), [status(Down, None)], "state only");
        assert_eq!(
            statuses(&st.end_boot_start_hold()),
            [status(Down, Some(NOT_CONNECTED))]
        );
        assert!(!st.boot_start_held());
        assert!(st.end_boot_start_hold().is_empty(), "once");

        // A refusal while held shows on the end.
        let mut st = route_state();
        st.hold_for_boot_start();
        let token = HandleToken::mint();
        let _ = st.adopt(key(), token, slot());
        let out = run(
            &mut st,
            token,
            [rejected("x"), gave_up(GaveUpReason::Rejected)],
        );
        assert_eq!(statuses(&out), [status(Down, None)]);
        assert_eq!(
            statuses(&st.end_boot_start_hold()),
            [status(Down, Some(REFUSED))]
        );

        // A handle that connected is not held.
        let mut st = route_state();
        st.hold_for_boot_start();
        let token = HandleToken::mint();
        let _ = st.adopt(key(), token, slot());
        let out = run(
            &mut st,
            token,
            [
                connected(1),
                disconnected(1, DisconnectCause::PeerClosed),
                connect_failed(unreachable()),
            ],
        );
        assert_eq!(
            statuses(&out).last(),
            Some(&status(Reconnecting, Some(NOT_CONNECTED)))
        );
    }

    #[test]
    fn dropped_frames_and_other_transport_reports_route_nothing() {
        let (mut st, token) = adopted();
        run(&mut st, token, [connected(1)]);
        let out = run(
            &mut st,
            token,
            [
                Incoming::Event(TransportEvent::Dropped {
                    peer: peer_id(),
                    direction: Direction::Outbound,
                    count: 3,
                }),
                Incoming::Event(TransportEvent::DecodeFailed {
                    peer: peer_id(),
                    generation: Generation(1),
                    reason: "json syntax",
                }),
                Incoming::Event(TransportEvent::UnmatchedReply {
                    peer: peer_id(),
                    tag: RequestId::new(),
                }),
                Incoming::Event(TransportEvent::RequestTimedOut {
                    peer: peer_id(),
                    tag: RequestId::new(),
                    after: Duration::from_secs(30),
                }),
                Incoming::Event(TransportEvent::AmbiguousRole { peer: peer_id() }),
            ],
        );
        assert!(out.is_empty(), "{out:?}");
    }

    // ── message split ──────────────────────────────────────────────────────────────────────────

    #[test]
    fn messages_split_between_the_frontend_the_driver_and_the_output_relay() {
        let (mut st, token) = adopted();
        run(&mut st, token, [connected(4)]);
        let agent = AgentId::new_v4();
        let for_driver = [
            AgentEvent::SubscribeAck {
                agent_id: agent,
                action: SubscribeAction::Reset,
                current_epoch: 1,
                oldest_seq: 0,
                latest_seq: 0,
                replay_from: 0,
                truncated: false,
                continues_conversation: false,
                pty: None,
                pty_sizes: vec![],
            },
            AgentEvent::ReplayComplete {
                agent_id: agent,
                epoch: 1,
            },
            AgentEvent::SubscribeFailed {
                agent_id: agent,
                reason: "gone".into(),
            },
            command_request(),
            AgentEvent::CommandReply { reply: raw("{}") },
            AgentEvent::UsageLimitsUpdated {
                snapshot: UsageLimitSnapshot {
                    vendor: AgentBackendKind::Claude,
                    account_key: "a".into(),
                    five_hour: None,
                    weekly: None,
                    model_scoped: vec![],
                    plan: None,
                    in_flight: false,
                    state: UsageVendorState::Ready,
                    revision: 1,
                },
                subscribed: vec![],
            },
        ];
        for ev in for_driver {
            let out = route(&mut st, &key(), token, event(4, ev));
            assert!(
                matches!(out.as_slice(), [Routed::ToDriver { generation, .. }] if generation.0 == 4),
                "{out:?}"
            );
        }
        for ev in [
            list(vec![]),
            AgentEvent::StatusChanged {
                agent_id: agent,
                status: AgentStatus::Running,
                epoch: 1,
            },
            AgentEvent::ProfileListUpdated { profiles: vec![] },
            AgentEvent::LibraryChanged {},
            AgentEvent::OutputLost { agent_id: agent },
            AgentEvent::Error {
                request_id: None,
                message: "x".into(),
                launch_blocked: None,
                created_agent_id: None,
            },
        ] {
            let out = route(&mut st, &key(), token, event(4, ev));
            assert!(
                matches!(out.as_slice(), [Routed::Broadcast { .. }]),
                "{out:?}"
            );
        }
        let out = route(
            &mut st,
            &key(),
            token,
            message(4, ShellIn::Output(vec![7, 8])),
        );
        assert!(matches!(
            out.as_slice(),
            [Routed::Output { generation, bytes }] if generation.0 == 4 && bytes == &vec![7, 8]
        ));
    }

    // ── frontend ports ─────────────────────────────────────────────────────────────────────────

    /// Records both ports in one log behind one lock.
    #[derive(Default)]
    struct Recorder {
        log: Mutex<Vec<String>>,
    }

    impl Recorder {
        fn push(&self, line: String) {
            self.log.lock().unwrap().push(line);
        }

        fn lines(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
    }

    fn names_of(agents: &[AgentInfo]) -> String {
        agents
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(",")
    }

    impl DaemonEvents for Recorder {
        fn connection_status(&self, _status: &ConnectionStatus) {
            self.push("state".into());
        }
        fn daemon_replaced(&self) {
            self.push("replaced".into());
        }
        fn agent_list_updated(&self, agents: &[AgentInfo]) {
            self.push(format!("frontend:{}", names_of(agents)));
        }
        fn status_changed(&self, _agent_id: &AgentId, _status: &AgentStatus, _epoch: u32) {
            self.push("status".into());
        }
        fn restore_result(&self, _report: &RestoreReport) {
            self.push("restore".into());
        }
        fn profile_list_updated(&self, _profiles: &[AgentProfile]) {
            self.push("profiles".into());
        }
        fn library_changed(&self) {
            self.push("library".into());
        }
        fn harnesses_changed(&self, revision: u64) {
            self.push(format!("harnesses:{revision}"));
        }
        fn runtime_changed(
            &self,
            snapshot: &engram_dashboard_protocol::RuntimeSnapshot,
            socket_epoch: u64,
        ) {
            self.push(format!("runtime:{}:{socket_epoch}", snapshot.revision));
        }
        fn usage_limits_updated(
            &self,
            _snapshot: &UsageLimitSnapshot,
            _labels: &[String],
            _socket_epoch: u64,
        ) {
            self.push("usage".into());
        }
        fn peer_state_updated(&self, _state: &engram_dashboard_protocol::PeerState) {
            self.push("peers".into());
        }
        fn peer_agents_updated(&self, _agents: &engram_dashboard_protocol::PeerAgents) {
            self.push("peer-agents".into());
        }
        fn terminal_list_updated(&self, _list: &crate::terminals::TerminalListView) {
            self.push("terminals".into());
        }
        fn output_lost(&self, agent_id: &AgentId) {
            self.push(format!("output-lost:{agent_id}"));
        }
    }

    impl AgentNamesSink for Recorder {
        fn agents(&self, agents: &[AgentInfo]) {
            // Re-takes the lock the frontend half used — `try_lock` fails if the caller still held it.
            let mut log = self
                .log
                .try_lock()
                .expect("no lock is held while the names sink runs");
            log.push(format!("names:{}", names_of(agents)));
        }
        fn ask_roster(&self, _new_link: bool) -> Option<u64> {
            None
        }
        fn roster(&self, _ask: u64, _names: &[(String, String)]) {}
    }

    // ADR-0426: the compiler asks for an arm in `emit_broadcast`, not for the right one — an event placed among the
    //   dropped ones compiles, and this test is the guard. The profile list rides the same broadcast path; both are what
    //   a reference-graph view re-asks on.
    #[test]
    fn the_library_and_profile_list_broadcasts_reach_the_frontend_port() {
        let rec = Recorder::default();
        emit_broadcast(&rec, &rec, &AgentEvent::LibraryChanged {});
        emit_broadcast(
            &rec,
            &rec,
            &AgentEvent::ProfileListUpdated { profiles: vec![] },
        );
        // ADR-0441: the harness broadcast rides the same path, with its revision.
        emit_broadcast(&rec, &rec, &AgentEvent::HarnessesChanged { revision: 3 });
        assert_eq!(rec.lines(), ["library", "profiles", "harnesses:3"]);
    }

    // ADR-0562: a view whose output was cut off hears of it, or it stands still for good.
    #[test]
    fn lost_output_reaches_the_frontend_port_with_its_agent() {
        let rec = Recorder::default();
        let agent_id = uuid::Uuid::from_u128(7);
        emit_broadcast(&rec, &rec, &AgentEvent::OutputLost { agent_id });
        assert_eq!(rec.lines(), [format!("output-lost:{agent_id}")]);
    }

    // ADR-0475: the runtime push goes to the driver, which relays it to every window with the socket marker it came on
    //   (`a_runtime_push_reaches_the_windows_with_its_socket_marker`) — the broadcast path knows no socket.
    #[test]
    fn the_runtime_push_is_the_drivers_not_a_plain_broadcast() {
        let rec = Recorder::default();
        let entry = engram_dashboard_protocol::RuntimeEntry {
            state: engram_dashboard_protocol::RuntimeState::Ready,
            reason: None,
            url: None,
            path: Some("node".into()),
            bytes: None,
            total: None,
        };
        let push = AgentEvent::RuntimeChanged {
            snapshot: engram_dashboard_protocol::RuntimeSnapshot {
                revision: 2,
                node: entry,
                adapters: vec![],
            },
        };
        assert!(for_driver(&push));
        emit_broadcast(&rec, &rec, &push);
        assert!(rec.lines().is_empty(), "{:?}", rec.lines());
    }

    #[test]
    fn the_names_sink_runs_after_the_frontend_event_with_no_lock_held() {
        let rec = Recorder::default();
        let agent = wire_agent(AgentId::new_v4(), "alpha");
        emit_broadcast(&rec, &rec, &list(vec![agent]));
        assert_eq!(rec.lines(), ["frontend:alpha", "names:alpha"]);
    }

    /// The driver part this mapping test needs: a dropped link clears the replay flights, a broadcast reaches the
    /// ports (the driver does the same per event).
    fn apply(out: Vec<Routed>, flight: &mut ReplayFlightSet, rec: &Recorder) {
        for routed in out {
            match routed {
                Routed::LinkDown { .. } => flight.on_disconnect(),
                Routed::Broadcast { event, .. } => emit_broadcast(rec, rec, &event),
                _ => {}
            }
        }
    }

    #[test]
    fn a_re_add_drops_the_old_tail_after_the_new_snapshot_and_keeps_the_new_flight() {
        let mut st = route_state();
        let mut flight = ReplayFlightSet::new(Duration::from_secs(10));
        let rec = Recorder::default();
        let agent = AgentId::new_v4();
        let now = Instant::now();

        let old = HandleToken::mint();
        apply(st.adopt(key(), old, slot()), &mut flight, &rec);
        apply(
            run(
                &mut st,
                old,
                [connected(1), event(1, list(vec![wire_agent(agent, "old")]))],
            ),
            &mut flight,
            &rec,
        );

        // Re-add: the new handle connects and delivers its snapshot, then a replay starts on it.
        let new = HandleToken::mint();
        apply(st.adopt(key(), new, slot()), &mut flight, &rec);
        apply(
            run(
                &mut st,
                new,
                [connected(2), event(2, list(vec![wire_agent(agent, "new")]))],
            ),
            &mut flight,
            &rec,
        );
        assert!(
            flight.request_replay(agent, now).send_now,
            "a fresh flight starts"
        );

        // The old supervisor's tail is routed only now.
        apply(
            run(
                &mut st,
                old,
                [
                    event(1, list(vec![wire_agent(agent, "old")])),
                    disconnected(1, DisconnectCause::PeerClosed),
                    closed(1),
                ],
            ),
            &mut flight,
            &rec,
        );

        assert!(
            !flight.request_replay(agent, now).send_now,
            "the new flight is still in flight — the old tail did not clear it"
        );
        assert_eq!(
            rec.lines(),
            ["frontend:old", "names:old", "frontend:new", "names:new"],
            "the stale list overwrote neither the frontend nor the names"
        );
    }

    #[test]
    fn a_re_add_releases_the_replay_flight_of_the_old_connection() {
        let mut st = route_state();
        let mut flight = ReplayFlightSet::new(Duration::from_secs(10));
        let rec = Recorder::default();
        let agent = AgentId::new_v4();
        let now = Instant::now();

        let old = HandleToken::mint();
        apply(st.adopt(key(), old, slot()), &mut flight, &rec);
        apply(run(&mut st, old, [connected(1)]), &mut flight, &rec);
        assert!(
            flight.request_replay(agent, now).send_now,
            "a replay goes out on connection 1"
        );

        // Re-add before that replay resolved — the old handle's own `Disconnected` will be dropped as foreign.
        let new = HandleToken::mint();
        let ended = st.adopt(key(), new, slot());
        assert_eq!(states(&ended), [ConnectionState::Reconnecting]);
        apply(ended, &mut flight, &rec);
        let up = run(&mut st, new, [connected(2)]);
        assert_eq!(
            states(&up),
            [ConnectionState::Connected],
            "an edge to resync on"
        );
        apply(up, &mut flight, &rec);
        assert!(
            flight.request_replay(agent, now).send_now,
            "the replay of connection 1 no longer holds the slot — a new one goes out"
        );
    }

    // ── on a registry ──────────────────────────────────────────────────────────────────────────

    fn text(ev: &AgentEvent) -> Frame {
        Frame::Text(serde_json::to_string(ev).unwrap())
    }

    fn registry(net: &MemoryNetwork, clock: &ManualClock) -> Registry<ShellWire> {
        Registry::new(
            Arc::new(ShellWire),
            net.dialer(),
            clock.handle(),
            Policy::default(),
        )
    }

    #[tokio::test]
    async fn a_command_outcome_goes_only_to_the_connection_its_request_came_on() {
        let net = MemoryNetwork::new();
        let clock = ManualClock::new();
        let registry = registry(&net, &clock);
        let (peer, mut inbox) =
            registry.add(peer_id(), Address::new("mem"), Arc::new(ImmediateHandshake));
        settle_until("live", || peer.peer_state() == PeerState::Live).await;
        let first = net.accept().expect("a link was opened");

        first.push(text(&command_request()));
        settle().await;
        let mut request_generation = None;
        while let Some(item) = inbox.try_recv() {
            if let Incoming::Message(arrival) = item {
                request_generation = Some(arrival.generation);
            }
        }
        let request_generation = request_generation.expect("the daemon request arrived");

        // The connection drops and the peer reconnects before the outcome is ready.
        first.close();
        settle_until("dropped", || peer.peer_state() != PeerState::Live).await;
        for _ in 0..40 {
            if peer.peer_state() == PeerState::Live {
                break;
            }
            clock.advance(Duration::from_millis(250));
            settle().await;
        }
        assert_eq!(peer.peer_state(), PeerState::Live, "reconnected");
        let second = net.accept().expect("a second link was opened");
        assert_ne!(peer.generation(), request_generation);

        let outcome = BusReply::ok(
            engram_dashboard_command::RequestId::new(),
            serde_json::Value::Null,
        );
        send_command_outcome(&peer, request_generation, &outcome);
        settle().await;
        assert_eq!(
            second.frames(),
            Vec::<Frame>::new(),
            "an outcome of the old connection reached the new one"
        );

        // Control: the same call bound to the live connection does go out.
        send_command_outcome(&peer, peer.generation(), &outcome);
        settle().await;
        let frames = second.frames();
        assert!(
            matches!(frames.as_slice(), [Frame::Text(t)] if t.starts_with(r#"{"CommandOutcome""#)),
            "{frames:?}"
        );
    }

    // §3-3 B2 · R10: a reply skips the inbox, so it can resolve before an event the daemon sent ahead of it.
    #[tokio::test]
    async fn a_reply_wakes_its_request_while_an_event_sent_before_it_is_still_unread() {
        let net = MemoryNetwork::new();
        let clock = ManualClock::new();
        let registry = registry(&net, &clock);
        let (peer, mut inbox) =
            registry.add(peer_id(), Address::new("mem"), Arc::new(ImmediateHandshake));
        settle_until("live", || peer.peer_state() == PeerState::Live).await;
        let endpoint = net.accept().expect("a link was opened");
        while inbox.try_recv().is_some() {}

        let rid = RequestId::new();
        let task = {
            let peer = peer.clone();
            tokio::spawn(async move {
                peer.request(AgentCommand::ListAgents { request_id: rid })
                    .await
            })
        };
        settle().await;
        endpoint.push(text(&list(vec![])));
        endpoint.push(text(&AgentEvent::Ack { request_id: rid }));
        // Nobody reads the inbox — the reply still resolves.
        settle_until("the reply wakes the request", || task.is_finished()).await;
        assert!(matches!(
            task.await.unwrap(),
            Ok(ShellIn::Event(AgentEvent::Ack { request_id })) if request_id == rid
        ));

        let first = inbox.try_recv().expect("the earlier event is still unread");
        assert!(matches!(
            first,
            Incoming::Message(Arrival {
                msg: ShellIn::Event(AgentEvent::AgentListUpdated { .. }),
                ..
            })
        ));
    }
}
