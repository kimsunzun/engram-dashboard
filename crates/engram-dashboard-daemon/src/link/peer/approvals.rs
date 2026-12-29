//! Approvals — the trust changes an agent may only request and the questions a human answers about the peer state, asked through the
//!   daemon's one "ask the user" seam ([`crate::ask_user`]).
//!
//! What is held here (memory only — a restart drops every request):
//! - ★Pending requests★: a gated change ([`Change`]) an agent asked for, with the agent, the time and a best-effort origin ("after mail
//!   from `<pc>`" — a hint for the human, not a security boundary). At most [`MAX_PENDING`]; a request identical to a pending one is not
//!   added twice; each expires after [`REQUEST_TTL`]. A deny records nothing for that agent — its next request is recorded and asked
//!   again (ADR-0467); `peer.deny --stop_asking true` refuses that agent's gated calls until the daemon restarts (a command only, no
//!   question offers it — ADR-0549). With no per-agent guard
//!   left, the seam's per-kind rate (`ask_user::DIALOG_RATE`) is what keeps an agent loop from popping a question per request — the
//!   seam holds it on both routes that show one question at a time, the OS dialog and the in-app popup (ADR-0468); the
//!   app's request list shows every request at once — agent requests capped by [`MAX_PENDING`], plus the system questions below (one
//!   per kind, not counted in that cap) (ADR-0467 d2). A network change holds only the fields asked for and is merged
//!   with the settings of the moment it is applied, under the store lock, so approving it later never undoes a change to another field;
//!   a named field that moved since the request is reported ([`Applied::NetworkMoved`]). A new-key request performs only the operation
//!   its question showed ([`KeyChange`]); when the state has moved to the other one, nothing is applied and it is asked again from the
//!   state now ([`Answered::Reasked`]) — a person never approves one operation and gets the other. A network change that would now put
//!   something into use its question did not show as in use (`trusted::check_as_asked`) goes the same way. A request to change a listed PC
//!   follows that PC while it waits ([`Approvals::sync_state`]): a question whose "from" values moved is asked again as the same request, and
//!   one with nothing left to change is dropped — as an expired one, the agent learns it from `peer.list` only.
//! - ★System questions★ derived from the peer state: the trusted-list accept question (changed outside Engram, or damaged) and the
//!   adopt question (this account's identity under another machine id — one machine id at a time, so planted files cannot open a dialog
//!   each). They stand while the state needs them. The accept question: "later" puts it off for [`NOT_NOW_HOLD`] — ★it stays listed★,
//!   marked, and can still be answered there, but the seam does not have it, so neither the popup nor the dialog shows or counts it
//!   until the hold ends and it is asked again (ADR-0549 decision 6); `--stop_asking` = not again until the daemon restarts.
//!   ★A yes binds to what that question showed★ (ADR-0552 decision 3): both questions keep the list they were written from ([`SystemKey`]) and
//!   hand it back with the yes; the store takes that list or none. When the state shows another one, the question is replaced by a new one, a
//!   question put off included. The adopt question: deny = "not this run" for the
//!   question as a whole, its third answer = "start fresh" (a new identity instead of the saved one).
//! - ★A PC that tried to connect raises no question★ (ADR-0506 decision 2): it is a knock row only — [Add] opens the add dialog,
//!   [Ignore] is `peer.ignore` — so nothing here derives a request from the knocks.
//!
//! ★Shutdown★ ([`Approvals::stop`]): every answer holds the read side of the stop gate from its consume through its apply; `stop` first
//!   lets nothing new through, then waits for the write side — an answer being applied — at most [`STOP_WAIT`], and drops every request.
//!
//! ★Every answer takes its request atomically before anything is applied★ — it leaves the pending ones, so a second answer, or one after
//!   expiry, finds nothing and is ignored; only "later" on the accept question leaves it listed. ★Each asking has its own number★
//!   ([`PendingRow::presentation`]): "later", the asking again after it and a question rewritten for a PC that changed draw a new one, and an
//!   answer that names an older number is refused ([`NoRequest::Changed`]), so a stale popup or dialog never answers the asking after the one it shows. Answers come from a
//!   human only: `peer.approve` / `peer.deny` from the app (a live shell connection — the command gate keeps agents out) or the OS
//!   dialog. The change is applied after the take, outside this module's lock (the trust operations are blocking).
//!
//! Lock order: this module's lock, then the seam's (`AskUser::ask` / `withdraw`); the seam calls back without holding its lock. The
//!   peer state ([`TrustOps::snapshot`]) is read before this module's lock is taken.
//!
//! The question text is built here in every UI language ([`text`]) from the state at the time it is asked.

// T-338
// ADR-0394, ADR-0467, ADR-0549, ADR-0389, ADR-0372

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, TryLockError, Weak};
use std::time::{Duration, Instant, SystemTime};

use engram_dashboard_base::sync::{lock, read};
use engram_dashboard_transport::Clock;
use tokio::sync::watch;

use super::gate::Visitor;
use super::id::PeerId;
use super::runtime::{PeerLink, PeerSnapshot, Redialed};
use super::store::{
    PeerEdit, PeerError, PeerStatus, PhoneRemoval, Regenerated, Removal, SavedPhones, ShownList,
};
pub(crate) use super::trusted::NetworkPatch;
use super::trusted::{lan_name, NetworkSettings, TrustedPeer, TrustedPhone};
use crate::ask_user::{
    Answer, AppRoute, AskUser, Dialogs, LanguageSource, QuestionId, QuestionText,
};

pub(crate) mod text;

pub(crate) use text::quote;

/// A pending request expires after this.
pub(crate) const REQUEST_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// At most this many agent requests wait at once — the system questions (one per kind) are not counted.
pub(crate) const MAX_PENDING: usize = 8;
/// [`Approvals::stop`] waits at most this for an answer being applied.
const STOP_WAIT: Duration = Duration::from_secs(3);
/// A system question put off ("later") is asked again after this. Agent requests have no such hold (ADR-0467).
const NOT_NOW_HOLD: Duration = Duration::from_secs(10 * 60);

/// Who calls a `peer.*` or `phone.*` command — the typed caller as the peer module sees it (no agent-crate types here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PeerCaller {
    /// The PC app's live connection — the person at this PC.
    Human,
    /// A phone's connection: a person too, but what of these commands a phone may call was decided before (`phone::rights`), and it never sees
    ///   the open questions (ADR-0553 decision 4).
    Phone,
    Agent(Requester),
}

/// The agent behind a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Requester {
    /// The agent id (its token's identity).
    pub(crate) id: String,
    /// Its roster name when the call came in.
    pub(crate) name: Option<String>,
}

