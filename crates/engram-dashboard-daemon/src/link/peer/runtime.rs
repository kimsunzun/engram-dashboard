//! The running peer link — [`PeerLink`]: the trust operations over the peer state ([`PeerStore`]), the link endpoint's lifecycle, the
//!   accept gate, one transport registry of PeerWire links (dialing handles and accepted links) and the state `peer.list` and the app read.
//!   The endpoint serves two protocols: the link between PCs, whose links live here, and the phones' ([`PHONE_LINK_PROTOCOL`]), whose links
//!   are accepted here and handed to the daemon's connection server (`link::client`).
//!
//! Lifecycle (ADR-0389, ADR-0463, ADR-0552): the endpoint runs only while the peer status is ready (a loaded key, the identity not held by
//!   another copy, a verified list), PCs or phones may link and at least one connection method is on — whether or not anything is listed.
//!   Every trust operation re-publishes the state and the runtime brings the endpoint up, tears it down (the last switch going off closes the
//!   links with the short [`FLUSH`]; the list and the key stay), or restarts it when the identity or what the endpoint is built from changed
//!   ([`Want`]: the methods, the bound port, the active helper servers) — ★a rename on the same network is applied live, never a
//!   restart★. Building it runs the link adapter's check of the active helper URLs first — ★a refused URL is an endpoint error, never a
//!   fallback to n0's servers★ — and a bind failure (e.g. the port in use) is retried every [`BIND_RETRY`] (right after a restart, first
//!   quickly for about 3 s). The link book's duplicate evidence survives a restart. While the identity is only transiently unreadable,
//!   held by another copy, or the list file could not be read, the store is retried with a backoff.
//!
//! ★PCs off while phones keep the endpoint up★ is, for the PCs, the endpoint's end ([`Actor::stop_pcs`]): their links close with the same flush,
//!   nothing is dialed, their protocol is not offered any more, and one that still reaches the gate is told "going away" and makes no row. The
//!   rows there are of either kind are not shown while that kind may not link. A link of a PC stands on the switch and the list since it was let in,
//!   not on what they say when the actor looks ([`super::gate::PcCuts`]): off and on again closes it all the same.
//!   The phones' protocol is offered as long as the endpoint runs, whatever their switch says: a listed phone is told that access is off.
//!
//! ★A phone's rights end in memory before a link is cut and before a file is written★ (ADR-0552 decision 6): a removal and access going off
//!   narrow the published list, then mark the phone's admissions, then save ([`PeerLink::remove_phone`], [`PeerLink::switch_phones_off`]). The
//!   accept gate goes the other way round, it enters the admission and then asks the list ([`Core::gate_phone`]): whichever comes first, the link
//!   is refused or marked, and what the gate decided stays with that one admission to its end.
//! ★An endpoint that is to go down or restart lets nobody in from the moment that is decided★: the change is published as under way, every
//!   admission is marked, then it is saved ([`Core::leave`]). The gate of an endpoint asks whether what is published still wants that endpoint
//!   ([`Published::keeps`]), so it stays shut until the actor closed it, and opens again when the save failed. [`Actor::teardown`] marks once more.
//!
//! Around a running endpoint: its same-network events fill the nearby list ([`super::nearby`]; subscribed right after the bind, cleared
//!   with the endpoint) and, like the refused knocks at the accept gate, ring the change signal only through the network ring limiter
//!   ([`super::gate::NetRing`], ADR-0506); a change of this PC's own addresses makes the dialing handles waiting out a backoff dial now
//!   ([`RedialGate`], [`LinkBook::waiting_dials`]); each link-up, and the end of a PC's or a phone's last link, notes the time in the addresses
//!   file ([`super::addrs`], written on the blocking pool; ADR-0600 decision 3), and so are, a few times after a link-up, the other PC's direct
//!   addresses, which the next dials try ([`dial_addrs`]). How each link runs — directly, and at which address, or over a relay — is watched
//!   while the endpoint runs ([`Actor::read_paths`]) and shown on its row.
//!
//! Who does what:
//! - ★Trust operations are blocking★ (disk, DPAPI) — call them on the blocking pool; they finish without waiting for any link (endpoint and
//!   link results show in [`PeerLink::snapshot`]). The store's lock is held only by them and by the start-up load; nothing async takes it.
//! - ★Removal bites before the save★ (ADR-0390 decision 4): the PC leaves the published trust first, so the accept gate and the
//!   per-frame check refuse it at once, its links are cut as refused (no flush, no wait for acknowledgements), then the list is saved.
//! - One actor task owns the endpoint, the registry and the handles, and carries out the link book's decisions ([`super::book`]). One
//!   drain task per handle reads its inbox to the end (never awaiting a request): it checks every frame against the current trust,
//!   answers `Probe`, sends the acceptor's `Hello` when an accepted link comes up, records a `Duplicate` warning in the book, and hands
//!   events and a `ProbeAck` for an open probe to the actor ([`route`]) — so a broken peer repeating frames cannot fill the actor's
//!   queue. Mail and directory frames are handed on from there ([`super::mail`], [`super::directory`]): `Mail` to that PC's receive
//!   queue (run on the blocking pool, answered on the frame's own connection), `ReplyOverdue` to the host (id checked, at most
//!   [`MAX_OVERDUE_RUNNING`] per PC at once), directory frames from the PC's chosen link to its copy (a gap answered with `DirResync`),
//!   a `DirResync` with this PC's snapshot off the drain task, at most once per [`RESYNC_INTERVAL`] per link (a request from a link of a
//!   retired endpoint is not answered). ★Nothing is sent to a
//!   PC no longer trusted★ — a removal is published before the actor carries it out, so every sender checks trust itself.
//! - ★Mail and directory frames go on each PC's chosen link★ ([`Route`]): the actor re-reads the chosen links after every event; a
//!   newly chosen link first gets this PC's directory snapshot. The publisher task recomputes the directory when the host rings its
//!   bell (coalesced over [`COALESCE`]) and sends a delta — or a snapshot, one frame (ADR-0411) — on every chosen link; directory frames
//!   are only ever sent under the publisher's lock, so they go in the publisher's order. The actor also records each PC's chosen link
//!   in the copies, where a directory frame's link is checked — applying a frame never holds the link book.
//! - A PC's directory copy follows the PC, not a link: it is kept while the PC is offline (shown `disconnected`), dropped when the PC
//!   leaves the trusted list.
//! - Lock order: the store lock before the addresses book (a removal's clean-up) and before the verdict gate's write side, then the published state and the copies (a removal; a verdict holds
//!   the gate's read side over the trust check, the link book and the mail kernel's lock); the publisher before the routes; the link book
//!   before the copies (the rows) and before the addresses book, and the connected phones' lock before the addresses book (the end of a last link is
//!   noted as it leaves either: [`Core::end_links`], [`LinkedPhone`]); the store lock before the entry tokens; the addresses file's write lock before the addresses book. ★The
//!   published state is innermost★: trust is read again under the refused-knock list, the link book, the copies, the publisher and the
//!   addresses book, and nothing takes a lock while holding the published state. The knock list and the addresses book otherwise, the
//!   nearby list, the link paths, the endpoint view, the network ring limiter, the in-flight counts, the receive and overdue queues and the resync state
//!   are each taken alone and briefly (the handshake and the accept gate take theirs on transport tasks). The host's checks of directory rows run before
//!   the copies' lock is taken — again under it when this PC's agent ids changed in between. The PCs' cuts
//!   and the book of admissions are leaves; an admission's mark is held open over the connected phones' lock and the addresses book
//!   ([`Core::linked`]), and nothing marks under those.
//!
//! Not here: who may call which operation and asking a human (approvals), `peer.*` commands, and what mail means to the agents (the
//!   daemon's host behind [`MailInbox`]).

// ADR-0388, ADR-0389, ADR-0390, ADR-0391, ADR-0401, ADR-0411, ADR-0552

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use engram_dashboard_base::sync::{lock, read, write};
use engram_dashboard_protocol::{LAN_SERVICE, PHONE_LINK_MAX_MESSAGE_BYTES, PHONE_LINK_PROTOCOL};
use engram_dashboard_transport::iroh::{
    self as adapter, IrohAcceptPolicy, IrohConfig, IrohDialer, IrohEndpoint, IrohListener,
    IrohProtocol, LanConfig, LanEvent, LinkPath, LinkPaths,
};
use engram_dashboard_transport::{
    with_deadline, Accepted, Address, Clock, CloseCode, DialFailure, Dialer, GaveUpReason,
    Generation, Inbox, Incoming, LinkError, LinkRefusal, LinkRx, LinkTx, Listener, Pass, Peer,
    PeerId as Label, PeerState, Policy, ReconnectPolicy, Registry, SystemClock, TransportEvent,
};
use futures_util::future::BoxFuture;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use super::addrs::{self, AddrBook};
use super::book::{Action, CloseAs, Dir, LinkBook, LinkKey, Online, Warning};
use super::directory::{sort, Applied, Copies, DirectoryBell, Publish, Publisher, Report};
use super::gate::{Knock, Knocks, LogLine, NetRing, NotIgnored, PcCuts, Ring, Visitor};
use super::handshake::{HandshakeNotes, PeerHandshake, Role};
use super::id::PeerId;
use super::identity::Secret;
use super::mail::{
    mail_bytes, refuse_all, Inbound, Job, MailEnd, MailInbox, Refusal, IN_FLIGHT_CAP,
    MAIL_DEADLINE, MAX_MAIL_BYTES, MAX_MAIL_ROWS, MAX_OVERDUE_RUNNING, MAX_OVERDUE_WAITING,
};
use super::nearby::{Nearby, NearbyPc};
use super::store::{
    Blocked, ListUnderNewKey, NotRunning, PeerEdit, PeerError, PeerStatus, PeerStore, PhoneRemoval,
    Regenerated, Removal, SavedPhones, ShownList,
};
use super::trusted::{
    check_helpers, lan_name, BadValue, Helper, NetworkPatch, NetworkSettings, Permission,
    TrustedPeer, TrustedPhone,
};
use super::wire::{
    encoded_len, DirAgent, DirDelta, DirSnapshot, Instance, Mail, MailVerdict, PeerMsg, PeerWire,
    ALPN, MAX_FRAME_BYTES, PEER_WIRE_VERSION,
};
use crate::link::client::{refusal, PhoneGate, Phones};
use crate::phone::admission::{Admission, Mark, PhoneCut};

/// A bind that failed is tried again after this.
pub(crate) const BIND_RETRY: Duration = Duration::from_secs(60);
/// Right after an endpoint restart a failed bind is first retried this often, this many times (about 3 s) — the closed endpoint may
///   still hold the fixed port for a moment — before falling back to [`BIND_RETRY`].
const QUICK_BIND_RETRY: Duration = Duration::from_millis(250);
const QUICK_BIND_TRIES: u32 = 12;
/// [`PeerLink::stop`] waits at most this for the links and the endpoint to close; what is left is cut.
const STOP_DEADLINE: Duration = Duration::from_secs(3);
/// The store retry's backoff while the identity cannot be used for now.
const IDENTITY_RETRY_FIRST: Duration = Duration::from_secs(5);
const IDENTITY_RETRY_MAX: Duration = Duration::from_secs(5 * 60);
/// How long a stop or an endpoint restart lets the links send what they hold before they close.
const FLUSH: Duration = Duration::from_secs(2);
/// The accepting side: QUIC + TLS handshake, then the stream and preamble, then the `Hello` (the transport's auth deadline).
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const STREAM_ACCEPT_TIMEOUT: Duration = Duration::from_secs(10);
const ACCEPT_PERMITS: usize = 16;
/// Dialing (Reason Network `net.rs`: 20 s connect, backoff 2 → 60 s), without end (the shell link's rule, ADR-0346). A "not paired"
///   refusal is retried on the same schedule by the link book (`book::NOT_PAIRED_RETRY_BASE` / `_CAP` — change both together).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const BACKOFF_BASE: Duration = Duration::from_secs(2);
const BACKOFF_CAP: Duration = Duration::from_secs(60);
/// After a change of this PC's own addresses, the redial of the waiting PCs comes this much later (one change often arrives as several
///   address updates), and two such redials are at least [`REDIAL_GAP`] apart ([`RedialGate`]).
const REDIAL_SETTLE: Duration = Duration::from_secs(1);
const REDIAL_GAP: Duration = Duration::from_secs(10);
/// After a link comes up, the other PC's direct addresses are read at these delays — at once the link may still run over a relay
///   (iroh moves to a direct path once hole punching succeeds).
const ADDR_CHECKS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(10),
    Duration::from_secs(60),
];
/// [`PeerLink::redial`] waits at most this for the actor's answer (then it answers [`Blocked::Busy`] and the redial does not run).
const REDIAL_WAIT: Duration = Duration::from_secs(5);
/// Same-network events waiting for the actor at most ([`LanInbox`]).
const LAN_INBOX_CAP: usize = 64;

/// The refusal of an ignore of a listed PC or phone — nothing was changed.
pub(crate) fn trusted_not_ignored(visitor: Visitor, id: &PeerId) -> String {
    match visitor {
        Visitor::Pc => format!("PC {id} is on the trusted list — only a PC that tried to link without being on it can be ignored; nothing was changed (peer.remove removes a trusted PC)"),
        Visitor::Phone => format!("{id} is on the trusted list — only a phone that asked to connect without being on it can be ignored; nothing was changed (phone.remove removes a phone)"),
    }
}

/// The refusal of an ignore past [`super::gate::MAX_IGNORED`] — nothing was changed.
pub(crate) const IGNORED_FULL: &str = "too many PCs and phones are ignored this run — nothing was changed; restarting the daemon clears the list";

/// The publisher waits this long after a ring before it recomputes, so a burst of changes is one delta.
const COALESCE: Duration = Duration::from_millis(250);
/// A link's `DirResync` requests are answered at most this often (a snapshot can be large): requests arriving while an answer is due fold
///   into it; one arriving while an answer is being sent gets one more answer, an interval after it.
const RESYNC_INTERVAL: Duration = Duration::from_secs(1);
/// A PC's directory warnings (dropped rows, ids another PC also lists) are logged at most once per this window; the rest are counted
///   into the next line.
const DIR_WARN_WINDOW: Duration = Duration::from_secs(60);

/// The logical dial address of a listed PC — resolved to its key and current direct address at each dial ([`PeerDialer`]).
const DIAL_PREFIX: &str = "peer:";

/// `1` = the peer link of this dev daemon stays on this machine: bound to 127.0.0.1 and dialing nothing else, with no relay, no lookup server and no announcement, whatever its settings say. For an
/// emulator on the same PC, which reaches its loopback. ★Read in debug builds only★ — a release build has neither the name nor the way.
#[cfg(debug_assertions)]
const ENV_LOOPBACK: &str = "ENGRAM_DEV_PEER_LOOPBACK";

fn loopback_asked(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    #[cfg(debug_assertions)]
    let asked = env(ENV_LOOPBACK).is_some_and(|value| value == "1");
    #[cfg(not(debug_assertions))]
    let asked = {
        let _ = env;
        false
    };
    asked
}

/// How the endpoint binds, and what this machine is called.
#[derive(Debug, Clone)]
pub(crate) struct LinkSettings {
    /// The dev build's default port (data root `.engram-dev`) instead of release's.
    pub(crate) dev: bool,
    /// Bind 127.0.0.1 only and contact nothing outside — in-process tests and a dev daemon that asks for it ([`loopback_asked`]): nothing leaves the machine, no
    ///   firewall prompt.
    pub(crate) loopback_only: bool,
    /// The OS computer name, read once at start — the LAN name's default ([`lan_name`]); `None` = unknown.
    pub(crate) computer_name: Option<String>,
}

impl LinkSettings {
    /// A daemon's settings — the dev port in debug builds, which are the ones that run on `.engram-dev`.
    pub(crate) fn daemon() -> Self {
        Self::daemon_in(|name| std::env::var_os(name))
    }

    fn daemon_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Self {
        let computer_name = match engram_dashboard_platform::account::computer_name() {
            Ok(name) => Some(name),
            Err(e) => {
                tracing::debug!("the computer name could not be read — the LAN name falls back to the ID end: {e}");
                None
            }
        };
        Self {
            dev: Self::dev_build(),
            loopback_only: loopback_asked(env),
            computer_name,
        }
    }

    /// Whether this is a dev build (data root `.engram-dev`, the dev default port).
    pub(crate) fn dev_build() -> bool {
        cfg!(debug_assertions)
    }
}

/// The endpoint as `peer.list` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EndpointView {
    /// Not running — both switches or every connection method are off, or the peer status keeps the feature off (the status says which).
    Off,
    /// Running on these sockets.
    Up {
        addrs: Vec<SocketAddr>,
    },
    Error(EndpointError),
}

/// Why the endpoint is not running although it should.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EndpointError {
    /// A stored relay or address-lookup URL the link adapter refuses — the settings must change; n0's servers are never used instead.
    HelperRefused(BadValue),
    /// Binding failed (e.g. the port is in use) — retried every [`BIND_RETRY`]. Not shown during the quick retries right after an
    ///   endpoint closed to start another (about 3 s; it may hold the port a moment longer), nor when the settings wanted once the bind
    ///   failed differ from the ones it bound for — those are started instead ([`Actor::bring_up`]).
    Bind(BindFailure),
}

/// Why the endpoint could not bind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BindFailure {
    pub(crate) why: String,
    /// The port of External direct that another program holds. ★Only then★: any other port is the OS's own pick, and any other failure stays unnamed.
    // ADR-0586 decision 4
    pub(crate) port_in_use: Option<u16>,
}

impl BindFailure {
    /// `port` = the one it was to bind; 0 = the OS picks.
    fn of(error: &LinkError, port: u16) -> Self {
        Self {
            why: error.to_string(),
            port_in_use: (error.address_in_use && port != 0).then_some(port),
        }
    }
}

/// One listed PC as `peer.list` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerRow {
    pub(crate) peer: TrustedPeer,
    pub(crate) online: Online,
    pub(crate) warning: Option<Warning>,
    /// The copy of its agent directory, sorted by name — `None` = unknown this run (no copy since this daemon started).
    pub(crate) agents: Option<Vec<DirAgent>>,
    /// While it is linked, when a link last came up; else when the last one ended, or came up where the daemon died with it. Milliseconds since the Unix
    ///   epoch (the addresses file) — `None` = never linked, or its link was cut and is not closed yet, so when it ended is not noted.
    pub(crate) last_connected_ms: Option<i64>,
    /// How its live link runs now — `None` while it is not online or iroh has not said yet; ★never read as "over a relay"★.
    pub(crate) path: Option<LinkPath>,
}

/// One listed phone as `peer.list` and `phone.list` show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhoneRow {
    pub(crate) phone: TrustedPhone,
    pub(crate) connected: bool,
    /// As [`PeerRow::last_connected_ms`].
    pub(crate) last_connected_ms: Option<i64>,
}

/// The daemon's side of mail and the directory, handed to [`PeerLink::start`].
pub(crate) struct Host {
    pub(crate) mail: Arc<dyn MailInbox>,
    /// Rung by the daemon when this PC's directory may have changed.
    pub(crate) bell: DirectoryBell,
}

/// A PC's chosen link as mail and directory frames use it.
#[derive(Clone)]
struct Route {
    key: LinkKey,
    /// The endpoint the handle belongs to.
    epoch: u64,
    peer: Peer<PeerWire>,
    /// The other PC's run on that link.
    run: Instance,
}

/// How an inbound mail is answered: on the connection it came on.
struct Reply {
    peer: Peer<PeerWire>,
    generation: Generation,
}

/// Everything `peer.list` and the app read about the peer link.
#[derive(Debug, Clone)]
pub(crate) struct PeerSnapshot {
    pub(crate) status: PeerStatus,
    /// The store tries again by itself to get out of `status` ([`PeerStore::retries`]).
    pub(crate) retrying: bool,
    /// This PC's ID, once there is a key.
    pub(crate) id: Option<PeerId>,
    /// [`PeerStore::keys_made`].
    pub(crate) keys_made: u64,
    /// Why the local identity lock is not held although the key is loaded (an OS failure). Nothing shows or logs it yet.
    #[allow(dead_code)]
    pub(crate) lock_note: Option<String>,
    pub(crate) network: Option<NetworkSettings>,
    /// This PC's name on the same network ([`lan_name`]) — `None` while there is no ID or no known settings.
    pub(crate) name: Option<String>,
    /// The OS computer name read at start — the LAN name's default ([`LinkSettings::computer_name`]).
    pub(crate) computer_name: Option<String>,
    pub(crate) endpoint: EndpointView,
    pub(crate) peers: Vec<PeerRow>,
    pub(crate) phones: Vec<PhoneRow>,
    /// While the adopt question is open: per machine id, the phones its identity would let in ([`PeerStore::saved_phones`]).
    pub(crate) saved_phones: BTreeMap<String, SavedPhones>,
    /// While the list waits to be accepted: the list a yes would take ([`PeerStore::list_to_accept`]).
    pub(crate) list_to_accept: Option<ShownList>,
    /// PCs and phones refused at the accept gate this run, most recent first — never a listed one, and none of a kind that may not link now.
    pub(crate) knocks: Vec<Knock>,
    /// Every PC that tried to link while not listed this run, one without a row in `knocks` included: ignored since, or PCs may not link now.
    pub(crate) tried_pcs: Vec<PeerId>,
    /// Engram PCs on the same network, this PC and the listed PCs left out, most recently heard first — empty unless the endpoint
    ///   runs with Local network on and PCs may link.
    pub(crate) nearby: Vec<NearbyPc>,
}

