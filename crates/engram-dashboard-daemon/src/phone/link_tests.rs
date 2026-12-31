//! A phone over the real endpoint, end to end in one process: its own link-adapter endpoint on 127.0.0.1 dials this PC's by ID and address, and
//!   behind the door stands the daemon's connection server with the daemon's own command table. The phone here is raw link ends plus the
//!   protocol's messages — the phone's shell is not built yet.
//!
//! It stands outside `link/`, whose files name neither the agent crate nor the client's messages.
//!
//! Not here: what the server does with a cut phone frame by frame (`link/server/tests.rs`), the rights table (`super::tests`), the
//!   phone's retry rules, a relay, mDNS.
// ADR-0552, ADR-0553, ADR-0554

use engram_dashboard_agent::backend::stand_in::StandInHarnesses;
use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::profile::ProfileRegistry;
use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
use engram_dashboard_command::{
    CommandDecl, CommandEnvelope, CommandReply, DeadlineClass, ErrorCode, RequestId as BusRequestId,
};
use engram_dashboard_protocol::handshake::AuthFrame;
use engram_dashboard_protocol::{
    AgentCommand, AgentEvent, OwnerToken, PeerState as AppState, RequestId, Secret as Token,
    PROTOCOL_VERSION,
};
use engram_dashboard_transport::{Frame as LinkFrame, LinkRead};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use engram_dashboard_protocol::{PHONE_LINK_MAX_MESSAGE_BYTES, PHONE_LINK_PROTOCOL};
use engram_dashboard_transport::iroh::{
    dial_address, Helper, IrohAcceptPolicy, IrohConfig, IrohEndpoint, IrohListener, IrohProtocol,
};
use engram_dashboard_transport::{
    Close, DialFailure, Dialer, LinkRefusal, LinkRx, LinkTx, SystemClock,
};
use serde_json::{json, Value};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::agent_conn::AgentConnections;
use crate::ask_user::fakes::{next_dialog, FakeDialogs, FakeLanguage, Shown};
use crate::ask_user::AppRoute;
use crate::command_delivery::{BusSweeper, Caller, CommandBus, CommandDeliveries};
use crate::command_roster::CommandRoster;
use crate::conn_port::{ConnOrigin, ConnectionHandlerFactory, Frame, FrameFanout, FrameSink};
use crate::connection_core::MultiViewState;
use crate::control::commands::{
    call_daemon_command, make_daemon_table, DaemonLocalCommands, NoLibrary, NoUsageLimits,
};
use crate::control::mcp_server::{CommandTableSlot, MessagingSlot, RosterBroadcastSlot};
use crate::control::registry::{BoundIdentity, ControlRegistry};
use crate::link::client::Phones;
use crate::link::peer::approvals::Approvals;
use crate::link::peer::book::Online;
use crate::link::peer::commands::{AppPeerState, PeerCommands};
use crate::link::peer::id::PeerId;
use crate::link::peer::runtime::tests::{
    bring_ups, dials, has_link, hold_actor, hold_write, is_up, let_in, online_of, settled,
    unlist_unmarked, wait_online, wait_restarted, wait_until, PATIENCE,
};
use crate::link::peer::runtime::{PeerLink, PhoneRow};
use crate::link::peer::store::{NotRunning, PeerError};
use crate::link::peer::testing::{
    entry, free_port, quiet, start_test_link_with, test_pc, Locks, TempDir,
};
use crate::link::peer::trusted::{NetworkPatch, NetworkSettings};
use crate::link::peer::wire;
use crate::link::server::{ConnRegistry, KeepaliveConfig, Server};
use crate::peer_state::PeerStateHub;
use crate::phone::tests::{a_harness, MemStore};
use crate::test_doubles::{fake_terminals, frame_channel, FakeFrameSink};

const AGENT: BoundIdentity = BoundIdentity {
    agent_id: uuid::Uuid::nil(),
    epoch: 0,
};

// ── this PC: the peer link, the command table and the connection server, wired as the daemon wires them ──

