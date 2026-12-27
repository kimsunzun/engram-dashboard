//! The phone's link against a PC played over the real link adapter on 127.0.0.1: the endpoint, the dialer, the handshake, the refusals and the stored PC together, on the shared
//! driver. Nothing leaves the machine. What the driver does with a rule's answer on a manual clock = `daemon_client::connection`'s tests; the daemon's real door = the daemon's
//! `phone::link_tests`.
// ADR-0552 · ADR-0554

use std::net::SocketAddr;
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
use engram_dashboard_transport::testing::{accepted_ends, ManualClock};
use engram_dashboard_transport::{Frame, LinkRead, LinkRefusal, LinkRx, LinkTx, Listener};

use futures_util::future::BoxFuture;

use super::super::answers::ask_the_pc;
use super::rule::{EAGER, EAGER_FOR, SLOW};
use super::*;
use crate::daemon_client::connection::LINK_IDLE_LIMIT;
use crate::daemon_client::link::route::refusal_message;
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
    fn hold(&self, _: bool) -> BoxFuture<'static, ()> {
        panic!("a loopback test searches no network");
    }
}

#[derive(Default)]
struct Told(Mutex<Vec<PhoneLinkState>>);

impl PhoneLinkEvents for Told {
    fn changed(&self, state: &PhoneLinkState) {
        self.0.lock().unwrap().push(state.clone());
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
        Self::with(dir, Arc::new(SystemClock))
    }

    /// A phone whose tries come only when the test moves `clock`.
    fn on_clock(clock: &ManualClock) -> Self {
        Self::with(tempfile::tempdir().unwrap(), clock.handle())
    }