impl PeerSnapshot {
    /// Whether the PC `id` tried to link while not listed this run.
    // ADR-0506 decision 4: ignoring a PC does not erase that it tried to link (the add question's note).
    pub(crate) fn knocked(&self, id: &PeerId) -> bool {
        self.tried_pcs.contains(id)
    }
}

/// The state the gate, the dialer and the runtime read — re-published after every trust operation.
#[derive(Clone)]
struct Published {
    status: PeerStatus,
    id: Option<PeerId>,
    keys_made: u64,
    peers: Vec<TrustedPeer>,
    phones: Vec<TrustedPhone>,
    saved_phones: BTreeMap<String, SavedPhones>,
    list_to_accept: Option<ShownList>,
    /// The store has something to try again ([`PeerStore::retries`]).
    retries: bool,
    network: Option<NetworkSettings>,
    /// An operation under way ends the running endpoint ([`Core::leave`]) — cleared when the operation is published.
    leaving: bool,
    /// A copy of the identity secret for the endpoint — zeroed when the last copy goes.
    key: Option<Arc<Secret>>,
    lock_note: Option<String>,
}

impl Published {
    fn of(store: &PeerStore) -> Self {
        Self {
            status: store.status(),
            id: store.id(),
            keys_made: store.keys_made(),
            peers: store.peers().to_vec(),
            phones: store.phones().to_vec(),
            saved_phones: store.saved_phones().clone(),
            list_to_accept: store.list_to_accept(),
            retries: store.retries(),
            network: store.network().cloned(),
            leaving: false,
            key: store
                .secret()
                .map(|secret| Arc::new(Secret::from_bytes(*secret.expose()))),
            lock_note: store.lock_note().map(str::to_string),
        }
    }

    /// A listed PC, trusted while the feature runs, and only with the `mail` permission. Whether PCs may link at all now is
    ///   [`Published::pcs_may_link`]'s: what a PC sent before the switch went off still counts while its links flush.
    fn trusted(&self, id: &PeerId) -> Option<&TrustedPeer> {
        if self.status != PeerStatus::Ready {
            return None;
        }
        self.peers
            .iter()
            .find(|p| p.id == *id && p.permission == Permission::Mail)
    }

    fn pcs_may_link(&self) -> bool {
        self.network
            .as_ref()
            .is_some_and(NetworkSettings::pcs_may_link)
    }

    /// May the phone `id` link now? A phone counts only while the feature runs; until it does again it is told to come back, never that it
    ///   was removed.
    // ADR-0552 decision 3, ADR-0554 decision 1
    fn phone_may_link(&self, id: &PeerId) -> Result<(), PhoneCut> {
        let Some(network) = self
            .network
            .as_ref()
            .filter(|_| self.status == PeerStatus::Ready)
        else {
            return Err(PhoneCut::GoingAway);
        };
        if !self.phones.iter().any(|phone| phone.id == *id) {
            return Err(PhoneCut::NotAdded);
        }
        if !network.phones_may_link() {
            return Err(PhoneCut::AccessOff);
        }
        Ok(())
    }

    /// May this kind link at all now?
    fn lets_in(&self, visitor: Visitor) -> bool {
        self.network.as_ref().is_some_and(|network| match visitor {
            Visitor::Pc => network.pcs_may_link(),
            Visitor::Phone => network.phones_may_link(),
        })
    }

    /// Is the endpoint built from `endpoint` still the wanted one? Not from the moment an operation that ends it began.
    fn keeps(&self, endpoint: &Want, dev: bool) -> bool {
        !self.leaving && self.want(dev).as_ref() == Some(endpoint)
    }

    /// A key on either list.
    fn lists(&self, id: &PeerId) -> bool {
        self.peers.iter().any(|peer| peer.id == *id)
            || self.phones.iter().any(|phone| phone.id == *id)
    }

    /// What the endpoint should be built from — `None` = no endpoint (`dev` = the dev build's default port).
    fn want(&self, dev: bool) -> Option<Want> {
        self.want_with(self.network.as_ref()?, dev)
    }

    /// [`Published::want`] with other settings.
    // ADR-0463 decision 1: a switch and a method, whether or not anything is listed.
    fn want_with(&self, network: &NetworkSettings, dev: bool) -> Option<Want> {
        if self.status != PeerStatus::Ready || self.key.is_none() || !network.endpoint_runs() {
            return None;
        }
        Some(Want {
            id: self.id?,
            listen_port: network.listen_port(dev),
            relay: network.active_relay().cloned(),
            address_lookup: network.active_lookup().cloned(),
            lan: network.lan,
        })
    }

    /// Why the link with other PCs is not running, from the saved settings — no saved settings count as down.
    // ADR-0519
    fn not_running(&self) -> NotRunning {
        match &self.network {
            Some(network) if !(network.pcs_may_link() && network.endpoint_runs()) => {
                NotRunning::Off
            }
            _ => NotRunning::Down,
        }
    }
}

/// What the running endpoint is built from — a change restarts it. ★Only what the endpoint uses★: a value kept while its method is off,
///   the LAN name (renamed live) and who may link ([`Running::pcs`]) are not here, so changing them restarts nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Want {
    id: PeerId,
    listen_port: u16,
    /// `None` = the role is off.
    relay: Option<Helper>,
    address_lookup: Option<Helper>,
    lan: bool,
}

/// What the accept gate decided about one link. It goes with that link to the actor ([`Accepted::take_pass`]), so what ends the decision in between
///   ends the link.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LetIn {
    /// Let in at this number of [`PcCuts`].
    Pc(u64),
    Phone(Admission),
}

/// The actor's mailbox. What comes from an endpoint or its links carries that endpoint's `epoch` — the actor drops a message of another
///   epoch, so a late event of a closed endpoint never touches the running one.
enum Msg {
    /// The published state changed.
    Changed,
    /// A PC was removed — close its links now (the save follows).
    Revoke(PeerId),
    /// A PC was added — re-arm the refused dialing handles.
    Rearm,
    Accepted {
        epoch: u64,
        accepted: Accepted,
    },
    Link {
        epoch: u64,
        key: LinkKey,
        event: LinkEvent,
    },
    /// The handle's inbox ended.
    Ended {
        epoch: u64,
        key: LinkKey,
    },
    Stop(oneshot::Sender<()>),
    /// A new deadline to schedule: the network ring limiter armed its trailing ring.
    Wake,
    /// Same-network events of that endpoint wait in [`Core::lan_inbox`] (one message per batch).
    Lan {
        epoch: u64,
    },
    /// This PC's own direct addresses changed.
    AddrsChanged {
        epoch: u64,
    },
    /// Dial `node` now ([`PeerLink::redial`]).
    Redial {
        node: PeerId,
        ask: RedialReply,
    },
    /// Tests: an address change of the running endpoint, whatever its epoch.
    #[cfg(test)]
    FakeAddrsChanged,
    /// Tests: a link of `PeerId` runs on that path now, as the endpoint would report it.
    #[cfg(test)]
    FakePath(PeerId, LinkPath),
    /// Tests: the actor waits on this before anything else (a stuck runtime).
    #[cfg(test)]
    Stall(oneshot::Receiver<()>),
    /// Tests: the actor says so on the first, then waits on the second — what it handled before is done, what comes after waits.
    #[cfg(test)]
    Hold(oneshot::Sender<()>, oneshot::Receiver<()>),
    /// Tests: the state of a PC's dialing handle.
    #[cfg(test)]
    DialState(PeerId, oneshot::Sender<Option<PeerState>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkEvent {
    Up,
    Down,
    Failed,
    GaveUp {
        rejected: bool,
    },
    ProbeAck(u64),
    /// A frame came from a PC no longer trusted.
    NotTrusted,
}

/// What a drain task does with one PeerWire message ([`route`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Routed {
    /// To the actor.
    Forward(LinkEvent),
    /// Answered on the same connection.
    Reply(PeerMsg),
    /// To that PC's receive queue.
    Mail(Mail),
    /// To the host.
    Overdue(String),
    /// To that PC's directory copy.
    Snapshot(DirSnapshot),
    Delta(DirDelta),
    /// Answered with this PC's directory on the same connection.
    Resync,
    /// The sending PC is no longer trusted — dropped, its links closed.
    NotTrusted,
    Drop,
}

/// What the actor, the trust operations, the gate, the dialer and the drain tasks share.
struct Core {
    store: Mutex<PeerStore>,
    published: RwLock<Arc<Published>>,
    book: Arc<Mutex<LinkBook>>,
    knocks: Mutex<Knocks>,
    /// What ended links with other PCs this run.
    pc_cuts: Mutex<PcCuts>,
    /// When the network's changes may ring the change signal ([`Core::ring_network`]).
    net_ring: Mutex<NetRing>,
    /// How each PC with an open link is reached, as the actor last read it ([`Actor::read_paths`]).
    paths: Mutex<HashMap<PeerId, LinkPath>>,
    /// Each listed PC's entry token — the insertion that listed it this run ([`PeerLink::add`]). ★Taken only under the store lock★, and
    ///   cleared by every operation that takes the list as a whole ([`PeerLink::replace_list`], [`Core::retry_store`]), so a token
    ///   always names the row the list has.
    entries: Mutex<HashMap<PeerId, String>>,
    /// Draws the entry tokens' fallback counter ([`entry_token`]).
    entry_seq: std::sync::atomic::AtomicU64,
    /// Engram PCs the running endpoint saw on the same network.
    nearby: Mutex<Nearby>,
    /// Same-network events waiting for the actor — bounded ([`LanInbox`]).
    lan_inbox: Mutex<LanInbox>,
    /// The last direct addresses and when each PC and phone was last linked, as in the addresses file.
    addrs: Mutex<AddrBook>,
    /// That file — `None` where no peer files can exist (nothing is written).
    addrs_path: Option<PathBuf>,
    /// Held across one write of the addresses file, so writes land in the order their text was taken. `true` = the last write of this run was made
    ///   ([`PeerLink::stop`]) and nothing writes the file any more. The next run may have it once that write has returned, not before.
    addrs_write: Mutex<bool>,
    endpoint: Mutex<EndpointView>,
    /// This daemon run — the `Hello` instance.
    instance: Instance,
    clock: Arc<dyn Clock>,
    settings: LinkSettings,
    tx: mpsc::UnboundedSender<Msg>,
    changes: watch::Sender<u64>,
    /// The actor task — aborted when a stop runs past [`STOP_DEADLINE`].
    actor: Mutex<Option<JoinHandle<()>>>,
    /// [`PeerLink::stop`] began — trust operations are refused from then on, so nothing (a late dialog answer, a command still on the
    ///   blocking pool) changes the files of a daemon that is shutting down.
    stopped: std::sync::atomic::AtomicBool,
    /// The daemon's side of mail and the directory — `None` = links only (mail is refused, the directory is empty).
    host: Option<Arc<dyn MailInbox>>,
    /// This PC's directory as published, and the order of directory frames (module head).
    publisher: Mutex<Publisher>,
    /// The trusted PCs' directories.
    copies: Mutex<Copies>,
    /// Each linked PC's chosen link (module head).
    routes: Mutex<HashMap<PeerId, Route>>,
    /// `Mail` requests waiting for a verdict, per PC.
    in_flight: Mutex<HashMap<PeerId, usize>>,
    /// [`IN_FLIGHT_CAP`] (tests lower it).
    in_flight_cap: std::sync::atomic::AtomicUsize,
    /// The phones' admissions and the door they are handed to.
    phones: Phones,
    /// The greeted links of the phones, by their admission's number.
    linked_phones: Mutex<HashMap<u64, (PeerId, Mark)>>,
    /// Inbound mail per PC (module head).
    inbound: Mutex<HashMap<PeerId, Inbound<Reply>>>,
    /// Draws each receive queue's and overdue queue's generation.
    inbound_gen: std::sync::atomic::AtomicU64,
    /// Overdue reports waiting for or being handed to the host, per PC ([`on_overdue`]).
    overdue: Mutex<HashMap<PeerId, OverdueQueue>>,
    /// ★The verdict gate★ — a verdict holds the read side from its trust check until the mail kernel has applied it; a revocation takes
    ///   the write side, so once it returns no verdict of the removed PC is applied any more (ADR-0390 d4).
    verdict_gate: RwLock<()>,
    /// The directory warning windows, per PC ([`DIR_WARN_WINDOW`]).
    dir_warns: Mutex<HashMap<PeerId, WarnWindow>>,
    /// Per link of the running endpoint: its `DirResync` answers.
    resyncs: Mutex<Resyncs>,
    /// Where the mail tasks and blocking calls run — `send_mail` is called from blocking threads.
    runtime: tokio::runtime::Handle,
    /// The publisher task — aborted by [`PeerLink::stop`].
    publisher_task: Mutex<Option<JoinHandle<()>>>,
    /// Tests: endpoints brought up so far, each counted right before its `Up` is published.
    #[cfg(test)]
    bring_ups: std::sync::atomic::AtomicU64,
    /// Tests: links the accept gates let in so far.
    #[cfg(test)]
    let_in: std::sync::atomic::AtomicU64,
    /// Tests: dial attempts per PC, and the PCs nudged to dial now by an address change.
    #[cfg(test)]
    dials: Mutex<HashMap<PeerId, u64>>,
    #[cfg(test)]
    nudged: Mutex<Vec<PeerId>>,
    /// Tests: the next teardown, once it took the endpoint, tells `reached` and waits for `release` before it closes anything.
    #[cfg(test)]
    teardown_hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    /// Tests: the next applied add, once published, tells `reached` and waits for `release` before [`PeerLink::added`] runs.
    #[cfg(test)]
    added_hold: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    /// Tests: the next removal, once it released the store lock, tells `reached` and waits for `release` before it goes on.
    #[cfg(test)]
    removed_hold: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    /// Tests: the next pass of [`Actor::reconcile`], once it read the published state, tells `reached` and waits for `release`.
    #[cfg(test)]
    reconcile_hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    /// Tests: the next endpoint start, once its bind succeeded, tells `reached` and waits for `release` before it goes on.
    #[cfg(test)]
    bind_hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    /// Tests: what the endpoints get for the same network's service.
    #[cfg(test)]
    pretend_lan: Mutex<Option<adapter::PretendLan>>,
    /// Tests: a link of `PeerId` runs on that path before the next endpoint start subscribes to the paths.
    #[cfg(test)]
    early_path: Mutex<Option<(PeerId, LinkPath)>>,
    /// Tests: the next endpoint start, once its bind failed, tells `reached` and waits for `release` before it judges the failure.
    #[cfg(test)]
    bind_error_hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    /// Tests: the next address check, once it read the addresses and found the link still up, sends them on the first and waits on the
    ///   second before it notes them.
    #[cfg(test)]
    addr_note_hold: Mutex<Option<(oneshot::Sender<Vec<SocketAddr>>, oneshot::Receiver<()>)>>,
    /// Tests: a mail request that got its answer says so on the first and waits on the second before the answer is judged.
    #[cfg(test)]
    verdict_hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    /// Tests: the same, after the trust check and inside the verdict gate.
    #[cfg(test)]
    commit_hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    /// Tests: directory frames this PC sent, and the publisher's recomputes.
    #[cfg(test)]
    dir_sent: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    publishes: std::sync::atomic::AtomicU64,
    /// Tests: the copy re-checks completed.
    #[cfg(test)]
    rechecks: std::sync::atomic::AtomicU64,
    /// Tests: a directory frame listing this id, its rows checked, tells `reached` and waits for `release` before the copies' lock.
    #[cfg(test)]
    dir_hold: Mutex<
        Option<(
            String,
            std::sync::mpsc::Sender<()>,
            std::sync::mpsc::Receiver<()>,
        )>,
    >,
    /// Tests: the next resync answer, once sent, tells `reached` and waits for `release` before it ends.
    #[cfg(test)]
    resync_hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

/// The running endpoint's `DirResync` state ([`on_resync`]).
#[derive(Default)]
struct Resyncs {
    /// The endpoint whose links may ask — 0 = none; a teardown retires its epoch with its links' state.
    epoch: u64,
    links: HashMap<LinkKey, Resync>,
}

/// One link's `DirResync` answers ([`RESYNC_INTERVAL`]).
#[derive(Default)]
struct Resync {
    /// A worker is scheduled or sending for this link — at most one at a time.
    running: bool,
    /// Where the next answer goes — the latest request's connection (a dialing handle's newer connection replaces an older one).
    target: Option<Reply>,
    last: Option<Instant>,
}

/// One PC's overdue reports: request ids waiting (each once), and how many are being handed to the host.
struct OverdueQueue {
    /// Drawn per queue — a report of a removed PC's old queue never counts against a new one.
    gen: u64,
    waiting: std::collections::VecDeque<String>,
    running: usize,
}

/// One PC's directory warning window.
struct WarnWindow {
    start: Instant,
    /// Frames with something to warn about since the window's line.
    folded: usize,
}

impl Core {
    fn published(&self) -> Arc<Published> {
        read(&self.published).clone()
    }

    fn is_trusted(&self, id: &PeerId) -> bool {
        read(&self.published).trusted(id).is_some()
    }

    /// Re-publishes the store's state (the store lock is held by the caller) and tells the actor.
    fn publish(&self, store: &PeerStore) {
        let next = Published::of(store);
        let pcs_ended = {
            let mut published = write(&self.published);
            let ended = published.lets_in(Visitor::Pc) && !next.lets_in(Visitor::Pc);
            *published = Arc::new(next);
            ended
        };
        // Before the actor hears of it: it closes what stood until now even when the switch is on again by the time it looks.
        if pcs_ended {
            lock(&self.pc_cuts).switched_off();
        }
        let _ = self.tx.send(Msg::Changed);
        self.bump();
    }

    /// Takes `id` out of the published trust at once and has its links closed.
    // ADR-0390 d4: revoked in memory before the list is saved.
    fn revoke(&self, id: &PeerId) {
        {
            // ADR-0390 d4: waits for a verdict being applied, so none of this PC's is applied after the revocation.
            let _verdicts = write(&self.verdict_gate);
            self.narrow(|published| published.peers.retain(|p| p.id != *id));
        }
        lock(&self.pc_cuts).removed(*id);
        // ADR-0391: its directory copy goes with it; its waiting mail and overdue reports are not run.
        lock(&self.copies).drop_node(id);
        lock(&self.inbound).remove(id);
        lock(&self.overdue).remove(id);
        lock(&self.routes).remove(id);
        let _ = self.tx.send(Msg::Revoke(*id));
        self.bump();
    }

    /// Logs what applying directory frames of `node` found, at most once per [`DIR_WARN_WINDOW`]; the frames in between are counted into the
    ///   next line.
    fn warn_directory(&self, node: &PeerId, report: Report) {
        if report.dropped == 0 && report.shared == 0 {
            return;
        }
        let now = self.clock.now();
        let mut warns = lock(&self.dir_warns);
        match warns.get_mut(node) {
            Some(window) if now.saturating_duration_since(window.start) < DIR_WARN_WINDOW => {
                window.folded += 1;
            }
            other => {
                let folded = other.map_or(0, |w| w.folded);
                tracing::warn!(pc = %node, dropped = report.dropped, first = report.first, shared = report.shared, folded, "directory rows from that PC were dropped (a local agent's id, a bad name, not an agent id), or its agent ids are also listed by another PC (copied data folder? — a send to such an id is refused as ambiguous); `folded` frames had the same since the last line");
                warns.insert(
                    *node,
                    WarnWindow {
                        start: now,
                        folded: 0,
                    },
                );
            }
        }
    }

    /// Drops copy rows that name one of this PC's own agents now — run on the blocking pool after a directory read that changed the host's
    ///   local ids (rows may have come in before an agent of this PC took their id). ★Scans and drops under the copies' lock★: a frame
    ///   whose rows were checked before the change either commits before this scan or sees the change and checks again ([`on_directory`]).
    // ADR-0391
    fn recheck_copies(&self) {
        let Some(host) = &self.host else {
            return;
        };
        let dropped = lock(&self.copies).drop_refused(&|rows| host.row_problems(rows));
        // Counted once the scan is done, so a test that waits on it knows the scan ran before what it does next.
        #[cfg(test)]
        self.rechecks
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        for (node, dropped) in &dropped {
            tracing::warn!(pc = %node, dropped, "rows of that PC's directory copy now name an agent of this PC (or fail the row checks) — dropped");
        }
        if !dropped.is_empty() {
            self.bump();
        }
    }