struct Pc {
    _dir: TempDir,
    link: PeerLink,
    id: PeerId,
    addr: SocketAddr,
    phones: Phones,
    server: Arc<Server>,
    factory: Arc<AgentConnections>,
    manager: Arc<AgentManager>,
    table: Arc<CommandTableSlot>,
    bus: CommandBus,
    _sweeper: BusSweeper,
    hub: Arc<PeerStateHub>,
    dialogs: std::sync::mpsc::Receiver<Shown>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Pc {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Pc {
    /// External direct is on, on a port of its own, and nothing may link yet; the door is not bound.
    async fn unbound() -> Self {
        let dir = TempDir::new();
        let phones = Phones::default();
        let link = start_test_link_with(
            dir.path(),
            &Locks::default(),
            &Arc::default(),
            None,
            Arc::new(SystemClock),
            phones.clone(),
        )
        .await;
        let port = free_port();
        link.set_network(NetworkSettings {
            enabled: false,
            ..quiet(port)
        })
        .unwrap();
        let id = link.ensure_identity().unwrap();

        let conns = ConnRegistry::new();
        let manager = Arc::new(
            AgentManager::new(
                Arc::new(crate::status_fanout::DaemonStatusSink::new(Arc::new(
                    conns.clone(),
                ))),
                Arc::new(ProfileRegistry::new(Arc::new(MemStore::default()))),
                Arc::new(SessionTracker::new(
                    TrackerConfig::default(),
                    Arc::new(|_, _| {}),
                )),
            )
            .with_harnesses(Arc::new(StandInHarnesses)),
        );
        let hub = PeerStateHub::new();
        let slot = Arc::new(std::sync::OnceLock::new());
        let _ = slot.set(link.clone());
        let (fake_dialogs, dialogs) = FakeDialogs::new();
        let approvals = Approvals::start(
            slot,
            fake_dialogs,
            hub.clone(),
            Arc::new(FakeLanguage::default()),
            Arc::new(SystemClock),
            &tokio::runtime::Handle::current(),
        );
        let multiview = MultiViewState::new();
        let table = Arc::new(CommandTableSlot::new());
        table.set(Arc::new(
            make_daemon_table(
                manager.clone(),
                Arc::new(RosterBroadcastSlot::new()),
                Arc::new(multiview.clone()),
                Arc::new(NoUsageLimits),
                Arc::new(NoLibrary),
                Arc::new(StandInHarnesses),
                Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
                    "no runtime store in this assembly",
                )),
            )
            .with_peer(PeerCommands::new(approvals.clone())),
        ));
        hub.bind(Arc::new(AppPeerState::new(approvals.clone())));
        let tasks = vec![
            tokio::spawn(hub.clone().run()),
            tokio::spawn(crate::peer_state::forward(hub.clone(), approvals.changes())),
            tokio::spawn(crate::peer_state::forward(hub.clone(), link.changes())),
        ];
        let (bus, sweeper) = CommandBus::new(
            CommandRoster::new(),
            CommandDeliveries::new(),
            Arc::new(DaemonLocalCommands::new(table.clone())),
        );
        let fanout: Arc<dyn FrameFanout> = Arc::new(conns.clone());
        let factory = Arc::new(AgentConnections::new(
            manager.clone(),
            fake_terminals(&Arc::default(), fanout.clone()),
            multiview,
            fanout,
            Arc::new(ControlRegistry::new()),
            Arc::new(MessagingSlot::new()),
            bus.roster().clone(),
            bus.deliveries().clone(),
            Arc::clone(bus.locals()),
            crate::usage_service::fakes::idle_service(),
            hub.clone(),
            watch::channel(false).0,
            phones.admissions.clone(),
        ));
        let server = Server::new(
            Arc::new(SystemClock),
            conns,
            factory.clone(),
            "the PC app's token",
            PROTOCOL_VERSION,
            KeepaliveConfig::default(),
            crate::account_gate::fakes::gate(None),
            phones.admissions.clone(),
        );
        Self {
            _dir: dir,
            link,
            id,
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            phones,
            server,
            factory,
            manager,
            table,
            bus,
            _sweeper: sweeper,
            hub,
            dialogs,
            tasks,
        }
    }

    async fn new() -> Self {
        let pc = Self::unbound().await;
        pc.phones.door.bind(pc.server.clone());
        pc
    }

    /// Phone access on, `phone` listed, the endpoint up.
    async fn letting_in(phone: &Phone) -> Self {
        let pc = Self::new().await;
        pc.person("phone.setAccess", json!({ "enabled": true }));
        pc.add(phone);
        pc.up().await;
        pc
    }

    async fn up(&self) {
        wait_until(&self.link, "endpoint up", PATIENCE, is_up).await;
    }

    fn add(&self, phone: &Phone) {
        self.person(
            "phone.add",
            json!({ "id": phone.id.to_text(), "name": "pixel" }),
        );
    }

    fn call(&self, name: &str, mut args: Value, caller: Caller) -> Value {
        let table = self.table.get().expect("table").clone();
        call_daemon_command(&table, name, &mut args, "test", caller)
            .expect("a daemon command")
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The person at the PC, in the app.
    fn person(&self, name: &str, args: Value) -> Value {
        self.call(name, args, Caller::Shell(900))
    }

    fn phone_row(&self, phone: &Phone) -> Option<PhoneRow> {
        self.link
            .snapshot()
            .phones
            .into_iter()
            .find(|row| row.phone.id == phone.id)
    }

    async fn wait_connected(&self, phone: &Phone, connected: bool) {
        wait_until(&self.link, "the phone's row", PATIENCE, |s| {
            s.phones
                .iter()
                .any(|row| row.phone.id == phone.id && row.connected == connected)
        })
        .await;
    }

    /// Whether other PCs may link.
    fn pcs(&self, on: bool) {
        self.link
            .patch_network(&NetworkPatch {
                enabled: Some(on),
                ..NetworkPatch::default()
            })
            .unwrap();
    }

    /// The accept gate has let in one link more than `before`.
    async fn wait_let_in(&self, before: u64) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while let_in(&self.link) == before {
            assert!(tokio::time::Instant::now() < deadline, "never let in");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn stop(self) {
        self.link.stop().await;
    }
}

// ── a phone ──

struct Phone {
    endpoint: IrohEndpoint,
    _listener: IrohListener,
    id: PeerId,
}

/// Why a try did not get through: what the PC said, or `None` = it was not reached.
type Refused = Option<LinkRefusal>;

impl Phone {
    async fn new(n: u8) -> Self {
        let config = IrohConfig {
            secret_key: [n; 32],
            protocols: Vec::new(),
            listen_port: 0,
            loopback_only: true,
            relay: Helper::Disabled,
            address_lookup: Helper::Disabled,
            lan: None,
        };
        let accept = IrohAcceptPolicy {
            accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Err(LinkRefusal::NotAccepted)),
            handshake_timeout: PATIENCE,
            stream_accept_timeout: PATIENCE,
            max_pending: 1,
        };
        let (endpoint, listener) = IrohEndpoint::bind(config, accept, Arc::new(SystemClock))
            .await
            .unwrap();
        Self {
            id: PeerId::from_bytes(endpoint.id()),
            endpoint,
            _listener: listener,
        }
    }

    /// The link alone, on `protocol`: nothing said yet.
    async fn dial_on(
        &self,
        protocol: IrohProtocol,
        id: PeerId,
        addr: SocketAddr,
    ) -> Result<Line, Refused> {
        let target = dial_address(id.as_bytes(), &[addr]);
        let dialer = self.endpoint.dialer(protocol);
        let dialed = tokio::time::timeout(PATIENCE, dialer.dial(&target))
            .await
            .expect("the dial ends");
        match dialed {
            Ok((tx, rx)) => Ok(Line { tx, rx }),
            Err(DialFailure::Refused { code, reason }) => Err(LinkRefusal::read(code, &reason)),
            Err(DialFailure::Unreachable(why)) => {
                Err(why.going_away.then_some(LinkRefusal::GoingAway))
            }
        }
    }

    async fn dial(&self, pc: &Pc) -> Result<Line, Refused> {
        self.dial_on(phone_protocol(), pc.id, pc.addr).await
    }

    /// Dials, says the first frame with an empty token and waits for the greeting.
    async fn connect(&self, pc: &Pc) -> Result<Line, Refused> {
        let mut line = self.dial(pc).await?;
        line.auth().await;
        match line.next().await? {
            AgentEvent::Hello { .. } => Ok(line),
            other => panic!("expected the greeting: {other:?}"),
        }
    }

    /// What another PC with this key is told; `None` = it does not get as far as an answer.
    async fn refused_as_a_pc(&self, pc: &Pc) -> Refused {
        match self.dial_on(peer_protocol(), pc.id, pc.addr).await {
            Ok(mut line) => line.end().await,
            Err(why) => why,
        }
    }

    async fn refused(&self, pc: &Pc) -> LinkRefusal {
        match self.connect(pc).await {
            Ok(_) => panic!("the phone was let in"),
            Err(why) => why.expect("the PC answered"),
        }
    }
}

struct Line {
    tx: Box<dyn LinkTx>,
    rx: Box<dyn LinkRx>,
}

impl Line {
    async fn say(&mut self, text: String) {
        // A link the PC closed takes no more; the reading side says why.
        let _ = self.tx.send(LinkFrame::Text(text)).await;
    }

