//! The peer state — one object the rest of the peer module reads: the identity status, this PC's ID, the trusted list (the PCs and the
//!   phones) and the network settings — and the operations that change them (add / edit / remove a PC or a phone, set the network, regenerate
//!   the key, accept a changed list, adopt or start fresh). ★Plain synchronous calls with no gating★: who may call which operation (human vs agent, approvals) and when
//!   the link starts are the callers' — this object only refuses what its state forbids.
//!
//! Invariants:
//! - A key is created only on first need ([`PeerStore::ensure_identity`], which [`PeerStore::add`] and [`PeerStore::patch_network`]
//!   call; the other list writes need a ready state and so a key already) or by an explicit human choice ([`PeerStore::regenerate`],
//!   [`PeerStore::start_fresh`], [`PeerStore::adopt`]) — never on load, never over a key that exists without a backup, never while the
//!   trusted list names PCs without a key, never while the list file cannot be read or was written by a newer Engram (that refusal wins
//!   over the adopt-or-fresh question).
//! - The list's MAC is checked whenever the key changes (load, create, regenerate, adopt); a mismatch keeps the feature off until
//!   [`PeerStore::accept_list`] re-signs the list as it is. [`PeerStore::regenerate`] signs the list in memory with
//!   the new key, ★only when it had passed its check under the key it replaces★. With no readable key the list is not checked.
//!   A list file that is corrupt as a whole keeps the feature off the same way once a key is loaded ([`PeerStatus::ListCorrupt`]):
//!   accepting starts an empty list with default settings, signed, and the corrupt file is set aside by that write. A missing file is
//!   simply an empty list.
//! - A list change is applied to a copy, saved, and kept only when the save succeeded — except removal and switching phone access off,
//!   which narrow trust: they are applied in memory first and stay even when their save is refused. ★One change path for the PCs and the
//!   phones★ ([`PeerStore::change`]): both lists are checked together, so a key is never in both.
//! - While a key is loaded the identity lock for that ID is held — an account lock shared by this account's sessions on this machine,
//!   which no other account can create or hold. Another holder means another Engram copy with this identity on this machine, and the
//!   feature stays off. A lock that fails for an OS reason is gone without; [`PeerStore::lock_note`] holds why, and nothing shows it yet (network duplicate
//!   detection still applies).
//! - Nothing here logs: the secret and the MAC key never leave as text.

// ADR-0389, ADR-0291, ADR-0552, ADR-0585

use std::any::Any;
use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use engram_dashboard_base::file::{self, Claim, Refused, WritePolicy};

use super::gate::Visitor;
use super::id::PeerId;
use super::identity::{
    create_key, load_key, read_capped_bytes, replace_key, sweep_temps, KeyLoad, PeerFiles, Secret,
    Unreadable,
};
use super::mac;
use super::os::{LockAttempt, OsPeer, PeerOs};
use super::trusted::{
    body_of, check_as_asked, check_entries, file_text, read_list, write_list, Invalid, ListFile,
    ListRefusal, NameBasis, NetworkPatch, NetworkSettings, TrustedList, TrustedPeer, TrustedPhone,
    WriteError, SPEC,
};
use crate::file_hooks::OS_HOOKS;

/// The answer when a list operation finds no usable list behind a state that should have one.
const NOT_LOADED: &str = "the trusted list is not loaded";

/// The one status the rest of the peer module reads. Only [`PeerStatus::Ready`] lets the peer feature run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PeerStatus {
    /// Key loaded, list checked.
    Ready,
    /// No key for this account and machine yet — one is made on first need, without asking.
    NoIdentityYet,
    /// A key file exists but cannot be used; a new key (human-approved regenerate) re-pairs every PC.
    KeyUnreadable(Unreadable),
    /// The key could not be read for now — retried; regenerate is not offered.
    KeyTransient(String),
    /// No key for this machine, but this account has one under other machine ids — a human chooses adopt or fresh.
    AdoptOrFresh { machines: Vec<String> },
    /// Another Engram copy with this identity runs on this machine under this account.
    IdentityInUse,
    /// The list file must not be written over (newer version, failed read); writes answer `CONFLICT`.
    ListRefused(ListRefusal),
    /// The list's MAC does not match — it was changed outside Engram, or a new key was written and the list could not be signed with it; a
    ///   human accepts it as it is (re-sign).
    ListChangedOutside,
    /// The list file is corrupt as a whole (the reason); a human accepts starting over with an empty list and default settings.
    ListCorrupt(String),
    /// This environment cannot hold a peer identity (account or machine id unreadable, no sealing).
    Unavailable(String),
}

impl PeerStatus {
    /// Whether it blocks the whole area: every change is refused (but the ones that end it), and an agent's request is not asked.
    // ADR-0586 decisions 1 and 6
    pub(crate) fn blocks(&self) -> bool {
        !matches!(self, Self::Ready | Self::NoIdentityYet)
    }

    /// [`PeerStatus::blocks`] for an agent's request for a new ID key: with an unreadable key a new one is the way out.
    // ADR-0586 decision 6
    pub(crate) fn blocks_new_key_request(&self) -> bool {
        self.blocks() && !matches!(self, Self::KeyUnreadable(_))
    }

    /// Refuses a change of the list or the settings in any other state than ready.
    pub(crate) fn require_ready(&self) -> Result<(), PeerError> {
        match self {
            Self::Ready => Ok(()),
            // No block ([`Blocked::State`]), yet nothing can be signed either.
            Self::NoIdentityYet => Err(blocked("this PC has no ID yet, so its list and settings cannot be saved — adding a PC or a phone, or a network setting, makes one; nothing was changed")),
            // ADR-0291: a list file that must not be written over answers CONFLICT, as every blocked state does.
            other => Err(PeerError::Blocked(Blocked::State(other.clone()))),
        }
    }
}

