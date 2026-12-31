//! The running peer link between PCs in one process — real link-adapter endpoints on 127.0.0.1 with relay, address lookup and mDNS off
//!   (nothing leaves the machine), the peer state in temp folders and the OS behind a fake (sealing tags the blob; the identity lock is a
//!   shared in-memory set). Waits are "notification or a short poll, with a cap"; nothing passes by sleeping.
//!
//! Not here (two real PCs — U5): NAT traversal, relay and lookup servers, mDNS, the firewall prompt, the 30 s QUIC idle-out of a frozen
//!   peer (measured in the adapter's own suite).

use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::*;
use crate::ask_user::fakes::{FakeDialogs, FakeLanguage};
use crate::ask_user::NoAppRoute;
use crate::link::peer::approvals::{follow, Approvals, Decision, Kind};
use crate::link::peer::mac;
use crate::link::peer::testing::{
    entry, free_port, quiet, start_test_link, test_pc, Locks, TempDir, ACCOUNT, MACHINE,
};
use crate::link::peer::wire::DuplicateKind;

mod mail;

pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

/// A relay on this machine that is not there — a network setting that differs without contacting anything outside.
const LOCAL_RELAY: &str = "http://127.0.0.1:1";

/// A URL whose form the trusted list accepts but the link adapter refuses (invalid punycode).
const ADAPTER_REFUSES: &str = "https://xn--a.example";

async fn start_with(dir: &Path, locks: &Locks, transient: &Arc<AtomicBool>) -> PeerLink {
    start_test_link(dir, locks, transient, None).await
}

async fn start(dir: &Path) -> PeerLink {
    start_with(dir, &Locks::default(), &Arc::default()).await
}

async fn pc(dir: &TempDir) -> (PeerLink, PeerId, SocketAddr) {
    test_pc(dir, None).await
}

/// A listed PC that never answers — keeps an endpoint up.
fn bystander(n: u8) -> TrustedPeer {
    entry(PeerId::from_bytes([n; 32]), &format!("bystander{n}"), None)
}

pub(crate) async fn wait_until(
    link: &PeerLink,
    what: &str,
    patience: Duration,
    ready: impl Fn(&PeerSnapshot) -> bool,
) -> PeerSnapshot {
    let mut changes = link.changes();
    let deadline = tokio::time::Instant::now() + patience;
    loop {
        let snapshot = link.snapshot();
        if ready(&snapshot) {
            return snapshot;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{what} did not happen within {patience:?}: {snapshot:?}"
        );
        tokio::select! {
            _ = changes.changed() => {}
            () = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }
}

pub(crate) fn online_of(snapshot: &PeerSnapshot, id: &PeerId) -> Option<Online> {
    snapshot
        .peers
        .iter()
        .find(|p| p.peer.id == *id)
        .map(|p| p.online)
}

pub(crate) fn is_up(snapshot: &PeerSnapshot) -> bool {
    matches!(snapshot.endpoint, EndpointView::Up { .. })
}

fn live_links(link: &PeerLink, id: &PeerId) -> usize {
    lock(&link.core.book).live_links(id)
}

pub(crate) async fn wait_online(link: &PeerLink, id: &PeerId) {
    wait_until(link, "online", PATIENCE, |s| {
        online_of(s, id) == Some(Online::Online)
    })
    .await;
}

/// How often this PC has dialed `id`.
pub(crate) fn dials(link: &PeerLink, id: &PeerId) -> u64 {
    lock(&link.core.dials).get(id).copied().unwrap_or(0)
}

/// Whether the endpoint has a link with `id` open, a PC's or a phone's.
pub(crate) fn has_link(link: &PeerLink, id: &PeerId) -> bool {
    lock(&link.core.paths).contains_key(id)
}

/// Takes a phone off the published list and marks no admission — as a removal looks to a link admitted right after its mark went by.
pub(crate) fn unlist_unmarked(link: &PeerLink, phone: &PeerId) {
    link.core
        .narrow(|published| published.phones.retain(|listed| listed.id != *phone));
}

/// Accepts the list that waits, as a person who read the question about it does.
fn accept_as_shown(link: &PeerLink) -> Result<(), PeerError> {
    let shown = link.snapshot().list_to_accept.expect("a list waits");
    link.accept_list(&shown)
}

/// Makes a new key while the list file refuses the write, so the list waits for a person; the file is as before afterwards.
fn regenerate_unsigned(link: &PeerLink, dir: &TempDir) -> Regenerated {
    let file = dir.list_file();
    let list = std::fs::read(&file).unwrap();
    std::fs::write(&file, r#"{"version":9}"#).unwrap();
    let made = link.regenerate().unwrap();
    std::fs::write(&file, list).unwrap();
    assert!(
        matches!(
            made.list,
            ListUnderNewKey::NotWritten(PeerError::Conflict(_))
        ),
        "{:?}",
        made.list
    );
    made
}

/// The approvals over a running link, asking in fake dialogs.
fn approvals_over(link: &PeerLink) -> (Arc<Approvals>, Arc<FakeDialogs>) {
    let slot = Arc::new(std::sync::OnceLock::new());
    let _ = slot.set(link.clone());
    let (dialogs, _) = FakeDialogs::new();
    let approvals = Approvals::start(
        slot,
        dialogs.clone(),
        Arc::new(NoAppRoute),
        Arc::new(FakeLanguage::default()),
        Arc::new(SystemClock),
        &tokio::runtime::Handle::current(),
    );
    (approvals, dialogs)
}

/// A link of the phone `id` came up and ended.
fn phone_linked(link: &PeerLink, id: PeerId) {
    let admission = link.core.phones.admissions.admit(id);
    drop(link.core.clone().linked(&admission));
}

/// Links the accept gate let in so far.
pub(crate) fn let_in(link: &PeerLink) -> u64 {
    link.core.let_in.load(Ordering::Acquire)
}

/// Holds the actor once it has handled everything sent before: what comes from here on waits until the answer is told to go on.
pub(crate) async fn hold_actor(link: &PeerLink) -> oneshot::Sender<()> {
    let (held_tx, held) = oneshot::channel();
    let (go_on, go_on_rx) = oneshot::channel();
    link.core.tx.send(Msg::Hold(held_tx, go_on_rx)).unwrap();
    held.await.unwrap();
    go_on
}

/// A point a blocking operation waits at.
pub(crate) struct Held {
    reached: Option<std::sync::mpsc::Receiver<()>>,
    release: std::sync::mpsc::Sender<()>,
}

type Hold = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);

impl Held {
    fn new() -> (Self, Hold) {
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let held = Self {
            reached: Some(reached),
            release,
        };
        (held, (reached_tx, release_rx))
    }

    pub(crate) async fn reached(&mut self) {
        let reached = self.reached.take().expect("waited for once");
        tokio::task::spawn_blocking(move || reached.recv_timeout(PATIENCE))
            .await
            .unwrap()
            .expect("the operation got there");
    }

    pub(crate) fn release(self) {
        self.release.send(()).unwrap();
    }
}

/// A coming write of the key or the list, the first none of the earlier holds took, waits right before it touches the file.
pub(crate) fn hold_write(link: &PeerLink) -> Held {
    let (held, hold) = Held::new();
    lock(&link.core.store).write_holds.push_back(hold);
    held
}

/// Two PCs linked by B dialing A (A has no address for B).
async fn linked_pair(
    da: &TempDir,
    db: &TempDir,
) -> (PeerLink, PeerId, SocketAddr, PeerLink, PeerId) {
    let (a, a_id, a_addr) = pc(da).await;
    let (b, b_id, _) = pc(db).await;
    a.add(entry(b_id, "bee", None)).unwrap();
    a.add(bystander(90)).unwrap();
    b.add(entry(a_id, "ay", Some(a_addr))).unwrap();
    wait_online(&a, &b_id).await;
    wait_online(&b, &a_id).await;
    (a, a_id, a_addr, b, b_id)
}

/// [`PeerLink::settled`].
pub(crate) async fn settled(link: &PeerLink) {
    link.settled().await;
}

/// ADR-0463: the endpoint runs while the switch and a method are on — no PC needs to be listed — and only then; the switch going off
///   keeps the list and the key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_endpoint_runs_only_while_the_switch_and_a_method_are_on() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let id = a.ensure_identity().unwrap();
    settled(&a).await;
    assert_eq!(
        a.snapshot().endpoint,
        EndpointView::Off,
        "everything is off by default"
    );
    assert_eq!(bring_ups(&a), 0);

    let port = free_port();
    a.set_network(NetworkSettings {
        enabled: true,
        port: Some(port),
        ..NetworkSettings::default()
    })
    .unwrap();
    settled(&a).await;
    assert_eq!(
        a.snapshot().endpoint,
        EndpointView::Off,
        "the switch on with every method off"
    );
    assert_eq!(bring_ups(&a), 0);

    a.patch_network(&NetworkPatch {
        direct: Some(true),
        ..NetworkPatch::default()
    })
    .unwrap();
    wait_until(&a, "endpoint up with no PC listed", PATIENCE, is_up).await;
    assert!(a.snapshot().peers.is_empty());

    a.add(bystander(7)).unwrap();
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    wait_until(&a, "endpoint down", PATIENCE, |s| {
        s.endpoint == EndpointView::Off
    })
    .await;
    let off = a.snapshot();
    assert_eq!(off.id, Some(id), "the key stays");
    assert_eq!(off.peers.len(), 1, "the list stays");
    a.stop().await;
}

/// The listen port is the fixed one only while External direct is on; otherwise the OS picks one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_endpoint_binds_the_fixed_port_only_while_external_direct_is_on() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let port = free_port();
    let bound_ports = |s: &PeerSnapshot| match &s.endpoint {
        EndpointView::Up { addrs } => addrs.iter().map(SocketAddr::port).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    // A relay on this machine that is not there — a method on that contacts nothing outside.
    a.set_network(NetworkSettings {
        enabled: true,
        relay_on: true,
        relay: Helper::Url(LOCAL_RELAY.to_string()),
        port: Some(port),
        ..NetworkSettings::default()
    })
    .unwrap();
    let up = wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    assert!(!bound_ports(&up).is_empty());
    assert!(!bound_ports(&up).contains(&port), "{:?}", bound_ports(&up));
    let before = bring_ups(&a);
    a.patch_network(&NetworkPatch {
        direct: Some(true),
        ..NetworkPatch::default()
    })
    .unwrap();
    wait_restarted(&a, before).await;
    let up = wait_until(&a, "endpoint up on the fixed port", PATIENCE, |s| {
        bound_ports(s).contains(&port)
    })
    .await;
    assert!(
        bound_ports(&up).iter().all(|p| *p == port),
        "{:?}",
        bound_ports(&up)
    );
    a.stop().await;
}

/// A rename on the same network, or a value kept while its method is off, restarts nothing, and the snapshot shows the new name. Same
///   network is off here (`quiet`), so the live rename on the LAN (`set_lan_name`) is not exercised — that path runs only with mDNS,
///   measured between two PCs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_change_or_a_kept_value_change_does_not_restart_the_endpoint() {
    let dir = TempDir::new();
    let (a, id, _) = pc(&dir).await;
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    assert_eq!(
        a.snapshot().name.as_deref(),
        Some("TEST-PC"),
        "the computer name by default"
    );
    let before = bring_ups(&a);
    a.patch_network(&NetworkPatch {
        lan_name: Some(Some("office".to_string())),
        relay: Some(Helper::Url(LOCAL_RELAY.to_string())),
        ..NetworkPatch::default()
    })
    .unwrap();
    settled(&a).await;
    assert_eq!(bring_ups(&a), before, "no restart");
    assert_eq!(a.snapshot().name.as_deref(), Some("office"));
    assert!(is_up(&a.snapshot()));
    assert_eq!(a.snapshot().id, Some(id));
    a.stop().await;
}

/// Turning the switch off closes a live link at once (the other PC sees it gone, well inside QUIC's idle-out); turning it on links
///   again with no other action.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_switch_off_closes_the_links_and_on_reconnects() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, _, b, b_id) = linked_pair(&da, &db).await;
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    wait_until(&b, "B sees A gone", Duration::from_secs(10), |s| {
        online_of(s, &a_id) != Some(Online::Online)
    })
    .await;
    assert!(
        a.snapshot().peers.iter().any(|p| p.peer.id == b_id),
        "the list stays"
    );
    // Local network named off: the switch would turn it on, and this test runs no mDNS.
    a.patch_network(&NetworkPatch {
        enabled: Some(true),
        lan: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    wait_online(&a, &b_id).await;
    wait_online(&b, &a_id).await;
    a.stop().await;
    b.stop().await;
}

/// ADR-0552 decision 5: with phones on and PCs off a PC that reaches the gate in the moment before the offer changes is told to come back and
///   makes no row, and the endpoint offers the phones' protocol alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unknown_pc_makes_no_row_while_only_phones_may_link() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    a.set_network(NetworkSettings {
        enabled: false,
        phone_access: true,
        ..quiet(free_port())
    })
    .unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    assert_eq!(a.core.gate(&[0x5A; 32], ALPN), Err(LinkRefusal::GoingAway));
    assert!(a.snapshot().knocks.is_empty());
    let offered: Vec<_> = offered_protocols(false)
        .into_iter()
        .map(|protocol| protocol.alpn)
        .collect();
    assert_eq!(offered, [PHONE_LINK_PROTOCOL.to_vec()]);
    a.stop().await;
}

/// ADR-0552 decision 5: an off ends the links that stood, also when the switch is on again before the actor looks — B is linked anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_off_and_on_again_before_the_actor_looks_still_ends_the_links() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, _, b, b_id) = linked_pair(&da, &db).await;
    let (links, endpoints) = (lock(&a.core.resyncs).epoch, bring_ups(&a));
    let old = lock(&a.core.book).chosen(&b_id).expect("linked");
    let go_on = hold_actor(&a).await;
    for on in [false, true] {
        a.patch_network(&NetworkPatch {
            enabled: Some(on),
            // Named off: the switch would turn it on, and another method makes another endpoint.
            lan: Some(false),
            ..NetworkPatch::default()
        })
        .unwrap();
    }
    go_on.send(()).unwrap();
    settled(&a).await;
    assert_ne!(lock(&a.core.resyncs).epoch, links, "started anew");
    assert_ne!(
        lock(&a.core.book).chosen(&b_id),
        Some(old),
        "that link went"
    );
    assert_eq!(bring_ups(&a), endpoints, "on the same endpoint");
    wait_online(&a, &b_id).await;
    wait_online(&b, &a_id).await;
    a.stop().await;
    b.stop().await;
}

/// A row offers to add what asked. While PCs may not link it is not shown — adding that PC would not let it in — and it is back with the switch; that
///   it tried is known all along.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pcs_row_is_shown_only_while_pcs_may_link() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let id = PeerId::from_bytes([0x5A; 32]);
    assert_eq!(
        a.core.gate(id.as_bytes(), ALPN),
        Err(LinkRefusal::NotAccepted)
    );
    let shown = |a: &PeerLink| a.snapshot().knocks.iter().any(|knock| knock.id == id);
    assert!(shown(&a));
    for on in [false, true] {
        a.patch_network(&NetworkPatch {
            enabled: Some(on),
            phone_access: Some(true),
            ..NetworkPatch::default()
        })
        .unwrap();
        assert_eq!(shown(&a), on);
        assert!(a.snapshot().knocked(&id));
    }
    a.stop().await;
}

