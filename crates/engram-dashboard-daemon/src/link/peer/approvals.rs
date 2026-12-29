//! Approvals — the trust changes an agent may only request and the questions a human answers about the peer state, asked through the
//!   daemon's one "ask the user" seam ([`crate::ask_user`]).
//!
//! What is held here (memory only — a restart drops every request):
//! - ★Pending requests★: a gated change ([`Change`]) an agent asked for, with the agent, the time and a best-effort origin ("after mail
//!   from `<pc>`" — a hint for the human, not a security boundary). At most [`MAX_PENDING`]; a request identical to a pending one is not
//!   added twice; each expires after [`REQUEST_TTL`]. A deny records nothing for that agent — its next request is recorded and asked
//!   again (ADR-0467); `peer.deny --stop_asking true` refuses that agent's gated calls until the daemon restarts (a command only, no
//!   question offers it — ADR-0549). With no per-agent guard
//!   left, the seam's pace is what keeps an agent loop from popping a question per request, on either route (head of [`crate::ask_user`],
//!   ADR-0586 decision 7). The peer state lists every request at once — agent requests capped by [`MAX_PENDING`], plus the system questions
//!   below (one per kind, not counted in that cap). A network change holds only the fields asked for and is merged
//!   with the settings of the moment it is applied, under the store lock, so approving it later never undoes a change to another field;
//!   a named field that moved since the request is reported ([`Applied::NetworkMoved`]). A new-key request replaces only the ID this PC had when
//!   its question was written; for another one nothing is applied and it is asked again from the state now ([`Answered::Reasked`]) — one yes never
//!   makes a second new ID. A network change that would now put
//!   something into use its question did not show as in use (`trusted::check_as_asked`) goes the same way. A request to change a listed PC
//!   follows that PC while it waits ([`Approvals::sync_state`]): a question whose "from" values moved is asked again as the same request, and
//!   one with nothing left to change is dropped — as an expired one, the agent learns it from `peer.list` only.
//! - ★System questions★ derived from the peer state: the trusted-list accept question (changed outside Engram, or damaged) and the
//!   adopt question (this account's identity under another machine id — one machine id at a time, so planted files cannot open a dialog
//!   each). ★While the state needs a human, exactly one is listed★ (ADR-0586 decision 3): no answer but the one that ends the state takes it out for
//!   longer than that answer is applied. A no only silences it — it stays listed, marked, and can still be answered there, but the seam does not have it, so
//!   neither the popup nor the dialog shows or counts it: "later" on the accept question for [`NOT_NOW_HOLD`], `--stop_asking` and every no to
//!   the adopt question until the daemon restarts ([`PutOff`]). ★The silence is the kind's, not one request's★: a question written anew meanwhile is silent
//!   from the start.
//!   ★A yes binds to what that question showed★ (ADR-0552 decision 3): both questions keep the list they were written from ([`SystemKey`]) and
//!   hand it back with the yes; the store takes that list or none. When the state shows another one, the question is replaced by a new one, a
//!   question put off included. The adopt question's third answer = "Start with a new ID" (a new identity instead of the saved one).
//! - ★While the state blocks the area ([`PeerStatus::blocks`]), an agent's request is listed but not asked★ (ADR-0586 decision 6), on neither route: it could not be
//!   applied, and it would lie over what ends the block. One being asked when the block begins is taken back unanswered; all are asked once it ended,
//!   written anew from the state then ([`Approvals::settle`]) — but a new-key request goes when this PC got a new ID meanwhile, which the agent learns
//!   from `peer.list` only. An
//!   approve meanwhile is refused and the request stays ([`NoRequest::Blocked`]), a deny works. The one exception is a new key while the key is
//!   unreadable: that is the way out ([`withheld`]).
//! - ★A PC that tried to connect raises no question★ (ADR-0506 decision 2): it is a knock row only — [Add] opens the add dialog,
//!   [Ignore] is `peer.ignore` — so nothing here derives a request from the knocks.
//!
//! ★Shutdown★ ([`Approvals::stop`]): every answer holds the read side of the stop gate from its consume through its apply; `stop` first
//!   lets nothing new through, then waits for the write side — an answer being applied — at most [`STOP_WAIT`], and drops every request.
//!
//! ★Every answer takes its request atomically before anything is applied★ — it is not listed any more, so a second answer, or one after
//!   expiry, finds nothing and is ignored; only a no to a system question leaves it listed. While a yes is applied its request keeps its place unseen
//!   ([`Request::applying`]): the same request made meanwhile is that one, none takes its slot, and no system question is written beside it. ★Each asking has its own number★
//!   ([`PendingRow::presentation`]): a no to a system question, every asking again and a question rewritten for a PC that changed draw a new one, and an
//!   answer that names an older number is refused ([`NoRequest::Changed`]), so a stale popup or dialog never answers the asking after the one it shows. Answers come from a
//!   human only: `peer.approve` / `peer.deny` from the app (a live shell connection — the command gate keeps agents out) or the OS
//!   dialog. The change is applied after the take, outside this module's lock (the trust operations are blocking).
//!
//! Lock order: the turn of [`Approvals::sync`], this module's lock, then the seam's (`AskUser::ask` / `withdraw`); the seam calls back without holding its lock. The
//!   peer state ([`TrustOps::snapshot`]) is read before this module's lock is taken.
//!
//! The question text is built here in every UI language ([`text`]) from the state at the time it is asked.

