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
use crate::link::peer::mac;
use crate::link::peer::testing::{
    entry, free_port, quiet, start_test_link, test_pc, Locks, TempDir, ACCOUNT, MACHINE,
};
use crate::link::peer::wire::DuplicateKind;

mod mail;

const PATIENCE: Duration = Duration::from_secs(30);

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

async fn wait_until(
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

fn online_of(snapshot: &PeerSnapshot, id: &PeerId) -> Option<Online> {
    snapshot
        .peers
        .iter()
        .find(|p| p.peer.id == *id)
        .map(|p| p.online)
}

fn is_up(snapshot: &PeerSnapshot) -> bool {
    matches!(snapshot.endpoint, EndpointView::Up { .. })
}

fn live_links(link: &PeerLink, id: &PeerId) -> usize {
    lock(&link.core.book).live_links(id)
}

async fn wait_online(link: &PeerLink, id: &PeerId) {
    wait_until(link, "online", PATIENCE, |s| {
        online_of(s, id) == Some(Online::Online)
    })
    .await;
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

/// Every message the actor got before this one has been handled (it handles them in order) — a checkpoint for "it did not happen".
async fn settled(link: &PeerLink) {
    let (answer, wait) = oneshot::channel();
    link.core
        .tx
        .send(Msg::DialState(PeerId::from_bytes([0xEE; 32]), answer))
        .unwrap();
    wait.await.unwrap();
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
    a.patch_network(&NetworkPatch {
        enabled: Some(true),
        ..NetworkPatch::default()
    })
    .unwrap();
    wait_online(&a, &b_id).await;
    wait_online(&b, &a_id).await;
    a.stop().await;
    b.stop().await;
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
        peers: Vec::new(),
        network: Some(network.clone()),
        key: Some(Arc::new(Secret::from_bytes([2; 32]))),
        lock_note: None,
    };
    let want = published.want(false).unwrap();
    let config = iroh_config(&want, &Secret::from_bytes([2; 32]), true, "home");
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
    let config = iroh_config(&want, &Secret::from_bytes([2; 32]), true, "home");
    assert_eq!(config.relay, adapter::Helper::Default);
    assert_eq!(config.address_lookup, adapter::Helper::Default);
    assert_eq!(config.listen_port, 0);
    assert_eq!(
        config.lan,
        Some(LanConfig {
            service_name: LAN_SERVICE.to_string(),
            name: "home".to_string()
        })
    );
}

/// ADR-0464 decision 3: the typed address only with External direct on; the last addresses with Same network or External direct on.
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
    let dials = |link: &PeerLink| lock(&link.core.dials).get(&waiting).copied().unwrap_or(0);
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while dials(&a) < 3 || dial_state(&a, waiting).await != Some(PeerState::Backoff) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "never backed off three times"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Its next attempt is ≥ 6.4 s away (8 s ± 20 %); the change brings it within the settle time.
    let before = dials(&a);
    a.core.tx.send(Msg::FakeAddrsChanged).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while dials(&a) == before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the waiting PC did not dial now"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The other PC with no live link (the bystander `linked_pair` lists) waits too; the linked one is never asked.
    let mut nudged = lock(&a.core.nudged).clone();
    nudged.sort_unstable();
    assert_eq!(
        nudged,
        [waiting, PeerId::from_bytes([90; 32])],
        "only the waiting PCs were asked"
    );
    assert_eq!(live_links(&a, &b_id), 1, "the live link is untouched");
    assert_eq!(online_of(&a.snapshot(), &b_id), Some(Online::Online));
    a.stop().await;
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
        Err(PeerError::Blocked(LINK_NOT_RUNNING.to_string()))
    );
    a.stop().await;
    b.stop().await;
    c.stop().await;
}