/// The clean-up of a removal takes the removed one's "last connected", never that of the same key added again since — nor does the actor's, with a list
///   it read before the add.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_clean_up_leaves_what_was_added_again() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let phone = TrustedPhone {
        id: PeerId::from_bytes([0x91; 32]),
        name: "Galaxy S24".to_string(),
    };
    let other_pc = bystander(0x92);
    let seen = |a: &PeerLink, id: &PeerId| lock(&a.core.addrs).last_connected_ms(id);

    a.add_phone(phone.clone()).unwrap();
    phone_linked(&a, phone.id);
    a.add(other_pc.clone()).unwrap();
    a.core.note_linked(&[other_pc.id]);
    for of_a_phone in [true, false] {
        let id = if of_a_phone { phone.id } else { other_pc.id };
        assert!(seen(&a, &id).is_some());
        let (mut held, hold) = Held::new();
        *lock(&a.core.removed_hold) = Some(hold);
        let removing = a.clone();
        let removal = tokio::task::spawn_blocking(move || match of_a_phone {
            true => removing.remove_phone(&id).map(|done| done.saved),
            false => removing.remove(&id).map(|done| done.saved),
        });
        held.reached().await;
        assert_eq!(seen(&a, &id), None, "the removed one's went");
        if of_a_phone {
            a.add_phone(phone.clone()).unwrap();
            phone_linked(&a, id);
        } else {
            a.add(other_pc.clone()).unwrap();
            a.core.note_linked(&[id]);
        }
        held.release();
        removal.await.unwrap().unwrap().unwrap();
        settled(&a).await;
        assert!(seen(&a, &id).is_some(), "of a phone: {of_a_phone}");
    }

    let (reached_tx, reached) = oneshot::channel();
    let (release, release_rx) = oneshot::channel();
    *lock(&a.core.reconcile_hold) = Some((reached_tx, release_rx));
    a.edit(
        &other_pc.id,
        PeerEdit {
            name: Some("renamed".to_string()),
            address: None,
        },
    )
    .unwrap();
    reached.await.unwrap();
    let late = TrustedPhone {
        id: PeerId::from_bytes([0x93; 32]),
        name: "late".to_string(),
    };
    a.add_phone(late.clone()).unwrap();
    phone_linked(&a, late.id);
    release.send(()).unwrap();
    settled(&a).await;
    assert!(seen(&a, &late.id).is_some());
    a.stop().await;
}

/// "Connected" is said of a link that stands: one that was cut and is still being cleaned up does not count for the phone added again since.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_link_does_not_count_as_connected_while_it_is_cleaned_up() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let phone = TrustedPhone {
        id: PeerId::from_bytes([0x91; 32]),
        name: "Galaxy S24".to_string(),
    };
    a.add_phone(phone.clone()).unwrap();
    a.set_network(NetworkSettings {
        enabled: false,
        phone_access: true,
        ..quiet(free_port())
    })
    .unwrap();
    let connected = |a: &PeerLink| a.snapshot().phones[0].connected;
    let admissions = &a.core.phones.admissions;
    let of_old = admissions.admit(phone.id);
    let old = a.core.clone().linked(&of_old);
    assert!(connected(&a));
    a.remove_phone(&phone.id).unwrap();
    a.add_phone(phone.clone()).unwrap();
    assert!(!connected(&a), "the old link is still there, but cut");
    let of_new = admissions.admit(phone.id);
    let new = a.core.clone().linked(&of_new);
    drop(old);
    assert!(connected(&a), "the old one's end is not the new one's");
    drop(new);
    assert!(!connected(&a));
    a.stop().await;
}

/// A change that was not written is a warning with what it was about and why — also a removal and access off, which hold for this run and answer
///   `saved: false` instead of an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_that_failed_is_logged_with_its_id_and_the_reason() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let phone = |n: u8| TrustedPhone {
        id: PeerId::from_bytes([n; 32]),
        name: format!("phone {n}"),
    };
    a.add_phone(phone(0x81)).unwrap();
    a.add_phone(phone(0x82)).unwrap();
    a.add(bystander(0x83)).unwrap();
    a.add(bystander(0x84)).unwrap();
    std::fs::write(dir.list_file(), r#"{"version":3}"#).unwrap();
    type Op = Box<dyn Fn(&PeerLink)>;
    let id = |n: u8| PeerId::from_bytes([n; 32]);
    let ops: Vec<(&str, Option<PeerId>, Op)> = vec![
        (
            "rename a phone",
            Some(id(0x82)),
            Box::new(move |a| assert!(a.rename_phone(&id(0x82), "x".to_string()).is_err())),
        ),
        (
            "add a phone",
            Some(id(0x85)),
            Box::new(move |a| assert!(a.add_phone(phone(0x85)).is_err())),
        ),
        (
            "remove a phone",
            Some(id(0x81)),
            Box::new(move |a| assert!(a.remove_phone(&id(0x81)).unwrap().saved.is_err())),
        ),
        (
            "switch phone access off",
            None,
            Box::new(|a| assert!(a.switch_phones_off().unwrap().is_err())),
        ),
        (
            "remove a PC",
            Some(id(0x83)),
            Box::new(move |a| assert!(a.remove(&id(0x83)).unwrap().saved.is_err())),
        ),
        (
            "edit a PC",
            Some(id(0x84)),
            Box::new(move |a| {
                let edit = PeerEdit {
                    name: Some("y".to_string()),
                    address: None,
                };
                assert!(a.edit(&id(0x84), edit).is_err())
            }),
        ),
        (
            "change the network settings",
            None,
            Box::new(|a| assert!(a.switch_phones_on().is_err())),
        ),
    ];
    // Hits the call site once outside the captures (`log_capture`, "Observation conditions").
    ops[0].2(&a);
    for (what, id, op) in &ops {
        let ((), lines) = crate::log_capture::capture_loud(|| op(&a));
        let id = id.map(|id| id.to_text()).unwrap_or_default();
        assert!(
            lines
                .iter()
                .any(|line| line.contains("saving a peer state change failed")
                    && line.contains(what)
                    && line.contains(&format!("id={id} "))
                    && line.contains("newer Engram")),
            "{what}: {lines:?}"
        );
    }
    a.stop().await;
}

/// ADR-0464: with a method switched off, a kept `Default` must reach the adapter as `Disabled` — the adapter treats `Default` as on.
#[test]
fn a_method_switched_off_reaches_the_adapter_as_disabled_whatever_it_keeps() {
    let network = NetworkSettings {
        enabled: true,
        direct: true,
        relay: Helper::Default,
        address_lookup: Helper::Default,
        ..NetworkSettings::default()
    };
    let published = Published {
        status: PeerStatus::Ready,
        id: Some(PeerId::from_bytes([1; 32])),
        keys_made: 0,
        peers: Vec::new(),
        phones: Vec::new(),
        saved_phones: BTreeMap::new(),
        list_to_accept: None,
        retries: false,
        network: Some(network.clone()),
        leaving: false,
        key: Some(Arc::new(Secret::from_bytes([2; 32]))),
        lock_note: None,
    };
    let want = published.want(false).unwrap();
    let config = iroh_config(
        &want,
        &Secret::from_bytes([2; 32]),
        true,
        "home",
        offered_protocols(true),
    );
    assert_eq!(config.relay, adapter::Helper::Disabled);
    assert_eq!(config.address_lookup, adapter::Helper::Disabled);
    assert_eq!(config.lan, None, "same network off");
    assert_eq!(
        config.listen_port,
        crate::link::peer::trusted::RELEASE_DEFAULT_PORT
    );

    let on = Published {
        network: Some(NetworkSettings {
            relay_on: true,
            lookup_on: true,
            lan: true,
            direct: false,
            ..network
        }),
        ..published
    };
    let want = on.want(false).unwrap();
    let made = |loopback_only| {
        iroh_config(
            &want,
            &Secret::from_bytes([2; 32]),
            loopback_only,
            "home",
            offered_protocols(true),
        )
    };
    let config = made(false);
    assert_eq!(config.relay, adapter::Helper::Default);
    assert_eq!(config.address_lookup, adapter::Helper::Default);
    assert_eq!(config.listen_port, 0);
    assert_eq!(
        config.lan,
        Some(LanConfig {
            service_name: LAN_SERVICE.to_string(),
            name: "home".to_string(),
            announce: true,
        })
    );

    let kept = made(true);
    assert!(kept.loopback_only);
    assert_eq!(kept.relay, adapter::Helper::Disabled);
    assert_eq!(kept.address_lookup, adapter::Helper::Disabled);
    assert_eq!(kept.lan, None);
}

#[test]
fn a_dev_daemon_stays_on_this_machine_only_when_its_environment_asks_for_it() {
    for (value, stays) in [(Some("1"), true), (Some("0"), false), (None, false)] {
        let settings = LinkSettings::daemon_in(|name| {
            assert_eq!(name, "ENGRAM_DEV_PEER_LOOPBACK");
            value.map(Into::into)
        });
        assert_eq!(settings.loopback_only, stays, "{value:?}");
    }
}

/// ADR-0464 decision 3: the typed address only with External direct on; the last addresses with Local network or External direct on.
#[test]
fn a_dial_gives_the_typed_address_and_the_last_ones_by_the_methods_on() {
    let typed: SocketAddr = "203.0.113.5:47120".parse().unwrap();
    let last: [SocketAddr; 2] = ["192.168.0.7:5000".parse().unwrap(), typed];
    let peer = entry(PeerId::from_bytes([1; 32]), "home", Some(typed));
    let mut network = NetworkSettings::default();
    assert!(
        dial_addrs(&network, &peer, &last).is_empty(),
        "relay or lookup only"
    );
    network.lan = true;
    assert_eq!(
        dial_addrs(&network, &peer, &last),
        last,
        "the last ones only"
    );
    network.lan = false;
    network.direct = true;
    assert_eq!(
        dial_addrs(&network, &peer, &last),
        [typed, last[0]],
        "the typed one first, each once"
    );
}

#[test]
fn a_local_address_change_redials_after_a_settle_and_at_most_once_per_gap() {
    let t = Instant::now();
    let mut gate = RedialGate::default();
    assert_eq!(gate.due(), None);
    gate.changed(t);
    gate.changed(t + Duration::from_millis(300));
    assert_eq!(gate.due(), Some(t + REDIAL_SETTLE), "later changes fold in");
    assert!(!gate.take(t + REDIAL_SETTLE - Duration::from_millis(1)));
    assert!(gate.take(t + REDIAL_SETTLE));
    assert!(!gate.take(t + REDIAL_SETTLE), "once");
    let after = t + REDIAL_SETTLE + Duration::from_secs(1);
    gate.changed(after);
    assert_eq!(
        gate.due(),
        Some(t + REDIAL_SETTLE + REDIAL_GAP),
        "the gap holds it back"
    );
}

/// AC13: an address change makes the handles waiting out a backoff dial now; a PC with a live link is not asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_local_address_change_makes_only_the_waiting_pcs_dial_now() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, _b, b_id) = linked_pair(&da, &db).await;
    // A listed PC with no address: every dial fails at once and it backs off 2 s, 4 s, 8 s …
    let waiting = PeerId::from_bytes([77; 32]);
    a.add(entry(waiting, "far", None)).unwrap();
    let before = long_backoff(&a, waiting).await;
    a.core.tx.send(Msg::FakeAddrsChanged).unwrap();
    dialed_again(&a, waiting, before).await;
    // An answer of the endpoint's task: it is past the round of asking, so whoever is missing from the list was not asked.
    dial_state(&a, waiting).await;
    // The bystander `linked_pair` lists waits too, but may be in the middle of a dial of its own at that moment, and is not asked then.
    let nudged = lock(&a.core.nudged).clone();
    assert!(nudged.contains(&waiting), "{nudged:?}");
    assert!(!nudged.contains(&b_id), "the linked PC was asked");
    assert_eq!(live_links(&a, &b_id), 1, "the live link is untouched");
    assert_eq!(online_of(&a.snapshot(), &b_id), Some(Online::Online));
    a.stop().await;
}

/// Editing the address of a PC whose dialing waits out a backoff dials it at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_address_edit_makes_a_waiting_pc_dial_now() {
    let da = TempDir::new();
    let (a, _, _) = pc(&da).await;
    let waiting = PeerId::from_bytes([77; 32]);
    a.add(entry(waiting, "far", None)).unwrap();
    let before = long_backoff(&a, waiting).await;
    a.edit(
        &waiting,
        PeerEdit {
            name: None,
            address: Some(Some(SocketAddr::from(([127, 0, 0, 1], free_port())))),
        },
    )
    .unwrap();
    dialed_again(&a, waiting, before).await;
    a.stop().await;
}

/// Waits until `node`, whose every dial fails at once, waits out its third backoff or a later one, so its own next attempt is at least
///   6.4 s away (8 s ± 20 %). Gives the dials so far.
async fn long_backoff(link: &PeerLink, node: PeerId) -> u64 {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while dials(link, &node) < 3 || dial_state(link, node).await != Some(PeerState::Backoff) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "never backed off three times"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    dials(link, &node)
}

/// Waits for a dial of `node` past `before`, for less than what [`long_backoff`] leaves until the handle's own next attempt.
async fn dialed_again(link: &PeerLink, node: PeerId, before: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while dials(link, &node) == before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the waiting PC did not dial now"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn dial_state(link: &PeerLink, node: PeerId) -> Option<PeerState> {
    let (answer, wait) = oneshot::channel();
    link.core.tx.send(Msg::DialState(node, answer)).unwrap();
    wait.await.unwrap()
}

/// `peer.redial`: a live PC needs nothing; a refused one dials again at once; with the endpoint down it is refused. The book's own
///   not-paired retry is pushed to its 60 s cap first, so the dial seen after the redial can only be the redial's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redial_leaves_a_live_link_alone_and_re_arms_a_refused_one() {
    let (da, db, dc) = (TempDir::new(), TempDir::new(), TempDir::new());
    let (a, a_id, a_addr, b, b_id) = linked_pair(&da, &db).await;
    let blocking = |link: &PeerLink, id: PeerId| {
        let link = link.clone();
        tokio::task::spawn_blocking(move || link.redial(&id))
    };
    assert_eq!(blocking(&a, b_id).await.unwrap(), Ok(Redialed::NotNeeded));
    assert_eq!(live_links(&a, &b_id), 1);
    // C lists A, but A does not list C: refused as not paired.
    let (c, _, _) = pc(&dc).await;
    c.add(entry(a_id, "ay", Some(a_addr))).unwrap();
    wait_until(&c, "refused", PATIENCE, |s| {
        online_of(s, &a_id) == Some(Online::Refused)
    })
    .await;
    // The 2 s retry may re-arm it before the hold lands — then wait for the next refusal and hold that one.
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while !lock(&c.core.book).hold_not_paired_retry(&a_id) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "never held a refusal"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let dials = |link: &PeerLink| lock(&link.core.dials).get(&a_id).copied().unwrap_or(0);
    let before = dials(&c);
    assert_eq!(blocking(&c, a_id).await.unwrap(), Ok(Redialed::Requested));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while dials(&c) == before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the refused PC did not dial again"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(matches!(
        blocking(&c, PeerId::from_bytes([5; 32])).await.unwrap(),
        Err(PeerError::NotFound(_))
    ));
    c.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    wait_until(&c, "endpoint down", PATIENCE, |s| {
        s.endpoint == EndpointView::Off
    })
    .await;
    assert_eq!(
        blocking(&c, a_id).await.unwrap(),
        Err(PeerError::NotRunning(NotRunning::Off))
    );
    a.stop().await;
    b.stop().await;
    c.stop().await;
}