impl fmt::Display for PeerStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => f.write_str("ready"),
            Self::NoIdentityYet => f.write_str("this PC has no peer identity yet"),
            Self::KeyUnreadable(why) => write!(
                f,
                "key unreadable — it may come from another PC or account; a new key means re-pairing every PC ({why})"
            ),
            Self::KeyTransient(why) => write!(f, "the identity key cannot be read right now ({why})"),
            Self::AdoptOrFresh { machines } => write!(
                f,
                "this account has a peer identity from another machine id ({}) — adopt it or start fresh",
                machines.join(", ")
            ),
            Self::IdentityInUse => f.write_str(
                "this PC identity is already in use by another Engram copy on this PC",
            ),
            Self::ListRefused(why) => write!(f, "{why}"),
            Self::ListChangedOutside => f.write_str("trusted list was changed outside Engram"),
            Self::ListCorrupt(why) => write!(
                f,
                "the trusted list file is damaged ({why}); accepting starts an empty list with default network settings"
            ),
            Self::Unavailable(why) => write!(f, "peer links are unavailable here ({why})"),
        }
    }
}

/// Why an operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PeerError {
    /// The peer feature is off or busy.
    Blocked(Blocked),
    /// Something else than the state stands against it, and the same call is refused again until that changes.
    Conflict(String),
    /// The list is as it should be, but its file must not be written now (base `file` refusal).
    ListNotWritable(String),
    /// The argument breaks a rule (own ID, duplicate, bad name, over the cap).
    Invalid(Invalid),
    /// No listed PC has that ID.
    NotFound(PeerId),
    /// No listed phone has that ID.
    PhoneNotFound(PeerId),
    /// The operation does not apply in this state (regenerate while the key is only transiently unreadable, accept with nothing to accept,
    ///   adopt without the question).
    NotOffered(String),
    /// An approved change would now do something its question did not show ([`check_as_asked`]) — nothing written.
    NotAsShown(String),
    /// A write or OS call failed.
    Io(String),
    /// The peer link is not running, so an action that needs it is refused.
    NotRunning(NotRunning),
}

/// Why the peer feature does not take a change now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Blocked {
    /// ★Only for a state that blocks★ ([`PeerStatus::blocks`]): the page then says it once for everything and leaves this refusal out.
    // ADR-0586 decision 1
    State(PeerStatus),
    /// The runtime did not take a `peer.redial` in time (it may be tearing an endpoint down) — nothing was done.
    Busy,
    Other(String),
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::State(status) => status.fmt(f),
            Self::Busy => f.write_str("the peer link is busy (it may be restarting after a network change) — nothing was done; retry in a few seconds"),
            Self::Other(why) => f.write_str(why),
        }
    }
}

/// Why the peer link is not running — the words and the reason a caller reads differ by kind.
// ADR-0519: Off only from the saved settings — the endpoint's own off state also covers status stops and restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotRunning {
    /// The saved settings have "Connect with other PCs" or every connection method off.
    Off,
    /// Any other cause: no saved settings, the endpoint starting, restarting or failed, the peer state keeping the feature off, or its
    ///   task gone (whatever the settings say).
    Down,
    /// The daemon is shutting down.
    Stopping,
}

impl fmt::Display for NotRunning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "the peer link is not running — \"Connect with other PCs\" or every connection method is off; nothing was done. Turn on the switch (peer.setNetwork --enabled true turns Local network on with it) or, if it is on already, a connection method, then retry",
            Self::Down => "the peer link is not running right now — nothing was done. It may be starting or restarting (then retry in a few seconds), its endpoint may have failed, the peer state may keep it off, or it stopped",
            Self::Stopping => "the peer link has stopped (the daemon is shutting down) — nothing was changed",
        })
    }
}

impl fmt::Display for PeerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blocked(why) => why.fmt(f),
            Self::Invalid(why) => why.fmt(f),
            Self::Conflict(why)
            | Self::ListNotWritable(why)
            | Self::NotOffered(why)
            | Self::NotAsShown(why)
            | Self::Io(why) => f.write_str(why),
            Self::NotFound(id) => write!(f, "no trusted PC has the ID {id}"),
            Self::PhoneNotFound(id) => write!(f, "no phone on the list has the ID {id}"),
            Self::NotRunning(kind) => kind.fmt(f),
        }
    }
}

impl std::error::Error for PeerError {}

/// A change to one listed PC — `None` leaves that field as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PeerEdit {
    pub(crate) name: Option<String>,
    /// `Some(None)` clears the direct address.
    pub(crate) address: Option<Option<SocketAddr>>,
}

impl PeerEdit {
    /// Whether applying it to `peer` would change a value.
    pub(crate) fn changes(&self, peer: &TrustedPeer) -> bool {
        self.name.as_ref().is_some_and(|name| *name != peer.name)
            || self.address.is_some_and(|address| address != peer.address)
    }
}

/// What [`PeerStore::remove`] did. The PC is revoked in memory either way; `saved` says whether the file followed.
#[derive(Debug)]
pub(crate) struct Removal {
    pub(crate) removed: TrustedPeer,
    pub(crate) saved: Result<(), PeerError>,
}

/// What [`PeerStore::remove_phone`] did — as [`Removal`].
#[derive(Debug)]
pub(crate) struct PhoneRemoval {
    pub(crate) removed: TrustedPhone,
    pub(crate) saved: Result<(), PeerError>,
}

/// The list an accept question showed ([`PeerStore::list_to_accept`]). ★A yes takes this one and no other★ ([`PeerStore::accept_list`]).
// ADR-0552 decision 3
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownList {
    /// The file is damaged: a yes starts an empty list with the default settings, which `list` then is.
    pub(crate) corrupt: bool,
    pub(crate) list: TrustedList,
}