    async fn auth(&mut self) {
        let first = AuthFrame::Auth {
            token: Token::new(""),
            protocol_version: PROTOCOL_VERSION,
        };
        self.say(serde_json::to_string(&first).unwrap()).await;
    }

    async fn send(&mut self, command: &AgentCommand) {
        self.say(serde_json::to_string(command).unwrap()).await;
    }

    async fn next(&mut self) -> Result<AgentEvent, Refused> {
        loop {
            let read = tokio::time::timeout(PATIENCE, self.rx.recv())
                .await
                .expect("a frame or the end of the link");
            match read {
                Ok(LinkRead::Frame(LinkFrame::Text(text))) => {
                    return Ok(serde_json::from_str(&text).expect("an event"))
                }
                Ok(LinkRead::Frame(_)) => {}
                Ok(LinkRead::Closed(close)) => {
                    return Err(close.and_then(|c| LinkRefusal::read(c.code, &c.reason)))
                }
                Err(_) => return Err(None),
            }
        }
    }

    /// The first event `pick` takes, skipping the others.
    async fn until<T>(&mut self, pick: impl Fn(AgentEvent) -> Option<T>) -> T {
        loop {
            let event = self.next().await.expect("the link is up");
            if let Some(found) = pick(event) {
                return found;
            }
        }
    }

    async fn command(&mut self, name: &str, args: Value) -> CommandReply {
        self.send(&command(name, args)).await;
        self.until(|event| match event {
            AgentEvent::CommandReply { reply } => {
                Some(serde_json::from_str(reply.get()).expect("a reply"))
            }
            _ => None,
        })
        .await
    }