// T-338
// ADR-0394, ADR-0467, ADR-0549, ADR-0389, ADR-0372, ADR-0586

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
    Blocked, PeerEdit, PeerError, PeerStatus, PhoneRemoval, Regenerated, Removal, SavedPhones,
    ShownList,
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
/// The accept question put off ("later") is asked again after this. Agent requests have no such hold (ADR-0467).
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
    /// [`TrustOps::regenerate`] for an approved request asked while this PC's ID was `asked_id` — refused, nothing changed, while the state blocks
    ///   it and for another ID (`NotAsShown`), both checked in the same step as the change ([`PeerLink::regenerate_as_asked`]).
    fn regenerate_as_asked(&self, asked_id: Option<PeerId>) -> Result<Regenerated, PeerError>;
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
    fn regenerate_as_asked(&self, asked_id: Option<PeerId>) -> Result<Regenerated, PeerError> {
        PeerLink::regenerate_as_asked(self, asked_id)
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
    /// Not asked now: the state blocks it ([`PendingRow::waits_for_ready`]).
    pub(crate) waits_for_ready: bool,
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
    /// A no to a system question: it stays listed.
    PutOff(PutOff),
}

/// How long a system question put off is silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PutOff {
    /// It is asked again when [`NOT_NOW_HOLD`] ends.
    Later,
    /// It is not asked again until the daemon restarts.
    Run,
}

/// What approving a request would do now instead of what its question showed ([`Answered::Reasked`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moved {
    /// A new-key request: another ID than the one this PC had then would be replaced ([`TrustOps::regenerate_as_asked`]).
    Id,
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
    /// "Start with a new ID" answers only the adopt question (the request stays).
    NotAdopt,
    /// The answer names another asking than the one listed now — it was put off, asked again or rewritten since — or the request is about to be
    ///   asked, a block having just ended (the request stays).
    Changed,
    /// The state blocks the change, so approving it now applies nothing (the request stays).
    Blocked(PeerStatus),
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
    /// The user put this system question off (module head).
    pub(crate) put_off: Option<PutOff>,
    /// An agent's request the state blocks: it is asked once that ended (module head).
    pub(crate) waits_for_ready: bool,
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
        then: Then,
        /// Asked again after an approval that applied nothing ([`Approvals::ask_again`]) — its question says so however often it is written anew.
        again: bool,
    },
    System(SystemKey),
}

/// The state an agent's question was written from — what a yes to it is held against when it is applied. ★Always of the question's own text★: a
///   question written anew for a state takes both ([`Approvals::settle`]).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Then {
    /// The network settings the question showed as "from".
    network: Option<NetworkSettings>,
    /// This PC's ID — the LAN name the question showed may be `PC-` + its end (`trusted::NameBasis`), and a new key replaces this ID and no other.
    id: Option<PeerId>,
    /// [`PeerSnapshot::keys_made`].
    keys_made: u64,
}