/// The phones an identity saved under another machine id would let in, as its list file says now (not checked with its key, which is not
///   this PC's yet). The adopt question shows it, and its yes brings it back ([`PeerStore::adopt`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SavedPhones {
    Listed {
        phones: Vec<TrustedPhone>,
        access: bool,
    },
    /// The list file is damaged. Adopting starts with the question about a damaged list, so none of its phones comes along.
    Damaged,
    /// The list file cannot be read, or not by this version: which phones it lets in is not known, so that identity is not adopted now.
    Unreadable(ListRefusal),
}

impl SavedPhones {
    fn of(file: &ListFile) -> Self {
        match file {
            ListFile::Missing => Self::of_list(&TrustedList::default()),
            ListFile::Signed { list, .. } => Self::of_list(list),
            ListFile::Corrupt(_) => Self::Damaged,
            ListFile::Refused(why) => Self::Unreadable(why.clone()),
        }
    }

    fn of_list(list: &TrustedList) -> Self {
        Self::Listed {
            phones: list.phones.clone(),
            access: list.network.phone_access,
        }
    }
}

/// What [`PeerStore::regenerate`] did — every other PC must remove `old` and pair with `id` again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Regenerated {
    pub(crate) old: Option<PeerId>,
    pub(crate) id: PeerId,
    /// The previous key file, kept; `None` when there was none.
    pub(crate) backup: Option<PathBuf>,
    pub(crate) list: ListUnderNewKey,
}

/// What became of the trusted list when a new key was made. The key stands in every case.
// ADR-0585
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListUnderNewKey {
    /// In use as before: signed with the new key, or there was no list file to sign.
    InUse,
    /// Not signed: it had not passed its check under the old key, so it waits for a person.
    Waits,
    /// It could not be written (or its file must not be written over), for this reason — not in use until a person settles it.
    NotWritten(PeerError),
}

enum KeyState {
    Loaded(Secret),
    Missing,
    Unreadable(Unreadable),
    Transient(String),
    AdoptOrFresh(Vec<String>),
    Unavailable(String),
}

enum ListState {
    /// Not read — the files could not be named.
    NotLoaded,
    Usable {
        /// The list in memory — what the feature uses and what the next save writes.
        list: TrustedList,
        disk: Disk,
        claim: Claim,
        check: Check,
    },
    Refused(ListRefusal),
}

/// What the file held when last read or written — the MAC is checked against this, not against memory.
enum Disk {
    Missing,
    /// The reason base `file` gave.
    Corrupt(String),
    Signed {
        body: String,
        mac: [u8; 32],
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    Verified,
    ChangedOutside,
    /// The file was corrupt and a key is loaded — the empty list in memory waits for a human's accept.
    Corrupt,
    /// No key to check with.
    Unverified,
}

enum LockState {
    NotTaken,
    /// The guard is only held — dropping it releases the name.
    Held {
        _guard: Box<dyn Any + Send + Sync>,
    },
    InUse,
    WithoutLock(String),
}

/// The peer state object (module head).
pub(crate) struct PeerStore {
    files: Option<PeerFiles>,
    os: Arc<dyn PeerOs>,
    key: KeyState,
    list: ListState,
    lock: LockState,
    /// While the adopt-or-fresh question is open: per machine id, the phones adopting would let in — what the question shows.
    saved_phones: BTreeMap<String, SavedPhones>,
    /// The ID keys made since the load ([`PeerStore::keys_made`]).
    keys_made: u64,
    /// Tests: each coming write of the key or the list takes one, tells the first and waits for the second right before the file is touched.
    #[cfg(test)]
    pub(crate) write_holds: VecDeque<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>,
}

impl PeerStore {
    /// Loads from the daemon state folder for the current OS account and machine.
    pub(crate) fn open(state_dir: PathBuf) -> Self {
        Self::load(
            state_dir,
            engram_dashboard_platform::account::current_account_id(),
            engram_dashboard_platform::account::machine_id(),
            Arc::new(OsPeer),
        )
    }

    /// Loads from `dir` for the given account and machine ids. Creates nothing.
    pub(crate) fn load(
        dir: PathBuf,
        account: io::Result<String>,
        machine: io::Result<String>,
        os: Arc<dyn PeerOs>,
    ) -> Self {
        let files = match (account, machine) {
            (Ok(account), Ok(machine)) => PeerFiles::new(dir, &account, &machine),
            (Err(e), _) => Err(format!("the OS account id could not be read: {e}")),
            (_, Err(e)) => Err(format!("the machine id could not be read: {e}")),
        };
        let mut store = Self {
            files: None,
            os,
            key: KeyState::Unavailable(String::new()),
            list: ListState::NotLoaded,
            lock: LockState::NotTaken,
            saved_phones: BTreeMap::new(),
            keys_made: 0,
            #[cfg(test)]
            write_holds: VecDeque::new(),
        };
        match files {
            Ok(files) => {
                store.files = Some(files);
                store.reload();
            }
            Err(why) => store.key = KeyState::Unavailable(why),
        }
        store
    }

    pub(crate) fn status(&self) -> PeerStatus {
        match &self.key {
            KeyState::Unavailable(why) => PeerStatus::Unavailable(why.clone()),
            KeyState::Transient(why) => PeerStatus::KeyTransient(why.clone()),
            KeyState::Unreadable(why) => PeerStatus::KeyUnreadable(why.clone()),
            KeyState::AdoptOrFresh(machines) => PeerStatus::AdoptOrFresh {
                machines: machines.clone(),
            },
            KeyState::Missing => match &self.list {
                ListState::Refused(why) => PeerStatus::ListRefused(why.clone()),
                _ => PeerStatus::NoIdentityYet,
            },
            KeyState::Loaded(_) => match (&self.lock, &self.list) {
                (LockState::InUse, _) => PeerStatus::IdentityInUse,
                (_, ListState::Refused(why)) => PeerStatus::ListRefused(why.clone()),
                (
                    _,
                    ListState::Usable {
                        check: Check::ChangedOutside,
                        ..
                    },
                ) => PeerStatus::ListChangedOutside,
                (
                    _,
                    ListState::Usable {
                        check: Check::Corrupt,
                        disk: Disk::Corrupt(why),
                        ..
                    },
                ) => PeerStatus::ListCorrupt(why.clone()),
                _ => PeerStatus::Ready,
            },
        }
    }