    /// Reads to the end of the link.
    async fn end(&mut self) -> Refused {
        loop {
            if let Err(why) = self.next().await {
                return why;
            }
        }
    }
}

fn phone_protocol() -> IrohProtocol {
    IrohProtocol {
        alpn: PHONE_LINK_PROTOCOL.to_vec(),
        max_payload: PHONE_LINK_MAX_MESSAGE_BYTES,
    }
}

fn peer_protocol() -> IrohProtocol {
    IrohProtocol {
        alpn: wire::ALPN.to_vec(),
        max_payload: wire::MAX_FRAME_BYTES,
    }
}

fn rid() -> RequestId {
    RequestId(uuid::Uuid::new_v4())
}

fn command(name: &str, args: Value) -> AgentCommand {
    let envelope = CommandEnvelope {
        name: name.to_string(),
        request_id: BusRequestId::new(),
        owner: engram_dashboard_command::OwnerToken::new(""),
        proto_ver: 1,
        args,
    };
    AgentCommand::Command {
        envelope: serde_json::value::to_raw_value(&envelope).unwrap(),
    }
}

fn subscribe() -> AgentCommand {
    AgentCommand::PeerSubscribe {
        subscribed: true,
        agents: true,
    }
}

fn register_tab_create() -> AgentCommand {
    let decls = vec![CommandDecl {
        name: "tab.create".to_string(),
        help: "{}".to_string(),
        agent_args: Vec::new(),
        deadline: DeadlineClass::Ordinary,
    }];
    AgentCommand::RegisterCommands {
        owner: OwnerToken::new("shell"),
        decls: serde_json::value::to_raw_value(&decls).unwrap(),
        catalog_version: 1,
        request_id: rid(),
    }
}

/// One start of work: it makes an agent, which can be counted, and no process.
fn start() -> AgentCommand {
    AgentCommand::CreateProfile {
        name: "started".into(),
        cwd: "C:/work/started".into(),
        env: Vec::new(),
        auto_restore: false,
        launch: a_harness(),
        request_id: rid(),
    }
}

// ── the story ──

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_asks_is_added_works_and_is_removed() {
    let phone = Phone::new(41).await;
    let pc = Pc::new().await;
    pc.person("phone.setAccess", json!({ "enabled": true }));
    pc.up().await;
    assert!(!pc.link.snapshot().network.unwrap().pcs_may_link());

    assert_eq!(phone.refused(&pc).await, LinkRefusal::NotAdded);
    let asking = pc.person("phone.list", json!({}));
    assert_eq!(asking["id"], pc.id.to_text());
    assert_eq!(asking["knocks"][0]["kind"], "phone");
    assert_eq!(asking["knocks"][0]["id"], phone.id.to_text());

    pc.add(&phone);
    assert!(pc.link.snapshot().knocks.is_empty(), "the row went");
    let mut line = phone.connect(&pc).await.expect("let in");
    pc.wait_connected(&phone, true).await;
    assert!(pc.phone_row(&phone).unwrap().last_connected_ms.is_some());
    let listed = line.command("agent.list", json!({})).await;
    assert_eq!(listed.outcome.unwrap()["agents"], json!([]));
    let own = line.command("phone.list", json!({})).await.outcome.unwrap();
    assert_eq!(own["phones"][0]["connected"], true);
    let refused = line
        .command("phone.setAccess", json!({ "enabled": false }))
        .await
        .outcome
        .expect_err("for the person at the PC");
    assert_eq!(refused.code(), ErrorCode::Unsupported);

    let removed = pc.person("phone.remove", json!({ "name": "pixel" }));
    assert_eq!(removed["saved"], true);
    line.end().await;
    assert_eq!(pc.link.snapshot().phones, []);
    assert_eq!(phone.refused(&pc).await, LinkRefusal::NotAdded);
    pc.stop().await;
}

/// ADR-0554 decision 1: only a listed phone is told that access is off; a stranger gets the answer it always gets and makes no row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn access_off_cuts_a_phone_tells_it_why_and_tells_a_stranger_nothing() {
    let (phone, stranger) = (Phone::new(42).await, Phone::new(43).await);
    let pc = Pc::letting_in(&phone).await;
    // Another PC may link, so the endpoint stays up without the phones.
    pc.link
        .patch_network(&NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        })
        .unwrap();
    let mut line = phone.connect(&pc).await.expect("let in");
    let before = bring_ups(&pc.link);

    pc.call(
        "phone.setAccess",
        json!({ "enabled": false }),
        Caller::Agent(AGENT),
    );
    line.end().await;
    assert_eq!(phone.refused(&pc).await, LinkRefusal::AccessOff);
    assert_eq!(stranger.refused(&pc).await, LinkRefusal::NotAdded);
    let seen = pc.link.snapshot();
    assert!(seen.knocks.is_empty(), "{:?}", seen.knocks);
    assert!(!seen.phones[0].connected && is_up(&seen));

    pc.person("phone.setAccess", json!({ "enabled": true }));
    phone.connect(&pc).await.expect("let in again");
    assert_eq!(bring_ups(&pc.link), before, "the endpoint ran all along");
    pc.stop().await;
}

/// Each protocol asks its own list, and a key of the other list makes no row — it could not be added.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pcs_key_passes_nothing_as_a_phone_and_a_phones_key_nothing_as_a_pc() {
    let (phone, other_pc) = (Phone::new(44).await, Phone::new(45).await);
    let pc = Pc::letting_in(&phone).await;
    pc.link
        .patch_network(&NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        })
        .unwrap();
    pc.link.add(entry(other_pc.id, "office", None)).unwrap();
    settled(&pc.link).await;

    assert_eq!(other_pc.refused(&pc).await, LinkRefusal::NotAdded);
    assert_eq!(
        phone.refused_as_a_pc(&pc).await,
        Some(LinkRefusal::NotAccepted)
    );
    assert!(pc.link.snapshot().knocks.is_empty());
    phone.connect(&pc).await.expect("its own protocol");
    pc.stop().await;
}

/// ADR-0552 decision 2: before the server is there, and once its stop began, a phone is told to come back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_is_told_going_away_before_the_door_is_bound_and_after_the_stop_began() {
    let phone = Phone::new(46).await;
    let pc = Pc::unbound().await;
    pc.person("phone.setAccess", json!({ "enabled": true }));
    pc.add(&phone);
    pc.up().await;
    assert_eq!(phone.refused(&pc).await, LinkRefusal::GoingAway);
    pc.phones.door.bind(pc.server.clone());
    let mut line = phone.connect(&pc).await.expect("let in");

    pc.phones.admissions.close();
    line.end().await;
    assert_eq!(phone.refused(&pc).await, LinkRefusal::GoingAway);
    pc.stop().await;
}

// ── PCs off with phones on ──

/// The endpoint that runs for phones alone does not speak the PCs' protocol — from its start, and again once PCs were switched off: another PC fails
///   in the TLS handshake and is told nothing, not even "going away".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pcs_protocol_is_offered_only_while_pcs_may_link() {
    let (phone, other_pc) = (Phone::new(57).await, Phone::new(58).await);
    let pc = Pc::letting_in(&phone).await;
    phone.connect(&pc).await.expect("the endpoint is reached");
    assert_eq!(other_pc.refused_as_a_pc(&pc).await, None);
    pc.pcs(true);
    settled(&pc.link).await;
    assert_eq!(
        other_pc.refused_as_a_pc(&pc).await,
        Some(LinkRefusal::NotAccepted)
    );
    pc.pcs(false);
    settled(&pc.link).await;
    assert_eq!(other_pc.refused_as_a_pc(&pc).await, None);
    phone.connect(&pc).await.expect("the phones' stays offered");
    pc.stop().await;
}