/// A trust change an agent may only request (ADR-0394 decision 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Add(TrustedPeer),
    SetNetwork(NetworkPatch),
    /// A new identity key — or, while the adopt question is open, a fresh one instead of adopting.
    RegenerateKey,
    /// A rename (with an address change, if one came along).
    Edit {
        id: PeerId,
        edit: PeerEdit,
    },
}

/// The kind of a request — its `peer.list` word, also the dialog rate key (`Question::kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Add,
    SetNetwork,
    /// A network change naming only `enabled: true` — turning on connecting with other PCs.
    Enable,
    RegenerateKey,
    Rename,
    AcceptList,
    Adopt,
}

impl Kind {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::SetNetwork => "setNetwork",
            Self::Enable => "enable",
            Self::RegenerateKey => "regenerateKey",
            Self::Rename => "rename",
            Self::AcceptList => "acceptList",
            Self::Adopt => "adopt",
        }
    }
}

impl Change {
    pub(crate) fn kind(&self) -> Kind {
        match self {
            Self::Add(_) => Kind::Add,
            Self::SetNetwork(patch) if patch.is_enable_only() => Kind::Enable,
            Self::SetNetwork(_) => Kind::SetNetwork,
            Self::RegenerateKey => Kind::RegenerateKey,
            Self::Edit { .. } => Kind::Rename,
        }
    }
}

/// The trust operations an approved change applies to — production = [`PeerLink`]. ★Blocking★ (disk, DPAPI): call off the async tasks.
pub(crate) trait TrustOps: Send + Sync {
    fn snapshot(&self) -> PeerSnapshot;
    fn ensure_identity(&self) -> Result<PeerId, PeerError>;
    /// Returns the entry token of the insertion ([`PeerLink::add`]).
    fn add(&self, peer: TrustedPeer) -> Result<String, PeerError>;
    fn edit(&self, id: &PeerId, edit: PeerEdit) -> Result<(), PeerError>;
    fn remove(&self, id: &PeerId) -> Result<Removal, PeerError>;
    /// [`TrustOps::remove`] only while the PC is listed by the insertion `entry` names ([`PeerLink::remove_entry`]).
    fn remove_entry(&self, id: &PeerId, entry: &str) -> Result<Removal, PeerError>;
    /// Merges, checks and saves under the store lock; returns the settings it found.
    fn patch_network(&self, patch: &NetworkPatch) -> Result<NetworkSettings, PeerError>;
    /// [`TrustOps::patch_network`] for an approved request asked from `asked` while this PC's ID was `asked_id` — one that would
    ///   start something its question did not show is refused (`NotAsShown`), nothing written (`trusted::check_as_asked`).
    fn patch_network_as_asked(
        &self,
        patch: &NetworkPatch,
        asked: &NetworkSettings,
        asked_id: Option<PeerId>,
    ) -> Result<NetworkSettings, PeerError>;
    /// Ignores a PC or a phone that tried to connect until the daemon restarts — it narrows, never a trust change ([`PeerLink::ignore`]).
    fn ignore(&self, visitor: Visitor, id: &PeerId) -> Result<(), PeerError>;
    fn add_phone(&self, phone: TrustedPhone) -> Result<(), PeerError>;
    fn rename_phone(&self, id: &PeerId, name: String) -> Result<(), PeerError>;
    fn remove_phone(&self, id: &PeerId) -> Result<PhoneRemoval, PeerError>;
    /// Returns the settings it found ([`PeerLink::switch_phones_on`]).
    fn switch_phones_on(&self) -> Result<NetworkSettings, PeerError>;
    /// The inner answer is the save's; access is off either way ([`PeerLink::switch_phones_off`]).
    fn switch_phones_off(&self) -> Result<Result<(), PeerError>, PeerError>;
    fn regenerate(&self) -> Result<Regenerated, PeerError>;
    /// `shown` = the list the answered question showed — another one is refused (`NotAsShown`), nothing written.
    fn accept_list(&self, shown: &ShownList) -> Result<(), PeerError>;
    /// `shown` = the phones the answered question showed — as [`TrustOps::accept_list`].
    fn adopt(&self, machine: &str, shown: &SavedPhones) -> Result<(), PeerError>;
    fn start_fresh(&self) -> Result<PeerId, PeerError>;
    /// Asks a listed PC's dialing to try now — not a trust change ([`PeerLink::redial`]).
    fn redial(&self, id: &PeerId) -> Result<Redialed, PeerError>;
}

impl TrustOps for PeerLink {
    fn snapshot(&self) -> PeerSnapshot {
        PeerLink::snapshot(self)
    }
    fn ensure_identity(&self) -> Result<PeerId, PeerError> {
        PeerLink::ensure_identity(self)
    }
    fn add(&self, peer: TrustedPeer) -> Result<String, PeerError> {
        PeerLink::add(self, peer)
    }
    fn edit(&self, id: &PeerId, edit: PeerEdit) -> Result<(), PeerError> {
        PeerLink::edit(self, id, edit)
    }
    fn remove(&self, id: &PeerId) -> Result<Removal, PeerError> {
        PeerLink::remove(self, id)
    }
    fn remove_entry(&self, id: &PeerId, entry: &str) -> Result<Removal, PeerError> {
        PeerLink::remove_entry(self, id, entry)
    }
    fn patch_network(&self, patch: &NetworkPatch) -> Result<NetworkSettings, PeerError> {
        PeerLink::patch_network(self, patch)
    }
    fn patch_network_as_asked(
        &self,
        patch: &NetworkPatch,
        asked: &NetworkSettings,
        asked_id: Option<PeerId>,
    ) -> Result<NetworkSettings, PeerError> {
        PeerLink::patch_network_as_asked(self, patch, asked, asked_id)
    }
    fn ignore(&self, visitor: Visitor, id: &PeerId) -> Result<(), PeerError> {
        PeerLink::ignore(self, visitor, id)
    }
    fn add_phone(&self, phone: TrustedPhone) -> Result<(), PeerError> {
        PeerLink::add_phone(self, phone)
    }
    fn rename_phone(&self, id: &PeerId, name: String) -> Result<(), PeerError> {
        PeerLink::rename_phone(self, id, name)
    }
    fn remove_phone(&self, id: &PeerId) -> Result<PhoneRemoval, PeerError> {
        PeerLink::remove_phone(self, id)
    }
    fn switch_phones_on(&self) -> Result<NetworkSettings, PeerError> {
        PeerLink::switch_phones_on(self)
    }
    fn switch_phones_off(&self) -> Result<Result<(), PeerError>, PeerError> {
        PeerLink::switch_phones_off(self)
    }
    fn regenerate(&self) -> Result<Regenerated, PeerError> {
        PeerLink::regenerate(self)
    }
    fn accept_list(&self, shown: &ShownList) -> Result<(), PeerError> {
        PeerLink::accept_list(self, shown)
    }
    fn adopt(&self, machine: &str, shown: &SavedPhones) -> Result<(), PeerError> {
        PeerLink::adopt(self, machine, shown)
    }
    fn start_fresh(&self) -> Result<PeerId, PeerError> {
        PeerLink::start_fresh(self)
    }
    fn redial(&self, id: &PeerId) -> Result<Redialed, PeerError> {
        PeerLink::redial(self, id)
    }
}