/// ADR-0464 decision 4: a link-up notes its time and the other PC's direct addresses in the addresses file, kept across a restart.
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
    let path = da
        .path()
        .join(format!("peer-addrs.{ACCOUNT}.{MACHINE}.json"));
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while !std::fs::read_to_string(&path).is_ok_and(|text| text.contains(&noted[0].to_string())) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the file was not written"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    a.stop().await;
    b.stop().await;
    drop(a);
    let again = start(da.path()).await;
    let row = again.snapshot();
    let kept = row.peers.iter().find(|p| p.peer.id == b_id).unwrap();
    assert_eq!(kept.last_connected_ms, at, "kept across a restart");
    assert_eq!(lock(&again.core.addrs).addrs(&b_id), noted);
    again.stop().await;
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
    assert!(matches!(a.add(bystander(7)), Err(PeerError::Blocked(_))));
    assert!(matches!(
        a.remove(&PeerId::from_bytes([7; 32])),
        Err(PeerError::Blocked(_))
    ));
    assert!(matches!(a.regenerate(), Err(PeerError::Blocked(_))));
    assert!(matches!(
        a.set_network(quiet(free_port())),
        Err(PeerError::Blocked(_))
    ));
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
    let started = Instant::now();
    let removal = a.remove(&b_id).unwrap();
    assert!(removal.saved.is_ok());
    assert!(a.snapshot().peers.iter().all(|p| p.peer.id != b_id));
    wait_until(&b, "the link cut", Duration::from_secs(1), |s| {
        online_of(s, &a_id) != Some(Online::Online)
    })
    .await;
    assert!(started.elapsed() <= Duration::from_secs(1));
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
    changed.accept_list().unwrap();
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

fn bring_ups(link: &PeerLink) -> u64 {
    link.core
        .bring_ups
        .load(std::sync::atomic::Ordering::Acquire)
}

/// Waits until the endpoint was brought up again after `before` — a restart judged after it happened, not on the old endpoint.
async fn wait_restarted(link: &PeerLink, before: u64) {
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
    // `Up` is published before the start is counted — sampled once the actor finished that start.
    settled(&a).await;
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
    // Counted after the accept task, the dialing, the window's endpoint-up and `Up` are installed — none of them ran.
    assert_eq!(
        bring_ups(&a),
        before,
        "no endpoint was started after the switch went off"
    );
    assert_eq!(a.snapshot().endpoint, EndpointView::Off);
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
            ask: ask.clone(),
        })
        .unwrap();
    let waited = tokio::task::block_in_place(|| ask.wait(Duration::from_millis(10)));
    assert_eq!(waited, Err(PeerError::Blocked(LINK_BUSY.to_string())));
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

// ── the accept-new window (ADR-0466) ──

mod accept_window {
    use std::sync::OnceLock;

    use engram_dashboard_transport::testing::ManualClock;

    use super::*;
    use crate::ask_user::fakes::{FakeApp, FakeDialogs, FakeLanguage};
    use crate::link::peer::accept::{ACCEPT_WINDOW, WINDOW_CLOSED};
    use crate::link::peer::approvals::{Answered, Applied, Approvals, Decision, Kind};
    use crate::link::peer::testing::start_test_link_on;

    /// Approvals over a real peer link, with the app taking the questions (no dialog).
    fn approvals_over(link: &PeerLink) -> Arc<Approvals> {
        let slot = Arc::new(OnceLock::new());
        let _ = slot.set(link.clone());
        let (dialogs, _shown) = FakeDialogs::new();
        let app = Arc::new(FakeApp::default());
        app.set_present(true);
        Approvals::start(
            slot,
            dialogs,
            app,
            Arc::new(FakeLanguage::default()),
            Arc::new(ManualClock::new()),
            &crate::ask_user::fakes::runtime(),
        )
    }

    /// A peer link on a hand-moved clock (the transport's `testing::ManualClock`) with its endpoint up — time stands still unless
    ///   the test advances it.
    async fn on_manual_clock(dir: &TempDir) -> (PeerLink, ManualClock) {
        let clock = ManualClock::new();
        let link = start_test_link_on(
            dir.path(),
            &Locks::default(),
            &Arc::default(),
            None,
            clock.handle(),
        )
        .await;
        link.set_network(quiet(free_port())).unwrap();
        link.ensure_identity().unwrap();
        wait_until(&link, "endpoint up", PATIENCE, is_up).await;
        (link, clock)
    }