    /// The host's local-id version (0 without a host) — see [`MailInbox::local_ids_version`].
    fn local_ids_version(&self) -> u64 {
        self.host
            .as_ref()
            .map_or(0, |host| host.local_ids_version())
    }

    /// The other PC is still trusted and still the run a mail went to — read when its verdict comes back.
    // ADR-0390 d4
    fn still_trusted(&self, node: &PeerId, run: Instance) -> bool {
        self.is_trusted(node) && lock(&self.book).last_run(node) == Some(run)
    }

    /// The rows of the listed PCs: link state, warning, directory copy, when last linked.
    fn rows(&self, published: &Published, endpoint: &EndpointView) -> Vec<PeerRow> {
        let paths = lock(&self.paths).clone();
        let book = lock(&self.book);
        // Under the link book: a link that has left it has its end noted ([`Core::end_links`]).
        let last_connected: Vec<Option<i64>> = {
            let addrs = lock(&self.addrs);
            published
                .peers
                .iter()
                .map(|peer| addrs.last_connected_ms(&peer.id))
                .collect()
        };
        let copies = lock(&self.copies);
        let pcs_may_link = published.pcs_may_link();
        published
            .peers
            .iter()
            .zip(last_connected)
            .map(|(peer, last_connected_ms)| {
                let online = match endpoint {
                    EndpointView::Error(_) => Online::EndpointError,
                    EndpointView::Off => Online::Offline,
                    // Phones alone keep it up.
                    EndpointView::Up { .. } if !pcs_may_link => Online::Offline,
                    EndpointView::Up { .. } => book.online(&peer.id),
                };
                PeerRow {
                    peer: peer.clone(),
                    online,
                    warning: book.warning(&peer.id),
                    agents: copies.get(&peer.id).map(|copy| copy.agents.clone()),
                    // Cut and still closing: the time noted is that link's start.
                    last_connected_ms: last_connected_ms.filter(|_| {
                        online == Online::Online || book.online(&peer.id) != Online::Online
                    }),
                    // A path is known before the Hello and a moment after the end — only a link that is up has one to show.
                    path: (online == Online::Online)
                        .then(|| paths.get(&peer.id).copied())
                        .flatten(),
                }
            })
            .collect()
    }

    /// The rows of the listed phones.
    fn phone_rows(&self, published: &Published) -> Vec<PhoneRow> {
        // Copied out: a mark is not looked at under this lock (module head).
        let links: Vec<(PeerId, Mark)> = lock(&self.linked_phones).values().cloned().collect();
        // A cut link is cleaned up a moment later, by when the phone may be listed again.
        let (connected, closing): (Vec<_>, Vec<_>) = links
            .into_iter()
            .partition(|(_, mark)| mark.get().is_none());
        let has =
            |links: &[(PeerId, Mark)], id: &PeerId| links.iter().any(|(phone, _)| phone == id);
        let addrs = lock(&self.addrs);
        published
            .phones
            .iter()
            .map(|phone| {
                let connected = has(&connected, &phone.id);
                PhoneRow {
                    phone: phone.clone(),
                    connected,
                    // As in [`Core::rows`].
                    last_connected_ms: addrs
                        .last_connected_ms(&phone.id)
                        .filter(|_| connected || !has(&closing, &phone.id)),
                }
            })
            .collect()
    }

    /// Each of `nodes`, PCs or phones, is linked now or was until now: the time goes to the addresses file, for those that are listed.
    // ADR-0600 decision 3: a link's end as well as its start, so "last connected" is right after a daemon that died too; no write in between.
    fn note_linked(self: &Arc<Self>, nodes: &[PeerId]) {
        let at_ms = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        let noted = {
            let mut addrs = lock(&self.addrs);
            let published = self.published();
            let mut noted = false;
            for node in nodes.iter().filter(|node| published.lists(node)) {
                addrs.note_linked(*node, at_ms);
                noted = true;
            }
            noted
        };
        if noted {
            self.save_addrs_later();
        }
    }

    /// `end` takes links of `nodes` out of the link book; each of them left without one is noted under the same lock, so nobody sees it unlinked with an
    ///   older time.
    // ADR-0600 decision 3
    fn end_links<T>(self: &Arc<Self>, nodes: &[PeerId], end: impl FnOnce(&mut LinkBook) -> T) -> T {
        let mut book = lock(&self.book);
        let mut linked = nodes.to_vec();
        linked.retain(|node| book.online(node) == Online::Online);
        let out = end(&mut book);
        linked.retain(|node| book.online(node) != Online::Online);
        self.note_linked(&linked);
        out
    }

    /// Notes `addrs` as `node`'s last direct addresses — only while it is listed. ★Read under the addresses lock★: a removal publishes
    ///   the narrowed list before its own cleanup takes that lock (`PeerLink::remove`), so a removed PC's entry never comes back.
    fn note_addrs_if_listed(&self, node: PeerId, addrs: &[SocketAddr]) -> bool {
        let mut book = lock(&self.addrs);
        self.is_listed(&node) && book.note_addrs(node, addrs)
    }

    fn is_listed(&self, node: &PeerId) -> bool {
        self.published().peers.iter().any(|p| p.id == *node)
    }

    /// Changes the published state in memory alone, ahead of the store; [`Core::publish`] follows with the store's.
    fn narrow(&self, take: impl FnOnce(&mut Published)) {
        let mut published = write(&self.published);
        let mut next = Published::clone(&published);
        take(&mut next);
        *published = Arc::new(next);
    }

    /// Writes the addresses file on the blocking pool (disk).
    fn save_addrs_later(self: &Arc<Self>) {
        let core = self.clone();
        // Also from a drop outside the runtime.
        self.runtime.spawn_blocking(move || core.save_addrs());
    }

    /// Writes the addresses file as the book is now, if it is due — blocking. A refused or failed write is logged; the book in memory stays.
    fn save_addrs(&self) {
        self.write_addrs(&mut lock(&self.addrs_write));
    }

    /// The last [`Core::save_addrs`] of this run.
    fn save_addrs_last(&self) {
        let mut closed = lock(&self.addrs_write);
        self.write_addrs(&mut closed);
        *closed = true;
    }

    /// `closed` = what [`Core::addrs_write`] guards.
    fn write_addrs(&self, closed: &mut bool) {
        let Some(path) = self.addrs_path.as_ref().filter(|_| !*closed) else {
            return;
        };
        let (text, claim) = {
            let mut book = lock(&self.addrs);
            if !book.take_due() {
                return;
            }
            (book.text(), book.claim())
        };
        let written = text.and_then(|text| addrs::write(path, &text, claim));
        match written {
            Ok(()) => lock(&self.addrs).wrote(),
            Err(e) => {
                lock(&self.addrs).not_written();
                tracing::warn!(path = %path.display(), "the peer addresses file was not written: {e}")
            }
        }
    }

    /// Sends this PC's directory snapshot on `peer`'s connection `generation` (`None` = its current one) — under the publisher's lock,
    ///   held by the caller (which took `snapshot` from it).
    fn send_snapshot(
        &self,
        snapshot: &DirSnapshot,
        node: &PeerId,
        peer: &Peer<PeerWire>,
        generation: Option<Generation>,
    ) {
        let msg = PeerMsg::DirSnapshot(snapshot.clone());
        #[cfg(test)]
        self.dir_sent
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let sent = match generation {
            Some(generation) => peer.notify_in(generation, msg),
            None => peer.notify(msg),
        };
        if let Err(e) = sent {
            tracing::debug!(pc = %node, "the directory snapshot was not sent: {e}");
        }
    }

    /// The host's check of the rows of one arriving directory frame.
    fn row_problems(&self, rows: &[&DirAgent]) -> Vec<Option<&'static str>> {
        match &self.host {
            Some(host) => host.row_problems(rows),
            None => vec![Some("this PC takes no directories (no mail host)"); rows.len()],
        }
    }

    fn set_endpoint(&self, view: EndpointView) {
        *lock(&self.endpoint) = view;
        self.bump();
    }

    fn bump(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// The accept gate (`accept_if`) of the endpoint built from `endpoint`: [`Core::gate`], and that endpoint is not on its way out. ★Asked last★: an
    ///   operation that ends it shuts this gate before it marks the phones ([`Core::leave`]), and the phone is entered by now.
    // ADR-0552 decision 6
    fn gate_of(
        &self,
        endpoint: &Want,
        key: &[u8; 32],
        protocol: &[u8],
    ) -> Result<LetIn, LinkRefusal> {
        let let_in = self.gate(key, protocol)?;
        let stopping = self.stopped.load(std::sync::atomic::Ordering::Acquire);
        if stopping || !self.published().keeps(endpoint, self.settings.dev) {
            return Err(LinkRefusal::GoingAway);
        }
        #[cfg(test)]
        self.let_in
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(let_in)
    }

    /// Asked before any stream with the key and the protocol the TLS handshake proved. ★Each protocol asks its own list★: a PC's key passes
    ///   nothing on the phones' protocol and the other way round.
    // ADR-0390 d3, ADR-0552 decision 1
    fn gate(&self, key: &[u8; 32], protocol: &[u8]) -> Result<LetIn, LinkRefusal> {
        let id = PeerId::from_bytes(*key);
        if protocol == PHONE_LINK_PROTOCOL {
            self.gate_phone(id).map(LetIn::Phone)
        } else {
            self.gate_pc(id).map(LetIn::Pc)
        }
    }

    /// A listed PC with the `mail` permission passes; anyone else is refused, recorded as a row unless ignored, and logged (throttled).
    ///   While PCs may not link every one is told to come back later and none makes a row.
    fn gate_pc(&self, id: PeerId) -> Result<u64, LinkRefusal> {
        // Drawn before the list is asked: what ends this link later is recorded after it.
        let since = lock(&self.pc_cuts).now();
        let published = self.published();
        if !published.pcs_may_link() {
            return Err(LinkRefusal::GoingAway);
        }
        if published.trusted(&id).is_some() {
            return Ok(since);
        }
        self.refuse_unlisted(Visitor::Pc, id);
        Err(LinkRefusal::NotAccepted)
    }

    /// A listed phone passes while phone access is on. An unlisted one is refused as not added and, with access on, recorded as a row. ★The admission is
    ///   entered first, then the list is asked★ (module head).
    // ADR-0554 decision 1: "access off" is told to listed phones only — a stranger learns nothing about the switch.
    fn gate_phone(&self, id: PeerId) -> Result<Admission, LinkRefusal> {
        // ADR-0552 decision 2: no door yet, or the daemon is stopping — said here, before a stream: there may be no door left to say it.
        if !self.phones.door.is_bound() || self.phones.admissions.is_closed() {
            return Err(LinkRefusal::GoingAway);
        }
        let admission = self.phones.admissions.admit(id);
        if let Err(why) = self.published().phone_may_link(&id) {
            if why == PhoneCut::NotAdded {
                self.refuse_unlisted(Visitor::Phone, id);
            }
            return Err(refusal::of(why));
        }
        // Cut since it was entered, though the list says yes again.
        match admission.mark() {
            Some(why) => Err(refusal::of(why)),
            None => Ok(admission),
        }
    }

    /// Records and logs a refusal of a key that is not on its protocol's list.
    fn refuse_unlisted(&self, visitor: Visitor, id: PeerId) {
        let refusal = {
            let mut knocks = lock(&self.knocks);
            // ADR-0506: trust read again under the knock lock — an add publishes before its `forget` takes it (`PeerLink::add`), so a
            //   listed PC never gets a row after that forget. ADR-0552: a key on the other list gets none either — it cannot be added.
            let published = self.published();
            let no_row = published.lists(&id) || !published.lets_in(visitor);
            knocks.knock(visitor, id, self.clock.now(), SystemTime::now(), no_row)
        };
        // One log budget for every refusal (gate.rs head, ADR-0310 D9, ADR-0346 d5).
        if let LogLine::Now { folded, pcs } = refusal.line {
            tracing::warn!(visitor = visitor.word(), %id, folded, folded_ids = pcs, "a PC or phone that is not on its list tried to link — refused");
        }
        // ADR-0506 decision 1: rung after the row is recorded, so the copy built for that ring holds it; an ignored PC asks nothing.
        if refusal.recorded {
            self.ring_network();
        }
    }

    /// [`Core::leave`] when the endpoint will restart or go down with `next` as its settings — called right before they are saved.
    fn leave_for(&self, next: &NetworkSettings) {
        let published = self.published();
        let dev = self.settings.dev;
        let running = published.want(dev);
        if running.is_some() && published.want_with(next, dev) != running {
            self.leave();
        }
    }

    /// An operation is about to end the running endpoint (the store lock is held): its gate lets nobody in from now on, then every phone's admission
    ///   is marked. The publish that follows the operation decides: the endpoint is not wanted any more, or, when nothing was saved, its gate is
    ///   open again and the phones only have to dial again.
    // ADR-0552 decision 6
    fn leave(&self) {
        self.narrow(|published| published.leaving = true);
        self.phones.admissions.cut_all(PhoneCut::GoingAway);
    }

    /// Drops the last addresses and link times of what is not listed. The list is read under the addresses lock, so an entry made since something
    ///   was added is never taken for the old one's. Returns whether any went (then the file is due).
    fn forget_unlisted_addrs(&self) -> bool {
        let mut addrs = lock(&self.addrs);
        let published = self.published();
        addrs.retain(|id| published.lists(id))
    }

    /// A change the network made (a refusal's row, a batch of same-network events, a link that moved to another path) rings the change signal through [`NetRing`]: now,
    ///   or the one trailing ring the actor schedules ([`Actor::on_timer`]).
    fn ring_network(&self) {
        let ring = lock(&self.net_ring).ask(self.clock.now());
        match ring {
            Ring::Now => self.bump(),
            Ring::Armed => {
                let _ = self.tx.send(Msg::Wake);
            }
            Ring::Pending => {}
        }
    }

    /// Reloads what may clear by itself (`PeerStore::retry`) — blocking. A reload drops every PC the list holds from the knock list,
    ///   as [`PeerLink::replace_list`] does.
    fn retry_store(&self) {
        let reloaded = {
            let mut store = lock(&self.store);
            let reloaded = store.retry();
            if reloaded {
                // The list may have been read again from the file — no entry token names its rows (`PeerLink::replace_list`).
                lock(&self.entries).clear();
                self.publish(&store);
            }
            reloaded
        };
        if reloaded {
            self.forget_listed(None);
        }
    }

    /// Drops the rows and ends the ignores of the PCs and phones listed now (`only`: of that one, if listed now). The list is read under
    ///   the knock lock, so a PC removed since — and ignored or refused again after the removal — keeps what it has (an add ends the
    ///   ignore of its own PC before this, whatever ran since — [`PeerLink::added`]).
    fn forget_listed(&self, only: Option<&PeerId>) {
        let mut knocks = lock(&self.knocks);
        let published = read(&self.published);
        let peers = published.peers.iter().map(|peer| peer.id);
        let phones = published.phones.iter().map(|phone| phone.id);
        for listed in peers
            .chain(phones)
            .filter(|listed| only.map_or(true, |id| listed == id))
        {
            knocks.forget(&listed);
        }
    }
}

impl PhoneGate for Core {
    fn may_link(&self, phone: &PeerId) -> Result<(), PhoneCut> {
        self.published().phone_may_link(phone)
    }

    fn linked(self: Arc<Self>, admission: &Admission) -> Box<dyn Any + Send> {
        let phone = *admission.phone();
        lock(&self.linked_phones).insert(admission.number(), (phone, admission.mark_only()));
        self.note_linked(&[phone]);
        self.bump();
        Box::new(LinkedPhone {
            core: self,
            number: admission.number(),
        })
    }
}

/// One greeted link of a phone — it counts as connected until it is cut or this is dropped.
struct LinkedPhone {
    core: Arc<Core>,
    /// Its admission's number.
    number: u64,
}

impl Drop for LinkedPhone {
    fn drop(&mut self) {
        // A removed phone may be listed anew by now, and that entry has not been linked. The mark is looked at outside the lock (module head).
        let mark = lock(&self.core.linked_phones)
            .get(&self.number)
            .map(|(_, mark)| mark.clone());
        let removed = mark.is_some_and(|mark| mark.get() == Some(PhoneCut::NotAdded));
        let mut links = lock(&self.core.linked_phones);
        if let Some((phone, _)) = links.remove(&self.number) {
            if !removed && !links.values().any(|(other, _)| *other == phone) {
                // Under the lock, as in [`Core::end_links`].
                self.core.note_linked(&[phone]);
            }
        }
        drop(links);
        self.core.bump();
    }
}

/// The peer link (module head). Cheap to clone. ★Call [`PeerLink::stop`]★ — dropping the last handle does not stop the actor (it holds
/// its own sender), so the endpoint would keep running.
#[derive(Clone)]
pub(crate) struct PeerLink {
    core: Arc<Core>,
}

impl PeerLink {
    /// Daemon start: loads this account's peer state from the daemon state folder, clears temp files a crash left, and starts the
    ///   runtime, which brings the endpoint up if the state allows. Loading runs on the blocking pool.
    ///   With a `host`, the link carries mail and the agent directory. `phones` = the daemon's one book of admissions and the door its
    ///   server is bound to.
    pub(crate) async fn start(
        state_dir: PathBuf,
        settings: LinkSettings,
        host: Option<Host>,
        phones: Phones,
    ) -> Result<Self, String> {
        Self::start_loading(
            move || PeerStore::open(state_dir),
            settings,
            Arc::new(SystemClock),
            host,
            phones,
        )
        .await
    }

    /// [`PeerLink::start`] with the store's loader and the clock given (tests).
    pub(crate) async fn start_loading(
        load: impl FnOnce() -> PeerStore + Send + 'static,
        settings: LinkSettings,
        clock: Arc<dyn Clock>,
        host: Option<Host>,
        phones: Phones,
    ) -> Result<Self, String> {
        let store = tokio::task::spawn_blocking(move || {
            let store = load();
            sweep(&store);
            store
        })
        .await
        .map_err(|e| format!("the peer state could not be loaded: {e}"))?;
        let instance =
            Instance::generate().map_err(|e| format!("no run instance could be drawn: {e}"))?;
        let (tx, rx) = mpsc::unbounded_channel();
        let (changes, _) = watch::channel(0);
        let own = store.id().unwrap_or(PeerId::from_bytes([0; 32]));
        let addrs_path = store.addrs_path();
        let addrs = match &addrs_path {
            Some(path) => {
                let path = path.clone();
                let (book, why) = tokio::task::spawn_blocking(move || AddrBook::load(&path))
                    .await
                    .map_err(|e| format!("the peer addresses could not be loaded: {e}"))?;
                if let Some(why) = why {
                    tracing::warn!(
                        "the peer addresses file {why} — starting without last addresses"
                    );
                }
                book
            }
            None => AddrBook::default(),
        };
        let core = Arc::new(Core {
            published: RwLock::new(Arc::new(Published::of(&store))),
            store: Mutex::new(store),
            book: Arc::new(Mutex::new(LinkBook::new(own, nonce_seed()))),
            knocks: Mutex::new(Knocks::default()),
            pc_cuts: Mutex::new(PcCuts::default()),
            net_ring: Mutex::new(NetRing::default()),
            paths: Mutex::new(HashMap::new()),
            entries: Mutex::new(HashMap::new()),
            entry_seq: std::sync::atomic::AtomicU64::new(0),
            nearby: Mutex::new(Nearby::default()),
            lan_inbox: Mutex::new(LanInbox::default()),
            addrs: Mutex::new(addrs),
            addrs_path,
            addrs_write: Mutex::new(false),
            endpoint: Mutex::new(EndpointView::Off),
            instance,
            clock,
            settings,
            tx,
            changes,
            actor: Mutex::new(None),
            stopped: std::sync::atomic::AtomicBool::new(false),
            host: host.as_ref().map(|host| host.mail.clone()),
            publisher: Mutex::new(Publisher::new(instance, MAX_FRAME_BYTES)),
            copies: Mutex::new(Copies::default()),
            routes: Mutex::new(HashMap::new()),
            in_flight: Mutex::new(HashMap::new()),
            in_flight_cap: std::sync::atomic::AtomicUsize::new(IN_FLIGHT_CAP),
            phones,
            linked_phones: Mutex::new(HashMap::new()),
            inbound: Mutex::new(HashMap::new()),
            inbound_gen: std::sync::atomic::AtomicU64::new(0),
            overdue: Mutex::new(HashMap::new()),
            verdict_gate: RwLock::new(()),
            dir_warns: Mutex::new(HashMap::new()),
            resyncs: Mutex::new(Resyncs::default()),
            runtime: tokio::runtime::Handle::current(),
            publisher_task: Mutex::new(None),
            #[cfg(test)]
            bring_ups: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            let_in: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            dials: Mutex::new(HashMap::new()),
            #[cfg(test)]
            nudged: Mutex::new(Vec::new()),
            #[cfg(test)]
            teardown_hold: Mutex::new(None),
            #[cfg(test)]
            added_hold: Mutex::new(None),
            #[cfg(test)]
            removed_hold: Mutex::new(None),
            #[cfg(test)]
            reconcile_hold: Mutex::new(None),
            #[cfg(test)]
            bind_hold: Mutex::new(None),
            #[cfg(test)]
            pretend_lan: Mutex::new(None),
            #[cfg(test)]
            early_path: Mutex::new(None),
            #[cfg(test)]
            bind_error_hold: Mutex::new(None),
            #[cfg(test)]
            addr_note_hold: Mutex::new(None),
            #[cfg(test)]
            verdict_hold: Mutex::new(None),
            #[cfg(test)]
            commit_hold: Mutex::new(None),
            #[cfg(test)]
            dir_sent: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            publishes: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            rechecks: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            dir_hold: Mutex::new(None),
            #[cfg(test)]
            resync_hold: Mutex::new(None),
        });
        let actor = Actor {
            core: core.clone(),
            rx,
            running: None,
            epoch: 0,
            failed: None,
            quick_binds: 0,
            retry: None,
            redial: RedialGate::default(),
        };
        log_start(&core.published(), core.settings.dev);
        *lock(&core.actor) = Some(tokio::spawn(actor.run()));
        if let Some(host) = host {
            // The first directory is computed at once.
            host.bell.ring();
            *lock(&core.publisher_task) = Some(tokio::spawn(publish_loop(core.clone(), host)));
        }
        Ok(Self { core })
    }