    fn with(dir: tempfile::TempDir, clock: Arc<dyn Clock>) -> Self {
        let told = Arc::new(Told::default());
        let link = PhoneLink::open(dir.path(), Arc::new(NoLock), told.clone(), true);
        let seen = Arc::new(RecordingEvents::default());
        let client = Arc::new(DaemonClient::new_on_link(
            Handle::current(),
            clock,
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

    /// A change of the page, on a blocking thread as the app makes it: it waits for the driver.
    async fn change<T: Send + 'static>(
        &self,
        make: impl FnOnce(&Arc<PhoneLink>) -> T + Send + 'static,
    ) -> T {
        let link = self.link.clone();
        tokio::task::spawn_blocking(move || make(&link))
            .await
            .unwrap()
    }

    async fn uses(&self, pc: &Pc) {
        let (id, addr) = (pc.id.grouped(), pc.addr.to_string());
        self.change(move |link| link.set_pc(&id, "desk", Some(&addr)))
            .await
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

    /// The driver was told every word of Android so far.
    async fn words_heard(&self) {
        let (done, heard) = tokio::sync::oneshot::channel();
        self.link.after_the_words(done);
        heard.await.unwrap();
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
    let wanted = relay.clone();
    phone.change(|link| link.set_methods(wanted)).await.unwrap();
    assert_eq!(phone.link.state().methods, relay);
    let before = phone.id();
    phone.change(PhoneLink::new_id).await.unwrap();
    assert_ne!(phone.id(), before);
    wait_for("the page is told", || {
        phone.told.0.lock().unwrap().last() == Some(&phone.link.state())
    })
    .await;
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
    phone.uses(&pc).await;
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
    phone.words_heard().await;
    phone.client.network_changed();
    // The page's own attaches ask nothing either.
    for _ in 0..3 {
        assert!(phone.client.ensure().await.is_err());
    }
    // The person's own ask reaches the driver after all of them, so none of them dialed when only it did.
    assert!(ask_the_pc(&phone.link, &phone.client).await.is_err());
    assert_eq!(pc.asked(), asked + 1);
    assert_eq!(phone.band(), Some(Band::NotAdded { removed: true }));

    phone.change(PhoneLink::ask_again).await.unwrap();
    phone.shows(Band::NotAdded { removed: false }).await;
}

// The band's button and `connection.reconnect`, both `daemon_start`. The clock stands still, so the rule's own tries add nothing.
#[tokio::test]
async fn a_press_asks_the_pc_once_whatever_it_refused_before_and_answers_what_it_says_now() {
    let version = LinkRefusal::Version {
        number: Some(PROTOCOL_VERSION + 1),
    };
    for (n, refusal, removed) in [
        (1, LinkRefusal::AccessOff, false),
        (2, version, false),
        (3, LinkRefusal::NotAccepted, false),
        (4, LinkRefusal::NotAdded, false),
        (5, LinkRefusal::NotAdded, true),
    ] {
        let mut pc = Pc::new(n).await;
        let phone = Phone::on_clock(&ManualClock::new());
        if removed {
            phone.uses(&pc).await;
            let served = pc.serve().await;
            phone.connected().await;
            pc.answers(Err(refusal));
            drop(served);
            wait_for("the loss", || {
                phone.client.state() != ConnectionState::Connected
            })
            .await;
            phone.client.network_changed();
        } else {
            pc.answers(Err(refusal));
            phone.uses(&pc).await;
        }
        wait_for("refused", || phone.band().is_some()).await;
        if refusal == LinkRefusal::NotAdded {
            assert_eq!(phone.band(), Some(Band::NotAdded { removed }));
        }
        let asked = pc.asked();
        for _ in 0..3 {
            assert!(phone.client.ensure().await.is_err());
        }
        assert_eq!(pc.asked(), asked, "{refusal:?}: an ordinary attach");

        // Meanwhile the PC would say something else.
        let now = match refusal {
            LinkRefusal::AccessOff => LinkRefusal::NotAccepted,
            _ => LinkRefusal::AccessOff,
        };
        pc.answers(Err(now));
        let text = refusal_message(now.close().code, false).to_owned();
        assert_eq!(
            ask_the_pc(&phone.link, &phone.client).await,
            Err(HandshakeError::AuthRejected(text).to_string()),
            "{refusal:?}"
        );
        assert_eq!(pc.asked(), asked + 1, "{refusal:?}: one press");

        pc.answers(Ok(()));
        let (link, client) = (phone.link.clone(), phone.client.clone());
        let press = tokio::spawn(async move { ask_the_pc(&link, &client).await });
        let _served = pc.serve().await;
        assert_eq!(press.await.unwrap(), Ok(()));
        // The page's `daemon_connect` after a good answer.
        assert_eq!(phone.client.connect().await, Ok(()));
        assert_eq!(pc.asked(), asked + 2, "{refusal:?}: a press let in");
    }
}

// Everything a person can press while the endpoint has failed. A save that changes nothing asks nothing by itself: the link's own next try finds the new endpoint.
#[tokio::test]
async fn a_press_while_the_endpoint_has_failed_makes_it_again_and_asks_the_pc_once() {
    for press in ["reconnect", "ask again", "the same PC saved"] {
        let mut pc = Pc::new(1).await;
        pc.answers(Err(LinkRefusal::AccessOff));
        let clock = ManualClock::new();
        let phone = Phone::on_clock(&clock);
        phone.uses(&pc).await;
        phone.shows(Band::AccessOff).await;
        phone.link.endpoint.pretend_failed();
        pc.answers(Ok(()));
        let failed = phone.client.connect().await.expect_err("the control");
        assert!(failed.to_string().contains("no socket"), "{failed}");
        assert_eq!(pc.asked(), 1);

        let (link, client) = (phone.link.clone(), phone.client.clone());
        let pressed = match press {
            "reconnect" => tokio::spawn(async move { ask_the_pc(&link, &client).await }),
            "ask again" => tokio::task::spawn_blocking(move || link.ask_again()),
            _ => {
                phone.uses(&pc).await;
                wait_for("the endpoint", || {
                    phone.link.state().endpoint == PhoneEndpointWord::Up
                })
                .await;
                assert_eq!(pc.asked(), 1, "{press}");
                // Longer than the first step of the backoff, the only timer there is.
                wait_for("the backoff", || clock.sleepers() > 0).await;
                clock.advance(Duration::from_secs(1));
                tokio::spawn(async { Ok(()) })
            }
        };
        let _served = pc.serve().await;
        assert_eq!(pressed.await.unwrap(), Ok(()), "{press}");
        phone.connected().await;
        assert_eq!(pc.asked(), 2, "{press}");
    }
}

#[tokio::test]
async fn a_press_after_ten_minutes_of_waiting_asks_once_and_the_slow_pace_stays() {
    let pc = Pc::new(1).await;
    pc.answers(Err(LinkRefusal::NotAdded));
    let clock = ManualClock::new();
    let phone = Phone::on_clock(&clock);
    phone.uses(&pc).await;
    wait_for("the eager pace", || clock.sleeper_due_in(EAGER)).await;
    clock.advance(EAGER_FOR);
    wait_for("the slow pace", || clock.sleeper_due_in(SLOW)).await;
    assert_eq!(pc.asked(), 2);

    clock.advance(SLOW / 2);
    assert!(ask_the_pc(&phone.link, &phone.client).await.is_err());
    wait_for("the next one, a whole wait after the press", || {
        clock.sleeper_due_in(SLOW)
    })
    .await;
    assert!(!clock.sleeper_due_in(EAGER) && !clock.sleeper_due_in(SLOW / 2));
    assert_eq!(pc.asked(), 3);
    assert_eq!(phone.band(), Some(Band::NotAdded { removed: false }));
}

#[tokio::test]
async fn access_off_and_another_version_read_as_themselves() {
    let mut pc = Pc::new(1).await;
    pc.answers(Err(LinkRefusal::AccessOff));
    let phone = Phone::new();
    phone.uses(&pc).await;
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
    phone.uses(&pc).await;
    wait_for("the endpoint", || {
        phone.link.state().endpoint == PhoneEndpointWord::Up
    })
    .await;
    // The dialer holds one receiver, a dial that waits for the front another.
    wait_for("a dial that waits", || {
        phone.link.may_dial.receiver_count() == 2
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
    phone.uses(&pc).await;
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
    phone.uses(&a).await;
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

    phone.uses(&b).await;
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
    let (id, addr) = (b.id.to_text(), b.addr.to_string());
    phone
        .change(move |link| link.set_pc(&id, "laptop", Some(&addr)))
        .await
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

    phone.uses(&a).await;
    let _on_a = a.serve().await;
    phone.connected().await;
    phone.change(PhoneLink::remove_pc).await.unwrap();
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
    phone.uses(&pc).await;
    let served = pc.serve().await;
    phone.connected().await;
    wait_for("the mark", || phone.connected_before()).await;
    let old = phone.id();

    pc.answers(Err(LinkRefusal::NotAdded));
    phone.change(PhoneLink::new_id).await.unwrap();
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
    phone
        .change(|link| link.set_pc(&"ab".repeat(32), "desk", None))
        .await
        .unwrap();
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
    phone.uses(&pc).await;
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

// ── one step, one snapshot, one order ──

/// The link file cannot be written: a folder is in its place.
fn break_saving(phone: &Phone) {
    let file = phone.dir.path().join("phone-link.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
}

#[tokio::test]
async fn a_change_that_cannot_be_saved_leaves_the_link_and_the_pages_copies_alone() {
    let mut a = Pc::new(1).await;
    let b = Pc::new(2).await;
    let phone = Phone::new();
    phone.uses(&a).await;
    let mut on_a = a.serve().await;
    phone.connected().await;
    wait_for("the mark", || phone.connected_before()).await;
    // Its save is over when the next writer had its turn.
    phone.change(|link| link.store.save_mark()).await;
    break_saving(&phone);

    let before = (phone.link.state(), phone.seen.seen());
    let (id, addr) = (b.id.to_text(), b.addr.to_string());
    let refused = phone.change(move |link| link.set_pc(&id, "b", Some(&addr)));
    assert!(refused.await.is_err());
    assert!(phone.change(PhoneLink::remove_pc).await.is_err());
    assert_eq!((phone.link.state(), phone.seen.seen()), before);
    assert_eq!(phone.client.state(), ConnectionState::Connected);
    on_a.tx
        .send(text(&AgentEvent::AgentListUpdated { agents: vec![] }))
        .await
        .unwrap();
    wait_for("the link still works", || {
        phone.seen.seen().iter().any(|line| line == "agent_list:0")
    })
    .await;
    assert_eq!(b.asked(), 0);
}

// Nobody asks for the state here: the page has to be told.
#[tokio::test]
async fn a_mark_that_could_not_be_saved_reaches_the_page_by_itself() {
    let mut pc = Pc::new(1).await;
    let phone = Phone::new();
    phone.uses(&pc).await;
    break_saving(&phone);
    let _served = pc.serve().await;
    wait_for("the page is told", || {
        let told = phone.told.0.lock().unwrap();
        let problem = told.last().and_then(|state| state.problem.clone());
        problem.is_some_and(|why| why.contains("could not be saved"))
    })
    .await;
}

#[tokio::test]
async fn a_same_network_search_that_cannot_start_reaches_the_page_and_goes_when_one_starts() {
    let phone = Phone::new();
    let told = |what: &'static str, problem: Option<&'static str>| {
        let told = phone.told.clone();
        wait_for(what, move || {
            told.0.lock().unwrap().last().is_some_and(|state| {
                state.endpoint == PhoneEndpointWord::Up
                    && match (&state.problem, problem) {
                        (Some(told), Some(why)) => told.contains(why),
                        (told, why) => told.is_none() && why.is_none(),
                    }
            })
        })
    };
    told("the endpoint", None).await;
    let endpoint = &phone.link.endpoint;
    endpoint.pretend_search_error(Some("no multicast socket"));
    told("the reason", Some("no multicast socket")).await;
    endpoint.pretend_search_error(None);
    told("a search that started", None).await;
}

// An attach of the page that found PC A right before the change must not leave the phone on A.
#[tokio::test]
async fn attaches_around_a_change_of_the_pc_end_at_the_new_one() {
    let mut a = Pc::new(1).await;
    let mut b = Pc::new(2).await;
    let phone = Phone::new();
    phone.uses(&a).await;
    let _on_a = a.serve().await;
    phone.connected().await;

    let (id, addr, client) = (b.id.to_text(), b.addr.to_string(), phone.client.clone());
    phone
        .change(move |link| {
            let store = link.store.clone();
            let pc = read_pc(&id, "b", Some(&addr)).unwrap();
            // As `set_pc`, with the page attaching while B is on disk and the phone still on A.
            store.change(Edit::Pc(pc), |written| {
                client.ensure_in_background();
                link.take_over(written);
                client.ensure_in_background();
            })
        })
        .await
        .unwrap();
    let _on_b = b.serve().await;
    phone.connected().await;
    assert_eq!(phone.client.ensure().await, Ok(()));
    assert_eq!((a.asked(), b.asked()), (1, 1));
}

#[tokio::test]
async fn the_page_hears_of_the_new_pc_after_everything_of_the_old_one_went() {
    let mut a = Pc::new(1).await;
    let mut b = Pc::new(2).await;
    let phone = Phone::new();
    phone.uses(&a).await;
    let _on_a = a.serve().await;
    phone.connected().await;

    // Asked in the very step that takes B over.
    let at_the_change = Arc::new(Mutex::new(None));
    let (seen, client, slot) = (
        phone.seen.clone(),
        phone.client.clone(),
        at_the_change.clone(),
    );
    let (id, addr) = (b.id.to_text(), b.addr.to_string());
    phone
        .change(move |link| {
            let pc = read_pc(&id, "b", Some(&addr)).unwrap();
            link.store.change(Edit::Pc(pc), |written| {
                let Written {
                    link: what,
                    take_over,
                } = written;
                let checked = Box::new(move || {
                    *slot.lock().unwrap() = Some((seen.seen(), client.status().state));
                    take_over();
                });
                link.take_over(Written {
                    link: what,
                    take_over: checked,
                });
            })
        })
        .await
        .unwrap();
    let (seen, state) = at_the_change.lock().unwrap().take().expect("it ran");
    assert_eq!(seen.last().map(String::as_str), Some("daemon_replaced"));
    assert_eq!(state, ConnectionState::Down);
    let _on_b = b.serve().await;
    phone.connected().await;
}

#[tokio::test]
async fn a_snapshot_never_mixes_the_new_key_with_the_old_endpoint_and_its_number_only_goes_up() {
    let phone = Phone::new();
    wait_for("the endpoint", || {
        phone.link.state().endpoint == PhoneEndpointWord::Up
    })
    .await;
    let old = phone.link.state();
    let between = phone
        .change(|link| {
            let mut between = None;
            link.store
                .new_key(|written| {
                    (written.take_over)();
                    // The endpoint has not heard of the key.
                    between = Some(link.state());
                    link.endpoint
                        .apply(want(&link.store.view(), link.loopback_only));
                })
                .unwrap();
            between.unwrap()
        })
        .await;
    assert_ne!(between.id, old.id);
    assert_eq!(between.endpoint, PhoneEndpointWord::Starting);
    assert!(between.version > old.version);

    wait_for("the new endpoint", || {
        phone.link.state().endpoint == PhoneEndpointWord::Up
    })
    .await;
    let last = phone.link.state();
    assert_eq!(
        phone.link.state(),
        last,
        "the same snapshot, the same number"
    );
    wait_for("the page has the last one", || {
        phone.told.0.lock().unwrap().last() == Some(&last)
    })
    .await;
    let told = phone.told.0.lock().unwrap();
    assert!(told.windows(2).all(|two| two[0].version < two[1].version));
}

// The PC takes the phone off right after it let it in for the first time, before the mark is on the disk.
#[tokio::test]
async fn a_refusal_right_after_the_first_connection_reads_as_removed() {
    let mut pc = Pc::new(1).await;
    let phone = Phone::new();
    phone.uses(&pc).await;
    // No writer gets its turn.
    let writing = phone.link.store.hold_writing();
    let served = pc.serve().await;
    phone.connected().await;
    pc.answers(Err(LinkRefusal::NotAdded));
    drop(served);
    phone.shows(Band::NotAdded { removed: true }).await;
    drop(writing);
}

#[tokio::test]
async fn the_words_of_android_reach_the_driver_in_their_order() {
    let mut pc = Pc::new(1).await;
    let phone = Phone::new();
    phone.uses(&pc).await;
    let _served = pc.serve().await;
    phone.connected().await;

    // The adapter's look at the networks is behind the words, so a return is still under way when the app leaves again.
    phone.link.front(false);
    phone.link.front(true);
    phone.link.front(false);
    assert!(!*phone.link.may_dial.borrow());
    // Heard after all of them: the driver's last word is that the app is away.
    phone.words_heard().await;
    assert!(
        !*phone.link.may_dial.borrow(),
        "the return before the last leaving opens nothing"
    );
    assert!(!phone.client.link.told_in_front().await);

    phone.link.front(true);
    wait_for("dials may begin", || *phone.link.may_dial.borrow()).await;
    assert!(phone.client.link.told_in_front().await);
}