/// The gate let a PC's link in, and before the actor takes it the switch goes off and on, or the PC is removed and added again: that link is dropped,
///   never answered. The next dial is a decision of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pcs_link_let_in_before_an_off_or_a_removal_is_not_taken_afterwards() {
    let (phone, other_pc) = (Phone::new(59).await, Phone::new(60).await);
    let pc = Pc::letting_in(&phone).await;
    pc.pcs(true);
    pc.link.add(entry(other_pc.id, "office", None)).unwrap();
    settled(&pc.link).await;
    let hello = wire::encode_text(&wire::PeerMsg::Hello {
        protocol_version: wire::PEER_WIRE_VERSION,
        instance: wire::Instance::from_u128(7),
    })
    .unwrap();
    type End = fn(&Pc, &Phone);
    let off_and_on: End = |pc, _| {
        pc.pcs(false);
        pc.pcs(true);
    };
    let removed_and_added: End = |pc, other_pc| {
        pc.link.remove(&other_pc.id).unwrap();
        pc.link.add(entry(other_pc.id, "office", None)).unwrap();
    };
    let nothing: End = |_, _| {};
    for (end, answered) in [
        (off_and_on, false),
        (removed_and_added, false),
        (nothing, true),
    ] {
        let go_on = hold_actor(&pc.link).await;
        let before = let_in(&pc.link);
        let mut line = other_pc
            .dial_on(peer_protocol(), pc.id, pc.addr)
            .await
            .expect("the gate lets it in");
        pc.wait_let_in(before).await;
        end(&pc, &other_pc);
        go_on.send(()).unwrap();
        line.say(hello.clone()).await;
        let read = tokio::time::timeout(PATIENCE, line.rx.recv())
            .await
            .expect("an answer or the end of the link");
        assert_eq!(matches!(read, Ok(LinkRead::Frame(_))), answered, "{read:?}");
        settled(&pc.link).await;
    }
    pc.stop().await;
}

/// Rows of a kind are shown only while that kind may connect: a row offers to add what could not come in then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_row_is_shown_only_while_its_kind_may_connect() {
    let (phone, stranger) = (Phone::new(61).await, Phone::new(62).await);
    let pc = Pc::letting_in(&phone).await;
    pc.pcs(true);
    settled(&pc.link).await;
    assert_eq!(stranger.refused(&pc).await, LinkRefusal::NotAdded);
    assert_eq!(
        stranger.refused_as_a_pc(&pc).await,
        Some(LinkRefusal::NotAccepted)
    );
    let kinds = || {
        let listed = pc.person("peer.list", json!({}));
        let mut kinds: Vec<String> = listed["knocks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["kind"].as_str().unwrap().to_string())
            .collect();
        kinds.sort();
        kinds
    };
    assert_eq!(kinds(), ["pc", "phone"]);
    pc.person("phone.setAccess", json!({ "enabled": false }));
    assert_eq!(kinds(), ["pc"]);
    assert_eq!(pc.person("phone.list", json!({}))["knocks"], json!([]));
    pc.person("phone.setAccess", json!({ "enabled": true }));
    pc.pcs(false);
    assert_eq!(kinds(), ["phone"]);
    pc.stop().await;
}

/// ADR-0552 decision 5: for the PCs it is as if the endpoint ended — links closed, nothing dialed, no rows, and the other PC reads
///   "offline", not "waiting to be added" — while the endpoint and the phone's link go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pcs_off_with_phones_on_ends_the_pcs_links_and_leaves_the_phones() {
    let phone = Phone::new(47).await;
    let a = Pc::letting_in(&phone).await;
    let db = TempDir::new();
    let (b, b_id, b_addr) = test_pc(&db, None).await;
    let pcs = |on: bool| {
        a.link
            .patch_network(&NetworkPatch {
                enabled: Some(on),
                ..NetworkPatch::default()
            })
            .unwrap();
    };
    pcs(true);
    a.link.add(entry(b_id, "bee", Some(b_addr))).unwrap();
    b.add(entry(a.id, "ay", Some(a.addr))).unwrap();
    wait_online(&a.link, &b_id).await;
    let mut line = phone.connect(&a).await.expect("let in");
    let before = bring_ups(&a.link);

    pcs(false);
    wait_until(&b, "B sees A gone", Duration::from_secs(10), |s| {
        online_of(s, &a.id) != Some(Online::Online)
    })
    .await;
    settled(&a.link).await;
    assert_eq!(online_of(&a.link.snapshot(), &b_id), Some(Online::Offline));
    let (a_dials, b_dials) = (dials(&a.link, &b_id), dials(&b, &a.id));
    // B dials again on its own backoff; two more tries of B are the time A had to dial, to refuse with a reason or to make a row.
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while dials(&b, &a.id) < b_dials + 2 {
        assert!(tokio::time::Instant::now() < deadline, "B never dialed");
        assert_ne!(online_of(&b.snapshot(), &a.id), Some(Online::Refused));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(online_of(&b.snapshot(), &a.id), Some(Online::Offline));
    assert_eq!(dials(&a.link, &b_id), a_dials, "A dials nobody");
    let seen = a.link.snapshot();
    assert!(seen.knocks.is_empty() && is_up(&seen), "{seen:?}");
    let redial = {
        let link = a.link.clone();
        tokio::task::spawn_blocking(move || link.redial(&b_id))
    };
    assert_eq!(
        redial.await.unwrap(),
        Err(PeerError::NotRunning(NotRunning::Off))
    );
    line.command("agent.list", json!({}))
        .await
        .outcome
        .expect("the phone's link went on");

    pcs(true);
    wait_online(&a.link, &b_id).await;
    line.command("agent.list", json!({}))
        .await
        .outcome
        .expect("and still does");
    assert_eq!(bring_ups(&a.link), before, "one endpoint all along");
    a.stop().await;
    b.stop().await;
}

// ── the mark ──