    /// Closes every link (letting each send what it holds, within a short deadline) and the endpoint, and ends the runtime — within
    ///   [`STOP_DEADLINE`]: past it the runtime is cut off (the endpoint then closes without telling the other PCs; they notice at their
    ///   idle-out). Trust operations are refused from the moment it is called (a store operation already running finishes). The addresses file is
    ///   written before it returns, unless the disk takes longer than that deadline again.
    pub(crate) async fn stop(&self) {
        self.core
            .stopped
            .store(true, std::sync::atomic::Ordering::Release);
        // Overdue reports still waiting are not handed on; one being handed on finishes (each job checks `stopped` as it starts).
        lock(&self.core.overdue).clear();
        if let Some(publisher) = lock(&self.core.publisher_task).take() {
            publisher.abort();
        }
        let (done, wait) = oneshot::channel();
        if self.core.tx.send(Msg::Stop(done)).is_err() {
            return;
        }
        if with_deadline(&*self.core.clock, STOP_DEADLINE, wait)
            .await
            .is_err()
        {
            tracing::warn!(
                deadline_ms = STOP_DEADLINE.as_millis() as u64,
                "the peer link did not close within its deadline — cut"
            );
            if let Some(actor) = lock(&self.core.actor).take() {
                // Dropping its state cuts every link and closes the endpoint (`Running`'s `Drop`).
                actor.abort();
                let _ = actor.await;
            }
            self.core.set_endpoint(EndpointView::Off);
        }
        // The PCs' links noted their end as they went ([`PcLinks`]). A phone's is cut by now, but its connection may be cleaned up after this.
        let phones: Vec<PeerId> = lock(&self.core.linked_phones)
            .values()
            .map(|(phone, _)| *phone)
            .collect();
        self.core.note_linked(&phones);
        let core = self.core.clone();
        let saved = tokio::task::spawn_blocking(move || core.save_addrs_last());
        if with_deadline(&*self.core.clock, STOP_DEADLINE, saved)
            .await
            .is_err()
        {
            tracing::warn!(
                deadline_ms = STOP_DEADLINE.as_millis() as u64,
                "the peer addresses file was not written within the deadline"
            );
        }
        tracing::info!("peer link stopped");
    }

    /// What `peer.list` shows.
    pub(crate) fn snapshot(&self) -> PeerSnapshot {
        let published = self.core.published();
        let endpoint = lock(&self.core.endpoint).clone();
        let rows = self.core.rows(&published, &endpoint);
        let phones = self.core.phone_rows(&published);
        let name = published.network.as_ref().and_then(|network| {
            lan_name(
                network,
                self.core.settings.computer_name.as_deref(),
                published.id,
            )
        });
        // Each lock alone (module head): read into locals, so no guard of one lives while the next is taken.
        let (mut knocks, ignored) = {
            let knocks = lock(&self.core.knocks);
            (knocks.list(), knocks.ignored())
        };
        // A row recorded before an add published stays until the add's `forget` — never shown.
        knocks.retain(|knock| !published.lists(&knock.id));
        let tried_pcs = knocks
            .iter()
            .map(|knock| (knock.visitor, knock.id))
            .chain(ignored)
            .filter(|(visitor, _)| *visitor == Visitor::Pc)
            .map(|(_, id)| id)
            .collect();
        // ADR-0552 decision 5: a row offers to add what could not connect then; it is shown again once its kind may link.
        knocks.retain(|knock| published.lets_in(knock.visitor));
        let nearby = if published.pcs_may_link() {
            lock(&self.core.nearby).list(|id| {
                published.id == Some(*id) || published.peers.iter().any(|peer| peer.id == *id)
            })
        } else {
            Vec::new()
        };
        PeerSnapshot {
            status: published.status.clone(),
            retrying: published.retries,
            id: published.id,
            keys_made: published.keys_made,
            lock_note: published.lock_note.clone(),
            network: published.network.clone(),
            name,
            computer_name: self.core.settings.computer_name.clone(),
            endpoint,
            peers: rows,
            phones,
            saved_phones: published.saved_phones.clone(),
            list_to_accept: published.list_to_accept.clone(),
            knocks,
            tried_pcs,
            nearby,
        }
    }

    /// Asks a listed PC's dialing to try now: a handle that gave up (a refusal) is re-armed; one waiting out a backoff dials at once (the
    ///   transport checks the state again — `Peer::reconnect_if_waiting`); a live link or an attempt in progress is left alone
    ///   ([`Redialed::NotNeeded`]). `NotFound` for a PC not listed; `NotRunning` while the endpoint is not up.
    ///   Blocking: waits for the actor at most [`REDIAL_WAIT`] — then [`Blocked::Busy`] and the redial does not run; if the actor ends
    ///   before taking it, `NotRunning(Down)` comes back at once ([`RedialReply`]).
    pub(crate) fn redial(&self, node: &PeerId) -> Result<Redialed, PeerError> {
        self.refuse_if_stopped()?;
        if !self
            .core
            .published()
            .peers
            .iter()
            .any(|peer| peer.id == *node)
        {
            return Err(PeerError::NotFound(*node));
        }
        // ADR-0519: the actor gone is down whatever the settings say — checked before the view, which it no longer updates.
        if self.core.tx.is_closed() {
            return Err(PeerError::NotRunning(NotRunning::Down));
        }
        let up = matches!(*lock(&self.core.endpoint), EndpointView::Up { .. });
        if !up || !self.core.published().pcs_may_link() {
            return Err(PeerError::NotRunning(self.core.published().not_running()));
        }
        let ask = Arc::new(RedialAsk::default());
        if self
            .core
            .tx
            .send(Msg::Redial {
                node: *node,
                ask: RedialReply(ask.clone()),
            })
            .is_err()
        {
            // ADR-0519: the actor went after the check above.
            return Err(PeerError::NotRunning(NotRunning::Down));
        }
        ask.wait(REDIAL_WAIT)
    }

    /// The listed PCs with their link state and directory copy — what mail addressing reads (lighter than [`PeerLink::snapshot`]).
    pub(crate) fn rows(&self) -> Vec<PeerRow> {
        let endpoint = lock(&self.core.endpoint).clone();
        self.core.rows(&self.core.published(), &endpoint)
    }

    // ── mail (non-blocking — callable from any thread) ──

    /// Sends one mail to `node` on its chosen link (module head of [`super::mail`]). ★`done` is called exactly once★, on a blocking-pool
    ///   thread, with how the mail ended.
    pub(crate) fn send_mail(
        &self,
        node: PeerId,
        mail: Mail,
        done: Box<dyn FnOnce(MailEnd) + Send>,
    ) {
        let runtime = self.core.runtime.clone();
        let finish = move |done: Box<dyn FnOnce(MailEnd) + Send>, end: MailEnd| {
            runtime.spawn_blocking(move || done(end));
        };
        let msg = PeerMsg::Mail(mail);
        // ADR-0390: the sender checks the encoded size, so its own oversized frame never closes the link.
        if !encoded_len(&msg).is_ok_and(|n| n <= MAX_FRAME_BYTES) {
            return finish(done, MailEnd::TooLarge);
        }
        let route = lock(&self.core.routes).get(&node).cloned();
        let Some(route) = route.filter(|_| self.core.is_trusted(&node)) else {
            return finish(done, MailEnd::Offline);
        };
        {
            let cap = self
                .core
                .in_flight_cap
                .load(std::sync::atomic::Ordering::Acquire);
            let mut in_flight = lock(&self.core.in_flight);
            let count = in_flight.entry(node).or_insert(0);
            if *count >= cap {
                tracing::warn!(pc = %node, cap, "too many mails waiting for a verdict from that PC — not sent");
                return finish(done, MailEnd::Limit);
            }
            *count += 1;
        }
        let core = self.core.clone();
        self.core.runtime.spawn(async move {
            let result = route.peer.request(msg).await;
            {
                let mut in_flight = lock(&core.in_flight);
                if let Some(count) = in_flight.get_mut(&node) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        in_flight.remove(&node);
                    }
                }
            }
            #[cfg(test)]
            let hold = lock(&core.verdict_hold).take();
            // ADR-0390 d4: trust is judged on the thread that hands the end on, right before it — a removal while the answer waited for
            //   that thread still stops it.
            let runtime = core.runtime.clone();
            runtime.spawn_blocking(move || {
                #[cfg(test)]
                if let Some((reached, release)) = hold {
                    let _ = reached.send(());
                    let _ = release.blocking_recv();
                }
                // ADR-0390 d4: from the trust check until the kernel has applied the end — a revocation waits for it (the kernel only
                //   parks notices and rings the flush doorbell here, so the gate is never held across an injection).
                let _verdict = read(&core.verdict_gate);
                let end = MailEnd::of(result, || core.still_trusted(&node, route.run));
                #[cfg(test)]
                {
                    let hold = lock(&core.commit_hold).take();
                    if let Some((reached, release)) = hold {
                        let _ = reached.send(());
                        let _ = release.blocking_recv();
                    }
                }
                done(end);
            });
        });
    }

    /// Tells `node` that its request `request_id` is overdue here — best-effort, lost when that PC has no live link.
    pub(crate) fn send_reply_overdue(&self, node: PeerId, request_id: &str) {
        let route = lock(&self.core.routes).get(&node).cloned();
        // ADR-0390 d4: nothing goes to a PC once it is removed, even before the actor has dropped its route.
        let Some(route) = route.filter(|_| self.core.is_trusted(&node)) else {
            tracing::debug!(pc = %node, "an overdue report was not sent — that PC is not linked");
            return;
        };
        let msg = PeerMsg::ReplyOverdue {
            request_id: request_id.to_string(),
        };
        if let Err(e) = route.peer.notify(msg) {
            tracing::debug!(pc = %node, "an overdue report was not sent: {e}");
        }
    }

    /// Tests: the next mail request that gets its answer tells `reached` and waits for `release` before the answer is judged.
    #[cfg(test)]
    pub(crate) fn hold_next_verdict(
        &self,
        reached: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
    ) {
        *lock(&self.core.verdict_hold) = Some((reached, release));
    }

    /// Tests: the next mail end, once judged trusted or not, tells `reached` and waits for `release` inside the verdict gate.
    #[cfg(test)]
    pub(crate) fn hold_next_commit(
        &self,
        reached: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
    ) {
        *lock(&self.core.commit_hold) = Some((reached, release));
    }

    /// Tests: every message the actor got before this one has been handled (it handles them in order) — a checkpoint for "it did not
    ///   happen", and for the routes, which it writes at the head of its loop after a link shows online.
    #[cfg(test)]
    pub(crate) async fn settled(&self) {
        let (answer, wait) = oneshot::channel();
        self.core
            .tx
            .send(Msg::DialState(PeerId::from_bytes([0xEE; 32]), answer))
            .unwrap();
        wait.await.unwrap();
    }

    /// Tests: lowers the in-flight cap.
    #[cfg(test)]
    pub(crate) fn set_in_flight_cap(&self, cap: usize) {
        self.core
            .in_flight_cap
            .store(cap, std::sync::atomic::Ordering::Release);
    }

    /// Ticks on every change of what [`PeerLink::snapshot`] shows. What the network drives — a refusal that records a knock row, a batch
    /// of same-network events — rings at most once per [`super::gate::NET_RING_MIN`] (a change within it rings at the end of it); the
    /// trust operations and [`PeerLink::ignore`] ring at once.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.core.changes.subscribe()
    }

    // ── trust operations (blocking — call on the blocking pool) ──

    /// This PC's ID, making the key on first need.
    pub(crate) fn ensure_identity(&self) -> Result<PeerId, PeerError> {
        self.change("make this PC's key", None, PeerStore::ensure_identity)
    }

    /// Adds a PC; an applied add also re-arms every dialing handle the other side refused. Returns the entry token naming this insertion
    ///   ([`PeerLink::remove_entry`]).
    pub(crate) fn add(&self, peer: TrustedPeer) -> Result<String, PeerError> {
        let id = peer.id;
        let added = self.change("add a PC", Some(&id), |store| self.insert(store, peer));
        if added.is_ok() {
            #[cfg(test)]
            {
                let hold = lock(&self.core.added_hold).take();
                if let Some((reached, release)) = hold {
                    let _ = reached.send(());
                    let _ = release.recv();
                }
            }
            // ★Only after `change` published the add and released the store lock★: `Core::gate` records no row for a PC listed in the
            //   published state it reads under the knock lock, so the row `added` forgets is the last one recorded before the add.
            self.added(&id);
        }
        added
    }

    /// Inserts `peer` (the store lock is held by the caller) and draws its entry token — every insertion gets a new one.
    fn insert(&self, store: &mut PeerStore, peer: TrustedPeer) -> Result<String, PeerError> {
        let id = peer.id;
        store.add(peer)?;
        let token = entry_token(&self.core.entry_seq);
        lock(&self.core.entries).insert(id, token.clone());
        Ok(token)
    }

    /// After an applied add, once published ([`PeerLink::add`]): an ignore of the PC ends, its row goes while it is still listed and the
    ///   refused dialing handles are re-armed.
    fn added(&self, id: &PeerId) {
        // ADR-0506 decision 4: the ignore ends whatever ran since the publish — a removal in between must not keep an ignore from before
        //   the add. The row goes only while the PC is listed: one recorded after such a removal is a new attempt.
        lock(&self.core.knocks).end_ignore(id);
        self.core.forget_listed(Some(id));
        let _ = self.core.tx.send(Msg::Rearm);
    }

    /// Lets a phone in from now on, whatever its switch says then. Its row and an ignore of it end as with [`PeerLink::add`].
    pub(crate) fn add_phone(&self, phone: TrustedPhone) -> Result<(), PeerError> {
        let id = phone.id;
        self.change("add a phone", Some(&id), |store| store.add_phone(phone))?;
        // Only after the add is published, as in [`PeerLink::add`].
        lock(&self.core.knocks).end_ignore(&id);
        self.core.forget_listed(Some(&id));
        Ok(())
    }

    /// Its links stay.
    pub(crate) fn rename_phone(&self, id: &PeerId, name: String) -> Result<(), PeerError> {
        self.change("rename a phone", Some(id), |store| {
            store.rename_phone(id, name)
        })
    }

    /// Removes a phone: its rights end first, then the list is saved — a refused save is in [`PhoneRemoval::saved`] and the phone stays
    ///   out for this run.
    pub(crate) fn remove_phone(&self, id: &PeerId) -> Result<PhoneRemoval, PeerError> {
        self.refuse_if_stopped()?;
        let forgotten;
        let removed = {
            let mut store = lock(&self.core.store);
            // ADR-0552 decision 6: published, then marked, then saved (module head).
            self.core
                .narrow(|published| published.phones.retain(|phone| phone.id != *id));
            self.core.phones.admissions.cut(id, PhoneCut::NotAdded);
            let removed = store.remove_phone(id);
            self.core.publish(&store);
            // Under the store lock: added again, it starts without what is dropped here.
            forgotten = removed.is_ok() && self.core.forget_unlisted_addrs();
            removed
        };
        self.after_removal(forgotten);
        if let Ok(PhoneRemoval { saved: Err(e), .. }) = &removed {
            log_unsaved("remove a phone", Some(id), e);
        }
        removed
    }

    /// The disk part of a removal's clean-up, after the store lock.
    fn after_removal(&self, forgotten: bool) {
        #[cfg(test)]
        {
            let hold = lock(&self.core.removed_hold).take();
            if let Some((reached, release)) = hold {
                let _ = reached.send(());
                let _ = release.recv();
            }
        }
        if forgotten {
            self.core.save_addrs();
        }
    }

    /// Switches phone access on, through the same change as every network setting ([`PeerLink::patch_network`]).
    pub(crate) fn switch_phones_on(&self) -> Result<NetworkSettings, PeerError> {
        self.patch_network(&NetworkPatch {
            phone_access: Some(true),
            ..NetworkPatch::default()
        })
    }

    /// Switches phone access off: every phone's rights end first, nothing is checked, then it is saved. The inner answer is the save's — a
    ///   refused one leaves access off for this run.
    pub(crate) fn switch_phones_off(&self) -> Result<Result<(), PeerError>, PeerError> {
        self.refuse_if_stopped()?;
        let mut store = lock(&self.core.store);
        // ADR-0552 decision 6: published, then marked, then saved (module head).
        self.core.narrow(|published| {
            if let Some(network) = &mut published.network {
                network.phone_access = false;
            }
        });
        self.core.phones.admissions.cut_all(PhoneCut::AccessOff);
        let saved = store.switch_phones_off();
        self.core.publish(&store);
        drop(store);
        if let Ok(Err(e)) = &saved {
            log_unsaved("switch phone access off", None, e);
        }
        saved
    }

    /// Ignores a PC or phone that tried to connect until the daemon restarts ([`Knocks::ignore`]): its row goes and its later attempts record
    ///   none. `NotFound` when no row has that ID; `Conflict` when a row is left for a PC now listed (a refusal that raced its add),
    ///   or ([`IGNORED_FULL`]) when [`super::gate::MAX_IGNORED`] PCs are ignored already — nothing changed then.
    // ADR-0506 decision 4
    pub(crate) fn ignore(&self, visitor: Visitor, id: &PeerId) -> Result<(), PeerError> {
        let ignored = {
            let mut knocks = lock(&self.core.knocks);
            // Read under the knock lock, as the gate does — a listed PC is never ignored.
            let listed = self.core.published().lists(id);
            knocks.ignore(visitor, id, listed)
        };
        match ignored {
            Ok(()) => {
                self.core.bump();
                Ok(())
            }
            Err(NotIgnored::NoRow) => Err(match visitor {
                Visitor::Pc => PeerError::NotFound(*id),
                Visitor::Phone => PeerError::PhoneNotFound(*id),
            }),
            Err(NotIgnored::Listed) => Err(PeerError::Conflict(trusted_not_ignored(visitor, id))),
            Err(NotIgnored::Full) => Err(PeerError::Conflict(IGNORED_FULL.to_string())),
        }
    }

    /// Changes a PC's name and / or direct address; its links stay (a new address is used from the next dial).
    pub(crate) fn edit(&self, id: &PeerId, edit: PeerEdit) -> Result<(), PeerError> {
        self.change("edit a PC", Some(id), |store| store.edit(id, edit))
    }

    /// Removes a PC: revoked and its links closed first, then the list is saved — a refused save is in [`Removal::saved`] and the
    ///   revocation stays for this run.
    pub(crate) fn remove(&self, id: &PeerId) -> Result<Removal, PeerError> {
        self.remove_checked(id, |_| Ok(()))
    }

    /// [`PeerLink::remove`] of the insertion `entry` names ([`PeerLink::add`]'s token) only — checked under the store lock before
    ///   anything is revoked: `NotFound` when no row has that ID, `Conflict` when its row is another insertion (re-added since, or listed
    ///   before this daemon run — tokens are memory only); nothing is revoked or removed then. So the add dialog's cancel removes the PC
    ///   it added and nothing else.
    pub(crate) fn remove_entry(&self, id: &PeerId, entry: &str) -> Result<Removal, PeerError> {
        self.remove_checked(id, |store| {
            if !store.peers().iter().any(|peer| peer.id == *id) {
                return Err(PeerError::NotFound(*id));
            }
            if lock(&self.core.entries).get(id).map(String::as_str) != Some(entry) {
                return Err(PeerError::Conflict(format!(
                    "PC {id} is listed, but not by the add that entry names — it was added again since, or before this daemon started; nothing was removed (peer.remove without --entry removes it)"
                )));
            }
            Ok(())
        })
    }

    /// Removes `id` once `check` passes, under the store lock: revoked first, then removed and saved (module head).
    fn remove_checked(
        &self,
        id: &PeerId,
        check: impl FnOnce(&PeerStore) -> Result<(), PeerError>,
    ) -> Result<Removal, PeerError> {
        self.refuse_if_stopped()?;
        let forgotten;
        let removed = {
            let mut store = lock(&self.core.store);
            check(&store)?;
            self.core.revoke(id);
            let removed = store.remove(id);
            if removed.is_ok() {
                lock(&self.core.entries).remove(id);
            }
            self.core.publish(&store);
            // As in [`PeerLink::remove_phone`].
            forgotten = removed.is_ok() && self.core.forget_unlisted_addrs();
            removed
        };
        self.after_removal(forgotten);
        if let Ok(Removal { saved: Err(e), .. }) = &removed {
            log_unsaved("remove a PC", Some(id), e);
        }
        removed
    }

    /// Tests: replaces the network settings; the endpoint follows them (a restart only when what it is built from changed — [`Want`]).
    #[cfg(test)]
    pub(crate) fn set_network(&self, network: NetworkSettings) -> Result<(), PeerError> {
        self.change("change the network settings", None, |store| {
            store.set_network(network, |next| self.core.leave_for(next))
        })
    }

    /// Applies a network patch to the settings of this moment under the store lock; the endpoint follows the result (a restart only
    ///   when what it is built from changed — [`Want`]). Returns the settings it found.
    pub(crate) fn patch_network(&self, patch: &NetworkPatch) -> Result<NetworkSettings, PeerError> {
        self.change("change the network settings", None, |store| {
            store.patch_network(patch, |next| self.core.leave_for(next))
        })
    }

    /// [`PeerLink::patch_network`] for an approved request asked from `asked` while this PC's ID was `asked_id`
    ///   (`PeerStore::patch_network_as_asked`).
    pub(crate) fn patch_network_as_asked(
        &self,
        patch: &NetworkPatch,
        asked: &NetworkSettings,
        asked_id: Option<PeerId>,
    ) -> Result<NetworkSettings, PeerError> {
        let computer = self.core.settings.computer_name.as_deref();
        self.change("change the network settings", None, |store| {
            store.patch_network_as_asked(patch, Some((asked, asked_id)), computer, |next| {
                self.core.leave_for(next)
            })
        })
    }

    /// Makes a new key — every phone is cut first: it knows this PC by the ID that goes. ★Published once, with the list signed or not★: the
    ///   state in between would raise the accept question. The rows stay the ones the entry tokens name, so those stay too.
    // ADR-0585
    pub(crate) fn regenerate(&self) -> Result<Regenerated, PeerError> {
        self.make_key(|_| Ok(()))
    }

    /// [`PeerLink::regenerate`] for an approved request asked while this PC's ID was `asked_id` ([`PeerStore::check_new_key_as_asked`]).
    pub(crate) fn regenerate_as_asked(
        &self,
        asked_id: Option<PeerId>,
    ) -> Result<Regenerated, PeerError> {
        self.make_key(|store| store.check_new_key_as_asked(asked_id))
    }

    fn make_key(
        &self,
        check: impl FnOnce(&PeerStore) -> Result<(), PeerError>,
    ) -> Result<Regenerated, PeerError> {
        let made = self.change("make a new key", None, |store| {
            // Before the links are cut: a refused request changes nothing.
            check(store)?;
            self.core.leave();
            store.regenerate()
        })?;
        if let ListUnderNewKey::NotWritten(e) = &made.list {
            log_unsaved("sign the list with the new key", None, e);
        }
        Ok(made)
    }

    /// `shown` = what the answered question showed; another list is refused ([`PeerStore::accept_list`]).
    pub(crate) fn accept_list(&self, shown: &ShownList) -> Result<(), PeerError> {
        self.replace_list("accept the list", |store| store.accept_list(shown))
    }

    /// `shown` = what the answered question showed; other phones are refused ([`PeerStore::adopt`]).
    pub(crate) fn adopt(&self, machine: &str, shown: &SavedPhones) -> Result<(), PeerError> {
        self.replace_list("adopt an identity", |store| store.adopt(machine, shown))
    }

    pub(crate) fn start_fresh(&self) -> Result<PeerId, PeerError> {
        self.replace_list("start fresh", PeerStore::start_fresh)
    }

    /// [`PeerLink::change`] for an operation that takes the list as a whole from elsewhere (the file as it is, another identity's, a new
    ///   one): every entry token goes with the rows it named, so `remove_entry` answers `Conflict` for a row listed that way; and every
    ///   PC the list now holds leaves the knock list and its ignore ends, as after [`PeerLink::add`].
    fn replace_list<T>(
        &self,
        what: &'static str,
        op: impl FnOnce(&mut PeerStore) -> Result<T, PeerError>,
    ) -> Result<T, PeerError> {
        let out = self.change(what, None, |store| {
            let out = op(store)?;
            lock(&self.core.entries).clear();
            Ok(out)
        })?;
        // After the store lock (module head).
        self.core.forget_listed(None);
        Ok(out)
    }

    /// Runs `op` on the store and publishes what came of it. `what` (and the PC or phone `id` it is about) names it in the log when it could not be
    ///   written.
    fn change<T>(
        &self,
        what: &'static str,
        id: Option<&PeerId>,
        op: impl FnOnce(&mut PeerStore) -> Result<T, PeerError>,
    ) -> Result<T, PeerError> {
        self.refuse_if_stopped()?;
        let out = {
            let mut store = lock(&self.core.store);
            let out = op(&mut store);
            self.core.publish(&store);
            out
        };
        // The other refusals are the caller's to read: nothing was to be written.
        if let Err(
            e @ (PeerError::Io(_)
            | PeerError::Conflict(_)
            | PeerError::ListNotWritable(_)
            | PeerError::Blocked(Blocked::State(PeerStatus::ListRefused(_)))),
        ) = &out
        {
            log_unsaved(what, id, e);
        }
        out
    }

    fn refuse_if_stopped(&self) -> Result<(), PeerError> {
        if self.core.stopped.load(std::sync::atomic::Ordering::Acquire) {
            return Err(PeerError::NotRunning(NotRunning::Stopping));
        }
        Ok(())
    }
}