/// ADR-0519: a link not running is off only when the saved settings keep it off — the switch or every method off — and down
///   otherwise: settings that would run it (whatever the endpoint or the peer state does meanwhile: an endpoint error, a restart, a
///   status stop) or no saved settings at all.
#[test]
fn a_link_not_running_is_off_only_by_the_saved_settings() {
    let published = |status: PeerStatus, network: Option<NetworkSettings>| Published {
        status,
        id: Some(PeerId::from_bytes([1; 32])),
        keys_made: 0,
        peers: Vec::new(),
        phones: Vec::new(),
        saved_phones: BTreeMap::new(),
        list_to_accept: None,
        retries: false,
        network,
        leaving: false,
        key: None,
        lock_note: None,
    };
    let runs = NetworkSettings {
        enabled: true,
        direct: true,
        ..NetworkSettings::default()
    };
    let switch_off = NetworkSettings {
        enabled: false,
        ..runs.clone()
    };
    let no_method = NetworkSettings {
        enabled: true,
        ..NetworkSettings::default()
    };
    for (status, network, kind) in [
        (PeerStatus::Ready, Some(switch_off.clone()), NotRunning::Off),
        (PeerStatus::Ready, Some(no_method), NotRunning::Off),
        (
            PeerStatus::Ready,
            Some(NetworkSettings::default()),
            NotRunning::Off,
        ),
        (
            PeerStatus::ListChangedOutside,
            Some(switch_off),
            NotRunning::Off,
        ),
        (PeerStatus::Ready, Some(runs.clone()), NotRunning::Down),
        (PeerStatus::ListChangedOutside, Some(runs), NotRunning::Down),
        (PeerStatus::Ready, None, NotRunning::Down),
    ] {
        assert_eq!(
            published(status.clone(), network.clone()).not_running(),
            kind,
            "{status:?} {network:?}"
        );
    }
}

/// ADR-0519: `peer.redial` on a PC whose link is not running — off while the saved settings keep it off (everything off, then the
///   switch on with every method off), down while they would run it but the endpoint failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redial_is_refused_off_by_the_saved_settings_and_down_on_an_endpoint_error() {
    let redial = |link: &PeerLink, id: PeerId| {
        let link = link.clone();
        tokio::task::spawn_blocking(move || link.redial(&id))
    };
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    a.ensure_identity().unwrap();
    let listed = bystander(7);
    a.add(listed.clone()).unwrap();
    settled(&a).await;
    assert_eq!(
        redial(&a, listed.id).await.unwrap(),
        Err(PeerError::NotRunning(NotRunning::Off)),
        "everything off"
    );
    a.set_network(NetworkSettings {
        enabled: true,
        port: Some(free_port()),
        ..NetworkSettings::default()
    })
    .unwrap();
    settled(&a).await;
    assert_eq!(
        redial(&a, listed.id).await.unwrap(),
        Err(PeerError::NotRunning(NotRunning::Off)),
        "the switch on with every method off"
    );
    assert_eq!(
        actor_redial(&a, listed.id),
        Err(PeerError::NotRunning(NotRunning::Off)),
        "the actor's own refusal"
    );
    a.stop().await;
    drop(a);

    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    a.add(bystander(97)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    a.stop().await;
    drop(a);
    store_refused_relay(&dir, true);
    let a = start(dir.path()).await;
    wait_until(&a, "endpoint error", PATIENCE, |s| {
        matches!(s.endpoint, EndpointView::Error(_))
    })
    .await;
    assert_eq!(
        redial(&a, PeerId::from_bytes([97; 32])).await.unwrap(),
        Err(PeerError::NotRunning(NotRunning::Down))
    );
    a.stop().await;
}

/// A redial asked of the actor itself, past [`PeerLink::redial`]'s own checks — the actor's answer.
fn actor_redial(link: &PeerLink, node: PeerId) -> Result<Redialed, PeerError> {
    let ask = Arc::new(RedialAsk::default());
    link.core
        .tx
        .send(Msg::Redial {
            node,
            ask: RedialReply(ask.clone()),
        })
        .unwrap();
    tokio::task::block_in_place(|| ask.wait(PATIENCE))
}

/// ADR-0519: a redial queued behind the stop — it passed the stop check before the stop began — is answered down as soon as the actor
///   ends without taking it, not left to wait out its patience as busy.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_redial_queued_behind_the_stop_is_answered_down_when_the_actor_ends() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let listed = bystander(94);
    a.add(listed.clone()).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    // The actor is held, so the stop and then the redial queue up in that order.
    let (release, stall) = oneshot::channel();
    a.core.tx.send(Msg::Stall(stall)).unwrap();
    let (done, stopped) = oneshot::channel();
    a.core.tx.send(Msg::Stop(done)).unwrap();
    let ask = Arc::new(RedialAsk::default());
    a.core
        .tx
        .send(Msg::Redial {
            node: listed.id,
            ask: RedialReply(ask.clone()),
        })
        .unwrap();
    release.send(()).unwrap();
    stopped.await.unwrap();
    // PATIENCE only guards a hang: a wait that ran out would answer busy, so down is the actor's end answering.
    let waited = tokio::task::block_in_place(|| ask.wait(PATIENCE));
    assert_eq!(waited, Err(PeerError::NotRunning(NotRunning::Down)));
    a.stop().await;
}

/// ADR-0519: a link restarting after a settings change, with the switch and a method on, is down — refused without waiting for the
///   actor busy starting the new endpoint.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redial_during_a_restart_is_down() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let listed = bystander(93);
    a.add(listed.clone()).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    settled(&a).await;
    let (reached_tx, reached) = oneshot::channel();
    let (release, release_rx) = oneshot::channel();
    *lock(&a.core.bind_hold) = Some((reached_tx, release_rx));
    a.patch_network(&NetworkPatch {
        port: Some(Some(free_port())),
        ..NetworkPatch::default()
    })
    .unwrap();
    tokio::time::timeout(PATIENCE, reached)
        .await
        .expect("the restart reached its bind")
        .unwrap();
    let restarting = a.snapshot();
    assert!(!is_up(&restarting), "{restarting:?}");
    assert!(restarting
        .network
        .as_ref()
        .is_some_and(NetworkSettings::endpoint_runs));
    let link = a.clone();
    assert_eq!(
        tokio::task::spawn_blocking(move || link.redial(&listed.id))
            .await
            .unwrap(),
        Err(PeerError::NotRunning(NotRunning::Down))
    );
    release.send(()).unwrap();
    wait_until(&a, "endpoint up again", PATIENCE, is_up).await;
    a.stop().await;
}

/// ADR-0519: a peer status that keeps the feature off (the list changed outside Engram) with the switch and a method on is down — at
///   the caller's check and in the actor's own answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redial_while_the_status_keeps_the_link_off_is_down() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    a.add(bystander(95)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    a.stop().await;
    drop(a);
    let text = std::fs::read_to_string(dir.list_file()).unwrap();
    std::fs::write(dir.list_file(), text.replace("bystander95", "bystander96")).unwrap();
    let a = start(dir.path()).await;
    reconciled(&a).await;
    let snapshot = a.snapshot();
    assert_eq!(snapshot.status, PeerStatus::ListChangedOutside);
    assert_eq!(snapshot.endpoint, EndpointView::Off);
    assert!(
        snapshot
            .network
            .as_ref()
            .is_some_and(NetworkSettings::endpoint_runs),
        "{:?}",
        snapshot.network
    );
    let listed = PeerId::from_bytes([95; 32]);
    let link = a.clone();
    assert_eq!(
        tokio::task::spawn_blocking(move || link.redial(&listed))
            .await
            .unwrap(),
        Err(PeerError::NotRunning(NotRunning::Down))
    );
    assert_eq!(
        actor_redial(&a, listed),
        Err(PeerError::NotRunning(NotRunning::Down))
    );
    a.stop().await;
}

/// ADR-0519: with the actor gone the link is down whatever the settings say — also when the view it left reads off and the saved
///   settings keep the link off, and when that view still reads up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redial_with_the_actor_gone_is_down() {
    let gone = |link: &PeerLink| lock(&link.core.actor).take().expect("the actor runs");
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    a.ensure_identity().unwrap();
    let listed = bystander(8);
    a.add(listed.clone()).unwrap();
    settled(&a).await;
    let actor = gone(&a);
    actor.abort();
    let _ = actor.await;
    let snapshot = a.snapshot();
    assert_eq!(snapshot.endpoint, EndpointView::Off);
    assert!(
        snapshot
            .network
            .as_ref()
            .is_some_and(|n| !n.endpoint_runs()),
        "{snapshot:?}"
    );
    let link = a.clone();
    assert_eq!(
        tokio::task::spawn_blocking(move || link.redial(&listed.id))
            .await
            .unwrap(),
        Err(PeerError::NotRunning(NotRunning::Down))
    );
    a.stop().await;
    drop(a);

    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let listed = bystander(92);
    a.add(listed.clone()).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let actor = gone(&a);
    actor.abort();
    let _ = actor.await;
    // Saved settings that keep the link off do not make it "off" here: the actor that would read them is gone.
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    assert!(is_up(&a.snapshot()), "the view the actor left");
    let link = a.clone();
    assert_eq!(
        tokio::task::spawn_blocking(move || link.redial(&listed.id))
            .await
            .unwrap(),
        Err(PeerError::NotRunning(NotRunning::Down))
    );
    a.stop().await;
}

/// "Last connected" as the running daemon has it.
fn last_linked(link: &PeerLink, id: &PeerId) -> Option<i64> {
    lock(&link.core.addrs).last_connected_ms(id)
}

/// Makes "last connected" of `id` a time long ago, so that the next note of it shows.
fn long_ago(link: &PeerLink, id: PeerId) {
    lock(&link.core.addrs).note_linked(id, 1);
}

fn addrs_file(dir: &TempDir) -> std::path::PathBuf {
    dir.path()
        .join(format!("peer-addrs.{ACCOUNT}.{MACHINE}.json"))
}

/// ADR-0600 decision 3: "last connected" is when the last link ended, whichever side ended it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_end_of_a_link_is_a_pcs_last_time() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, b, b_id) = linked_pair(&da, &db).await;
    long_ago(&a, b_id);
    a.core.bump();
    settled(&a).await;
    assert_eq!(last_linked(&a, &b_id), Some(1), "nothing in between");
    b.stop().await;
    wait_until(&a, "A sees B gone", PATIENCE, |s| {
        online_of(s, &b_id) != Some(Online::Online)
    })
    .await;
    assert_ne!(last_linked(&a, &b_id), Some(1), "B went");
    a.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_switch_going_off_is_the_last_time_of_the_pcs_linked_until_then() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, b, b_id) = linked_pair(&da, &db).await;
    long_ago(&a, b_id);
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    settled(&a).await;
    assert_ne!(last_linked(&a, &b_id), Some(1));
    assert_eq!(last_linked(&a, &bystander(90).id), None, "never linked");
    // Not linked any more, so the stop is not its last time.
    long_ago(&a, b_id);
    a.stop().await;
    assert_eq!(last_linked(&a, &b_id), Some(1));
    b.stop().await;
}

/// The daemon exits right after the stop: what the stop ended is in the file by then, and nothing writes that file afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_has_written_the_last_time_of_what_it_ended() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, b, b_id) = linked_pair(&da, &db).await;
    let phone = TrustedPhone {
        id: PeerId::from_bytes([0x91; 32]),
        name: "Galaxy S24".to_string(),
    };
    a.add_phone(phone.clone()).unwrap();
    let admission = a.core.phones.admissions.admit(phone.id);
    // Cleaned up after the stop, as a connection that hangs is.
    let connection = a.core.clone().linked(&admission);
    long_ago(&a, b_id);
    long_ago(&a, phone.id);
    a.stop().await;
    let text = std::fs::read_to_string(addrs_file(&da)).unwrap();
    let (book, why) = AddrBook::load(&addrs_file(&da));
    assert_eq!(why, None);
    for id in [b_id, phone.id] {
        assert!(book.last_connected_ms(&id) > Some(1), "{id}: {text}");
    }

    drop(connection);
    let core = a.core.clone();
    tokio::task::spawn_blocking(move || core.save_addrs())
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(addrs_file(&da)).unwrap(), text);
    b.stop().await;
}

/// A write that failed is made up for by the next one, here the stop's, with nothing linked any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_end_whose_write_failed_is_written_by_the_stop() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let phone = TrustedPhone {
        id: PeerId::from_bytes([0x91; 32]),
        name: "Galaxy S24".to_string(),
    };
    a.add_phone(phone.clone()).unwrap();
    let admission = a.core.phones.admissions.admit(phone.id);
    let link = a.core.clone().linked(&admission);
    // Returns once every note before it was written, or failed to be, by this or by the write of that note.
    let write = || {
        let core = a.core.clone();
        async move {
            tokio::task::spawn_blocking(move || core.save_addrs())
                .await
                .unwrap();
        }
    };
    write().await;
    long_ago(&a, phone.id);
    let newer = r#"{"version":99,"pcs":{}}"#;
    std::fs::write(addrs_file(&dir), newer).unwrap();
    drop(link);
    write().await;
    assert_eq!(std::fs::read_to_string(addrs_file(&dir)).unwrap(), newer);
    std::fs::remove_file(addrs_file(&dir)).unwrap();
    a.stop().await;
    let (book, why) = AddrBook::load(&addrs_file(&dir));
    assert_eq!(why, None);
    assert!(book.last_connected_ms(&phone.id) > Some(1));
}

/// ADR-0600 decision 3: between the cut of a link and its end the time noted is the link's start, which nobody is shown as the last time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pc_cut_by_the_switch_shows_no_time_until_its_link_has_closed() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, b, b_id) = linked_pair(&da, &db).await;
    long_ago(&a, b_id);
    let row = || {
        let rows = a.snapshot().peers;
        let row = rows.iter().find(|p| p.peer.id == b_id).unwrap();
        (row.online, row.last_connected_ms)
    };
    assert_eq!(row(), (Online::Online, Some(1)));
    let go_on = hold_actor(&a).await;
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    assert_eq!(row(), (Online::Offline, None), "still closing");
    go_on.send(()).unwrap();
    settled(&a).await;
    let (online, last) = row();
    assert_eq!(online, Online::Offline);
    assert!(last > Some(1), "{last:?}");
    a.stop().await;
    b.stop().await;
}

/// As for a PC: phone access going off, and an endpoint that goes down or restarts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_that_was_cut_shows_no_time_until_its_link_has_closed() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let phone = TrustedPhone {
        id: PeerId::from_bytes([0x91; 32]),
        name: "Galaxy S24".to_string(),
    };
    a.add_phone(phone.clone()).unwrap();
    let row = || {
        let row = a.snapshot().phones.remove(0);
        (row.connected, row.last_connected_ms)
    };
    for by_the_switch in [true, false] {
        a.set_network(NetworkSettings {
            enabled: false,
            phone_access: true,
            ..quiet(free_port())
        })
        .unwrap();
        settled(&a).await;
        let admission = a.core.phones.admissions.admit(phone.id);
        let link = a.core.clone().linked(&admission);
        long_ago(&a, phone.id);
        assert_eq!(row(), (true, Some(1)));
        if by_the_switch {
            a.switch_phones_off().unwrap().unwrap();
        } else {
            a.core.leave();
        }
        assert_eq!(row(), (false, None), "by the switch: {by_the_switch}");
        drop(link);
        let (connected, last) = row();
        assert!(!connected && last > Some(1), "{last:?}");
    }
    a.stop().await;
}

