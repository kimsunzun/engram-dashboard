//! A phone's connection next to the PC app's, driven through the connection handlers the network layer calls (`conn_port`), over the daemon's
//!   own command table. What the network layer itself does with a cut phone is measured in `link/server/tests.rs`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_agent::backend::stand_in::{stand_in_listings, StandInHarnesses};
use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::profile::{
    AgentLaunch, AgentProfile, ProfileRegistry, ProfileStore, SpawnMode, StoreError, StoredProfiles,
};
use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
use engram_dashboard_agent::terminal::TerminalManager;
use engram_dashboard_agent::types::{InputOrigin, OutputEvent};
use engram_dashboard_command::{
    CommandDecl, CommandEnvelope, CommandReply, DeadlineClass, ErrorCode, RequestId as BusRequestId,
};
use engram_dashboard_protocol::{
    AgentCommand, AgentEvent, AgentSpawnCommand, EnvelopeFormat, OwnerToken, RequestId,
};
use engram_dashboard_transport::testing::{settle, settle_until, ManualClock};
use serde_json::json;
use tokio::sync::watch;

use super::admission::{AdmissionBook, PhoneCut};
use super::size_notice::GATHER;
use crate::agent_conn::AgentConnections;
use crate::command_delivery::{BusSweeper, CommandBus, CommandDeliveries};
use crate::command_roster::CommandRoster;
use crate::conn_port::{
    ConnFlow, ConnId, ConnOrigin, ConnectionHandler, ConnectionHandlerFactory, Frame, FrameSink,
};
use crate::connection_core::tests::queued_seam;
use crate::connection_core::MultiViewState;
use crate::control::commands::{make_daemon_table, DaemonLocalCommands, NoLibrary, NoUsageLimits};
use crate::control::mcp_server::{CommandTableSlot, MessagingSlot, RosterBroadcastSlot};
use crate::control::registry::{BoundIdentity, ControlRegistry};
use crate::link::peer::id::PeerId;
use crate::output_backlog::tests::show_file;
use crate::output_backlog::{MARKS, PHONE_ENDS_AT};
use crate::test_doubles::{
    fake_terminals, frame_channel, FakeFrameSink, FakeShells, FrameRx, RecordingFanout,
};

pub(super) const HANG_GUARD: Duration = Duration::from_secs(10);

pub(super) const PC: ConnId = 1;
pub(super) const PHONE: ConnId = 2;

pub(super) fn phone_id() -> PeerId {
    PeerId::from_bytes([7; 32])
}

#[derive(Default)]
pub(crate) struct MemStore(Mutex<StoredProfiles>);

impl ProfileStore for MemStore {
    fn save(&self, profiles: &StoredProfiles) -> Result<(), StoreError> {
        *self.0.lock().unwrap() = profiles.clone();
        Ok(())
    }
    fn load(&self) -> StoredProfiles {
        self.0.lock().unwrap().clone()
    }
}

pub(super) struct Rig {
    factory: AgentConnections,
    pub(super) manager: Arc<AgentManager>,
    pub(super) terminals: Arc<TerminalManager>,
    pub(super) shells: Arc<FakeShells>,
    /// What went out to every connection: this rig delivers none of it.
    pub(super) fanout: Arc<RecordingFanout>,
    registry: Arc<ControlRegistry>,
    bus: CommandBus,
    _sweeper: BusSweeper,
    pub(super) book: AdmissionBook,
    pub(super) clock: ManualClock,
    pub(super) stopping: watch::Receiver<bool>,
}

pub(super) fn rig() -> Rig {
    rig_with(Arc::new(MemStore::default()), Arc::default())
}

fn rig_over(store: Arc<dyn ProfileStore>) -> Rig {
    rig_with(store, Arc::default())
}