/// A change of the PCs, the phones, the settings or the key whose save failed, with the reason — which says so when a part was written (an adopted
///   key without its list). A removal and phone access off hold for this run all the same.
fn log_unsaved(what: &'static str, id: Option<&PeerId>, error: &PeerError) {
    let id = id.map(PeerId::to_text).unwrap_or_default();
    tracing::warn!(change = what, %id, "saving a peer state change failed: {error}");
}

/// One line at start: whether the endpoint comes up, and if not, why — an endpoint that stays off logs nothing else.
fn log_start(published: &Published, dev: bool) {
    let pcs = published.peers.len();
    let phones = published.phones.len();
    if published.want(dev).is_some() {
        tracing::info!(pcs, phones, "peer link started — endpoint starting");
        return;
    }
    let may_link = published
        .network
        .as_ref()
        .is_some_and(|network| network.pcs_may_link() || network.phones_may_link());
    let why = if published.status != PeerStatus::Ready {
        published.status.to_string()
    } else if published.key.is_none() {
        "no identity key".to_string()
    } else if !may_link {
        "neither PCs nor phones may link".to_string()
    } else {
        "every connection method is off".to_string()
    };
    tracing::info!(pcs, phones, "peer link started — endpoint off: {why}");
}

/// Clears the key, list and last-addresses temp files a crashed write left and logs what happened.
// ADR-0291 R12
fn sweep(store: &PeerStore) {
    match store.sweep_temps() {
        Ok(swept) => {
            for (path, removed) in swept {
                match removed {
                    Ok(()) => {
                        tracing::debug!(path = %path.display(), "removed a temp file a crashed peer-state write left")
                    }
                    Err(e) => {
                        tracing::warn!(path = %path.display(), "a temp file a crashed peer-state write left could not be removed: {e}")
                    }
                }
            }
        }
        Err(e) => tracing::warn!(
            "the daemon state folder could not be listed for peer-state temp files: {e}"
        ),
    }
}

/// The registry's policy — no supervisor ping or silence cut (QUIC's own liveness ends a dead link, ADR-0388 decision 6), redial without
///   end on a capped backoff, `Mail`'s own deadline.
fn policy() -> Policy {
    Policy {
        request_timeout: MAIL_DEADLINE,
        connect_timeout: CONNECT_TIMEOUT,
        supervisor_keepalive: false,
        reconnect: ReconnectPolicy {
            max_attempts: u32::MAX,
            base: BACKOFF_BASE,
            cap: BACKOFF_CAP,
            ..ReconnectPolicy::default()
        },
        ..Policy::default()
    }
}

/// A role's helper as the link adapter takes it — `None` (the role is off) is `Disabled`, whatever value is kept.
// ADR-0464: the adapter treats `Default` as on, so a role switched off must never reach it as its kept `Default`.
fn adapter_helper(helper: Option<&Helper>) -> adapter::Helper {
    match helper {
        None => adapter::Helper::Disabled,
        Some(Helper::Default) => adapter::Helper::Default,
        Some(Helper::Url(url)) => adapter::Helper::Url(url.clone()),
    }
}

/// The endpoint config for `want`, offering `protocols` and announcing `name` on the same network when that method is on. With `loopback_only` nothing that reaches past this
///   machine is on, whatever `want` says: a loopback bind alone does not stop mDNS or the helper servers.
fn iroh_config(
    want: &Want,
    secret: &Secret,
    loopback_only: bool,
    name: &str,
    protocols: Vec<IrohProtocol>,
) -> IrohConfig {
    let config = IrohConfig {
        secret_key: *secret.expose(),
        protocols,
        listen_port: want.listen_port,
        loopback_only,
        relay: adapter_helper(want.relay.as_ref()),
        address_lookup: adapter_helper(want.address_lookup.as_ref()),
        // ADR-0465: Engram's own mDNS service; the name rides mDNS only.
        lan: want.lan.then(|| LanConfig {
            service_name: LAN_SERVICE.to_string(),
            name: name.to_string(),
            announce: true,
        }),
    };
    if !loopback_only {
        return config;
    }
    IrohConfig {
        relay: adapter::Helper::Disabled,
        address_lookup: adapter::Helper::Disabled,
        lan: None,
        ..config
    }
}

/// The protocol of the link between PCs.
fn peer_protocol() -> IrohProtocol {
    IrohProtocol {
        alpn: ALPN.to_vec(),
        max_payload: MAX_FRAME_BYTES,
    }
}

/// The protocol of a phone's link.
fn phone_protocol() -> IrohProtocol {
    IrohProtocol {
        alpn: PHONE_LINK_PROTOCOL.to_vec(),
        max_payload: PHONE_LINK_MAX_MESSAGE_BYTES,
    }
}

/// What a running endpoint offers. Without PCs another PC finds no such protocol and reads "disconnected", not "waiting to be added", which
///   would send its user to look for a row that is never made.
// ADR-0552 decision 5
fn offered_protocols(pcs_may_link: bool) -> Vec<IrohProtocol> {
    match pcs_may_link {
        true => vec![peer_protocol(), phone_protocol()],
        false => vec![phone_protocol()],
    }
}

/// The direct addresses a dial of `peer` gives the adapter: its typed address while External direct is on, then the addresses it was
///   last reached at (`last`, newest first) while Local network or External direct is on — each once.
// ADR-0464 decision 3
fn dial_addrs(
    network: &NetworkSettings,
    peer: &TrustedPeer,
    last: &[SocketAddr],
) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = Vec::new();
    if network.direct {
        out.extend(peer.address);
    }
    if network.lan || network.direct {
        for addr in last {
            if !out.contains(addr) {
                out.push(*addr);
            }
        }
    }
    out
}

/// What [`PeerLink::redial`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Redialed {
    /// The PC's dialing was asked to try now.
    Requested,
    /// It has a live link or an attempt in progress (by this read — the transport checks again).
    NotNeeded,
}

/// The redial after a change of this PC's own addresses: the first change schedules it [`REDIAL_SETTLE`] later, later changes until then
///   fold into it, and two redials are at least [`REDIAL_GAP`] apart — a flapping interface cannot make the waiting PCs dial in a loop.
#[derive(Debug, Default)]
struct RedialGate {
    due: Option<Instant>,
    last: Option<Instant>,
}

impl RedialGate {
    fn changed(&mut self, now: Instant) {
        if self.due.is_none() {
            let earliest = self.last.map_or(now, |last| last + REDIAL_GAP);
            self.due = Some((now + REDIAL_SETTLE).max(earliest));
        }
    }

    fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Whether the redial is due at `now` — then it is taken.
    fn take(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            self.last = Some(now);
            return true;
        }
        false
    }
}

fn close_code(how: CloseAs) -> CloseCode {
    match how {
        CloseAs::GoingAway => CloseCode::GOING_AWAY,
        CloseAs::Refused => CloseCode::HANDSHAKE_REJECTED,
    }
}

/// Dials a listed PC by its logical address: its key and the direct addresses [`dial_addrs`] gives now, so an edited address (or a
///   method switched on) is used from the next dial; the adapter adds the relay map.
struct PeerDialer {
    iroh: IrohDialer,
    core: Arc<Core>,
}

impl Dialer for PeerDialer {
    fn dial(
        &self,
        addr: &Address,
    ) -> BoxFuture<'_, Result<(Box<dyn LinkTx>, Box<dyn LinkRx>), DialFailure>> {
        let id = addr
            .as_str()
            .strip_prefix(DIAL_PREFIX)
            .and_then(|text| PeerId::parse(text).ok());
        Box::pin(async move {
            let Some(id) = id else {
                return Err(DialFailure::Unreachable(LinkError::new(
                    "not a peer address",
                )));
            };
            let published = self.core.published();
            let (Some(peer), Some(network)) = (published.trusted(&id), published.network.as_ref())
            else {
                return Err(DialFailure::Refused {
                    code: CloseCode::HANDSHAKE_REJECTED,
                    reason: "that PC is no longer trusted".to_string(),
                });
            };
            // The actor ends the dialing handles a moment after the switch goes off.
            if !network.pcs_may_link() {
                return Err(DialFailure::Unreachable(LinkError::new(
                    "connecting with other PCs is off",
                )));
            }
            let direct = dial_addrs(network, peer, lock(&self.core.addrs).addrs(&id));
            #[cfg(test)]
            {
                *lock(&self.core.dials).entry(id).or_insert(0) += 1;
            }
            let target = adapter::dial_address(id.as_bytes(), &direct);
            self.iroh.dial(&target).await
        })
    }
}

/// One live transport handle.
struct Handle {
    node: PeerId,
    dir: Dir,
    peer: Peer<PeerWire>,
    notes: Arc<HandshakeNotes>,
    /// The task reading this handle's inbox.
    drain: JoinHandle<()>,
}

/// The links with other PCs on a running endpoint.
struct PcLinks {
    /// The number of [`PcCuts`] they were started at.
    since: u64,
    /// Drawn anew each time they start, on the same endpoint too — an event of links that were stopped touches none of these.
    epoch: u64,
    registry: Registry<PeerWire>,
    handles: HashMap<LinkKey, Handle>,
    /// The direct address each PC was last dialed with in mind — an edit nudges a waiting handle.
    addresses: HashMap<PeerId, Option<SocketAddr>>,
    /// When to read a linked PC's direct addresses ([`ADDR_CHECKS`]).
    addr_checks: Vec<(Instant, PeerId)>,
    core: Arc<Core>,
}

/// ★No link outlives its `PcLinks`★: every handle is cut at once and its drain task aborted (a drain task's `Peer` clone would otherwise
///   keep its supervisor alive). After [`Actor::stop_pcs`] only what did not finish within the flush is left to cut. The events of links that end
///   with it reach nobody, so they leave the link book here.
impl Drop for PcLinks {
    fn drop(&mut self) {
        for handle in self.handles.values() {
            handle.peer.abort(CloseCode::GOING_AWAY, "going away");
            handle.drain.abort();
        }
        let nodes: Vec<PeerId> = self.handles.values().map(|handle| handle.node).collect();
        self.core.end_links(&nodes, LinkBook::links_gone);
    }
}

/// A running endpoint and everything on it. The phones' links are not here: the connection server owns them, and they end with their
///   admissions.
struct Running {
    epoch: u64,
    want: Want,
    endpoint: IrohEndpoint,
    accept_task: JoinHandle<()>,
    /// `None` while PCs may not link (phones keep the endpoint up).
    pcs: Option<PcLinks>,
    phones: Phones,
    /// The name announced on the same network now (renamed live).
    lan_name: String,
    /// The PCs whose record the same network is asked for ([`forward_lan`]).
    ask_lan: mpsc::UnboundedSender<PeerId>,
    /// The path each link of the endpoint runs on.
    paths: LinkPaths,
    /// The tasks handing the endpoint's same-network and address-change events to the actor.
    watchers: Vec<JoinHandle<()>>,
    /// [`Actor::teardown`] closed the endpoint — the drop then holds no endpoint clone past it (a same-port restart binds at once).
    closed: bool,
}

/// ★Nothing of an endpoint outlives its `Running`★ — also when the actor is aborted mid-way (a stop past [`STOP_DEADLINE`]) and never
///   runs [`Actor::teardown`]: the phones' admissions are marked, the accept task is aborted, the PCs' links are cut ([`PcLinks`]) and the
///   endpoint is closed. After a normal teardown all of this is already done.
impl Drop for Running {
    fn drop(&mut self) {
        self.phones.admissions.cut_all(PhoneCut::GoingAway);
        self.accept_task.abort();
        for watcher in &self.watchers {
            watcher.abort();
        }
        drop(self.pcs.take());
        if self.closed {
            return;
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let endpoint = self.endpoint.clone();
            runtime.spawn(async move { endpoint.close().await });
        }
    }
}

/// The store retry's schedule.
struct Retry {
    at: Instant,
    backoff: Duration,
}

/// The actor task's state (module head). ★It awaits only its endpoint's own calls (bind, event subscription, address read, close) and the
///   links' closing within [`FLUSH`] — never a request to another PC★: revocations, redials ([`REDIAL_WAIT`]) and a stop
///   ([`STOP_DEADLINE`]) wait in its mailbox meanwhile.
struct Actor {
    core: Arc<Core>,
    rx: mpsc::UnboundedReceiver<Msg>,
    running: Option<Running>,
    epoch: u64,
    /// The settings the endpoint last failed with, and how — not retried while they stay (a bind failure: until its retry time).
    failed: Option<(Want, EndpointError, Instant)>,
    /// Quick bind retries left after an endpoint restart.
    quick_binds: u32,
    retry: Option<Retry>,
    /// The redial after a change of this PC's own addresses.
    redial: RedialGate,
}

impl Actor {
    async fn run(mut self) {
        self.reconcile().await;
        loop {
            self.refresh_routes();
            let deadline = self.next_deadline();
            let moved = paths_moved(&mut self.running);
            let msg = match deadline {
                Some(at) => {
                    let wait = self
                        .core
                        .clock
                        .sleep(at.saturating_duration_since(self.core.clock.now()));
                    tokio::select! {
                        msg = self.rx.recv() => msg,
                        () = wait => {
                            self.on_timer().await;
                            continue;
                        }
                        () = moved => {
                            self.read_paths();
                            continue;
                        }
                    }
                }
                None => tokio::select! {
                    msg = self.rx.recv() => msg,
                    () = moved => {
                        self.read_paths();
                        continue;
                    }
                },
            };
            let Some(msg) = msg else {
                self.teardown().await;
                return;
            };
            match msg {
                Msg::Changed => self.reconcile().await,
                Msg::Revoke(node) => self.revoke(node),
                Msg::Rearm => {
                    let actions = lock(&self.core.book).rearm_all();
                    self.execute(actions);
                    self.core.bump();
                }
                Msg::Accepted { epoch, accepted } => self.on_accepted(epoch, accepted),
                Msg::Link { epoch, key, event } => self.on_link(epoch, key, event),
                Msg::Ended { epoch, key } => self.on_ended(epoch, key),
                Msg::Stop(done) => {
                    self.teardown().await;
                    let _ = done.send(());
                    return;
                }
                Msg::Wake => {}
                Msg::Lan { epoch } => self.on_lan(epoch),
                Msg::AddrsChanged { epoch } => {
                    if self.running.as_ref().is_some_and(|r| r.epoch == epoch) {
                        self.redial.changed(self.core.clock.now());
                    }
                }
                Msg::Redial { node, ask } => {
                    // Under the slot's lock: a caller that gave up is never acted for.
                    let mut slot = lock(&ask.slot);
                    if matches!(*slot, RedialSlot::Waiting) {
                        *slot = RedialSlot::Answered(self.redial_one(node));
                        ask.ready.notify_all();
                    }
                }
                #[cfg(test)]
                Msg::FakeAddrsChanged => {
                    if self.running.is_some() {
                        self.redial.changed(self.core.clock.now());
                    }
                }
                #[cfg(test)]
                Msg::FakePath(node, path) => {
                    if let Some(running) = &self.running {
                        running.endpoint.pretend_path(node.as_bytes(), path);
                    }
                }
                #[cfg(test)]
                Msg::Stall(release) => {
                    let _ = release.await;
                }
                #[cfg(test)]
                Msg::Hold(reached, release) => {
                    let _ = reached.send(());
                    let _ = release.await;
                }
                #[cfg(test)]
                Msg::DialState(node, answer) => {
                    let dial = lock(&self.core.book).dial_of(&node);
                    let state = dial
                        .and_then(|key| self.pcs()?.handles.get(&key))
                        .map(|handle| handle.peer.peer_state());
                    let _ = answer.send(state);
                }
            }
        }
    }

