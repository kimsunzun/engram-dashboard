//! Test doubles for the peer module's callers: trust operations over an in-memory peer state ([`FakeOps`]) that record what was applied.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime};

use engram_dashboard_platform::secret::UnsealError;
use engram_dashboard_transport::iroh::LinkPath;
use engram_dashboard_transport::SystemClock;

use super::approvals::{TrustOps, TrustSource};
use super::book::Online;
use super::gate::{Knocks, NotIgnored, Visitor};
use super::id::PeerId;
use super::nearby::NearbyPc;
use super::os::{LockAttempt, PeerOs};
use super::runtime::{
    trusted_not_ignored, EndpointView, Host, LinkSettings, PeerLink, PeerRow, PeerSnapshot,
    PhoneRow, Redialed, IGNORED_FULL,
};
use super::store::{
    ListUnderNewKey, PeerEdit, PeerError, PeerStatus, PeerStore, PhoneRemoval, Regenerated,
    Removal, SavedPhones, ShownList,
};
use super::trusted::{
    check_as_asked, NameBasis, NetworkPatch, NetworkSettings, Permission, TrustedList, TrustedPeer,
    TrustedPhone,
};
use super::wire::DirAgent;
use crate::link::client::Phones;

/// A PC ID from one repeated byte.
pub(crate) fn pc(byte: u8) -> PeerId {
    PeerId::from_bytes([byte; 32])
}

/// The peer state the fake holds.
#[derive(Debug, Clone)]
pub(crate) struct FakeState {
    pub(crate) status: PeerStatus,
    pub(crate) id: Option<PeerId>,
    pub(crate) peers: Vec<TrustedPeer>,
    pub(crate) phones: Vec<TrustedPhone>,
    pub(crate) connected_phones: HashSet<PeerId>,
    /// The phones each machine id of an open adopt question would let in (none = its list is damaged).
    pub(crate) saved_phones: BTreeMap<String, SavedPhones>,
    pub(crate) network: NetworkSettings,
    pub(crate) endpoint: EndpointView,
    /// The refused PCs and the ignored ones, as the peer link keeps them ([`knock`]).
    pub(crate) knocks: Knocks,
    /// The next list save is refused.
    pub(crate) save_fails: bool,
    /// The settings are not known (the list file could not be read) — the snapshot has none.
    pub(crate) network_unknown: bool,
    /// Link states other than offline, per PC.
    pub(crate) online: HashMap<PeerId, Online>,
    /// Directory copies, per PC (none = unknown).
    pub(crate) agents: HashMap<PeerId, Vec<DirAgent>>,
    /// Last link-ups, per PC (none = never).
    pub(crate) last_connected: HashMap<PeerId, i64>,
    /// How each PC's link runs (none = not known).
    pub(crate) paths: HashMap<PeerId, LinkPath>,
    /// This PC's LAN name as the snapshot shows it.
    pub(crate) name: Option<String>,
    /// The computer name the snapshot carries.
    pub(crate) computer_name: Option<String>,
    pub(crate) nearby: Vec<NearbyPc>,
    /// What `redial` answers for a listed PC.
    pub(crate) redial: Result<Redialed, PeerError>,
    /// Each listed PC's entry token (`PeerLink::add`'s), and the next one to draw.
    pub(crate) entries: HashMap<PeerId, String>,
    pub(crate) next_entry: u64,
}

impl Default for FakeState {
    fn default() -> Self {
        Self {
            status: PeerStatus::Ready,
            id: Some(pc(0xAA)),
            peers: Vec::new(),
            phones: Vec::new(),
            connected_phones: HashSet::new(),
            saved_phones: BTreeMap::new(),
            network: NetworkSettings::default(),
            endpoint: EndpointView::Off,
            knocks: Knocks::default(),
            save_fails: false,
            network_unknown: false,
            online: HashMap::new(),
            agents: HashMap::new(),
            last_connected: HashMap::new(),
            paths: HashMap::new(),
            name: None,
            computer_name: None,
            nearby: Vec::new(),
            redial: Ok(Redialed::Requested),
            entries: HashMap::new(),
            next_entry: 0,
        }
    }
}

impl FakeState {
    /// As `PeerStore::list_to_accept`.
    fn list_to_accept(&self) -> Option<ShownList> {
        let corrupt = match self.status {
            PeerStatus::ListChangedOutside => false,
            PeerStatus::ListCorrupt(_) => true,
            _ => return None,
        };
        Some(ShownList {
            corrupt,
            list: TrustedList {
                peers: self.peers.clone(),
                phones: self.phones.clone(),
                network: self.network.clone(),
            },
        })
    }