    /// The last-direct-addresses file of this account and machine ([`super::addrs`]) — `None` where no peer files can exist.
    pub(crate) fn addrs_path(&self) -> Option<PathBuf> {
        self.files.as_ref().map(PeerFiles::addrs_path)
    }

    /// Removes the temp files a crashed write of this account's key, list or last-addresses file left (`identity::sweep_temps`) — for the
    ///   daemon to call at start, before any write. Nothing when the files cannot be named.
    // ADR-0291 R12
    pub(crate) fn sweep_temps(&self) -> io::Result<Vec<(PathBuf, io::Result<()>)>> {
        match &self.files {
            Some(files) => sweep_temps(files),
            None => Ok(Vec::new()),
        }
    }

    /// This PC's ID, once a key is loaded.
    pub(crate) fn id(&self) -> Option<PeerId> {
        match &self.key {
            KeyState::Loaded(secret) => Some(secret.id()),
            _ => None,
        }
    }

    /// The identity secret, once a key is loaded — for building the link endpoint only.
    pub(crate) fn secret(&self) -> Option<&Secret> {
        match &self.key {
            KeyState::Loaded(secret) => Some(secret),
            _ => None,
        }
    }

    /// The listed PCs in memory — also while the list waits to be accepted (the accept question shows them). Empty when the list is
    ///   refused or not read.
    pub(crate) fn peers(&self) -> &[TrustedPeer] {
        match &self.list {
            ListState::Usable { list, .. } => &list.peers,
            _ => &[],
        }
    }

    /// The listed phones in memory, as [`PeerStore::peers`].
    pub(crate) fn phones(&self) -> &[TrustedPhone] {
        match &self.list {
            ListState::Usable { list, .. } => &list.phones,
            _ => &[],
        }
    }

    /// The list that waits for a person's accept, while it does ([`PeerStatus::ListChangedOutside`], [`PeerStatus::ListCorrupt`]).
    pub(crate) fn list_to_accept(&self) -> Option<ShownList> {
        let corrupt = match self.status() {
            PeerStatus::ListChangedOutside => false,
            PeerStatus::ListCorrupt(_) => true,
            _ => return None,
        };
        match &self.list {
            ListState::Usable { list, .. } => Some(ShownList {
                corrupt,
                list: list.clone(),
            }),
            _ => None,
        }
    }

    /// Per machine id of an open adopt-or-fresh question: the phones adopting would let in.
    pub(crate) fn saved_phones(&self) -> &BTreeMap<String, SavedPhones> {
        &self.saved_phones
    }

    /// How many ID keys were made since the load, a first one included — not an adopted one. More than when a new-key request was written = the person
    ///   has a new ID since.
    pub(crate) fn keys_made(&self) -> u64 {
        self.keys_made
    }

    /// The network settings in memory; `None` when the list is refused or not read.
    pub(crate) fn network(&self) -> Option<&NetworkSettings> {
        match &self.list {
            ListState::Usable { list, .. } => Some(&list.network),
            _ => None,
        }
    }

    /// Why the identity lock is not held although the key is loaded — an OS failure; the copy runs without it (diagnostics).
    pub(crate) fn lock_note(&self) -> Option<&str> {
        match &self.lock {
            LockState::WithoutLock(why) => Some(why),
            _ => None,
        }
    }

    /// Whether [`PeerStore::retry`] has something to try in this state.
    pub(crate) fn retries(&self) -> bool {
        match self.status() {
            PeerStatus::KeyTransient(_)
            | PeerStatus::ListRefused(ListRefusal::ReadFailed(_))
            | PeerStatus::IdentityInUse => true,
            // A saved identity whose list could not be read is not offered until it can be.
            PeerStatus::AdoptOrFresh { .. } => self
                .saved_phones
                .values()
                .any(|saved| matches!(saved, SavedPhones::Unreadable(ListRefusal::ReadFailed(_)))),
            _ => false,
        }
    }

    /// Tries again what may clear by itself: reads the files again while the key is transiently unreadable or a list file could not be
    ///   read, and tries the identity lock again while another holder had it (the other copy may have ended). Returns whether it tried.
    ///   The caller owns the retry timing.
    pub(crate) fn retry(&mut self) -> bool {
        if !self.retries() {
            return false;
        }
        match self.status() {
            PeerStatus::IdentityInUse => self.take_lock(),
            _ => self.reload(),
        }
        true
    }

    /// This PC's ID, creating the key if there is none yet (no prompt). Refused in any state other than a loaded key or no key yet.
    pub(crate) fn ensure_identity(&mut self) -> Result<PeerId, PeerError> {
        if let KeyState::Loaded(secret) = &self.key {
            return Ok(secret.id());
        }
        match self.status() {
            PeerStatus::NoIdentityYet => self.install_new_key(false).map(|(id, _)| id),
            other => Err(PeerError::Blocked(Blocked::State(other))),
        }
    }

    /// Adds a PC. Creates the key on first need. Our own ID, an ID listed as a PC or a phone and a listed name (ignoring case) are refused.
    pub(crate) fn add(&mut self, peer: TrustedPeer) -> Result<(), PeerError> {
        self.insert(Visitor::Pc, peer.id, |list| list.peers.push(peer))
    }

    /// Adds a phone, by the rules of [`PeerStore::add`].
    pub(crate) fn add_phone(&mut self, phone: TrustedPhone) -> Result<(), PeerError> {
        self.insert(Visitor::Phone, phone.id, |list| list.phones.push(phone))
    }