/// A daemon that starts over what `shells` keeps.
pub(super) fn rig_with(store: Arc<dyn ProfileStore>, shells: Arc<FakeShells>) -> Rig {
    let fanout = Arc::new(RecordingFanout::new());
    let manager = AgentManager::new(
        Arc::new(crate::status_fanout::DaemonStatusSink::new(fanout.clone())),
        Arc::new(ProfileRegistry::new(store)),
        Arc::new(SessionTracker::new(
            TrackerConfig::default(),
            Arc::new(|_, _| {}),
        )),
    );
    let manager = Arc::new(manager.with_harnesses(Arc::new(StandInHarnesses)));
    let terminals = fake_terminals(&shells, fanout.clone());
    let multiview = MultiViewState::new();
    let slot = Arc::new(CommandTableSlot::new());
    let table = make_daemon_table(
        manager.clone(),
        Arc::new(RosterBroadcastSlot::new()),
        Arc::new(multiview.clone()),
        Arc::new(NoUsageLimits),
        Arc::new(NoLibrary),
        Arc::new(StandInHarnesses),
        Arc::new(engram_dashboard_agent::commands::NoRuntime::new(
            "no runtime store in this assembly",
        )),
    );
    slot.set(Arc::new(table.with_terminals(terminals.clone())));
    let (bus, sweeper) = CommandBus::new(
        CommandRoster::new(),
        CommandDeliveries::new(),
        Arc::new(DaemonLocalCommands::new(slot)),
    );
    let registry = Arc::new(ControlRegistry::new());
    let (shutdown_tx, stopping) = watch::channel(false);
    let book = AdmissionBook::new();
    let clock = ManualClock::new();
    let factory = AgentConnections::new(
        manager.clone(),
        terminals.clone(),
        multiview,
        fanout.clone(),
        registry.clone(),
        Arc::new(MessagingSlot::new()),
        bus.roster().clone(),
        bus.deliveries().clone(),
        Arc::clone(bus.locals()),
        crate::usage_service::fakes::idle_service(),
        crate::peer_state::PeerStateHub::new(),
        shutdown_tx,
        book.clone(),
    )
    .with_size_clock(clock.handle());
    Rig {
        factory,
        manager,
        terminals,
        shells,
        fanout,
        registry,
        bus,
        _sweeper: sweeper,
        book,
        clock,
        stopping,
    }
}

pub(super) struct Conn {
    pub(super) id: ConnId,
    pub(super) handler: Arc<dyn ConnectionHandler>,
    pub(super) frames: Arc<dyn FrameSink>,
    pub(super) inbox: FrameRx,
}

impl Rig {
    /// A greeted connection.
    pub(super) async fn connect(&self, id: ConnId, origin: ConnOrigin) -> Conn {
        self.connect_with_queue(id, origin, 64).await
    }

    async fn connect_with_queue(&self, id: ConnId, origin: ConnOrigin, queue: usize) -> Conn {
        let (tx, inbox) = frame_channel(queue);
        let frames: Arc<dyn FrameSink> = Arc::new(FakeFrameSink::new(tx));
        let handler = self.factory.handler_for(id, origin);
        handler.on_connect(id, &frames).await;
        let mut conn = Conn {
            id,
            handler,
            frames,
            inbox,
        };
        let greeting = conn.queued();
        assert!(
            matches!(
                greeting.as_slice(),
                [
                    AgentEvent::Hello { .. },
                    AgentEvent::AgentListUpdated { .. },
                    AgentEvent::TerminalListUpdated { .. }
                ]
            ),
            "the greeting: {greeting:?}"
        );
        conn
    }

    pub(super) async fn pc(&self) -> Conn {
        self.connect(PC, ConnOrigin::App).await
    }

    pub(super) async fn phone(&self) -> Conn {
        let admission = self.book.admit(phone_id());
        self.connect(PHONE, ConnOrigin::Phone(admission)).await
    }
}

impl Conn {
    pub(super) async fn send(&self, cmd: &AgentCommand) -> ConnFlow {
        let text = serde_json::to_string(cmd).expect("command");
        self.handler.on_text(self.id, &text, &self.frames).await
    }

    /// The events already queued, without waiting.
    pub(super) fn queued(&mut self) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        while let Ok(frame) = self.inbox.try_recv() {
            events.push(event_of(frame));
        }
        events
    }

    pub(super) async fn next(&mut self) -> AgentEvent {
        let frame = tokio::time::timeout(HANG_GUARD, self.inbox.recv())
            .await
            .expect("nothing came to this connection")
            .expect("one frame");
        event_of(frame)
    }

    pub(super) async fn next_reply(&mut self) -> CommandReply {
        match self.next().await {
            AgentEvent::CommandReply { reply } => {
                serde_json::from_str(reply.get()).expect("bus reply")
            }
            other => panic!("expected a command reply: {other:?}"),
        }
    }

    async fn next_request(&mut self) -> CommandEnvelope {
        match self.next().await {
            AgentEvent::CommandRequest { envelope } => {
                serde_json::from_str(envelope.get()).expect("envelope")
            }
            other => panic!("expected a command request: {other:?}"),
        }
    }
}

/// Binary frames counted, events decoded, without waiting.
pub(super) fn output_and_events(conn: &mut Conn) -> (usize, Vec<AgentEvent>) {
    let (mut output, mut events) = (0, Vec::new());
    while let Ok(frame) = conn.inbox.try_recv() {
        match frame {
            Frame::Binary(_) => output += 1,
            text => events.push(event_of(text)),
        }
    }
    (output, events)
}