impl Then {
    fn of(snapshot: Option<&PeerSnapshot>) -> Self {
        Self {
            network: snapshot.and_then(|s| s.network.clone()),
            id: snapshot.and_then(|s| s.id),
            keys_made: snapshot.map_or(0, |s| s.keys_made),
        }
    }
}

/// What a no to a system question silences — the kind as a whole, not one machine id or one state of the list.
// ADR-0586 decision 3
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Hold {
    AcceptList,
    Adopt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Silence {
    Until(Instant),
    Run,
}

impl Silence {
    fn holds(self, now: Instant) -> bool {
        match self {
            Self::Until(end) => now < end,
            Self::Run => true,
        }
    }

    fn put_off(self) -> PutOff {
        match self {
            Self::Until(_) => PutOff::Later,
            Self::Run => PutOff::Run,
        }
    }
}

/// Whether `status` keeps an agent's change from being asked and applied.
// ADR-0586 decision 6
fn withheld(status: &PeerStatus, change: &Change) -> bool {
    match change {
        Change::RegenerateKey => status.blocks_new_key_request(),
        _ => status.blocks(),
    }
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
    /// The seam has it. ★Only [`Approvals::settle`] decides it★; whoever takes the question from the seam otherwise clears it.
    forward: bool,
    /// Its yes is being applied, outside the lock. ★It stays here so that nothing takes its place meanwhile★ — its id, its change, its slot, and
    ///   for a system question that none is written — but it is not listed, asked or answered. Ends in [`Approvals::finish`].
    applying: bool,
    /// The question as it was asked (every language).
    text: text::Worded,
    asked: Asked,
    summary: String,
    at: Instant,
    at_wall: SystemTime,
}

impl Request {
    fn expired(&self, now: Instant) -> bool {
        matches!(self.asked, Asked::Change { .. }) && !self.applying && now >= self.at + REQUEST_TTL
    }

    /// A new-key request for which nothing is left to ask: this PC got a new ID after the question was written. Asked now, a yes would make a second.
    // ADR-0586 decision 6
    fn has_its_new_id(&self, snapshot: &PeerSnapshot) -> bool {
        matches!(
            &self.asked,
            Asked::Change { change: Change::RegenerateKey, then, .. } if snapshot.keys_made > then.keys_made
        )
    }
}

#[derive(Default)]
struct Inner {
    /// Oldest first.
    pending: Vec<Request>,
    next_question: QuestionId,
    /// Agents whose gated calls are refused until the daemon restarts.
    stopped: HashSet<String>,
    silenced: HashMap<Hold, Silence>,
    /// The peer state as last looked at; `None` = not yet.
    status: Option<PeerStatus>,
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

    /// Where the request `id` is listed; `None` also while its yes is being applied.
    fn position(&self, id: &str) -> Option<usize> {
        self.pending.iter().position(|r| r.id == id && !r.applying)
    }

    /// The request `id` while its yes is being applied.
    fn applying(&mut self, id: &str) -> Option<&mut Request> {
        self.pending.iter_mut().find(|r| r.id == id && r.applying)
    }

    /// Gives up the place the request `id` keeps while its yes is applied.
    fn release(&mut self, id: &str) {
        self.pending.retain(|r| r.id != id || !r.applying);
    }

    /// Whether `asked` is to be open at the seam.
    fn comes_forward(&self, asked: &Asked, now: Instant) -> bool {
        match asked {
            Asked::System(key) => !self
                .silenced
                .get(&key.hold())
                .is_some_and(|silence| silence.holds(now)),
            Asked::Change { change, .. } => !self
                .status
                .as_ref()
                .is_some_and(|status| withheld(status, change)),
        }
    }
}

/// The approvals (module head).
pub(crate) struct Approvals {
    inner: Mutex<Inner>,
    /// Held from a read of the peer state until what follows from it is done, so a state read earlier never comes after a later one; also while a
    ///   request is recorded, so the state it is asked from after a block is never older than the one it was written from.
    turn: Mutex<()>,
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
                turn: Mutex::new(()),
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
    ///   caller checked the change against: the question and a network request's "from" ([`Then::network`]) are written from exactly that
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
        let turn = lock(&self.turn);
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
        drop(turn);
        if matches!(
            requested,
            Ok(Requested {
                existing: false,
                ..
            })
        ) {
            self.bump();
            // The block may have ended since `snapshot`.
            self.look();
        }
        drop(stopped);
        requested
    }

    /// Records an agent's change and asks the user, the question written from `snapshot` — under this module's lock. Not asked while `snapshot` or
    ///   the state looked at last blocks it. Refused while that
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
                waits_for_ready: !same.forward && !same.applying,
            });
        }
        // One being applied keeps its slot: it may have to wait again.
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
        let text = change_question(
            &change,
            snapshot,
            &inner.seen_names,
            &agent,
            origin.as_deref(),
            &id,
            again,
        );
        let summary = change_summary(&change);
        tracing::info!(request = %id, kind = change.kind().word(), agent = %agent.id, "an agent asked for a trust change — waiting for the user's approval");
        let blocked = snapshot.is_some_and(|s| withheld(&s.status, &change));
        let asked = Asked::Change {
            change,
            agent,
            origin,
            then: Then::of(snapshot),
            again,
        };
        let forward = !blocked && inner.comes_forward(&asked, now);
        if forward {
            self.ask.ask(question, text.question());
        }
        inner.pending.push(Request {
            id: id.clone(),
            question,
            forward,
            applying: false,
            text,
            asked,
            summary,
            at: now,
            at_wall: SystemTime::now(),
        });
        Ok(Requested {
            id,
            existing: false,
            waits_for_ready: !forward,
        })
    }

    /// Asks the change of `request`, which is being applied, again from `snapshot` after approving it found that it would do something else — as a
    ///   new request of the same agent and origin, under the same refusals, in the place `request` kept. ★The caller holds the read side of the stop
    ///   gate★ (`answer`, `answer_question` through `carry_out`), so [`Approvals::stop`] drops what this records.
    fn ask_again(
        &self,
        request: &str,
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
        let turn = lock(&self.turn);
        let mut inner = lock(&self.inner);
        self.expire_locked(&mut inner, now);
        inner.see(snapshot);
        // In one step with the new one, so nothing takes the slot between them.
        inner.release(request);
        let requested =
            self.record_locked(&mut inner, change, agent, origin, Some(snapshot), now, true);
        drop(inner);
        drop(turn);
        if matches!(
            requested,
            Ok(Requested {
                existing: false,
                ..
            })
        ) {
            self.bump();
            // As in [`Approvals::request_seen`].
            self.look();
        }
        requested
    }

    /// The status an approval would meet now; `None` for a no, and while the peer link does not run.
    fn status_for(&self, decision: Decision) -> Option<PeerStatus> {
        matches!(decision, Decision::Approve | Decision::StartFresh)
            .then(|| self.ops().map(|ops| ops.snapshot().status))
            .flatten()
    }

    /// Whether a yes to an agent's `request` may be applied: it was asked, from a state that did not block it, and `status` does not block it now.
    ///   ★One that is not forward was written for another state★ — listed, but asked by nobody.
    // ADR-0586 decision 6
    fn may_apply(request: &Request, status: Option<&PeerStatus>) -> Result<(), NoRequest> {
        let Asked::Change { change, .. } = &request.asked else {
            return Ok(());
        };
        match status {
            Some(status) if withheld(status, change) => Err(NoRequest::Blocked(status.clone())),
            _ if !request.forward => Err(NoRequest::Changed),
            _ => Ok(()),
        }
    }

    /// After an approval of the request `id` was not carried out: asks what the state now lets come forward. Returns `why`, or that the request is gone
    ///   when it is.
    fn not_applied(&self, id: &str, why: NoRequest) -> NoRequest {
        self.bump();
        self.look();
        match lock(&self.inner).position(id) {
            Some(_) => why,
            None => NoRequest::Unknown,
        }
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
        let status = self.status_for(decision);
        let request = {
            let mut inner = lock(&self.inner);
            self.expire_locked(&mut inner, now);
            let Some(at) = inner.position(id) else {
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
            if matches!(decision, Decision::Approve | Decision::StartFresh) {
                if self.ops().is_none() {
                    return Err(NoRequest::NotRunning);
                }
                if let Err(why) = Self::may_apply(&inner.pending[at], status.as_ref()) {
                    drop(inner);
                    return Err(self.not_applied(id, why));
                }
            }
            self.consume(&mut inner, at, decision, now)
        };
        self.ask.withdraw(request.question);
        self.bump();
        let answered = self.carry_out(&request, decision);
        let answered = self.finish(&request, answered);
        drop(stopped);
        answered
    }

    /// Ends the place a request kept while its yes was applied ([`Request::applying`]) — after [`Approvals::carry_out`], with what came of it. The request
    ///   goes, but for an agent's one that met a block between the look at the state and the store: that one waits again as it was, unless its agent was
    ///   stopped meanwhile. ★The caller holds the read side of the stop gate★.
    fn finish(&self, request: &Request, answered: Answered) -> Result<Answered, NoRequest> {
        let blocked = match (&request.asked, &answered) {
            (
                Asked::Change { agent, .. },
                Answered::Failed(PeerError::Blocked(Blocked::State(status))),
            ) => Some((agent, status)),
            _ => None,
        };
        {
            let mut inner = lock(&self.inner);
            // ADR-0586 decision 6: not used up.
            if let Some((agent, status)) = blocked.filter(|(a, _)| !inner.stopped.contains(&a.id)) {
                if let Some(kept) = inner.applying(&request.id) {
                    kept.applying = false;
                    tracing::info!(request = %request.id, agent = %agent.id, state = %status, "the state began to block an approved request — it waits again");
                    drop(inner);
                    return Err(self.not_applied(&request.id, NoRequest::Blocked(status.clone())));
                }
            }
            inner.release(&request.id);
        }
        if matches!(request.asked, Asked::System(_)) && !matches!(answered, Answered::PutOff(_)) {
            // ADR-0586 decision 3: no question was written while this one was applied, so what the state needs now is asked here — at once, not at the next
            //   change or tick.
            self.sync();
        }
        Ok(answered)
    }

    /// The dialog's answer to the question it showed — the same consume, then the same application. The adopt question's third
    ///   choice is "Start with a new ID".
    fn answer_question(&self, question: QuestionId, answer: Answer) {
        let now = self.clock.now();
        let stopped = read(&self.stopped);
        if self.stopping.load(Ordering::Acquire) {
            return;
        }
        let status = self.status_for(Decision::Approve);
        let (request, decision) = {
            let mut inner = lock(&self.inner);
            self.expire_locked(&mut inner, now);
            let asked = |r: &Request| r.question == question && !r.applying;
            let Some(at) = inner.pending.iter().position(asked) else {
                return;
            };
            let decision = match (answer, &inner.pending[at].asked) {
                (Answer::Approve, _) => Decision::Approve,
                (Answer::Deny, _) => Decision::Deny,
                (Answer::Third, Asked::System(SystemKey::Adopt { .. })) => Decision::StartFresh,
                // No other question has a third choice; one would do the least.
                (Answer::Third, _) => Decision::Deny,
            };
            if matches!(decision, Decision::Approve | Decision::StartFresh) {
                let id = inner.pending[at].id.clone();
                if self.ops().is_none() {
                    // Cannot happen once questions exist (the peer link starts before any is asked); the request stays for the app.
                    tracing::warn!(request = %id, "an approval came while the peer link is not running — the request stays");
                    inner.pending[at].forward = false;
                    return;
                }
                if let Err(why) = Self::may_apply(&inner.pending[at], status.as_ref()) {
                    tracing::info!(request = %id, ?why, "an approval came as the peer state blocks it — the request stays");
                    // The seam gave the question up with the click.
                    inner.pending[at].forward = false;
                    drop(inner);
                    self.not_applied(&id, why);
                    return;
                }
            }
            (self.consume(&mut inner, at, decision, now), decision)
        };
        self.bump();
        let answered = self.carry_out(&request, decision);
        let answered = self.finish(&request, answered);
        drop(stopped);
        match answered {
            Ok(Answered::Failed(e)) => {
                tracing::warn!(request = %request.id, "an approved request could not be applied: {e}")
            }
            outcome => {
                tracing::info!(request = %request.id, ?outcome, "the user answered a request in the approval dialog")
            }
        }
    }

    /// Takes the request at `at` for its answer — under the lock. ★A no leaves a system question listed★ under a new number, so a late answer to the
    ///   question as it was asked finds nothing. ★A yes leaves the request in its place, unlisted, until [`Approvals::finish`]★ ([`Request::applying`]).
    ///   A no to an agent's request takes it out.
    // ADR-0586 decision 3
    fn consume(&self, inner: &mut Inner, at: usize, decision: Decision, now: Instant) -> Request {
        if matches!(decision, Decision::Approve | Decision::StartFresh) {
            let taken = &mut inner.pending[at];
            let answered = taken.clone();
            taken.applying = true;
            taken.forward = false;
            return answered;
        }
        if let Asked::System(key) = &inner.pending[at].asked {
            let silence = silence_of(key, decision, now);
            let hold = key.hold();
            inner.silenced.insert(hold, silence);
            let question = next_question(inner);
            let listed = &mut inner.pending[at];
            let answered = listed.clone();
            listed.question = question;
            listed.forward = false;
            return answered;
        }
        // ADR-0467: a plain deny of an agent's request records nothing — no per-agent cooldown.
        let request = inner.pending.remove(at);
        if let (Asked::Change { agent, .. }, Decision::DenyAndStop) = (&request.asked, decision) {
            inner.stopped.insert(agent.id.clone());
            // The user asked not to hear from this agent again — its other requests go too, but for one being applied, which [`Approvals::finish`] ends.
            let theirs: Vec<QuestionId> = inner
                .pending
                .iter()
                .filter(|r| !r.applying)
                .filter(|r| matches!(&r.asked, Asked::Change { agent: a, .. } if a.id == agent.id))
                .map(|r| r.question)
                .collect();
            inner.pending.retain(|r| !theirs.contains(&r.question));
            for question in theirs {
                self.ask.withdraw(question);
            }
        }
        request
    }

    /// Applies an approved request (outside the lock).
    fn carry_out(&self, request: &Request, decision: Decision) -> Answered {
        if let (Asked::System(key), Decision::Deny | Decision::DenyAndStop) =
            (&request.asked, decision)
        {
            let put_off = silence_of(key, decision, self.clock.now()).put_off();
            tracing::info!(request = %request.id, ?put_off, "the user put a question off");
            return Answered::PutOff(put_off);
        }
        if matches!(decision, Decision::Deny | Decision::DenyAndStop) {
            tracing::info!(request = %request.id, "the user denied a request");
            return Answered::Denied;
        }
        let Some(ops) = self.ops() else {
            return Answered::Failed(PeerError::Blocked(Blocked::Other(
                "the peer link is not running".to_string(),
            )));
        };
        let applied = match (&request.asked, decision) {
            (Asked::System(SystemKey::Adopt { .. }), Decision::StartFresh) => {
                ops.start_fresh().map(Applied::Fresh)
            }
            (
                Asked::Change {
                    change: Change::SetNetwork(patch),
                    then,
                    ..
                },
                _,
            ) => match &then.network {
                Some(asked) => ops.patch_network_as_asked(patch, asked, then.id),
                None => ops.patch_network(patch),
            }
            .map(|found| {
                // Without the settings the question showed, every named field counts as moved — never a silent `Done`.
                let moved = match &then.network {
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
            (
                Asked::Change {
                    change: Change::RegenerateKey,
                    then,
                    ..
                },
                _,
            ) => ops.regenerate_as_asked(then.id).map(Applied::Regenerated),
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
                tracing::info!(request = %request.id, "an approved request is not what its question showed any more: {why}");
                let now = match change {
                    Change::RegenerateKey => Moved::Id,
                    _ => Moved::Network,
                };
                let again = self.ask_again(
                    &request.id,
                    change.clone(),
                    agent.clone(),
                    origin.clone(),
                    &ops.snapshot(),
                );
                reasked(request, now, again)
            }
            (Err(e), _) => Answered::Failed(e),
        }
    }

    /// The pending requests, oldest first (expired ones dropped), without one whose yes is being applied.
    pub(crate) fn pending(&self) -> Vec<PendingRow> {
        let now = self.clock.now();
        // Read before this module's lock — the source takes its own.
        let lang = self.language.language();
        let mut inner = lock(&self.inner);
        self.expire_locked(&mut inner, now);
        let inner = &*inner;
        // Under this module's lock (then the seam's — the lock order), so the flag and the rows are of one moment.
        let popup = self.ask.app_showing();
        inner
            .pending
            .iter()
            .filter(|r| !r.applying)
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
                    put_off: match &r.asked {
                        Asked::System(key) if !r.forward => Some(
                            inner
                                .silenced
                                .get(&key.hold())
                                .map_or(PutOff::Later, |silence| silence.put_off()),
                        ),
                        _ => None,
                    },
                    waits_for_ready: !r.forward && matches!(r.asked, Asked::Change { .. }),
                    // The app picker keeps one taken back until its next pass.
                    popup: r.forward && popup == Some(r.question),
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

    /// [`Approvals::sync_state`] with the state of this moment. The daemon calls it on every peer-state change and on its timer.
    pub(crate) fn sync(&self) {
        let _turn = lock(&self.turn);
        if let Some(snapshot) = self.ops().map(|ops| ops.snapshot()) {
            self.sync_state(&snapshot);
        }
    }

    /// Looks at the state of this moment only for what it lets come forward ([`Approvals::settle`]).
    fn look(&self) {
        let _turn = lock(&self.turn);
        let Some(snapshot) = self.ops().map(|ops| ops.snapshot()) else {
            return;
        };
        let now = self.clock.now();
        let mut inner = lock(&self.inner);
        inner.see(&snapshot);
        inner.status = Some(snapshot.status.clone());
        let moved = self.settle(&mut inner, &snapshot, now);
        drop(inner);
        if moved {
            self.bump();
        }
    }

    /// ★The one place that decides what the seam has★ — under the lock, with the state looked at last. Asks each listed question that is to come forward
    ///   now and takes back each that is not: an agent's request while the state blocks it, a system question while its kind is silent. Every asking
    ///   draws a new number. ★An agent's question that comes forward is written anew from `snapshot`★, text and what a yes is held against
    ///   ([`Then`]) alike: what was true during the block is not what the person agrees to after it; one with nothing left to ask goes
    ///   ([`Request::has_its_new_id`]). ★What comes forward here is opened at the seam in one step★ ([`AskUser::ask_together`]). Returns whether any moved.
    // ADR-0586 decisions 6 and 7
    fn settle(&self, inner: &mut Inner, snapshot: &PeerSnapshot, now: Instant) -> bool {
        let mut moved = false;
        let mut asked = Vec::new();
        let mut at = 0;
        while let Some(request) = inner.pending.get(at) {
            let forward = !request.applying && inner.comes_forward(&request.asked, now);
            if forward == request.forward {
                at += 1;
                continue;
            }
            moved = true;
            if forward && request.has_its_new_id(snapshot) {
                tracing::info!(request = %request.id, "a new-key request that waited out a block is dropped — this PC got a new ID meanwhile");
                inner.pending.remove(at);
                continue;
            }
            let written = match &request.asked {
                Asked::Change {
                    change,
                    agent,
                    origin,
                    again,
                    ..
                } if forward => Some(change_question(
                    change,
                    Some(snapshot),
                    &inner.seen_names,
                    agent,
                    origin.as_deref(),
                    &request.id,
                    *again,
                )),
                _ => None,
            };
            let question = next_question(inner);
            let request = &mut inner.pending[at];
            request.forward = forward;
            if let (Some(text), Asked::Change { then, .. }) = (written, &mut request.asked) {
                request.text = text;
                *then = Then::of(Some(snapshot));
            }
            if forward {
                request.question = question;
                tracing::info!(request = %request.id, "a waiting question is asked");
                asked.push((question, request.text.question()));
            } else {
                tracing::info!(request = %request.id, "a question is taken back unanswered");
                // ADR-0586 decision 6: only the state brings this about, never an agent.
                self.ask.recall(request.question);
            }
            at += 1;
        }
        if !asked.is_empty() {
            self.ask.ask_together(asked);
        }
        inner.silenced.retain(|_, silence| silence.holds(now));
        moved
    }

    /// Keeps the open questions in step with the peer state `snapshot`: the agents' requests to change a listed PC ([`Approvals::sync_edits`]), the
    ///   system questions, and what comes forward ([`Approvals::settle`]). The state needs one system question at most: accept the trusted list while it was changed
    ///   outside Engram or is damaged; adopt while this account's identity is found under another machine id — one question, the first machine id
    ///   (sorted) whose identity can be adopted, else the first. A pending one whose list is not the one the state has now goes, and a new one is
    ///   listed. ★None goes and none is written while the answer to one is being applied★ — [`Approvals::finish`] then comes here again.
    /// ★Production goes through [`Approvals::sync`]★, which keeps an older state from coming last.
    pub(crate) fn sync_state(&self, snapshot: &PeerSnapshot) {
        self.sync_edits();
        let now = self.clock.now();
        let mut inner = lock(&self.inner);
        inner.see(snapshot);
        inner.status = Some(snapshot.status.clone());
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
                asked
                    .or_else(|| machines.first().cloned())
                    .map(|machine| {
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
        let answering = inner
            .pending
            .iter()
            .any(|r| r.applying && matches!(r.asked, Asked::System(_)));
        let wanted = match answering {
            true => Vec::new(),
            false => wanted,
        };
        let mut changed = false;
        let stale: Vec<QuestionId> = inner
            .pending
            .iter()
            .filter(|r| !r.applying)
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
            let listed = |r: &Request| matches!(&r.asked, Asked::System(listed) if *listed == key);
            if inner.pending.iter().any(listed) {
                continue;
            }
            let id = request_id(&inner);
            let question = next_question(&mut inner);
            let (text, summary) = system_question(&key, others, &id);
            tracing::info!(request = %id, kind = key.kind().word(), "the peer state needs a human's answer");
            inner.pending.push(Request {
                id,
                question,
                forward: false,
                applying: false,
                text,
                asked: Asked::System(key),
                summary,
                at: now,
                at_wall: SystemTime::now(),
            });
            changed = true;
        }
        changed |= self.settle(&mut inner, snapshot, now);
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
            let Some(at) = inner.position(&id) else {
                continue;
            };
            let Asked::Change {
                change,
                agent,
                origin,
                again,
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
                *again,
            );
            if text == inner.pending[at].text {
                continue;
            }
            tracing::info!(request = %id, %pc, "the PC a request would change was changed meanwhile — asked again");
            let question = next_question(inner);
            let request = &mut inner.pending[at];
            let old = std::mem::replace(&mut request.question, question);
            request.text = text;
            if request.forward {
                // ★Withdrawn, not recalled★: an agent can change a PC's address, so the pause after a set must count this.
                self.ask.withdraw(old);
                self.ask.ask(question, request.text.question());
            }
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

/// The silence `decision`, a no, puts over the kind of `key`. The adopt question has no "later": a no to it is "not this run".
fn silence_of(key: &SystemKey, decision: Decision, now: Instant) -> Silence {
    match (key, decision) {
        (SystemKey::AcceptList(_), Decision::Deny) => Silence::Until(now + NOT_NOW_HOLD),
        _ => Silence::Run,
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
        approvals.sync();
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

/// The question for an agent's change, from `snapshot` — the state it was checked against, or the one it is written anew from; `again` = it says that
///   it is asked again and why.
fn change_question(
    change: &Change,
    snapshot: Option<&PeerSnapshot>,
    seen_names: &HashMap<String, PeerId>,
    agent: &Requester,
    origin: Option<&str>,
    request: &str,
    again: bool,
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
            instead_of_adopting: snapshot
                .is_some_and(|s| KeyChange::of(&s.status) == KeyChange::Fresh),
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
    let question = text::change_question(&asked, &agent.id, agent.name.as_deref(), origin, request);
    match again {
        true => text::asked_again(question),
        false => question,
    }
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