/// Where the trust operations come from — the daemon's peer link once it has started (it starts after the command table exists).
pub(crate) trait TrustSource: Send + Sync {
    fn ops(&self) -> Option<&dyn TrustOps>;
}

impl<T: TrustOps> TrustSource for OnceLock<T> {
    fn ops(&self) -> Option<&dyn TrustOps> {
        self.get().map(|ops| ops as &dyn TrustOps)
    }
}

/// What a new-key change does, decided by the peer state: while the adopt question is open, a fresh identity and an empty trusted list
///   instead of adopting (the identity under the other machine id stays); otherwise a new key that replaces this PC's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyChange {
    Fresh,
    NewKey,
}

impl KeyChange {
    pub(crate) fn of(status: &PeerStatus) -> Self {
        match status {
            PeerStatus::AdoptOrFresh { .. } => Self::Fresh,
            _ => Self::NewKey,
        }
    }
}

/// The new-key operation a question written from `snapshot` shows — a new key while the state is not known.
fn key_shown(snapshot: Option<&PeerSnapshot>) -> KeyChange {
    snapshot.map_or(KeyChange::NewKey, |s| KeyChange::of(&s.status))
}

/// Performs exactly `key` — the store refuses it (`NotOffered`, nothing written) when the state no longer offers it.
fn make_key(ops: &dyn TrustOps, key: KeyChange) -> Result<Applied, PeerError> {
    match key {
        KeyChange::Fresh => ops.start_fresh().map(Applied::Fresh),
        KeyChange::NewKey => ops.regenerate().map(Applied::Regenerated),
    }
}

/// What an applied change did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Applied {
    Done,
    /// A new key replaced the old one — every other PC must remove the old ID and pair again.
    Regenerated(Regenerated),
    /// A fresh identity instead of adopting another machine's.
    Fresh(PeerId),
    /// An approved network request was applied, but these fields it names had changed since it was asked — its values replaced them.
    NetworkMoved(Vec<&'static str>),
}

/// Applies a change (a human's direct call, or an approved request) to the state of this moment. A network change is merged with the
///   settings of that moment, checked and saved in one store step (`PeerStore::patch_network`) — a concurrent change to another field
///   is kept.
pub(crate) fn apply(ops: &dyn TrustOps, change: &Change) -> Result<Applied, PeerError> {
    match change {
        Change::Add(peer) => ops.add(peer.clone()).map(|_| Applied::Done),
        Change::SetNetwork(patch) => ops.patch_network(patch).map(|_| Applied::Done),
        Change::Edit { id, edit } => ops.edit(id, edit.clone()).map(|()| Applied::Done),
        Change::RegenerateKey => make_key(ops, KeyChange::of(&ops.snapshot().status)),
    }
}

/// Why an agent's request was not recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The user refused this agent for the run ([`Decision::DenyAndStop`]).
    Stopped,
    /// [`MAX_PENDING`] requests already wait.
    Full,
    /// The daemon is shutting down.
    Stopping,
    /// A network change while the current settings are not known.
    NetworkUnknown,
}

/// A recorded request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Requested {
    pub(crate) id: String,
    /// An identical request was already pending — that one stands.
    pub(crate) existing: bool,
}

/// A human's decision on a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    Approve,
    /// The adopt question only: a fresh identity instead of the saved one.
    StartFresh,
    Deny,
    /// `peer.deny --stop_asking true`: refuses that agent, or the system question, until the daemon restarts.
    DenyAndStop,
}

/// What answering a request did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answered {
    Applied(Applied),
    /// Approved, but the change was refused when applied — the request is consumed.
    Failed(PeerError),
    /// An approved request that would now do something else than its question showed (`now`): nothing was applied, the request is
    ///   consumed, and `again` is the same change asked again from the state now.
    Reasked {
        now: Moved,
        again: Result<Requested, Refusal>,
    },
    Denied,
    /// "Later" on the accept question: still listed, asked again when its hold ends.
    PutOff,
}

/// What approving a request would do now instead of what its question showed ([`Answered::Reasked`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moved {
    /// A new-key request: the other operation.
    Key(KeyChange),
    /// A network request: something would come into use that was not shown as in use (`trusted::check_as_asked`).
    Network,
}

/// Why an answer found nothing to answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoRequest {
    /// No pending request has that id — answered already, expired, dropped ([`Approvals::sync_state`], [`Decision::DenyAndStop`]), or never made.
    Unknown,
    /// The peer link has not started, so nothing can be applied (the request stays).
    NotRunning,
    /// "Start fresh" answers only the adopt question (the request stays).
    NotAdopt,
    /// The answer names another asking than the one listed now — it was put off, asked again or rewritten since (the request stays as it
    ///   is).
    Changed,
}

/// One pending request as `peer.list` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingRow {
    pub(crate) id: String,
    /// The number of this asking — an answer may name it (module head).
    pub(crate) presentation: QuestionId,
    pub(crate) kind: Kind,
    /// One line saying what is asked (outside strings quoted and made visible).
    pub(crate) summary: String,
    /// `None` for a system question.
    pub(crate) agent: Option<Requester>,
    pub(crate) origin: Option<String>,
    pub(crate) asked_at: SystemTime,
    /// `None` = stands while the state needs it.
    pub(crate) expires_in: Option<Duration>,
    /// The question exactly as the dialog shows it, in the user's UI language now (ADR-0406) — the app shows the same content.
    pub(crate) text: QuestionText,
    /// The same question in fields (ADR-0549 decision 2).
    pub(crate) wording: text::Wording,
    /// The user put it off; it is asked again when the hold ends (ADR-0549 decision 6).
    pub(crate) put_off: bool,
    /// The one request the seam shows in the app now (its popup — ADR-0468 d2).
    pub(crate) popup: bool,
}

/// A question the peer state raises, with what it showed of the list a yes puts to use. Two are the same question only when they show the same.
// ADR-0552 decision 3
#[derive(Debug, Clone, PartialEq, Eq)]
enum SystemKey {
    AcceptList(ShownList),
    Adopt { machine: String, saved: SavedPhones },
}

#[derive(Debug, Clone)]
enum Asked {
    Change {
        change: Change,
        agent: Requester,
        origin: Option<String>,
        /// The network settings the question showed as "from" — compared again when a network request is applied.
        network_then: Option<NetworkSettings>,
        /// This PC's ID then — the LAN name the question showed may be `PC-` + its end (`trusted::NameBasis`).
        id_then: Option<PeerId>,
        /// A new-key request: the operation its question showed — the only one approving it performs.
        key_then: Option<KeyChange>,
    },
    System(SystemKey),
}

