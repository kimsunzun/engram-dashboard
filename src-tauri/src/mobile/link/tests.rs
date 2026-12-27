//! The phone's link against a PC played over the real link adapter on 127.0.0.1: the endpoint, the dialer, the handshake, the refusals and the stored PC together, on the shared
//! driver. Nothing leaves the machine. What the driver does with a rule's answer on a manual clock = `daemon_client::connection`'s tests; the daemon's real door = the daemon's
//! `phone::link_tests`.
// ADR-0552 · ADR-0554

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use engram_dashboard_protocol::handshake::AuthFrame;
use engram_dashboard_protocol::{
    AgentCommand, AgentEvent, RequestId, PHONE_LINK_MAX_MESSAGE_BYTES, PHONE_LINK_PROTOCOL,
    PROTOCOL_VERSION,
};
use engram_dashboard_transport::iroh::{
    Helper, IrohAcceptPolicy, IrohConfig, IrohEndpoint, IrohListener, IrohProtocol,
    QUIC_IDLE_TIMEOUT,
};
use engram_dashboard_transport::testing::accepted_ends;
use engram_dashboard_transport::{Frame, LinkRead, LinkRefusal, LinkRx, LinkTx, Listener};

use super::*;
use crate::daemon_client::connection::LINK_IDLE_LIMIT;
use crate::daemon_client::refusal::RecordingRefusals;
use crate::daemon_client::test_support::RecordingEvents;
use crate::daemon_client::{Band, ConnectionState, HandshakeError, OlderSide, NOT_CONNECTED};

const PATIENCE: Duration = Duration::from_secs(15);

/// Polls with real sleeps up to a bound, then panics.
async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "not reached in time: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// ── a PC ──

struct Pc {
    _endpoint: IrohEndpoint,
    listener: IrohListener,
    id: PeerId,
    addr: SocketAddr,
    /// What the gate answers.
    answer: Arc<Mutex<Result<(), LinkRefusal>>>,
    /// Who asked at the gate, in order.
    asked: Arc<Mutex<Vec<PeerId>>>,
}

/// The PC's end of one link that is up.
struct Served {
    tx: Box<dyn LinkTx>,
    rx: Box<dyn LinkRx>,
}

fn text(event: &AgentEvent) -> Frame {
    Frame::Text(serde_json::to_string(event).unwrap())
}

impl Pc {
    async fn new(n: u8) -> Self {
        let answer = Arc::new(Mutex::new(Ok(())));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (gate, seen) = (answer.clone(), asked.clone());
        let (endpoint, listener) = IrohEndpoint::bind(
            IrohConfig {
                secret_key: [n; 32],
                protocols: vec![IrohProtocol {
                    alpn: PHONE_LINK_PROTOCOL.to_vec(),
                    max_payload: PHONE_LINK_MAX_MESSAGE_BYTES,
                }],
                listen_port: 0,
                loopback_only: true,
                relay: Helper::Disabled,
                address_lookup: Helper::Disabled,
                lan: None,
            },
            IrohAcceptPolicy {
                accept_if: Arc::new(move |key: &[u8; 32], _: &[u8]| {
                    seen.lock().unwrap().push(PeerId::from_bytes(*key));
                    gate.lock().unwrap().map(|()| None)
                }),
                handshake_timeout: PATIENCE,
                stream_accept_timeout: PATIENCE,
                max_pending: 4,
            },
            Arc::new(SystemClock),
        )
        .await
        .unwrap();
        Self {
            id: PeerId::from_bytes(endpoint.id()),
            addr: endpoint.bound_addrs()[0],
            _endpoint: endpoint,
            listener,
            answer,
            asked,
        }
    }

    fn answers(&self, answer: Result<(), LinkRefusal>) {
        *self.answer.lock().unwrap() = answer;
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// The next link the gate let in, with the Auth frame it began with.
    async fn next(&mut self) -> (Served, u32) {
        let accepted = tokio::time::timeout(PATIENCE, self.listener.accept())
            .await
            .expect("a link in time")
            .expect("the endpoint runs");
        let (tx, rx) = accepted_ends(accepted);
        let mut served = Served { tx, rx };
        let Some(Frame::Text(auth)) = served.read().await else {
            panic!("the first frame is not the Auth text");
        };
        let AuthFrame::Auth {
            token,
            protocol_version,
        } = serde_json::from_str(&auth).unwrap();
        assert_eq!(token.expose(), "", "the phone has no token to send");
        (served, protocol_version)
    }

    /// Lets the next link through to work.
    async fn serve(&mut self) -> Served {
        let (mut served, version) = self.next().await;
        assert_eq!(version, PROTOCOL_VERSION);
        served
            .tx
            .send(text(&AgentEvent::Hello {
                protocol_version: PROTOCOL_VERSION,
                daemon_version: "0.0.0".into(),
                capabilities: None,
            }))
            .await
            .unwrap();
        served
    }
}

impl Served {
    /// `None` = the link ended.
    async fn read(&mut self) -> Option<Frame> {
        match tokio::time::timeout(PATIENCE, self.rx.recv())
            .await
            .expect("a frame or the end in time")
        {
            Ok(LinkRead::Frame(frame)) => Some(frame),
            Ok(LinkRead::Closed(_)) | Err(_) => None,
        }
    }