    /// The links with other PCs, while the endpoint runs and PCs may link.
    fn pcs(&self) -> Option<&PcLinks> {
        self.running.as_ref()?.pcs.as_ref()
    }

    /// Takes over how each link runs now; a change rings through the network ring limiter, so a link that flaps between paths cannot
    ///   flood the app. The endpoint says when to look ([`LinkPaths::changed`]) — nothing is polled.
    fn read_paths(&mut self) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        let now: HashMap<PeerId, LinkPath> = running
            .paths
            .now()
            .into_iter()
            .map(|(key, path)| (PeerId::from_bytes(key), path))
            .collect();
        let changed = {
            let mut paths = lock(&self.core.paths);
            let changed = *paths != now;
            *paths = now;
            changed
        };
        if changed {
            self.core.ring_network();
        }
    }

    /// Re-reads each PC's chosen link; a newly chosen one first gets this PC's directory snapshot (module head).
    fn refresh_routes(&self) {
        let mut next: HashMap<PeerId, Route> = HashMap::new();
        if let Some(pcs) = self.pcs() {
            let book = lock(&self.core.book);
            for node in book.nodes() {
                // ADR-0390 d4: a PC just removed is still in the book until the actor handles its revocation — never routed to.
                if !self.core.is_trusted(node) {
                    continue;
                }
                let (Some(key), Some(run)) = (book.chosen(node), book.chosen_run(node)) else {
                    continue;
                };
                if let Some(handle) = pcs.handles.get(&key) {
                    next.insert(
                        *node,
                        Route {
                            key,
                            epoch: pcs.epoch,
                            peer: handle.peer.clone(),
                            run,
                        },
                    );
                }
            }
        }
        // ADR-0391: a directory frame counts only from the PC's chosen link — checked against this record, under the copies' lock alone.
        lock(&self.core.copies).set_chosen(
            next.iter()
                .map(|(node, route)| (*node, route.key))
                .collect(),
        );
        let mut publisher = lock(&self.core.publisher);
        let mut routes = lock(&self.core.routes);
        if self.core.host.is_some() {
            for (node, route) in &next {
                let old = routes.get(node);
                let fresh = old.map_or(true, |old| {
                    (old.key, old.epoch, old.run) != (route.key, route.epoch, route.run)
                });
                if fresh {
                    let snapshot = publisher.snapshot();
                    self.core.send_snapshot(&snapshot, node, &route.peer, None);
                }
                // ADR-0391: directory frames count only from the chosen link, so what the other PC sent on this link before it was
                //   chosen here was dropped — ask for its snapshot (again).
                if fresh {
                    if let Err(e) = route.peer.notify(PeerMsg::DirResync) {
                        tracing::debug!(pc = %node, "a directory resync request was not sent: {e}");
                    }
                }
            }
        }
        *routes = next;
    }

    fn next_deadline(&self) -> Option<Instant> {
        let book = self
            .pcs()
            .and_then(|_| lock(&self.core.book).next_deadline());
        let bind = match &self.failed {
            Some((_, EndpointError::Bind(_), at)) => Some(*at),
            _ => None,
        };
        let retry = self.retry.as_ref().map(|r| r.at);
        let net_ring = lock(&self.core.net_ring).due();
        let addr_check = self
            .pcs()
            .and_then(|pcs| pcs.addr_checks.iter().map(|(at, _)| *at).min());
        let redial = self.running.as_ref().and_then(|_| self.redial.due());
        [book, bind, retry, net_ring, addr_check, redial]
            .into_iter()
            .flatten()
            .min()
    }

    async fn on_timer(&mut self) {
        let now = self.core.clock.now();
        // ADR-0506 decision 1: the network's trailing ring — every change that armed or joined it was recorded before this ring. One
        //   ring per trailing ring: rung before a bind retry's reconcile awaits (the limiter took it as rung now), else carried by the
        //   tick's own ring below while the endpoint runs.
        let mut ring = lock(&self.core.net_ring).take_due(now);
        if self.retry.as_ref().is_some_and(|r| r.at <= now) {
            if let Some(retry) = self.retry.as_mut() {
                retry.backoff = (retry.backoff * 2).min(IDENTITY_RETRY_MAX);
                retry.at = now + retry.backoff;
            }
            // Disk and DPAPI — off the async workers; a change comes back as `Changed`.
            let core = self.core.clone();
            tokio::task::spawn_blocking(move || core.retry_store());
        }
        if matches!(&self.failed, Some((_, EndpointError::Bind(_), at)) if *at <= now) {
            if std::mem::take(&mut ring) {
                self.core.bump();
            }
            self.failed = None;
            self.reconcile().await;
        }
        if self.pcs().is_some() {
            let actions = lock(&self.core.book).tick(now);
            self.execute(actions);
            ring = true;
        }
        if ring {
            self.core.bump();
        }
        if self.running.is_some() && self.redial.take(now) {
            self.redial_waiting();
        }
        self.check_addrs(now).await;
    }

    /// The dialing handles waiting out a backoff dial now (this PC's addresses changed) — ★not `reconnect_now`★, which on a live link
    ///   fails its pending requests and redials, and not [`LinkBook::rearm_all`], which only touches handles that gave up.
    fn redial_waiting(&self) {
        let Some(pcs) = self.pcs() else {
            return;
        };
        let busy = |key: LinkKey| {
            pcs.handles.get(&key).is_some_and(|h| {
                matches!(
                    h.peer.peer_state(),
                    PeerState::Dialing | PeerState::Handshaking | PeerState::Live
                )
            })
        };
        let waiting = lock(&self.core.book).waiting_dials(busy);
        for key in waiting {
            if let Some(handle) = pcs.handles.get(&key) {
                tracing::debug!(pc = %handle.node, "this PC's addresses changed — dialing that PC now");
                handle.peer.reconnect_if_waiting();
                #[cfg(test)]
                lock(&self.core.nudged).push(handle.node);
            }
        }
    }

    /// Reads the direct addresses of each linked PC whose check is due and notes them in the addresses file.
    async fn check_addrs(&mut self, now: Instant) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        let Some(pcs) = running.pcs.as_mut() else {
            return;
        };
        let (due, later): (Vec<_>, Vec<_>) =
            pcs.addr_checks.drain(..).partition(|(at, _)| *at <= now);
        pcs.addr_checks = later;
        if due.is_empty() {
            return;
        }
        let endpoint = running.endpoint.clone();
        let mut changed = false;
        for (_, node) in due {
            if lock(&self.core.book).online(&node) != Online::Online {
                continue;
            }
            let addrs = endpoint.remote_direct_addrs(node.as_bytes()).await;
            // The link may have ended or the PC been removed while the endpoint answered.
            if lock(&self.core.book).online(&node) != Online::Online {
                continue;
            }
            #[cfg(test)]
            {
                let hold = lock(&self.core.addr_note_hold).take();
                if let Some((reached, release)) = hold {
                    let _ = reached.send(addrs.clone());
                    let _ = release.await;
                }
            }
            changed |= self.core.note_addrs_if_listed(node, &addrs);
        }
        drop(endpoint);
        if changed {
            self.core.save_addrs_later();
        }
    }

    /// One PC's dialing, asked to try now ([`PeerLink::redial`]).
    fn redial_one(&mut self, node: PeerId) -> Result<Redialed, PeerError> {
        if self.pcs().is_none() {
            return Err(PeerError::NotRunning(self.core.published().not_running()));
        }
        if !self.core.is_trusted(&node) {
            return Err(PeerError::NotFound(node));
        }
        let (online, dial) = {
            let book = lock(&self.core.book);
            (book.online(&node), book.dial_of(&node))
        };
        if online == Online::Online {
            return Ok(Redialed::NotNeeded);
        }
        let rearmed = lock(&self.core.book).rearm(&node);
        if !rearmed.is_empty() {
            self.execute(rearmed);
            self.core.bump();
            return Ok(Redialed::Requested);
        }
        let handle = dial.and_then(|key| self.pcs()?.handles.get(&key));
        match handle {
            Some(handle) if handle.peer.peer_state() == PeerState::Backoff => {
                handle.peer.reconnect_if_waiting();
                Ok(Redialed::Requested)
            }
            _ => Ok(Redialed::NotNeeded),
        }
    }

    /// The waiting same-network events of the running endpoint into the nearby list.
    fn on_lan(&mut self, epoch: u64) {
        let events = lock(&self.core.lan_inbox).take(epoch);
        if !self.running.as_ref().is_some_and(|r| r.epoch == epoch) {
            return;
        }
        let mut changed = false;
        {
            let mut nearby = lock(&self.core.nearby);
            for event in events {
                match event {
                    LanEvent::Seen { key, name, addrs } => {
                        nearby.seen(
                            PeerId::from_bytes(key),
                            name.as_deref(),
                            &addrs,
                            self.core.clock.now(),
                            SystemTime::now(),
                        );
                        changed = true;
                    }
                    LanEvent::Gone { key } => changed |= nearby.gone(&PeerId::from_bytes(key)),
                }
            }
        }
        // ADR-0506 (F4): one network budget — the nearby list rings through the same limiter as the knock rows.
        if changed {
            self.core.ring_network();
        }
    }

    /// Brings the endpoint to what the published state wants. ★Decided again after every await that can take long★ (a teardown
    ///   flushes up to [`FLUSH`]; a start binds and subscribes): the settings may have moved meanwhile — the switch turned off — and
    ///   nothing is bound or started from a stale read.
    async fn reconcile(&mut self) {
        loop {
            if self.reconcile_once().await {
                return;
            }
        }
    }

    /// One pass of [`Actor::reconcile`] — `false` = a teardown ran for a restart, the PCs' links were stopped, or a start found the settings
    ///   moved; decide again from what is published now.
    async fn reconcile_once(&mut self) -> bool {
        let published = self.core.published();
        #[cfg(test)]
        {
            let hold = lock(&self.core.reconcile_hold).take();
            if let Some((reached, release)) = hold {
                let _ = reached.send(());
                let _ = release.await;
            }
        }
        match (published.retries, &self.retry) {
            (true, None) => {
                self.retry = Some(Retry {
                    at: self.core.clock.now() + IDENTITY_RETRY_FIRST,
                    backoff: IDENTITY_RETRY_FIRST,
                })
            }
            (false, Some(_)) => self.retry = None,
            _ => {}
        }
        let Some(want) = published.want(self.core.settings.dev) else {
            self.failed = None;
            self.quick_binds = 0;
            if self.running.is_some() {
                self.teardown().await;
            }
            self.core.set_endpoint(EndpointView::Off);
            return true;
        };
        if self.running.as_ref().is_some_and(|r| r.want == want) {
            self.rename(&published);
            // ADR-0552 decision 5: an off that an on followed before this look ended these links too.
            let ended = self
                .pcs()
                .is_some_and(|pcs| !lock(&self.core.pc_cuts).on_since(pcs.since));
            match (self.pcs().is_some(), published.pcs_may_link()) {
                (true, may_link) if ended || !may_link => {
                    self.stop_pcs().await;
                    return false;
                }
                (false, true) => self.start_pcs(),
                _ => {}
            }
            self.sync_nodes(&published);
            return true;
        }
        if self.running.is_some() {
            // The identity or the network settings changed.
            self.teardown().await;
            self.quick_binds = QUICK_BIND_TRIES;
            return false;
        }
        if self
            .failed
            .as_ref()
            .is_some_and(|(failed, _, _)| *failed == want)
        {
            return true;
        }
        self.failed = None;
        self.bring_up(want, &published).await
    }

    /// Starts the endpoint for `want` — `false` = what is published wants something else once the bind (and, when it succeeded, the
    ///   subscription) is done (nothing was started and no bind error shown; decide again).
    async fn bring_up(&mut self, want: Want, published: &Published) -> bool {
        let Some(secret) = published.key.clone() else {
            return true;
        };
        // ADR-0389: a stored helper URL the adapter refuses is an endpoint error — never replaced by n0's defaults.
        if let Err(why) = check_helpers(want.relay.as_ref(), want.address_lookup.as_ref()) {
            tracing::error!("the peer link endpoint cannot start — a stored helper server URL is refused: {why}");
            let error = EndpointError::HelperRefused(why);
            self.failed = Some((want, error.clone(), self.core.clock.now()));
            self.core.set_endpoint(EndpointView::Error(error));
            return true;
        }
        let name = self.lan_name_of(published);
        let config = iroh_config(
            &want,
            &secret,
            self.core.settings.loopback_only,
            &name,
            offered_protocols(published.pcs_may_link()),
        );
        let accept = IrohAcceptPolicy {
            accept_if: {
                let (gate, endpoint) = (self.core.clone(), want.clone());
                Arc::new(move |key: &[u8; 32], protocol: &[u8]| {
                    let let_in = gate.gate_of(&endpoint, key, protocol)?;
                    let pass: Pass = Box::new(let_in);
                    Ok(Some(pass))
                })
            },
            handshake_timeout: HANDSHAKE_TIMEOUT,
            stream_accept_timeout: STREAM_ACCEPT_TIMEOUT,
            max_pending: ACCEPT_PERMITS,
        };
        let (endpoint, listener) =
            match IrohEndpoint::bind(config, accept, self.core.clock.clone()).await {
                Ok(bound) => bound,
                Err(e) => {
                    #[cfg(test)]
                    {
                        let hold = lock(&self.core.bind_error_hold).take();
                        if let Some((reached, release)) = hold {
                            let _ = reached.send(());
                            let _ = release.await;
                        }
                    }
                    // The same re-check as after a successful bind below: when the settings wanted now differ from the ones bound for, the
                    //   failure is not shown and the quick retries left stay for the settings wanted now.
                    if self.core.published().want(self.core.settings.dev).as_ref() != Some(&want) {
                        tracing::debug!("peer link bind failure for stale settings discarded: {e}");
                        return false;
                    }
                    let error = EndpointError::Bind(BindFailure::of(&e, want.listen_port));
                    if self.quick_binds > 0 {
                        // Just restarted — the old endpoint may hold the port a moment longer; the view stays as it is.
                        self.quick_binds -= 1;
                        tracing::debug!(
                            "the peer link endpoint could not bind yet, retrying shortly: {e}"
                        );
                        self.failed = Some((want, error, self.core.clock.now() + QUICK_BIND_RETRY));
                        return true;
                    }
                    tracing::warn!(
                        retry_in_secs = BIND_RETRY.as_secs(),
                        "the peer link endpoint could not bind: {e}"
                    );
                    self.failed = Some((want, error.clone(), self.core.clock.now() + BIND_RETRY));
                    self.core.set_endpoint(EndpointView::Error(error));
                    return true;
                }
            };
        #[cfg(test)]
        {
            let hold = lock(&self.core.bind_hold).take();
            if let Some((reached, release)) = hold {
                let _ = reached.send(());
                let _ = release.await;
            }
        }
        #[cfg(test)]
        if let Some(lan) = &*lock(&self.core.pretend_lan) {
            endpoint.pretend_lan(lan);
        }
        // Right after the bind: the mDNS service does not replay what it saw before a subscription (`LanEvents`).
        let lan_events = if want.lan {
            endpoint.lan_events().await
        } else {
            None
        };
        // A change saved during the bind or the subscription (the switch off) wins: no accept, dial or `Up` from the settings read
        //   before them. The failed bind above makes the same check. Who may link is read again below.
        let published = self.core.published();
        if published.want(self.core.settings.dev).as_ref() != Some(&want) {
            tracing::debug!(
                "the peer link settings changed while the endpoint started — closing it unused"
            );
            drop(lan_events);
            drop(listener);
            endpoint.close().await;
            // As after a restart's teardown: the port just closed may be held a moment longer.
            self.quick_binds = self.quick_binds.max(QUICK_BIND_TRIES);
            return false;
        }
        self.quick_binds = 0;
        self.epoch += 1;
        let mut watchers = Vec::new();
        let (ask_lan, lan_asked) = mpsc::unbounded_channel();
        if want.lan {
            match lan_events {
                Some(events) => watchers.push(tokio::spawn(forward_lan(
                    events,
                    lan_asked,
                    self.core.clone(),
                    self.epoch,
                ))),
                None => tracing::warn!("the same-network events could not be subscribed — PCs nearby stay unlisted until the endpoint restarts"),
            }
        }
        watchers.push(tokio::spawn(forward_addr_changes(
            endpoint.local_addr_changes(),
            self.core.tx.clone(),
            self.epoch,
        )));
        let accept_task = tokio::spawn(accept_loop(listener, self.core.tx.clone(), self.epoch));
        let addrs = endpoint.bound_addrs();
        #[cfg(test)]
        if let Some((node, path)) = lock(&self.core.early_path).take() {
            endpoint.pretend_path(node.as_bytes(), path);
        }
        let paths = endpoint.link_paths();
        tracing::info!(addrs = ?addrs, pc = %want.id, "peer link endpoint up");
        self.running = Some(Running {
            epoch: self.epoch,
            want,
            endpoint,
            accept_task,
            pcs: None,
            phones: self.core.phones.clone(),
            lan_name: name,
            ask_lan,
            paths,
            watchers,
            closed: false,
        });
        // The subscription does not replay what the table held before it — the endpoint takes connections from its bind on.
        self.read_paths();
        if published.pcs_may_link() {
            self.start_pcs();
        } else if let Some(running) = &self.running {
            // PCs may have been switched off since the bind offered them.
            offer(&running.endpoint, false);
        }
        self.sync_nodes(&published);
        // Before Up, so whoever sees this start's Up finds it counted.
        #[cfg(test)]
        self.core
            .bring_ups
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        // Up only once the listed PCs are tracked — a link that comes up is then never taken for an unlisted PC's.
        self.core.set_endpoint(EndpointView::Up { addrs });
        true
    }

    /// Offers the PCs' protocol and starts dialing the listed ones, on the running endpoint.
    fn start_pcs(&mut self) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        offer(&running.endpoint, true);
        self.epoch += 1;
        // ADR-0389 d8: the duplicate evidence lives for the daemon run — only links and dialing start over.
        let restarted = lock(&self.core.book).restart(running.want.id);
        let registry = Registry::new(
            Arc::new(PeerWire),
            Arc::new(PeerDialer {
                iroh: running.endpoint.dialer(peer_protocol()),
                core: self.core.clone(),
            }),
            self.core.clock.clone(),
            policy(),
        );
        lock(&self.core.resyncs).epoch = self.epoch;
        running.pcs = Some(PcLinks {
            since: lock(&self.core.pc_cuts).now(),
            epoch: self.epoch,
            registry,
            handles: HashMap::new(),
            addresses: HashMap::new(),
            addr_checks: Vec::new(),
            core: self.core.clone(),
        });
        self.execute(restarted);
    }

    /// Takes the PCs' protocol off the offer and closes every link with a PC, letting each send what it holds. The endpoint and the phones'
    ///   links stay.
    async fn stop_pcs(&mut self) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        offer(&running.endpoint, false);
        let Some(pcs) = running.pcs.take() else {
            return;
        };
        self.close_pcs(pcs).await;
        self.core.bump();
        tracing::info!("links with other PCs stopped");
    }

    async fn close_pcs(&self, pcs: PcLinks) {
        // The drain tasks keep reading these inboxes to the end; this task drains none of them.
        if pcs.registry.close_all(FLUSH).await.is_err() {
            tracing::debug!("not every peer link finished closing within the flush deadline");
        }
        // Its links are gone; their resync state with them (link keys are never reused, so this only frees memory). Its drains may still
        //   read a request until the drop below cuts them — the retired epoch keeps such a request from adding state back (`on_resync`).
        let mut resyncs = lock(&self.core.resyncs);
        resyncs.epoch = 0;
        resyncs.links.clear();
        drop(resyncs);
        // Cuts whatever did not finish within the flush.
        drop(pcs);
    }

    /// Closes every link and the endpoint.
    async fn teardown(&mut self) {
        if self.running.is_some() {
            // ADR-0552 decision 6: first of all. Its gate lets nobody in any more — this endpoint is not wanted, or the link stops — and a link that
            //   gate let in before is dropped when it gets here ([`Actor::on_accepted`]).
            self.core.phones.admissions.cut_all(PhoneCut::GoingAway);
        }
        let Some(mut running) = self.running.take() else {
            return;
        };
        #[cfg(test)]
        {
            let hold = lock(&self.core.teardown_hold).take();
            if let Some((reached, release)) = hold {
                let _ = reached.send(());
                let _ = release.await;
            }
        }
        running.accept_task.abort();
        let _ = (&mut running.accept_task).await;
        for watcher in &running.watchers {
            watcher.abort();
        }
        lock(&self.core.nearby).clear();
        lock(&self.core.paths).clear();
        lock(&self.core.lan_inbox).events.clear();
        if let Some(pcs) = running.pcs.take() {
            self.close_pcs(pcs).await;
        }
        running.endpoint.close().await;
        running.closed = true;
        drop(running);
        // No PC or phone removed while this endpoint ran keeps its entry (`sync_nodes` does this while it runs).
        if self.core.forget_unlisted_addrs() {
            self.core.save_addrs_later();
        }
        tracing::info!("peer link endpoint down");
        self.core.set_endpoint(EndpointView::Off);
    }

    /// The name this PC announces on the same network — the computer name or the ID end when none is set.
    fn lan_name_of(&self, published: &Published) -> String {
        published
            .network
            .as_ref()
            .and_then(|network| {
                lan_name(
                    network,
                    self.core.settings.computer_name.as_deref(),
                    published.id,
                )
            })
            .unwrap_or_default()
    }

    /// Announces a changed LAN name at once — no restart, the links stay.
    fn rename(&mut self, published: &Published) {
        let name = self.lan_name_of(published);
        let Some(running) = self.running.as_mut().filter(|r| r.want.lan) else {
            return;
        };
        if running.lan_name != name {
            running.endpoint.set_lan_name(&name);
            running.lan_name = name;
        }
    }

    /// Lines the book and the handles up with the listed PCs.
    fn sync_nodes(&mut self, published: &Published) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        if self.core.forget_unlisted_addrs() {
            self.core.save_addrs_later();
        }
        let Some(pcs) = running.pcs.as_mut() else {
            return;
        };
        let mut actions = Vec::new();
        let gone: Vec<PeerId> = {
            let mut book = lock(&self.core.book);
            for peer in &published.peers {
                actions.extend(book.ensure(peer.id));
            }
            let gone: Vec<PeerId> = book
                .nodes()
                .filter(|id| !published.peers.iter().any(|p| p.id == **id))
                .copied()
                .collect();
            for id in &gone {
                book.forget(id);
            }
            gone
        };
        for id in gone {
            close_node(pcs, &id);
            pcs.addresses.remove(&id);
            lock(&self.core.copies).drop_node(&id);
            lock(&self.core.inbound).remove(&id);
        }
        for peer in &published.peers {
            let before = pcs.addresses.insert(peer.id, peer.address);
            if before.is_some_and(|before| before != peer.address) {
                // A handle waiting out its backoff tries the new address now; one mid-attempt or live keeps going. ★Not
                //   `reconnect_now` after a look at the state★ — the link may come up between the two, and that call would cut it.
                for handle in pcs.handles.values() {
                    if handle.node == peer.id && handle.dir == Dir::Dialed {
                        handle.peer.reconnect_if_waiting();
                    }
                }
            }
        }
        self.execute(actions);
    }

    fn revoke(&mut self, node: PeerId) {
        lock(&self.core.book).forget(&node);
        if let Some(pcs) = self.running.as_mut().and_then(|r| r.pcs.as_mut()) {
            close_node(pcs, &node);
            pcs.addresses.remove(&node);
        }
        // A listed PC is dialed, so it was perhaps never reported (`LanEvents`) — off the list it belongs among the PCs nearby. Without Local network
        //   nobody listens.
        if let Some(running) = &self.running {
            let _ = running.ask_lan.send(node);
        }
    }

    fn on_accepted(&mut self, epoch: u64, mut accepted: Accepted) {
        let Some(running) = self.running.as_mut().filter(|r| r.epoch == epoch) else {
            return;
        };
        let node = accepted
            .info()
            .peer_key
            .as_deref()
            .and_then(|key| <[u8; 32]>::try_from(key).ok())
            .map(PeerId::from_bytes);
        let let_in = accepted
            .take_pass()
            .and_then(|pass| pass.downcast::<LetIn>().ok());
        // Dropping a link closes its connection.
        let (Some(node), Some(let_in)) = (node, let_in) else {
            tracing::error!(
                "an accepted link came without its key or the gate's decision — dropped"
            );
            return;
        };
        let since = match *let_in {
            LetIn::Phone(admission) => return self.hand_over(accepted, admission),
            LetIn::Pc(since) => since,
        };
        // It waited since the gate let it in: the switch went off, or that PC was removed — whatever they say again by now.
        let stands = self.core.published().pcs_may_link()
            && self.core.is_trusted(&node)
            && lock(&self.core.pc_cuts).stands(&node, since);
        let Some(pcs) = running.pcs.as_mut().filter(|_| stands) else {
            tracing::debug!(pc = %node, "an accepted link of a PC that may not link any more — dropped");
            return;
        };
        let key = lock(&self.core.book).accepted_key();
        let notes = Arc::new(HandshakeNotes::default());
        let handshake = PeerHandshake::new(
            Role::Accept,
            node,
            self.core.instance,
            self.core.book.clone(),
            self.core.clock.clone(),
            notes.clone(),
        );
        let (peer, inbox) = pcs.registry.attach(
            Label::new(format!("acc-{key}")),
            accepted,
            Arc::new(handshake),
        );
        tracing::debug!(pc = %node, key, "peer link accepted");
        let drain = tokio::spawn(drain(
            self.core.clone(),
            pcs.epoch,
            key,
            node,
            Dir::Accepted,
            peer.clone(),
            inbox,
        ));
        pcs.handles.insert(
            key,
            Handle {
                node,
                dir: Dir::Accepted,
                peer,
                notes,
                drain,
            },
        );
    }

    /// Hands a phone's link to the door with the admission the gate entered it under. One that was cut on the way is closed there, with its reason.
    // ADR-0552
    fn hand_over(&self, accepted: Accepted, admission: Admission) {
        tracing::debug!(phone = %admission.phone(), "phone link accepted");
        self.core
            .phones
            .door
            .hand_over(accepted, admission, self.core.clone());
    }

    fn start_dial(&mut self, node: PeerId, key: LinkKey) {
        let Some(pcs) = self.running.as_mut().and_then(|r| r.pcs.as_mut()) else {
            return;
        };
        let notes = Arc::new(HandshakeNotes::default());
        let handshake = PeerHandshake::new(
            Role::Dial,
            node,
            self.core.instance,
            self.core.book.clone(),
            self.core.clock.clone(),
            notes.clone(),
        );
        // One label per PC: a new dialing handle replaces whatever the old one left.
        let (peer, inbox) = pcs.registry.add(
            Label::new(format!("dial-{node}")),
            Address::new(format!("{DIAL_PREFIX}{node}")),
            Arc::new(handshake),
        );
        let drain = tokio::spawn(drain(
            self.core.clone(),
            pcs.epoch,
            key,
            node,
            Dir::Dialed,
            peer.clone(),
            inbox,
        ));
        pcs.handles.insert(
            key,
            Handle {
                node,
                dir: Dir::Dialed,
                peer,
                notes,
                drain,
            },
        );
    }

    /// The PCs' links that events of `epoch` are about — `None` = links stopped since.
    fn pcs_of(&mut self, epoch: u64) -> Option<&mut PcLinks> {
        self.running
            .as_mut()?
            .pcs
            .as_mut()
            .filter(|pcs| pcs.epoch == epoch)
    }

    fn on_link(&mut self, epoch: u64, key: LinkKey, event: LinkEvent) {
        let core = self.core.clone();
        let Some(pcs) = self.pcs_of(epoch) else {
            return;
        };
        let Some(handle) = pcs.handles.get(&key) else {
            return;
        };
        let (node, dir) = (handle.node, handle.dir);
        let now = core.clock.now();
        let actions = match event {
            LinkEvent::Up => match handle.notes.take_run() {
                Some(run) => {
                    tracing::info!(pc = %node, ?dir, %run, "peer link up");
                    // ADR-0464 decision 4: the time now, and again when the last link ends (ADR-0600 decision 3); the addresses now and again later (it
                    //   may be relay-only yet).
                    core.note_linked(&[node]);
                    pcs.addr_checks
                        .extend(ADDR_CHECKS.iter().map(|delay| (now + *delay, node)));
                    let mut book = lock(&core.book);
                    // ADR-0388 d7: a dialing handle between attempts is closed at once; only one mid-attempt is left to the tie-break.
                    let dial_idle = book
                        .dial_of(&node)
                        .filter(|dial| *dial != key)
                        .and_then(|dial| pcs.handles.get(&dial))
                        .is_some_and(|dial| {
                            matches!(
                                dial.peer.peer_state(),
                                PeerState::Idle | PeerState::Backoff | PeerState::GaveUp(_)
                            )
                        });
                    book.link_up(node, key, dir, run, dial_idle, now)
                }
                None => {
                    tracing::warn!(pc = %node, "a peer link came up without a recorded Hello — closed");
                    vec![Action::Close {
                        key,
                        how: CloseAs::GoingAway,
                        reason: "no hello",
                    }]
                }
            },
            LinkEvent::Down => {
                let actions = core.end_links(&[node], |book| book.link_down(key, now));
                tracing::info!(pc = %node, ?dir, "peer link down");
                actions
            }
            LinkEvent::Failed => lock(&core.book).dial_failed(key),
            LinkEvent::GaveUp { rejected: true } => {
                let why = handle.notes.refusal();
                tracing::warn!(pc = %node, ?why, "the other PC refused this one — dialing waits for a re-arm");
                lock(&core.book).dial_gave_up(key, why, now)
            }
            LinkEvent::GaveUp { rejected: false } => {
                tracing::warn!(pc = %node, "dialing gave up");
                Vec::new()
            }
            LinkEvent::ProbeAck(nonce) => lock(&core.book).probe_ack(key, nonce, now),
            LinkEvent::NotTrusted => {
                close_node(pcs, &node);
                Vec::new()
            }
        };
        self.execute(actions);
        self.core.bump();
    }

    fn on_ended(&mut self, epoch: u64, key: LinkKey) {
        let Some(pcs) = self.pcs_of(epoch) else {
            return;
        };
        let node = pcs.handles.remove(&key).map(|handle| handle.node);
        lock(&self.core.resyncs).links.remove(&key);
        let now = self.core.clock.now();
        let actions = self
            .core
            .end_links(node.as_slice(), |book| book.handle_ended(key, now));
        self.execute(actions);
        self.core.bump();
    }

    fn execute(&mut self, actions: Vec<Action>) {
        for action in actions {
            let Some(pcs) = self.running.as_mut().and_then(|r| r.pcs.as_mut()) else {
                return;
            };
            match action {
                Action::Close { key, how, reason } => {
                    if let Some(handle) = pcs.handles.get(&key) {
                        // The close proceeds without awaiting the returned future.
                        drop(handle.peer.close_after_flush(close_code(how), reason));
                    }
                }
                Action::Send { key, msg } => {
                    if let Some(handle) = pcs.handles.get(&key) {
                        let kind = msg.kind();
                        if let Err(e) = handle.peer.notify(msg) {
                            tracing::debug!(pc = %handle.node, kind, "a peer link message was not sent: {e}");
                        }
                    }
                }
                Action::AddDial { node, key } => {
                    if self.core.is_trusted(&node) {
                        self.start_dial(node, key);
                    }
                }
                Action::Redial { key } => {
                    if let Some(handle) = pcs.handles.get(&key) {
                        handle.notes.rearm();
                        handle.peer.reconnect_now();
                    }
                }
            }
        }
    }
}