/// ADR-0600 decision 3: a phone's too, and only when its last link goes. One that was removed takes nothing to an entry made since.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_end_of_the_last_link_is_a_phones_last_time() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let phone = TrustedPhone {
        id: PeerId::from_bytes([0x91; 32]),
        name: "Galaxy S24".to_string(),
    };
    a.add_phone(phone.clone()).unwrap();
    let admissions = &a.core.phones.admissions;
    let (first, second) = (admissions.admit(phone.id), admissions.admit(phone.id));
    let (one, other) = (
        a.core.clone().linked(&first),
        a.core.clone().linked(&second),
    );
    long_ago(&a, phone.id);
    drop(one);
    assert_eq!(last_linked(&a, &phone.id), Some(1), "one is left");
    drop(other);
    assert_ne!(last_linked(&a, &phone.id), Some(1));

    let third = admissions.admit(phone.id);
    let link = a.core.clone().linked(&third);
    a.remove_phone(&phone.id).unwrap();
    a.add_phone(phone.clone()).unwrap();
    drop(link);
    assert_eq!(last_linked(&a, &phone.id), None, "the new entry's");
    a.stop().await;
}

/// ADR-0464 decision 4: a link-up notes its time and the other PC's direct addresses in the addresses file; both are there after a restart, the time
///   as the stop left it (ADR-0600 decision 3).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_up_notes_the_time_and_the_direct_addresses_in_the_addresses_file() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, b, b_id) = linked_pair(&da, &db).await;
    let row = wait_until(&a, "last connected", PATIENCE, |s| {
        s.peers
            .iter()
            .any(|p| p.peer.id == b_id && p.last_connected_ms.is_some())
    })
    .await;
    let at = row
        .peers
        .iter()
        .find(|p| p.peer.id == b_id)
        .unwrap()
        .last_connected_ms;
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while lock(&a.core.addrs).addrs(&b_id).is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "no direct address noted"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let noted = lock(&a.core.addrs).addrs(&b_id).to_vec();
    assert!(
        noted.iter().all(|addr| addr.ip().is_loopback()),
        "{noted:?}"
    );
    let path = addrs_file(&da);
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while !std::fs::read_to_string(&path).is_ok_and(|text| text.contains(&noted[0].to_string())) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the file was not written"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    a.stop().await;
    let stopped = last_linked(&a, &b_id);
    assert!(stopped >= at, "the stop ended the link");
    b.stop().await;
    drop(a);
    let again = start(da.path()).await;
    let row = again.snapshot();
    let kept = row.peers.iter().find(|p| p.peer.id == b_id).unwrap();
    assert_eq!(kept.last_connected_ms, stopped, "kept across a restart");
    assert_eq!(lock(&again.core.addrs).addrs(&b_id), noted);
    again.stop().await;
}

fn path_of(snapshot: &PeerSnapshot, id: &PeerId) -> Option<LinkPath> {
    snapshot
        .peers
        .iter()
        .find(|p| p.peer.id == *id)
        .and_then(|p| p.path)
}

/// Waits for `id`'s path on the change signal alone — no look without a ring, so a change that does not ring never comes.
async fn path_by_signal(
    link: &PeerLink,
    changes: &mut watch::Receiver<u64>,
    id: &PeerId,
    path: Option<LinkPath>,
) {
    let seen = tokio::time::timeout(PATIENCE, async {
        loop {
            changes.changed().await.unwrap();
            if path_of(&link.snapshot(), id) == path {
                return;
            }
        }
    })
    .await;
    assert!(
        seen.is_ok(),
        "no ring for {path:?}: {:?}",
        path_of(&link.snapshot(), id)
    );
}

/// ADR-0549 · R36: a linked PC's row says how the link runs and at which address, follows it from a relay to a direct path by ringing
///   the change signal, and says nothing once the link is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_linked_pcs_row_follows_the_path_its_link_runs_on() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, a_addr, b, _) = linked_pair(&da, &db).await;
    let direct = LinkPath::Direct(a_addr);
    wait_until(&b, "the real path", PATIENCE, |s| {
        path_of(s, &a_id) == Some(direct)
    })
    .await;

    let mut changes = b.changes();
    changes.borrow_and_update();
    for path in [LinkPath::Relay, direct] {
        b.core.tx.send(Msg::FakePath(a_id, path)).unwrap();
        path_by_signal(&b, &mut changes, &a_id, Some(path)).await;
    }

    a.stop().await;
    let gone = wait_until(&b, "offline", PATIENCE, |s| {
        online_of(s, &a_id) != Some(Online::Online)
    })
    .await;
    assert_eq!(path_of(&gone, &a_id), None, "not linked, no path");
    b.stop().await;
    assert!(lock(&b.core.paths).is_empty());
}

/// A link can come up before the actor subscribes to the paths (the endpoint takes connections from its bind on): its path is there once
///   the endpoint is up, without waiting for the next change.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_path_from_before_the_subscription_is_read_when_the_endpoint_comes_up() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let node = PeerId::from_bytes([90; 32]);
    *lock(&a.core.early_path) = Some((node, LinkPath::Relay));
    a.set_network(quiet(free_port())).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    assert_eq!(lock(&a.core.paths).get(&node), Some(&LinkPath::Relay));
    a.stop().await;
}

/// A fresh folder starts without an identity; the first need makes one (the `peer.*` commands call it on their first use).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_pc_has_no_identity_until_it_is_first_needed() {
    let dir = TempDir::new();
    let link = start(dir.path()).await;
    assert_eq!(link.snapshot().status, PeerStatus::NoIdentityYet);
    assert_eq!(link.snapshot().id, None);
    let id = link.ensure_identity().unwrap();
    assert_eq!(link.snapshot().id, Some(id));
    assert_eq!(link.snapshot().status, PeerStatus::Ready);
    link.stop().await;
}