    fn insert(
        &mut self,
        kind: Visitor,
        id: PeerId,
        push: impl FnOnce(&mut TrustedList),
    ) -> Result<(), PeerError> {
        let own = self.ensure_identity()?;
        self.require_ready()?;
        if id == own {
            return Err(PeerError::Invalid(Invalid::OwnId(kind)));
        }
        self.change(|list| {
            if let Some(listed) = list.peers.iter().find(|p| p.id == id) {
                return Err(PeerError::Invalid(Invalid::AlreadyListed {
                    kind: Visitor::Pc,
                    why: format!("that PC is already listed as \"{}\"", listed.name),
                }));
            }
            if let Some(listed) = list.phones.iter().find(|p| p.id == id) {
                return Err(PeerError::Invalid(Invalid::AlreadyListed {
                    kind: Visitor::Phone,
                    why: format!("that ID is already listed as the phone \"{}\"", listed.name),
                }));
            }
            push(list);
            Ok(())
        })
    }

    pub(crate) fn rename_phone(&mut self, id: &PeerId, name: String) -> Result<(), PeerError> {
        self.require_ready()?;
        self.change(|list| {
            let phone = list
                .phones
                .iter_mut()
                .find(|p| p.id == *id)
                .ok_or(PeerError::PhoneNotFound(*id))?;
            phone.name = name;
            Ok(())
        })
    }

    /// Removes a listed phone, as [`PeerStore::remove`] a PC.
    pub(crate) fn remove_phone(&mut self, id: &PeerId) -> Result<PhoneRemoval, PeerError> {
        let (removed, saved) = self.narrow(|list| {
            let position = list
                .phones
                .iter()
                .position(|p| p.id == *id)
                .ok_or(PeerError::PhoneNotFound(*id))?;
            Ok(list.phones.remove(position))
        })?;
        Ok(PhoneRemoval { removed, saved })
    }

    /// Switches phone access off — in memory first, then saved; the answer is the save's, and a refused one leaves access off for this run.
    pub(crate) fn switch_phones_off(&mut self) -> Result<Result<(), PeerError>, PeerError> {
        let ((), saved) = self.narrow(|list| {
            list.network.phone_access = false;
            Ok(())
        })?;
        Ok(saved)
    }

    /// Applies `take` to the list in memory, then saves it. ★Only for what narrows trust★: it stays also when the save is refused, which the
    ///   second part of the answer says.
    // ADR-0390 decision 4, ADR-0552 decision 6
    fn narrow<T>(
        &mut self,
        take: impl FnOnce(&mut TrustedList) -> Result<T, PeerError>,
    ) -> Result<(T, Result<(), PeerError>), PeerError> {
        self.require_ready()?;
        let ListState::Usable { list, .. } = &mut self.list else {
            return Err(blocked(NOT_LOADED));
        };
        let taken = take(list)?;
        let next = list.clone();
        let saved = self.save(next);
        Ok((taken, saved))
    }

    /// Changes a listed PC's name and / or direct address in place.
    pub(crate) fn edit(&mut self, id: &PeerId, edit: PeerEdit) -> Result<(), PeerError> {
        self.require_ready()?;
        self.change(|list| {
            let peer = list
                .peers
                .iter_mut()
                .find(|p| p.id == *id)
                .ok_or(PeerError::NotFound(*id))?;
            if let Some(name) = edit.name {
                peer.name = name;
            }
            if let Some(address) = edit.address {
                peer.address = address;
            }
            Ok(())
        })
    }

    /// Removes a listed PC — revoked in memory first, then saved; a refused or failed save is reported in [`Removal::saved`] and the
    ///   revocation stays for this run.
    pub(crate) fn remove(&mut self, id: &PeerId) -> Result<Removal, PeerError> {
        let (removed, saved) = self.narrow(|list| {
            let position = list
                .peers
                .iter()
                .position(|p| p.id == *id)
                .ok_or(PeerError::NotFound(*id))?;
            Ok(list.peers.remove(position))
        })?;
        Ok(Removal { removed, saved })
    }

    /// Tests: replaces the network settings. Creates the key on first need. `before_save` as [`PeerStore::patch_network`]'s.
    #[cfg(test)]
    pub(crate) fn set_network(
        &mut self,
        network: NetworkSettings,
        before_save: impl FnOnce(&NetworkSettings),
    ) -> Result<(), PeerError> {
        self.ensure_identity()?;
        self.require_ready()?;
        self.change_then(
            |list| {
                list.network = network;
                Ok(())
            },
            |next| before_save(&next.network),
        )
    }

    /// Applies `patch` to the settings of this moment — merged, checked and saved in this one call (the caller holds the store lock), so
    ///   a concurrent change to a field the patch does not name is kept. Returns the settings it found. Creates the key on first need.
    ///   `before_save` sees the settings that passed every check, right before the file is written.
    pub(crate) fn patch_network(
        &mut self,
        patch: &NetworkPatch,
        before_save: impl FnOnce(&NetworkSettings),
    ) -> Result<NetworkSettings, PeerError> {
        self.patch_network_as_asked(patch, None, None, before_save)
    }

    /// [`PeerStore::patch_network`] for an approved request whose question was written from `asked` (the settings, and this PC's ID
    ///   then): refused with `NotAsShown` — nothing written — when what it would start differs from what the question showed
    ///   ([`check_as_asked`], checked in the same step as the write). `computer` = the computer name the LAN name falls back to.
    pub(crate) fn patch_network_as_asked(
        &mut self,
        patch: &NetworkPatch,
        asked: Option<(&NetworkSettings, Option<PeerId>)>,
        computer: Option<&str>,
        before_save: impl FnOnce(&NetworkSettings),
    ) -> Result<NetworkSettings, PeerError> {
        self.ensure_identity()?;
        self.require_ready()?;
        let now_id = self.id();
        let mut before = NetworkSettings::default();
        self.change_then(
            |list| {
                if let Some((asked, asked_id)) = asked {
                    let names = NameBasis {
                        computer,
                        asked_id,
                        now_id,
                    };
                    check_as_asked(patch, asked, &list.network, names)
                        .map_err(PeerError::NotAsShown)?;
                }
                before = list.network.clone();
                list.network = patch.applied_to(&list.network);
                Ok(())
            },
            |next| before_save(&next.network),
        )?;
        Ok(before)
    }