    /// AC10 over loopback: with the window closed an unlisted PC's attempt is a knock and no card; with it open its next attempt is a
    ///   card; adding it (approve) links the two PCs, and that first pairing closes the window.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_knock_is_a_card_only_while_the_window_is_open_and_adding_it_links() {
        let (da, dc) = (TempDir::new(), TempDir::new());
        let (a, a_id, a_addr) = pc(&da).await;
        let (c, c_id, _) = pc(&dc).await;
        wait_until(&a, "endpoint up", PATIENCE, is_up).await;
        let approvals = approvals_over(&a);

        c.add(entry(a_id, "ay", Some(a_addr))).unwrap();
        wait_until(&a, "the knock recorded", PATIENCE, |s| {
            s.knocks.iter().any(|k| k.id == c_id)
        })
        .await;
        approvals.sync_state(&a.snapshot());
        assert!(approvals.pending().is_empty(), "closed: a knock only");

        let opened = a.accept_new(true).unwrap().expect("the endpoint is up");
        // C's own add re-arms its refused dialing handle, so it tries again now.
        c.add(bystander(93)).unwrap();
        wait_until(&a, "a knock after the window opened", PATIENCE, |s| {
            s.knocks
                .iter()
                .any(|k| k.id == c_id && k.last >= opened.opened_at)
        })
        .await;
        approvals.sync_state(&a.snapshot());
        let card = approvals
            .pending()
            .into_iter()
            .find(|row| row.kind == Kind::Incoming)
            .expect("open: a card");
        assert!(
            card.text.body.contains(&c_id.grouped()),
            "{}",
            card.text.body
        );

        let answering = approvals.clone();
        let answered =
            tokio::task::spawn_blocking(move || answering.answer(&card.id, Decision::Approve))
                .await
                .unwrap();
        assert_eq!(answered, Ok(Answered::Applied(Applied::Done)));
        let listed = a.snapshot();
        let row = listed.peers.iter().find(|p| p.peer.id == c_id).unwrap();
        assert_eq!(row.peer.name, c_id.end(), "no name nearby: the ID end");