/// After `stop` every trust operation is refused and leaves the files alone — a late dialog answer cannot change a stopping daemon.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn trust_operations_are_refused_after_stop() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    a.stop().await;
    let list_before = std::fs::read(dir.list_file()).unwrap();
    let stopping = Err(PeerError::NotRunning(NotRunning::Stopping));
    assert_eq!(a.add(bystander(7)).map(|_| ()), stopping);
    assert_eq!(a.remove(&PeerId::from_bytes([7; 32])).map(|_| ()), stopping);
    assert_eq!(a.regenerate().map(|_| ()), stopping);
    assert_eq!(a.set_network(quiet(free_port())), stopping);
    let link = a.clone();
    assert_eq!(
        tokio::task::spawn_blocking(move || link.redial(&PeerId::from_bytes([7; 32])).map(|_| ()))
            .await
            .unwrap(),
        stopping
    );
    assert_eq!(
        std::fs::read(dir.list_file()).unwrap(),
        list_before,
        "the file is untouched"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_pcs_exchange_hellos_and_link_once() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, _, b, b_id) = linked_pair(&da, &db).await;
    assert_eq!(live_links(&a, &b_id), 1);
    assert_eq!(live_links(&b, &a_id), 1);
    let row =
        |s: &PeerSnapshot, id: &PeerId| s.peers.iter().find(|p| p.peer.id == *id).cloned().unwrap();
    assert_eq!(row(&a.snapshot(), &b_id).warning, None);
    assert_eq!(row(&b.snapshot(), &a_id).warning, None);
    a.stop().await;
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlisted_pc_is_refused_shows_as_a_knock_and_a_later_add_re_arms_it() {
    let (da, dc) = (TempDir::new(), TempDir::new());
    let (a, a_id, a_addr) = pc(&da).await;
    let (c, c_id, _) = pc(&dc).await;
    a.add(bystander(91)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;

    c.add(entry(a_id, "ay", Some(a_addr))).unwrap();
    wait_until(&c, "refused as not paired", PATIENCE, |s| {
        online_of(s, &a_id) == Some(Online::Refused)
    })
    .await;
    let knocked = wait_until(&a, "the knock recorded", PATIENCE, |s| {
        s.knocks.iter().any(|k| k.id == c_id)
    })
    .await;
    assert!(knocked.peers.iter().all(|p| p.peer.id != c_id));
    assert_eq!(live_links(&a, &c_id), 0);

    // A lists C (without an address, so only C can dial); C's own add re-arms its refused dialing handle.
    a.add(entry(c_id, "cee", None)).unwrap();
    assert!(
        a.snapshot().knocks.iter().all(|k| k.id != c_id),
        "an added PC leaves the knock list"
    );
    c.add(bystander(92)).unwrap();
    wait_online(&c, &a_id).await;
    wait_online(&a, &c_id).await;
    a.stop().await;
    c.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_pc_mid_link_cuts_it_within_a_second_and_refuses_it_after() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, _, b, b_id) = linked_pair(&da, &db).await;
    let removal = a.remove(&b_id).unwrap();
    assert!(removal.saved.is_ok());
    assert!(a.snapshot().peers.iter().all(|p| p.peer.id != b_id));
    // The second runs from the removal's return: the removal asks for the cut before it saves the list, and the disk's time is not the
    //   cut's.
    wait_until(&b, "the link cut", Duration::from_secs(1), |s| {
        online_of(s, &a_id) != Some(Online::Online)
    })
    .await;
    assert_eq!(live_links(&a, &b_id), 0);
    // B redials and is refused at the gate.
    wait_until(&b, "refused", PATIENCE, |s| {
        online_of(s, &a_id) == Some(Online::Refused)
    })
    .await;
    a.stop().await;
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn when_both_pcs_dial_exactly_one_link_survives() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, a_addr) = pc(&da).await;
    let (b, b_id, b_addr) = pc(&db).await;
    // Each lists the other without an address, so neither dial can land (and neither is refused as not paired) ...
    a.add(entry(b_id, "bee", None)).unwrap();
    b.add(entry(a_id, "ay", None)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    wait_until(&b, "endpoint up", PATIENCE, is_up).await;
    // ... then both addresses at once: each waiting handle dials now (or at its next attempt, a couple of seconds on). Whichever link
    //   lands first closes the other side's handle if it is between attempts, so the two dials need not meet (see below).
    a.edit(
        &b_id,
        PeerEdit {
            name: None,
            address: Some(Some(b_addr)),
        },
    )
    .unwrap();
    b.edit(
        &a_id,
        PeerEdit {
            name: None,
            address: Some(Some(a_addr)),
        },
    )
    .unwrap();
    wait_online(&a, &b_id).await;
    wait_online(&b, &a_id).await;
    // Settled: one link on each side, still online after another dial would have come and gone.
    let settled = |link: &PeerLink, id: PeerId| {
        let link = link.clone();
        async move {
            let deadline = tokio::time::Instant::now() + PATIENCE;
            while live_links(&link, &id) != 1 {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "links never settled to one"
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    settled(&a, b_id).await;
    settled(&b, a_id).await;
    // Past the together window and another dial attempt: still one link on each side, and both sides kept the same connection (one
    //   holds it as dialed, the other as accepted). Which one wins when both land together is pinned by the book's own test
    //   (`both_pcs_keep_the_same_link_when_they_dial_together`) — here a dial that is between attempts when the other side's link comes
    //   is closed first, so two dials landing together cannot be forced.
    tokio::time::sleep(BACKOFF_BASE * 3).await;
    assert_eq!(live_links(&a, &b_id), 1);
    assert_eq!(live_links(&b, &a_id), 1);
    let a_dir = lock(&a.core.book).chosen_dir(&b_id);
    let b_dir = lock(&b.core.book).chosen_dir(&a_id);
    assert!(
        matches!(
            (a_dir, b_dir),
            (Some(Dir::Dialed), Some(Dir::Accepted)) | (Some(Dir::Accepted), Some(Dir::Dialed))
        ),
        "{a_dir:?} / {b_dir:?}"
    );
    assert_eq!(online_of(&a.snapshot(), &b_id), Some(Online::Online));
    assert_eq!(online_of(&b.snapshot(), &a_id), Some(Online::Online));
    a.stop().await;
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_graceful_stop_closes_the_links_and_a_lost_link_reconnects() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, _, b, _) = linked_pair(&da, &db).await;
    a.stop().await;
    assert_eq!(a.snapshot().endpoint, EndpointView::Off);
    // Well inside QUIC's 30 s idle-out: the close itself told B.
    wait_until(&b, "B sees A gone", Duration::from_secs(5), |s| {
        online_of(s, &a_id) == Some(Online::Offline)
    })
    .await;
    drop(a);
    // A runs again on the same folder and port; B's dialing handle finds it.
    let a2 = start(da.path()).await;
    wait_until(&a2, "endpoint up again", PATIENCE, is_up).await;
    wait_online(&b, &a_id).await;
    a2.stop().await;
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_running_copy_of_one_identity_is_refused_and_both_sides_warn() {
    let (da, db1, db2) = (TempDir::new(), TempDir::new(), TempDir::new());
    let (a, a_id, _, b1, b_id) = linked_pair(&da, &db1).await;
    // A copy of B's folder (same key, same list), run under its own identity lock (as on a cloned machine).
    std::fs::copy(db1.key_file(), db2.key_file()).unwrap();
    std::fs::copy(db1.list_file(), db2.list_file()).unwrap();
    let b2 = start(db2.path()).await;
    assert_eq!(b2.snapshot().id, Some(b_id));
    b2.set_network(quiet(free_port())).unwrap();

    let warned = wait_until(&a, "A detects the duplicate", PATIENCE, |s| {
        s.peers.iter().any(|p| {
            p.peer.id == b_id
                && p.warning
                    .is_some_and(|w| w.kind == DuplicateKind::Duplicate)
        })
    })
    .await;
    assert_eq!(
        online_of(&warned, &b_id),
        Some(Online::Online),
        "the older link is kept"
    );
    wait_until(&b2, "the copy is refused as a duplicate", PATIENCE, |s| {
        online_of(s, &a_id) == Some(Online::DuplicateIdentity)
    })
    .await;
    wait_until(&b1, "the original is told", PATIENCE, |s| {
        s.peers.iter().any(|p| {
            p.peer.id == a_id
                && p.warning
                    == Some(Warning {
                        kind: DuplicateKind::Duplicate,
                        reported: true,
                    })
        })
    })
    .await;
    assert_eq!(online_of(&b1.snapshot(), &a_id), Some(Online::Online));
    assert_eq!(live_links(&a, &b_id), 1);

    // A's endpoint restarts (new network settings): the warning stays and the copy's run is still refused.
    let before = bring_ups(&a);
    let network = a.snapshot().network.unwrap();
    a.set_network(NetworkSettings {
        relay_on: true,
        relay: Helper::Url(LOCAL_RELAY.to_string()),
        ..network
    })
    .unwrap();
    wait_restarted(&a, before).await;
    wait_online(&b1, &a_id).await;
    wait_online(&a, &b_id).await;
    let row = a
        .snapshot()
        .peers
        .into_iter()
        .find(|p| p.peer.id == b_id)
        .unwrap();
    assert_eq!(row.warning.map(|w| w.kind), Some(DuplicateKind::Duplicate));
    assert_eq!(
        lock(&a.core.book).admit(&b_id, b2.core.instance, std::time::Instant::now()),
        Err(DuplicateKind::Duplicate)
    );
    a.stop().await;
    b1.stop().await;
    b2.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_onto_a_port_still_held_retries_quickly_without_showing_an_error() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, b, b_id) = linked_pair(&da, &db).await;
    let before = bring_ups(&a);
    // Another socket holds the new port for a moment, as a closing endpoint can.
    let port = free_port();
    let held = UdpSocket::bind(("127.0.0.1", port)).unwrap();
    a.set_network(quiet(port)).unwrap();
    let watched = tokio::time::Instant::now() + Duration::from_secs(1);
    while tokio::time::Instant::now() < watched {
        let snapshot = a.snapshot();
        assert!(
            !matches!(snapshot.endpoint, EndpointView::Error(_)),
            "an error shown during the quick retries: {snapshot:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        bring_ups(&a),
        before,
        "the held port kept the endpoint down"
    );
    drop(held);
    // Within the quick retries (about 3 s), far under the 60 s bind retry.
    let up = wait_until(
        &a,
        "endpoint up on the freed port",
        Duration::from_secs(4),
        |s| is_up(s) && s.network.as_ref().is_some_and(|n| n.port == Some(port)),
    )
    .await;
    let EndpointView::Up { addrs } = up.endpoint else {
        unreachable!()
    };
    assert!(addrs.iter().any(|a| a.port() == port), "{addrs:?}");
    assert!(bring_ups(&a) > before);
    assert_eq!(live_links(&a, &b_id), 0, "B dials the old port");
    a.stop().await;
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_past_its_deadline_still_cuts_the_links_and_closes_the_endpoint() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, a_addr, b, _) = linked_pair(&da, &db).await;
    // The runtime is stuck — it will not handle the stop.
    let (release, stall) = oneshot::channel();
    assert!(a.core.tx.send(Msg::Stall(stall)).is_ok());
    let started = Instant::now();
    a.stop().await;
    assert!(
        started.elapsed() >= STOP_DEADLINE,
        "it was cut, not stopped gracefully"
    );
    assert_eq!(a.snapshot().endpoint, EndpointView::Off);
    // Cut, not left open: B sees the link go, and A's port is free again (the endpoint closed).
    wait_until(&b, "B sees A gone", Duration::from_secs(5), |s| {
        online_of(s, &a_id) != Some(Online::Online)
    })
    .await;
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while UdpSocket::bind(a_addr).is_err() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "A's port was never freed"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(release);
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dialing_handle_between_attempts_is_closed_when_the_other_pc_links_first() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, a_addr) = pc(&da).await;
    let (b, b_id, _) = pc(&db).await;
    // A has no address for B: its dialing handle fails at once and waits out its backoff (about 2 s) — B dials only once it does.
    a.add(entry(b_id, "bee", None)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        let (answer, state) = oneshot::channel();
        assert!(a.core.tx.send(Msg::DialState(b_id, answer)).is_ok());
        let state = tokio::time::timeout_at(deadline, state)
            .await
            .expect("the runtime did not answer")
            .unwrap();
        if state == Some(PeerState::Backoff) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "A's dialing handle never backed off"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    b.add(entry(a_id, "ay", Some(a_addr))).unwrap();
    wait_online(&a, &b_id).await;
    // Closed as soon as B's link came — not left to connect later and churn.
    assert_eq!(lock(&a.core.book).dial_of(&b_id), None);
    a.stop().await;
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn identity_states_that_keep_the_feature_off_keep_the_endpoint_down() {
    let dir = TempDir::new();
    let locks = Locks::default();
    let transient = Arc::new(AtomicBool::new(false));
    let first = start_with(dir.path(), &locks, &transient).await;
    first.set_network(quiet(free_port())).unwrap();
    first.add(bystander(95)).unwrap();
    wait_until(&first, "endpoint up", PATIENCE, is_up).await;

    // A second copy of this identity on this machine and account: refused locally, endpoint never up.
    let second = start_with(dir.path(), &locks, &transient).await;
    reconciled(&second).await;
    let snapshot = second.snapshot();
    assert_eq!(snapshot.status, PeerStatus::IdentityInUse);
    assert_eq!(snapshot.endpoint, EndpointView::Off);
    second.stop().await;
    drop(second);
    first.stop().await;
    drop(first);
    wait_until_unlocked(&locks).await;

    // The key cannot be read for now: off, retried, and back up with the same ID once it reads.
    transient.store(true, Ordering::Release);
    let retrying = start_with(dir.path(), &locks, &transient).await;
    reconciled(&retrying).await;
    assert!(matches!(
        retrying.snapshot().status,
        PeerStatus::KeyTransient(_)
    ));
    assert_eq!(retrying.snapshot().endpoint, EndpointView::Off);
    transient.store(false, Ordering::Release);
    let back = wait_until(&retrying, "recovered by the retry", PATIENCE, is_up).await;
    assert_eq!(back.status, PeerStatus::Ready);
    retrying.stop().await;
    drop(retrying);
    wait_until_unlocked(&locks).await;

    // The list was changed outside Engram: off until a human accepts it.
    let text = std::fs::read_to_string(dir.list_file()).unwrap();
    std::fs::write(dir.list_file(), text.replace("bystander95", "bystander96")).unwrap();
    let changed = start_with(dir.path(), &locks, &transient).await;
    reconciled(&changed).await;
    assert_eq!(changed.snapshot().status, PeerStatus::ListChangedOutside);
    assert_eq!(
        changed.snapshot().peers.len(),
        1,
        "the list still names a PC"
    );
    assert_eq!(changed.snapshot().endpoint, EndpointView::Off);
    accept_as_shown(&changed).unwrap();
    wait_until(&changed, "up once accepted", PATIENCE, is_up).await;
    changed.stop().await;
    drop(changed);
    wait_until_unlocked(&locks).await;

    // An unreadable key: off.
    std::fs::write(dir.key_file(), b"garbage").unwrap();
    let unreadable = start_with(dir.path(), &locks, &transient).await;
    reconciled(&unreadable).await;
    assert!(matches!(
        unreadable.snapshot().status,
        PeerStatus::KeyUnreadable(_)
    ));
    assert_eq!(unreadable.snapshot().endpoint, EndpointView::Off);
    unreadable.stop().await;
}

pub(crate) fn bring_ups(link: &PeerLink) -> u64 {
    link.core
        .bring_ups
        .load(std::sync::atomic::Ordering::Acquire)
}

/// Waits until the endpoint was brought up again after `before` — a restart judged after it happened, not on the old endpoint. The new
///   one's `Up` follows the count at once; wait for it to read the snapshot's endpoint.
pub(crate) async fn wait_restarted(link: &PeerLink, before: u64) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while bring_ups(link) <= before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the endpoint never restarted"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits until the runtime has looked at the state once — a fresh link changes nothing before its actor's first reconcile.
async fn reconciled(link: &PeerLink) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while *link.changes().borrow() == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the runtime never reconciled"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The identity lock goes when the last holder of the stopped link's state lets go (its tasks end shortly after the stop).
async fn wait_until_unlocked(locks: &Locks) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while !locks.lock().unwrap().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the identity lock was never released"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Re-signs the stopped PC's list with the relay URL `ADAPTER_REFUSES` and `relay_on` — as a list saved before a stricter adapter
///   would be.
fn store_refused_relay(dir: &TempDir, relay_on: bool) {
    let secret = {
        let blob = std::fs::read(dir.key_file()).unwrap();
        Secret::from_bytes(<[u8; 32]>::try_from(&blob[1..]).unwrap())
    };
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.list_file()).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_str(doc["body"].as_str().unwrap()).unwrap();
    body["network"]["relay"] = serde_json::Value::from(ADAPTER_REFUSES);
    body["network"]["relay_on"] = serde_json::Value::from(relay_on);
    let body = serde_json::to_string(&body).unwrap();
    let tag = mac::sign(&secret, &body).unwrap();
    doc["body"] = serde_json::Value::from(body);
    doc["mac"] = serde_json::Value::from(engram_dashboard_base::text::hex_lower(&tag));
    std::fs::write(dir.list_file(), serde_json::to_string(&doc).unwrap()).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_helper_url_the_adapter_refuses_is_an_endpoint_error_never_a_fallback() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    a.add(bystander(97)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    a.stop().await;
    drop(a);
    store_refused_relay(&dir, true);

    let a = start(dir.path()).await;
    let failed = wait_until(&a, "endpoint error", PATIENCE, |s| {
        matches!(
            s.endpoint,
            EndpointView::Error(EndpointError::HelperRefused(_))
        )
    })
    .await;
    assert_eq!(failed.status, PeerStatus::Ready);
    assert_eq!(
        online_of(&failed, &PeerId::from_bytes([97; 32])),
        Some(Online::EndpointError)
    );
    // A change of the port alone keeps the refused URL — refused too.
    let network = a.snapshot().network.unwrap();
    let port_only = NetworkSettings {
        port: Some(free_port()),
        ..network.clone()
    };
    assert!(matches!(
        a.set_network(port_only),
        Err(PeerError::Invalid(_))
    ));
    assert_eq!(a.snapshot().network, Some(network.clone()));
    // Settings that pass bring it up.
    a.set_network(NetworkSettings {
        relay_on: false,
        relay: Helper::Default,
        ..network
    })
    .unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    a.stop().await;
}

/// ADR-0586 d4: a fixed port another socket holds is named; the reason is the OS's own, not read from the text.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fixed_port_another_program_holds_is_named() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let port = free_port();
    let held = UdpSocket::bind(("127.0.0.1", port)).unwrap();
    a.set_network(quiet(port)).unwrap();
    let failed = wait_until(&a, "endpoint error", PATIENCE, |s| {
        matches!(s.endpoint, EndpointView::Error(_))
    })
    .await;
    let EndpointView::Error(EndpointError::Bind(failure)) = failed.endpoint else {
        panic!("{:?}", failed.endpoint);
    };
    assert_eq!(failure.port_in_use, Some(port), "{failure:?}");
    drop(held);
    a.stop().await;
}

#[test]
fn only_a_held_port_of_external_direct_is_named() {
    let held = LinkError {
        address_in_use: true,
        ..LinkError::new("bind")
    };
    assert_eq!(BindFailure::of(&held, 47120).port_in_use, Some(47120));
    assert_eq!(BindFailure::of(&held, 0).port_in_use, None);
    let other = LinkError::new("address already in use");
    assert_eq!(BindFailure::of(&other, 47120).port_in_use, None);
}

/// T-301: a listed PC is dialed when it is first heard, so the same network never reported it; taken off the list it is among the PCs nearby at once,
///   without another announcement — and leaves it when its record expires.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pc_first_heard_while_listed_is_nearby_once_it_is_removed() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    let lan = adapter::PretendLan::default();
    *lock(&a.core.pretend_lan) = Some(lan.clone());
    a.set_network(NetworkSettings {
        lan: true,
        ..quiet(free_port())
    })
    .unwrap();
    let laptop = PeerId::from_bytes(adapter::public_key(&[0x61; 32]));
    let key = *laptop.as_bytes();
    a.add(entry(laptop, "laptop", None)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let at = [SocketAddr::from(([192, 168, 1, 8], 47120))];
    lan.dialed(&key);
    lan.heard(&key, "laptop", &at);
    lan.resolves_ended(&key);
    // A PC heard after it that nobody dials: once it is there, so would the first be.
    let other = adapter::public_key(&[0x62; 32]);
    lan.heard(&other, "other", &at);
    wait_until(&a, "the other PC is nearby", PATIENCE, |s| {
        s.nearby.len() == 1
    })
    .await;
    assert_eq!(
        lock(&a.core.nearby).list(|_| false).len(),
        1,
        "no row for it"
    );

    a.remove(&laptop).unwrap();
    let nearby = |s: &PeerSnapshot| s.nearby.iter().find(|pc| pc.id == laptop).cloned();
    let shown = wait_until(&a, "the removed PC is nearby", PATIENCE, |s| {
        nearby(s).is_some()
    })
    .await;
    let row = nearby(&shown).unwrap();
    assert_eq!(
        (row.name.as_deref(), &row.addrs[..]),
        (Some("laptop"), &at[..])
    );
    lan.expired(&key);
    wait_until(&a, "it left", PATIENCE, |s| nearby(s).is_none()).await;
    a.stop().await;
}

/// A stored relay URL the adapter refuses, kept while relay is off, blocks no change that leaves relay off — the switch going off
///   included, with the endpoint running — and turning relay on with it while the switch is on is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_url_kept_while_its_method_is_off_blocks_no_change_that_leaves_it_off() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    a.stop().await;
    drop(a);
    store_refused_relay(&dir, false);

    let a = start(dir.path()).await;
    wait_until(&a, "endpoint up with the refused URL kept", PATIENCE, is_up).await;
    let kept = a.snapshot().network.unwrap();
    assert!(
        matches!(
            a.patch_network(&NetworkPatch {
                relay_on: Some(true),
                ..NetworkPatch::default()
            }),
            Err(PeerError::Invalid(_))
        ),
        "turning relay on with that URL"
    );
    assert_eq!(a.snapshot().network, Some(kept), "nothing written");
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .expect("switching off is not refused for a URL that stays off");
    wait_until(&a, "endpoint down", PATIENCE, |s| {
        s.endpoint == EndpointView::Off
    })
    .await;
    a.stop().await;
}

/// A stored relay URL the adapter refuses, with relay on (the endpoint in error), does not block the switch going off — relay stays on
///   — and turning the switch back on with it is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_url_whose_method_stays_on_does_not_block_the_switch_going_off() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    a.stop().await;
    drop(a);
    store_refused_relay(&dir, true);

    let a = start(dir.path()).await;
    wait_until(&a, "endpoint error", PATIENCE, |s| {
        matches!(
            s.endpoint,
            EndpointView::Error(EndpointError::HelperRefused(_))
        )
    })
    .await;
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .expect("switching off is not refused for a URL the endpoint stops using");
    wait_until(&a, "endpoint off", PATIENCE, |s| {
        s.endpoint == EndpointView::Off
    })
    .await;
    let off = a.snapshot().network.unwrap();
    assert!(off.relay_on, "the method flag is kept");
    assert!(
        matches!(
            a.patch_network(&NetworkPatch {
                enabled: Some(true),
                ..NetworkPatch::default()
            }),
            Err(PeerError::Invalid(_))
        ),
        "turning the switch on with that URL"
    );
    assert_eq!(a.snapshot().network, Some(off), "nothing written");
    a.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_start_clears_temp_files_a_crashed_write_left() {
    let dir = TempDir::new();
    let leftover = dir.path().join(format!(
        "peers.{ACCOUNT}.{MACHINE}.json.tmp{}.9",
        std::process::id()
    ));
    std::fs::write(&leftover, b"half").unwrap();
    let unrelated = dir.path().join("notes.txt.tmp1.1");
    std::fs::write(&unrelated, b"keep").unwrap();
    let a = start(dir.path()).await;
    assert!(!leftover.exists());
    assert!(unrelated.exists(), "other names are left alone");
    a.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_frame_is_checked_against_the_list_and_stray_answers_are_dropped() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let listed = PeerId::from_bytes([98; 32]);
    let stranger = PeerId::from_bytes([99; 32]);
    a.add(bystander(98)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    // `add` updates the trusted list at once but the actor puts the PC in its link book later (`Msg::Changed` → reconcile);
    //   the endpoint can already be up, so wait for the book, or `link_up` below answers "not paired" and sends no probe.
    wait_until(&a, "the listed PC tracked", PATIENCE, |_| {
        lock(&a.core.book).nodes().any(|n| *n == listed)
    })
    .await;
    let core = &a.core;
    let probe = || PeerMsg::Probe { nonce: 5 };

    assert_eq!(
        route(core, &listed, 1000, probe()),
        Routed::Reply(PeerMsg::ProbeAck { nonce: 5 })
    );
    assert_eq!(route(core, &stranger, 1000, probe()), Routed::NotTrusted);
    // A ProbeAck nobody asked for stays out of the actor's queue; one for the probe open on that link goes through.
    assert_eq!(
        route(core, &listed, 1000, PeerMsg::ProbeAck { nonce: 5 }),
        Routed::Drop
    );
    let nonce = {
        let mut book = lock(&core.book);
        let now = std::time::Instant::now();
        book.link_up(
            listed,
            1000,
            Dir::Accepted,
            Instance::from_u128(1),
            false,
            now,
        );
        let asked = book.link_up(
            listed,
            1001,
            Dir::Accepted,
            Instance::from_u128(2),
            false,
            now,
        );
        asked
            .iter()
            .find_map(|a| match a {
                Action::Send {
                    msg: PeerMsg::Probe { nonce },
                    ..
                } => Some(*nonce),
                _ => None,
            })
            .unwrap()
    };
    // While the probe is open: a wrong nonce, or the right one on the other link, is dropped; the first right answer goes through,
    //   and repeats of it are dropped (one answer per probe reaches the actor).
    assert_eq!(
        route(
            core,
            &listed,
            1000,
            PeerMsg::ProbeAck {
                nonce: nonce.wrapping_add(1)
            }
        ),
        Routed::Drop
    );
    assert_eq!(
        route(core, &listed, 1001, PeerMsg::ProbeAck { nonce }),
        Routed::Drop
    );
    assert_eq!(
        route(core, &listed, 1000, PeerMsg::ProbeAck { nonce }),
        Routed::Forward(LinkEvent::ProbeAck(nonce))
    );
    for _ in 0..3 {
        assert_eq!(
            route(core, &listed, 1000, PeerMsg::ProbeAck { nonce }),
            Routed::Drop
        );
    }
    // A Duplicate warning is taken once; repeats change nothing.
    let duplicate = || PeerMsg::Duplicate {
        kind: DuplicateKind::Duplicate,
    };
    assert_eq!(route(core, &listed, 1000, duplicate()), Routed::Drop);
    assert_eq!(
        lock(&core.book).warning(&listed),
        Some(Warning {
            kind: DuplicateKind::Duplicate,
            reported: true
        })
    );
    assert!(!lock(&core.book).duplicate_reported(&listed, DuplicateKind::Duplicate));
    // Revoked: the very next frame from it is refused.
    core.revoke(&listed);
    assert_eq!(route(core, &listed, 1000, probe()), Routed::NotTrusted);
    a.stop().await;
}

/// A switch-off that lands while a restart's teardown flushes is honoured: nothing is bound from the settings read before the flush.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switch_off_during_a_restart_flush_binds_nothing() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let before = bring_ups(&a);
    let (reached_tx, reached) = oneshot::channel();
    let (release, release_rx) = oneshot::channel();
    *lock(&a.core.teardown_hold) = Some((reached_tx, release_rx));
    // A port change restarts the endpoint; its teardown is held …
    a.patch_network(&NetworkPatch {
        port: Some(Some(free_port())),
        ..NetworkPatch::default()
    })
    .unwrap();
    reached.await.unwrap();
    // … while the switch goes off.
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    release.send(()).unwrap();
    settled(&a).await;
    assert_eq!(
        bring_ups(&a),
        before,
        "no endpoint was bound after the switch went off"
    );
    assert_eq!(a.snapshot().endpoint, EndpointView::Off);
    a.stop().await;
}

/// A switch-off saved while an endpoint start is in its bind is honoured once the bind ends: that endpoint is closed unused — no accept
///   task, no dialing, never `Up`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switch_off_during_a_start_s_bind_starts_nothing() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let before = bring_ups(&a);
    let (reached_tx, reached) = oneshot::channel();
    let (release, release_rx) = oneshot::channel();
    *lock(&a.core.bind_hold) = Some((reached_tx, release_rx));
    // A port change restarts the endpoint; the new one's start is held once it bound …
    a.patch_network(&NetworkPatch {
        port: Some(Some(free_port())),
        ..NetworkPatch::default()
    })
    .unwrap();
    tokio::time::timeout(PATIENCE, reached)
        .await
        .expect("the start reached its bind")
        .unwrap();
    // … while the switch goes off.
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    release.send(()).unwrap();
    settled(&a).await;
    // Counted once the accept task and the dialing are installed, right before `Up` — none of them ran.
    assert_eq!(
        bring_ups(&a),
        before,
        "no endpoint was started after the switch went off"
    );
    assert_eq!(a.snapshot().endpoint, EndpointView::Off);
    a.stop().await;
}