    /// Makes a new key on a human's OK: the current key file is kept as a timestamped backup, the ID changes, and a list that passed its check
    ///   under the key it replaces is signed again — ★the one in memory, never the file read again★. Any other list is left as it is and
    ///   waits for [`PeerStore::accept_list`]. ★The key is written first★: a failure or a crash before the list is written leaves a list
    ///   that fails its check, never one accepted without a check. Not offered while the key is only transiently unreadable, while the
    ///   adopt-or-fresh question is open, or where no key can exist.
    // ADR-0585
    pub(crate) fn regenerate(&mut self) -> Result<Regenerated, PeerError> {
        match &self.key {
            KeyState::Loaded(_) | KeyState::Unreadable(_) => {}
            KeyState::Missing => {
                if let PeerStatus::ListRefused(why) = self.status() {
                    return Err(PeerError::Conflict(why.to_string()));
                }
            }
            KeyState::Transient(why) => {
                return Err(PeerError::NotOffered(format!(
                    "the identity key cannot be read right now ({why}); it recovers with the old ID, so a new key is not offered"
                )))
            }
            KeyState::AdoptOrFresh(_) => {
                return Err(PeerError::NotOffered(
                    "answer the adopt-or-fresh question first".to_string(),
                ))
            }
            KeyState::Unavailable(why) => return Err(blocked(why)),
        }
        let old = self.id();
        // Read before the key changes, which makes the check anew. A signed file is verified only by a key that was loaded.
        let verified = match &self.list {
            ListState::Usable {
                list,
                disk: Disk::Signed { .. },
                check: Check::Verified,
                ..
            } => Some(list.clone()),
            _ => None,
        };
        let (id, backup) = self.install_new_key(true)?;
        let list = match verified {
            Some(verified) => match self.save(verified) {
                Ok(()) => ListUnderNewKey::InUse,
                Err(e) => ListUnderNewKey::NotWritten(e),
            },
            None => match &self.list {
                ListState::Usable {
                    check: Check::Verified,
                    ..
                } => ListUnderNewKey::InUse,
                ListState::Refused(why) => {
                    ListUnderNewKey::NotWritten(PeerError::Conflict(why.to_string()))
                }
                _ => ListUnderNewKey::Waits,
            },
        };
        Ok(Regenerated {
            old,
            id,
            backup,
            list,
        })
    }

    /// Whether an agent's approved request for a new key may be carried out by [`PeerStore::regenerate`] now, `asked_id` = this PC's ID when its question
    ///   was written. ★Under the same store lock as the change★, or a block or a new ID that came in between leads to a second new ID: refused with
    ///   the state that blocks it, and with `NotAsShown` when the ID is another one.
    // ADR-0586 decision 6
    pub(crate) fn check_new_key_as_asked(&self, asked_id: Option<PeerId>) -> Result<(), PeerError> {
        let status = self.status();
        if status.blocks_new_key_request() {
            return Err(PeerError::Blocked(Blocked::State(status)));
        }
        if self.id() != asked_id {
            return Err(PeerError::NotAsShown("this PC's ID is not the one it was when the question was asked, so approving it would replace another ID — nothing was changed".to_string()));
        }
        Ok(())
    }

    /// Re-signs the list as it is now — only while it waits for that ([`PeerStatus::ListChangedOutside`], or [`PeerStatus::ListCorrupt`]
    ///   where "as it is" is the empty list with default settings; that write sets the corrupt file aside), and only while it is the one
    ///   the question `shown`: otherwise `NotAsShown`, nothing written.
    pub(crate) fn accept_list(&mut self, shown: &ShownList) -> Result<(), PeerError> {
        let Some(waiting) = self.list_to_accept() else {
            return Err(PeerError::NotOffered(
                "the trusted list has no outside change to accept".to_string(),
            ));
        };
        // ADR-0552 decision 3: one yes never lets in a phone it did not show.
        if waiting != *shown {
            return Err(PeerError::NotAsShown("the trusted list is not the one the question showed any more, so accepting it could let in a PC or a phone the question did not show — nothing was changed; the question is asked again".to_string()));
        }
        self.save(waiting.list)
    }