/// ★Whatever takes a phone's rights away, nothing it had queued starts after it★ — with the phone still there and with the phone gone.
#[test]
fn nothing_a_phone_queued_starts_after_its_rights_ended() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum End {
        Nothing,
        Remove,
        AccessOff,
        Restart,
        Stop,
    }
    for (end, hang_up) in [
        (End::Nothing, false),
        (End::Remove, false),
        (End::Remove, true),
        (End::AccessOff, false),
        (End::Restart, false),
        (End::Stop, true),
    ] {
        // One blocking thread, held: every start waits for it.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let phone = Phone::new(49).await;
            let pc = Pc::letting_in(&phone).await;
            let mut line = phone.connect(&pc).await.expect("let in");
            pc.wait_connected(&phone, true).await;
            let (release, held) = std::sync::mpsc::channel::<()>();
            let occupied = tokio::task::spawn_blocking(move || {
                let _ = held.recv();
            });
            for _ in 0..80 {
                line.send(&start()).await;
            }
            // Refused for want of room: everything before it stands in the queue.
            line.until(|event| matches!(event, AgentEvent::Error { .. }).then_some(()))
                .await;
            assert_eq!(pc.manager.agent_snapshots().len(), 0);
            if hang_up {
                drop(line);
                phone.endpoint.close().await;
                let deadline = tokio::time::Instant::now() + PATIENCE;
                while has_link(&pc.link, &phone.id) {
                    assert!(tokio::time::Instant::now() < deadline, "the link stays");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
            assert_eq!(pc.phones.admissions.open_of(&phone.id), 1);

            match end {
                End::Nothing => {}
                End::Remove => {
                    pc.person("phone.remove", json!({ "id": phone.id.to_text() }));
                }
                End::AccessOff => {
                    pc.person("phone.setAccess", json!({ "enabled": false }));
                }
                End::Restart => {
                    pc.person(
                        "peer.setNetwork",
                        json!({ "port": free_port().to_string() }),
                    );
                }
                End::Stop => pc.link.stop().await,
            }
            drop(release);
            occupied.await.unwrap();
            if end == End::Nothing {
                let deadline = tokio::time::Instant::now() + PATIENCE;
                while pc.manager.agent_snapshots().len() < 60 {
                    assert!(tokio::time::Instant::now() < deadline, "it was let work");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            } else {
                let deadline = tokio::time::Instant::now() + PATIENCE;
                while pc.phones.admissions.open_of(&phone.id) > 0 {
                    assert!(tokio::time::Instant::now() < deadline, "a body still waits");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                assert_eq!(
                    pc.manager.agent_snapshots().len(),
                    0,
                    "{end:?}, hung up: {hang_up}"
                );
            }
            pc.stop().await;
        });
    }
}

/// A removal between the gate and the greeting: the link is accepted, the phone says its first frame after it was removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_removed_between_the_gate_and_the_greeting_is_never_greeted() {
    let phone = Phone::new(50).await;
    let pc = Pc::letting_in(&phone).await;
    let mut line = phone.dial(&pc).await.expect("the gate let it in");
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while pc.phones.admissions.open_of(&phone.id) == 0 {
        assert!(tokio::time::Instant::now() < deadline, "never accepted");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pc.person("phone.remove", json!({ "name": "pixel" }));
    line.auth().await;
    assert!(line.next().await.is_err(), "closed, no greeting");
    assert_eq!(pc.phones.admissions.open_of(&phone.id), 0);
    pc.stop().await;
}

/// The gate said yes and the link waits for the actor; a removal and an add, or an off and an on, run wholly in between. That yes was for the phone as it
///   was before: the link ends ungreeted with the reason, and the phone's next dial is let in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_the_gate_let_in_does_not_survive_a_removal_or_an_off_undone_since() {
    let phone = Phone::new(63).await;
    let pc = Pc::letting_in(&phone).await;
    // The endpoint stays wanted without the phones.
    pc.pcs(true);
    settled(&pc.link).await;
    type End = fn(&Pc, &Phone);
    let removed_and_added: End = |pc, phone| {
        pc.person("phone.remove", json!({ "name": "pixel" }));
        pc.add(phone);
    };
    let off_and_on: End = |pc, _| {
        pc.person("phone.setAccess", json!({ "enabled": false }));
        pc.person("phone.setAccess", json!({ "enabled": true }));
    };
    for (end, why) in [
        (removed_and_added, LinkRefusal::NotAdded),
        (off_and_on, LinkRefusal::AccessOff),
    ] {
        let go_on = hold_actor(&pc.link).await;
        let before = let_in(&pc.link);
        let mut line = phone.dial(&pc).await.expect("the gate lets it in");
        pc.wait_let_in(before).await;
        assert_eq!(
            pc.phones.admissions.open_of(&phone.id),
            1,
            "entered by then"
        );
        end(&pc, &phone);
        go_on.send(()).unwrap();
        line.auth().await;
        assert_eq!(
            line.next().await.map(|event| format!("{event:?}")),
            Err(Some(why))
        );
        phone.connect(&pc).await.expect("a decision of its own");
    }
    pc.stop().await;
}