/// A change saved while a start's bind fails wins over the failure: no bind error is shown for the settings no longer wanted — a first
///   start has no quick retries left, so it would be — and the start for the new ones follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bind_failure_of_settings_changed_meanwhile_shows_no_error_and_the_new_ones_start() {
    let dir = TempDir::new();
    let a = start(dir.path()).await;
    // Another socket holds the port of the first start, so its bind fails …
    let port = free_port();
    let held = UdpSocket::bind(("127.0.0.1", port)).unwrap();
    let (failed_tx, failed) = oneshot::channel();
    let (release_failure, failure_rx) = oneshot::channel();
    *lock(&a.core.bind_error_hold) = Some((failed_tx, failure_rx));
    a.set_network(quiet(port)).unwrap();
    tokio::time::timeout(PATIENCE, failed)
        .await
        .expect("the start's bind failed")
        .unwrap();
    // … and the port changes before the failure is judged.
    let moved = free_port();
    a.set_network(quiet(moved)).unwrap();
    // The start for the new port is held once it bound — the failure was judged by then.
    let (bound_tx, bound) = oneshot::channel();
    let (release_bound, bound_rx) = oneshot::channel();
    *lock(&a.core.bind_hold) = Some((bound_tx, bound_rx));
    release_failure.send(()).unwrap();
    tokio::time::timeout(PATIENCE, bound)
        .await
        .expect("the new port's start reached its bind")
        .unwrap();
    assert_eq!(
        a.snapshot().endpoint,
        EndpointView::Off,
        "no bind error shown for the settings no longer wanted"
    );
    release_bound.send(()).unwrap();
    wait_until(&a, "endpoint up on the new port", PATIENCE, |s| {
        matches!(&s.endpoint, EndpointView::Up { addrs } if addrs.iter().any(|x| x.port() == moved))
    })
    .await;
    drop(held);
    a.stop().await;
}

/// A port change saved while a start is held after its bind, the switch staying on: that endpoint is closed unused, and the
///   replacement's bind onto a port still held for a moment is retried quickly without showing an error, then comes up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_during_a_start_s_bind_retries_the_replacement_quickly_without_showing_an_error() {
    let dir = TempDir::new();
    let (a, clock, _) = knock_rows::manual_link(&dir, false).await;
    let (bound_tx, bound) = oneshot::channel();
    let (release_bound, bound_rx) = oneshot::channel();
    *lock(&a.core.bind_hold) = Some((bound_tx, bound_rx));
    a.set_network(quiet(free_port())).unwrap();
    tokio::time::timeout(PATIENCE, bound)
        .await
        .expect("the start reached its bind")
        .unwrap();
    // The port changes while that start is held; another socket holds the new port for a moment, as a closing endpoint can.
    let port = free_port();
    let held = UdpSocket::bind(("127.0.0.1", port)).unwrap();
    a.set_network(quiet(port)).unwrap();
    let (failed_tx, failed) = oneshot::channel();
    let (release_failure, failure_rx) = oneshot::channel();
    *lock(&a.core.bind_error_hold) = Some((failed_tx, failure_rx));
    release_bound.send(()).unwrap();
    tokio::time::timeout(PATIENCE, failed)
        .await
        .expect("the replacement's bind failed")
        .unwrap();
    assert_eq!(bring_ups(&a), 0, "the held start was closed unused");
    drop(held);
    release_failure.send(()).unwrap();
    // Checkpoint: the actor judged the failure — a quick retry, no error shown.
    settled(&a).await;
    assert_eq!(
        a.snapshot().endpoint,
        EndpointView::Off,
        "no error shown for the quick retry"
    );
    knock_rows::actor_sleeps_toward(&a, &clock, clock.now() + QUICK_BIND_RETRY).await;
    clock.advance(QUICK_BIND_RETRY);
    wait_until(&a, "endpoint up on the freed port", PATIENCE, |s| {
        matches!(&s.endpoint, EndpointView::Up { addrs } if addrs.iter().any(|x| x.port() == port))
    })
    .await;
    assert_eq!(bring_ups(&a), 1);
    a.stop().await;
}

/// The quick retries left after a restart stay when the bind fails for settings changed meanwhile: the bind for the settings wanted
///   now, failing once onto a port still held, is retried quickly without showing an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bind_failure_of_settings_changed_meanwhile_keeps_the_quick_retries_of_a_restart() {
    let dir = TempDir::new();
    let (a, clock, _) = knock_rows::manual_link(&dir, true).await;
    let before = bring_ups(&a);
    // A port change restarts the endpoint (quick retries armed); another socket holds the new port, so its bind fails …
    let first = free_port();
    let held_first = UdpSocket::bind(("127.0.0.1", first)).unwrap();
    let (first_failed_tx, first_failed) = oneshot::channel();
    let (release_first, first_rx) = oneshot::channel();
    *lock(&a.core.bind_error_hold) = Some((first_failed_tx, first_rx));
    a.set_network(quiet(first)).unwrap();
    tokio::time::timeout(PATIENCE, first_failed)
        .await
        .expect("the restart's bind failed")
        .unwrap();
    // … and the port changes again, to one also held for a moment, before the failure is judged.
    let port = free_port();
    let held = UdpSocket::bind(("127.0.0.1", port)).unwrap();
    a.set_network(quiet(port)).unwrap();
    let (failed_tx, failed) = oneshot::channel();
    let (release_failure, failure_rx) = oneshot::channel();
    *lock(&a.core.bind_error_hold) = Some((failed_tx, failure_rx));
    release_first.send(()).unwrap();
    tokio::time::timeout(PATIENCE, failed)
        .await
        .expect("the bind for the port wanted now failed")
        .unwrap();
    drop(held);
    release_failure.send(()).unwrap();
    // Checkpoint: the actor judged the failure — a quick retry, no error shown.
    settled(&a).await;
    assert_eq!(
        a.snapshot().endpoint,
        EndpointView::Off,
        "no error shown while quick retries are left"
    );
    knock_rows::actor_sleeps_toward(&a, &clock, clock.now() + QUICK_BIND_RETRY).await;
    clock.advance(QUICK_BIND_RETRY);
    wait_until(&a, "endpoint up on the freed port", PATIENCE, |s| {
        matches!(&s.endpoint, EndpointView::Up { addrs } if addrs.iter().any(|x| x.port() == port))
    })
    .await;
    assert_eq!(bring_ups(&a), before + 1);
    drop(held_first);
    a.stop().await;
}

/// An address check of a linked PC that is removed after the check read its addresses writes nothing back — not even until the
///   actor syncs the list (that sync drops it again); the removal took its entry.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_addresses_of_a_removed_pc_are_not_written_back() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, a_addr) = pc(&da).await;
    let (b, b_id, _) = pc(&db).await;
    let (reached_tx, reached) = oneshot::channel();
    let (release, release_rx) = oneshot::channel();
    *lock(&a.core.addr_note_hold) = Some((reached_tx, release_rx));
    a.add(entry(b_id, "bee", None)).unwrap();
    b.add(entry(a_id, "ay", Some(a_addr))).unwrap();
    // A's first check after the link came up has read B's addresses and is held before it notes them …
    let read = tokio::time::timeout(PATIENCE, reached)
        .await
        .expect("the address check ran")
        .unwrap();
    assert!(!read.is_empty(), "the check has addresses to note");
    // … while B is removed; the actor is held once the check is done, before it handles the removal's sync.
    let (held_tx, held) = oneshot::channel();
    let (go_on, go_on_rx) = oneshot::channel();
    a.core.tx.send(Msg::Hold(held_tx, go_on_rx)).unwrap();
    a.remove(&b_id).unwrap();
    assert!(
        lock(&a.core.addrs).addrs(&b_id).is_empty(),
        "the removal took the entry"
    );
    release.send(()).unwrap();
    held.await.unwrap();
    assert!(
        lock(&a.core.addrs).addrs(&b_id).is_empty(),
        "the check finishing late wrote nothing back"
    );
    go_on.send(()).unwrap();
    settled(&a).await;
    assert!(lock(&a.core.addrs).addrs(&b_id).is_empty());
    a.stop().await;
    b.stop().await;
}

/// Whatever the addresses book holds for a PC not listed when the endpoint goes down is dropped — an entry written while the
///   teardown runs stands in for one that got past the listed check.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_endpoint_going_down_drops_the_addresses_of_pcs_not_listed() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let listed = bystander(92);
    let stray = PeerId::from_bytes([67; 32]);
    let addr: SocketAddr = "192.168.0.7:5000".parse().unwrap();
    a.add(listed.clone()).unwrap();
    let (reached_tx, reached) = oneshot::channel();
    let (release, release_rx) = oneshot::channel();
    *lock(&a.core.teardown_hold) = Some((reached_tx, release_rx));
    // The switch going off tears the endpoint down — no restart, so no later sync of the listed PCs.
    a.patch_network(&NetworkPatch {
        enabled: Some(false),
        ..NetworkPatch::default()
    })
    .unwrap();
    reached.await.unwrap();
    {
        let mut book = lock(&a.core.addrs);
        assert!(book.note_addrs(stray, &[addr]));
        assert!(book.note_addrs(listed.id, &[addr]));
    }
    release.send(()).unwrap();
    settled(&a).await;
    assert_eq!(a.snapshot().endpoint, EndpointView::Off);
    assert!(lock(&a.core.addrs).addrs(&stray).is_empty());
    assert_eq!(
        lock(&a.core.addrs).addrs(&listed.id),
        [addr],
        "a listed PC keeps its own"
    );
    a.stop().await;
}

#[test]
fn the_lan_inbox_is_bounded_wakes_once_per_batch_and_keeps_to_one_endpoint() {
    let seen = |n: u8| LanEvent::Seen {
        key: [n; 32],
        name: None,
        addrs: Vec::new(),
    };
    let mut inbox = LanInbox::default();
    assert!(inbox.push(1, seen(0)), "the first event wakes the actor");
    assert!(!inbox.push(1, seen(1)), "one wake-up per batch");
    for n in 2..100u8 {
        inbox.push(1, seen(n));
    }
    let batch = inbox.take(1);
    assert_eq!(batch.len(), LAN_INBOX_CAP);
    assert_eq!(batch[0], seen(100 - LAN_INBOX_CAP as u8), "the oldest went");
    assert!(inbox.push(1, seen(1)), "empty again — the next one wakes");
    assert!(
        inbox.push(2, seen(3)),
        "a new endpoint starts over (the old one's events go)"
    );
    assert!(
        inbox.take(1).is_empty(),
        "a late wake-up of the old endpoint takes nothing"
    );
    assert_eq!(
        inbox.take(2),
        [seen(3)],
        "… and leaves the new endpoint's events"
    );
}

/// A redial the actor did not take in time answers busy and is never carried out afterwards; one taken in time gets its answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_redial_the_actor_did_not_take_in_time_is_busy_and_never_runs() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let listed = bystander(91);
    a.add(listed.clone()).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    // The actor is stuck, so the redial waits past its patience …
    let (release, stall) = oneshot::channel();
    a.core.tx.send(Msg::Stall(stall)).unwrap();
    let ask = Arc::new(RedialAsk::default());
    a.core
        .tx
        .send(Msg::Redial {
            node: listed.id,
            ask: RedialReply(ask.clone()),
        })
        .unwrap();
    let waited = tokio::task::block_in_place(|| ask.wait(Duration::from_millis(10)));
    assert_eq!(waited, Err(PeerError::Blocked(Blocked::Busy)));
    // … and the actor, free again, takes it after the caller gave up.
    release.send(()).unwrap();
    settled(&a).await;
    assert!(
        matches!(*lock(&ask.slot), RedialSlot::Abandoned),
        "the actor did not act for a caller that gave up"
    );
    let answered = tokio::task::block_in_place(|| a.redial(&listed.id));
    assert!(answered.is_ok(), "{answered:?}");
    a.stop().await;
}