    /// Takes this account's key (and list, if any) from `machine` as this machine's — only while the adopt-or-fresh question is open, and
    ///   only while its list file names the phones the question `shown`, with their switch: otherwise `NotAsShown`, nothing written,
    ///   and the question is written anew from the file as it is now. A list that cannot be read now, or only by a newer Engram, refuses the adopt
    ///   (`Conflict`): its phones could not be shown.
    ///   The other machine's files stay as they are. A list file already here is written over only under base `file`'s rules: one this run
    ///   may not overwrite (newer version, failed read) refuses the adopt before anything is written (`Conflict`); any other is set aside
    ///   as `.corrupt` first. Then loads again: a key this account cannot open becomes unreadable (the X5 flow).
    pub(crate) fn adopt(&mut self, machine: &str, shown: &SavedPhones) -> Result<(), PeerError> {
        let KeyState::AdoptOrFresh(machines) = &self.key else {
            return Err(PeerError::NotOffered(
                "there is no identity from another machine id to adopt".to_string(),
            ));
        };
        if !machines.iter().any(|m| m == machine) {
            return Err(PeerError::Invalid(Invalid::Other(format!(
                "no identity of this account under the machine id {machine}"
            ))));
        }
        let files = self.files()?.clone();
        let theirs = files.list_path_for(machine);
        let saved = SavedPhones::of(&read_list(&theirs));
        if let SavedPhones::Unreadable(why) = &saved {
            let refused = PeerError::Conflict(format!(
                "the list saved with that identity cannot be used now, so nothing was adopted: {why}"
            ));
            // The question then says so.
            self.reload();
            return Err(refused);
        }
        // ADR-0552 decision 3: one yes never lets in a phone it did not show.
        if saved != *shown {
            self.reload();
            return Err(PeerError::NotAsShown("the phones saved with that identity changed after the question was asked, so adopting it would let in a phone the question did not show — nothing was changed; the question is asked again".to_string()));
        }
        let ours = files.list_path();
        let take_list = !matches!(
            std::fs::symlink_metadata(&theirs),
            Err(e) if e.kind() == io::ErrorKind::NotFound
        );
        // ADR-0291 R2 · R8: decided before anything is written; `NotYet` — whatever is here was never this run's to overwrite.
        let set_aside =
            match file::load(&ours, &SPEC, OS_HOOKS).write_policy(Claim::NotYet) {
                _ if !take_list => false,
                WritePolicy::Write => false,
                WritePolicy::CopyAsideFirst => true,
                WritePolicy::Refuse(Refused::Newer { found }) => {
                    return Err(PeerError::Conflict(
                        ListRefusal::Newer { found }.to_string(),
                    ))
                }
                WritePolicy::Refuse(Refused::ReadFailed) => return Err(PeerError::Conflict(
                    "this machine's trusted list file could not be read, so it is not written over"
                        .to_string(),
                )),
            };
        let blob = read_capped_bytes(&files.key_path_for(machine)).map_err(|e| {
            PeerError::Io(format!("the other machine's key could not be read: {e}"))
        })?;
        create_key(&files.key_path(), &blob)
            .map_err(|e| PeerError::Io(format!("the key could not be written: {e}")))?;
        let copied = if take_list {
            let aside = if set_aside {
                file::copy_aside(&ours, OS_HOOKS).map(drop)
            } else {
                Ok(())
            };
            aside
                .and_then(|()| file::copy_atomic(&theirs, &ours, OS_HOOKS))
                .map_err(|e| {
                    PeerError::Io(format!(
                        "the key was adopted but its trusted list could not be copied: {e}"
                    ))
                })
        } else {
            Ok(())
        };
        self.reload();
        // The file was read once to compare and once to copy: what came along in between waits for the accept question.
        if let ListState::Usable { list, check, .. } = &mut self.list {
            if *check == Check::Verified && SavedPhones::of_list(list) != *shown {
                *check = Check::ChangedOutside;
            }
        }
        copied
    }

    /// Makes a new key for this machine instead of adopting — only while the adopt-or-fresh question is open. The other machine's files
    ///   stay as they are.
    pub(crate) fn start_fresh(&mut self) -> Result<PeerId, PeerError> {
        if !matches!(self.key, KeyState::AdoptOrFresh(_)) {
            return Err(PeerError::NotOffered(
                "there is no adopt-or-fresh question open".to_string(),
            ));
        }
        self.install_new_key(false).map(|(id, _)| id)
    }

    // ── internals ──

    fn files(&self) -> Result<&PeerFiles, PeerError> {
        self.files.as_ref().ok_or_else(|| blocked(self.status()))
    }

    fn require_ready(&self) -> Result<(), PeerError> {
        self.status().require_ready()
    }

    fn reload(&mut self) {
        let Some(files) = &self.files else { return };
        let list_file = read_list(&files.list_path());
        let key = match load_key(&files.key_path(), &*self.os) {
            KeyLoad::Loaded(secret) => KeyState::Loaded(secret),
            KeyLoad::Missing if list_file.names_any() => {
                KeyState::Unreadable(Unreadable::MissingUnderList)
            }
            // The list file is unknown or not ours to write: the status says so, and nothing may make or adopt a key meanwhile.
            KeyLoad::Missing if matches!(list_file, ListFile::Refused(_)) => KeyState::Missing,
            KeyLoad::Missing => match files.other_machines() {
                Ok(machines) if machines.is_empty() => KeyState::Missing,
                Ok(machines) => KeyState::AdoptOrFresh(machines),
                Err(e) => KeyState::Transient(format!("the state folder could not be listed: {e}")),
            },
            KeyLoad::Unreadable(why) => KeyState::Unreadable(why),
            KeyLoad::Transient(why) => KeyState::Transient(why),
            KeyLoad::Unavailable(why) => KeyState::Unavailable(why),
        };
        self.saved_phones = match &key {
            KeyState::AdoptOrFresh(machines) => machines
                .iter()
                .map(|machine| {
                    let saved = SavedPhones::of(&read_list(&files.list_path_for(machine)));
                    (machine.clone(), saved)
                })
                .collect(),
            _ => BTreeMap::new(),
        };
        self.key = key;
        self.list = match list_file {
            ListFile::Missing => usable(TrustedList::default(), Disk::Missing, Claim::NotYet),
            // ADR-0291 R8: a corrupt file starts as the default and is set aside before the first write.
            ListFile::Corrupt(why) => {
                usable(TrustedList::default(), Disk::Corrupt(why), Claim::NotYet)
            }
            ListFile::Signed { list, body, mac } => {
                usable(list, Disk::Signed { body, mac }, Claim::Adopted)
            }
            ListFile::Refused(why) => ListState::Refused(why),
        };
        self.after_key_change();
    }

    /// Checks the list against the current key and (re)takes the identity lock for the current ID.
    fn after_key_change(&mut self) {
        let secret = match &self.key {
            KeyState::Loaded(secret) => Some(secret),
            _ => None,
        };
        if let ListState::Usable { disk, check, .. } = &mut self.list {
            *check = match (disk, secret) {
                (Disk::Missing, _) => Check::Verified,
                // A corrupt file may have held pairings and settings nobody can read now — a human decides to start over.
                (Disk::Corrupt(_), Some(_)) => Check::Corrupt,
                (Disk::Corrupt(_), None) => Check::Unverified,
                (Disk::Signed { .. }, None) => Check::Unverified,
                (Disk::Signed { body, mac }, Some(secret)) => {
                    match mac::verify(secret, body, mac) {
                        Ok(true) => Check::Verified,
                        Ok(false) | Err(_) => Check::ChangedOutside,
                    }
                }
            };
        }
        self.take_lock();
    }