/// What a "not this run" holds back — the adopt question as a whole, not one machine id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Hold {
    AcceptList,
    Adopt,
}

impl SystemKey {
    fn hold(&self) -> Hold {
        match self {
            SystemKey::AcceptList(_) => Hold::AcceptList,
            SystemKey::Adopt { .. } => Hold::Adopt,
        }
    }

    fn kind(&self) -> Kind {
        match self {
            SystemKey::AcceptList(_) => Kind::AcceptList,
            SystemKey::Adopt { .. } => Kind::Adopt,
        }
    }
}

#[derive(Debug, Clone)]
struct Request {
    id: String,
    /// This asking's number, the seam's and the one answers name — drawn anew whenever the question is put off, asked again or rewritten.
    question: QuestionId,
    /// The question as it was asked (every language).
    text: text::Worded,
    asked: Asked,
    summary: String,
    at: Instant,
    at_wall: SystemTime,
    /// Put off until then: listed, but not open at the seam.
    put_off: Option<Instant>,
}

impl Request {
    fn expired(&self, now: Instant) -> bool {
        matches!(self.asked, Asked::Change { .. }) && now >= self.at + REQUEST_TTL
    }
}

#[derive(Default)]
struct Inner {
    /// Oldest first.
    pending: Vec<Request>,
    next_question: QuestionId,
    /// Agents whose gated calls are refused until the daemon restarts.
    stopped: HashSet<String>,
    /// System questions not asked again this run.
    held_back: HashSet<Hold>,
    /// Agent id → the PC whose mail most recently reached that agent this run.
    origins: HashMap<String, String>,
    /// Lowercase PC name → the ID that held it, as seen this run — an add of that name for another ID says so.
    seen_names: HashMap<String, PeerId>,
}

impl Inner {
    fn see(&mut self, snapshot: &PeerSnapshot) {
        for row in &snapshot.peers {
            self.seen_names
                .insert(row.peer.name.to_lowercase(), row.peer.id);
        }
    }
}

/// The approvals (module head).
pub(crate) struct Approvals {
    inner: Mutex<Inner>,
    /// The stop gate. Every answer and request holds the read side from its check through its apply; [`Approvals::stop`] raises
    ///   `stopping` first (nothing new gets through), then waits for the write side — an answer being applied — at most [`STOP_WAIT`].
    stopped: RwLock<()>,
    stopping: AtomicBool,
    ask: AskUser,
    ops: Arc<dyn TrustSource>,
    clock: Arc<dyn Clock>,
    /// The user's UI language — the app's copy of a question ([`PendingRow::text`]) is in it, like the dialog.
    language: Arc<dyn LanguageSource>,
    changes: watch::Sender<u64>,
}