// ── knock rows and the network ring (ADR-0506) ──

mod knock_rows {
    use std::collections::HashSet;

    use engram_dashboard_transport::testing::ManualClock;

    use super::*;
    use crate::link::peer::gate::{MAX_KNOCKS, NET_RING_MIN};
    use crate::link::peer::testing::start_test_link_on;

    /// A peer link on a hand-moved clock (the transport's `testing::ManualClock`) with its endpoint up (`up`) or never brought up, and
    ///   the actor settled — time stands still unless the test advances it, and every ring before this point is read.
    pub(super) async fn manual_link(
        dir: &TempDir,
        up: bool,
    ) -> (PeerLink, ManualClock, watch::Receiver<u64>) {
        let clock = ManualClock::new();
        let link = start_test_link_on(
            dir.path(),
            &Locks::default(),
            &Arc::default(),
            None,
            clock.handle(),
        )
        .await;
        if up {
            link.set_network(quiet(free_port())).unwrap();
            link.ensure_identity().unwrap();
            wait_until(&link, "endpoint up", PATIENCE, is_up).await;
        } else {
            // PCs may link — a knock makes no row otherwise — but with no method on nothing runs.
            link.set_network(NetworkSettings {
                enabled: true,
                ..NetworkSettings::default()
            })
            .unwrap();
        }
        settled(&link).await;
        let mut changes = link.changes();
        changes.borrow_and_update();
        (link, clock, changes)
    }

    async fn on_manual_clock(dir: &TempDir) -> (PeerLink, ManualClock, watch::Receiver<u64>) {
        manual_link(dir, true).await
    }

    /// Waits until the actor sleeps toward the armed trailing ring — an advance made before that sleep is registered would be lost
    ///   (`ManualClock::sleeper_due_in`).
    async fn trailing_ring_scheduled(link: &PeerLink, clock: &ManualClock) {
        let due = lock(&link.core.net_ring)
            .due()
            .expect("a trailing ring is armed");
        actor_sleeps_toward(link, clock, due).await;
    }

    /// Waits until the actor sleeps toward its deadline `due`. The actor's queue is drained first ([`settled`]), so no message in
    ///   hand (a `Msg::Wake`) can replace the sleeper once it is seen; no other sleeper on this clock shares the deadline (no PC is
    ///   listed). The real-time limit is a hang guard only.
    pub(super) async fn actor_sleeps_toward(link: &PeerLink, clock: &ManualClock, due: Instant) {
        settled(link).await;
        sleeper_registered(clock, due).await;
    }

    /// Waits until a sleeper is due at `due` — seen once; the caller makes sure no message can still replace it.
    async fn sleeper_registered(clock: &ManualClock, due: Instant) {
        let guard = tokio::time::Instant::now() + PATIENCE;
        while !clock.sleeper_due_in(due.saturating_duration_since(clock.now())) {
            assert!(
                tokio::time::Instant::now() < guard,
                "the actor never slept toward its deadline"
            );
            tokio::task::yield_now().await;
        }
    }

    /// Moves the clock by `d` — once the actor sleeps toward the trailing ring when one is armed ahead (`trailing_ring_scheduled`).
    async fn advance(link: &PeerLink, clock: &ManualClock, d: Duration) {
        let armed = lock(&link.core.net_ring).due();
        if armed.is_some_and(|due| due > clock.now()) {
            trailing_ring_scheduled(link, clock).await;
        }
        clock.advance(d);
    }

    /// Advances to the armed trailing ring once the actor sleeps toward it, and returns how many times the change signal rang for it —
    ///   read after the actor handled the timer (a checkpoint).
    async fn rings_of_the_trailing_ring(
        link: &PeerLink,
        clock: &ManualClock,
        changes: &mut watch::Receiver<u64>,
    ) -> u64 {
        let before = *changes.borrow_and_update();
        let due = lock(&link.core.net_ring)
            .due()
            .expect("a trailing ring is armed");
        trailing_ring_scheduled(link, clock).await;
        clock.advance(due.saturating_duration_since(clock.now()));
        tokio::time::timeout(PATIENCE, changes.changed())
            .await
            .expect("the trailing ring at its mark")
            .unwrap();
        settled(link).await;
        let after = *changes.borrow_and_update();
        after.wrapping_sub(before)
    }

    fn stranger(n: u8) -> [u8; 32] {
        [n; 32]
    }

    /// Whether the change signal rang since the last look — read after the actor handled everything sent before (a checkpoint).
    async fn rang(link: &PeerLink, changes: &mut watch::Receiver<u64>) -> bool {
        settled(link).await;
        let rang = changes.has_changed().unwrap();
        changes.borrow_and_update();
        rang
    }

    /// Runs the gate for `key` on the blocking pool while the network ring limiter is held, so the refusal stops at its ask: returns
    ///   once its row is recorded (it must be, before any ring could be asked for) with the gate's verdict still to come, nothing rung.
    ///   The real-time limit is a hang guard only.
    fn gate_up_to_its_ask(
        a: &PeerLink,
        key: [u8; 32],
        changes: &watch::Receiver<u64>,
    ) -> tokio::task::JoinHandle<bool> {
        let held = lock(&a.core.net_ring);
        let gating = a.clone();
        let refusal = tokio::task::spawn_blocking(move || gating.core.gate(&key, ALPN).is_ok());
        let id = PeerId::from_bytes(key);
        let guard = std::time::Instant::now() + PATIENCE;
        while !lock(&a.core.knocks).list().iter().any(|k| k.id == id) {
            assert!(
                std::time::Instant::now() < guard,
                "the row was never recorded before the ask"
            );
            std::thread::yield_now();
        }
        assert!(
            !changes.has_changed().unwrap(),
            "nothing rung before the ask"
        );
        drop(held);
        refusal
    }

    /// ADR-0506 decision 1: a refused unknown PC is a row at any time, recorded before its refusal asks the limiter — so the copy built
    ///   for the ring holds it — and the refusal rings at once when the network has not rung within NET_RING_MIN; a folded one's row
    ///   is recorded before it arms the trailing ring the same way.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_refusal_rings_at_once_and_the_copy_built_after_it_holds_its_row() {
        let dir = TempDir::new();
        let (a, clock, mut changes) = on_manual_clock(&dir).await;
        let refusal = gate_up_to_its_ask(&a, stranger(0x5A), &changes);
        assert!(!refusal.await.unwrap(), "refused");
        assert!(changes.has_changed().unwrap(), "rang on the refusal itself");
        changes.borrow_and_update();
        let knocks = a.snapshot().knocks;
        assert_eq!(knocks.len(), 1);
        assert_eq!(knocks[0].id, PeerId::from_bytes(stranger(0x5A)));

        let refusal = gate_up_to_its_ask(&a, stranger(0x5B), &changes);
        assert!(!refusal.await.unwrap(), "refused");
        assert!(!rang(&a, &mut changes).await, "folded");
        assert_eq!(
            rings_of_the_trailing_ring(&a, &clock, &mut changes).await,
            1
        );
        assert_eq!(a.snapshot().knocks.len(), 2, "both rows");
        a.stop().await;
    }

    /// ADR-0506 decision 1: 40 distinct keys in one second ring twice in NET_RING_MIN — the first at once, the rest folded into one
    ///   trailing ring at its end — and the copy after the trailing ring holds exactly the 32 most recent.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn forty_keys_in_one_second_ring_twice_and_the_last_copy_holds_the_32_most_recent() {
        let dir = TempDir::new();
        let (a, clock, mut changes) = on_manual_clock(&dir).await;
        let step = Duration::from_millis(25);
        let t0 = a.core.clock.now();
        let _ = a.core.gate(&stranger(1), ALPN);
        assert!(rang(&a, &mut changes).await, "the first rings at once");
        for n in 2..=40u8 {
            advance(&a, &clock, step).await;
            let _ = a.core.gate(&stranger(n), ALPN);
            assert!(
                !rang(&a, &mut changes).await,
                "key {n} within the gap: no ring yet"
            );
        }
        // 39 steps of 25 ms after the first ring; the trailing ring is due NET_RING_MIN after it.
        let due = lock(&a.core.net_ring).due();
        assert_eq!(
            due,
            Some(t0 + NET_RING_MIN),
            "armed once, at the first ring's mark"
        );
        advance(
            &a,
            &clock,
            NET_RING_MIN - step * 39 - Duration::from_millis(1),
        )
        .await;
        assert!(!rang(&a, &mut changes).await, "not before its mark");
        assert_eq!(
            rings_of_the_trailing_ring(&a, &clock, &mut changes).await,
            1,
            "one ring at its mark"
        );
        let held: HashSet<PeerId> = a.snapshot().knocks.iter().map(|k| k.id).collect();
        let newest: HashSet<PeerId> = (9..=40u8)
            .map(|n| PeerId::from_bytes(stranger(n)))
            .collect();
        assert_eq!(newest.len(), MAX_KNOCKS);
        assert_eq!(held, newest, "exactly the 32 most recent");
        assert!(!rang(&a, &mut changes).await, "nothing more");
        a.stop().await;
    }

    /// The trailing ring is scheduled by the refusal that armed it alone — no other message reaches the actor in between (the gate runs
    ///   on transport tasks; the actor learns of the deadline only from its wake-up).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_folded_refusal_alone_schedules_the_trailing_ring() {
        let dir = TempDir::new();
        let (a, clock, mut changes) = on_manual_clock(&dir).await;
        let _ = a.core.gate(&stranger(1), ALPN);
        assert!(changes.has_changed().unwrap(), "the first rings at once");
        changes.borrow_and_update();
        advance(&a, &clock, Duration::from_millis(25)).await;
        let _ = a.core.gate(&stranger(2), ALPN);
        assert!(!changes.has_changed().unwrap(), "folded");
        // Waits on the clock only — no message reaches the actor before the ring (a drain would reschedule it on its own); the Wake is
        //   the last message, so the sleeper seen is final.
        let due = lock(&a.core.net_ring)
            .due()
            .expect("a trailing ring is armed");
        sleeper_registered(&clock, due).await;
        let before = *changes.borrow_and_update();
        clock.advance(NET_RING_MIN);
        tokio::time::timeout(PATIENCE, changes.changed())
            .await
            .expect("the trailing ring without any other message to the actor")
            .unwrap();
        settled(&a).await;
        assert_eq!(
            changes.borrow_and_update().wrapping_sub(before),
            1,
            "one ring"
        );
        a.stop().await;
    }

    /// ADR-0506 decision 1: one trailing ring is one change ring, with the endpoint down as with it up (where the timer's link-book
    ///   tick rings too — the two are one ring).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_trailing_ring_rings_once_with_the_endpoint_down() {
        let dir = TempDir::new();
        let (a, clock, mut changes) = manual_link(&dir, false).await;
        assert_eq!(
            a.snapshot().endpoint,
            EndpointView::Off,
            "the endpoint is down"
        );
        let _ = a.core.gate(&stranger(1), ALPN);
        assert!(rang(&a, &mut changes).await, "the first rings at once");
        let _ = a.core.gate(&stranger(2), ALPN);
        assert!(!rang(&a, &mut changes).await, "folded");
        assert_eq!(
            rings_of_the_trailing_ring(&a, &clock, &mut changes).await,
            1
        );
        assert!(!rang(&a, &mut changes).await, "nothing more");
        a.stop().await;
    }

    /// ADR-0506 decision 4: an ignored PC's refusal records no row and rings nothing — also when the network may ring at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_ignored_pcs_refusal_rings_nothing() {
        let dir = TempDir::new();
        let (a, clock, mut changes) = on_manual_clock(&dir).await;
        let id = PeerId::from_bytes(stranger(0x5B));
        let _ = a.core.gate(&stranger(0x5B), ALPN);
        a.ignore(Visitor::Pc, &id).unwrap();
        assert!(rang(&a, &mut changes).await);
        assert!(a.snapshot().knocks.is_empty(), "its row went");
        advance(&a, &clock, NET_RING_MIN).await;
        settled(&a).await;
        changes.borrow_and_update();
        let _ = a.core.gate(&stranger(0x5B), ALPN);
        assert!(!rang(&a, &mut changes).await, "no ring");
        assert_eq!(lock(&a.core.net_ring).due(), None, "no trailing ring armed");
        assert!(a.snapshot().knocks.is_empty(), "no row");
        assert_eq!(
            a.ignore(Visitor::Pc, &id),
            Err(PeerError::NotFound(id)),
            "no row to ignore again"
        );
        a.stop().await;
    }

    /// ADR-0506 (F4): a same-network batch asks the same limiter as the refusals — within NET_RING_MIN of a refusal's ring it waits
    ///   for the one trailing ring.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn same_network_batches_share_the_ring_with_the_refusals() {
        let dir = TempDir::new();
        let (a, clock, mut changes) = on_manual_clock(&dir).await;
        let _ = a.core.gate(&stranger(0x5C), ALPN);
        assert!(rang(&a, &mut changes).await);
        // The endpoint's own epoch: the links with other PCs, started right after it, drew the next one.
        let epoch = lock(&a.core.resyncs).epoch - 1;
        advance(&a, &clock, Duration::from_millis(100)).await;
        let seen = PeerId::from_bytes(stranger(0x5D));
        lock(&a.core.lan_inbox).push(
            epoch,
            LanEvent::Seen {
                key: stranger(0x5D),
                name: Some("study".to_string()),
                addrs: Vec::new(),
            },
        );
        a.core.tx.send(Msg::Lan { epoch }).unwrap();
        assert!(
            !rang(&a, &mut changes).await,
            "folded into the trailing ring"
        );
        assert!(
            a.snapshot().nearby.iter().any(|pc| pc.id == seen),
            "listed, not rung yet"
        );
        assert_eq!(
            rings_of_the_trailing_ring(&a, &clock, &mut changes).await,
            1,
            "one trailing ring"
        );
        a.stop().await;
    }

    /// ADR-0506 decision 4, on the production path: an ignored PC's refusals record no row (it still counts as having tried to link),
    ///   adding it ends the ignore — a listed PC cannot be ignored — and once it is removed a fresh refusal records a row again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_add_ends_an_ignore_and_a_refusal_after_the_removal_is_a_row_again() {
        let dir = TempDir::new();
        let (a, _clock, _changes) = manual_link(&dir, false).await;
        let id = PeerId::from_bytes(stranger(0x5E));
        let rows = |a: &PeerLink| a.snapshot().knocks.iter().filter(|k| k.id == id).count();
        assert!(!a.core.gate(&stranger(0x5E), ALPN).is_ok());
        a.ignore(Visitor::Pc, &id).unwrap();
        assert!(!a.core.gate(&stranger(0x5E), ALPN).is_ok(), "still refused");
        assert_eq!(rows(&a), 0, "ignored: no row");
        assert!(a.snapshot().knocked(&id), "it tried to link");
        a.add(entry(id, "laptop", None)).unwrap();
        assert!(!a.snapshot().knocked(&id), "the add ended the ignore");
        assert_eq!(
            a.ignore(Visitor::Pc, &id),
            Err(PeerError::NotFound(id)),
            "listed with no row: not found"
        );
        a.remove(&id).unwrap();
        assert!(
            !a.core.gate(&stranger(0x5E), ALPN).is_ok(),
            "refused once removed"
        );
        assert_eq!(rows(&a), 1, "a row again");
        a.stop().await;
    }

    /// ADR-0506 decision 4: an ignore from before an add never survives that add — also when a removal runs between the add's publish
    ///   and its forget (`added_hold`), where the PC is no longer listed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_ignore_from_before_an_add_ends_though_a_removal_runs_before_the_add_forgets() {
        let dir = TempDir::new();
        let (a, _clock, _changes) = manual_link(&dir, false).await;
        let id = PeerId::from_bytes(stranger(0x67));
        assert!(!a.core.gate(&stranger(0x67), ALPN).is_ok(), "refused");
        a.ignore(Visitor::Pc, &id).unwrap();
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        *lock(&a.core.added_hold) = Some((reached_tx, release_rx));
        let adding = a.clone();
        let add = tokio::task::spawn_blocking(move || adding.add(entry(id, "laptop", None)));
        tokio::task::spawn_blocking(move || reached.recv_timeout(PATIENCE))
            .await
            .unwrap()
            .expect("the add published and stopped before its forget");
        a.remove(&id).unwrap();
        release.send(()).unwrap();
        add.await.unwrap().unwrap();
        assert!(
            !lock(&a.core.knocks).ignored().contains(&(Visitor::Pc, id)),
            "the add ended the ignore"
        );
        assert!(
            !a.core.gate(&stranger(0x67), ALPN).is_ok(),
            "refused once removed"
        );
        assert_eq!(
            a.snapshot().knocks.iter().filter(|k| k.id == id).count(),
            1,
            "its attempts are rows again"
        );
        a.stop().await;
    }

    /// A row recorded before an add published, and an ignore set the same way, stay until the add's `forget`: the snapshot never
    ///   shows a listed PC as a knock, `peer.ignore` of it is `Conflict`, the gate records no row for a listed PC (here while the list
    ///   is not accepted, so it is refused), and taking the list as a whole forgets the rows and ends the ignores of the PCs it holds —
    ///   a PC not on it keeps its ignore.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_listed_pc_is_no_knock_and_a_list_taken_as_a_whole_forgets_its_rows_and_ignores() {
        let dir = TempDir::new();
        let (a, clock, _changes) = manual_link(&dir, false).await;
        let (raced, ignored, other) = (
            PeerId::from_bytes(stranger(0x61)),
            PeerId::from_bytes(stranger(0x62)),
            PeerId::from_bytes(stranger(0x64)),
        );
        a.add(entry(raced, "raced", None)).unwrap();
        a.add(entry(ignored, "ignored", None)).unwrap();
        {
            let mut knocks = lock(&a.core.knocks);
            for id in [raced, ignored, other] {
                knocks.knock(Visitor::Pc, id, clock.now(), SystemTime::now(), false);
            }
            knocks.ignore(Visitor::Pc, &ignored, false).unwrap();
            knocks.ignore(Visitor::Pc, &other, false).unwrap();
        }
        assert!(a.snapshot().knocks.is_empty(), "a listed PC is not a knock");
        assert!(
            matches!(a.ignore(Visitor::Pc, &raced), Err(PeerError::Conflict(why)) if why.contains("is on the trusted list"))
        );
        regenerate_unsigned(&a, &dir);
        assert!(
            !a.core.gate(&stranger(0x61), ALPN).is_ok(),
            "refused while the list is not accepted"
        );
        assert_eq!(
            lock(&a.core.knocks)
                .list()
                .iter()
                .map(|k| (k.id, k.count))
                .collect::<Vec<_>>(),
            [(raced, 1)],
            "a listed PC's refusal records nothing"
        );
        accept_as_shown(&a).unwrap();
        let knocks = lock(&a.core.knocks);
        assert!(knocks.list().is_empty(), "rows forgotten");
        assert_eq!(
            knocks.ignored(),
            [(Visitor::Pc, other)],
            "only the listed PCs' ignores ended"
        );
        drop(knocks);
        a.stop().await;
    }

    /// A reload of the list (`PeerStore::retry`, here once the key reads again) drops the rows and ends the ignores of the PCs it holds,
    ///   as taking the list as a whole does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_reloaded_list_forgets_the_rows_and_ignores_of_its_pcs() {
        let dir = TempDir::new();
        let locks = Locks::default();
        let transient = Arc::new(AtomicBool::new(false));
        let (rowed, ignored) = (
            PeerId::from_bytes(stranger(0x65)),
            PeerId::from_bytes(stranger(0x66)),
        );
        let first = start_with(dir.path(), &locks, &transient).await;
        first.add(entry(rowed, "rowed", None)).unwrap();
        first.add(entry(ignored, "ignored", None)).unwrap();
        first.stop().await;
        drop(first);
        wait_until_unlocked(&locks).await;
        transient.store(true, Ordering::Release);
        let clock = ManualClock::new();
        let a = start_test_link_on(dir.path(), &locks, &transient, None, clock.handle()).await;
        settled(&a).await;
        assert!(matches!(a.snapshot().status, PeerStatus::KeyTransient(_)));
        {
            let mut knocks = lock(&a.core.knocks);
            for id in [rowed, ignored] {
                knocks.knock(Visitor::Pc, id, clock.now(), SystemTime::now(), false);
            }
            knocks.ignore(Visitor::Pc, &ignored, false).unwrap();
        }
        transient.store(false, Ordering::Release);
        actor_sleeps_toward(&a, &clock, clock.now() + IDENTITY_RETRY_FIRST).await;
        clock.advance(IDENTITY_RETRY_FIRST);
        // The reload runs on the blocking pool; the real-time limit is a hang guard only.
        let guard = tokio::time::Instant::now() + PATIENCE;
        loop {
            {
                let knocks = lock(&a.core.knocks);
                if knocks.list().is_empty() && knocks.ignored().is_empty() {
                    break;
                }
            }
            assert!(
                tokio::time::Instant::now() < guard,
                "the reload never forgot its PCs: {:?}",
                lock(&a.core.knocks).list()
            );
            tokio::task::yield_now().await;
        }
        assert_eq!(a.snapshot().status, PeerStatus::Ready);
        a.stop().await;
    }

    /// ADR-0506 decision 1: a trailing ring falling due in the timer of a bind retry rings once, before the retry's reconcile awaits —
    ///   the limiter took it as rung at that moment.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_trailing_ring_due_with_a_bind_retry_rings_once_before_the_reconcile() {
        let dir = TempDir::new();
        let (a, clock, mut changes) = manual_link(&dir, false).await;
        let port = free_port();
        let held = UdpSocket::bind(("127.0.0.1", port)).unwrap();
        a.set_network(quiet(port)).unwrap();
        wait_until(&a, "the bind error shown", PATIENCE, |s| {
            matches!(s.endpoint, EndpointView::Error(EndpointError::Bind(_)))
        })
        .await;
        drop(held);
        settled(&a).await;
        changes.borrow_and_update();
        let _ = a.core.gate(&stranger(1), ALPN);
        assert!(rang(&a, &mut changes).await, "the first rings at once");
        let _ = a.core.gate(&stranger(2), ALPN);
        assert!(!rang(&a, &mut changes).await, "folded");
        let (reached_tx, reached) = oneshot::channel();
        let (release, release_rx) = oneshot::channel();
        *lock(&a.core.bind_hold) = Some((reached_tx, release_rx));
        let before = *changes.borrow_and_update();
        // One move past both: the trailing ring (2 s) and the bind retry (BIND_RETRY) fall due in one timer.
        advance(&a, &clock, BIND_RETRY).await;
        tokio::time::timeout(PATIENCE, reached)
            .await
            .expect("the bind retry reached its bind")
            .unwrap();
        assert_eq!(
            changes.borrow_and_update().wrapping_sub(before),
            1,
            "rung once, before the reconcile"
        );
        release.send(()).unwrap();
        wait_until(&a, "endpoint up", PATIENCE, is_up).await;
        a.stop().await;
    }
}