    /// How a list save ends.
    fn save(&self) -> Result<(), PeerError> {
        if self.save_fails {
            Err(PeerError::Io("the disk is full".to_string()))
        } else {
            Ok(())
        }
    }
}

/// Trust operations over [`FakeState`]; every applied operation is recorded as a word.
#[derive(Default)]
pub(crate) struct FakeOps {
    pub(crate) state: Mutex<FakeState>,
    calls: Mutex<Vec<String>>,
    /// Set: `add` waits for a message on it before it applies.
    pub(crate) hold_add: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// An `add` is waiting on `hold_add`.
    pub(crate) add_entered: std::sync::atomic::AtomicBool,
}

impl FakeOps {
    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// Call it with the state locked: a test that has seen the call reads the state after the change, not before it.
    fn record(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    pub(crate) fn with(&self, change: impl FnOnce(&mut FakeState)) {
        change(&mut self.state.lock().unwrap());
    }

    /// A test can hold an add on this thread (an answer being applied) — `hold_add`.
    fn hold(&self) {
        if let Some(release) = self.hold_add.lock().unwrap().as_ref() {
            self.add_entered
                .store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = release.recv();
        }
    }

    /// Lists `peer` and draws its entry token; the PC leaves the knocks (and the ignored ones), as `PeerLink::add` does.
    fn insert(state: &mut FakeState, peer: TrustedPeer) -> String {
        state.knocks.forget(&peer.id);
        state.next_entry += 1;
        let token = format!("entry{}", state.next_entry);
        state.entries.insert(peer.id, token.clone());
        state.peers.push(peer);
        token
    }
}

/// A started peer link holding `ops` — the [`TrustSource`] the approvals read.
pub(crate) fn source(ops: Arc<FakeOps>) -> Arc<OnceLock<Arc<FakeOps>>> {
    let slot = Arc::new(OnceLock::new());
    let _ = slot.set(ops);
    slot
}

impl TrustOps for Arc<FakeOps> {
    fn snapshot(&self) -> PeerSnapshot {
        let state = self.state.lock().unwrap();
        PeerSnapshot {
            status: state.status.clone(),
            id: state.id,
            lock_note: None,
            network: (!state.network_unknown).then(|| state.network.clone()),
            name: state.name.clone(),
            computer_name: state.computer_name.clone(),
            endpoint: state.endpoint.clone(),
            peers: state
                .peers
                .iter()
                .map(|peer| PeerRow {
                    peer: peer.clone(),
                    online: state
                        .online
                        .get(&peer.id)
                        .copied()
                        .unwrap_or(Online::Offline),
                    warning: None,
                    agents: state.agents.get(&peer.id).cloned(),
                    last_connected_ms: state.last_connected.get(&peer.id).copied(),
                    path: state.paths.get(&peer.id).copied(),
                })
                .collect(),
            phones: state
                .phones
                .iter()
                .map(|phone| PhoneRow {
                    phone: phone.clone(),
                    connected: state.connected_phones.contains(&phone.id),
                    last_connected_ms: state.last_connected.get(&phone.id).copied(),
                })
                .collect(),
            saved_phones: state.saved_phones.clone(),
            list_to_accept: state.list_to_accept(),
            knocks: state
                .knocks
                .list()
                .into_iter()
                .filter(|knock| !state.peers.iter().any(|peer| peer.id == knock.id))
                .collect(),
            tried_pcs: state
                .knocks
                .list()
                .into_iter()
                .map(|knock| (knock.visitor, knock.id))
                .chain(state.knocks.ignored())
                .filter(|(visitor, id)| {
                    *visitor == Visitor::Pc && !state.peers.iter().any(|peer| peer.id == *id)
                })
                .map(|(_, id)| id)
                .collect(),
            nearby: state.nearby.clone(),
        }
    }

    fn ensure_identity(&self) -> Result<PeerId, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record("ensureIdentity".to_string());
        if state.status == PeerStatus::NoIdentityYet {
            state.status = PeerStatus::Ready;
            state.id = Some(pc(0xAA));
        }
        state
            .id
            .ok_or_else(|| PeerError::Blocked("no identity".to_string()))
    }