impl Approvals {
    /// Starts the seam — its dialog thread, and its app picker on `runtime` — with answers routed back here and every change of the
    ///   question the app shows ringing [`Approvals::changes`]; `language` = the user's UI language for the dialogs.
    pub(crate) fn start(
        ops: Arc<dyn TrustSource>,
        dialogs: Arc<dyn Dialogs>,
        app: Arc<dyn AppRoute>,
        language: Arc<dyn LanguageSource>,
        clock: Arc<dyn Clock>,
        runtime: &tokio::runtime::Handle,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me: &Weak<Self>| {
            let answers = me.clone();
            let shown = me.clone();
            let ask = AskUser::start(
                dialogs,
                app,
                language.clone(),
                clock.clone(),
                runtime,
                Box::new(move |question, answer| {
                    if let Some(approvals) = answers.upgrade() {
                        approvals.answer_question(question, answer);
                    }
                }),
                // ADR-0468 d3: signal only — this module's lock is not taken; the hub builds the rows (`popup`) and pushes them.
                Box::new(move || {
                    if let Some(approvals) = shown.upgrade() {
                        approvals.bump();
                    }
                }),
            );
            Self {
                inner: Mutex::new(Inner::default()),
                stopped: RwLock::new(()),
                stopping: AtomicBool::new(false),
                ask,
                ops,
                clock,
                language,
                changes: watch::channel(0).0,
            }
        })
    }

    /// The trust operations, once the peer link runs.
    pub(crate) fn ops(&self) -> Option<&dyn TrustOps> {
        self.ops.ops()
    }

    /// Ticks whenever the pending requests change — the app route broadcasts it beside [`PeerLink::changes`].
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// The app started or stopped taking the questions.
    pub(crate) fn route_changed(&self) {
        self.ask.route_changed();
    }

    /// Daemon shutdown, before the peer link stops: from now no answer or request gets through; waits at most [`STOP_WAIT`] for an
    ///   answer being applied (past it, that apply finishes on its own — the peer link refuses new trust operations once it stops), then
    ///   drops every request and ends the dialog thread (an open dialog is dismissed, bounded too). Not to be called from an answer.
    pub(crate) fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        let deadline = Instant::now() + STOP_WAIT;
        loop {
            match self.stopped.try_write() {
                Ok(_) | Err(TryLockError::Poisoned(_)) => break,
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => {
                    tracing::warn!(
                        wait_ms = STOP_WAIT.as_millis() as u64,
                        "an approved request was still being applied at shutdown — not waited for any longer"
                    );
                    break;
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        let questions: Vec<QuestionId> = lock(&self.inner)
            .pending
            .drain(..)
            .map(|r| r.question)
            .collect();
        for question in questions {
            self.ask.withdraw(question);
        }
        self.ask.stop();
        self.bump();
    }

    /// Records that a mail from `pc` reached the agent `agent_id` this run — the origin a later request of that agent names.
    pub(crate) fn note_mail_from(&self, agent_id: &str, pc: &str) {
        lock(&self.inner)
            .origins
            .insert(agent_id.to_string(), pc.to_string());
    }

    /// Tests: [`Approvals::request_seen`] with the peer state of this moment.
    #[cfg(test)]
    pub(crate) fn request(&self, change: Change, agent: Requester) -> Result<Requested, Refusal> {
        self.request_seen(change, agent, self.ops().map(|ops| ops.snapshot()))
    }

    /// Records an agent's request and asks the user — answered at once, never waiting for the human. `snapshot` = the peer state the
    ///   caller checked the change against: the question and a network request's "from" (`network_then`) are written from exactly that
    ///   state, never a later read. A network request whose state has no known settings is refused.
    pub(crate) fn request_seen(
        &self,
        change: Change,
        agent: Requester,
        snapshot: Option<PeerSnapshot>,
    ) -> Result<Requested, Refusal> {
        if matches!(change, Change::SetNetwork(_))
            && snapshot.as_ref().and_then(|s| s.network.as_ref()).is_none()
        {
            return Err(Refusal::NetworkUnknown);
        }
        let now = self.clock.now();
        let stopped = read(&self.stopped);
        if self.stopping.load(Ordering::Acquire) {
            return Err(Refusal::Stopping);
        }
        let mut inner = lock(&self.inner);
        self.expire_locked(&mut inner, now);
        if let Some(snapshot) = &snapshot {
            inner.see(snapshot);
        }
        let origin = inner.origins.get(&agent.id).cloned();
        let requested = self.record_locked(
            &mut inner,
            change,
            agent,
            origin,
            snapshot.as_ref(),
            now,
            false,
        );
        drop(inner);
        drop(stopped);
        if matches!(
            requested,
            Ok(Requested {
                existing: false,
                ..
            })
        ) {
            self.bump();
        }
        requested
    }

    /// Records an agent's change and asks the user, the question written from `snapshot` — under this module's lock. Refused while that
    ///   agent is stopped or [`MAX_PENDING`] requests wait; an identical pending request stands instead. `again` = asked again by
    ///   [`Approvals::ask_again`] (the question says so).
    #[allow(clippy::too_many_arguments)]
    fn record_locked(
        &self,
        inner: &mut Inner,
        change: Change,
        agent: Requester,
        origin: Option<String>,
        snapshot: Option<&PeerSnapshot>,
        now: Instant,
        again: bool,
    ) -> Result<Requested, Refusal> {
        if inner.stopped.contains(&agent.id) {
            return Err(Refusal::Stopped);
        }
        if let Some(same) = inner
            .pending
            .iter()
            .find(|r| matches!(&r.asked, Asked::Change { change: c, .. } if *c == change))
        {
            return Ok(Requested {
                id: same.id.clone(),
                existing: true,
            });
        }
        let agent_requests = inner
            .pending
            .iter()
            .filter(|r| matches!(r.asked, Asked::Change { .. }))
            .count();
        if agent_requests >= MAX_PENDING {
            return Err(Refusal::Full);
        }
        let id = request_id(inner);
        let question = next_question(inner);
        let mut text = change_question(
            &change,
            snapshot,
            &inner.seen_names,
            &agent,
            origin.as_deref(),
            &id,
        );
        if again {
            text = text::asked_again(text);
        }
        let summary = change_summary(&change);
        tracing::info!(request = %id, kind = change.kind().word(), agent = %agent.id, "an agent asked for a trust change — waiting for the user's approval");
        let key_then = matches!(change, Change::RegenerateKey).then(|| key_shown(snapshot));
        inner.pending.push(Request {
            id: id.clone(),
            question,
            text: text.clone(),
            asked: Asked::Change {
                change,
                agent,
                origin,
                network_then: snapshot.and_then(|s| s.network.clone()),
                id_then: snapshot.and_then(|s| s.id),
                key_then,
            },
            summary,
            at: now,
            at_wall: SystemTime::now(),
            put_off: None,
        });
        self.ask.ask(question, text.question());
        Ok(Requested {
            id,
            existing: false,
        })
    }

    /// Asks an approved request's change again from `snapshot` after approving it found its operation changed — as a new request of the
    ///   same agent and origin, under the same refusals. ★The caller holds the read side of the stop gate★ (`answer`, `answer_question`
    ///   through `carry_out`), so [`Approvals::stop`] drops what this records.
    fn ask_again(
        &self,
        change: Change,
        agent: Requester,
        origin: Option<String>,
        snapshot: &PeerSnapshot,
    ) -> Result<Requested, Refusal> {
        if self.stopping.load(Ordering::Acquire) {
            return Err(Refusal::Stopping);
        }
        if matches!(change, Change::SetNetwork(_)) && snapshot.network.is_none() {
            return Err(Refusal::NetworkUnknown);
        }
        let now = self.clock.now();
        let mut inner = lock(&self.inner);
        self.expire_locked(&mut inner, now);
        inner.see(snapshot);
        let requested =
            self.record_locked(&mut inner, change, agent, origin, Some(snapshot), now, true);
        drop(inner);
        if matches!(
            requested,
            Ok(Requested {
                existing: false,
                ..
            })
        ) {
            self.bump();
        }
        requested
    }

    /// A human's answer by request id (`peer.approve` / `peer.deny`). Takes the request before applying it. `presentation` = the asking the
    ///   human saw ([`PendingRow::presentation`]) — checked under the lock, so it answers that one or nothing; `None` = whichever is listed.
    pub(crate) fn answer(
        &self,
        id: &str,
        decision: Decision,
        presentation: Option<QuestionId>,
    ) -> Result<Answered, NoRequest> {
        let now = self.clock.now();
        let stopped = read(&self.stopped);
        if self.stopping.load(Ordering::Acquire) {
            return Err(NoRequest::Unknown);
        }
        let request = {
            let mut inner = lock(&self.inner);
            self.expire_locked(&mut inner, now);
            let Some(at) = inner.pending.iter().position(|r| r.id == id) else {
                return Err(NoRequest::Unknown);
            };
            if presentation.is_some_and(|seen| seen != inner.pending[at].question) {
                return Err(NoRequest::Changed);
            }
            if decision == Decision::StartFresh
                && !matches!(
                    inner.pending[at].asked,
                    Asked::System(SystemKey::Adopt { .. })
                )
            {
                return Err(NoRequest::NotAdopt);
            }
            if matches!(decision, Decision::Approve | Decision::StartFresh) && self.ops().is_none()
            {
                return Err(NoRequest::NotRunning);
            }
            self.consume(&mut inner, at, decision, now)
        };
        self.ask.withdraw(request.question);
        self.bump();
        let answered = self.carry_out(&request, decision);
        drop(stopped);
        Ok(answered)
    }

    /// The dialog's answer to the question it showed — the same consume, then the same application. The adopt question's third
    ///   choice is "start fresh".
    fn answer_question(&self, question: QuestionId, answer: Answer) {
        let now = self.clock.now();
        let stopped = read(&self.stopped);
        if self.stopping.load(Ordering::Acquire) {
            return;
        }
        let (request, decision) = {
            let mut inner = lock(&self.inner);
            self.expire_locked(&mut inner, now);
            let Some(at) = inner.pending.iter().position(|r| r.question == question) else {
                return;
            };
            let decision = match (answer, &inner.pending[at].asked) {
                (Answer::Approve, _) => Decision::Approve,
                (Answer::Deny, _) => Decision::Deny,
                (Answer::Third, Asked::System(SystemKey::Adopt { .. })) => Decision::StartFresh,
                // No other question has a third choice; one would do the least.
                (Answer::Third, _) => Decision::Deny,
            };
            if matches!(decision, Decision::Approve | Decision::StartFresh) && self.ops().is_none()
            {
                // Cannot happen once questions exist (the peer link starts before any is asked); the request stays for the app.
                tracing::warn!(request = %inner.pending[at].id, "an approval came while the peer link is not running — the request stays");
                return;
            }
            (self.consume(&mut inner, at, decision, now), decision)
        };
        self.bump();
        let answered = self.carry_out(&request, decision);
        drop(stopped);
        match answered {
            Answered::Failed(e) => {
                tracing::warn!(request = %request.id, "an approved request could not be applied: {e}")
            }
            outcome => {
                tracing::info!(request = %request.id, ?outcome, "the user answered a request in the approval dialog")
            }
        }
    }

    /// Takes the request at `at` out of the pending ones and records what a deny means — under the lock. ★The accept question put off
    ///   stays listed★ under a new number, so a late answer to the question as it was asked finds nothing.
    fn consume(&self, inner: &mut Inner, at: usize, decision: Decision, now: Instant) -> Request {
        if decision == Decision::Deny
            && matches!(
                inner.pending[at].asked,
                Asked::System(SystemKey::AcceptList(_))
            )
        {
            let question = next_question(inner);
            let listed = &mut inner.pending[at];
            let answered = listed.clone();
            listed.question = question;
            listed.put_off = Some(now + NOT_NOW_HOLD);
            return answered;
        }
        let request = inner.pending.remove(at);
        match (&request.asked, decision) {
            // ADR-0467: a plain deny of an agent's request records nothing — no per-agent cooldown.
            (_, Decision::Approve | Decision::StartFresh)
            | (Asked::Change { .. }, Decision::Deny) => {}
            (Asked::Change { agent, .. }, Decision::DenyAndStop) => {
                inner.stopped.insert(agent.id.clone());
                // The user asked not to hear from this agent again — its other requests go too.
                let theirs: Vec<QuestionId> = inner
                    .pending
                    .iter()
                    .filter(
                        |r| matches!(&r.asked, Asked::Change { agent: a, .. } if a.id == agent.id),
                    )
                    .map(|r| r.question)
                    .collect();
                inner.pending.retain(|r| !theirs.contains(&r.question));
                for question in theirs {
                    self.ask.withdraw(question);
                }
            }
            // The adopt question's third answer is "start fresh", so its deny is "not this run" (asked again at the next start).
            (Asked::System(key), Decision::Deny | Decision::DenyAndStop) => {
                inner.held_back.insert(key.hold());
            }
        }
        request
    }

    /// Applies an approved request (outside the lock).
    fn carry_out(&self, request: &Request, decision: Decision) -> Answered {
        if decision == Decision::Deny
            && matches!(request.asked, Asked::System(SystemKey::AcceptList(_)))
        {
            tracing::info!(request = %request.id, "the user put a question off");
            return Answered::PutOff;
        }
        if matches!(decision, Decision::Deny | Decision::DenyAndStop) {
            tracing::info!(request = %request.id, "the user denied a request");
            return Answered::Denied;
        }
        let Some(ops) = self.ops() else {
            return Answered::Failed(PeerError::Blocked(
                "the peer link is not running".to_string(),
            ));
        };
        if let Asked::Change {
            change: Change::RegenerateKey,
            agent,
            origin,
            key_then: Some(shown),
            ..
        } = &request.asked
        {
            return match make_key(ops, *shown) {
                Ok(applied) => Answered::Applied(applied),
                Err(PeerError::NotOffered(why)) => {
                    let snapshot = ops.snapshot();
                    let now = KeyChange::of(&snapshot.status);
                    if now == *shown {
                        Answered::Failed(PeerError::NotOffered(why))
                    } else {
                        let again = self.ask_again(
                            Change::RegenerateKey,
                            agent.clone(),
                            origin.clone(),
                            &snapshot,
                        );
                        reasked(request, Moved::Key(now), again)
                    }
                }
                Err(e) => Answered::Failed(e),
            };
        }
        let applied = match (&request.asked, decision) {
            (Asked::System(SystemKey::Adopt { .. }), Decision::StartFresh) => {
                ops.start_fresh().map(Applied::Fresh)
            }
            (
                Asked::Change {
                    change: Change::SetNetwork(patch),
                    network_then,
                    id_then,
                    ..
                },
                _,
            ) => match network_then {
                Some(asked) => ops.patch_network_as_asked(patch, asked, *id_then),
                None => ops.patch_network(patch),
            }
            .map(|found| {
                // Without the settings the question showed, every named field counts as moved — never a silent `Done`.
                let moved = match network_then {
                    Some(then) => patch.moved(then, &found),
                    None => patch.named(),
                };
                if moved.is_empty() {
                    Applied::Done
                } else {
                    tracing::warn!(request = %request.id, ?moved, "an approved network request replaced settings changed since it was asked");
                    Applied::NetworkMoved(moved)
                }
            }),
            (Asked::Change { change, .. }, _) => apply(ops, change),
            (Asked::System(SystemKey::AcceptList(shown)), _) => {
                ops.accept_list(shown).map(|()| Applied::Done)
            }
            (Asked::System(SystemKey::Adopt { machine, saved }), _) => {
                ops.adopt(machine, saved).map(|()| Applied::Done)
            }
        };
        match (applied, &request.asked) {
            (Ok(applied), _) => Answered::Applied(applied),
            (
                Err(PeerError::NotAsShown(why)),
                Asked::Change {
                    change,
                    agent,
                    origin,
                    ..
                },
            ) => {
                tracing::info!(request = %request.id, "an approved network request is not what its question showed any more: {why}");
                let again = self.ask_again(
                    change.clone(),
                    agent.clone(),
                    origin.clone(),
                    &ops.snapshot(),
                );
                reasked(request, Moved::Network, again)
            }
            (Err(e), _) => Answered::Failed(e),
        }
    }

    /// The pending requests, oldest first (expired ones dropped).
    pub(crate) fn pending(&self) -> Vec<PendingRow> {
        let now = self.clock.now();
        // Read before this module's lock — the source takes its own.
        let lang = self.language.language();
        let mut inner = lock(&self.inner);
        self.expire_locked(&mut inner, now);
        // Under this module's lock (then the seam's — the lock order), so the flag and the rows are of one moment.
        let popup = self.ask.app_showing();
        inner
            .pending
            .iter()
            .map(|r| {
                let wording = r.text.wording(lang);
                let (kind, agent, origin, expires_in) = match &r.asked {
                    Asked::Change {
                        change,
                        agent,
                        origin,
                        ..
                    } => (
                        change.kind(),
                        Some(agent.clone()),
                        origin.clone(),
                        Some((r.at + REQUEST_TTL).saturating_duration_since(now)),
                    ),
                    Asked::System(key) => (key.kind(), None, None, None),
                };
                PendingRow {
                    id: r.id.clone(),
                    presentation: r.question,
                    kind,
                    summary: r.summary.clone(),
                    agent,
                    origin,
                    asked_at: r.at_wall,
                    expires_in,
                    text: wording.finished(),
                    wording: wording.clone(),
                    put_off: r.put_off.is_some(),
                    popup: popup == Some(r.question),
                }
            })
            .collect()
    }

    /// Drops expired requests (their dialogs are dismissed). The daemon calls it on a timer; every read and answer calls it first.
    pub(crate) fn expire(&self) {
        let now = self.clock.now();
        let mut inner = lock(&self.inner);
        self.expire_locked(&mut inner, now);
    }

    fn expire_locked(&self, inner: &mut Inner, now: Instant) {
        let expired: Vec<QuestionId> = inner
            .pending
            .iter()
            .filter(|r| r.expired(now))
            .map(|r| r.question)
            .collect();
        if expired.is_empty() {
            return;
        }
        inner.pending.retain(|r| !r.expired(now));
        for question in expired {
            self.ask.withdraw(question);
        }
        tracing::info!("a trust-change request expired unanswered");
        self.bump();
    }

    /// Keeps the open questions in step with the peer state: the agents' requests to change a listed PC ([`Approvals::sync_edits`]), and the
    ///   system questions. Asks or withdraws the system questions the state needs now: accept the trusted list while it was changed outside Engram or
    ///   is damaged; adopt while this account's identity is found under another machine id — one question, the first machine id
    ///   (sorted) whose identity can be adopted, else the first, unless the user put the adopt question off for this run. A pending one whose
    ///   list is not the one the state has now goes, and a new one is asked. A question put off is asked again once its hold ended. The daemon
    ///   calls it on every peer-state change and on its timer.
    pub(crate) fn sync_state(&self, snapshot: &PeerSnapshot) {
        self.sync_edits();
        let now = self.clock.now();
        let mut inner = lock(&self.inner);
        inner.see(snapshot);
        let wanted: Vec<(SystemKey, usize)> = match &snapshot.status {
            PeerStatus::ListChangedOutside | PeerStatus::ListCorrupt(_) => snapshot
                .list_to_accept
                .clone()
                .map(|shown| (SystemKey::AcceptList(shown), 0))
                .into_iter()
                .collect(),
            PeerStatus::AdoptOrFresh { machines } => {
                let mut machines = machines.clone();
                machines.sort();
                let others = machines.len().saturating_sub(1);
                // One that cannot be adopted now must not hide one that can: no other answer of its question gets to that one.
                let adoptable = |machine: &String| {
                    !matches!(
                        snapshot.saved_phones.get(machine),
                        Some(SavedPhones::Unreadable(_))
                    )
                };
                if machines.iter().any(adoptable) {
                    machines.retain(adoptable);
                }
                // A pending adopt question stays the one asked while its machine is still offered.
                let asked = inner.pending.iter().find_map(|r| match &r.asked {
                    Asked::System(SystemKey::Adopt { machine, .. })
                        if machines.contains(machine) =>
                    {
                        Some(machine.clone())
                    }
                    _ => None,
                });
                let pick = asked.or_else(|| {
                    (!inner.held_back.contains(&Hold::Adopt))
                        .then(|| machines.first().cloned())
                        .flatten()
                });
                pick.map(|machine| {
                    let saved = snapshot
                        .saved_phones
                        .get(&machine)
                        .cloned()
                        .unwrap_or(SavedPhones::Damaged);
                    (SystemKey::Adopt { machine, saved }, others)
                })
                .into_iter()
                .collect()
            }
            _ => Vec::new(),
        };
        let mut changed = false;
        let stale: Vec<QuestionId> = inner
            .pending
            .iter()
            .filter(
                |r| matches!(&r.asked, Asked::System(key) if !wanted.iter().any(|(k, _)| k == key)),
            )
            .map(|r| r.question)
            .collect();
        if !stale.is_empty() {
            inner.pending.retain(|r| !stale.contains(&r.question));
            for question in stale {
                self.ask.withdraw(question);
            }
            changed = true;
        }
        for (key, others) in wanted {
            let listed = inner
                .pending
                .iter()
                .position(|r| matches!(&r.asked, Asked::System(k) if *k == key));
            if let Some(at) = listed {
                if inner.pending[at].put_off.is_some_and(|until| until <= now) {
                    let question = next_question(&mut inner);
                    let listed = &mut inner.pending[at];
                    listed.question = question;
                    listed.put_off = None;
                    tracing::info!(request = %listed.id, "a question the user put off is asked again");
                    self.ask.ask(listed.question, listed.text.question());
                    changed = true;
                }
                continue;
            }
            if inner.held_back.contains(&key.hold()) {
                continue;
            }
            let id = request_id(&inner);
            let question = next_question(&mut inner);
            let (text, summary) = system_question(&key, others, &id);
            tracing::info!(request = %id, kind = key.kind().word(), "the peer state needs a human's answer — asking");
            inner.pending.push(Request {
                id,
                question,
                text: text.clone(),
                asked: Asked::System(key),
                summary,
                at: now,
                at_wall: SystemTime::now(),
                put_off: None,
            });
            self.ask.ask(question, text.question());
            changed = true;
        }
        drop(inner);
        if changed {
            self.bump();
        }
    }

    /// The agents' requests to change a listed PC, against the list now: one whose PC is gone or already has every value asked for is dropped,
    ///   its question withdrawn; one whose question would now show other values ("from") is asked again under a new number, keeping its id
    ///   and its time — never under the old number, or a dialog still showing the old text would answer it. Nothing changes while the list
    ///   is not usable: its rows are not known to be the user's then.
    /// ★Judges only the requests that waited before it reads the state★ — a state older than a request would drop it for a PC listed since. One
    ///   that came in between waits for the next call.
    // T-338
    fn sync_edits(&self) {
        let now = self.clock.now();
        let waiting: Vec<String> = lock(&self.inner)
            .pending
            .iter()
            .filter(|r| {
                !r.expired(now)
                    && matches!(
                        r.asked,
                        Asked::Change {
                            change: Change::Edit { .. },
                            ..
                        }
                    )
            })
            .map(|r| r.id.clone())
            .collect();
        if waiting.is_empty() {
            return;
        }
        let Some(snapshot) = self.ops().map(|ops| ops.snapshot()) else {
            return;
        };
        if snapshot.status != PeerStatus::Ready {
            return;
        }
        let mut inner = lock(&self.inner);
        let inner = &mut *inner;
        let mut changed = false;
        for id in waiting {
            // Answered meanwhile.
            let Some(at) = inner.pending.iter().position(|r| r.id == id) else {
                continue;
            };
            let Asked::Change {
                change,
                agent,
                origin,
                ..
            } = &inner.pending[at].asked
            else {
                continue;
            };
            let Change::Edit { id: pc, edit } = change else {
                continue;
            };
            let listed = snapshot.peers.iter().find(|row| row.peer.id == *pc);
            if !listed.is_some_and(|row| edit.changes(&row.peer)) {
                tracing::info!(request = %id, %pc, listed = listed.is_some(), "a request to change a PC has nothing left to change — dropped");
                let dropped = inner.pending.remove(at);
                self.ask.withdraw(dropped.question);
                changed = true;
                continue;
            }
            let text = change_question(
                change,
                Some(&snapshot),
                &inner.seen_names,
                agent,
                origin.as_deref(),
                &id,
            );
            if text == inner.pending[at].text {
                continue;
            }
            tracing::info!(request = %id, %pc, "the PC a request would change was changed meanwhile — asked again");
            let question = next_question(inner);
            let request = &mut inner.pending[at];
            let old = std::mem::replace(&mut request.question, question);
            request.text = text;
            self.ask.withdraw(old);
            self.ask.ask(question, request.text.question());
            changed = true;
        }
        if changed {
            self.bump();
        }
    }

    fn bump(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }
}

/// The dialog thread ends with the approvals (it holds only a weak handle back). No wait here: the last handle may drop on that thread.
impl Drop for Approvals {
    fn drop(&mut self) {
        self.ask.stop_now();
    }
}

/// How often [`follow`] drops expired requests and asks questions put off again without a state change.
const FOLLOW_TICK: Duration = Duration::from_secs(60);

/// Keeps the open questions in step with the peer state and drops expired requests — on every change of the state and on a timer;
///   runs until its task is aborted (daemon shutdown).
pub(crate) async fn follow(link: PeerLink, approvals: Arc<Approvals>) {
    let mut changes = link.changes();
    let mut tick = tokio::time::interval(FOLLOW_TICK);
    loop {
        approvals.sync_state(&link.snapshot());
        approvals.expire();
        tokio::select! {
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            _ = tick.tick() => {}
        }
    }
}

/// An approval that applied nothing because the request moved — logged, with how asking it again went.
fn reasked(request: &Request, now: Moved, again: Result<Requested, Refusal>) -> Answered {
    match &again {
        Ok(asked) => {
            tracing::info!(request = %request.id, again = %asked.id, existing = asked.existing, ?now, "an approved request would now do something else — nothing applied, asked again")
        }
        Err(refusal) => {
            tracing::info!(request = %request.id, ?refusal, ?now, "an approved request would now do something else — nothing applied, not asked again")
        }
    }
    Answered::Reasked { now, again }
}

fn next_question(inner: &mut Inner) -> QuestionId {
    inner.next_question += 1;
    inner.next_question
}

/// A request id — 12 random hex digits, so an answer meant for a request of an earlier run (or a stale screen) does not hit a new one.
fn request_id(inner: &Inner) -> String {
    loop {
        let mut bytes = [0u8; 6];
        let id = match getrandom::getrandom(&mut bytes) {
            Ok(()) => engram_dashboard_base::text::hex_lower(&bytes),
            // No OS randomness: still unique within this run; only the cross-run property is lost.
            Err(_) => format!("{:012x}", inner.next_question + 1),
        };
        if !inner.pending.iter().any(|r| r.id == id) {
            return id;
        }
    }
}

/// One line for `peer.list`.
fn change_summary(change: &Change) -> String {
    match change {
        // The ID grouped as the dialog shows it — an unbroken 64-digit run would also overflow a narrow card.
        Change::Add(peer) => format!("add PC {} ({})", quote(&peer.name), peer.id.grouped()),
        Change::SetNetwork(patch) if patch.is_enable_only() => {
            "turn on connecting with other PCs".to_string()
        }
        Change::SetNetwork(_) => "change the network settings".to_string(),
        Change::RegenerateKey => "make a new identity key for this PC".to_string(),
        Change::Edit { id, edit } => match &edit.name {
            Some(name) => format!("rename PC {} to {}", id.grouped(), quote(name)),
            None => format!("change PC {}", id.grouped()),
        },
    }
}

/// The question for an agent's change, from `snapshot` — the state it was checked against, or the one it is asked again from.
fn change_question(
    change: &Change,
    snapshot: Option<&PeerSnapshot>,
    seen_names: &HashMap<String, PeerId>,
    agent: &Requester,
    origin: Option<&str>,
    request: &str,
) -> text::Worded {
    let current_network = snapshot.and_then(|s| s.network.clone()).unwrap_or_default();
    // The name Local network would announce after approving — shown wherever the question shows that method starting.
    let announced = match change {
        Change::SetNetwork(patch) => lan_name(
            &patch.applied_to(&current_network),
            snapshot.and_then(|s| s.computer_name.as_deref()),
            snapshot.and_then(|s| s.id),
        ),
        _ => None,
    };
    let asked = match change {
        Change::Add(peer) => text::Asked::Add {
            peer,
            knocked: snapshot.is_some_and(|s| s.knocked(&peer.id)),
            name_was: seen_names
                .get(&peer.name.to_lowercase())
                .copied()
                .filter(|held| *held != peer.id),
        },
        Change::SetNetwork(patch) if patch.is_enable_only() => text::Asked::Enable {
            from: &current_network,
            lan_name: announced.as_deref(),
        },
        Change::SetNetwork(patch) => text::Asked::SetNetwork {
            from: &current_network,
            patch,
            lan_name: announced.as_deref(),
        },
        Change::RegenerateKey => text::Asked::RegenerateKey {
            instead_of_adopting: key_shown(snapshot) == KeyChange::Fresh,
            phones: snapshot.is_some_and(|s| !s.phones.is_empty()),
        },
        Change::Edit { id, edit } => {
            let row = snapshot.and_then(|s| s.peers.iter().find(|row| row.peer.id == *id));
            text::Asked::Rename {
                id: *id,
                from_name: row.map(|row| row.peer.name.as_str()),
                to_name: edit.name.as_deref(),
                from_address: row.and_then(|row| row.peer.address),
                to_address: edit.address,
            }
        }
    };
    text::change_question(&asked, &agent.id, agent.name.as_deref(), origin, request)
}

/// ★Written from `key` alone★ — what it shows is what a yes hands back.
fn system_question(key: &SystemKey, others: usize, request: &str) -> (text::Worded, String) {
    match key {
        SystemKey::AcceptList(shown) => (
            text::accept_list_question(
                shown.corrupt,
                &shown.list.peers,
                &shown.list.phones,
                Some(&shown.list.network),
                request,
            ),
            "accept the trusted list as it is now".to_string(),
        ),
        SystemKey::Adopt { machine, saved } => (
            text::adopt_question(machine, others, saved, request),
            format!(
                "adopt the identity saved under machine id {} (or start fresh)",
                quote(machine)
            ),
        ),
    }
}

#[cfg(test)]
mod tests;