    async fn ended(mut self) {
        while self.read().await.is_some() {}
    }
}

// ── the phone ──

struct NoLock;

impl MulticastLock for NoLock {
    fn hold(&self, _: bool) {
        panic!("a loopback test searches no network");
    }
}

#[derive(Default)]
struct Told(AtomicUsize);

impl PhoneLinkEvents for Told {
    fn changed(&self, _: &PhoneLinkState) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

struct Phone {
    dir: tempfile::TempDir,
    link: Arc<PhoneLink>,
    client: Arc<DaemonClient>,
    seen: Arc<RecordingEvents>,
    told: Arc<Told>,
}

impl Phone {
    fn new() -> Self {
        Self::on(tempfile::tempdir().unwrap())
    }

    fn on(dir: tempfile::TempDir) -> Self {
        let told = Arc::new(Told::default());
        let link = PhoneLink::open(dir.path(), Arc::new(NoLock), told.clone(), true);
        let seen = Arc::new(RecordingEvents::default());
        let client = Arc::new(DaemonClient::new_on_link(
            Handle::current(),
            Arc::new(SystemClock),
            link.parts(&Handle::current()),
            seen.clone(),
            seen.clone(),
            Arc::new(RecordingRefusals::new()),
        ));
        link.attach(client.clone());
        Self {
            dir,
            link,
            client,
            seen,
            told,
        }
    }

    fn uses(&self, pc: &Pc) {
        self.link
            .set_pc(&pc.id.grouped(), "desk", Some(&pc.addr.to_string()))
            .unwrap();
    }

    fn id(&self) -> PeerId {
        PeerId::parse(&self.link.state().id.unwrap()).unwrap()
    }

    fn band(&self) -> Option<Band> {
        self.client.status().band
    }

    async fn shows(&self, band: Band) {
        wait_for(&format!("the band {band:?}"), || self.band() == Some(band)).await;
    }

    async fn connected(&self) {
        wait_for("connected", || {
            self.client.state() == ConnectionState::Connected
        })
        .await;
    }

    /// Away and back within a moment.
    fn glance(&self) {
        self.link.front(false);
        self.link.front(true);
    }