/// What a phone on an endpoint that is to go down sees, from the moment that is decided and before anything is written: its link ends, and nobody
///   gets in. A write that fails opens the gate of the same endpoint again; one that succeeds leaves it shut until the endpoint is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endpoint_on_its_way_out_lets_nobody_in() {
    let phone = Phone::new(64).await;
    let mut pc = Pc::letting_in(&phone).await;
    let before = bring_ups(&pc.link);
    let file = std::fs::read(pc._dir.list_file()).unwrap();
    let port = free_port();
    let change = |pc: &Pc| {
        let link = pc.link.clone();
        tokio::task::spawn_blocking(move || {
            link.patch_network(&NetworkPatch {
                port: Some(Some(port)),
                ..NetworkPatch::default()
            })
        })
    };
    for fails in [true, false] {
        let mut line = phone.connect(&pc).await.expect("let in");
        let mut held = hold_write(&pc.link);
        let changing = change(&pc);
        held.reached().await;
        assert_eq!(pc.phones.admissions.uncut_of(&phone.id), 0, "cut by then");
        line.end().await;
        assert_eq!(phone.refused(&pc).await, LinkRefusal::GoingAway);
        assert_eq!(
            std::fs::read(pc._dir.list_file()).unwrap(),
            file,
            "not written yet"
        );
        if fails {
            std::fs::write(pc._dir.list_file(), r#"{"version":3}"#).unwrap();
            held.release();
            assert!(changing.await.unwrap().is_err());
            std::fs::write(pc._dir.list_file(), &file).unwrap();
        } else {
            // The actor has not looked yet when the change is through.
            let go_on = hold_actor(&pc.link).await;
            held.release();
            changing.await.unwrap().unwrap();
            assert_eq!(phone.refused(&pc).await, LinkRefusal::GoingAway);
            assert_eq!(bring_ups(&pc.link), before, "the old endpoint all along");
            go_on.send(()).unwrap();
        }
    }
    wait_restarted(&pc.link, before).await;
    pc.up().await;
    pc.addr = SocketAddr::from(([127, 0, 0, 1], port));
    phone.connect(&pc).await.expect("the new endpoint's gate");
    pc.stop().await;
}

/// A new key ends the endpoint as a new port does: the connected phone is cut and nobody gets in before the old key is replaced. The phone is
///   still on the list then, and gets in once it knows the new ID.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_key_cuts_the_phones_before_it_is_written() {
    let phone = Phone::new(65).await;
    let mut pc = Pc::letting_in(&phone).await;
    let mut line = phone.connect(&pc).await.expect("let in");
    let key = std::fs::read(pc._dir.key_file()).unwrap();
    let before = bring_ups(&pc.link);
    let mut held = hold_write(&pc.link);
    let regenerating = {
        let link = pc.link.clone();
        tokio::task::spawn_blocking(move || link.regenerate())
    };
    held.reached().await;
    assert_eq!(pc.phones.admissions.uncut_of(&phone.id), 0, "cut by then");
    line.end().await;
    assert_eq!(phone.refused(&pc).await, LinkRefusal::GoingAway);
    assert_eq!(std::fs::read(pc._dir.key_file()).unwrap(), key);
    held.release();
    let made = regenerating.await.unwrap().unwrap();
    assert_ne!(made.id, pc.id);
    wait_restarted(&pc.link, before).await;
    pc.up().await;
    pc.id = made.id;
    phone.connect(&pc).await.expect("let in under the new ID");
    pc.stop().await;
}

/// ADR-0552 decision 6: a removal and access off cut the phone while the file still has it — whatever becomes of the write.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_is_cut_before_the_list_is_written() {
    let phone = Phone::new(66).await;
    let pc = Pc::letting_in(&phone).await;
    // The endpoint stays wanted without the phones.
    pc.pcs(true);
    settled(&pc.link).await;
    let access_on = r#"phone_access\":true"#.to_string();
    for (remove, kept, why) in [
        (false, access_on, LinkRefusal::AccessOff),
        (true, phone.id.to_text(), LinkRefusal::NotAdded),
    ] {
        pc.person("phone.setAccess", json!({ "enabled": true }));
        let mut line = phone.connect(&pc).await.expect("let in");
        let mut held = hold_write(&pc.link);
        let (link, id) = (pc.link.clone(), phone.id);
        let cutting = tokio::task::spawn_blocking(move || match remove {
            true => link.remove_phone(&id).unwrap().saved,
            false => link.switch_phones_off().unwrap(),
        });
        held.reached().await;
        assert_eq!(pc.phones.admissions.uncut_of(&phone.id), 0, "cut by then");
        line.end().await;
        assert_eq!(phone.refused(&pc).await, why);
        let file = std::fs::read_to_string(pc._dir.list_file()).unwrap();
        assert!(file.contains(&kept), "still in the file: {file}");
        held.release();
        cutting.await.unwrap().unwrap();
        let file = std::fs::read_to_string(pc._dir.list_file()).unwrap();
        assert!(!file.contains(&kept), "{file}");
    }
    pc.stop().await;
}

/// The list is asked again at the door — a removal whose mark went by before the admission was made is caught there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_door_asks_the_list_again() {
    let phone = Phone::new(51).await;
    let pc = Pc::letting_in(&phone).await;
    let mut line = phone.dial(&pc).await.expect("the gate let it in");
    // As a removal that ran wholly between the gate and the admission: the list is narrowed, no admission of this link is marked.
    unlist_unmarked(&pc.link, &phone.id);
    line.auth().await;
    assert_eq!(
        line.next().await.map(|event| format!("{event:?}")),
        Err(Some(LinkRefusal::NotAdded))
    );
    pc.stop().await;
}

/// Added again while its old link still closes: the new link works, the old one stays cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_added_again_at_once_gets_a_new_link_and_the_old_one_stays_cut() {
    let phone = Phone::new(52).await;
    let pc = Pc::letting_in(&phone).await;
    let mut old = phone.connect(&pc).await.expect("let in");
    pc.person("phone.remove", json!({ "name": "pixel" }));
    pc.add(&phone);
    let mut new = phone.connect(&pc).await.expect("let in again");
    old.send(&start()).await;
    old.end().await;
    new.command("agent.list", json!({}))
        .await
        .outcome
        .expect("the new link works");
    assert_eq!(
        pc.manager.agent_snapshots().len(),
        0,
        "the old one started nothing"
    );
    pc.stop().await;
}