        c.add(bystander(94)).unwrap();
        wait_online(&a, &c_id).await;
        wait_online(&c, &a_id).await;
        wait_until(&a, "the first pairing closed the window", PATIENCE, |s| {
            s.accept_new.is_none()
        })
        .await;
        tokio::task::spawn_blocking(move || approvals.stop())
            .await
            .unwrap();
        a.stop().await;
        c.stop().await;
    }

    /// While the window is open every knock rings the change signal, the folded ones too; while it is closed a folded knock waits for
    ///   the refusal-log window's trailing tick. On a hand-moved clock, so every knock here falls in one refusal-log window.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn while_the_window_is_open_a_folded_knock_rings_the_change_signal() {
        let dir = TempDir::new();
        let (a, _clock) = on_manual_clock(&dir).await;
        let stranger = [0x5A; 32];
        let mut changes = a.changes();
        assert!(!a.core.gate(&stranger), "refused");
        a.core.gate(&stranger);
        settled(&a).await;
        changes.borrow_and_update();
        a.core.gate(&stranger);
        assert!(
            !changes.has_changed().unwrap(),
            "closed: a folded knock does not ring"
        );

        a.accept_new(true).unwrap();
        settled(&a).await;
        changes.borrow_and_update();
        a.core.gate(&stranger);
        assert!(changes.has_changed().unwrap(), "open: a folded knock rings");
        a.stop().await;
    }

    /// The window's deadline is an actor timer: it closes the window at its deadline, not before, and a watcher is told then (the ring
    ///   is the actor's timer tick — the window is open only while the endpoint runs).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_window_closes_at_its_deadline_not_before_and_the_change_signal_rings() {
        let dir = TempDir::new();
        let (a, clock) = on_manual_clock(&dir).await;
        a.accept_new(true).unwrap().expect("open");
        // The actor took the wake-up and armed the deadline (it arms it before every wait, so a later advance is seen either way).
        settled(&a).await;
        clock.advance(ACCEPT_WINDOW - Duration::from_millis(1));
        settled(&a).await;
        assert!(a.snapshot().accept_new.is_some(), "not before its deadline");

        let mut changes = a.changes();
        changes.borrow_and_update();
        clock.advance(Duration::from_millis(1));
        tokio::time::timeout(PATIENCE, changes.changed())
            .await
            .expect("the change signal rang at the deadline")
            .unwrap();
        settled(&a).await;
        assert!(a.snapshot().accept_new.is_none(), "closed at its deadline");
        a.stop().await;
    }

    /// The window opens only while the endpoint is up, and the endpoint going down (the switch off) closes it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_window_opens_only_while_the_endpoint_is_up_and_the_switch_going_off_closes_it() {
        let dir = TempDir::new();
        let a = start(dir.path()).await;
        a.ensure_identity().unwrap();
        assert_eq!(
            a.accept_new(true),
            Err(PeerError::Blocked(LINK_NOT_RUNNING.to_string()))
        );
        assert!(a.snapshot().accept_new.is_none(), "no countdown");

        a.set_network(quiet(free_port())).unwrap();
        wait_until(&a, "endpoint up", PATIENCE, is_up).await;
        a.accept_new(true).unwrap().expect("open");
        a.patch_network(&NetworkPatch {
            enabled: Some(false),
            ..NetworkPatch::default()
        })
        .unwrap();
        wait_until(&a, "the window closed with the endpoint", PATIENCE, |s| {
            s.endpoint == EndpointView::Off && s.accept_new.is_none()
        })
        .await;
        assert_eq!(
            a.accept_new(true),
            Err(PeerError::Blocked(LINK_NOT_RUNNING.to_string()))
        );
        a.stop().await;
    }

    /// An approved card's fallback name is chosen while the store lock is held, in the same step as its insertion — a concurrent add
    ///   waits for it; a card of a closed window adds nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_approved_cards_name_is_chosen_under_the_store_lock_and_a_closed_window_adds_nothing(
    ) {
        let dir = TempDir::new();
        let (a, _, _) = pc(&dir).await;
        wait_until(&a, "endpoint up", PATIENCE, is_up).await;
        a.add(entry(PeerId::from_bytes([0x6C; 32]), "laptop", None))
            .unwrap();
        let generation = a.accept_new(true).unwrap().unwrap().generation;
        let stranger = PeerId::from_bytes([0x6B; 32]);

        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        *lock(&a.core.incoming_hold) = Some((reached_tx, release_rx));
        let link = a.clone();
        let adding = tokio::task::spawn_blocking(move || {
            link.accept_incoming(generation, &stranger, "laptop")
        });
        let chosen = tokio::task::spawn_blocking(move || reached.recv_timeout(PATIENCE).unwrap())
            .await
            .unwrap();
        assert_eq!(
            chosen,
            stranger.end(),
            "the shown name is taken: the ID end"
        );
        assert!(
            a.core.store.try_lock().is_err(),
            "chosen while the store lock is held"
        );
        release.send(()).unwrap();
        assert_eq!(adding.await.unwrap(), Ok(stranger.end()));

        let other = PeerId::from_bytes([0x6D; 32]);
        a.accept_new(false).unwrap();
        assert_eq!(
            a.accept_incoming(generation, &other, "desk"),
            Err(PeerError::Conflict(WINDOW_CLOSED.to_string()))
        );
        assert!(a.snapshot().peers.iter().all(|p| p.peer.id != other));
        a.stop().await;
    }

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
        a.regenerate().unwrap();
        a.accept_list().unwrap();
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
}