    fn add(&self, peer: TrustedPeer) -> Result<String, PeerError> {
        self.hold();
        let mut state = self.state.lock().unwrap();
        self.record(format!("add {}", peer.name));
        Ok(FakeOps::insert(&mut state, peer))
    }

    fn edit(&self, id: &PeerId, edit: PeerEdit) -> Result<(), PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record(format!("edit {id}"));
        let peer = state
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
    }

    fn remove(&self, id: &PeerId) -> Result<Removal, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record(format!("remove {id}"));
        let at = state
            .peers
            .iter()
            .position(|p| p.id == *id)
            .ok_or(PeerError::NotFound(*id))?;
        let removed = state.peers.remove(at);
        state.entries.remove(id);
        let saved = state.save();
        Ok(Removal { removed, saved })
    }

    fn remove_entry(&self, id: &PeerId, entry: &str) -> Result<Removal, PeerError> {
        {
            let state = self.state.lock().unwrap();
            if !state.peers.iter().any(|p| p.id == *id) {
                return Err(PeerError::NotFound(*id));
            }
            if state.entries.get(id).map(String::as_str) != Some(entry) {
                return Err(PeerError::Conflict(format!(
                    "PC {id} is listed by another add"
                )));
            }
        }
        self.remove(id)
    }

    fn patch_network(&self, patch: &NetworkPatch) -> Result<NetworkSettings, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record("setNetwork".to_string());
        let before = state.network.clone();
        let merged = patch.applied_to(&before);
        merged
            .check_for_endpoint(&before)
            .map_err(PeerError::Invalid)?;
        state.network = merged;
        Ok(before)
    }

    fn patch_network_as_asked(
        &self,
        patch: &NetworkPatch,
        asked: &NetworkSettings,
        asked_id: Option<PeerId>,
    ) -> Result<NetworkSettings, PeerError> {
        {
            let state = self.state.lock().unwrap();
            let names = NameBasis {
                computer: state.computer_name.as_deref(),
                asked_id,
                now_id: state.id,
            };
            check_as_asked(patch, asked, &state.network, names).map_err(PeerError::NotAsShown)?;
        }
        self.patch_network(patch)
    }

    fn ignore(&self, visitor: Visitor, id: &PeerId) -> Result<(), PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record(match visitor {
            Visitor::Pc => format!("ignore {id}"),
            Visitor::Phone => format!("ignorePhone {id}"),
        });
        let listed = state.peers.iter().any(|peer| peer.id == *id);
        match state.knocks.ignore(visitor, id, listed) {
            Ok(()) => Ok(()),
            Err(NotIgnored::NoRow) => Err(match visitor {
                Visitor::Pc => PeerError::NotFound(*id),
                Visitor::Phone => PeerError::PhoneNotFound(*id),
            }),
            Err(NotIgnored::Listed) => Err(PeerError::Conflict(trusted_not_ignored(visitor, id))),
            Err(NotIgnored::Full) => Err(PeerError::Conflict(IGNORED_FULL.to_string())),
        }
    }

    fn add_phone(&self, phone: TrustedPhone) -> Result<(), PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record(format!("addPhone {}", phone.name));
        state.knocks.forget(&phone.id);
        state.phones.push(phone);
        Ok(())
    }

    fn rename_phone(&self, id: &PeerId, name: String) -> Result<(), PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record(format!("renamePhone {id}"));
        let phone = state
            .phones
            .iter_mut()
            .find(|p| p.id == *id)
            .ok_or(PeerError::PhoneNotFound(*id))?;
        phone.name = name;
        Ok(())
    }

    fn remove_phone(&self, id: &PeerId) -> Result<PhoneRemoval, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record(format!("removePhone {id}"));
        let at = state
            .phones
            .iter()
            .position(|p| p.id == *id)
            .ok_or(PeerError::PhoneNotFound(*id))?;
        let removed = state.phones.remove(at);
        Ok(PhoneRemoval {
            removed,
            saved: state.save(),
        })
    }

    fn switch_phones_on(&self) -> Result<NetworkSettings, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record("phonesOn".to_string());
        let before = state.network.clone();
        state.network = NetworkPatch {
            phone_access: Some(true),
            ..NetworkPatch::default()
        }
        .applied_to(&before);
        Ok(before)
    }

    fn switch_phones_off(&self) -> Result<Result<(), PeerError>, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record("phonesOff".to_string());
        state.network.phone_access = false;
        Ok(state.save())
    }

    fn regenerate(&self) -> Result<Regenerated, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record("regenerate".to_string());
        // As `PeerStore::regenerate`: not offered while the adopt question is open.
        if matches!(state.status, PeerStatus::AdoptOrFresh { .. }) {
            return Err(PeerError::NotOffered(
                "answer the adopt-or-fresh question first".to_string(),
            ));
        }
        let old = state.id;
        state.id = Some(pc(0xBB));
        let list = match (state.status.clone(), state.save()) {
            (PeerStatus::Ready, Ok(())) => ListUnderNewKey::InUse,
            (PeerStatus::Ready, Err(e)) => {
                state.status = PeerStatus::ListChangedOutside;
                ListUnderNewKey::NotWritten(e)
            }
            (PeerStatus::ListCorrupt(_), _) => ListUnderNewKey::Waits,
            _ => {
                state.status = PeerStatus::ListChangedOutside;
                ListUnderNewKey::Waits
            }
        };
        Ok(Regenerated {
            old,
            id: pc(0xBB),
            backup: None,
            list,
        })
    }

    fn accept_list(&self, shown: &ShownList) -> Result<(), PeerError> {
        let mut state = self.state.lock().unwrap();
        // As `PeerStore::accept_list`.
        if state.list_to_accept().as_ref() != Some(shown) {
            return Err(PeerError::NotAsShown("another list".to_string()));
        }
        self.record("acceptList".to_string());
        state.status = PeerStatus::Ready;
        Ok(())
    }

    fn adopt(&self, machine: &str, shown: &SavedPhones) -> Result<(), PeerError> {
        let mut state = self.state.lock().unwrap();
        // As `PeerStore::adopt`.
        let saved = state.saved_phones.get(machine);
        if saved.unwrap_or(&SavedPhones::Damaged) != shown {
            return Err(PeerError::NotAsShown("other phones".to_string()));
        }
        self.record(format!("adopt {machine}"));
        state.status = PeerStatus::Ready;
        state.id = Some(pc(0xCC));
        Ok(())
    }

    fn start_fresh(&self) -> Result<PeerId, PeerError> {
        let mut state = self.state.lock().unwrap();
        self.record("startFresh".to_string());
        // As `PeerStore::start_fresh`: only while the adopt question is open.
        if !matches!(state.status, PeerStatus::AdoptOrFresh { .. }) {
            return Err(PeerError::NotOffered(
                "there is no adopt-or-fresh question open".to_string(),
            ));
        }
        state.status = PeerStatus::Ready;
        state.id = Some(pc(0xDD));
        Ok(pc(0xDD))
    }

    fn redial(&self, id: &PeerId) -> Result<Redialed, PeerError> {
        let state = self.state.lock().unwrap();
        self.record(format!("redial {id}"));
        if !state.peers.iter().any(|p| p.id == *id) {
            return Err(PeerError::NotFound(*id));
        }
        state.redial.clone()
    }
}