    fn connected_before(&self) -> bool {
        self.link.state().pc.unwrap().connected_before
    }
}

#[test]
fn a_link_is_taken_for_dead_when_the_adapter_would_have_ended_it() {
    assert_eq!(LINK_IDLE_LIMIT, QUIC_IDLE_TIMEOUT);
}

#[tokio::test]
async fn a_phone_without_a_pc_dials_nothing_and_every_setting_can_be_read_and_changed() {
    let phone = Phone::new();
    assert_eq!(phone.client.ensure().await, Err(HandshakeError::NoPcAdded));
    let state = phone.link.state();
    assert!(state.pc.is_none() && state.id.is_some() && state.problem.is_none());

    let relay = PhoneLinkMethods {
        lan: false,
        relay_on: false,
        relay: "https://relay.example".into(),
    };
    phone.link.set_methods(relay.clone()).unwrap();
    assert_eq!(phone.link.state().methods, relay);
    let before = phone.id();
    phone.link.new_id().unwrap();
    assert_ne!(phone.id(), before);
    assert!(phone.told.0.load(Ordering::SeqCst) > 0);
}

#[tokio::test]
async fn what_the_person_types_is_checked_and_a_refused_change_changes_nothing() {
    let phone = Phone::new();
    let id = "ab".repeat(32);
    for (id, name, address) in [
        ("ab", "desk", None),
        (id.as_str(), " ", None),
        (id.as_str(), "a\nb", None),
        (id.as_str(), "desk", Some("192.168.0.7")),
        (id.as_str(), "desk", Some("desk:47120")),
    ] {
        assert!(
            phone.link.set_pc(id, name, address).is_err(),
            "{id} {name:?} {address:?}"
        );
    }
    assert!(phone
        .link
        .set_methods(PhoneLinkMethods {
            lan: true,
            relay_on: true,
            relay: "not a url".into(),
        })
        .is_err());
    let state = phone.link.state();
    assert_eq!(state.pc, None);
    assert!(!state.methods.lan && !state.methods.relay_on);
}

// The way a phone is registered, and how it goes when the PC takes it off again.
#[tokio::test]
async fn a_phone_waits_to_be_added_works_is_removed_and_asks_only_when_told_to() {
    let mut pc = Pc::new(1).await;
    pc.answers(Err(LinkRefusal::NotAdded));
    let phone = Phone::new();
    phone.uses(&pc);
    phone.shows(Band::NotAdded { removed: false }).await;
    assert_eq!(*pc.asked.lock().unwrap(), [phone.id()]);
    assert!(!phone.connected_before());

    pc.answers(Ok(()));
    phone.glance();
    let served = pc.serve().await;
    phone.connected().await;
    wait_for("the mark", || phone.connected_before()).await;

    // Removed on the PC: the link is cut and the next try refused.
    pc.answers(Err(LinkRefusal::NotAdded));
    drop(served);
    phone.shows(Band::NotAdded { removed: true }).await;
    let asked = pc.asked();
    phone.glance();
    phone.client.network_changed();
    // The connect is answered after both, so neither dialed when only it did.
    assert!(phone.client.ensure().await.is_err());
    assert_eq!(pc.asked(), asked + 1);

    phone.link.ask_again().unwrap();
    phone.shows(Band::NotAdded { removed: false }).await;
}

#[tokio::test]
async fn access_off_and_another_version_read_as_themselves() {
    let mut pc = Pc::new(1).await;
    pc.answers(Err(LinkRefusal::AccessOff));
    let phone = Phone::new();
    phone.uses(&pc);
    phone.shows(Band::AccessOff).await;

    // The version is refused behind the gate, after an `Error` frame that must not be read as the refusal.
    pc.answers(Ok(()));
    phone.glance();
    let (mut served, _) = pc.next().await;
    served
        .tx
        .send(text(&AgentEvent::Error {
            request_id: None,
            message: "protocol_version mismatch".into(),
            launch_blocked: None,
            created_agent_id: None,
        }))
        .await
        .unwrap();
    served
        .tx
        .close(
            LinkRefusal::Version {
                number: Some(PROTOCOL_VERSION + 1),
            }
            .close(),
        )
        .await;
    phone
        .shows(Band::OtherVersion {
            older: Some(OlderSide::App),
        })
        .await;
}

#[tokio::test]
async fn nothing_is_dialed_while_the_app_is_not_in_front() {
    let mut pc = Pc::new(1).await;
    let phone = Phone::new();
    phone.link.front(false);
    phone.uses(&pc);
    wait_for("the endpoint", || {
        phone.link.state().endpoint == PhoneEndpointWord::Up
    })
    .await;
    // The dialer holds one receiver, a dial that waits for the front another.
    wait_for("a dial that waits", || {
        phone.link.in_front.receiver_count() == 2
    })
    .await;
    assert_eq!(pc.asked(), 0);
    phone.link.front(true);
    let _served = pc.serve().await;
    phone.connected().await;
}

#[tokio::test]
async fn a_return_keeps_a_fresh_link_and_replaces_an_old_one() {
    let mut pc = Pc::new(1).await;
    let phone = Phone::new();
    phone.uses(&pc);
    let mut served = pc.serve().await;
    phone.connected().await;

    let start = SystemTime::now();
    phone.link.front_at(false, start);
    phone.link.front_at(true, start + LINK_IDLE_LIMIT);
    let list = AgentCommand::ListAgents {
        request_id: RequestId::new(),
    };
    let client = phone.client.clone();
    let asked = tokio::spawn(async move { client.send_command(list).await });
    loop {
        // On the same link: the request comes, whatever the opening writes were.
        let Some(Frame::Text(sent)) = served.read().await else {
            panic!("the fresh link ended");
        };
        if let Ok(AgentCommand::ListAgents { request_id }) = serde_json::from_str(&sent) {
            served
                .tx
                .send(text(&AgentEvent::Ack { request_id }))
                .await
                .unwrap();
            break;
        }
    }
    asked.await.unwrap().unwrap();

    for back in [
        start + LINK_IDLE_LIMIT + Duration::from_millis(1),
        // The clock was set back meanwhile.
        start - Duration::from_secs(5),
    ] {
        phone.link.front_at(false, start);
        phone.link.front_at(true, back);
        let next = pc.serve().await;
        std::mem::replace(&mut served, next).ended().await;
        phone.connected().await;
    }
}

#[tokio::test]
async fn another_pc_is_another_connection_and_the_first_one_fills_again() {
    let mut a = Pc::new(1).await;
    let mut b = Pc::new(2).await;
    let phone = Phone::new();
    phone.uses(&a);
    let on_a = a.serve().await;
    phone.connected().await;
    let client = phone.client.clone();
    let under_way = tokio::spawn(async move {
        client
            .send_command(AgentCommand::ListAgents {
                request_id: RequestId::new(),
            })
            .await
    });

    phone.uses(&b);
    assert!(
        under_way.await.unwrap().is_err(),
        "nobody is left to answer"
    );
    on_a.ended().await;
    let mut on_b = b.serve().await;
    phone.connected().await;
    let seen = phone.seen.seen();
    assert_eq!(
        &seen[seen.len() - 3..],
        [
            "status:down:none",
            "daemon_replaced",
            "status:connected:none"
        ],
        "{seen:?}"
    );

    // An address of the same PC is another connection too; its name is not.
    phone
        .link
        .set_pc(&b.id.to_text(), "laptop", Some(&b.addr.to_string()))
        .unwrap();
    assert_eq!(phone.client.state(), ConnectionState::Connected);
    on_b.tx
        .send(text(&AgentEvent::AgentListUpdated { agents: vec![] }))
        .await
        .unwrap();
    wait_for("the same link still works", || {
        phone.seen.seen().iter().any(|line| line == "agent_list:0")
    })
    .await;

    phone.uses(&a);
    let _on_a = a.serve().await;
    phone.connected().await;
    phone.link.remove_pc().unwrap();
    phone.shows(Band::NoPcAdded).await;
    let nobody = phone
        .client
        .send_command(AgentCommand::ListAgents {
            request_id: RequestId::new(),
        })
        .await;
    assert_eq!(nobody.expect_err("no PC"), NOT_CONNECTED);
}

#[tokio::test]
async fn a_new_id_goes_out_on_a_new_endpoint() {
    let mut pc = Pc::new(1).await;
    let phone = Phone::new();
    phone.uses(&pc);
    let served = pc.serve().await;
    phone.connected().await;
    wait_for("the mark", || phone.connected_before()).await;
    let old = phone.id();

    pc.answers(Err(LinkRefusal::NotAdded));
    phone.link.new_id().unwrap();
    served.ended().await;
    // Not "removed": the PC never knew the new ID.
    phone.shows(Band::NotAdded { removed: false }).await;
    assert!(phone.link.state().id_changed);
    assert_eq!(*pc.asked.lock().unwrap(), [old, phone.id()]);
}

#[tokio::test]
async fn a_phone_whose_key_cannot_be_read_says_so_and_counts_its_tries() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("phone-key")).unwrap();
    let phone = Phone::on(dir);
    assert!(phone.dir.path().join("phone-key").is_dir());
    phone.link.set_pc(&"ab".repeat(32), "desk", None).unwrap();
    phone.shows(Band::NotConnected { refused: false }).await;
    wait_for("a counted try", || phone.link.state().failed_tries > 0).await;
    let state = phone.link.state();
    assert_eq!(state.endpoint, PhoneEndpointWord::Failed);
    assert!(state.id.is_none() && state.endpoint_error.is_some() && state.problem.is_some());
}

#[tokio::test]
async fn androids_first_word_is_no_change_and_the_next_ones_dial() {
    let mut pc = Pc::new(1).await;
    pc.answers(Err(LinkRefusal::AccessOff));
    let phone = Phone::new();
    assert_eq!(phone.link.state().online, None);
    phone.uses(&pc);
    phone.shows(Band::AccessOff).await;
    let word = |online: bool, which: &str| Network {
        online,
        which: which.into(),
    };
    pc.answers(Ok(()));
    phone.link.network(word(true, "wifi"));
    phone.link.network(word(true, "wifi"));
    phone.link.network(word(false, ""));
    assert_eq!(phone.link.state().online, Some(false));
    assert_eq!(pc.asked(), 1, "nothing to dial on");
    phone.link.network(word(true, "mobile"));
    let _served = pc.serve().await;
    phone.connected().await;
}