/// Changes what `endpoint` offers. New connections only: the links of a protocol taken off are the caller's to close.
fn offer(endpoint: &IrohEndpoint, pcs_may_link: bool) {
    if let Err(e) = endpoint.set_protocols(offered_protocols(pcs_may_link)) {
        // Only a protocol no endpoint could offer is refused, and the bind has taken both.
        tracing::error!(
            pcs_may_link,
            "the offered protocols could not be changed: {e}"
        );
    }
}

/// Waits until a link of the running endpoint came up, ended or moved to another path — forever while no endpoint runs.
async fn paths_moved(running: &mut Option<Running>) {
    match running {
        Some(running) => running.paths.changed().await,
        None => std::future::pending().await,
    }
}

/// Cuts every handle of `node` as refused, at once — trust was withdrawn, nothing more is owed to that PC: no flush, and no wait for
///   the PC to acknowledge what was written (transport `Peer::abort`), so a PC that stops reading or answering cannot hold the link.
// ADR-0390 d4
fn close_node(pcs: &PcLinks, node: &PeerId) {
    for handle in pcs.handles.values().filter(|h| h.node == *node) {
        handle
            .peer
            .abort(CloseCode::HANDSHAKE_REJECTED, "not paired");
    }
}

/// A `peer.add` entry token — 16 random hex digits, so a token an app kept from an earlier daemon run never names an insertion of this
///   one (the tokens are memory only).
fn entry_token(seq: &std::sync::atomic::AtomicU64) -> String {
    let mut bytes = [0u8; 8];
    match getrandom::getrandom(&mut bytes) {
        Ok(()) => engram_dashboard_base::text::hex_lower(&bytes),
        // No OS randomness: unique within this run (`seq`, the link's counter) and unlikely to repeat an earlier run's (the time).
        Err(e) => {
            tracing::debug!("no random entry token, using the time and a counter: {e}");
            let nanos = SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let n = seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            format!("{nanos:x}{n:04x}")
        }
    }
}

fn nonce_seed() -> u64 {
    let mut bytes = [0u8; 8];
    if let Err(e) = getrandom::getrandom(&mut bytes) {
        // A predictable seed only lets a PC already trusted on that very link guess a probe nonce.
        tracing::debug!("no random probe nonce seed, starting from zero: {e}");
    }
    u64::from_le_bytes(bytes)
}

/// Hands every accepted link to the actor until the endpoint closes.
async fn accept_loop(mut listener: IrohListener, tx: mpsc::UnboundedSender<Msg>, epoch: u64) {
    loop {
        match listener.accept().await {
            Ok(accepted) => {
                if tx.send(Msg::Accepted { epoch, accepted }).is_err() {
                    return;
                }
            }
            Err(e) => {
                tracing::debug!("the peer link listener ended: {e}");
                return;
            }
        }
    }
}

/// Hands the endpoint's same-network events to the actor until the endpoint closes — through the bounded [`LanInbox`], one wake-up
///   per batch, so a busy LAN cannot pile messages up ahead of the switch, redials and link events in the actor's mailbox.
///   Each PC that comes on `asked` is asked for: what the same network knows of it comes as an event too.
async fn forward_lan(
    mut events: adapter::LanEvents,
    mut asked: mpsc::UnboundedReceiver<PeerId>,
    core: Arc<Core>,
    epoch: u64,
) {
    loop {
        let event = tokio::select! {
            Some(node) = asked.recv() => {
                events.ask_for(node.as_bytes());
                continue;
            }
            event = events.next() => event,
        };
        let Some(event) = event else { return };
        let wake = lock(&core.lan_inbox).push(epoch, event);
        if wake && core.tx.send(Msg::Lan { epoch }).is_err() {
            return;
        }
    }
}

/// Same-network events between the forwarding task and the actor. At most [`LAN_INBOX_CAP`] wait; past it the oldest goes — a dropped
///   `Gone` leaves that row until it is replaced or evicted (the nearby list is bounded too), a dropped `Seen` comes back with that
///   PC's next record change.
#[derive(Debug, Default)]
struct LanInbox {
    epoch: u64,
    events: std::collections::VecDeque<LanEvent>,
}

impl LanInbox {
    /// Queues `event` of endpoint `epoch` (another epoch's leftovers go). Returns whether the actor must be woken — the inbox was
    ///   empty, so no wake-up is pending for it.
    fn push(&mut self, epoch: u64, event: LanEvent) -> bool {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.events.clear();
        }
        let wake = self.events.is_empty();
        self.events.push_back(event);
        if self.events.len() > LAN_INBOX_CAP {
            self.events.pop_front();
        }
        wake
    }

    /// Everything waiting for endpoint `epoch`. A late wake-up of an older endpoint takes nothing and leaves the queue to its own.
    fn take(&mut self, epoch: u64) -> Vec<LanEvent> {
        if self.epoch != epoch {
            return Vec::new();
        }
        std::mem::take(&mut self.events).into()
    }
}

/// One [`PeerLink::redial`] waiting for the actor. ★Acted on only while the caller still waits★: the caller marks it abandoned when
///   it gives up, the actor acts only on one still waiting — both under the slot's lock — so a caller told "busy" never has its redial
///   run afterwards.
#[derive(Default)]
pub(crate) struct RedialAsk {
    slot: Mutex<RedialSlot>,
    ready: std::sync::Condvar,
}

#[derive(Default)]
enum RedialSlot {
    #[default]
    Waiting,
    Answered(Result<Redialed, PeerError>),
    Abandoned,
}

/// A [`RedialAsk`] as the actor's message carries it. Dropped unanswered — the actor ended before it took the message (a stop queued
///   ahead of it, an abort) — it answers `NotRunning(Down)` at once, so the caller does not wait out its patience for a busy answer.
// ADR-0519
pub(crate) struct RedialReply(pub(crate) Arc<RedialAsk>);

impl std::ops::Deref for RedialReply {
    type Target = RedialAsk;

    fn deref(&self) -> &RedialAsk {
        &self.0
    }
}

impl Drop for RedialReply {
    fn drop(&mut self) {
        let mut slot = lock(&self.0.slot);
        if matches!(*slot, RedialSlot::Waiting) {
            *slot = RedialSlot::Answered(Err(PeerError::NotRunning(NotRunning::Down)));
            self.0.ready.notify_all();
        }
    }
}

impl RedialAsk {
    /// The actor's answer, or [`Blocked::Busy`] after `patience` (then nothing is done).
    fn wait(&self, patience: Duration) -> Result<Redialed, PeerError> {
        let slot = lock(&self.slot);
        let (mut slot, _) = self
            .ready
            .wait_timeout_while(slot, patience, |slot| matches!(slot, RedialSlot::Waiting))
            .unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *slot, RedialSlot::Abandoned) {
            RedialSlot::Answered(answer) => answer,
            RedialSlot::Waiting | RedialSlot::Abandoned => Err(PeerError::Blocked(Blocked::Busy)),
        }
    }
}

/// Tells the actor each change of this endpoint's own direct addresses until the endpoint closes.
async fn forward_addr_changes(
    mut changes: adapter::LocalAddrChanges,
    tx: mpsc::UnboundedSender<Msg>,
    epoch: u64,
) {
    while changes.next().await.is_some() {
        if tx.send(Msg::AddrsChanged { epoch }).is_err() {
            return;
        }
    }
}

/// What to do with one message from `node` on the handle `key`. ★Every frame is checked against the list as it is now★ (ADR-0390 d4).
///   Only the first `ProbeAck` with the nonce of the probe open on that link reaches the actor, and a `Duplicate` warning is logged only when it changes the PC's
///   warning — a broken peer repeating either cannot fill the actor's queue or the log.
fn route(core: &Core, node: &PeerId, key: LinkKey, msg: PeerMsg) -> Routed {
    if !core.is_trusted(node) {
        return Routed::NotTrusted;
    }
    match msg {
        PeerMsg::Probe { nonce } => Routed::Reply(PeerMsg::ProbeAck { nonce }),
        PeerMsg::ProbeAck { nonce } => {
            if lock(&core.book).claim_probe_answer(key, nonce) {
                Routed::Forward(LinkEvent::ProbeAck(nonce))
            } else {
                tracing::debug!(pc = %node, "a ProbeAck that answers no open probe on this link (or not first) — dropped");
                Routed::Drop
            }
        }
        PeerMsg::Duplicate { kind } => {
            if lock(&core.book).duplicate_reported(node, kind) {
                tracing::warn!(pc = %node, ?kind, "that PC reports this PC's identity in use by another running copy — look for a second running copy; a new key re-pairs every PC");
                core.bump();
            }
            Routed::Drop
        }
        PeerMsg::Hello { .. } => {
            tracing::debug!(pc = %node, "a Hello after the handshake — ignored");
            Routed::Drop
        }
        PeerMsg::Mail(mail) => Routed::Mail(mail),
        PeerMsg::ReplyOverdue { request_id } => Routed::Overdue(request_id),
        PeerMsg::DirSnapshot(snapshot) => Routed::Snapshot(snapshot),
        PeerMsg::DirDelta(delta) => Routed::Delta(delta),
        PeerMsg::DirResync => Routed::Resync,
        PeerMsg::MailVerdict(_) => {
            // Verdicts are matched to their request in the transport; one that reaches the inbox answers no waiting request (late).
            tracing::debug!(pc = %node, "a mail verdict no request waits for (past its deadline) — dropped");
            Routed::Drop
        }
    }
}