fn event_of(frame: Frame) -> AgentEvent {
    match frame {
        Frame::Text(text) => serde_json::from_str(&text).expect("event"),
        other => panic!("expected text: {other:?}"),
    }
}

pub(super) fn rid() -> RequestId {
    RequestId(uuid::Uuid::new_v4())
}

fn decls(names: &[&str]) -> Box<serde_json::value::RawValue> {
    let decls: Vec<CommandDecl> = names
        .iter()
        .map(|name| CommandDecl {
            name: name.to_string(),
            help: "{}".to_string(),
            agent_args: Vec::new(),
            deadline: DeadlineClass::Ordinary,
        })
        .collect();
    serde_json::value::to_raw_value(&decls).unwrap()
}

fn register(names: &[&str]) -> AgentCommand {
    AgentCommand::RegisterCommands {
        owner: OwnerToken::new("shell"),
        decls: decls(names),
        catalog_version: 1,
        request_id: rid(),
    }
}

pub(super) fn command(name: &str, args: serde_json::Value) -> AgentCommand {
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

/// The id of one of the stand-in harnesses.
pub(super) fn a_harness_id() -> String {
    stand_in_listings().remove(0).id
}

/// What a create packet names. Nothing here starts it.
pub(super) fn a_harness() -> Option<AgentSpawnCommand> {
    Some(AgentSpawnCommand::Harness {
        harness: a_harness_id(),
        mode: None,
        extra_args: Vec::new(),
    })
}

fn outcome(request_id: BusRequestId) -> AgentCommand {
    AgentCommand::CommandOutcome {
        reply: serde_json::value::to_raw_value(&CommandReply::ok(request_id, json!({ "tab": 1 })))
            .unwrap(),
    }
}

// ── the rights table at the frame handler ───────────────────────────────────────────

#[tokio::test]
async fn a_frame_for_the_pc_only_is_refused_with_its_request_id_and_changes_nothing() {
    let rig = rig();
    let mut phone = rig.phone().await;
    let agent_id = uuid::Uuid::new_v4();
    let before = rig.registry.envelope_format();
    let ids: Vec<RequestId> = (0..4).map(|_| rid()).collect();
    let frames = [
        AgentCommand::StopDaemon {
            force: true,
            kill_agents: true,
            request_id: ids[0],
        },
        AgentCommand::SetEnvelopeFormat {
            format: EnvelopeFormat::Colon,
            request_id: ids[1],
        },
        AgentCommand::AcquireInput {
            agent_id,
            request_id: ids[2],
        },
        AgentCommand::ReleaseInput {
            agent_id,
            request_id: ids[3],
        },
    ];
    for (frame, id) in frames.iter().zip(&ids) {
        assert_eq!(phone.send(frame).await, ConnFlow::Continue);
        match phone.queued().as_slice() {
            [AgentEvent::Error {
                request_id,
                message,
                ..
            }] => {
                assert_eq!(*request_id, Some(*id), "{frame:?}");
                assert!(message.starts_with("UNSUPPORTED"), "{message}");
            }
            other => panic!("{frame:?} must be refused: {other:?}"),
        }
    }
    // An answer nobody asked this phone for: refused, and the frame has no request id of its own.
    phone.send(&outcome(BusRequestId::new())).await;
    assert!(matches!(
        phone.queued().as_slice(),
        [AgentEvent::Error {
            request_id: None,
            ..
        }]
    ));

    settle().await;
    assert!(!*rig.stopping.borrow(), "the daemon keeps running");
    assert_eq!(rig.registry.envelope_format(), before);
    let mut pc = rig.pc().await;
    pc.send(&AgentCommand::AcquireInput {
        agent_id,
        request_id: rid(),
    })
    .await;
    assert!(
        matches!(pc.queued().as_slice(), [AgentEvent::Ack { .. }]),
        "the phone holds no lease"
    );
}

#[tokio::test]
async fn names_language_and_size_from_a_phone_are_answered_and_have_no_effect() {
    let rig = rig();
    let agent_id = queued_seam::insert(&rig.manager, 1, Vec::new(), &[]);
    let mut phone = rig.phone().await;

    phone.send(&register(&["tab.create"])).await;
    phone
        .send(&AgentCommand::UpdateCommands {
            owner: OwnerToken::new("shell"),
            added: decls(&["tab.close"]),
            removed: Vec::new(),
            request_id: rid(),
        })
        .await;
    assert!(
        matches!(
            phone.queued().as_slice(),
            [AgentEvent::Ack { .. }, AgentEvent::Ack { .. }]
        ),
        "answered, or the phone's shell shows a refusal on every connect"
    );
    assert!(rig.bus.roster().entries().is_empty(), "kept nowhere");

    phone
        .send(&AgentCommand::Resize {
            agent_id,
            cols: 45,
            rows: 20,
            viewport_id: None,
        })
        .await;
    phone
        .send(&AgentCommand::SetUiLanguage {
            language: "ko".into(),
        })
        .await;
    assert!(phone.queued().is_empty());
    assert_eq!(size_of(&rig.manager, agent_id), (80, 24));
    assert_eq!(
        rig.registry.ui_language(),
        crate::ask_user::Lang::En,
        "the PC's dialogs keep their language"
    );
}

// ── commands: the PC app's names stay with it ───────────────────────────────────────

const AGENT: BoundIdentity = BoundIdentity {
    agent_id: uuid::Uuid::nil(),
    epoch: 0,
};

#[tokio::test]
async fn an_agents_tab_create_reaches_the_pc_app_with_a_phone_connected_and_after_it_left() {
    let rig = rig();
    let mut pc = rig.pc().await;
    pc.send(&register(&["tab.create"])).await;
    let _ack = pc.next().await;
    let mut phone = rig.phone().await;
    phone.send(&register(&["tab.create"])).await;
    let _ack = phone.next().await;

    for phone_is_here in [true, false] {
        if !phone_is_here {
            phone.handler.on_disconnect(PHONE);
        }
        let call = {
            let bus = rig.bus.clone();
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
        let asked = pc.next_request().await;
        assert_eq!(asked.name, "tab.create");
        pc.send(&outcome(asked.request_id)).await;
        let reply = tokio::time::timeout(HANG_GUARD, call)
            .await
            .expect("answered")
            .unwrap();
        assert_eq!(reply.outcome, Ok(json!({ "tab": 1 })), "{phone_is_here}");
        assert!(phone.queued().is_empty(), "nothing goes to the phone");
    }
}

#[tokio::test]
async fn a_phone_runs_the_daemons_commands_and_no_other_shells() {
    let rig = rig();
    let mut pc = rig.pc().await;
    pc.send(&register(&["tab.create", "agent.spawnInto"])).await;
    let _ack = pc.next().await;
    let mut phone = rig.phone().await;

    phone.send(&command("agent.list", json!({}))).await;
    let listed = phone.next_reply().await.outcome.expect("agent.list runs");
    assert_eq!(listed["agents"], json!([]));
    for name in ["tab.create", "agent.spawnInto", "no.such"] {
        phone.send(&command(name, json!({}))).await;
        let refused = phone.next_reply().await.outcome.expect_err(name);
        assert_eq!(refused.code(), ErrorCode::Unsupported, "{name}");
    }
    assert!(pc.queued().is_empty(), "nothing reached the PC app");
    assert_eq!(rig.bus.deliveries().in_flight(), 0, "no seat is left");
}

/// Two apps: only the one the command went to answers it.
#[tokio::test]
async fn an_outcome_is_taken_only_from_the_connection_the_command_went_to() {
    let rig = rig();
    let mut owner = rig.pc().await;
    owner.send(&register(&["tab.create"])).await;
    let _ack = owner.next().await;
    let mut asker = rig.connect(3, ConnOrigin::App).await;
    let mut other = rig.connect(4, ConnOrigin::App).await;

    asker.send(&command("tab.create", json!({}))).await;
    let asked = owner.next_request().await;
    other.send(&outcome(asked.request_id)).await;
    match other.next().await {
        AgentEvent::Error { message, .. } => {
            assert!(message.contains("not sent to this connection"), "{message}")
        }
        other => panic!("expected a refusal: {other:?}"),
    }
    settle().await;
    assert!(asker.queued().is_empty(), "the forged answer went nowhere");

    owner.send(&outcome(asked.request_id)).await;
    assert_eq!(asker.next_reply().await.outcome, Ok(json!({ "tab": 1 })));
}

// ── a cut phone starts nothing ──────────────────────────────────────────────────────

/// The detached path: the frame left the lane before the mark, its task runs after it.
#[tokio::test]
async fn a_detached_start_that_has_not_begun_does_not_begin_after_the_cut() {
    for cut in [false, true] {
        let rig = rig();
        let mut phone = rig.phone().await;
        phone
            .send(&AgentCommand::SpawnProfile {
                profile_id: uuid::Uuid::new_v4(),
                resume: false,
                request_id: rid(),
            })
            .await;
        // The current-thread runtime has not polled the detached task yet.
        assert!(phone.queued().is_empty());
        if cut {
            assert_eq!(rig.book.cut(&phone_id(), PhoneCut::NotAdded), 1);
        }
        settle().await;
        let answered = phone.queued();
        if cut {
            assert!(answered.is_empty(), "it never looked at the frame");
        } else {
            assert!(
                matches!(answered.as_slice(), [AgentEvent::Error { .. }]),
                "without the cut it runs (and finds no such agent): {answered:?}"
            );
        }
    }
}

/// The blocking path, in the lane and over the bus: the bodies wait for the one blocking-pool thread while the phone is cut — also when it hung up
///   first: the admission is still in the book, because the waiting bodies hold it.
#[test]
fn a_body_waiting_for_a_thread_does_not_start_after_the_cut() {
    for (hang_up, cut, want) in [(false, false, 2), (false, true, 0), (true, true, 0)] {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let (release, held) = std::sync::mpsc::channel::<()>();
        runtime.block_on(async {
            let rig = rig();
            let phone = rig.phone().await;
            let occupied = tokio::task::spawn_blocking(move || {
                let _ = held.recv();
            });

            phone
                .send(&command(
                    "agent.new",
                    json!({ "cwd": "C:/work/bus", "harness": a_harness_id() }),
                ))
                .await;
            let in_lane = {
                let (handler, frames) = (phone.handler.clone(), phone.frames.clone());
                let text = serde_json::to_string(&AgentCommand::CreateProfile {
                    name: "lane".into(),
                    cwd: "C:/work/lane".into(),
                    env: Vec::new(),
                    auto_restore: false,
                    launch: a_harness(),
                    request_id: rid(),
                })
                .unwrap();
                tokio::spawn(async move { handler.on_text(PHONE, &text, &frames).await })
            };
            // Both bodies stand in the pool's queue behind the held thread.
            settle().await;
            assert!(!in_lane.is_finished());

            if hang_up {
                phone.handler.on_disconnect(PHONE);
            }
            drop(phone);
            assert_eq!(rig.book.open_of(&phone_id()), 1, "held by what waits");
            if cut {
                assert_eq!(rig.book.cut(&phone_id(), PhoneCut::NotAdded), 1);
            }
            drop(release);
            occupied.await.unwrap();
            tokio::time::timeout(HANG_GUARD, in_lane)
                .await
                .expect("the frame in progress ends")
                .unwrap();
            // The pool is first in, first out: past this one, every body queued before it has ended.
            tokio::task::spawn_blocking(|| {}).await.unwrap();

            assert_eq!(
                rig.manager.agent_snapshots().len(),
                want,
                "hang-up: {hang_up}, cut: {cut}"
            );
            settle_until("the admission leaves the book", || {
                rig.book.open_of(&phone_id()) == 0
            })
            .await;
        });
    }
}

/// ★Every blocking body looks at the mark itself★ (`may_start`), one row per `spawn_blocking` closure in `dispatch`: the frame has left the frame
///   handler's own look behind and waits for the one blocking-pool thread while the phone is cut.
#[test]
fn no_blocking_body_starts_after_the_cut() {
    type Frame = fn(&Arc<AgentManager>) -> AgentCommand;
    fn stored(manager: &Arc<AgentManager>) -> uuid::Uuid {
        manager.agent_snapshots()[0].id
    }
    let rows: [(&str, Frame); 6] = [
        ("Spawn", |manager| AgentCommand::Spawn {
            profile_id: stored(manager),
            request_id: rid(),
        }),
        ("Kill", |manager| AgentCommand::Kill {
            agent_id: queued_seam::insert(manager, 1, Vec::new(), &[]),
            request_id: rid(),
            unless_working: false,
            epoch: None,
        }),
        ("SpawnByCwd", |_| AgentCommand::SpawnByCwd {
            // Not there, so nothing starts either way.
            cwd: format!("C:/work/adhoc-{}", uuid::Uuid::new_v4()),
            launch: a_harness(),
            request_id: rid(),
            delivery: Default::default(),
        }),
        ("SpawnProfile", |manager| AgentCommand::SpawnProfile {
            profile_id: stored(manager),
            resume: false,
            request_id: rid(),
        }),
        ("CreateProfile", |_| AgentCommand::CreateProfile {
            name: "new".into(),
            cwd: "C:/work/new".into(),
            env: Vec::new(),
            auto_restore: false,
            launch: a_harness(),
            request_id: rid(),
        }),
        ("TerminalsBusy", |_| AgentCommand::TerminalsBusy {
            ids: vec![uuid::Uuid::new_v4()],
            request_id: rid(),
        }),
    ];
    for (name, frame) in rows {
        for cut in [false, true] {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .max_blocking_threads(1)
                .build()
                .unwrap();
            let (release, held) = std::sync::mpsc::channel::<()>();
            runtime.block_on(async {
                let rig = rig();
                let mut phone = rig.phone().await;
                let stored = AgentProfile::new(
                    "stored".into(),
                    AgentLaunch::program("nothing-runs-this", Vec::new()),
                    "C:/work/stored".into(),
                    Vec::new(),
                    false,
                );
                rig.manager.try_create_agent(stored).expect("registered");
                let frame = frame(&rig.manager);
                let state = |rig: &Rig| {
                    let stored: Vec<_> = rig
                        .manager
                        .agent_snapshots()
                        .into_iter()
                        .map(|agent| (agent.id, agent.last_failure.is_some()))
                        .collect();
                    let live: Vec<_> = rig
                        .manager
                        .list_agents()
                        .into_iter()
                        .map(|agent| (agent.id, format!("{:?}", agent.status)))
                        .collect();
                    (stored, live)
                };
                let before = state(&rig);
                let occupied = tokio::task::spawn_blocking(move || {
                    let _ = held.recv();
                });

                let sent = {
                    let (handler, frames) = (phone.handler.clone(), phone.frames.clone());
                    let text = serde_json::to_string(&frame).unwrap();
                    tokio::spawn(async move { handler.on_text(PHONE, &text, &frames).await })
                };
                settle().await;
                assert!(phone.queued().is_empty(), "{name}: it waits for a thread");
                if cut {
                    rig.book.cut(&phone_id(), PhoneCut::NotAdded);
                }
                drop(release);
                occupied.await.unwrap();

                let answer = format!("{:?}", phone.next().await);
                sent.await.unwrap();
                assert_eq!(
                    answer.contains("access was taken away before the request started"),
                    cut,
                    "{name}, cut: {cut}: {answer}"
                );
                if cut {
                    assert_eq!(state(&rig), before, "{name} changed something");
                }
            });
        }
    }
}

/// ★The stop cuts phones when it begins★, not when the agents are down: the PC app asks for the stop, and before its answer is read a phone may start
///   nothing and none is let in.
#[tokio::test]
async fn a_stop_cuts_the_phones_before_the_agents_are_ended() {
    let rig = rig();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    queued_seam::insert_with_shutdown(&rig.manager, move || {
        let _ = held.lock().unwrap().recv();
    });
    let mut pc = rig.pc().await;
    let admission = rig.book.admit(phone_id());
    let mut phone = rig
        .connect(PHONE, ConnOrigin::Phone(admission.clone()))
        .await;

    let flow = pc
        .send(&AgentCommand::StopDaemon {
            force: true,
            kill_agents: true,
            request_id: rid(),
        })
        .await;

    assert_eq!(flow, ConnFlow::Close);
    assert!(matches!(pc.queued().as_slice(), [AgentEvent::Ack { .. }]));
    assert_eq!(admission.mark(), Some(PhoneCut::GoingAway));
    assert_eq!(
        rig.book.admit(phone_id()).mark(),
        Some(PhoneCut::GoingAway),
        "none is let in any more"
    );
    phone.send(&command("agent.list", json!({}))).await;
    settle().await;
    assert!(phone.queued().is_empty(), "nothing runs for it");
    assert!(!*rig.stopping.borrow(), "the agents are still being ended");

    drop(release);
    let mut stopping = rig.stopping.clone();
    tokio::time::timeout(HANG_GUARD, stopping.wait_for(|stop| *stop))
        .await
        .expect("the stop goes on")
        .unwrap();
}

/// A phone that is cut before its list is there gets no list.
#[tokio::test]
async fn a_phone_cut_at_the_door_is_not_told_the_agents_and_the_terminals() {
    let rig = rig();
    let admission = rig.book.admit(phone_id());
    let (tx, inbox) = frame_channel(64);
    let frames: Arc<dyn FrameSink> = Arc::new(FakeFrameSink::new(tx));
    let handler = rig.factory.handler_for(PHONE, ConnOrigin::Phone(admission));
    rig.book.cut(&phone_id(), PhoneCut::NotAdded);
    handler.on_connect(PHONE, &frames).await;
    let mut phone = Conn {
        id: PHONE,
        handler,
        frames,
        inbox,
    };
    assert!(!phone
        .queued()
        .iter()
        .any(|event| !matches!(event, AgentEvent::Hello { .. })));
}

// ── the size notice ─────────────────────────────────────────────────────────────────

fn size_of(manager: &Arc<AgentManager>, id: uuid::Uuid) -> (u16, u16) {
    let agent = manager
        .list_agents()
        .into_iter()
        .find(|agent| agent.id == id)
        .expect("listed");
    (agent.cols, agent.rows)
}

pub(super) fn resize(
    agent_id: uuid::Uuid,
    cols: u16,
    rows: u16,
    viewport: Option<&str>,
) -> AgentCommand {
    AgentCommand::Resize {
        agent_id,
        cols,
        rows,
        viewport_id: viewport.map(str::to_string),
    }
}

/// Lets the armed notice go out and returns the sizes a phone read from it.
async fn notified(rig: &Rig, phone: &mut Conn) -> Vec<(u16, u16)> {
    // The resize after a viewer left runs on a thread nobody waits for.
    tokio::time::timeout(HANG_GUARD, async {
        while !rig.clock.sleeper_due_in(GATHER) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("no notice is armed");
    rig.clock.advance(GATHER);
    let sizes = match phone.next().await {
        AgentEvent::AgentListUpdated { agents } => agents
            .iter()
            .map(|agent| (agent.cols, agent.rows))
            .collect(),
        other => panic!("expected the agent list: {other:?}"),
    };
    // ADR-0603: the terminals' list goes with it (`terminal_tests`).
    let terminals = phone.next().await;
    assert!(
        matches!(terminals, AgentEvent::TerminalListUpdated { .. }),
        "{terminals:?}"
    );
    sizes
}

#[tokio::test]
async fn a_size_change_sends_the_agent_list_to_phones_only() {
    let rig = rig();
    let agent_id = queued_seam::insert(&rig.manager, 1, Vec::new(), &[]);
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;

    pc.send(&resize(agent_id, 80, 24, None)).await;
    assert_eq!(rig.clock.sleepers(), 0, "the size it already has");

    pc.send(&resize(agent_id, 100, 30, None)).await;
    pc.send(&resize(agent_id, 120, 40, None)).await;
    assert_eq!(notified(&rig, &mut phone).await, [(120, 40)]);
    settle().await;
    assert!(phone.queued().is_empty(), "two changes, one list");
    assert!(pc.queued().is_empty(), "the PC app is not told");
}

#[tokio::test]
async fn a_viewer_that_leaves_and_changes_the_size_is_announced_too() {
    let rig = rig();
    let agent_id = queued_seam::insert(&rig.manager, 1, Vec::new(), &[]);
    let pc = rig.pc().await;
    let small = rig.connect(3, ConnOrigin::App).await;
    pc.send(&resize(agent_id, 100, 30, Some("wide"))).await;
    small.send(&resize(agent_id, 90, 20, Some("narrow"))).await;
    assert_eq!(size_of(&rig.manager, agent_id), (90, 20));
    let mut phone = rig.phone().await;

    small.handler.on_disconnect(3);

    assert_eq!(notified(&rig, &mut phone).await, [(100, 30)]);
}

/// A store whose next save waits, holding the profile lock (`ProfileRegistry` saves under it).
#[derive(Default)]
struct HeldStore {
    mem: MemStore,
    /// Told when the save began, then waited on.
    hold: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
}

impl ProfileStore for HeldStore {
    fn save(&self, profiles: &StoredProfiles) -> Result<(), StoreError> {
        let hold = self.hold.lock().unwrap().take();
        if let Some((began, release)) = hold {
            let _ = began.send(());
            let _ = release.recv();
        }
        self.mem.save(profiles)
    }
    fn load(&self) -> StoredProfiles {
        self.mem.load()
    }
}

/// ★The PC app's resize does not wait for the agent list★, which reads under the profile lock — a save holds that during its disk write.
#[tokio::test]
async fn a_resize_does_not_wait_for_a_profile_save() {
    let store = Arc::new(HeldStore::default());
    let rig = rig_over(store.clone());
    let agent_id = queued_seam::insert(&rig.manager, 1, Vec::new(), &[]);
    let pc = rig.pc().await;
    let _phone = rig.phone().await;
    let (began_tx, began) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel();
    *store.hold.lock().unwrap() = Some((began_tx, release_rx));
    let saving = {
        let (handler, frames) = (pc.handler.clone(), pc.frames.clone());
        let text = serde_json::to_string(&AgentCommand::CreateProfile {
            name: "saved".into(),
            cwd: "C:/work/saved".into(),
            env: Vec::new(),
            auto_restore: false,
            launch: a_harness(),
            request_id: rid(),
        })
        .unwrap();
        tokio::spawn(async move { handler.on_text(PC, &text, &frames).await })
    };
    settle().await;
    began.recv_timeout(HANG_GUARD).expect("the save began");

    // On a thread of its own, so that a resize that does wait fails here instead of hanging.
    let (done_tx, done) = std::sync::mpsc::channel();
    let resizing = {
        let runtime = tokio::runtime::Handle::current();
        let (handler, frames) = (pc.handler.clone(), pc.frames.clone());
        let text = serde_json::to_string(&resize(agent_id, 100, 30, None)).unwrap();
        std::thread::spawn(move || {
            runtime.block_on(handler.on_text(PC, &text, &frames));
            let _ = done_tx.send(());
        })
    };
    let resized = done.recv_timeout(HANG_GUARD);
    drop(release);
    resized.expect("the resize waited for the save");
    resizing.join().unwrap();
    saving.await.unwrap();
    assert!(rig.clock.sleeper_due_in(GATHER), "and the phone is told");
    assert_eq!(size_of(&rig.manager, agent_id), (100, 30));
}

// ── a phone that does not keep up with an agent the PC's app views too (ADR-0562) ───────────────────

fn subscribe(agent_id: uuid::Uuid) -> AgentCommand {
    AgentCommand::Subscribe {
        agent_id,
        epoch: None,
        after_seq: None,
    }
}

/// The phone's own subscription ends, told behind everything it has queued; its link, the PC's output and a replay it asks for afterwards
///   go on.
#[tokio::test]
async fn a_phone_too_far_behind_is_told_its_output_is_lost_and_may_ask_again() {
    let rig = rig();
    let (agent_id, core) = queued_seam::insert_writing(&rig.manager);
    let mut pc = rig.connect_with_queue(PC, ConnOrigin::App, 16_384).await;
    let phone = ConnOrigin::Phone(rig.book.admit(phone_id()));
    let mut phone = rig.connect_with_queue(PHONE, phone, 16_384).await;
    for conn in [&mut pc, &mut phone] {
        conn.send(&subscribe(agent_id)).await;
        assert_eq!(output_and_events(conn).1.len(), 2, "Ack and ReplayComplete");
    }

    let holds = PHONE_ENDS_AT.frames;
    for _ in 0..holds + 10 {
        core.emit(OutputEvent::TerminalBytes(b"x".to_vec()));
    }
    let (output, events) = output_and_events(&mut pc);
    assert_eq!((output, events.len()), (holds + 10, 0));
    let mut last = None;
    let mut output = 0;
    while let Ok(frame) = phone.inbox.try_recv() {
        output += usize::from(matches!(frame, Frame::Binary(_)));
        last = Some(frame);
    }
    assert_eq!(output, holds);
    let last = event_of(last.expect("a frame"));
    assert!(
        matches!(last, AgentEvent::OutputLost { agent_id: lost } if lost == agent_id),
        "{last:?}"
    );

    assert_eq!(phone.send(&subscribe(agent_id)).await, ConnFlow::Continue);
    let (replay, events) = output_and_events(&mut phone);
    assert!(
        replay > 0 && replay < holds,
        "a replay fits below the end: {replay}"
    );
    assert!(
        matches!(
            events.as_slice(),
            [
                AgentEvent::SubscribeAck { .. },
                AgentEvent::ReplayComplete { .. }
            ]
        ),
        "{events:?}"
    );
    core.emit(OutputEvent::TerminalBytes(b"y".to_vec()));
    assert_eq!(output_and_events(&mut phone).0, 1, "live again");
}

/// A real terminal: the phone takes nothing at all, and what the PC's app sees goes on past the mark at which that phone would hold it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_that_reads_nothing_does_not_hold_the_agent_for_the_pc_app() {
    let rig = rig();
    let text =
        std::env::temp_dir().join(format!("engram-phone-behind-{}.txt", uuid::Uuid::new_v4()));
    let line = format!("{}\r\n", "0123456789abcdef".repeat(6));
    std::fs::write(&text, line.repeat(3 * MARKS.high_bytes / line.len())).unwrap();
    let profile = AgentProfile::new(
        "spews".into(),
        AgentLaunch::Program {
            program: engram_dashboard_platform::shell::default_shell().into(),
            args: vec![],
        },
        std::env::temp_dir(),
        vec![],
        false,
    );
    rig.manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("spawn")
        .into_started()
        .expect("this call really launches");
    let mut pc = rig.connect_with_queue(PC, ConnOrigin::App, 16_384).await;
    let phone = ConnOrigin::Phone(rig.book.admit(phone_id()));
    let phone = rig.connect_with_queue(PHONE, phone, 16_384).await;
    pc.send(&subscribe(profile.id)).await;
    phone.send(&subscribe(profile.id)).await;

    rig.manager
        .write_stdin(profile.id, show_file(&text).as_bytes(), InputOrigin::User)
        .unwrap();
    let mut bytes = 0;
    while bytes < 2 * MARKS.high_bytes {
        let frame = tokio::time::timeout(3 * HANG_GUARD, pc.inbox.recv())
            .await
            .unwrap_or_else(|_| panic!("the PC's output stands still after {bytes} bytes"));
        if let Frame::Binary(frame) = frame.expect("the connection lives") {
            bytes += frame.len();
        }
    }
    rig.manager.kill_agent(profile.id).unwrap();
    let _ = std::fs::remove_file(&text);
}