// ── the add dialog's entry token ──

/// The add dialog's cancel: `remove_entry` removes only the insertion its token names — an earlier token of the same ID is a
///   conflict and removes nothing; a PC no longer listed is not found.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remove_entry_removes_only_the_insertion_its_token_names() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let id = PeerId::from_bytes([0x71; 32]);
    let first = a.add(entry(id, "office", None)).unwrap();
    a.remove(&id).unwrap();
    let second = a.add(entry(id, "office", None)).unwrap();
    assert_ne!(first, second);
    assert!(matches!(
        a.remove_entry(&id, &first),
        Err(PeerError::Conflict(_))
    ));
    assert!(
        a.snapshot().peers.iter().any(|p| p.peer.id == id),
        "nothing removed"
    );
    let removed = a.remove_entry(&id, &second).unwrap();
    assert!(removed.saved.is_ok());
    assert!(a.snapshot().peers.iter().all(|p| p.peer.id != id));
    assert!(matches!(
        a.remove_entry(&id, &second),
        Err(PeerError::NotFound(missing)) if missing == id
    ));
    a.stop().await;
}

/// `remove_entry` checks under the store lock before anything is revoked: a refused entry leaves the PC trusted and its link up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_entry_revokes_nothing() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, _, _, b, b_id) = linked_pair(&da, &db).await;
    assert!(matches!(
        a.remove_entry(&b_id, "not-its-entry"),
        Err(PeerError::Conflict(_))
    ));
    assert!(a.core.is_trusted(&b_id), "still trusted");
    settled(&a).await;
    assert_eq!(live_links(&a, &b_id), 1, "its link stays");
    assert_eq!(online_of(&a.snapshot(), &b_id), Some(Online::Online));
    a.stop().await;
    b.stop().await;
}

/// Accepting the list as a whole drops every entry token — a row listed that way is not the entry an earlier add named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_names_nothing_once_the_list_is_accepted_as_a_whole() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let id = PeerId::from_bytes([0x72; 32]);
    let token = a.add(entry(id, "office", None)).unwrap();
    regenerate_unsigned(&a, &dir);
    accept_as_shown(&a).unwrap();
    assert!(
        a.snapshot().peers.iter().any(|p| p.peer.id == id),
        "the row is still listed"
    );
    assert!(matches!(
        a.remove_entry(&id, &token),
        Err(PeerError::Conflict(_))
    ));
    assert!(
        a.snapshot().peers.iter().any(|p| p.peer.id == id),
        "nothing removed"
    );
    a.stop().await;
}

// ── a new key ──

/// ★One step for everyone who looks★: at each point a state could be read, the list is in use and nothing is asked. Then the old links
///   are gone and the endpoint is up again with the new ID, letting in the PC still on the list.
// ADR-0585
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_key_brings_the_endpoint_back_with_the_new_id_and_asks_nothing() {
    let (da, db) = (TempDir::new(), TempDir::new());
    let (a, a_id, a_addr, b, b_id) = linked_pair(&da, &db).await;
    let (approvals, dialogs) = approvals_over(&a);
    let following = tokio::spawn(follow(a.clone(), approvals.clone()));
    let before = a.snapshot();
    let ups = bring_ups(&a);
    let old_key = std::fs::read(da.key_file()).unwrap();
    let old_list = std::fs::read(da.list_file()).unwrap();
    let asks_nothing = |when: &str| {
        let now = a.snapshot();
        assert_eq!(now.status, PeerStatus::Ready, "{when}");
        assert_eq!(now.list_to_accept, None, "{when}");
        approvals.sync_state(&now);
        assert!(approvals.pending().is_empty(), "{when}");
    };

    let mut key_write = hold_write(&a);
    let mut list_write = hold_write(&a);
    let regenerating = {
        let a = a.clone();
        tokio::task::spawn_blocking(move || a.regenerate())
    };
    key_write.reached().await;
    asks_nothing("before the key is written");
    key_write.release();
    list_write.reached().await;
    assert_ne!(std::fs::read(da.key_file()).unwrap(), old_key);
    assert_eq!(std::fs::read(da.list_file()).unwrap(), old_list);
    asks_nothing("between the key and the list");
    list_write.release();
    let made = regenerating.await.unwrap().unwrap();
    assert_eq!(made.list, ListUnderNewKey::InUse);
    asks_nothing("once it is done");

    wait_restarted(&a, ups).await;
    let up = wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    assert_eq!(up.id, Some(made.id));
    assert_ne!(made.id, a_id);
    assert_eq!(up.network, before.network);
    let listed = |s: &PeerSnapshot| s.peers.iter().map(|p| p.peer.clone()).collect::<Vec<_>>();
    assert_eq!(listed(&up), listed(&before));
    wait_until(&b, "B's link to the old ID is gone", PATIENCE, |s| {
        online_of(s, &a_id) != Some(Online::Online)
    })
    .await;

    b.add(entry(made.id, "ay-again", Some(a_addr))).unwrap();
    wait_online(&b, &made.id).await;
    wait_online(&a, &b_id).await;
    asks_nothing("once linked again");
    assert_eq!(dialogs.asked(), 0);
    following.abort();
    a.stop().await;
    b.stop().await;
}

/// A new key whose list could not be written: the endpoint stays down and the question is asked; its accept brings the endpoint up.
// ADR-0585 decision 3
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_key_without_its_list_keeps_the_endpoint_down_until_the_list_is_accepted() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    a.add(bystander(7)).unwrap();
    wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    let (approvals, _dialogs) = approvals_over(&a);
    let made = regenerate_unsigned(&a, &dir);
    let down = wait_until(&a, "endpoint down", PATIENCE, |s| {
        s.endpoint == EndpointView::Off
    })
    .await;
    assert_eq!(down.id, Some(made.id));
    assert_eq!(down.status, PeerStatus::ListChangedOutside);
    approvals.sync_state(&down);
    let asked = approvals.pending();
    assert_eq!(
        asked.iter().map(|row| row.kind).collect::<Vec<_>>(),
        [Kind::AcceptList]
    );
    approvals
        .answer(&asked[0].id, Decision::Approve, None)
        .unwrap();
    let up = wait_until(&a, "endpoint up", PATIENCE, is_up).await;
    assert_eq!((up.id, up.peers.len()), (Some(made.id), 1));
    a.stop().await;
}

/// The list is the same one after a new key, so what was said about its rows and about strangers stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_key_keeps_the_entry_tokens_and_the_ignores() {
    let dir = TempDir::new();
    let (a, _, _) = pc(&dir).await;
    let listed = PeerId::from_bytes([0x73; 32]);
    let stranger = PeerId::from_bytes([0x74; 32]);
    let token = a.add(entry(listed, "office", None)).unwrap();
    lock(&a.core.knocks).knock(
        Visitor::Pc,
        stranger,
        std::time::Instant::now(),
        SystemTime::now(),
        false,
    );
    a.ignore(Visitor::Pc, &stranger).unwrap();
    a.regenerate().unwrap();
    assert_eq!(lock(&a.core.knocks).ignored(), [(Visitor::Pc, stranger)]);
    a.remove_entry(&listed, &token).unwrap();
    assert!(a.snapshot().peers.is_empty());
    a.stop().await;
}

/// An approved new-key request that is refused under the store lock cut nothing before: the phones let in stay, and so does the key.
// ADR-0586 decision 6
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_new_key_request_cuts_no_phone() {
    let dir = TempDir::new();
    let (a, id, _) = pc(&dir).await;
    let phone = a
        .core
        .phones
        .admissions
        .admit(PeerId::from_bytes([0x81; 32]));
    let key = std::fs::read(dir.key_file()).unwrap();
    assert!(matches!(
        a.regenerate_as_asked(Some(PeerId::from_bytes([0x75; 32]))),
        Err(PeerError::NotAsShown(_))
    ));
    assert_eq!(phone.mark(), None);
    assert_eq!(std::fs::read(dir.key_file()).unwrap(), key);
    let made = a.regenerate_as_asked(Some(id)).unwrap();
    assert_eq!(made.old, Some(id));
    assert_eq!(phone.mark(), Some(PhoneCut::GoingAway));
    a.stop().await;
}