    /// (Re)takes the identity lock for the current ID; none without a loaded key.
    // ADR-0401: held elsewhere → identity in use (never "runs without the lock"); only an OS failure runs without it.
    fn take_lock(&mut self) {
        // The old guard goes first: a regenerate must not keep the previous identity's name.
        self.lock = LockState::NotTaken;
        if let KeyState::Loaded(secret) = &self.key {
            // The lock is the account's own (`PeerOs::lock`), so the ID alone names it.
            self.lock = match self.os.lock(&secret.id().to_text()) {
                LockAttempt::Held(guard) => LockState::Held { _guard: guard },
                LockAttempt::HeldByThisAccount => LockState::InUse,
                LockAttempt::NotHeld(why) => LockState::WithoutLock(why),
            };
        }
    }

    /// A new random key sealed and written — created (`replace = false`, never over a file) or swapped in behind a backup, whose path comes
    ///   with the new ID.
    fn install_new_key(&mut self, replace: bool) -> Result<(PeerId, Option<PathBuf>), PeerError> {
        let path = self.files()?.key_path();
        let secret = Secret::generate()
            .map_err(|e| PeerError::Io(format!("no random key could be drawn: {e}")))?;
        let blob = match self.os.seal(secret.expose()) {
            Ok(blob) => blob,
            Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                let why = "this OS cannot seal the identity key".to_string();
                self.key = KeyState::Unavailable(why.clone());
                return Err(blocked(why));
            }
            Err(e) => {
                return Err(PeerError::Io(format!(
                    "the new key could not be sealed: {e}"
                )))
            }
        };
        #[cfg(test)]
        self.hold_write();
        let backup = if replace {
            replace_key(&path, &blob, self.os.now())
        } else {
            create_key(&path, &blob).map(|()| None)
        }
        .map_err(|e| PeerError::Io(format!("the key file could not be written: {e}")))?;
        let id = secret.id();
        self.key = KeyState::Loaded(secret);
        self.keys_made += 1;
        self.saved_phones.clear();
        self.after_key_change();
        Ok((id, backup))
    }

    /// Applies `edit` to a copy of the list, checks the entry rules (and changed network settings against the link adapter), saves, and
    ///   keeps the copy only if the save succeeded.
    fn change(
        &mut self,
        edit: impl FnOnce(&mut TrustedList) -> Result<(), PeerError>,
    ) -> Result<(), PeerError> {
        self.change_then(edit, |_| {})
    }

    /// [`PeerStore::change`] with `before_save` called on the changed copy once it passed every check, right before the file is written.
    fn change_then(
        &mut self,
        edit: impl FnOnce(&mut TrustedList) -> Result<(), PeerError>,
        before_save: impl FnOnce(&TrustedList),
    ) -> Result<(), PeerError> {
        let ListState::Usable { list, .. } = &self.list else {
            return Err(blocked(self.status()));
        };
        let mut next = list.clone();
        edit(&mut next)?;
        check_entries(&next).map_err(PeerError::Invalid)?;
        // The adapter's parse runs only when the network settings change, and then on the helper URLs that run or change (`check_for_endpoint`): a stored URL it refuses blocks no change that leaves its method off.
        if next.network != list.network {
            next.network
                .check_for_endpoint(&list.network)
                .map_err(|bad| PeerError::Invalid(bad.into()))?;
        }
        before_save(&next);
        self.save(next)
    }

    #[cfg(test)]
    fn hold_write(&mut self) {
        if let Some((reached, release)) = self.write_holds.pop_front() {
            let _ = reached.send(());
            let _ = release.recv();
        }
    }

    /// Signs and writes `list`; on success it becomes the list in memory and on disk.
    fn save(&mut self, list: TrustedList) -> Result<(), PeerError> {
        let (KeyState::Loaded(secret), ListState::Usable { claim, .. }) = (&self.key, &self.list)
        else {
            return Err(blocked(self.status()));
        };
        let in_use = self.status() == PeerStatus::Ready;
        let path = self.files()?.list_path();
        let body = body_of(&list).map_err(PeerError::Io)?;
        let mac = mac::sign(secret, &body)
            .map_err(|_| PeerError::Io("the trusted list could not be signed".to_string()))?;
        let text = file_text(&body, &mac).map_err(PeerError::Io)?;
        let claim = *claim;
        #[cfg(test)]
        self.hold_write();
        write_list(&path, &text, claim).map_err(|e| match e {
            // ADR-0586 decision 4: a list not in use yet waits for a person, and its state says so.
            WriteError::Refused(why) if in_use => PeerError::ListNotWritable(why.to_string()),
            WriteError::Refused(why) => PeerError::Conflict(why.to_string()),
            WriteError::TooLarge(why) => PeerError::Invalid(Invalid::Other(why)),
            WriteError::Io(e) => {
                PeerError::Io(format!("the trusted list file could not be written: {e}"))
            }
        })?;
        self.list = ListState::Usable {
            list,
            disk: Disk::Signed { body, mac },
            claim: Claim::Adopted,
            check: Check::Verified,
        };
        Ok(())
    }
}

/// ★Not for a refusal the state alone makes★ ([`Blocked::State`]).
fn blocked(why: impl ToString) -> PeerError {
    PeerError::Blocked(Blocked::Other(why.to_string()))
}

fn usable(list: TrustedList, disk: Disk, claim: Claim) -> ListState {
    ListState::Usable {
        list,
        disk,
        claim,
        // Set by `after_key_change`, which every load runs.
        check: Check::Unverified,
    }
}

#[cfg(test)]
mod tests;