/// PC `id` was refused at the accept gate now.
pub(crate) fn knock(state: &mut FakeState, id: PeerId) {
    let listed = state.peers.iter().any(|peer| peer.id == id);
    state
        .knocks
        .knock(Visitor::Pc, id, Instant::now(), SystemTime::now(), listed);
}

/// The phone `id` was refused at the accept gate now.
pub(crate) fn phone_knock(state: &mut FakeState, id: PeerId) {
    state
        .knocks
        .knock(Visitor::Phone, id, Instant::now(), SystemTime::now(), false);
}

/// Nothing started yet — the approvals' source before the peer link lands.
pub(crate) fn not_started() -> Arc<dyn TrustSource> {
    Arc::new(OnceLock::<Arc<FakeOps>>::new())
}

// ── a peer link in one process (shared by the runtime tests and the mail host tests) ──

pub(crate) const ACCOUNT: &str = "S-1-5-21-10-20-30-1001";
pub(crate) const MACHINE: &str = "aaaa-1111";

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("engram-peer-link-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn key_file(&self) -> PathBuf {
        self.0.join(format!("peer-key.{ACCOUNT}.{MACHINE}"))
    }

    pub(crate) fn list_file(&self) -> PathBuf {
        self.0.join(format!("peers.{ACCOUNT}.{MACHINE}.json"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) type Locks = Arc<Mutex<HashSet<String>>>;

/// The OS fake: a sealed blob is `T` + the secret; unsealing can be made to fail transiently.
pub(crate) struct FakeOs {
    pub(crate) locks: Locks,
    pub(crate) transient: Arc<AtomicBool>,
}

struct Release {
    name: String,
    locks: Locks,
}

impl Drop for Release {
    fn drop(&mut self) {
        self.locks.lock().unwrap().remove(&self.name);
    }
}

impl PeerOs for FakeOs {
    fn seal(&self, secret: &[u8]) -> io::Result<Vec<u8>> {
        let mut blob = vec![b'T'];
        blob.extend_from_slice(secret);
        Ok(blob)
    }

    fn unseal(&self, blob: &[u8]) -> Result<Vec<u8>, UnsealError> {
        if self.transient.load(Ordering::Acquire) {
            return Err(UnsealError::Transient(io::Error::other(
                "master key not ready",
            )));
        }
        match blob {
            [b'T', rest @ ..] if rest.len() == 32 => Ok(rest.to_vec()),
            _ => Err(UnsealError::Unreadable(io::Error::new(
                io::ErrorKind::InvalidData,
                "bad data",
            ))),
        }
    }

    fn lock(&self, name: &str) -> LockAttempt {
        let mut locks = self.locks.lock().unwrap();
        if !locks.insert(name.to_string()) {
            return LockAttempt::HeldByThisAccount;
        }
        LockAttempt::Held(Box::new(Release {
            name: name.to_string(),
            locks: self.locks.clone(),
        }))
    }

    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

/// Starts a peer link over a temp folder with the OS behind [`FakeOs`], bound to 127.0.0.1 only.
pub(crate) async fn start_test_link(
    dir: &Path,
    locks: &Locks,
    transient: &Arc<AtomicBool>,
    host: Option<Host>,
) -> PeerLink {
    start_test_link_on(dir, locks, transient, host, Arc::new(SystemClock)).await
}

/// [`start_test_link`] on `clock`.
pub(crate) async fn start_test_link_on(
    dir: &Path,
    locks: &Locks,
    transient: &Arc<AtomicBool>,
    host: Option<Host>,
    clock: Arc<dyn engram_dashboard_transport::Clock>,
) -> PeerLink {
    start_test_link_with(dir, locks, transient, host, clock, Phones::default()).await
}

/// [`start_test_link_on`] with the phones' book and door given — the default ones have an unbound door.
pub(crate) async fn start_test_link_with(
    dir: &Path,
    locks: &Locks,
    transient: &Arc<AtomicBool>,
    host: Option<Host>,
    clock: Arc<dyn engram_dashboard_transport::Clock>,
    phones: Phones,
) -> PeerLink {
    let dir = dir.to_path_buf();
    let os = Arc::new(FakeOs {
        locks: locks.clone(),
        transient: transient.clone(),
    });
    PeerLink::start_loading(
        move || PeerStore::load(dir, Ok(ACCOUNT.to_string()), Ok(MACHINE.to_string()), os),
        LinkSettings {
            dev: true,
            loopback_only: true,
            computer_name: Some("TEST-PC".to_string()),
        },
        clock,
        host,
        phones,
    )
    .await
    .unwrap()
}

pub(crate) fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Network settings that contact nothing but the typed addresses: the switch and External direct on (on `port`), every other method
///   off.
pub(crate) fn quiet(port: u16) -> NetworkSettings {
    NetworkSettings {
        enabled: true,
        direct: true,
        port: Some(port),
        ..NetworkSettings::default()
    }
}

/// A started PC with its key made and its helpers off — its ID and the address it will listen on.
pub(crate) async fn test_pc(dir: &TempDir, host: Option<Host>) -> (PeerLink, PeerId, SocketAddr) {
    test_pc_on(dir, host, Arc::new(SystemClock)).await
}

/// [`test_pc`] on `clock`.
pub(crate) async fn test_pc_on(
    dir: &TempDir,
    host: Option<Host>,
    clock: Arc<dyn engram_dashboard_transport::Clock>,
) -> (PeerLink, PeerId, SocketAddr) {
    let link =
        start_test_link_on(dir.path(), &Locks::default(), &Arc::default(), host, clock).await;
    let port = free_port();
    link.set_network(quiet(port)).unwrap();
    let id = link.ensure_identity().unwrap();
    (link, id, SocketAddr::from(([127, 0, 0, 1], port)))
}

pub(crate) fn entry(id: PeerId, name: &str, address: Option<SocketAddr>) -> TrustedPeer {
    TrustedPeer {
        id,
        name: name.to_string(),
        address,
        permission: Permission::Mail,
    }
}