/// ADR-0552 decision 6: the file refuses the write, and the phone is out all the same — for this run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_fails_leaves_the_phone_out_for_this_run() {
    let phone = Phone::new(53).await;
    let pc = Pc::letting_in(&phone).await;
    let mut line = phone.connect(&pc).await.expect("let in");
    std::fs::write(pc._dir.list_file(), r#"{"version":3}"#).unwrap();

    // A settings change that would restart the endpoint marks first too; it is refused, so the phone may come back.
    let refused = pc.link.patch_network(&NetworkPatch {
        port: Some(Some(free_port())),
        ..NetworkPatch::default()
    });
    assert!(
        matches!(refused, Err(PeerError::ListNotWritable(_))),
        "{refused:?}"
    );
    line.end().await;
    let mut line = phone.connect(&pc).await.expect("the endpoint runs on");

    let removed = pc.person("phone.remove", json!({ "name": "pixel" }));
    assert_eq!(removed["saved"], false, "{removed}");
    line.end().await;
    assert_eq!(phone.refused(&pc).await, LinkRefusal::NotAdded);
    pc.stop().await;
}

/// The endpoint restarts under a connected phone: its link ends, and it comes back by itself on the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endpoint_restart_ends_a_phones_link_and_lets_it_back() {
    let phone = Phone::new(54).await;
    let mut pc = Pc::letting_in(&phone).await;
    let mut line = phone.connect(&pc).await.expect("let in");
    let port = free_port();
    let before = bring_ups(&pc.link);
    pc.person("peer.setNetwork", json!({ "port": port.to_string() }));
    line.end().await;
    wait_restarted(&pc.link, before).await;
    pc.up().await;
    pc.addr = SocketAddr::from(([127, 0, 0, 1], port));
    // Held: a dropped line hangs up, and the row goes back to not connected.
    let _line = phone
        .connect(&pc)
        .await
        .expect("let in on the new endpoint");
    pc.wait_connected(&phone, true).await;
    pc.stop().await;
}

// ── questions and the PC app's commands ──

/// ADR-0553 decision 4: with only a phone connected an agent's question opens the dialog on the PC, and the phone hears nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_goes_to_the_dialog_when_only_a_phone_is_connected() {
    let phone = Phone::new(55).await;
    let pc = Pc::letting_in(&phone).await;
    let mut line = phone.connect(&pc).await.expect("let in");
    let state = |event: AgentEvent| match event {
        AgentEvent::PeerStateUpdated { state } => Some(state),
        _ => None,
    };
    line.send(&subscribe()).await;
    let first: AppState = line.until(state).await;
    assert!(first.phone_access && first.phones[0].connected);
    assert!(!pc.hub.takes_questions());

    let asked = pc.call(
        "peer.add",
        json!({ "id": PeerId::from_bytes([0x33; 32]).to_text(), "name": "office" }),
        Caller::Agent(AGENT),
    );
    assert_eq!(asked["outcome"], "requested");
    let dialog = next_dialog(&pc.dialogs);
    assert!(
        dialog.heading.contains("wants to add a PC"),
        "{}",
        dialog.heading
    );
    // The push that followed the request, and the phone's own look.
    pc.hub.nudge();
    let after: AppState = line.until(state).await;
    assert!(after.requests.is_empty(), "{:?}", after.requests);
    let looked = line.command("peer.list", json!({})).await.outcome.unwrap();
    assert_eq!(looked["requests"], json!([]));
    assert_eq!(
        pc.person("peer.list", json!({}))["requests"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "the PC has it"
    );
    pc.stop().await;
}

/// ADR-0553 decision 4: the last shell to register wins a name — a phone registers none, so an agent's `tab.create` goes to the PC app with
///   the phone there and after it left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_tab_create_reaches_the_pc_app_whatever_a_phone_does() {
    let phone = Phone::new(56).await;
    let pc = Pc::letting_in(&phone).await;
    let (tx, mut app) = frame_channel(64);
    let frames: Arc<dyn FrameSink> = Arc::new(FakeFrameSink::new(tx));
    let handler = pc.factory.handler_for(900, ConnOrigin::App);
    handler.on_connect(900, &frames).await;
    let register = serde_json::to_string(&register_tab_create()).unwrap();
    handler.on_text(900, &register, &frames).await;

    let mut line = phone.connect(&pc).await.expect("let in");
    line.send(&register_tab_create()).await;
    line.until(|event| matches!(event, AgentEvent::Ack { .. }).then_some(()))
        .await;

    for phone_is_here in [true, false] {
        if !phone_is_here {
            line.tx.abort(Close::going_away()).await;
            pc.wait_connected(&phone, false).await;
        }
        let call = {
            let bus = pc.bus.clone();
            tokio::spawn(async move {
                bus.invoke(
                    BusRequestId::new(),
                    "tab.create".to_string(),
                    json!({}),
                    AGENT,
                )
                .await
            })
        };
        let request = loop {
            let frame = tokio::time::timeout(PATIENCE, app.recv())
                .await
                .expect("the app is asked")
                .expect("the app is there");
            let Frame::Text(text) = frame else { continue };
            if let AgentEvent::CommandRequest { envelope } = serde_json::from_str(&text).unwrap() {
                break serde_json::from_str::<CommandEnvelope>(envelope.get()).unwrap();
            }
        };
        let done = CommandReply::ok(request.request_id, json!({ "tab": 1 }));
        let answer = serde_json::to_string(&AgentCommand::CommandOutcome {
            reply: serde_json::value::to_raw_value(&done).unwrap(),
        })
        .unwrap();
        handler.on_text(900, &answer, &frames).await;
        let reply = tokio::time::timeout(PATIENCE, call).await.unwrap().unwrap();
        assert_eq!(reply.outcome, Ok(json!({ "tab": 1 })), "{phone_is_here}");
    }
    pc.stop().await;
}