/// Queues an inbound mail and starts what may run ([`super::mail`] module head).
fn on_mail(core: &Arc<Core>, node: PeerId, mail: Mail, reply: Reply) {
    if core.host.is_none() {
        let refusal = Refusal {
            code: "REMOTE_REFUSED",
            reason: "remote mail is not enabled on this PC".to_string(),
        };
        answer(&node, &reply, &mail.id, refuse_all(&mail, &refusal));
        return;
    }
    if mail.rows.len() > MAX_MAIL_ROWS {
        tracing::warn!(pc = %node, rows = mail.rows.len(), "a mail from that PC names more agents than one mail may — refused");
        let refusal = Refusal {
            code: "REMOTE_REFUSED",
            reason: format!("more than {MAX_MAIL_ROWS} recipients in one mail"),
        };
        answer(&node, &reply, &mail.id, refuse_all(&mail, &refusal));
        return;
    }
    // ADR-0411: the frame cap is sized for directories — a mail is bounded on its own before it is held in the queue.
    let bytes = mail_bytes(&mail);
    if bytes > MAX_MAIL_BYTES {
        tracing::warn!(pc = %node, bytes, "a mail from that PC is larger than one mail may be — refused");
        let refusal = Refusal {
            code: "REMOTE_REFUSED",
            reason: format!("the mail is over {} KiB", MAX_MAIL_BYTES >> 10),
        };
        answer(&node, &reply, &mail.id, refuse_all(&mail, &refusal));
        return;
    }
    let arrived = core.clock.now();
    let pushed = lock(&core.inbound)
        .entry(node)
        .or_insert_with(|| {
            Inbound::new(
                core.inbound_gen
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel),
            )
        })
        .push(mail, arrived, reply);
    if let Err(job) = pushed {
        tracing::warn!(pc = %node, "a mail from that PC was refused — its receive queue is full");
        let refusal = Refusal {
            code: "REMOTE_LIMIT",
            reason: "receiver busy — too many mails from this PC are waiting".to_string(),
        };
        answer(
            &node,
            &job.reply,
            &job.mail.id,
            refuse_all(&job.mail, &refusal),
        );
        return;
    }
    run_inbound(core, node);
}

/// Starts the frames of `node`'s receive queue that may run now, each on the blocking pool; drops the expired ones.
fn run_inbound(core: &Arc<Core>, node: PeerId) {
    let now = core.clock.now();
    let started = match lock(&core.inbound).get_mut(&node) {
        Some(queue) => queue.start(now),
        None => return,
    };
    for job in started.expired {
        // ADR-0404 d5: the sender has reported it unconfirmed by now; running it late would break the overdue grace.
        tracing::warn!(pc = %node, waited_s = now.saturating_duration_since(job.arrived).as_secs(), "a mail from that PC waited past its transport deadline — dropped");
    }
    for job in started.run {
        let core_for_job = core.clone();
        core.runtime
            .spawn_blocking(move || run_job(core_for_job, node, job));
    }
}

/// Runs one inbound frame on the blocking pool. Its queue slot is given back on every exit, a panic included ([`Finished`]).
fn run_job(core: Arc<Core>, node: PeerId, job: Job<Reply>) {
    let _finished = Finished {
        core: core.clone(),
        node,
        gen: job.gen,
        tokens: job.tokens().to_vec(),
    };
    // ADR-0404 d5: the job may have waited for a blocking thread — past the deadline since arrival it is dropped, not run late.
    let waited = core.clock.now().saturating_duration_since(job.arrived);
    if waited > MAIL_DEADLINE {
        tracing::warn!(pc = %node, waited_s = waited.as_secs(), "a mail from that PC waited past its transport deadline — dropped");
        return;
    }
    let pc = core.published().trusted(&node).map(|p| p.name.clone());
    match (pc, &core.host) {
        (Some(pc), Some(host)) => {
            let rows = host
                .mail(node, &pc, &job.mail, job.arrived)
                .unwrap_or_else(|refusal| refuse_all(&job.mail, &refusal));
            answer(&node, &job.reply, &job.mail.id, rows);
        }
        _ => {
            tracing::debug!(pc = %node, "a mail from a PC no longer trusted — dropped");
        }
    }
}

/// Gives a running frame's slot and tokens back to the queue it started from (not to a newer queue of the same PC) and starts what may
///   run next — on drop, so a panic in the host does not leak the slot.
struct Finished {
    core: Arc<Core>,
    node: PeerId,
    gen: u64,
    tokens: Vec<String>,
}

impl Drop for Finished {
    fn drop(&mut self) {
        {
            let mut inbound = lock(&self.core.inbound);
            if let Some(queue) = inbound
                .get_mut(&self.node)
                .filter(|queue| queue.gen() == self.gen)
            {
                queue.finish(&self.tokens);
                if queue.is_idle() {
                    inbound.remove(&self.node);
                }
            }
        }
        run_inbound(&self.core, self.node);
    }
}

/// Sends a verdict on the connection the mail came on — after a reconnect it is not sent (the sender reports that mail unconfirmed).
fn answer(node: &PeerId, reply: &Reply, id: &str, mut rows: Vec<super::wire::VerdictRow>) {
    // ADR-0390: an answer over the frame cap would end this PC's own link — rows are left out until it fits (the sender settles them
    //   unconfirmed).
    let mut verdict = PeerMsg::MailVerdict(MailVerdict {
        id: id.to_string(),
        rows: Vec::new(),
    });
    loop {
        if let PeerMsg::MailVerdict(v) = &mut verdict {
            v.rows = std::mem::take(&mut rows);
        }
        if encoded_len(&verdict).is_ok_and(|n| n <= MAX_FRAME_BYTES) {
            break;
        }
        if let PeerMsg::MailVerdict(v) = &mut verdict {
            rows = std::mem::take(&mut v.rows);
        }
        if rows.pop().is_none() {
            break;
        }
        tracing::warn!(pc = %node, "a mail verdict over the frame cap — a row left out");
    }
    if let Err(e) = reply.peer.notify_in(reply.generation, verdict) {
        tracing::debug!(pc = %node, "a mail verdict was not sent — the link it came on is gone: {e}");
    }
}

/// Applies a directory frame from `node`'s link `key` to its copy; a frame that does not follow the copy asks for a fresh snapshot on the
///   same connection.
fn on_directory(core: &Core, node: PeerId, key: LinkKey, reply: &Reply, mut frame: Routed) {
    // One spelling per agent id, so the same agent written two ways is one row (dedup, shared-id checks).
    let canonical = |id: &mut String| {
        if let Ok(uuid) = uuid::Uuid::parse_str(id) {
            *id = uuid.to_string();
        }
    };
    match &mut frame {
        Routed::Snapshot(snapshot) => {
            snapshot
                .agents
                .iter_mut()
                .for_each(|a| canonical(&mut a.id));
            // Sorted here, off the copies' lock — the sort under it then finds the rows in order.
            sort(&mut snapshot.agents);
        }
        Routed::Delta(delta) => {
            delta.upsert.iter_mut().for_each(|a| canonical(&mut a.id));
            delta.remove.iter_mut().for_each(canonical);
        }
        _ => return,
    }
    let problems_of = |frame: &Routed| -> HashMap<String, &'static str> {
        let rows: Vec<&DirAgent> = match frame {
            Routed::Snapshot(snapshot) => snapshot.agents.iter().collect(),
            Routed::Delta(delta) => delta.upsert.iter().collect(),
            _ => Vec::new(),
        };
        rows.iter()
            .zip(core.row_problems(&rows))
            .filter_map(|(row, why)| why.map(|why| (row.id.clone(), why)))
            .collect()
    };
    // The host's checks run before the copies' lock is taken; the version is read first, so a change it does not show is one the
    //   re-check of the copies (`Core::recheck_copies`, after the change) will see.
    let version = core.local_ids_version();
    let mut problems = problems_of(&frame);
    #[cfg(test)]
    hold_directory(core, &frame);
    let (applied, report) = {
        let mut copies = lock(&core.copies);
        // ADR-0391: only the PC's chosen link writes its copy. A frame on any other link, or before the actor has chosen one, is
        //   dropped; every newly chosen link asks for the snapshot (`Actor::refresh_routes`).
        if !copies.is_chosen(&node, key) {
            tracing::debug!(pc = %node, "a directory frame on a link that is not that PC's chosen one — dropped");
            return;
        }
        // ADR-0390 d4: a removal between the frame's trust check and here has dropped the copy — it must not come back.
        if !core.is_trusted(&node) {
            return;
        }
        // ADR-0391: this PC's agent ids changed since the rows were checked, and the copies' re-check may already have run — check
        //   again here, so a row naming a new local agent is not committed past it.
        if core.local_ids_version() != version {
            problems = problems_of(&frame);
        }
        let check = |row: &DirAgent| problems.get(&row.id).copied();
        let applied = match frame {
            Routed::Snapshot(snapshot) => copies.snapshot(node, snapshot, &check),
            Routed::Delta(delta) => copies.delta(node, delta, &check),
            _ => return,
        };
        (applied, copies.take_report())
    };
    core.warn_directory(&node, report);
    match applied {
        Applied::Updated => core.bump(),
        Applied::Resync => {
            if let Err(e) = reply.peer.notify_in(reply.generation, PeerMsg::DirResync) {
                tracing::debug!(pc = %node, "a directory resync request was not sent: {e}");
            }
        }
        Applied::Ignored => {}
    }
}

/// Tests: waits at the directory hold when `frame` lists its id.
#[cfg(test)]
fn hold_directory(core: &Core, frame: &Routed) {
    let mut slot = lock(&core.dir_hold);
    let lists = |id: &str| match frame {
        Routed::Snapshot(snapshot) => snapshot.agents.iter().any(|a| a.id == id),
        Routed::Delta(delta) => delta.upsert.iter().any(|a| a.id == id),
        _ => false,
    };
    if !slot.as_ref().is_some_and(|(id, _, _)| lists(id)) {
        return;
    }
    let Some((_, reached, release)) = slot.take() else {
        return;
    };
    drop(slot);
    let _ = reached.send(());
    // On the drain task — a std channel, as `oneshot::Receiver::blocking_recv` refuses to run inside the runtime.
    let _ = release.recv();
}

/// Recomputes this PC's directory each time the host rings, coalesced, and sends the change on every chosen link (module head).
async fn publish_loop(core: Arc<Core>, host: Host) {
    // The host's local-id version the copies were last re-checked against.
    let mut checked: Option<u64> = None;
    loop {
        host.bell.rung().await;
        core.clock.sleep(COALESCE).await;
        let mail = host.mail.clone();
        let rechecking = core.clone();
        let read = tokio::task::spawn_blocking(move || {
            let directory = mail.directory();
            // ADR-0391: the host refreshed its local ids with this read — when they changed, rows admitted before an agent of this PC
            //   took one of them go now.
            let version = mail.local_ids_version();
            if checked != Some(version) {
                rechecking.recheck_copies();
            }
            (directory, version)
        })
        .await;
        let directory = match read {
            Ok((directory, version)) => {
                checked = Some(version);
                directory
            }
            Err(e) => {
                tracing::warn!("this PC's agent directory could not be read: {e}");
                continue;
            }
        };
        let mut publisher = lock(&core.publisher);
        let Some(publish) = publisher.update(directory) else {
            #[cfg(test)]
            core.publishes
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            continue;
        };
        let routes: Vec<(PeerId, Route)> = lock(&core.routes)
            .iter()
            .map(|(node, route)| (*node, route.clone()))
            .collect();
        for (node, route) in routes {
            // ADR-0390 d4: a PC removed since its route was taken gets nothing.
            if !core.is_trusted(&node) {
                continue;
            }
            match &publish {
                Publish::Delta(delta) => {
                    #[cfg(test)]
                    core.dir_sent
                        .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                    if let Err(e) = route.peer.notify(PeerMsg::DirDelta(delta.clone())) {
                        tracing::debug!(pc = %node, "a directory change was not sent: {e}");
                    }
                }
                Publish::Snapshot(snapshot) => {
                    core.send_snapshot(snapshot, &node, &route.peer, None)
                }
            }
        }
        drop(publisher);
        #[cfg(test)]
        core.publishes
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// Answers a `DirResync` on its connection — off the drain task, at most once per [`RESYNC_INTERVAL`] per link, by one worker at a time:
///   requests arriving before the worker takes its target fold into it (the answer goes to the latest one's connection); one arriving
///   while it sends gets one more answer, scheduled by the worker as it ends. A request read by a drain of a retired endpoint (`epoch`)
///   is dropped.
fn on_resync(core: &Arc<Core>, epoch: u64, node: PeerId, key: LinkKey, reply: Reply) {
    if core.host.is_none() {
        return;
    }
    let now = core.clock.now();
    let wait = {
        let mut resyncs = lock(&core.resyncs);
        // The epoch is checked with the insert, under one lock: a teardown that cleared this state is never undone by its own drains.
        if resyncs.epoch != epoch {
            tracing::debug!(pc = %node, "a directory resync request on a link of a retired endpoint — dropped");
            return;
        }
        let resync = resyncs.links.entry(key).or_default();
        resync.target = Some(reply);
        if resync.running {
            tracing::debug!(pc = %node, "a directory resync request while one is due — folded into it");
            return;
        }
        resync.running = true;
        resync.last.map_or(Duration::ZERO, |last| {
            (last + RESYNC_INTERVAL).saturating_duration_since(now)
        })
    };
    schedule_resync(core.clone(), node, key, wait);
}

/// Runs a link's resync worker after `wait`: takes the latest target and sends this PC's snapshot to it.
fn schedule_resync(core: Arc<Core>, node: PeerId, key: LinkKey, wait: Duration) {
    let sleep = core.clock.sleep(wait);
    core.runtime.clone().spawn(async move {
        sleep.await;
        let runtime = core.runtime.clone();
        let _ = runtime
            .spawn_blocking(move || {
                let _answered = ResyncDone {
                    core: core.clone(),
                    node,
                    key,
                };
                let reply = lock(&core.resyncs)
                    .links
                    .get_mut(&key)
                    .and_then(|resync| resync.target.take());
                if let Some(reply) = reply.filter(|_| core.is_trusted(&node)) {
                    let mut publisher = lock(&core.publisher);
                    let snapshot = publisher.snapshot();
                    core.send_snapshot(&snapshot, &node, &reply.peer, Some(reply.generation));
                }
                #[cfg(test)]
                {
                    let hold = lock(&core.resync_hold).take();
                    if let Some((reached, release)) = hold {
                        let _ = reached.send(());
                        let _ = release.blocking_recv();
                    }
                }
            })
            .await;
    });
}

/// Ends a link's resync worker on every exit, a panic included: a target that arrived meanwhile gets one more answer an interval later;
///   otherwise the link is idle again. Nothing is left for a link that ended or an endpoint that was torn down meanwhile.
struct ResyncDone {
    core: Arc<Core>,
    node: PeerId,
    key: LinkKey,
}

impl Drop for ResyncDone {
    fn drop(&mut self) {
        let again = {
            let mut resyncs = lock(&self.core.resyncs);
            let Some(resync) = resyncs.links.get_mut(&self.key) else {
                return;
            };
            resync.last = Some(self.core.clock.now());
            resync.running = resync.target.is_some();
            resync.running
        };
        if again {
            schedule_resync(self.core.clone(), self.node, self.key, RESYNC_INTERVAL);
        }
    }
}

/// Queues an overdue report for the host: a request id another PC may not use is dropped; the others wait in that PC's queue (each id
///   once, at most [`MAX_OVERDUE_WAITING`] — past it the report is dropped with a warning) and are handed to the host on the blocking
///   pool, at most [`MAX_OVERDUE_RUNNING`] at once. A sweep on the other PC sends one report per overdue contract back to back, never
///   again, so a burst must be kept, not dropped. A removal drops the PC's queue and a stop drops every queue; each report checks trust
///   and the stop again as its job starts.
// ADR-0393
fn on_overdue(core: &Arc<Core>, node: PeerId, request_id: String) {
    let Some(host) = core.host.as_ref() else {
        return;
    };
    if !host.mail_id_ok(&request_id) {
        tracing::debug!(pc = %node, "an overdue report with a malformed request id — dropped");
        return;
    }
    if core.stopped.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    {
        let mut overdue = lock(&core.overdue);
        let queue = overdue.entry(node).or_insert_with(|| OverdueQueue {
            gen: core
                .inbound_gen
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel),
            waiting: std::collections::VecDeque::new(),
            running: 0,
        });
        if queue.waiting.contains(&request_id) {
            return;
        }
        if queue.waiting.len() >= MAX_OVERDUE_WAITING {
            tracing::warn!(pc = %node, waiting = queue.waiting.len(), "too many overdue reports from that PC are waiting — this one is dropped");
            return;
        }
        queue.waiting.push_back(request_id);
    }
    run_overdue(core, node);
}

/// Starts waiting overdue reports of `node` while fewer than [`MAX_OVERDUE_RUNNING`] run.
fn run_overdue(core: &Arc<Core>, node: PeerId) {
    let Some(host) = core.host.clone() else {
        return;
    };
    loop {
        let (gen, request_id) = {
            let mut overdue = lock(&core.overdue);
            let Some(queue) = overdue.get_mut(&node) else {
                return;
            };
            if queue.running >= MAX_OVERDUE_RUNNING {
                return;
            }
            let Some(request_id) = queue.waiting.pop_front() else {
                if queue.running == 0 {
                    overdue.remove(&node);
                }
                return;
            };
            queue.running += 1;
            (queue.gen, request_id)
        };
        let core = core.clone();
        let host = host.clone();
        core.runtime.clone().spawn_blocking(move || {
            let _done = OverdueDone {
                core: core.clone(),
                node,
                gen,
            };
            // ADR-0390 d4: a PC removed, or a daemon stopping, since the report was queued — nothing more is handed on.
            if core.stopped.load(std::sync::atomic::Ordering::Acquire) || !core.is_trusted(&node) {
                return;
            }
            host.reply_overdue(node, &request_id);
        });
    }
}

/// Gives an overdue slot back on every exit (a panic included) and starts the next waiting report.
struct OverdueDone {
    core: Arc<Core>,
    node: PeerId,
    /// The queue the report was started from.
    gen: u64,
}

impl Drop for OverdueDone {
    fn drop(&mut self) {
        if let Some(queue) = lock(&self.core.overdue)
            .get_mut(&self.node)
            .filter(|queue| queue.gen == self.gen)
        {
            queue.running = queue.running.saturating_sub(1);
        }
        run_overdue(&self.core, self.node);
    }
}

/// Reads one handle's inbox to the end (module head).
async fn drain(
    core: Arc<Core>,
    epoch: u64,
    key: LinkKey,
    node: PeerId,
    dir: Dir,
    peer: Peer<PeerWire>,
    mut inbox: Inbox<PeerWire>,
) {
    let mut cut = false;
    while let Some(item) = inbox.recv().await {
        let event = match item {
            Incoming::Message(arrival) => match route(&core, &node, key, arrival.msg) {
                Routed::Forward(event) => event,
                Routed::Reply(msg) => {
                    if let Err(e) = peer.notify_in(arrival.generation, msg) {
                        tracing::debug!(pc = %node, "a probe answer was not sent: {e}");
                    }
                    continue;
                }
                Routed::Mail(mail) => {
                    let reply = Reply {
                        peer: peer.clone(),
                        generation: arrival.generation,
                    };
                    on_mail(&core, node, mail, reply);
                    continue;
                }
                Routed::Overdue(request_id) => {
                    on_overdue(&core, node, request_id);
                    continue;
                }
                frame @ (Routed::Snapshot(_) | Routed::Delta(_)) => {
                    let reply = Reply {
                        peer: peer.clone(),
                        generation: arrival.generation,
                    };
                    on_directory(&core, node, key, &reply, frame);
                    continue;
                }
                Routed::Resync => {
                    let reply = Reply {
                        peer: peer.clone(),
                        generation: arrival.generation,
                    };
                    on_resync(&core, epoch, node, key, reply);
                    continue;
                }
                Routed::NotTrusted => {
                    if !cut {
                        cut = true;
                        tracing::info!(pc = %node, "a frame from a PC no longer trusted — dropped, its links closed");
                        let _ = core.tx.send(Msg::Link {
                            epoch,
                            key,
                            event: LinkEvent::NotTrusted,
                        });
                    }
                    continue;
                }
                Routed::Drop => continue,
            },
            Incoming::Event(event) => match event {
                TransportEvent::Connected { generation, .. } => {
                    if dir == Dir::Accepted {
                        // The acceptor's half of the Hello exchange (the dialer's handshake waits for it).
                        let hello = PeerMsg::Hello {
                            protocol_version: PEER_WIRE_VERSION,
                            instance: core.instance,
                        };
                        if let Err(e) = peer.notify_in(generation, hello) {
                            tracing::debug!(pc = %node, "the Hello was not sent: {e}");
                        }
                    }
                    LinkEvent::Up
                }
                TransportEvent::Disconnected { .. } | TransportEvent::Closed { .. } => {
                    LinkEvent::Down
                }
                TransportEvent::ConnectFailed { .. } => LinkEvent::Failed,
                TransportEvent::GaveUp { reason, .. } => LinkEvent::GaveUp {
                    rejected: reason == GaveUpReason::Rejected,
                },
                other => {
                    tracing::debug!(pc = %node, kind = other.kind(), "peer link event");
                    continue;
                }
            },
        };
        let _ = core.tx.send(Msg::Link { epoch, key, event });
    }
    let _ = core.tx.send(Msg::Ended { epoch, key });
}

#[cfg(test)]
pub(crate) mod tests;
