//! The driver on a memory network and a manual clock, through `LocalDaemon::new_on_link` — the test side plays the
//! daemon: it answers the Auth frame with `Hello`, pushes broadcasts and replies, and drops the link.
//!
//! Waits poll with real sleeps up to a bound: the dialer reads the endpoint record on the blocking pool, a thread the
//! transport's `settle` does not wait for.

use super::*;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_protocol::{
    encode_terminal_frame, AgentStatus, RequestId, Secret, SubscribeAction, UsageVendorState,
    PROTOCOL_VERSION,
};
use engram_dashboard_transport::testing::{ManualClock, MemoryEndpoint, MemoryNetwork};
use engram_dashboard_transport::{
    Arrival, Clock, Close, CloseCode, DialFailure, DisconnectCause, Frame, GaveUpReason,
    LinkRefusal, LinkRx, LinkTx, PeerState, QueueFullPolicy,
};
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::task::JoinHandle;

use engram_dashboard_command::{CommandDecl, CommandTable, OwnerLookup, OwnerToken};

use crate::bus::CATALOG_VERSION;
use crate::commands::layout::RouterSubs;
use crate::daemon_client::inbound::{BoxedTask, InboundReceiver, TaskSpawner, ViewCommandPort};
use crate::daemon_client::link::after_refusal::{AfterRefusal, NextTry, RefusalRule};
use crate::daemon_client::link::endpoint::{Current, Endpoint};
use crate::daemon_client::link::route::{AUTH_REFUSED, VERSION_REFUSED};
use crate::daemon_client::output_batch::{frames_in, OUTPUT_WAIT};
use crate::daemon_client::refusal::RecordingRefusals;
use crate::daemon_client::replay_flight::MARKER_TAG;
use crate::daemon_client::test_support::{
    active_slot, bus_request, bus_table, relayout, state_edges, status_lines, usage_update,
    wire_agent, NoLayoutEvents, OpenWindows, RecordingEvents, POPUP,
};
use crate::daemon_client::usage_interest::{InterestAction, USAGE_INTEREST_SHRINK_DELAY};
use crate::daemon_client::{Band, ConnectionState, ConnectionStatus, DaemonClient, NoAttachedSink};
use crate::layout::labels::PopupCounter;
use crate::layout::{apply, LayoutState, MAIN_WINDOW_LABEL};
use crate::output_channel::register_window;
use crate::output_router::DropCause;
use crate::pc::daemon::link_stop::{RecordRead, RecordReader};
use crate::pc::daemon::local::{LocalDaemon, LocalLink};
use crate::pc::daemon::op::DaemonOp;
use crate::pc::daemon::shutdown::TargetProcess;
use crate::pc::daemon::start::{
    DaemonEnsure, SpawnOptions, StartOrigin, StartPorts, LAUNCH_RETRY_GAPS,
};
use crate::pc::discovery::tests::FakeVolume;
use crate::pc::discovery::{check_data_dir_volume, DiscoveryError, LaunchGate};
use crate::pc::windows::popout::{close_requested_popup_window, drop_window_in_model};
use crate::pc::windows::ui_windows::{for_each_ui_window, LayoutUsageVisibility, UsageVisibility};
use engram_dashboard_platform::process::{Presence, ProcessIdentity};
use engram_dashboard_protocol::DaemonInfo;

mod output_batching;

const TOKEN: &str = "cccc2222cccc2222cccc2222cccc2222cccc2222cccc2222cccc2222cccc2222";

/// The daemon's endpoint record as the test sets it; counts the dialer's reads.
struct Record {
    now: Mutex<Current>,
    reads: AtomicUsize,
    /// Set: the one start's reads of `daemon.json` ([`RecordFile`]) answer busy — the dialer's reads are not affected.
    start_reads_busy: AtomicBool,
}

impl Record {
    fn new(now: Current) -> Arc<Self> {
        Arc::new(Self {
            now: Mutex::new(now),
            reads: AtomicUsize::new(0),
            start_reads_busy: AtomicBool::new(false),
        })
    }

    fn set(&self, now: Current) {
        *self.now.lock().unwrap() = now;
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl EndpointSource for Record {
    fn current(&self) -> Current {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.now.lock().unwrap().clone()
    }

    fn verify_server(
        &self,
        _ends: Option<engram_dashboard_transport::SocketEnds>,
    ) -> Result<(), crate::daemon_client::link::account::CheckFailure> {
        Ok(())
    }

    // As production: the start's found record gets this account's token (`LocalEndpointSource` reads its token file — ADR-0395).
    fn endpoint_for(
        &self,
        key: DaemonKey,
        info: engram_dashboard_protocol::DaemonInfo,
    ) -> Endpoint {
        crate::daemon_client::link::endpoint::endpoint_of(key, info, Some(Secret::new(TOKEN)))
    }
}

/// The live record — it names [`SPAWNED`], the daemon the one start's fake search launches.
fn live() -> Current {
    Current::Live(Endpoint {
        key: DaemonKey::new(DAEMON),
        address: Address::new("ws://127.0.0.1:5123"),
        credential: Some(Secret::new(TOKEN)),
        daemon: SPAWNED,
    })
}

fn text(ev: &AgentEvent) -> Frame {
    Frame::Text(serde_json::to_string(ev).unwrap())
}

fn hello() -> Frame {
    text(&AgentEvent::Hello {
        protocol_version: PROTOCOL_VERSION,
        daemon_version: "0.0.0".into(),
        capabilities: None,
    })
}

/// Polls with real sleeps up to a bound, then panics — a regression fails instead of hanging.
async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "not reached within 10 s: {what}");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// Awaits a task only once it finished — never a bare await on a task that may wait on the manual clock.
async fn joined<T>(what: &str, task: JoinHandle<T>) -> T {
    wait_for(what, || task.is_finished()).await;
    task.await.expect("the task ran to its end")
}

struct Harness {
    net: MemoryNetwork,
    clock: ManualClock,
    record: Arc<Record>,
    events: Arc<RecordingEvents>,
    refusals: Arc<RecordingRefusals>,
    daemon: Arc<LocalDaemon>,
    /// [`Self::daemon`]'s client.
    client: Arc<DaemonClient>,
}

impl Harness {
    fn new(now: Current) -> Self {
        Self::with_dialer(now, MemoryNetwork::dialer)
    }

    /// A client whose link dials through `dialer`, given the harness's network.
    fn with_dialer(now: Current, dialer: impl FnOnce(&MemoryNetwork) -> Arc<dyn Dialer>) -> Self {
        Self::with(now, dialer, LinkRules::local())
    }

    fn with(
        now: Current,
        dialer: impl FnOnce(&MemoryNetwork) -> Arc<dyn Dialer>,
        rules: LinkRules,
    ) -> Self {
        let net = MemoryNetwork::new();
        let clock = ManualClock::new();
        let record = Record::new(now);
        let events = Arc::new(RecordingEvents::default());
        let refusals = Arc::new(RecordingRefusals::new());
        let dialer = dialer(&net);
        let daemon = Arc::new(LocalDaemon::new_with_rules(
            Handle::current(),
            dialer.clone(),
            record.clone(),
            clock.handle(),
            events.clone(),
            events.clone(),
            refusals.clone(),
            crate::pc::daemon::shutdown::inert_ports(dialer),
            crate::pc::daemon::start::inert_ports(),
            rules,
        ));
        Self {
            net,
            clock,
            record,
            events,
            refusals,
            client: daemon.client().clone(),
            daemon,
        }
    }

    fn link(&self) -> &LinkClient {
        &self.client.link
    }

    fn peer_state(&self) -> Option<PeerState> {
        self.link()
            .registry
            .get(self.link().key.peer_id())
            .map(|peer| peer.peer_state())
    }

    fn connect(&self) -> JoinHandle<Result<(), HandshakeError>> {
        let client = self.client.clone();
        tokio::spawn(async move { client.connect().await })
    }

    fn ensure(&self) -> JoinHandle<Result<(), HandshakeError>> {
        let client = self.client.clone();
        tokio::spawn(async move { client.ensure().await })
    }

    /// The state edges the frontend got, in order (`state:<word>`).
    fn states(&self) -> Vec<String> {
        state_edges(&self.events.seen())
    }

    /// Every status the frontend got, in order, one line per emit (`status:<word>:<band>`).
    fn statuses(&self) -> Vec<String> {
        status_lines(&self.events.seen())
    }

    /// The daemon side of the next link and the Auth text it got.
    async fn next_link(&self) -> (Arc<MemoryEndpoint>, String) {
        wait_for("a link is opened", || self.net.open_endpoints() > 0).await;
        let endpoint = self.net.accept().unwrap();
        let mut frames = Vec::new();
        wait_for("the Auth frame is written", || {
            frames.extend(endpoint.frames());
            !frames.is_empty()
        })
        .await;
        match frames.remove(0) {
            Frame::Text(auth) => (endpoint, auth),
            other => panic!("the first frame must be the Auth text, got {other:?}"),
        }
    }

    /// [`Self::next_link`] where a re-add can close a supervisor that already dialed: a link whose client end is gone without a frame
    ///   is `None` — it can never send Auth.
    async fn next_live_link(&self) -> Option<(Arc<MemoryEndpoint>, String)> {
        wait_for("a link is opened", || self.net.open_endpoints() > 0).await;
        let endpoint = self.net.accept().unwrap();
        let mut frames = Vec::new();
        wait_for(
            "the Auth frame is written or the client end is gone",
            || {
                frames.extend(endpoint.frames());
                !frames.is_empty() || endpoint.client_gone()
            },
        )
        .await;
        if frames.is_empty() {
            return None;
        }
        match frames.remove(0) {
            Frame::Text(auth) => Some((endpoint, auth)),
            other => panic!("the first frame must be the Auth text, got {other:?}"),
        }
    }

    /// Answers every link's Auth with `Hello` until `done`; returns the links it served (keep them — a dropped endpoint cuts its
    ///   link) and how many it skipped as abandoned ([`Self::next_live_link`]).
    async fn serve_links_until(
        &self,
        what: &str,
        mut done: impl FnMut() -> bool,
    ) -> (Vec<Arc<MemoryEndpoint>>, usize) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut served = Vec::new();
        let mut skipped = 0;
        while !done() {
            assert!(Instant::now() < deadline, "not reached within 10 s: {what}");
            if self.net.open_endpoints() > 0 {
                match self.next_live_link().await {
                    Some((endpoint, _)) => {
                        endpoint.push(hello());
                        served.push(endpoint);
                    }
                    None => skipped += 1,
                }
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        (served, skipped)
    }

    /// Connects and lets the daemon accept.
    async fn connected(&self) -> Arc<MemoryEndpoint> {
        let task = self.connect();
        let (endpoint, _) = self.next_link().await;
        endpoint.push(hello());
        joined("connect", task).await.expect("connected");
        endpoint
    }

    /// Moves the clock past one backoff at a time until `done` — only while the peer waits in backoff, so no dial or
    /// handshake deadline fires.
    async fn advance_until(&self, what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "not reached within 10 s: {what}");
            if self.peer_state() == Some(PeerState::Backoff) {
                self.clock.advance(Duration::from_secs(11));
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// The key's current handle, as the actor sees it.
    async fn current_handle(&self) -> HandleToken {
        let (reply, answer) = oneshot::channel();
        self.link()
            .cmd_tx
            .send(DriverCmd::CurrentHandle { reply })
            .expect("the actor runs");
        answer.await.expect("the actor answers").expect("a handle")
    }

    /// The next `n` commands the shell wrote on `endpoint`, and any that came with them.
    async fn commands(&self, endpoint: &MemoryEndpoint, n: usize) -> Vec<AgentCommand> {
        let mut frames = Vec::new();
        wait_for("commands are written", || {
            frames.extend(endpoint.frames());
            frames.len() >= n
        })
        .await;
        frames
            .into_iter()
            .map(|frame| match frame {
                Frame::Text(sent) => serde_json::from_str(&sent)
                    .unwrap_or_else(|e| panic!("not a command ({e}): {sent}")),
                other => panic!("expected a text frame, got {other:?}"),
            })
            .collect()
    }

    /// The next command the shell wrote on `endpoint` — the only one since the last read.
    async fn command(&self, endpoint: &MemoryEndpoint) -> AgentCommand {
        let mut sent = self.commands(endpoint, 1).await;
        assert_eq!(sent.len(), 1, "{sent:?}");
        sent.remove(0)
    }

    /// The next text frame the shell wrote on `endpoint` — the only frame since the last read (frames read together
    /// would otherwise be lost).
    async fn written(&self, endpoint: &MemoryEndpoint) -> String {
        let mut frames = Vec::new();
        wait_for("a frame is written", || {
            frames.extend(endpoint.frames());
            !frames.is_empty()
        })
        .await;
        assert_eq!(frames.len(), 1, "{frames:?}");
        match frames.remove(0) {
            Frame::Text(sent) => sent,
            other => panic!("expected a text frame, got {other:?}"),
        }
    }
}

#[test]
fn the_link_policy_retries_network_failures_without_limit_waits_30_s_for_a_reply_and_keeps_the_other_defaults(
) {
    let policy = link_policy();
    assert_eq!(policy.reconnect.max_attempts, u32::MAX);
    assert_eq!(policy.request_timeout, Duration::from_secs(30));
    let mut expected = Policy::default();
    expected.reconnect.max_attempts = u32::MAX;
    expected.request_timeout = Duration::from_secs(30);
    assert_eq!(policy, expected);
    // `Registry::new` debug-asserts the policy's own invariants.
    assert_eq!(policy.check(), Ok(()));
    // `drop_connection` relies on it: a drop that meets a full queue still drops the link.
    assert_eq!(policy.full_queue, QueueFullPolicy::Disconnect);
}

#[tokio::test]
async fn a_first_connect_resolves_on_hello_and_broadcasts_reach_the_frontend_before_the_names() {
    let h = Harness::new(live());
    let task = h.connect();
    let (endpoint, auth) = h.next_link().await;
    assert!(auth.contains(TOKEN), "the record's credential");
    endpoint.push(hello());
    joined("connect", task).await.expect("connected");
    assert_eq!(h.client.state(), ConnectionState::Connected);

    let agent = AgentId::new_v4();
    endpoint.push(text(&AgentEvent::AgentListUpdated {
        agents: vec![wire_agent(agent, "alpha")],
    }));
    endpoint.push(text(&AgentEvent::StatusChanged {
        agent_id: agent,
        status: AgentStatus::Killed,
        epoch: 1,
    }));
    wait_for("the broadcasts", || h.events.seen().len() >= 4).await;
    assert_eq!(
        h.events.seen(),
        [
            "status:connected:none".to_owned(),
            "agent_list:1".to_owned(),
            format!("names:{agent}=alpha"),
            format!("agent_status:{agent}:Killed:1"),
        ]
    );
}

#[tokio::test]
async fn a_cold_start_failure_shows_down_at_once_and_retries_without_limit_until_a_daemon_is_there()
{
    let h = Harness::new(Current::Absent);
    let err = joined("connect", h.connect())
        .await
        .expect_err("no daemon to attach to");
    assert!(matches!(err, HandshakeError::NoLiveDaemon(_)), "{err:?}");
    wait_for("Down", || h.states() == ["state:down"]).await;

    // Far past the transport's default budget (3) — the handle keeps reading the record.
    h.advance_until("ten failed attempts", || h.record.reads() >= 10)
        .await;
    assert!(
        !matches!(h.peer_state(), Some(PeerState::GaveUp(_)) | None),
        "the link never gives up on a missing daemon: {:?}",
        h.peer_state()
    );
    assert_eq!(
        h.statuses(),
        ["status:down:not_connected"],
        "one status: no Reconnecting, no second Down"
    );

    h.record.set(live());
    h.advance_until("a dial to the new daemon", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("connected", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    assert_eq!(h.states(), ["state:down", "state:connected"]);
}

#[tokio::test]
async fn ensure_never_searches_and_a_missing_daemon_shows_down() {
    let h = Harness::new(Current::Absent);
    let err = joined("ensure", h.ensure()).await.expect_err("no daemon");
    assert_eq!(
        err.to_string(),
        "no live daemon (no endpoint record) — is the daemon running?"
    );
    wait_for("Down", || h.states() == ["state:down"]).await;
}

// A record whose daemon is gone says so in the same shape — the endpoint source's cause in place of "no record".
#[tokio::test]
async fn ensure_on_a_stale_record_names_its_cause() {
    let h = Harness::new(Current::Unusable(
        "daemon.json names pid 4242 which is not alive".into(),
    ));
    let err = joined("ensure", h.ensure()).await.expect_err("no daemon");
    assert_eq!(
        err.to_string(),
        "no live daemon (daemon.json names pid 4242 which is not alive) — is the daemon running?"
    );
}

// Any other unreachable first failure keeps the connect text — only "no live daemon" is reworded.
#[tokio::test]
async fn ensure_on_a_busy_record_with_no_known_address_is_a_connect_failure() {
    let h = Harness::new(Current::Busy);
    let err = joined("ensure", h.ensure()).await.expect_err("no address");
    assert!(matches!(err, HandshakeError::Connect(_)), "{err:?}");
}

#[tokio::test]
async fn a_daemon_error_in_the_handshake_stops_for_good_without_a_second_dial() {
    let h = Harness::new(live());
    let task = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(text(&AgentEvent::Error {
        request_id: None,
        message: "auth failed".into(),
        launch_blocked: None,
        created_agent_id: None,
    }));
    endpoint.reject(LinkRefusal::NotAccepted.close());
    let err = joined("ensure", task).await.expect_err("refused");
    assert!(
        matches!(&err, HandshakeError::AuthRejected(text) if !text.is_empty() && !text.contains("auth failed")),
        "a fixed local text, nothing the daemon sent: {err:?}"
    );
    wait_for("gave up", || {
        h.peer_state() == Some(PeerState::GaveUp(GaveUpReason::Rejected))
    })
    .await;
    assert_eq!(h.statuses(), ["status:down:refused"]);

    for _ in 0..10 {
        h.clock.advance(Duration::from_secs(60));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(h.net.dials(), 1, "a refusal is never retried (ADR-0346)");
    assert_eq!(h.record.reads(), 1);
}

#[tokio::test]
async fn command_round_trips_and_their_failures_read_as_the_shell_texts() {
    let h = Harness::new(live());
    let list = || AgentCommand::ListAgents {
        request_id: RequestId::new(),
    };
    assert_eq!(
        h.client
            .send_command(list())
            .await
            .expect_err("not connected"),
        NOT_CONNECTED
    );
    assert_eq!(
        h.client
            .send_command(AgentCommand::Unsubscribe {
                agent_id: AgentId::new_v4()
            })
            .await
            .expect_err("no request id"),
        NO_REQUEST_ID
    );

    let endpoint = h.connected().await;

    let rid = RequestId::new();
    let task = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::ListAgents { request_id: rid })
                .await
        })
    };
    assert!(h.written(&endpoint).await.contains(&rid.0.to_string()));
    endpoint.push(text(&AgentEvent::Ack { request_id: rid }));
    assert!(matches!(
        joined("the reply", task).await,
        Ok(AgentEvent::Ack { request_id }) if request_id == rid
    ));

    // A daemon `Error` reply is the daemon's failure, not a local one (ADR-0281).
    let rid = RequestId::new();
    let task = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command_with_origin(AgentCommand::ListAgents { request_id: rid })
                .await
        })
    };
    h.written(&endpoint).await;
    endpoint.push(text(&AgentEvent::Error {
        request_id: Some(rid),
        message: "no such agent".into(),
        launch_blocked: None,
        created_agent_id: None,
    }));
    assert!(matches!(
        joined("the error reply", task).await,
        Err(CommandFailure::Daemon { message, .. }) if message == "no such agent"
    ));

    // Written, then the link drops before the reply.
    let task = {
        let client = h.client.clone();
        tokio::spawn(async move { client.send_command(list()).await })
    };
    h.written(&endpoint).await;
    endpoint.close();
    assert_eq!(
        joined("the dropped request", task)
            .await
            .expect_err("the link dropped"),
        crate::daemon_client::link::errors::SENT_OUTCOME_UNKNOWN
    );
}

/// The spawn adapters over a real link (ADR-0348 · ADR-0491): the bus spawner (`OwnedSpawner`) asks for the record on
/// the reply, the webview's (`PopupAcknowledged`) for the record on the popup's acknowledgement; `Spawned` keeps its
/// notices (`[]` when absent), its token and its changed flag; a daemon `Error` keeps its block reasons and
/// created-agent id next to its text.
#[tokio::test]
async fn the_spawn_adapters_ask_for_their_delivery_mode_and_keep_the_reply_structure() {
    use crate::commands::layout::{DaemonSpawner, OwnedSpawner};
    use crate::daemon_client::test_support::wire_agent;
    use crate::layout::{AgentSpawner, SpawnChoice, SpawnRefusal, SpawnedAgent};
    use engram_dashboard_protocol::SpawnDelivery;

    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let spawn = |bus: bool| {
        let client = h.client.clone();
        tokio::spawn(async move {
            let backend = Some(SpawnChoice {
                harness: "claude".into(),
                mode: None,
            });
            if bus {
                OwnedSpawner { client }
                    .spawn_by_cwd("C:/work".into(), backend)
                    .await
            } else {
                DaemonSpawner {
                    client: &client,
                    delivery: SpawnDelivery::PopupAcknowledged,
                }
                .spawn_by_cwd("C:/work".into(), backend)
                .await
            }
        })
    };
    let sent = |command: AgentCommand| match command {
        AgentCommand::SpawnByCwd {
            request_id,
            delivery,
            ..
        } => (request_id, delivery),
        other => panic!("expected SpawnByCwd, got {other:?}"),
    };
    let agent = AgentId::new_v4();
    let row = serde_json::json!({ "code": "skipped-field", "args": {}, "text": "t" });

    let task = spawn(true);
    let (rid, delivery) = sent(h.command(&endpoint).await);
    assert_eq!(
        delivery,
        SpawnDelivery::ReplyRecorded,
        "the bus spawner's reply records the notices"
    );
    endpoint.push(text(&AgentEvent::Spawned {
        request_id: rid,
        agent: wire_agent(agent, "a"),
        notices: Some(vec![row.clone()]),
        notice_token: None,
        notices_changed: true,
    }));
    assert_eq!(
        joined("spawned with notices", task).await,
        Ok(SpawnedAgent {
            id: agent.to_string(),
            notices: vec![row],
            notice_token: None,
            notices_changed: true,
            runtime: None,
        })
    );

    let task = spawn(false);
    let (rid, delivery) = sent(h.command(&endpoint).await);
    assert_eq!(
        delivery,
        SpawnDelivery::PopupAcknowledged,
        "the webview spawner leaves the record to its popup"
    );
    endpoint.push(text(&AgentEvent::Spawned {
        request_id: rid,
        agent: wire_agent(agent, "a"),
        notices: None,
        notice_token: Some("t-1".into()),
        notices_changed: true,
    }));
    assert_eq!(
        joined("parsing a token-bearing answer without rows (the daemon sends no token for an empty set — ADR-0503 d2)", task).await,
        Ok(SpawnedAgent {
            id: agent.to_string(),
            notices: Vec::new(),
            notice_token: Some("t-1".into()),
            notices_changed: true,
            runtime: None,
        })
    );

    let blocked = serde_json::json!({ "reasons": [{ "kind": "missing" }] })
        .as_object()
        .cloned();
    let task = spawn(true);
    let (rid, _) = sent(h.command(&endpoint).await);
    endpoint.push(text(&AgentEvent::Error {
        request_id: Some(rid),
        message: "INTERNAL: agent 'a' was created but did not start".into(),
        launch_blocked: blocked.clone(),
        created_agent_id: Some(agent),
    }));
    assert_eq!(
        joined("created asleep", task).await,
        Err(SpawnRefusal {
            message: "INTERNAL: agent 'a' was created but did not start".into(),
            launch_blocked: blocked,
            created_agent_id: Some(agent),
            live_agent_id: None,
            notices: Vec::new(),
        })
    );

    // ADR-0475: a preparing agent's adapter rides the answer.
    let runtime = engram_dashboard_protocol::RuntimeRef {
        plugin: "builtin-agent-harnesses".into(),
        adapter: "claude-acp".into(),
    };
    let mut preparing = wire_agent(agent, "a");
    preparing.status = engram_dashboard_protocol::AgentStatus::Preparing {
        runtime: runtime.clone(),
    };
    let task = spawn(true);
    let (rid, _) = sent(h.command(&endpoint).await);
    endpoint.push(text(&AgentEvent::Spawned {
        request_id: rid,
        agent: preparing,
        notices: None,
        notice_token: None,
        notices_changed: false,
    }));
    assert_eq!(
        joined("spawned preparing", task).await,
        Ok(SpawnedAgent {
            id: agent.to_string(),
            notices: Vec::new(),
            notice_token: None,
            notices_changed: false,
            runtime: Some(runtime),
        })
    );
}

#[tokio::test]
async fn close_shows_down_only_through_routing_and_the_ended_handle_gives_its_dial_registration_back(
) {
    let h = Harness::new(live());
    let _endpoint = h.connected().await;
    assert_eq!(h.link().dialer.registered(), 1);

    h.client.close();
    wait_for("Down", || h.client.state() == ConnectionState::Down).await;
    wait_for("the registration is given back", || {
        h.link().dialer.registered() == 0
    })
    .await;
    assert_eq!(
        h.statuses(),
        [
            "status:connected:none",
            "status:reconnecting:none",
            "status:down:none",
        ],
        "one emit each — an explicit close shows no band"
    );

    for _ in 0..5 {
        h.clock.advance(Duration::from_secs(60));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(h.net.dials(), 1, "a closed link does not reconnect");
}

// ADR-0346: with an actor that never gets to run, so nothing depends on how fast it is.
#[tokio::test]
async fn on_a_pc_the_first_refusal_is_the_last_dial_without_the_drivers_help() {
    let error = || {
        text(&AgentEvent::Error {
            request_id: None,
            message: "auth failed".into(),
            launch_blocked: None,
            created_agent_id: None,
        })
    };
    let retryable = || Close::new(CloseCode::HANDSHAKE_RETRYABLE, "stale token");
    type Refuse<'a> = &'a dyn Fn(&MemoryEndpoint);
    let refusals: [(&str, Refuse); 4] = [
        ("an Error, then nothing", &|end| end.push(error())),
        ("an Error, then an end without a code", &|end| {
            end.push(error());
            end.close();
        }),
        ("an Error, then 4006", &|end| {
            end.push(error());
            end.reject(retryable());
        }),
        ("4006 alone", &|end| end.reject(retryable())),
    ];
    for (what, refuse) in refusals {
        let mut b = Bench::new();
        b.add();
        wait_for("a link is opened", || b.net.open_endpoints() > 0).await;
        let endpoint = b.net.accept().unwrap();
        refuse(&endpoint);
        wait_for(what, || {
            b.peer_state() == Some(PeerState::GaveUp(GaveUpReason::Rejected))
        })
        .await;
        for _ in 0..10 {
            b.clock.advance(Duration::from_secs(60));
            settle().await;
        }
        assert_eq!(b.net.dials(), 1, "{what}");
    }
}

#[tokio::test]
async fn a_refusal_the_transport_would_retry_stops_the_link_after_one_dial() {
    let h = Harness::new(live());
    let task = h.ensure();
    let (endpoint, _) = h.next_link().await;
    // A bare retryable close code — `RejectKind::of` reads every refusal code but the terminal ones (4001, 4007 – 4009) so.
    endpoint.reject(Close::new(CloseCode::HANDSHAKE_RETRYABLE, "stale token"));
    let err = joined("ensure", task).await.expect_err("refused");
    assert!(
        matches!(&err, HandshakeError::AuthRejected(text) if !text.contains("stale token")),
        "{err:?}"
    );
    wait_for("the peer is removed", || {
        h.peer_state().is_none() && h.link().dialer.registered() == 0
    })
    .await;
    for _ in 0..10 {
        h.clock.advance(Duration::from_secs(60));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(h.net.dials(), 1, "no refusal is retried (ADR-0346)");
    assert_eq!(h.statuses(), ["status:down:not_connected"]);
}

#[tokio::test]
async fn a_connect_right_after_a_close_connects_again() {
    let h = Harness::new(live());
    let _endpoint = h.connected().await;

    h.client.close();
    let task = h.connect();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("connect", task).await.expect("connected again");
    wait_for("connected", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    assert_eq!(h.net.dials(), 2);
}

#[tokio::test]
async fn a_close_during_a_starts_search_wins_over_its_attach() {
    let (h, search) = Harness::with_search(live());
    let (entered, release) = search.hold();
    let task = h.start(StartOrigin::Request);
    wait_for("the search started", || entered.try_recv().is_ok()).await;

    h.client.close();
    release.send(()).unwrap();
    joined("start", task)
        .await
        .expect("the search found the daemon");
    for _ in 0..10 {
        h.clock.advance(Duration::from_secs(60));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(h.record.reads(), 0, "no handle was built");
    assert_eq!(h.link().dialer.registered(), 0);
    assert_eq!(h.peer_state(), None);
}

#[tokio::test]
async fn a_close_before_hello_answers_the_waiting_ensure() {
    let h = Harness::new(live());
    let task = h.ensure();
    // Held: a dropped endpoint is a failed link, not a close.
    let (_endpoint, _) = h.next_link().await;
    h.client.close();
    assert_eq!(
        joined("ensure", task).await,
        Err(HandshakeError::ClosedBeforeHello)
    );
}

#[tokio::test]
async fn a_fire_and_forget_goes_out_only_on_a_live_link() {
    let h = Harness::new(live());
    let (early, late) = (AgentId::new_v4(), AgentId::new_v4());
    let task = h.connect();
    let (endpoint, _) = h.next_link().await;
    assert!(
        matches!(h.peer_state(), Some(state) if !state.is_live()),
        "a peer that is not live yet: {:?}",
        h.peer_state()
    );
    h.client
        .send_fire_and_forget(AgentCommand::Unsubscribe { agent_id: early });
    endpoint.push(hello());
    joined("connect", task).await.expect("connected");
    h.client
        .send_fire_and_forget(AgentCommand::Unsubscribe { agent_id: late });
    let sent = h.written(&endpoint).await;
    assert!(sent.contains(&late.to_string()), "{sent}");
    assert!(!sent.contains(&early.to_string()), "{sent}");
}

#[tokio::test]
async fn dropping_the_client_closes_the_link_and_gives_its_one_registration_back() {
    let h = Harness::new(live());
    let _endpoint = h.connected().await;
    let dialer = h.link().dialer.clone();
    let registry = h.link().registry.clone();
    let key = h.link().key.clone();
    assert_eq!(dialer.registered(), 1);

    let Harness { client, daemon, .. } = h;
    drop(daemon);
    assert_eq!(Arc::strong_count(&client), 1);
    drop(client);
    wait_for("the actor is gone", || {
        dialer.registered() == 0 && registry.get(key.peer_id()).is_none()
    })
    .await;
}

/// An actor the test drives by hand — never spawned; its pumps' items wait unread in `_routable_rx`.
struct Bench {
    driver: Driver,
    events: Arc<RecordingEvents>,
    _client: LinkClient,
    /// What the client and the driver's own tasks sent to the driver; nobody takes it but the test.
    cmd_rx: tokio::sync::mpsc::UnboundedReceiver<DriverCmd>,
    routable_rx: tokio::sync::mpsc::Receiver<Routable>,
    net: MemoryNetwork,
    clock: ManualClock,
}

/// Discards the daemons the links reached.
struct NoAttached;

impl AttachedSink for NoAttached {
    fn attached(&self, _daemon: ProcessIdentity) {}
}

impl Bench {
    fn new() -> Self {
        Self::with(LinkRules::local())
    }

    fn with(rules: LinkRules) -> Self {
        let net = MemoryNetwork::new();
        let clock = ManualClock::new();
        let events = Arc::new(RecordingEvents::default());
        let (client, driver, cmd_rx, routable_rx) = LinkClient::build(
            net.dialer(),
            Record::new(live()),
            clock.handle(),
            Ports {
                events: events.clone(),
                names: events.clone(),
                router: Arc::new(OutputRouter::new()),
                windows: WindowChannelRegistry::default(),
                inbound: Arc::new(InboundSlot::new()),
                refusals: Arc::new(RefusalAlerts::new(Arc::new(RecordingRefusals::new()))),
                usage: SharedUsageInterest::default(),
                peer_cache: Arc::new(crate::daemon_client::peer_cache::PeerStateCache::default()),
                terminals: Arc::new(crate::terminals::Terminals::default()),
                attached: Arc::new(NoAttached),
                rules,
            },
        );
        Self {
            driver,
            events,
            _client: client,
            cmd_rx,
            routable_rx,
            net,
            clock,
        }
    }

    /// Adds a handle and returns its token.
    fn add(&mut self) -> HandleToken {
        let (first, _answer) = oneshot::channel();
        self.driver.add(0, None, false, first);
        self.driver.current.expect("a handle was added")
    }

    fn peer_state(&self) -> Option<PeerState> {
        let peer = self.driver.registry.get(self.driver.key.peer_id());
        peer.map(|peer| peer.peer_state())
    }

    /// Routes everything the pumps brought until `done`.
    async fn route_until(&mut self, what: &str, mut done: impl FnMut(&Driver) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(&self.driver) {
            assert!(Instant::now() < deadline, "not reached within 10 s: {what}");
            while let Ok(item) = self.routable_rx.try_recv() {
                self.driver.on_routable(item);
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    fn key(&self) -> DaemonKey {
        self.driver.key.clone()
    }
}

fn retryable_refusal(key: &DaemonKey) -> Incoming<ShellWire> {
    Incoming::Event(TransportEvent::ConnectFailed {
        peer: key.peer_id().clone(),
        attempt: 1,
        of: u32::MAX,
        cause: ConnectFailure::Rejected {
            kind: RejectKind::Retryable,
            code: CloseCode::HANDSHAKE_RETRYABLE,
            reason: "stale token".into(),
        },
        retry_in: Some(Duration::from_millis(500)),
    })
}

#[tokio::test]
async fn a_retryable_refusal_on_a_first_connect_gives_its_notice_before_down() {
    let mut b = Bench::new();
    let token = b.add();
    let key = b.key();
    let out = b.driver.route_item(&key, token, retryable_refusal(&key));
    assert!(
        matches!(
            out.as_slice(),
            [
                Routed::Notice(LinkNotice::Refused {
                    code: CloseCode::HANDSHAKE_RETRYABLE
                }),
                Routed::Status(ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::NotConnected { refused: false }),
                    cause: None,
                }),
            ]
        ),
        "the order of a terminal refusal: {out:?}"
    );
    assert!(
        b.driver.registry.get(key.peer_id()).is_none(),
        "the peer stopped"
    );
}

#[tokio::test]
async fn a_late_refusal_of_a_handle_the_user_closed_gives_no_notice() {
    let mut b = Bench::new();
    let token = b.add();
    let key = b.key();
    b.driver.close();
    let out = b.driver.route_item(&key, token, retryable_refusal(&key));
    assert!(
        !out.iter().any(|r| matches!(r, Routed::Notice(_))),
        "{out:?}"
    );
}

// A stop leaves the link open: the daemon's exit is the link's normal loss, and its first failed reconnect shows ① while
//   the state stays `reconnecting` (D1).
#[tokio::test]
async fn after_the_daemon_exits_the_links_first_failed_reconnect_shows_band_one() {
    let mut b = Bench::new();
    let token = b.add();
    let key = b.key();
    let g = Generation(1);
    let items = [
        bench_connected(&b, g),
        Incoming::Event(TransportEvent::Disconnected {
            peer: key.peer_id().clone(),
            generation: g,
            cause: DisconnectCause::PeerClosed,
        }),
        Incoming::Event(TransportEvent::ConnectFailed {
            peer: key.peer_id().clone(),
            attempt: 1,
            of: u32::MAX,
            cause: ConnectFailure::Unreachable(engram_dashboard_transport::LinkError::new(
                "connection refused",
            )),
            retry_in: Some(Duration::from_millis(500)),
        }),
    ];
    for item in items {
        bench_route(&mut b, token, item);
    }
    assert_eq!(
        status_lines(&b.events.seen()),
        [
            "status:connected:none",
            "status:reconnecting:none",
            "status:reconnecting:not_connected",
        ]
    );
}

#[tokio::test]
async fn a_handle_routed_as_connected_counts_as_live_until_its_loss_is_routed() {
    let mut b = Bench::new();
    let token = b.add();
    let key = b.key();
    let connected = Incoming::Event(TransportEvent::Connected {
        peer: key.peer_id().clone(),
        generation: engram_dashboard_transport::Generation(1),
    });
    let _ = b.driver.route_item(&key, token, connected);
    let peer_state = b.driver.registry.get(key.peer_id()).map(|p| p.peer_state());
    assert!(
        matches!(peer_state, Some(state) if !state.is_live()),
        "the routed branch alone — the bench's peer is not live: {peer_state:?}"
    );
    assert!(b.driver.is_live());

    let (first, mut answer) = oneshot::channel();
    b.driver.add(0, None, false, first);
    assert_eq!(answer.try_recv(), Ok(Ok(())));
    assert_eq!(b.driver.current, Some(token), "no re-add");
    assert_eq!(b.driver.dialer.registered(), 1);
}

// The order the frontend relies on (`src/api/tauriTransport.ts` `doConnect`): the status watch and
// the frontend's `connected` come before the connect resolves.
#[tokio::test]
async fn a_connect_resolves_only_after_its_connected_is_shown() {
    let mut b = Bench::new();
    let (first, answer) = oneshot::channel();
    b.driver.add(0, None, false, first);
    let token = b.driver.current.expect("a handle was added");
    let answer = Arc::new(Mutex::new(answer));
    let seen = Arc::new(Mutex::new(None));
    {
        let (answer, seen, status) = (answer.clone(), seen.clone(), b._client.status_rx());
        b.events.then_on_connected(move || {
            let unanswered = matches!(
                answer.lock().unwrap().try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            );
            *seen.lock().unwrap() = Some((unanswered, status.borrow().state));
        });
    }
    let key = b.key();
    let connected = bench_connected(&b, Generation(1));
    b.driver.on_routable(Routable::Item {
        key,
        token,
        item: connected,
    });
    assert_eq!(
        *seen.lock().unwrap(),
        Some((true, ConnectionState::Connected)),
        "(not answered yet, state) when the frontend heard `connected`"
    );
    assert_eq!(answer.lock().unwrap().try_recv(), Ok(Ok(())));
}

// The endpoint a start's search found is the first dial's fallback: a record held busy right after the search (a
// daemon it just spawned) still connects to that daemon, with its credential.
#[tokio::test]
async fn a_start_dials_the_daemon_its_search_found_while_the_record_is_busy() {
    let (h, search) = Harness::with_search(Current::Busy);
    search.finds();
    let task = h.start(StartOrigin::Request);
    let (endpoint, auth) = h.next_link().await;
    assert!(auth.contains(TOKEN), "the found endpoint's credential");
    assert!(
        h.record.reads() >= 1,
        "the dial still read the record first"
    );
    endpoint.push(hello());
    joined("start", task).await.expect("started");
    assert_eq!(h.client.state(), ConnectionState::Connected);
}

// The replay deadline sweep runs only while a replay waits for its deadline — an idle actor sets no timer.
#[tokio::test]
async fn an_idle_actor_sets_no_timer() {
    let h = Harness::new(live());
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(h.clock.sleepers(), 0);
    drop(h);
}

#[tokio::test]
async fn a_close_answers_the_waiting_connect_at_once_and_a_later_add_waits_for_its_own_handle() {
    let mut b = Bench::new();
    let (first, mut answer_a) = oneshot::channel();
    b.driver.add(0, None, false, first);
    let old = b.driver.current.expect("a handle");
    b.driver.close();
    assert_eq!(
        answer_a.try_recv(),
        Ok(Err(HandshakeError::ClosedBeforeHello)),
        "answered by the close itself, before the old Closed is routed"
    );

    let (second, mut answer_b) = oneshot::channel();
    b.driver.add(0, None, false, second);
    assert_ne!(b.driver.current, Some(old));
    assert_eq!(
        answer_b.try_recv(),
        Err(oneshot::error::TryRecvError::Empty),
        "still waiting for the new handle"
    );
}

/// A user close, then a connect whose new handle cannot reach the daemon — the old handle's `Disconnected` · `Closed`
/// routed before the re-add or after it (as the actor's `select!` happens to order them).
async fn close_then_failed_reconnect(old_tail_first: bool) -> ConnectionState {
    let mut b = Bench::new();
    let old = b.add();
    let key = b.key();
    let peer = key.peer_id().clone();
    let g = engram_dashboard_transport::Generation(1);
    let connected = Incoming::Event(TransportEvent::Connected {
        peer: peer.clone(),
        generation: g,
    });
    let out = b.driver.route_item(&key, old, connected);
    b.driver.apply(out);
    b.driver.close();
    let tail = || {
        [
            Incoming::Event(TransportEvent::Disconnected {
                peer: peer.clone(),
                generation: g,
                cause: DisconnectCause::Explicit,
            }),
            Incoming::Event(TransportEvent::Closed {
                peer: peer.clone(),
                generation: g,
                cause: DisconnectCause::Explicit,
            }),
        ]
    };
    if old_tail_first {
        for item in tail() {
            let out = b.driver.route_item(&key, old, item);
            b.driver.apply(out);
        }
    }
    let new = b.add();
    if !old_tail_first {
        for item in tail() {
            let out = b.driver.route_item(&key, old, item);
            b.driver.apply(out);
        }
    }
    let failed = Incoming::Event(TransportEvent::ConnectFailed {
        peer: peer.clone(),
        attempt: 1,
        of: u32::MAX,
        cause: ConnectFailure::Unreachable(engram_dashboard_transport::LinkError::new(
            "connection refused",
        )),
        retry_in: Some(Duration::from_millis(500)),
    });
    let out = b.driver.route_item(&key, new, failed);
    b.driver.apply(out);
    let state = b.driver.status_tx.borrow().state;
    state
}

#[tokio::test]
async fn a_close_then_a_connect_that_cannot_reach_the_daemon_shows_down_in_either_order() {
    assert_eq!(
        close_then_failed_reconnect(true).await,
        ConnectionState::Down
    );
    assert_eq!(
        close_then_failed_reconnect(false).await,
        ConnectionState::Down
    );
}

#[tokio::test]
async fn a_retryable_refusal_of_a_replaced_handle_leaves_the_current_peer_alone() {
    let mut b = Bench::new();
    let old = b.add();
    let new = b.add();
    assert_ne!(old, new, "a re-add — the first handle never went live");
    let key = b.key();
    let out = b.driver.route_item(&key, old, retryable_refusal(&key));
    assert!(
        !out.iter().any(|r| matches!(r, Routed::Notice(_))),
        "{out:?}"
    );
    assert_eq!(b.driver.current, Some(new));
    assert!(
        b.driver.registry.get(key.peer_id()).is_some(),
        "the new peer was not stopped"
    );
}

// ── subscribe · unsubscribe · replay · output (3-2 U3b) ──────────────────────────────────────────

/// A window channel registered as the main window — it records the frames the actor relays to it, taken out of their messages.
fn recording_window(client: &DaemonClient) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = got.clone();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Raw(bytes) = body {
            sink.lock().unwrap().extend(frames_in(&bytes));
        }
        Ok(())
    });
    register_window(&client.registry, MAIN_WINDOW_LABEL.to_owned(), channel);
    got
}

/// `(generation, failed)` of every replay marker the window got, in order.
fn markers(window: &Mutex<Vec<Vec<u8>>>) -> Vec<(u64, bool)> {
    window
        .lock()
        .unwrap()
        .iter()
        .filter(|frame| frame.first() == Some(&MARKER_TAG))
        .map(|frame| {
            let generation = u64::from_be_bytes(frame[21..29].try_into().unwrap());
            (generation, frame[29] & 0b10 != 0)
        })
        .collect()
}

fn ack(agent_id: AgentId, epoch: u32) -> AgentEvent {
    AgentEvent::SubscribeAck {
        agent_id,
        action: SubscribeAction::Reset,
        current_epoch: epoch,
        oldest_seq: 0,
        latest_seq: 0,
        replay_from: 0,
        truncated: false,
        continues_conversation: false,
        pty: None,
        pty_sizes: vec![],
    }
}

fn is_subscribe(cmd: &AgentCommand, agent: AgentId, known: Option<u32>) -> bool {
    matches!(cmd, AgentCommand::Subscribe { agent_id, epoch, after_seq: None } if *agent_id == agent && *epoch == known)
}

fn is_unsubscribe(cmd: &AgentCommand, agent: AgentId) -> bool {
    matches!(cmd, AgentCommand::Unsubscribe { agent_id } if *agent_id == agent)
}

#[tokio::test]
async fn a_replay_goes_out_once_its_completion_marks_the_window_and_the_merged_request_follows() {
    let h = Harness::new(live());
    let agent = AgentId::new_v4();
    assert_eq!(
        h.client.request_replay(agent).await,
        Err(NOT_CONNECTED.to_owned())
    );
    let endpoint = h.connected().await;
    let window = recording_window(&h.client);
    h.client.router.set_visible_agents_for_test(&[agent]);

    let first = h.client.request_replay(agent).await.expect("written");
    assert!(is_subscribe(&h.command(&endpoint).await, agent, None));
    let merged = h.client.request_replay(agent).await.expect("merged");
    assert!(merged > first, "{merged} after {first}");
    // A later write on the same queue — nothing went out for the merged request before it.
    let other = AgentId::new_v4();
    h.client.unsubscribe(other);
    assert!(is_unsubscribe(&h.command(&endpoint).await, other));

    endpoint.push(text(&ack(agent, 7)));
    endpoint.push(text(&AgentEvent::ReplayComplete {
        agent_id: agent,
        epoch: 7,
    }));
    assert!(
        is_subscribe(&h.command(&endpoint).await, agent, Some(7)),
        "the merged request follows with the epoch the Ack taught"
    );
    wait_for("the success marker", || !markers(&window).is_empty()).await;
    assert_eq!(markers(&window), [(first, false)]);

    // The second marker comes inside the output wait the first one opened (`output_batch`).
    wait_for("the output timer is armed", || {
        h.clock.sleeper_due_in(OUTPUT_WAIT)
    })
    .await;
    endpoint.push(text(&AgentEvent::SubscribeFailed {
        agent_id: agent,
        reason: "no such agent".into(),
    }));
    h.clock.advance(OUTPUT_WAIT);
    wait_for("the failure marker", || markers(&window).len() == 2).await;
    assert_eq!(markers(&window), [(first, false), (merged, true)]);
}

#[tokio::test]
async fn output_frames_reach_only_the_windows_that_show_their_agent() {
    let h = Harness::new(live());
    let (shown, hidden) = (AgentId::new_v4(), AgentId::new_v4());
    let endpoint = h.connected().await;
    let window = recording_window(&h.client);
    h.client.router.set_visible_agents_for_test(&[shown]);

    let frame = encode_terminal_frame(shown, 1, 0, b"hi");
    endpoint.push(Frame::Binary(encode_terminal_frame(hidden, 1, 0, b"no")));
    endpoint.push(Frame::Binary(frame.clone()));
    wait_for("the shown agent's frame", || {
        !window.lock().unwrap().is_empty()
    })
    .await;
    assert_eq!(
        *window.lock().unwrap(),
        [frame],
        "in order — the hidden one went nowhere"
    );
}

#[tokio::test]
async fn a_frame_too_short_to_read_drops_the_connection_and_the_next_one_replays_afresh() {
    let h = Harness::new(live());
    let agent = AgentId::new_v4();
    let old = h.connected().await;
    h.client.router.set_visible_agents_for_test(&[agent]);
    h.client.request_replay(agent).await.expect("written");
    assert!(is_subscribe(&h.command(&old).await, agent, None));

    old.push(Frame::Binary(vec![0; 3]));
    wait_for("Reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;
    wait_for("the backoff", || h.peer_state() == Some(PeerState::Backoff)).await;
    // The redial waits the backoff (base less its jitter is above this) — a daemon that keeps sending a short frame
    // cannot drive a reconnect loop.
    tokio::time::sleep(Duration::from_millis(20)).await;
    h.clock.advance(Duration::from_millis(399));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(h.net.dials(), 1, "no redial before the backoff ran out");
    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("connected again", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    assert_eq!(h.net.dials(), 2);

    h.client
        .request_replay(agent)
        .await
        .expect("a fresh replay");
    assert!(
        is_subscribe(&h.command(&endpoint).await, agent, None),
        "the lost connection's flight was cleared — this one goes out instead of merging"
    );
}

#[tokio::test]
async fn a_replay_without_progress_gets_one_failure_marker_after_the_deadline_on_the_injected_clock(
) {
    let h = Harness::new(live());
    let agent = AgentId::new_v4();
    let endpoint = h.connected().await;
    let window = recording_window(&h.client);
    h.client.router.set_visible_agents_for_test(&[agent]);
    let generation = h.client.request_replay(agent).await.expect("written");
    h.command(&endpoint).await;
    // The link stays live while the clock moves: none of its own timers on this clock fires within the advance.
    let policy = link_policy();
    let advanced = REPLAY_DEADLINE + Duration::from_secs(1);
    assert!(
        advanced < policy.ping_interval && advanced < policy.idle_timeout,
        "{policy:?}"
    );

    h.clock.advance(REPLAY_DEADLINE - Duration::from_secs(1));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(markers(&window).is_empty(), "not before the deadline");
    h.clock.advance(Duration::from_secs(2));
    // Far less real time than one real 1 s tick — the sweep runs on the injected clock.
    let real = Instant::now();
    while markers(&window).is_empty() {
        assert!(
            real.elapsed() < Duration::from_millis(500),
            "no failure marker within 500 ms of real time"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(markers(&window), [(generation, true)]);
    assert_eq!(h.client.state(), ConnectionState::Connected);

    // The slot stays taken (no answer came): another request merges and writes nothing.
    h.client.request_replay(agent).await.expect("merged");
    let other = AgentId::new_v4();
    h.client.unsubscribe(other);
    assert!(is_unsubscribe(&h.command(&endpoint).await, other));
}

// A1 safety on the single actor (TRD §6-2 U3): a replay request a dying popout's webview sends after its close request unsubscribed sends no Subscribe; a request for an agent another window shows goes out.
#[tokio::test]
async fn a_replay_request_after_the_close_request_sends_no_subscribe() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let client: &DaemonClient = &h.client;
    let state = LayoutState::new();
    let subs = RouterSubs {
        router: &client.router,
        client,
    };
    let (shown, gone) = (AgentId::new_v4(), AgentId::new_v4());
    let (view, slot) = active_slot(&state, MAIN_WINDOW_LABEL);
    apply::assign_agent(
        &state,
        &subs,
        &NoLayoutEvents,
        view,
        slot,
        shown.to_string(),
    )
    .expect("assigned in main");
    state.0.lock().unwrap().create_window(POPUP).unwrap();
    let (view, slot) = active_slot(&state, POPUP);
    apply::assign_agent(&state, &subs, &NoLayoutEvents, view, slot, gone.to_string())
        .expect("assigned in the popout");

    close_requested_popup_window(POPUP, &state, &client.router, client);
    assert_eq!(
        client.request_replay(gone).await,
        Err(REPLAY_UNSENT.to_owned()),
        "no window shows it — no generation"
    );
    client
        .request_replay(shown)
        .await
        .expect("a shown agent still subscribes");
    // A later write on the same queue closes the list.
    let other = AgentId::new_v4();
    client.unsubscribe(other);

    let sent = h.commands(&endpoint, 3).await;
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(
        is_unsubscribe(&sent[0], gone),
        "the close request's unsubscribe first: {sent:?}"
    );
    assert!(is_subscribe(&sent[1], shown, None), "{sent:?}");
    assert!(
        is_unsubscribe(&sent[2], other),
        "no Subscribe for the agent no window shows: {sent:?}"
    );
}

// A2 (TRD §6-2 U3): the names sink gets each daemon list after the frontend event, as it came; a broadcast that is not a list does not reach it.
#[tokio::test]
async fn agent_names_sink_receives_each_daemon_list_after_the_frontend_event() {
    let h = Harness::new(live());
    let (a1, a2) = (AgentId::new_v4(), AgentId::new_v4());
    let endpoint = h.connected().await;
    for event in [
        AgentEvent::AgentListUpdated {
            agents: vec![wire_agent(a1, "myproj"), wire_agent(a2, "myproj(1)")],
        },
        AgentEvent::StatusChanged {
            agent_id: a1,
            status: AgentStatus::Killed,
            epoch: 1,
        },
        AgentEvent::AgentListUpdated {
            agents: vec![wire_agent(a1, "renamed")],
        },
    ] {
        endpoint.push(text(&event));
    }
    wait_for("six lines", || h.events.seen().len() >= 6).await;
    assert_eq!(
        h.events.seen(),
        [
            "status:connected:none".to_owned(),
            "agent_list:2".to_owned(),
            format!("names:{a1}=myproj,{a2}=myproj(1)"),
            format!("agent_status:{a1}:Killed:1"),
            "agent_list:1".to_owned(),
            format!("names:{a1}=renamed"),
        ]
    );
}

// ── same-key re-add (3-2 U3) ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_connect_overtaken_by_a_re_add_gets_the_new_handles_answer() {
    let h = Harness::new(live());
    let first = h.ensure();
    // Held without Hello — the first handle waits in its handshake.
    let (_held, _) = h.next_link().await;
    let second = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    assert_eq!(joined("the second ensure", second).await, Ok(()));
    assert_eq!(
        joined("the first ensure", first).await,
        Ok(()),
        "the re-add carried on its connect"
    );
}

#[tokio::test]
async fn a_re_add_of_a_once_connected_key_shows_its_first_failure_as_down() {
    let h = Harness::new(live());
    let old = h.connected().await;
    old.close();
    wait_for("Reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;

    h.record.set(Current::Absent);
    let err = joined("ensure", h.ensure()).await.expect_err("no daemon");
    assert!(matches!(err, HandshakeError::NoLiveDaemon(_)), "{err:?}");
    assert_eq!(
        h.states(),
        ["state:connected", "state:reconnecting", "state:down"],
        "an explicit connect that fails shows Down"
    );
}

#[tokio::test]
async fn a_re_add_keeps_the_new_flight_list_and_names_when_the_old_handles_tail_comes_after_the_new_snapshot(
) {
    let h = Harness::new(live());
    let agent = AgentId::new_v4();
    let old_endpoint = h.connected().await;
    let old = h.current_handle().await;
    // The old handle loses its link and waits in its backoff — the clock is not moved.
    old_endpoint.close();
    wait_for("Reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;

    let task = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("ensure", task)
        .await
        .expect("the new handle connected");
    assert_ne!(h.current_handle().await, old, "a re-add");

    let window = recording_window(&h.client);
    h.client.router.set_visible_agents_for_test(&[agent]);
    let generation = h.client.request_replay(agent).await.expect("written");
    h.command(&endpoint).await;
    endpoint.push(text(&AgentEvent::AgentListUpdated {
        agents: vec![wire_agent(agent, "new")],
    }));
    let names = format!("names:{agent}=new");
    wait_for("the new snapshot", || h.events.seen().contains(&names)).await;
    let before = h.events.seen();

    // The old supervisor's tail, routed only now — with a newer generation than the new connection's (a displaced
    // supervisor can still finish a handshake), so only the handle check drops it.
    let key = h.link().key.clone();
    let peer = key.peer_id().clone();
    let newer = Generation(
        h.link()
            .registry
            .get(&peer)
            .expect("the new peer")
            .generation()
            .0
            + 1,
    );
    let tail = [
        Incoming::Event(TransportEvent::Connected {
            peer: peer.clone(),
            generation: newer,
        }),
        Incoming::Message(Arrival {
            peer: peer.clone(),
            generation: newer,
            msg: ShellIn::Event(AgentEvent::AgentListUpdated {
                agents: vec![wire_agent(agent, "stale")],
            }),
        }),
        Incoming::Event(TransportEvent::Disconnected {
            peer: peer.clone(),
            generation: newer,
            cause: DisconnectCause::PeerClosed,
        }),
        retryable_refusal(&key),
        Incoming::Event(TransportEvent::Closed {
            peer: peer.clone(),
            generation: newer,
            cause: DisconnectCause::Explicit,
        }),
    ];
    for item in tail {
        h.link()
            .routable_tx
            .send(Routable::Item {
                key: key.clone(),
                token: old,
                item,
            })
            .await
            .expect("the actor runs");
    }

    endpoint.push(text(&ack(agent, 3)));
    endpoint.push(text(&AgentEvent::ReplayComplete {
        agent_id: agent,
        epoch: 3,
    }));
    wait_for("the success marker", || !markers(&window).is_empty()).await;
    assert_eq!(
        markers(&window),
        [(generation, false)],
        "the new flight was not cleared"
    );
    assert_eq!(
        h.events.seen(),
        before,
        "no stale list or names, no state edge"
    );
    assert_eq!(h.client.state(), ConnectionState::Connected);
    assert!(
        h.peer_state().is_some_and(|state| state.is_live()),
        "the old handle's refusal did not stop the new peer: {:?}",
        h.peer_state()
    );
}

#[tokio::test]
async fn a_merged_replay_request_whose_last_window_closed_meanwhile_writes_nothing_and_frees_the_slot(
) {
    let h = Harness::new(live());
    let agent = AgentId::new_v4();
    let endpoint = h.connected().await;
    h.client.router.set_visible_agents_for_test(&[agent]);
    h.client.request_replay(agent).await.expect("written");
    assert!(is_subscribe(&h.command(&endpoint).await, agent, None));
    h.client.request_replay(agent).await.expect("merged");

    // Its last window closes — the layout rebuilds the routing and unsubscribes.
    h.client.router.set_visible_agents_for_test(&[]);
    h.client.unsubscribe(agent);
    assert!(is_unsubscribe(&h.command(&endpoint).await, agent));
    endpoint.push(text(&ack(agent, 4)));
    endpoint.push(text(&AgentEvent::ReplayComplete {
        agent_id: agent,
        epoch: 4,
    }));
    // A broadcast behind them on the same connection: once it reached the frontend, the actor has taken both events
    // and written whatever they made it write.
    endpoint.push(text(&AgentEvent::AgentListUpdated {
        agents: vec![wire_agent(agent, "barrier")],
    }));
    let names = format!("names:{agent}=barrier");
    wait_for("the barrier list", || h.events.seen().contains(&names)).await;
    let other = AgentId::new_v4();
    h.client.unsubscribe(other);
    assert!(
        is_unsubscribe(&h.command(&endpoint).await, other),
        "no Subscribe after the agent's Unsubscribe"
    );

    // A window shows it again: the slot is free, so the request goes out instead of merging.
    h.client.router.set_visible_agents_for_test(&[agent]);
    h.client.request_replay(agent).await.expect("written");
    assert!(is_subscribe(&h.command(&endpoint).await, agent, Some(4)));
}

#[test]
fn a_subscribe_refusal_logs_the_daemons_reason_masked() {
    let agent = AgentId::new_v4();
    let mut flight = ReplayFlightSet::new(REPLAY_DEADLINE);
    let mut subs = HashMap::new();
    let router = OutputRouter::new();
    let lines = Arc::new(Mutex::new(Vec::new()));
    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        apply_replay_event(
            &AgentEvent::SubscribeFailed {
                agent_id: agent,
                reason: "evil\nline\u{1b}[31m".into(),
            },
            &mut flight,
            &mut subs,
            &router,
            std::time::Instant::now(),
            &mut |_: &[WindowLabel], _: &[u8]| {},
        )
    });
    let lines = lines.lock().unwrap();
    let warn = lines
        .iter()
        .find(|line| line.starts_with("level=WARN ") && line.contains(&agent.to_string()))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(warn.contains("reason=evilline[31m "), "{warn}");
    assert!(!warn.contains('\n') && !warn.contains('\u{1b}'), "{warn:?}");
}

#[tokio::test]
async fn after_a_frame_too_short_to_read_nothing_more_of_that_connection_is_relayed() {
    let h = Harness::new(live());
    let agent = AgentId::new_v4();
    let old = h.connected().await;
    let window = recording_window(&h.client);
    h.client.router.set_visible_agents_for_test(&[agent]);
    h.client.request_replay(agent).await.expect("written");
    assert!(is_subscribe(&h.command(&old).await, agent, None));
    old.push(text(&ack(agent, 2)));

    // The unreadable frame, then what the daemon sent behind it on the same connection.
    old.push(Frame::Binary(vec![0; 3]));
    old.push(Frame::Binary(encode_terminal_frame(agent, 2, 0, b"after")));
    old.push(text(&AgentEvent::ReplayComplete {
        agent_id: agent,
        epoch: 2,
    }));
    wait_for("the backoff", || h.peer_state() == Some(PeerState::Backoff)).await;
    // Everything the old connection delivered is routed by the time its `Disconnected` made the state Reconnecting.
    wait_for("Reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;
    assert!(
        window.lock().unwrap().is_empty(),
        "neither the frame behind the unreadable one nor a success marker: {:?}",
        markers(&window)
    );

    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("connected again", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    h.client
        .request_replay(agent)
        .await
        .expect("a fresh replay");
    assert!(is_subscribe(&h.command(&endpoint).await, agent, Some(2)));
}

// ── a connection being dropped (bench) ──────────────────────────────────────────────────────────

/// Routes `item` for the bench's handle and applies what routing returns.
fn bench_route(b: &mut Bench, token: HandleToken, item: Incoming<ShellWire>) {
    let key = b.key();
    let out = b.driver.route_item(&key, token, item);
    b.driver.apply(out);
}

fn bench_message(b: &Bench, generation: Generation, msg: ShellIn) -> Incoming<ShellWire> {
    Incoming::Message(Arrival {
        peer: b.key().peer_id().clone(),
        generation,
        msg,
    })
}

fn bench_connected(b: &Bench, generation: Generation) -> Incoming<ShellWire> {
    Incoming::Event(TransportEvent::Connected {
        peer: b.key().peer_id().clone(),
        generation,
    })
}

#[tokio::test]
async fn a_short_frame_in_a_closed_links_tail_still_stops_relaying_that_connection() {
    let mut b = Bench::new();
    let agent = AgentId::new_v4();
    let g = Generation(1);
    let token = b.add();
    let connected = bench_connected(&b, g);
    bench_route(&mut b, token, connected);
    b.driver.router.set_visible_agents_for_test(&[agent]);
    let got = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let sink = got.clone();
    register_window(
        &b.driver.windows,
        MAIN_WINDOW_LABEL.to_owned(),
        Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                sink.lock().unwrap().push(bytes);
            }
            Ok(())
        }),
    );
    // A replay in flight on g, acknowledged.
    let now = b.driver.clock.now();
    assert!(b.driver.flight.request_replay(agent, now).send_now);
    let acked = bench_message(&b, g, ShellIn::Event(ack(agent, 2)));
    bench_route(&mut b, token, acked);

    // The user closes; g's tail is still routed — the registry holds no peer any more.
    b.driver.close();
    assert!(b.driver.registry.get(b.key().peer_id()).is_none());
    for msg in [
        ShellIn::Output(vec![0; 3]),
        ShellIn::Output(encode_terminal_frame(agent, 2, 0, b"after")),
        ShellIn::Event(AgentEvent::ReplayComplete {
            agent_id: agent,
            epoch: 2,
        }),
    ] {
        let item = bench_message(&b, g, msg);
        bench_route(&mut b, token, item);
    }
    assert!(got.lock().unwrap().is_empty(), "nothing relayed, no marker");
    assert_eq!(b.driver.dropping, Some(g));
    assert_eq!(b.driver.open, None);
}

#[tokio::test]
async fn a_subscribe_that_cannot_be_written_ends_the_connection_for_the_actor_until_its_link_down()
{
    let mut b = Bench::new();
    let agent = AgentId::new_v4();
    let g = Generation(1);
    let token = b.add();
    // Routed as connected while the bench's peer is not live — the write fails.
    let connected = bench_connected(&b, g);
    bench_route(&mut b, token, connected);
    b.driver.router.set_visible_agents_for_test(&[agent]);
    assert_eq!(
        b.driver.request_replay(agent),
        Err(REPLAY_UNSENT.to_owned())
    );
    assert_eq!(b.driver.open, None);
    assert_eq!(b.driver.dropping, Some(g));
    assert_eq!(
        b.driver.request_replay(agent),
        Err(NOT_CONNECTED.to_owned())
    );

    let lost = Incoming::Event(TransportEvent::Disconnected {
        peer: b.key().peer_id().clone(),
        generation: g,
        cause: DisconnectCause::WriteFailed,
    });
    bench_route(&mut b, token, lost);
    assert_eq!(b.driver.dropping, None, "cleared by g's LinkDown");
}

// ── daemon commands · registration · usage interest (3-2 U3c) ───────────────────────────────────

/// A command name the shell table does not hold — [`HeldView`] takes it.
const HELD: &str = "view.held";

/// A webview port that takes [`HELD`] and answers it only once the test releases it.
#[derive(Default)]
struct HeldView {
    entered: AtomicUsize,
    answered: Arc<AtomicUsize>,
    release: Arc<tokio::sync::Notify>,
}

impl ViewCommandPort for HeldView {
    fn declarations(&self) -> Vec<CommandDecl> {
        Vec::new()
    }

    fn lookup(&self, name: &str) -> OwnerLookup {
        if name == HELD {
            OwnerLookup::Available(OwnerToken::new("view"))
        } else {
            OwnerLookup::Unknown
        }
    }

    fn dispatch(
        &self,
        env: CommandEnvelope,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = BusReply> + Send>> {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let (release, answered) = (self.release.clone(), self.answered.clone());
        Box::pin(async move {
            release.notified().await;
            answered.fetch_add(1, Ordering::SeqCst);
            BusReply::ok(env.request_id, serde_json::json!({}))
        })
    }
}

fn command_request(name: &str) -> (engram_dashboard_command::RequestId, AgentEvent) {
    let envelope = CommandEnvelope {
        name: name.to_owned(),
        request_id: engram_dashboard_command::RequestId::new(),
        owner: OwnerToken::new("shell"),
        proto_ver: CATALOG_VERSION,
        args: serde_json::json!({}),
    };
    let event = AgentEvent::CommandRequest {
        envelope: serde_json::value::to_raw_value(&envelope).unwrap(),
    };
    (envelope.request_id, event)
}

fn label(cmd: &AgentCommand) -> String {
    match cmd {
        AgentCommand::UsageSubscribe { vendors } => {
            let vendors: Vec<String> = vendors.iter().map(|v| format!("{v:?}")).collect();
            format!("usage[{}]", vendors.join(","))
        }
        AgentCommand::RegisterCommands { .. } => "register".to_owned(),
        AgentCommand::CommandOutcome { reply } => {
            match protocol_state::reply_from_wire(reply).map(|reply| reply.outcome) {
                Ok(Ok(_)) => "outcome:ok".to_owned(),
                Ok(Err(e)) => format!("outcome:err:{e:?}"),
                Err(e) => format!("outcome:broken:{e}"),
            }
        }
        AgentCommand::RefreshUsageLimits { vendor, .. } => format!("refresh:{vendor:?}"),
        AgentCommand::Unsubscribe { agent_id } => format!("unsubscribe:{agent_id}"),
        AgentCommand::ListAgents { .. } => "list".to_owned(),
        AgentCommand::SetUiLanguage { language } => format!("language:{language}"),
        AgentCommand::PeerSubscribe { subscribed, agents } => format!("peer:{subscribed}:{agents}"),
        other => format!("{other:?}"),
    }
}

/// Queues an unsubscribe on the actor as an order marker and returns its label.
fn marker(client: &DaemonClient) -> String {
    let agent = AgentId::new_v4();
    client.unsubscribe(agent);
    format!("unsubscribe:{agent}")
}

/// The usage state's socket epoch — what the webview pull gets.
fn usage_socket(client: &DaemonClient) -> u64 {
    client
        .usage_interest()
        .lock()
        .snapshot_for_webview(Instant::now())
        .socket_epoch
}

impl Harness {
    /// Drops the daemon link and lets the link redial; returns the daemon side of the new link once connected.
    async fn reconnected(&self, old: &MemoryEndpoint) -> Arc<MemoryEndpoint> {
        old.close();
        wait_for("Reconnecting", || {
            self.client.state() == ConnectionState::Reconnecting
        })
        .await;
        self.advance_until("the redial", || self.net.open_endpoints() > 0)
            .await;
        let (endpoint, _) = self.next_link().await;
        endpoint.push(hello());
        wait_for("connected again", || {
            self.client.state() == ConnectionState::Connected
        })
        .await;
        endpoint
    }

    async fn labels(&self, endpoint: &MemoryEndpoint, n: usize) -> Vec<String> {
        self.commands(endpoint, n).await.iter().map(label).collect()
    }
}

#[tokio::test]
async fn a_daemon_command_is_answered_on_the_connection_it_came_on_and_not_on_a_later_one() {
    let h = Harness::new(live());
    let view = Arc::new(HeldView::default());
    let spawner = Arc::new(CountingSpawner::default());
    h.client.inbound.set(Arc::new(InboundReceiver::with_view(
        CommandTable::new(&[]),
        spawner.clone(),
        CATALOG_VERSION,
        view.clone(),
    )));
    let old = h.connected().await;

    let (asked, request) = command_request("no.such.command");
    old.push(text(&request));
    match h.command(&old).await {
        AgentCommand::CommandOutcome { reply } => {
            let reply = protocol_state::reply_from_wire(&reply).unwrap();
            assert_eq!(reply.request_id, asked);
            assert!(reply.outcome.is_err(), "{:?}", reply.outcome);
        }
        other => panic!("expected the outcome, got {other:?}"),
    }

    let (held, request) = command_request(HELD);
    old.push(text(&request));
    wait_for("the view took the held command", || {
        view.entered.load(Ordering::SeqCst) == 1
    })
    .await;
    let endpoint = h.reconnected(&old).await;
    view.release.notify_one();
    // Its task ends after the outcome was handed to the transport (`ReplySink` → `send_command_outcome`).
    wait_for("the held command's outcome handed over", || {
        spawner.finished.load(Ordering::SeqCst) == 2
    })
    .await;
    assert_eq!(view.answered.load(Ordering::SeqCst), 1);
    let m = marker(&h.client);
    let sent = h.commands(&endpoint, 1).await;
    assert_eq!(
        sent.iter().map(label).collect::<Vec<_>>(),
        [m],
        "the outcome of a request of the old connection is not written on the new one (held {held})"
    );
}

#[tokio::test]
async fn a_daemon_reply_or_request_too_broken_to_read_is_logged_and_dropped() {
    let mut b = Bench::new();
    let g = Generation(1);
    let token = b.add();
    let connected = bench_connected(&b, g);
    bench_route(&mut b, token, connected);
    // Each payload's parse error quotes a marker value — the log must not.
    const MARKER: &str = "MARKER_7Q";
    let (_, request) = command_request("x");
    let AgentEvent::CommandRequest { envelope } = request else {
        unreachable!()
    };
    let mut envelope: serde_json::Value = serde_json::from_str(envelope.get()).unwrap();
    envelope["proto_ver"] = MARKER.into();
    let mut reply = serde_json::to_value(BusReply::ok(
        engram_dashboard_command::RequestId::new(),
        serde_json::json!({}),
    ))
    .unwrap();
    reply["outcome"] = serde_json::json!({ MARKER: 1 });
    let raw = |value: &serde_json::Value| {
        serde_json::value::RawValue::from_string(value.to_string()).unwrap()
    };
    let quoted = [
        protocol_state::envelope_from_wire(&raw(&envelope)).map(|_| ()),
        protocol_state::reply_from_wire(&raw(&reply)).map(|_| ()),
    ];
    for error in quoted {
        let error = error.expect_err("a broken payload").to_string();
        assert!(
            error.contains(MARKER),
            "the parse error must quote the marker: {error}"
        );
    }

    let lines = Arc::new(Mutex::new(Vec::new()));
    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        for event in [
            AgentEvent::CommandReply { reply: raw(&reply) },
            AgentEvent::CommandRequest {
                envelope: raw(&envelope),
            },
        ] {
            let item = bench_message(&b, g, ShellIn::Event(event));
            bench_route(&mut b, token, item);
        }
    });
    let lines = lines.lock().unwrap();
    for event in ["CommandReply", "CommandRequest"] {
        let field = format!("event=\"{event}\" ");
        let warns = lines
            .iter()
            .filter(|line| line.starts_with("level=WARN ") && line.contains(&field))
            .count();
        assert_eq!(warns, 1, "{event}: {lines:?}");
    }
    assert!(
        !lines.iter().any(|line| line.starts_with("level=ERROR ")),
        "a broken envelope is not run (no table lookup): {lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains(MARKER)),
        "no daemon text in the log: {lines:?}"
    );
}

const REFUSAL: &str = "INVALID_ARGUMENT: a command name may be at most 128 bytes (got 129)";

#[tokio::test]
async fn every_connect_registers_once_and_a_refusal_shows_its_box_while_the_actor_stays_responsive()
{
    let h = Harness::new(live());
    let state = LayoutState::new();
    h.client.install_command_table(
        bus_table(&state, &h.client),
        CATALOG_VERSION,
        Arc::new(HeldView::default()),
    );
    let old = h.connected().await;
    let AgentCommand::RegisterCommands { request_id, .. } = h.command(&old).await else {
        panic!("the registration comes first");
    };

    // The registration reply is pending — actor round trips still complete (bounded: a stuck actor fails here).
    tokio::time::timeout(Duration::from_secs(10), h.current_handle())
        .await
        .expect("the actor answers while the registration reply is pending");
    let replay = tokio::time::timeout(
        Duration::from_secs(10),
        h.client.request_replay(AgentId::new_v4()),
    )
    .await
    .expect("the actor answers while the registration reply is pending");
    assert_eq!(replay, Err(REPLAY_UNSENT.to_owned()));

    old.push(text(&AgentEvent::Error {
        request_id: Some(request_id),
        message: REFUSAL.into(),
        launch_blocked: None,
        created_agent_id: None,
    }));
    wait_for("the refusal box", || !h.refusals.shown().is_empty()).await;
    assert_eq!(
        h.refusals.shown(),
        [(RefusalSite::Register, REFUSAL.to_owned())]
    );

    let endpoint = h.reconnected(&old).await;
    assert_eq!(label(&h.command(&endpoint).await), "register");
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "one registration per connect"
    );
}

// The order rule of the opened connection (module doc): the actor is held inside its `LinkUp` step — the test holds
// the usage lock that step takes — while the peer is already live; a round trip and a fire-and-forget sent then go out
// after the connection's on-open writes, not before and not failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_command_sent_as_soon_as_the_peer_is_live_goes_out_after_the_registration_and_the_usage_subscribe(
) {
    let h = Harness::new(live());
    let state = LayoutState::new();
    h.client.install_command_table(
        bus_table(&state, &h.client),
        CATALOG_VERSION,
        Arc::new(HeldView::default()),
    );
    let _ = relayout(h.client.usage_interest(), true, false);
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;

    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    let rid = RequestId::new();
    let request = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::ListAgents { request_id: rid })
                .await
        })
    };
    let fired = AgentId::new_v4();
    h.client
        .send_fire_and_forget(AgentCommand::Unsubscribe { agent_id: fired });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        endpoint.frames().is_empty(),
        "nothing goes out before the connection is opened"
    );
    assert!(
        !request.is_finished(),
        "the round trip waits, it does not fail"
    );
    drop(usage);

    let sent = h.labels(&endpoint, 4).await;
    assert_eq!(sent.len(), 4, "{sent:?}");
    assert_eq!(sent[..2], ["usage[Claude]", "register"], "{sent:?}");
    let mut callers = sent[2..].to_vec();
    callers.sort();
    assert_eq!(callers, ["list".to_owned(), format!("unsubscribe:{fired}")]);

    endpoint.push(text(&AgentEvent::Ack { request_id: rid }));
    assert!(matches!(
        joined("the round trip", request).await,
        Ok(AgentEvent::Ack { request_id }) if request_id == rid
    ));
    joined("connect", connect).await.expect("connected");
}

// ADR-0372: the user's UI language goes out on every connection the client opens and again on each change.
#[tokio::test]
async fn the_ui_language_goes_out_on_every_connection_and_on_change() {
    let h = Harness::new(live());
    h.client.set_ui_language("ko");
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "language:ko");
    h.client.set_ui_language("en");
    assert_eq!(label(&h.command(&endpoint).await), "language:en");

    let endpoint = h.reconnected(&endpoint).await;
    assert_eq!(
        label(&h.command(&endpoint).await),
        "language:en",
        "the last value goes to the new connection"
    );
}

// ADR-0394: what the daemon is told about the app goes out on change and again on every connection opened.
#[tokio::test]
async fn the_peer_want_goes_out_on_change_and_on_every_connection() {
    use crate::daemon_client::peer_watch::PeerWant;
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    h.client.link.set_peer_want(PeerWant {
        subscribed: true,
        agents: true,
    });
    assert_eq!(
        label(&h.command(&endpoint).await),
        "peer:true:true",
        "a change goes out on the open connection"
    );
    let endpoint = h.reconnected(&endpoint).await;
    assert_eq!(
        label(&h.command(&endpoint).await),
        "peer:true:true",
        "the last want goes to the new connection"
    );
}

// ADR-0468: the shell tells the daemon its UI is built when the build publishes `Built`, and again on every connection opened.
#[tokio::test]
async fn a_built_ui_subscribes_and_every_new_connection_hears_it_again() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    h.client.peer_ui_phase_changed(true);
    assert_eq!(
        label(&h.command(&endpoint).await),
        "peer:true:true",
        "the built UI goes out on the open connection"
    );
    let endpoint = h.reconnected(&endpoint).await;
    assert_eq!(
        label(&h.command(&endpoint).await),
        "peer:true:true",
        "a reconnect sends it again"
    );
}

// ADR-0394: the daemon's peer-state broadcast is relayed to the frontend once, as is.
#[tokio::test]
async fn a_peer_state_broadcast_is_relayed_once() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    endpoint.push(text(&AgentEvent::PeerStateUpdated {
        state: engram_dashboard_protocol::PeerState {
            state: "ready".into(),
            retrying: false,
            reason: None,
            id: Some("me".into()),
            addresses: vec![],
            network: None,
            name: None,
            endpoint: "off".into(),
            endpoint_error: None,
            endpoint_reason: None,
            pcs: vec![],
            knocks: vec![],
            phone_access: false,
            phones: Vec::new(),
            nearby: vec![],
            requests: vec![],
            actions: vec![],
        },
    }));
    wait_for("the peer notice", || h.events.seen().len() >= 2).await;
    assert_eq!(
        h.events.seen(),
        [
            "status:connected:none".to_owned(),
            "peers:ready:0".to_owned()
        ]
    );
}

fn peer_state(word: &str) -> engram_dashboard_protocol::PeerState {
    engram_dashboard_protocol::PeerState {
        state: word.into(),
        retrying: false,
        reason: None,
        id: None,
        addresses: vec![],
        network: None,
        name: None,
        endpoint: "off".into(),
        endpoint_error: None,
        endpoint_reason: None,
        pcs: vec![],
        knocks: vec![],
        phone_access: false,
        phones: Vec::new(),
        nearby: vec![],
        requests: vec![],
        actions: vec![],
    }
}

// ADR-0468: a page that starts listening late reads the last relayed copy; the connection's end clears it, so a reconnect serves nothing
//   until the new connection pushes.
#[tokio::test]
async fn the_last_relayed_peer_state_is_kept_and_a_dropped_connection_clears_it() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    assert_eq!(h.client.peer_state_cached(), None, "nothing relayed yet");
    endpoint.push(text(&AgentEvent::PeerStateUpdated {
        state: peer_state("ready"),
    }));
    wait_for("the peer notice", || h.events.seen().len() >= 2).await;
    assert_eq!(
        h.client.peer_state_cached().map(|s| s.state),
        Some("ready".to_owned())
    );
    let _endpoint = h.reconnected(&endpoint).await;
    assert_eq!(
        h.client.peer_state_cached(),
        None,
        "the dropped connection's copy went with it"
    );
}

fn peer_agents(id: &str) -> engram_dashboard_protocol::PeerAgents {
    engram_dashboard_protocol::PeerAgents {
        pcs: vec![engram_dashboard_protocol::PeerAgentsPc {
            id: id.into(),
            agents: vec![],
            omitted: 0,
        }],
    }
}

// ADR-0550: the other PCs' agent rows go the same way — relayed once as they came, kept for a page that listens late, cleared by the
//   connection's end (the next connection starts from a snapshot of its own).
#[tokio::test]
async fn the_agent_rows_are_relayed_once_kept_and_cleared_with_the_connection() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    assert_eq!(h.client.peer_agents_cached(), None, "nothing relayed yet");
    endpoint.push(text(&AgentEvent::PeerAgentsUpdated {
        agents: peer_agents("office"),
    }));
    wait_for("the rows notice", || h.events.seen().len() >= 2).await;
    assert_eq!(
        h.events.seen(),
        [
            "status:connected:none".to_owned(),
            "peer-agents:office".to_owned()
        ]
    );
    assert_eq!(h.client.peer_agents_cached(), Some(peer_agents("office")));
    let _endpoint = h.reconnected(&endpoint).await;
    assert_eq!(h.client.peer_agents_cached(), None);
}

/// Reads the cache at the moment the peer state or the agent rows are emitted.
struct CacheAtEmit {
    cache: Arc<crate::daemon_client::peer_cache::PeerStateCache>,
    seen: std::sync::Mutex<Vec<Option<String>>>,
}

impl crate::daemon_client::events::DaemonEvents for CacheAtEmit {
    fn connection_status(&self, _: &crate::daemon_client::ConnectionStatus) {}
    fn daemon_replaced(&self) {}
    fn agent_list_updated(&self, _: &[engram_dashboard_protocol::AgentInfo]) {}
    fn status_changed(
        &self,
        _: &engram_dashboard_protocol::AgentId,
        _: &engram_dashboard_protocol::AgentStatus,
        _: u32,
    ) {
    }
    fn restore_result(&self, _: &engram_dashboard_protocol::RestoreReport) {}
    fn output_lost(&self, _: &engram_dashboard_protocol::AgentId) {}
    fn profile_list_updated(&self, _: &[engram_dashboard_protocol::AgentProfile]) {}
    fn library_changed(&self) {}
    fn harnesses_changed(&self, _: u64) {}
    fn runtime_changed(&self, _: &engram_dashboard_protocol::RuntimeSnapshot, _: u64) {}
    fn usage_limits_updated(
        &self,
        _: &engram_dashboard_protocol::UsageLimitSnapshot,
        _: &[String],
        _: u64,
    ) {
    }
    fn peer_state_updated(&self, _: &engram_dashboard_protocol::PeerState) {
        let now = self.cache.current().map(|s| s.state);
        self.seen.lock().unwrap().push(now);
    }
    fn peer_agents_updated(&self, _: &engram_dashboard_protocol::PeerAgents) {
        let now = self.cache.current_agents().map(|a| a.pcs[0].id.clone());
        self.seen.lock().unwrap().push(now);
    }
    fn terminal_list_updated(&self, _: &crate::terminals::TerminalListView) {}
}

// ADR-0468: a peer state from a connection that is not the open one is neither emitted nor cached — the cache never misses a copy a
//   page saw; other broadcasts of it still go out.
#[test]
fn a_peer_state_from_a_connection_that_is_not_the_open_one_is_not_relayed() {
    use engram_dashboard_transport::Generation;
    let cache = Arc::new(crate::daemon_client::peer_cache::PeerStateCache::default());
    let probe = CacheAtEmit {
        cache: cache.clone(),
        seen: std::sync::Mutex::new(Vec::new()),
    };
    let names = RecordingEvents::default();
    for open in [None, Some(Generation(4))] {
        for event in [
            AgentEvent::PeerStateUpdated {
                state: peer_state("tail"),
            },
            AgentEvent::PeerAgentsUpdated {
                agents: peer_agents("tail"),
            },
        ] {
            crate::daemon_client::connection::relay_broadcast(
                &cache,
                open,
                &probe,
                &names,
                Generation(3),
                &event,
            );
        }
    }
    assert!(probe.seen.lock().unwrap().is_empty(), "not emitted");
    assert_eq!(cache.current(), None, "not cached");
    assert_eq!(cache.current_agents(), None, "not cached");
}

// ADR-0468: the cache is written before the emit on the one relay path — a page's read is never older than an event it saw.
#[test]
fn a_relayed_peer_state_is_cached_before_it_is_emitted() {
    use engram_dashboard_transport::Generation;
    let cache = Arc::new(crate::daemon_client::peer_cache::PeerStateCache::default());
    let probe = CacheAtEmit {
        cache: cache.clone(),
        seen: std::sync::Mutex::new(Vec::new()),
    };
    let names = RecordingEvents::default();
    let open = Some(Generation(3));
    for word in ["a", "b"] {
        crate::daemon_client::connection::relay_broadcast(
            &cache,
            open,
            &probe,
            &names,
            Generation(3),
            &AgentEvent::PeerStateUpdated {
                state: peer_state(word),
            },
        );
    }
    crate::daemon_client::connection::relay_broadcast(
        &cache,
        open,
        &probe,
        &names,
        Generation(3),
        &AgentEvent::PeerAgentsUpdated {
            agents: peer_agents("office"),
        },
    );
    assert_eq!(
        *probe.seen.lock().unwrap(),
        [
            Some("a".to_owned()),
            Some("b".to_owned()),
            Some("office".to_owned())
        ]
    );
}

// TRD §6-2
#[tokio::test]
async fn a_usage_broadcast_notifies_once_with_labels_and_socket_epoch() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");
    let socket = usage_socket(&h.client);
    assert_ne!(socket, 0);

    endpoint.push(text(&usage_update(
        AgentBackendKind::Claude,
        7,
        &[AgentBackendKind::Claude],
    )));
    wait_for("the usage notice", || h.events.seen().len() >= 2).await;
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "the same set — no resend"
    );
    assert_eq!(
        h.events.seen(),
        [
            "status:connected:none".to_owned(),
            format!("usage:Claude:7:{MAIN_WINDOW_LABEL}:{socket}"),
        ]
    );
}

// TRD §6-2
#[tokio::test]
async fn a_mismatched_broadcast_writes_the_interest_back_on_its_socket() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, true);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude,Codex]");
    let socket = usage_socket(&h.client);

    endpoint.push(text(&usage_update(
        AgentBackendKind::Claude,
        1,
        &[AgentBackendKind::Claude],
    )));
    wait_for("the usage notice", || h.events.seen().len() >= 2).await;
    let m = marker(&h.client);
    assert_eq!(
        h.labels(&endpoint, 2).await,
        ["usage[Claude,Codex]".to_owned(), m],
        "the daemon lacks Codex — the wanted set goes back"
    );
    assert_eq!(
        h.events.seen(),
        [
            "status:connected:none".to_owned(),
            format!("usage:Claude:1:{MAIN_WINDOW_LABEL}:{socket}"),
        ]
    );
}

// Nudges carry no set, so whatever order they are taken in, the last subscribe is the last interest (TRD §6-2).
#[tokio::test]
async fn nudges_carry_no_set_so_the_last_subscribe_is_the_last_interest() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");

    assert_eq!(
        relayout(h.client.usage_interest(), true, true),
        InterestAction::Nudge
    );
    assert_eq!(
        relayout(h.client.usage_interest(), false, true),
        InterestAction::Nudge
    );
    h.client.nudge_usage_interest();
    h.client.nudge_usage_interest();
    let m = marker(&h.client);
    assert_eq!(
        h.labels(&endpoint, 2).await,
        ["usage[Codex]".to_owned(), m],
        "the second nudge sends nothing"
    );
}

// The order against queued commands is pinned by `a_command_sent_as_soon_as_the_peer_is_live_…` (TRD §6-2).
#[tokio::test]
async fn a_lost_connection_clears_the_usage_cache_and_the_next_one_gets_the_current_interest_first()
{
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let old = h.connected().await;
    assert_eq!(label(&h.command(&old).await), "usage[Claude]");
    old.push(text(&usage_update(
        AgentBackendKind::Claude,
        1,
        &[AgentBackendKind::Claude],
    )));
    wait_for("the usage notice", || h.events.seen().len() >= 2).await;
    let cached = || {
        let pulled = h
            .client
            .usage_interest()
            .lock()
            .snapshot_for_webview(Instant::now());
        (pulled.socket_epoch, pulled.snapshots.len())
    };
    assert_eq!(cached().1, 1, "cached before the loss");

    old.close();
    wait_for("Reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;
    assert_eq!(
        cached(),
        (0, 0),
        "the loss empties the cache and the socket"
    );
    assert_eq!(
        relayout(h.client.usage_interest(), true, true),
        InterestAction::Nudge
    );
    h.client.nudge_usage_interest(); // no connection open — nothing to write

    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    assert_eq!(
        label(&h.command(&endpoint).await),
        "usage[Claude,Codex]",
        "the new connection's first frame is the interest of now"
    );
    h.client.nudge_usage_interest();
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "what the new connection got is what it was sent — the nudge has nothing to add"
    );
}

// TRD §6-2
#[tokio::test]
async fn a_refresh_writes_the_interest_before_the_refresh_frame() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");

    let request_id = RequestId::new();
    let refresh = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::RefreshUsageLimits {
                    vendor: AgentBackendKind::Claude,
                    request_id,
                })
                .await
        })
    };
    assert_eq!(
        h.labels(&endpoint, 2).await,
        ["usage[Claude]", "refresh:Claude"],
        "the interest ahead of the refresh — even when it is the same set"
    );
    endpoint.push(text(&AgentEvent::Ack { request_id }));
    assert!(matches!(
        joined("the refresh", refresh).await,
        Ok(AgentEvent::Ack { request_id: got }) if got == request_id
    ));
}

// The usage state sees the new socket when `Connected` is announced — first connect and reconnect (TRD §6-2).
#[tokio::test]
async fn connected_is_announced_after_the_usage_state_sees_the_new_socket() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let at_connected = Arc::new(Mutex::new(Vec::new()));
    for _ in 0..2 {
        let usage = h.client.usage_interest().clone();
        let at_connected = at_connected.clone();
        h.events.then_on_connected(move || {
            let epoch = usage
                .lock()
                .snapshot_for_webview(Instant::now())
                .socket_epoch;
            at_connected.lock().unwrap().push(epoch);
        });
    }
    let old = h.connected().await;
    assert_eq!(label(&h.command(&old).await), "usage[Claude]");
    let first = usage_socket(&h.client);

    let endpoint = h.reconnected(&old).await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");
    let second = usage_socket(&h.client);
    assert_ne!(first, second);
    assert_eq!(*at_connected.lock().unwrap(), [first, second]);
}

// A command the daemon delivers runs through the table, its usage nudge writes the subscribe, and a shrink goes out only after the shrink delay — the deferred nudge reaches this driver (TRD §6-2).
#[tokio::test]
async fn a_usage_slot_placed_over_the_bus_subscribes_and_a_bus_toggle_off_shrinks_later() {
    let h = Harness::new(live());
    let state = LayoutState::new();
    h.client.install_command_table(
        bus_table(&state, &h.client),
        CATALOG_VERSION,
        Arc::new(HeldView::default()),
    );
    let endpoint = h.connected().await;
    assert_eq!(
        label(&h.command(&endpoint).await),
        "register",
        "no usage slot — no subscribe"
    );

    let (view, slot) = active_slot(&state, MAIN_WINDOW_LABEL);
    let slot_args = |extra: serde_json::Value| {
        let mut args = serde_json::json!({
            "view_id": view.to_string(),
            "slot_id": slot.to_string(),
            "content": "Usage",
        });
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        args
    };
    endpoint.push(text(&bus_request(
        "layout.setSlotContent",
        slot_args(serde_json::json!({})),
    )));
    // The outcome and the nudge reach the wire on different paths — their order is no contract.
    let mut placed = h.labels(&endpoint, 2).await;
    placed.sort();
    assert_eq!(placed, ["outcome:ok", "usage[Claude,Codex]"]);

    let asked = Instant::now();
    endpoint.push(text(&bus_request(
        "layout.setSlotContent",
        slot_args(serde_json::json!({ "show_codex": false })),
    )));
    assert_eq!(
        label(&h.command(&endpoint).await),
        "outcome:ok",
        "a shrink does not go out at once"
    );
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");
    // The timer does not wake before its deadline — the slack below is millisecond rounding only.
    assert!(
        asked.elapsed() >= USAGE_INTEREST_SHRINK_DELAY - Duration::from_millis(20),
        "the shrink went out before the delay: {:?}",
        asked.elapsed()
    );
}

// The skip rule of a connection being dropped (`apply`'s `ToDriver` arm): a daemon command request and a usage snapshot
// of it are not handled; the same items on the next connection are.
#[tokio::test]
async fn a_daemon_command_request_or_usage_snapshot_on_a_connection_being_dropped_is_not_handled() {
    let mut b = Bench::new();
    let agent = AgentId::new_v4();
    let _ = relayout(&b.driver.usage, true, false);
    let g = Generation(1);
    let token = b.add();
    let connected = bench_connected(&b, g);
    bench_route(&mut b, token, connected);
    // A drop the actor decides — the replay Subscribe cannot be written (the bench peer is not live).
    b.driver.router.set_visible_agents_for_test(&[agent]);
    assert_eq!(
        b.driver.request_replay(agent),
        Err(REPLAY_UNSENT.to_owned())
    );
    assert_eq!(b.driver.dropping, Some(g));

    // With no command table installed, handling a request logs an error and answers it (`accept_inbound`).
    let route_both = |b: &mut Bench, generation: Generation| {
        let lines = Arc::new(Mutex::new(Vec::new()));
        crate::daemon_client::link::test_log::capture(lines.clone(), || {
            let (_, request) = command_request("no.such.command");
            let snapshot = usage_update(AgentBackendKind::Claude, 1, &[AgentBackendKind::Claude]);
            for event in [request, snapshot] {
                let item = bench_message(b, generation, ShellIn::Event(event));
                bench_route(b, token, item);
            }
        });
        let lines = lines.lock().unwrap().clone();
        lines
    };
    let lines = route_both(&mut b, g);
    assert!(
        !lines.iter().any(|line| line.starts_with("level=ERROR ")),
        "the request was not run: {lines:?}"
    );
    let skipped = lines
        .iter()
        .filter(|line| line.starts_with("level=DEBUG ") && line.contains("what=\"event\" "))
        .count();
    assert_eq!(skipped, 2, "{lines:?}");
    assert!(
        !b.events
            .seen()
            .iter()
            .any(|line| line.starts_with("usage:")),
        "{:?}",
        b.events.seen()
    );

    let lost = Incoming::Event(TransportEvent::Disconnected {
        peer: b.key().peer_id().clone(),
        generation: g,
        cause: DisconnectCause::WriteFailed,
    });
    bench_route(&mut b, token, lost);
    let next = Generation(2);
    let connected = bench_connected(&b, next);
    bench_route(&mut b, token, connected);
    let lines = route_both(&mut b, next);
    assert!(
        lines.iter().any(|line| line.starts_with("level=ERROR ")),
        "the next connection's request is run: {lines:?}"
    );
    assert!(
        b.events
            .seen()
            .iter()
            .any(|line| line.starts_with("usage:Claude:1:")),
        "{:?}",
        b.events.seen()
    );
}

/// Runs inbound command tasks and counts the ones that ran to their end — the outcome was handed over by then.
#[derive(Default)]
struct CountingSpawner {
    finished: Arc<AtomicUsize>,
}

impl TaskSpawner for CountingSpawner {
    fn spawn(&self, task: BoxedTask) {
        let finished = self.finished.clone();
        tokio::spawn(async move {
            task.await;
            finished.fetch_add(1, Ordering::SeqCst);
        });
    }
}

fn published(link: &LinkClient) -> Option<Opened> {
    lock_gate(&link.gate).opened
}

/// The generations of the fire-and-forgets pending in the gate, in order.
fn pending(gate: &Mutex<Gate>) -> Vec<Generation> {
    lock_gate(gate)
        .pending
        .iter()
        .map(|(generation, _)| *generation)
        .collect()
}

fn unsubscribe(agent_id: AgentId) -> AgentCommand {
    AgentCommand::Unsubscribe { agent_id }
}

fn list() -> AgentCommand {
    AgentCommand::ListAgents {
        request_id: RequestId::new(),
    }
}

impl Harness {
    async fn labels_until(&self, endpoint: &MemoryEndpoint, last: &str) -> Vec<String> {
        let mut got = Vec::new();
        while !got.iter().any(|label| label == last) {
            got.extend(self.labels(endpoint, 1).await);
        }
        got
    }
}

// A round trip waiting for its connection to open fails as unsent when that connection is lost meanwhile, and nothing
// of it goes out on the next connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_waiting_command_fails_as_unsent_when_its_connection_is_lost() {
    let h = Harness::new(live());
    let connect = h.connect();
    let (old, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    old.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    let request = {
        let client = h.client.clone();
        tokio::spawn(async move { client.send_command(list()).await })
    };
    // Lets the call reach its wait — it is not opened while the actor is held.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!request.is_finished());
    old.close();
    let ended = joined("the waiting command", request).await;
    assert!(
        matches!(&ended, Err(text) if text == UNSENT_ON_DISCONNECT),
        "{ended:?}"
    );
    drop(usage);
    joined("connect", connect).await.expect("connected");

    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("the next connection opened", || {
        published(h.link()).is_some_and(|opened| opened.generation > Generation(1))
    })
    .await;
    let m = marker(&h.client);
    assert_eq!(h.labels(&endpoint, 1).await, [m]);
}

// A round trip waiting for its connection to open is bound to it (ADR-0195): polled again only once the next connection is open and published, it fails as unsent, does not take that connection and writes nothing there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_waiting_command_woken_only_after_the_next_connection_opened_fails_and_writes_nothing_there(
) {
    let h = Harness::new(live());
    let connect = h.connect();
    let (old, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    old.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    let mut call = Box::pin(h.link().send_command(list()));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        call.as_mut().poll(&mut cx).is_pending(),
        "waits for its connection to open"
    );

    old.close();
    drop(usage);
    joined("connect", connect).await.expect("connected");
    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("the next connection opened", || {
        published(h.link()).is_some_and(|opened| opened.generation > Generation(1))
    })
    .await;

    match call.as_mut().poll(&mut cx) {
        Poll::Ready(Err(CommandFailure::Local(text))) => assert_eq!(text, UNSENT_ON_DISCONNECT),
        other => panic!("expected the unsent failure, got {other:?}"),
    }
    let m = marker(&h.client);
    assert_eq!(h.labels(&endpoint, 1).await, [m]);
}

// ADR-0525 decision 2: a round trip bound to a generation carries that one value through its wait for the open — when that
//   connection ends and the next opens, the call is refused as a changed link and writes nothing there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_bound_round_trip_waiting_for_its_open_is_refused_when_the_next_connection_opens() {
    let h = Harness::new(live());
    let connect = h.connect();
    let (old, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    old.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    let live = h
        .link()
        .registry
        .get(h.link().key.peer_id())
        .expect("the peer")
        .generation();
    let mut call = Box::pin(h.link().send_command_on(list(), Some(live.0)));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        call.as_mut().poll(&mut cx).is_pending(),
        "waits for its connection to open"
    );

    old.close();
    drop(usage);
    joined("connect", connect).await.expect("connected");
    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("the next connection opened", || {
        published(h.link()).is_some_and(|opened| opened.generation > live)
    })
    .await;

    assert!(matches!(
        call.as_mut().poll(&mut cx),
        Poll::Ready(Err(PinnedFailure::LinkChanged))
    ));
    let m = marker(&h.client);
    assert_eq!(h.labels(&endpoint, 1).await, [m]);
}

// The gate's pending list is bounded at the caller, as the old command channel was; on `LinkUp` the pending ones go
// out in the order sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn fire_and_forgets_pending_for_a_connection_not_opened_yet_are_bounded_at_the_caller() {
    let h = Harness::new(live());
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    let fired: Vec<AgentId> = (0..=QUEUED_FIRES_MAX).map(|_| AgentId::new_v4()).collect();
    for agent_id in &fired {
        h.client.send_fire_and_forget(unsubscribe(*agent_id));
    }
    assert_eq!(
        pending(&h.link().gate).len(),
        QUEUED_FIRES_MAX,
        "the one past the bound is dropped at the caller"
    );
    drop(usage);
    joined("connect", connect).await.expect("connected");

    let m = marker(&h.client);
    let sent = h.labels_until(&endpoint, &m).await;
    let expected: Vec<String> = fired[..QUEUED_FIRES_MAX]
        .iter()
        .map(|agent| format!("unsubscribe:{agent}"))
        .chain([m])
        .collect();
    assert_eq!(sent, expected, "in the order sent, the dropped one missing");
    assert!(pending(&h.link().gate).is_empty());
}

// One caller's fire-and-forget sent while its connection is not opened yet, then a round trip once it is — written in that order (the actor writes the pending list before setting the connection opened, under the gate).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_fire_and_forget_sent_before_the_open_goes_out_ahead_of_the_same_callers_round_trip_after_it(
) {
    let h = Harness::new(live());
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    let fired = AgentId::new_v4();
    h.client.send_fire_and_forget(unsubscribe(fired));
    assert_eq!(pending(&h.link().gate).len(), 1);
    drop(usage);
    joined("connect", connect).await.expect("connected");
    wait_for("opened", || published(h.link()).is_some()).await;

    let rid = RequestId::new();
    let request = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::ListAgents { request_id: rid })
                .await
        })
    };
    assert_eq!(
        h.labels(&endpoint, 2).await,
        [format!("unsubscribe:{fired}"), "list".to_owned()]
    );
    endpoint.push(text(&AgentEvent::Ack { request_id: rid }));
    assert!(joined("the round trip", request).await.is_ok());
}

// A fire-and-forget left pending for a connection that was lost (a caller saw it live just before) holds nothing back — the next connection opens and a round trip on it completes.
#[tokio::test]
async fn a_pending_fire_and_forget_of_a_lost_connection_does_not_hold_back_the_next_one() {
    let h = Harness::new(live());
    let old = h.connected().await;
    wait_for("opened", || published(h.link()).is_some()).await;
    let first = published(h.link()).unwrap().generation;
    old.close();
    wait_for("Reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;
    assert_eq!(published(h.link()), None);
    let stale = AgentId::new_v4();
    lock_gate(&h.link().gate)
        .pending
        .push_back((first, unsubscribe(stale)));

    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    let rid = RequestId::new();
    let request = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::ListAgents { request_id: rid })
                .await
        })
    };
    assert_eq!(
        h.labels(&endpoint, 1).await,
        ["list"],
        "the stale one is not written"
    );
    endpoint.push(text(&AgentEvent::Ack { request_id: rid }));
    assert!(joined("the round trip", request).await.is_ok());
    assert!(pending(&h.link().gate).is_empty());
}

// ADR-0525 decision 2: a round trip bound to a connection is refused, with nothing written, once another connection is the
//   live one; the opened generation tells the two apart even when the status watch shows no gap.
#[tokio::test]
async fn a_round_trip_bound_to_a_replaced_connection_is_refused_before_anything_is_written() {
    let h = Harness::new(live());
    let old = h.connected().await;
    wait_for("opened", || published(h.link()).is_some()).await;
    let first = h.client.opened_generation().expect("opened");
    let rid = RequestId::new();
    let bound = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command_on(AgentCommand::ListAgents { request_id: rid }, None)
                .await
        })
    };
    assert_eq!(h.labels(&old, 1).await, ["list"]);
    old.push(text(&AgentEvent::Ack { request_id: rid }));
    let (on, _) = joined("the bound round trip", bound)
        .await
        .expect("answered");
    assert_eq!(on, first, "it answers the connection it went out on");

    old.close();
    wait_for("Reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;
    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("opened again", || published(h.link()).is_some()).await;
    let second = h.client.opened_generation().expect("opened");
    assert_ne!(second, first);

    let refused = h
        .client
        .send_command_on(
            AgentCommand::ListAgents {
                request_id: RequestId::new(),
            },
            Some(first),
        )
        .await;
    assert!(matches!(refused, Err(PinnedFailure::LinkChanged)));
    let rid = RequestId::new();
    let current = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command_on(AgentCommand::ListAgents { request_id: rid }, Some(second))
                .await
        })
    };
    assert_eq!(
        h.labels(&endpoint, 1).await,
        ["list"],
        "only the call bound to the live connection went out"
    );
    endpoint.push(text(&AgentEvent::Ack { request_id: rid }));
    assert!(joined("the round trip on the live connection", current)
        .await
        .is_ok());
}

// On an opened connection one caller's fire-and-forget and round trip go out in the order made.
#[tokio::test]
async fn a_fire_and_forget_then_a_round_trip_go_out_in_that_order_on_an_opened_connection() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    wait_for("opened", || published(h.link()).is_some()).await;
    let rid = RequestId::new();
    let fired = AgentId::new_v4();
    let client = h.client.clone();
    let caller = tokio::spawn(async move {
        client.send_fire_and_forget(AgentCommand::Unsubscribe { agent_id: fired });
        client
            .send_command(AgentCommand::ListAgents { request_id: rid })
            .await
    });
    assert_eq!(
        h.labels(&endpoint, 2).await,
        [format!("unsubscribe:{fired}"), "list".to_owned()]
    );
    endpoint.push(text(&AgentEvent::Ack { request_id: rid }));
    assert!(joined("the round trip", caller).await.is_ok());
}

// `close()` followed at once by a write fails it.
#[tokio::test]
async fn a_command_right_after_a_close_fails_at_once_and_nothing_goes_out() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    wait_for("opened", || published(h.link()).is_some()).await;

    h.client.close();
    // No await before both calls decide: on this single-thread runtime the actor has not taken the close yet, so the
    //   peer is still live and published — only the close epoch tells them apart.
    let lines = Arc::new(Mutex::new(Vec::new()));
    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        h.client
            .send_fire_and_forget(unsubscribe(AgentId::new_v4()))
    });
    assert!(
        lines
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.starts_with("level=DEBUG ") && line.contains("why=\"closed\" ")),
        "dropped at the caller as closed: {:?}",
        lines.lock().unwrap()
    );
    assert!(matches!(
        h.client.send_command(list()).await,
        Err(text) if text == NOT_CONNECTED
    ));
    wait_for("Down", || h.client.state() == ConnectionState::Down).await;
    assert_eq!(endpoint.frames(), Vec::<Frame>::new());
}

// A fire-and-forget sent after `close()` while the connection is live but not opened yet is dropped at the caller — it does not wait in the pending list to be written on the closing link.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_fire_and_forget_after_a_close_while_the_connection_is_not_opened_yet_is_dropped() {
    let h = Harness::new(live());
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    assert_eq!(published(h.link()), None, "not opened — the actor is held");

    h.client.close();
    let fired = AgentId::new_v4();
    let lines = Arc::new(Mutex::new(Vec::new()));
    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        h.client.send_fire_and_forget(unsubscribe(fired))
    });
    assert!(
        lines
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.starts_with("level=DEBUG ") && line.contains("why=\"closed\" ")),
        "dropped at the caller as closed: {:?}",
        lines.lock().unwrap()
    );
    assert!(pending(&h.link().gate).is_empty());
    drop(usage);
    // The connect may resolve either way — its handle was closed right after it connected.
    let _ = joined("connect", connect).await;
    wait_for("Down", || h.client.state() == ConnectionState::Down).await;
    assert_eq!(
        endpoint.frames(),
        Vec::<Frame>::new(),
        "nothing reached the closing link"
    );
}

// A daemon command request in the tail of a link the user closed is not run.
#[tokio::test]
async fn a_daemon_command_request_of_a_closed_links_tail_is_not_run() {
    let mut b = Bench::new();
    let g = Generation(1);
    let token = b.add();
    let connected = bench_connected(&b, g);
    bench_route(&mut b, token, connected);
    // With no command table installed, running a request logs an error and answers it (`accept_inbound`).
    let route_request = |b: &mut Bench| {
        let lines = Arc::new(Mutex::new(Vec::new()));
        crate::daemon_client::link::test_log::capture(lines.clone(), || {
            let (_, request) = command_request("no.such.command");
            let item = bench_message(b, g, ShellIn::Event(request));
            bench_route(b, token, item);
        });
        let errors = lines
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with("level=ERROR "))
            .count();
        errors
    };
    assert_eq!(route_request(&mut b), 1, "run while the link is the user's");
    b.driver.close();
    assert_eq!(route_request(&mut b), 0, "not run after the close");
}

// A round trip whose connection does not open within the request timeout gives up with its text and a warn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_command_whose_connection_does_not_open_in_time_gives_up_with_a_warn() {
    let h = Harness::new(live());
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;
    let after = link_policy().request_timeout;
    // The link stays live over the advance: the keepalive ping it passes only writes, and the idle limit is beyond it.
    assert!(after + Duration::from_secs(1) < link_policy().idle_timeout);

    let mut call = Box::pin(h.link().send_command(list()));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        call.as_mut().poll(&mut cx).is_pending(),
        "waits for the open"
    );
    h.clock.advance(after + Duration::from_secs(1));
    let lines = Arc::new(Mutex::new(Vec::new()));
    let polled = crate::daemon_client::link::test_log::capture(lines.clone(), || {
        call.as_mut().poll(&mut cx)
    });
    match polled {
        Poll::Ready(Err(CommandFailure::Local(text))) => assert_eq!(
            text,
            format!(
                "{SEND_FAILED_PREFIX}: the daemon connection did not finish opening within {}s",
                after.as_secs()
            )
        ),
        other => panic!("expected the timeout, got {other:?}"),
    }
    let lines = lines.lock().unwrap().clone();
    let field = format!("after_secs={} ", after.as_secs());
    assert!(
        lines.iter().any(|line| line.starts_with("level=WARN ")
            && line.contains(&field)
            && line.contains("generation=")),
        "{lines:?}"
    );
    drop(usage);
    joined("connect", connect).await.expect("connected");
}

// A stop's conditions reach the daemon and its answer reaches the page as sent — the page asks the person by it.
// ADR-0576
#[tokio::test]
async fn a_frontend_kill_with_a_condition_and_what_it_left_running_pass_as_sent() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let client = h.client.clone();
    let (agent, request) = (AgentId::new_v4(), RequestId::new());
    let cmd = serde_json::json!({ "Kill": { "agent_id": agent, "request_id": request, "unless_working": true, "epoch": 7 } });
    let forward =
        tokio::spawn(
            async move { crate::commands::agent::forward_to_daemon(&client, cmd, None).await },
        );
    assert!(matches!(
        h.command(&endpoint).await,
        AgentCommand::Kill { agent_id, request_id, unless_working: true, epoch: Some(7) }
            if agent_id == agent && request_id == request
    ));
    endpoint.push(text(&AgentEvent::KillHeld {
        request_id: request,
        agent_id: agent,
        reason: engram_dashboard_protocol::KillHeldReason::Working,
        epoch: 7,
    }));
    assert_eq!(
        joined("the forward", forward).await,
        Ok(Some(serde_json::json!({
            "KillHeld": { "request_id": request, "agent_id": agent, "reason": "working", "epoch": 7 }
        })))
    );
}

// The frontend command path has no timeout of its own — the policy's request timeout ends a reply that never comes,
// with the text that path always gave (golden = its former 30 s wrapper's text).
#[tokio::test]
async fn a_frontend_command_whose_reply_never_comes_fails_after_30_s_with_the_reply_timeout_text() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let client = h.client.clone();
    let cmd = serde_json::to_value(list()).unwrap();
    let forward =
        tokio::spawn(
            async move { crate::commands::agent::forward_to_daemon(&client, cmd, None).await },
        );
    assert!(matches!(
        h.command(&endpoint).await,
        AgentCommand::ListAgents { .. }
    ));

    h.clock.advance(Duration::from_secs(29));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!forward.is_finished(), "not before 30 s");
    assert_eq!(h.peer_state(), Some(PeerState::Live), "the link stays up");
    h.clock.advance(Duration::from_secs(2));
    assert_eq!(
        joined("the forward", forward).await,
        Err(
            "daemon reply timeout — the connection is alive but the daemon sent no reply (over 30s)"
                .to_owned()
        )
    );
}

// The actor's rules for the gate's pending list on `LinkUp`: that connection's are written (before it is set opened —
// same lock), older ones dropped, newer ones kept; a close clears the list.
#[tokio::test]
async fn pending_fire_and_forgets_follow_their_connection() {
    let mut b = Bench::new();
    let token = b.add();
    let (g1, g2, g3) = (Generation(1), Generation(2), Generation(3));
    for generation in [g1, g2, g3] {
        lock_gate(&b.driver.gate)
            .pending
            .push_back((generation, unsubscribe(AgentId::new_v4())));
    }
    let lines = Arc::new(Mutex::new(Vec::new()));
    let connected = bench_connected(&b, g2);
    crate::daemon_client::link::test_log::capture(lines.clone(), || {
        bench_route(&mut b, token, connected)
    });
    let lines = lines.lock().unwrap().clone();
    // The bench peer is not live, so the write is refused — and logged with its generation.
    let refused = format!("error={UNSENT_ON_DISCONNECT} ");
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("level=DEBUG ")
                && line.contains("generation=2 ")
                && line.contains(&refused))
            .count(),
        1,
        "g2's one was written: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("level=DEBUG ") && line.contains("dropped=1 ")),
        "g1's one was dropped: {lines:?}"
    );
    assert_eq!(pending(&b.driver.gate), [g3], "a newer one is kept");
    assert_eq!(
        lock_gate(&b.driver.gate).opened,
        Some(Opened {
            generation: g2,
            closes: 0
        })
    );

    b.driver.close();
    assert!(pending(&b.driver.gate).is_empty());
    assert_eq!(lock_gate(&b.driver.gate).opened, None);
}

// A registration whose link drops before the reply is a local failure — a warn, no box (ADR-0281; TRD §6-2); the next connection's refusal shows one.
#[tokio::test]
async fn a_drop_before_the_registration_reply_shows_no_box() {
    let h = Harness::new(live());
    let state = LayoutState::new();
    h.client.install_command_table(
        bus_table(&state, &h.client),
        CATALOG_VERSION,
        Arc::new(HeldView::default()),
    );
    let old = h.connected().await;
    assert_eq!(label(&h.command(&old).await), "register");

    let endpoint = h.reconnected(&old).await;
    let AgentCommand::RegisterCommands { request_id, .. } = h.command(&endpoint).await else {
        panic!("the next connection registers");
    };
    endpoint.push(text(&AgentEvent::Error {
        request_id: Some(request_id),
        message: REFUSAL.into(),
        launch_blocked: None,
        created_agent_id: None,
    }));
    wait_for("the refusal box", || !h.refusals.shown().is_empty()).await;
    assert_eq!(
        h.refusals.shown(),
        [(RefusalSite::Register, REFUSAL.to_owned())],
        "the dropped registration showed a box"
    );
}

// With no interest ⟳ still writes an empty subscribe ahead of the refresh (TRD §6-2).
#[tokio::test]
async fn a_refresh_with_no_interest_writes_an_empty_subscribe_first() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let request_id = RequestId::new();
    let refresh = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::RefreshUsageLimits {
                    vendor: AgentBackendKind::Claude,
                    request_id,
                })
                .await
        })
    };
    assert_eq!(h.labels(&endpoint, 2).await, ["usage[]", "refresh:Claude"]);
    endpoint.push(text(&AgentEvent::Ack { request_id }));
    assert!(joined("the refresh", refresh).await.is_ok());
}

// ── The production assembly on a real socket ─────────────────────────────────────────────────────────────────────

async fn within<F: std::future::Future>(what: &str, wait: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap_or_else(|_| panic!("not within 10 s: {what}"))
}

/// Writes what a daemon publishes into `dir`, in its order — this account's token file, then the endpoint record (ADR-0395); this test
///   process's pid stands for a live daemon, and its listener (this process too) passes the real account check.
fn write_daemon_record(dir: &std::path::Path, port: u16, token: &str) {
    let layout = crate::data_layout::DataLayout::new(dir);
    let path = layout.daemon_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let account = engram_dashboard_platform::account::current_account_id().expect("account");
    std::fs::write(layout.token_file(&account), token).unwrap();
    let record = engram_dashboard_protocol::DaemonInfo {
        pid: std::process::id(),
        host: "127.0.0.1".into(),
        port,
        protocol_version: PROTOCOL_VERSION,
        start_time: 0,
        owner_account: account,
    };
    std::fs::write(path, record.to_json_pretty().unwrap()).unwrap();
}

type DaemonSocket = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

/// Plays the daemon's side of one handshake: takes the next connection, reads the Auth text, answers `Hello`.
async fn accept_daemon(listener: &tokio::net::TcpListener) -> (String, DaemonSocket) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (stream, _) = listener.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
    let auth = match ws.next().await {
        Some(Ok(Message::Text(auth))) => auth.to_string(),
        other => panic!("the first frame must be the Auth text, got {other:?}"),
    };
    let hello = serde_json::to_string(&AgentEvent::Hello {
        protocol_version: PROTOCOL_VERSION,
        daemon_version: "0.0.0".into(),
        capabilities: None,
    })
    .unwrap();
    ws.send(Message::Text(hello.into())).await.unwrap();
    (auth, ws)
}

/// Answers the next `ListAgents` with an empty list — the commands the shell writes on open come first and are
/// skipped.
async fn answer_list(ws: &mut DaemonSocket) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    loop {
        match ws.next().await {
            Some(Ok(Message::Text(sent))) => {
                if let Ok(AgentCommand::ListAgents { request_id }) = serde_json::from_str(&sent) {
                    let reply = serde_json::to_string(&AgentEvent::AgentList {
                        request_id,
                        agents: Vec::new(),
                    })
                    .unwrap();
                    ws.send(Message::Text(reply.into())).await.unwrap();
                    return;
                }
            }
            Some(Ok(_)) => {}
            other => panic!("the link ended before the command: {other:?}"),
        }
    }
}

async fn round_trip(what: &str, client: &Arc<DaemonClient>, ws: &mut DaemonSocket) {
    let call = {
        let client = client.clone();
        tokio::spawn(async move { client.send_command(list()).await })
    };
    within(what, answer_list(ws)).await;
    let reply = within(what, call).await.expect("the call ran");
    assert!(
        matches!(reply, Ok(AgentEvent::AgentList { .. })),
        "{reply:?}"
    );
}

/// Production's assembly on `dir` with `events` for its ports: a client on the link of `LocalLink::parts` and the system clock, then `LocalDaemon::on_link`.
fn on_data_dir(dir: &std::path::Path, events: &Arc<RecordingEvents>) -> LocalDaemon {
    let rt = Handle::current();
    let clock: Arc<dyn Clock> = Arc::new(engram_dashboard_transport::SystemClock);
    let (link, local) = LocalLink::parts(&rt, clock.clone(), dir);
    let client = DaemonClient::new_on_link(
        rt,
        clock,
        link,
        events.clone(),
        events.clone(),
        Arc::new(RecordingRefusals::new()),
    );
    LocalDaemon::on_link(Arc::new(client), local)
}

// ADR-0551 · ADR-0445 — the admission the production link reports to is the one the start holds: a daemon spawned through it and not
//   published by its search is settled by the link's attach. With two instances it would stay unpublished, and Quit would end it if `daemon.json` did not name it at that moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_admission_the_start_holds_sees_the_production_links_first_attach() {
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    write_daemon_record(dir.path(), listener.local_addr().unwrap().port(), TOKEN);
    let daemon = on_data_dir(dir.path(), &Arc::new(RecordingEvents::default()));
    // The process the record names.
    let spawned = ProcessIdentity {
        pid: std::process::id(),
        start_time: 1,
    };
    daemon
        .launch_admission()
        .launch(&mut || Ok(Some(spawned)))
        .expect("admitted");
    assert_eq!(daemon.launch_admission().unpublished(), [spawned]);

    let ensure = {
        let client = daemon.client().clone();
        tokio::spawn(async move { client.ensure().await })
    };
    let (_, _ws) = within("the handshake", accept_daemon(&listener)).await;
    assert_eq!(within("ensure", ensure).await.expect("ran"), Ok(()));
    assert!(daemon.launch_admission().unpublished().is_empty());
}

// ADR-0551 · ADR-0442 — the production assembly comes with its boot hold on: the first attach a window asks for shows no band when it
//   fails, until the launch answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_production_assembly_holds_its_bands_before_a_window_can_ask_for_an_attach() {
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(RecordingEvents::default());
    let daemon = on_data_dir(dir.path(), &events);
    assert!(daemon.client().link.boot_start_held().await);
    assert!(within("a window's attach", daemon.client().ensure())
        .await
        .is_err());
    wait_for("the failure is shown", || {
        !status_lines(&events.seen()).is_empty()
    })
    .await;
    assert_eq!(status_lines(&events.seen()), ["status:down:none"]);

    daemon.attach_at_launch();
    wait_for("band ①", || daemon.client().status().band == BAND_ONE).await;
}

// Production's transport (`LocalLink::parts`: ws dialer · the folder's `daemon.json` and token file · the real
// listener account check · system clock) on a real socket: attach, one round trip, the daemon's link drops, and the retry
// alone reaches a daemon on a new port and token.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_production_transport_attaches_answers_and_follows_the_daemon_to_a_new_port() {
    const TOKEN_B: &str = "eeee4444eeee4444eeee4444eeee4444eeee4444eeee4444eeee4444eeee4444";
    let dir = tempfile::tempdir().unwrap();
    let first = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    write_daemon_record(dir.path(), first.local_addr().unwrap().port(), TOKEN);
    let events = Arc::new(RecordingEvents::default());
    let daemon = on_data_dir(dir.path(), &events);
    let client = daemon.client().clone();

    let ensure = {
        let client = client.clone();
        tokio::spawn(async move { client.ensure().await })
    };
    let (auth, mut ws) = within("the first handshake", accept_daemon(&first)).await;
    assert!(auth.contains(TOKEN), "the record's credential");
    assert_eq!(within("ensure", ensure).await.expect("ran"), Ok(()));
    round_trip("the first round trip", &client, &mut ws).await;

    let second = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    write_daemon_record(dir.path(), second.local_addr().unwrap().port(), TOKEN_B);
    drop(ws);
    drop(first);
    let (auth, mut ws) = within("the handshake after the loss", accept_daemon(&second)).await;
    assert!(auth.contains(TOKEN_B), "the new record's credential");
    // A command needs the link live on the shell's side — the daemon's `Hello` may not be read yet.
    wait_for("the loss is shown", || {
        events
            .seen()
            .contains(&"status:reconnecting:none".to_owned())
    })
    .await;
    wait_for("connected again", || {
        client.state() == ConnectionState::Connected
    })
    .await;
    round_trip("the round trip after the loss", &client, &mut ws).await;
}

// Ported from the old driver's suite (TRD §6-2 「shell test fate」).

// A second connect on a connected client answers at once — no second dial.
#[tokio::test]
async fn connect_idempotent_when_already_connected() {
    let h = Harness::new(live());
    let _endpoint = h.connected().await;
    joined("the second connect", h.connect())
        .await
        .expect("already connected");
    assert_eq!(h.net.dials(), 1, "no second dial");
}

// A search that dies is a start failure with its cause — the search runs on the blocking pool, so the panic ends that task only.
#[tokio::test]
async fn a_start_whose_search_panics_fails_with_its_cause() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.panic_next();
    let err = joined("start", h.start(StartOrigin::Request))
        .await
        .expect_err("the search died");
    assert!(
        matches!(&err, DiscoveryError::Io(m) if m.contains("the daemon search task failed")),
        "{err:?}"
    );
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("band ① with the cause", || {
        h.client
            .status()
            .cause
            .is_some_and(|cause| cause.contains("the daemon search task failed"))
    })
    .await;
}

// A webview `UsageSubscribe` never reaches the daemon (usage subscriptions are the shell's alone) — having no request
// id, it would go out as a fire-and-forget if not stopped. The marker being the next frame means nothing went out.
#[tokio::test]
async fn forward_drops_a_webview_usage_subscribe() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let cmd = serde_json::to_value(AgentCommand::UsageSubscribe {
        vendors: vec![AgentBackendKind::Claude],
    })
    .unwrap();
    assert_eq!(
        crate::commands::agent::forward_to_daemon(&h.client, cmd, None).await,
        Ok(None)
    );
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "the webview's usage subscription does not go out on the socket"
    );
}

// ADR-0394
// The peer subscription is the shell's reading of its UI phase (ADR-0468) — a webview copy is dropped, so a page cannot keep the OS
// dialog away from the questions.
#[tokio::test]
async fn forward_drops_a_webview_peer_subscribe() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let cmd = serde_json::to_value(AgentCommand::PeerSubscribe {
        subscribed: true,
        agents: true,
    })
    .unwrap();
    assert_eq!(
        crate::commands::agent::forward_to_daemon(&h.client, cmd, None).await,
        Ok(None)
    );
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "the webview's peer subscription does not go out on the socket"
    );
}

// A webview `StopDaemon` fails the invoke and never reaches the daemon: no page (LLM · cdp) stops it — the shell's own stop
// runs on its own dial. The marker being the next frame means nothing went out.
// ADR-0451
#[tokio::test]
async fn forward_refuses_a_webview_stop_daemon_and_writes_nothing() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    for (force, kill_agents) in [(false, false), (true, true)] {
        let cmd = serde_json::to_value(AgentCommand::StopDaemon {
            force,
            kill_agents,
            request_id: RequestId::new(),
        })
        .unwrap();
        assert_eq!(
            crate::commands::agent::forward_to_daemon(&h.client, cmd, None).await,
            Err(crate::commands::agent::WEBVIEW_STOP_REFUSED.to_string())
        );
    }
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "the webview's StopDaemon does not go out on the socket"
    );
}

// A broken command slot from the webview (envelope · reply) fails the invoke and never reaches the link. The slots are
// raw, so the packet parse passes — unstopped, an envelope would go out as a fire-and-forget without an id (the
// frontend's pending never rejects) and a reply would be refused by the daemon without an id (the frontend never learns
// of the failure).
async fn assert_forward_refuses_and_writes_nothing(cmd: serde_json::Value) {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let refused = crate::commands::agent::forward_to_daemon(&h.client, cmd, None).await;
    assert!(
        matches!(&refused, Err(m) if m.starts_with("failed to parse the AgentCommand command field")),
        "{refused:?}"
    );
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "a broken slot does not go out"
    );
}

#[tokio::test]
async fn forward_rejects_a_webview_command_with_a_broken_envelope() {
    assert_forward_refuses_and_writes_nothing(
        serde_json::json!({ "Command": { "envelope": { "name": "tab.create" } } }),
    )
    .await;
}

#[tokio::test]
async fn forward_rejects_a_webview_outcome_with_a_broken_reply() {
    assert_forward_refuses_and_writes_nothing(serde_json::json!({
        "CommandOutcome": { "reply": { "request_id": "00000000-0000-0000-0000-000000000000" } }
    }))
    .await;
}

// `get_usage_snapshot` = the whole cache (aged by the seconds since it arrived) + the current connection's epoch; no
// connection → an empty list and 0. The aging is measured as a difference of two reads — the arrival time is unknown,
// but two reads a whole number of seconds apart differ by exactly that many seconds.
#[tokio::test]
async fn get_usage_snapshot_hands_off_the_cache_with_the_socket_epoch() {
    use crate::commands::usage::{usage_snapshot_reply, UsageSnapshotReply};

    let h = Harness::new(live());
    assert_eq!(
        usage_snapshot_reply(&h.client, Instant::now()),
        UsageSnapshotReply {
            socket_epoch: 0,
            snapshots: Vec::new(),
        },
        "no connection"
    );

    let _ = relayout(h.client.usage_interest(), true, false);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");
    let socket = usage_socket(&h.client);
    assert_ne!(socket, 0);
    let mut update = usage_update(AgentBackendKind::Claude, 4, &[AgentBackendKind::Claude]);
    if let AgentEvent::UsageLimitsUpdated { snapshot, .. } = &mut update {
        snapshot.five_hour = Some(engram_dashboard_protocol::UsageWindow {
            used_pct: Some(12.0),
            resets_at: None,
            age_secs: 10,
            expired: false,
        });
    }
    endpoint.push(text(&update));
    wait_for("the usage notice", || h.events.seen().len() >= 2).await;

    let now = Instant::now();
    let age = |reply: &UsageSnapshotReply| {
        assert_eq!(reply.socket_epoch, socket);
        assert_eq!(reply.snapshots.len(), 1);
        assert_eq!(reply.snapshots[0].revision, 4);
        reply.snapshots[0].five_hour.as_ref().unwrap().age_secs
    };
    let early = usage_snapshot_reply(&h.client, now);
    let later = usage_snapshot_reply(&h.client, now + Duration::from_secs(100));
    assert!(age(&early) >= 10);
    assert_eq!(
        age(&later),
        age(&early) + 100,
        "ages by the seconds elapsed since receipt"
    );

    let wire = serde_json::to_value(&later).unwrap();
    let mut keys: Vec<&str> = wire
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["snapshots", "socket_epoch"],
        "webview contract = two snake_case fields"
    );
}

// A daemon command that comes before a command table is installed **is answered with an error** — dropped silently,
// the sender would hold until its deadline. An assembly miss does not heal on retry (Internal).
#[tokio::test]
async fn an_envelope_arriving_before_the_table_still_gets_an_answer() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let (request_id, request) = command_request("tab.create");
    endpoint.push(text(&request));
    let AgentCommand::CommandOutcome { reply } = h.command(&endpoint).await else {
        panic!("the answer is a command outcome");
    };
    let reply = protocol_state::reply_from_wire(&reply).expect("a readable outcome");
    assert_eq!(reply.request_id, request_id);
    assert_eq!(
        reply.outcome.expect_err("no table is a failure").code(),
        engram_dashboard_command::ErrorCode::Internal
    );
}

const CONFLICT_REFUSAL: &str = "CONFLICT: answered by this daemon itself, so they cannot be registered: agent.rename — pick different names; this packet was not applied";
const LAST_REFUSAL: &str = "INVALID_ARGUMENT: marker — the last connection's refusal (test)";

impl Harness {
    /// Answers the registration the shell wrote first on `endpoint` with a daemon refusal.
    async fn refuse_registration(&self, endpoint: &MemoryEndpoint, message: &str) {
        let AgentCommand::RegisterCommands { request_id, .. } = self.command(endpoint).await else {
            panic!("the registration comes first");
        };
        endpoint.push(text(&AgentEvent::Error {
            request_id: Some(request_id),
            message: message.into(),
            launch_blocked: None,
            created_agent_id: None,
        }));
    }

    /// Waits until `message` reached the refusal box record — the positive signal that what came before is handled.
    async fn box_shows(&self, message: &str) {
        wait_for("the refusal reaches the box", || {
            self.refusals
                .shown()
                .iter()
                .any(|(_, shown)| shown == message)
        })
        .await;
    }
}

// One box per (site, text), across reconnects too — the client holds one filter, never one per connection.
#[tokio::test]
async fn a_conflict_refusal_shows_one_box_and_the_same_refusal_after_a_reconnect_shows_none() {
    let h = Harness::new(live());
    let state = LayoutState::new();
    h.client.install_command_table(
        bus_table(&state, &h.client),
        CATALOG_VERSION,
        Arc::new(HeldView::default()),
    );
    // The filter's holders at rest — the client and the actor's ports. A registration's reply task holds one more
    //   until it has handled the reply, so dropping back to this count is the completion barrier.
    let at_rest = Arc::strong_count(&h.client.refusals);
    let first = h.connected().await;
    h.refuse_registration(&first, CONFLICT_REFUSAL).await;
    h.box_shows(CONFLICT_REFUSAL).await;

    let second = h.reconnected(&first).await;
    h.refuse_registration(&second, CONFLICT_REFUSAL).await;
    wait_for("the repeated refusal is handled", || {
        Arc::strong_count(&h.client.refusals) == at_rest
    })
    .await;
    assert_eq!(
        h.refusals.shown(),
        [(RefusalSite::Register, CONFLICT_REFUSAL.to_owned())],
        "the repeated refusal shows no box"
    );
    let third = h.reconnected(&second).await;
    h.refuse_registration(&third, LAST_REFUSAL).await;
    h.box_shows(LAST_REFUSAL).await;
    assert_eq!(
        h.refusals.shown(),
        [
            (RefusalSite::Register, CONFLICT_REFUSAL.to_owned()),
            (RefusalSite::Register, LAST_REFUSAL.to_owned()),
        ],
        "the same (site, text) shows once across reconnects"
    );
}

// A code this shell does not know still shows once the daemon answered with it — new codes are an allowed extension
// (`engram_dashboard_command::ErrorCode` doc).
#[tokio::test]
async fn an_unknown_code_refusal_shows_one_box() {
    const UNKNOWN: &str = "BRAND_NEW_CODE: a refusal this shell has never heard of";
    let h = Harness::new(live());
    let state = LayoutState::new();
    h.client.install_command_table(
        bus_table(&state, &h.client),
        CATALOG_VERSION,
        Arc::new(HeldView::default()),
    );
    let endpoint = h.connected().await;
    h.refuse_registration(&endpoint, UNKNOWN).await;
    h.box_shows(UNKNOWN).await;
    assert_eq!(
        h.refusals.shown(),
        [(RefusalSite::Register, UNKNOWN.to_owned())]
    );
}

// ── Usage interest recompute sites (TRD S21 usage-limit-slot §1-7 · §4 shell interest row) ──
// A layout write, a popup's destruction and the tray's hide · show recompute the interest and handle the result (a nudge at once · the 1.5 s shrink timer). The actor is built and never started, so nudges and unsubscribes wait in its command channel and the test plays the actor's usage step (`sync`); the shrink delay runs on paused tokio time (the client's runtime sleep, not the transport clock).

/// A client whose actor is built and never started — what its callers send waits in `cmds`.
struct Idle {
    client: DaemonClient,
    cmds: tokio::sync::mpsc::UnboundedReceiver<DriverCmd>,
    _driver: Driver,
    _routable_rx: tokio::sync::mpsc::Receiver<Routable>,
}

/// The connection generation the idle client's usage state is opened on — what the actor's `LinkUp` would hand it.
const IDLE_SOCKET: u64 = 1;

fn idle_client() -> Idle {
    let mut parts = None;
    let clock = ManualClock::new().handle();
    let client = DaemonClient::around_link(
        Handle::current(),
        None,
        Arc::new(NoAttachedSink),
        LinkRules::local(),
        Arc::new(RecordingEvents::default()),
        Arc::new(crate::daemon_client::NoAgentNames),
        Arc::new(RefusalAlerts::new(Arc::new(RecordingRefusals::new()))),
        Arc::new(OutputRouter::new()),
        WindowChannelRegistry::default(),
        |_rt, ports| {
            let (link, driver, cmds, routable_rx) = LinkClient::build(
                MemoryNetwork::new().dialer(),
                Record::new(Current::Absent),
                clock,
                ports,
            );
            parts = Some((driver, cmds, routable_rx));
            link
        },
    );
    let (driver, cmds, routable_rx) = parts.expect("the link was built");
    assert_eq!(
        client.usage_interest().lock().on_socket_open(IDLE_SOCKET),
        None
    );
    Idle {
        client,
        cmds,
        _driver: driver,
        _routable_rx: routable_rx,
    }
}

fn kinds(cmds: &[DriverCmd]) -> Vec<&'static str> {
    cmds.iter()
        .map(|cmd| match cmd {
            DriverCmd::IsLive { .. } => "IsLive",
            DriverCmd::Add { .. } => "Add",
            DriverCmd::Close { .. } => "Close",
            DriverCmd::StartRefusal { .. } => "StartRefusal",
            DriverCmd::Unsubscribe { .. } => "Unsubscribe",
            DriverCmd::RequestReplay { .. } => "RequestReplay",
            DriverCmd::UsageNudge => "UsageNudge",
            DriverCmd::UiLanguage(_) => "UiLanguage",
            DriverCmd::PeerWant(_) => "PeerWant",
            DriverCmd::HoldForBootStart => "HoldForBootStart",
            DriverCmd::EndBootStartHold { .. } => "EndBootStartHold",
            DriverCmd::StartBegan => "StartBegan",
            DriverCmd::StartFailed { .. } => "StartFailed",
            DriverCmd::StopReAdded => "StopReAdded",
            DriverCmd::Hidden => "Hidden",
            DriverCmd::InFront { .. } => "InFront",
            DriverCmd::NetworkChanged => "NetworkChanged",
            DriverCmd::Replace { .. } => "Replace",
            DriverCmd::Roster { .. } => "Roster",
            DriverCmd::CurrentHandle { .. } => "CurrentHandle",
            DriverCmd::BootStartHeld { .. } => "BootStartHeld",
            DriverCmd::ToldInFront { .. } => "ToldInFront",
        })
        .collect()
}

/// The nudges waiting for the actor. Any other command breaks this section's premise.
fn nudges(rx: &mut tokio::sync::mpsc::UnboundedReceiver<DriverCmd>) -> usize {
    let mut count = 0;
    while let Ok(cmd) = rx.try_recv() {
        assert!(
            matches!(cmd, DriverCmd::UsageNudge),
            "not a nudge: {:?}",
            kinds(&[cmd])
        );
        count += 1;
    }
    count
}

/// What the actor does when it takes a nudge — the set it would write on the connection.
fn sync_as_the_actor(client: &DaemonClient, socket: u64) -> Option<BTreeSet<AgentBackendKind>> {
    client.usage_interest().lock().sync(socket, false)
}

fn set_usage_slot(
    state: &LayoutState,
    client: &DaemonClient,
    window: &str,
    show_claude: bool,
    show_codex: bool,
) {
    let (view, slot) = active_slot(state, window);
    apply::set_usage_slot(
        state,
        &RouterSubs {
            router: &client.router,
            client,
        },
        &NoLayoutEvents,
        view,
        slot,
        Some(show_claude),
        Some(show_codex),
    )
    .expect("the usage slot is placed");
}

/// main's active tab = a usage slot with Claude only, and that interest already sent (`sent` = {Claude}).
fn subscribed_to_claude(
    state: &LayoutState,
    client: &DaemonClient,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<DriverCmd>,
    socket: u64,
) {
    set_usage_slot(state, client, MAIN_WINDOW_LABEL, true, false);
    assert_eq!(nudges(rx), 1, "a grown interest nudges at once");
    assert_eq!(
        sync_as_the_actor(client, socket),
        Some(BTreeSet::from([AgentBackendKind::Claude]))
    );
}

/// Room for a timer task woken on the paused clock to run — `yield_now` turns the driver once before waking.
async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

// ── One layout write → one recompute (`RouterSubs::resync`) ──
// Interest that grew while `sent` stays empty issues one nudge per recompute — the nudge count is the recompute count.
#[tokio::test]
async fn one_layout_write_recomputes_the_usage_interest_once() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let state = LayoutState::new();
    set_usage_slot(&state, &client, MAIN_WINDOW_LABEL, true, true);
    assert_eq!(nudges(&mut rx), 1);
}

// ── Hide of all windows → interest shrunk after the deadline · show → grown at once ──
// Drives what a show or hide of all windows does per window (`for_each_ui_window` + `LayoutUsageVisibility`) as is — only the OS window list fetch and OS window calls are missing.
#[tokio::test(start_paused = true)]
async fn tray_hide_shrinks_after_the_delay_and_show_grows_at_once() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let socket = IDLE_SOCKET;
    let state = LayoutState::new();
    subscribed_to_claude(&state, &client, &mut rx, socket);
    let usage = LayoutUsageVisibility {
        state: &state,
        client: &client,
    };

    for_each_ui_window(
        [MAIN_WINDOW_LABEL],
        false,
        &usage,
        |_| false,
        |_| {},
        |_| true,
    );
    settle().await;
    assert_eq!(nudges(&mut rx), 0, "a shrink does not go out right away");
    tokio::time::advance(USAGE_INTEREST_SHRINK_DELAY - Duration::from_millis(100)).await;
    settle().await;
    assert_eq!(nudges(&mut rx), 0, "before the deadline");
    tokio::time::advance(Duration::from_millis(200)).await;
    settle().await;
    assert_eq!(nudges(&mut rx), 1, "one nudge at the deadline");
    assert_eq!(
        sync_as_the_actor(&client, socket),
        Some(BTreeSet::new()),
        "what that nudge sends = the shrunk interest"
    );

    for_each_ui_window(
        [MAIN_WINDOW_LABEL],
        true,
        &usage,
        |_| false,
        |_| {},
        |_| true,
    );
    assert_eq!(nudges(&mut rx), 1, "a growth does not wait");
    assert_eq!(
        sync_as_the_actor(&client, socket),
        Some(BTreeSet::from([AgentBackendKind::Claude]))
    );
}

// ── Shown again within the deadline, the shrink backs off — a timer that wakes late emits nothing ─────────────────
#[tokio::test(start_paused = true)]
async fn showing_again_within_the_delay_cancels_the_shrink() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let socket = IDLE_SOCKET;
    let state = LayoutState::new();
    subscribed_to_claude(&state, &client, &mut rx, socket);
    let usage = LayoutUsageVisibility {
        state: &state,
        client: &client,
    };

    usage.set_visible(MAIN_WINDOW_LABEL, false);
    tokio::time::advance(USAGE_INTEREST_SHRINK_DELAY / 2).await;
    settle().await;
    usage.set_visible(MAIN_WINDOW_LABEL, true);
    assert_eq!(nudges(&mut rx), 0, "came back to `sent` — nothing to send");

    tokio::time::advance(USAGE_INTEREST_SHRINK_DELAY * 2).await;
    settle().await;
    assert_eq!(
        nudges(&mut rx),
        0,
        "the timer of a reverted shrink emitted a nudge"
    );
    assert_eq!(sync_as_the_actor(&client, socket), None);
}

// ── Popup destroyed → that window's interest drops out after the deadline ─────────────────────────────────────────
#[tokio::test(start_paused = true)]
async fn a_destroyed_popup_leaves_the_interest_after_the_delay() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let socket = IDLE_SOCKET;
    let state = LayoutState::new();
    state.0.lock().unwrap().create_window(POPUP).unwrap();
    set_usage_slot(&state, &client, POPUP, true, false);
    assert_eq!(nudges(&mut rx), 1);
    assert_eq!(
        sync_as_the_actor(&client, socket),
        Some(BTreeSet::from([AgentBackendKind::Claude]))
    );

    assert_eq!(
        drop_window_in_model(
            POPUP,
            DropCause::Destroyed,
            &state,
            &client.router,
            &client,
            || false
        ),
        Some(1)
    );
    settle().await;
    assert_eq!(nudges(&mut rx), 0, "a shrink does not go out right away");
    tokio::time::advance(USAGE_INTEREST_SHRINK_DELAY + Duration::from_millis(100)).await;
    settle().await;
    assert_eq!(nudges(&mut rx), 1);
    assert_eq!(sync_as_the_actor(&client, socket), Some(BTreeSet::new()));
}

// ── A popup destroyed forgets the hidden mark even if the model did not hold that window ──
// A slot moving to a new window opens the OS window first and adds the model window later; if the tray hides and the window closes in that gap the model lacks it. A same-label window in a new model with no tombstone (tests only — production labels are not reused) counts the forgotten mark as shown.
#[tokio::test]
async fn a_destroyed_popup_forgets_its_hidden_mark_even_when_the_model_never_held_it() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let state = LayoutState::new();
    LayoutUsageVisibility {
        state: &state,
        client: &client,
    }
    .set_visible(POPUP, false);
    assert_eq!(
        drop_window_in_model(
            POPUP,
            DropCause::Destroyed,
            &state,
            &client.router,
            &client,
            || false
        ),
        Some(0)
    );
    assert_eq!(nudges(&mut rx), 0);

    let state = LayoutState::new();
    state.0.lock().unwrap().create_window(POPUP).unwrap();
    set_usage_slot(&state, &client, POPUP, true, false);
    assert_eq!(
        nudges(&mut rx),
        1,
        "the hidden mark remained and that window was counted as hidden"
    );
}

// ── A popout close request releases once the subscription of an agent visible only there; the destroy cleanup that follows sends nothing ──
// The close request removes the model first (TRD S21-slot-docking 5.8th edition §1-2), so the release goes out then and the destroy cleanup has nothing to emit.
#[tokio::test]
async fn a_popout_close_request_unsubscribes_once_and_the_later_destroyed_sends_nothing() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let state = LayoutState::new();
    let agent = uuid::Uuid::new_v4();
    state.0.lock().unwrap().create_window(POPUP).unwrap();
    let (view, slot) = active_slot(&state, POPUP);
    apply::assign_agent(
        &state,
        &RouterSubs {
            router: &client.router,
            client: &client,
        },
        &NoLayoutEvents,
        view,
        slot,
        agent.to_string(),
    )
    .expect("assigned to the popout slot");
    assert!(
        rx.try_recv().is_err(),
        "an assignment does not emit a release"
    );

    close_requested_popup_window(POPUP, &state, &client.router, &client);
    let mut sent = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        sent.push(cmd);
    }
    assert!(
        matches!(sent.as_slice(), [DriverCmd::Unsubscribe { agent_id }] if *agent_id == agent),
        "{:?}",
        kinds(&sent)
    );

    assert_eq!(
        drop_window_in_model(
            POPUP,
            DropCause::Destroyed,
            &state,
            &client.router,
            &client,
            || false
        ),
        Some(0)
    );
    assert!(
        rx.try_recv().is_err(),
        "the destroy cleanup emitted a command"
    );
}

// ── A destroy without a close request (a popout left in the model): the one model part `pc::run`'s `Destroyed` cleanup calls does it all — subscription release · tombstone · usage interest shrink · window number release (TRD S26-window-chrome §4-1) ──
#[tokio::test(start_paused = true)]
async fn a_destroyed_popout_still_in_the_model_is_cleaned_up_in_one_pass_and_frees_its_number() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let socket = IDLE_SOCKET;
    let state = LayoutState::new();
    let subs = RouterSubs {
        router: &client.router,
        client: &client,
    };
    let agent = uuid::Uuid::new_v4();
    state.0.lock().unwrap().create_window(POPUP).unwrap();
    let (view, slot) = active_slot(&state, POPUP);
    apply::assign_agent(
        &state,
        &subs,
        &NoLayoutEvents,
        view,
        slot,
        agent.to_string(),
    )
    .expect("assigned to the popout slot");
    apply::create_tab(&state, &subs, &NoLayoutEvents, POPUP, None)
        .expect("the popout's second tab");
    set_usage_slot(&state, &client, POPUP, true, false);
    assert_eq!(nudges(&mut rx), 1);
    assert_eq!(
        sync_as_the_actor(&client, socket),
        Some(BTreeSet::from([AgentBackendKind::Claude]))
    );

    assert_eq!(
        drop_window_in_model(
            POPUP,
            DropCause::Destroyed,
            &state,
            &client.router,
            &client,
            || false
        ),
        Some(2)
    );
    let mut sent = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        sent.push(cmd);
    }
    assert!(
        matches!(sent.as_slice(), [DriverCmd::Unsubscribe { agent_id }] if *agent_id == agent),
        "{:?}",
        kinds(&sent)
    );
    tokio::time::advance(USAGE_INTEREST_SHRINK_DELAY + Duration::from_millis(100)).await;
    settle().await;
    assert_eq!(nudges(&mut rx), 1);
    assert_eq!(sync_as_the_actor(&client, socket), Some(BTreeSet::new()));

    let mut mgr = state.0.lock().unwrap();
    assert!(!mgr.windows.contains_key(POPUP));
    assert!(mgr.closing_numbers().is_empty());
    assert_eq!(
        mgr.create_window(POPUP),
        Err(crate::layout::LayoutError::WindowClosed(POPUP.to_string())),
        "a tombstone was put up"
    );
    mgr.create_window("slot-popup-8").unwrap();
    assert_eq!(
        mgr.windows["slot-popup-8"].number, 2,
        "the freed number goes to the next new window"
    );
    mgr.assert_number_invariants();
}

// ── A window whose tray hide failed stays a visible window — the interest does not shrink ─────────────────────────
#[tokio::test(start_paused = true)]
async fn a_failed_tray_hide_keeps_the_window_in_the_interest() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let socket = IDLE_SOCKET;
    let state = LayoutState::new();
    subscribed_to_claude(&state, &client, &mut rx, socket);
    let usage = LayoutUsageVisibility {
        state: &state,
        client: &client,
    };

    for_each_ui_window(
        [MAIN_WINDOW_LABEL],
        false,
        &usage,
        |_| false,
        |_| {},
        |_| false,
    );
    tokio::time::advance(USAGE_INTEREST_SHRINK_DELAY * 2).await;
    settle().await;
    assert_eq!(
        nudges(&mut rx),
        0,
        "a window that could not be hidden was taken out of the interest"
    );
    assert_eq!(sync_as_the_actor(&client, socket), None);
}

// ── Moving a usage slot to a new window sends nothing to the daemon (TRD §1-9 #9) ──
// Phase A (detach to a temporary view) leaves the original slot, and phase C closes it inside the same lock that attached it to the new window, so no recompute takes the interest out of `sent` and not even a shrink stands. The broadcast after the move goes to the new window.
#[tokio::test(start_paused = true)]
async fn moving_a_usage_slot_to_a_new_window_sends_nothing() {
    let Idle {
        client,
        cmds: mut rx,
        _driver,
        _routable_rx,
    } = idle_client();
    let socket = IDLE_SOCKET;
    let state = LayoutState::new();
    subscribed_to_claude(&state, &client, &mut rx, socket);
    let (view, slot) = active_slot(&state, MAIN_WINDOW_LABEL);

    let moved = apply::move_slot_to_window(
        &state,
        &RouterSubs {
            router: &client.router,
            client: &client,
        },
        &NoLayoutEvents,
        &OpenWindows,
        &PopupCounter::default(),
        view,
        slot,
        None,
    )
    .expect("move to a new window");
    assert_ne!(moved.window, MAIN_WINDOW_LABEL);
    assert_eq!(nudges(&mut rx), 0, "a nudge went out during the move");
    tokio::time::advance(USAGE_INTEREST_SHRINK_DELAY * 2).await;
    settle().await;
    assert_eq!(
        nudges(&mut rx),
        0,
        "the shrink timer emitted a nudge after the move"
    );
    assert_eq!(sync_as_the_actor(&client, socket), None);

    let outcome = client.usage_interest().lock().on_snapshot(
        socket,
        &UsageLimitSnapshot {
            vendor: AgentBackendKind::Claude,
            account_key: "default".into(),
            five_hour: None,
            weekly: None,
            model_scoped: Vec::new(),
            plan: None,
            in_flight: false,
            state: UsageVendorState::Ready,
            revision: 1,
        },
        &[AgentBackendKind::Claude],
        Instant::now(),
    );
    assert_eq!(
        outcome.labels,
        [moved.window],
        "the broadcast goes to the new window"
    );
    assert_eq!(outcome.resend, None);
}

// Backoff rows of the old suite rewritten on the manual clock and memory network (TRD §6-2 「rewrite」).

// A close while the link waits in backoff after a loss ends it — Down, and no dial however long the clock runs.
#[tokio::test]
async fn a_close_during_the_reconnect_backoff_shows_down_and_never_dials_again() {
    let h = Harness::new(live());
    let old = h.connected().await;
    old.close();
    wait_for("backoff", || h.peer_state() == Some(PeerState::Backoff)).await;

    h.client.close();
    wait_for("Down", || h.client.state() == ConnectionState::Down).await;
    for _ in 0..10 {
        h.clock.advance(Duration::from_secs(60));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(h.net.dials(), 1, "a closed link does not redial");
    assert_eq!(
        h.states(),
        ["state:connected", "state:reconnecting", "state:down"]
    );
}

// A connect while the link waits in backoff connects on one new link, and the handle it replaced dials nothing more.
#[tokio::test]
async fn a_connect_during_the_reconnect_backoff_connects_on_one_new_link() {
    let h = Harness::new(live());
    let old = h.connected().await;
    old.close();
    wait_for("backoff", || h.peer_state() == Some(PeerState::Backoff)).await;

    let task = h.connect();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("connect", task).await.expect("connected");
    assert_eq!(h.client.state(), ConnectionState::Connected);
    // Past the longest backoff step — a replaced handle that still ran would dial now.
    h.clock.advance(Duration::from_secs(11));
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(
        h.net.dials(),
        2,
        "one dial for the connect, none from the old handle"
    );
    assert_eq!(h.client.state(), ConnectionState::Connected);
}

// Shell adapter row of the fate table (ADR-0195): a command sent while the link waits in backoff after a loss fails at once as not connected, and nothing of it reaches the next connection.
#[tokio::test]
async fn a_command_during_the_reconnect_backoff_fails_at_once_and_never_reaches_the_next_link() {
    let h = Harness::new(live());
    let old = h.connected().await;
    old.close();
    wait_for("backoff", || h.peer_state() == Some(PeerState::Backoff)).await;

    let rid = RequestId::new();
    let sent = tokio::time::timeout(
        Duration::from_secs(10),
        h.client
            .send_command(AgentCommand::ListAgents { request_id: rid }),
    )
    .await
    .expect("fails at once, never waits");
    assert_eq!(sent.expect_err("not live"), NOT_CONNECTED);

    h.advance_until("the redial", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("connected again", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    let m = marker(&h.client);
    assert_eq!(
        label(&h.command(&endpoint).await),
        m,
        "the failed command never reaches the next connection"
    );
}

// ── bands on the client (TRD S21 trd-3-2-u5 §4) ───────────────────────────────────────────────

const BAND_ONE: Option<Band> = Some(Band::NotConnected { refused: false });

impl Harness {
    /// A daemon that holds its link's bands for the boot start, as the production constructor does.
    fn held(now: Current) -> Self {
        let h = Self::new(now);
        h.daemon.hold_bands_for_boot_start();
        h
    }

    /// The boot hold is on, as the actor sees it — every command sent before is applied by then.
    async fn boot_start_held(&self) -> bool {
        self.link().boot_start_held().await
    }
}

/// A few real milliseconds for the actor — for "this did not happen" checks.
async fn let_the_actor_run() {
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test]
async fn a_daemon_that_dies_while_connected_shows_band_one_after_the_first_failed_reconnect() {
    let h = Harness::new(live());
    let endpoint = h.connected().await;
    h.record.set(Current::Absent);
    endpoint.close();
    wait_for("reconnecting", || {
        h.client.state() == ConnectionState::Reconnecting
    })
    .await;
    assert_eq!(
        h.client.status().band,
        None,
        "no band before a reconnect failed"
    );
    h.advance_until("the first failed reconnect", || {
        h.client.status().band.is_some()
    })
    .await;
    assert_eq!(
        h.client.status(),
        ConnectionStatus {
            state: ConnectionState::Reconnecting,
            band: BAND_ONE,
            cause: None,
        }
    );
    assert_eq!(
        h.statuses(),
        [
            "status:connected:none",
            "status:reconnecting:none",
            "status:reconnecting:not_connected",
        ],
        "the band came without a new state word"
    );
}

#[tokio::test]
async fn a_refusal_tells_the_token_from_the_version_in_the_band_and_in_the_answer() {
    // The daemon refuses the handshake — the token text, ① refused.
    let h = Harness::new(live());
    let task = h.connect();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(text(&AgentEvent::Error {
        request_id: None,
        message: "auth failed".into(),
        launch_blocked: None,
        created_agent_id: None,
    }));
    endpoint.reject(LinkRefusal::NotAccepted.close());
    assert_eq!(
        joined("connect", task).await,
        Err(HandshakeError::AuthRejected(AUTH_REFUSED.to_owned()))
    );
    wait_for("the band", || h.client.status().band.is_some()).await;
    assert_eq!(
        h.client.status(),
        ConnectionStatus {
            state: ConnectionState::Down,
            band: Some(Band::NotConnected { refused: true }),
            cause: None,
        }
    );

    // The dial refused the daemon's version — the version text (②), surfaced by the attach-only ensure a failed boot start still leaves (the boot pulls' `ensureReady`).
    let h = Harness::new(Current::VersionMismatch {
        daemon: PROTOCOL_VERSION - 1,
        pid: 9,
        start_time: 0,
    });
    assert_eq!(
        joined("ensure", h.ensure()).await,
        Err(HandshakeError::AuthRejected(VERSION_REFUSED.to_owned()))
    );
    wait_for("the band", || h.client.status().band.is_some()).await;
    assert!(
        matches!(
            h.client.status(),
            ConnectionStatus {
                state: ConnectionState::Down,
                band: Some(Band::Version { .. }),
                cause: None,
            }
        ),
        "{:?}",
        h.client.status()
    );
}

// A phone nobody added a PC to: its own band and answer, and no attempt after the first.
#[tokio::test]
async fn no_pc_added_has_its_own_band_and_answer_and_is_not_retried() {
    let h = Harness::new(Current::NoPcAdded);
    assert_eq!(
        joined("ensure", h.ensure()).await,
        Err(HandshakeError::NoPcAdded)
    );
    wait_for("the band", || h.client.status().band.is_some()).await;
    for _ in 0..10 {
        h.clock.advance(Duration::from_secs(60));
        settle().await;
    }
    assert_eq!(h.record.reads(), 1);
    assert_eq!(h.net.dials(), 0);
    assert_eq!(h.statuses(), ["status:down:no_pc_added"]);

    // A PC was added: the next connect asks again.
    h.record.set(live());
    let task = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("ensure", task).await.expect("the added PC answers");
    wait_for("no band", || h.client.status().band.is_none()).await;
}

#[tokio::test]
async fn an_explicit_close_takes_the_band_away() {
    let h = Harness::new(Current::Absent);
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    h.client.close();
    wait_for("no band", || h.client.status().band.is_none()).await;
    assert_eq!(h.client.state(), ConnectionState::Down);
}

// R20 · ADR-0442 — a cold boot: a window's attach fails before the launch start answered; the band waits for it.
#[tokio::test]
async fn a_cold_boot_shows_no_band_until_the_launch_start_answers() {
    let (h, search) = Harness::held_with_search(Current::Absent);
    search.fail("no daemon exe");
    assert!(joined("a window's attach", h.ensure()).await.is_err());
    wait_for("down", || h.states() == ["state:down"]).await;
    assert!(h.boot_start_held().await);
    assert_eq!(h.statuses(), ["status:down:none"]);

    let launch = h.launch_start();
    h.advance_through_retries(&search).await;
    joined("the launch start", launch).await;
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    assert!(!h.boot_start_held().await);
}

#[tokio::test]
async fn a_refusal_while_the_boot_hold_is_on_shows_when_it_ends() {
    let h = Harness::held(Current::VersionMismatch {
        daemon: PROTOCOL_VERSION - 1,
        pid: 9,
        start_time: 0,
    });
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("down", || h.states() == ["state:down"]).await;
    assert!(h.boot_start_held().await);
    assert_eq!(h.client.status().band, None);
    h.link()
        .end_boot_start_hold("the launch start answered (test)");
    wait_for("band ②", || {
        matches!(h.client.status().band, Some(Band::Version { .. }))
    })
    .await;
}

// ── the volume band (ADR-0399) ─────────────────────────────────────────────────────────────────────

/// The data root the fake drive check names — no file system is touched.
const DRIVE_ROOT: &str = "E:/Engram/data";

const UNPROTECTED: Band = Band::Volume { unreadable: false };
const UNREADABLE: Band = Band::Volume { unreadable: true };

/// The two drive answers that refuse, the band each shows and its status line.
const REFUSING_DRIVES: [(Result<bool, std::io::ErrorKind>, Band, &str); 2] = [
    (Ok(false), UNPROTECTED, "status:down:unprotected_volume"),
    (
        Err(std::io::ErrorKind::PermissionDenied),
        UNREADABLE,
        "status:down:volume_unreadable",
    ),
];

/// A search refused by the drive check on `answer` — what `pc::discovery::ensure_daemon` returns for it.
fn refused_start(answer: Result<bool, std::io::ErrorKind>) -> Result<(), DiscoveryError> {
    Err(
        check_data_dir_volume(std::path::Path::new(DRIVE_ROOT), &FakeVolume::new(answer))
            .expect_err("a refusing drive"),
    )
}

/// Hands one start's search answer to the band as the start does (`StartSteps::volume`), with the place the start took when it
///   began — the ordering rule's own seam, driven without a search.
fn answer_start<T>(
    attempt: Option<(&LinkClient, crate::daemon_client::StartAttempt)>,
    started: &Result<T, DiscoveryError>,
) {
    if let Some((link, attempt)) = attempt {
        link.set_start_refusal(
            attempt,
            started
                .as_ref()
                .err()
                .and_then(DiscoveryError::volume_refusal),
        );
    }
}

impl Harness {
    /// A start beginning now: the link and the start's place in the start-attempt order.
    fn start_now(&self) -> Option<(&LinkClient, crate::daemon_client::StartAttempt)> {
        Some((self.link(), self.link().begin_start_attempt()))
    }

    /// The background retries of the current handle fail `n` more times (no daemon record).
    async fn background_failures(&self, n: usize) {
        let from = self.record.reads();
        self.advance_until("background failed attempts", || {
            self.record.reads() >= from + n
        })
        .await;
    }
}

// A start whose search the drive refuses: the volume band, held through the background retries' failures (each answered as ①),
//   then cleared by a start whose search passes — that start attaches and the link connects.
#[tokio::test]
async fn a_start_refused_by_the_drive_shows_its_cause_through_the_background_retries_until_a_start_passes(
) {
    for (answer, band, line) in REFUSING_DRIVES {
        let (h, search) = Harness::with_search(Current::Absent);
        search.drive_answers(answer);
        let err = joined("the start", h.start(StartOrigin::Request))
            .await
            .expect_err("refused before a spawn");
        assert!(
            err.volume_refusal().is_some() && err.to_string().contains("NTFS drive"),
            "the typed cause and the English text for the log: {err:?}"
        );
        assert_eq!(search.launches(), 0, "refused before a spawn");
        wait_for("the volume band", || h.client.status().band == Some(band)).await;
        h.client.ensure_in_background();
        h.background_failures(5).await;
        assert_eq!(h.client.status().band, Some(band));
        assert!(
            h.statuses().iter().all(|status| status.starts_with(line)),
            "no background failure replaced it: {:?}",
            h.statuses()
        );

        // The Engram folder moved to an NTFS drive: the next start passes and the link connects.
        search.drive_answers(Ok(true));
        let task = h.start(StartOrigin::Request);
        let (endpoint, _) = h.next_link().await;
        endpoint.push(hello());
        joined("the start", task).await.expect("started");
        wait_for("connected", || {
            h.client.state() == ConnectionState::Connected
        })
        .await;
        assert_eq!(h.client.status().band, None);
    }
}

// ADR-0399 · ADR-0442: a drive refusal writes no cause — the volume band is the signal, and its English text must not come back as
//   the cause of a later plain ① (here after a close drops the band and a re-attach fails).
#[tokio::test]
async fn a_drive_refused_start_writes_no_cause_that_a_later_plain_one_could_show() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.drive_answers(Ok(false));
    let err = joined("the start", h.start(StartOrigin::Request))
        .await
        .expect_err("refused before a spawn");
    assert!(err.volume_refusal().is_some(), "{err:?}");
    wait_for("the volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    h.client.close();
    wait_for("no band after the close", || {
        h.client.status().band.is_none()
    })
    .await;
    assert!(joined("re-attach", h.ensure()).await.is_err());
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    assert_eq!(
        h.client.status().cause,
        None,
        "no stale drive text under the plain ①"
    );
}

// A refusal cleared by a start that fails otherwise (here a timeout), before any handle answered: the band leaves the volume cause
//   for ①, so the new start's untyped cause can show again.
#[tokio::test]
async fn a_refusal_cleared_before_any_handle_answered_falls_back_to_band_one() {
    let h = Harness::new(Current::Absent);
    answer_start(h.start_now(), &refused_start(Ok(false)));
    wait_for("the volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    answer_start::<()>(
        h.start_now(),
        &Err(DiscoveryError::Io(
            "timed out waiting for the daemon to start".to_owned(),
        )),
    );
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    assert_eq!(
        h.statuses(),
        [
            "status:down:unprotected_volume",
            "status:down:not_connected"
        ]
    );
}

// A close drops the held refusal, so the next re-add shows ①, not the old volume band.
#[tokio::test]
async fn a_close_drops_the_held_refusal_so_a_re_add_shows_band_one() {
    let h = Harness::new(Current::Absent);
    answer_start(h.start_now(), &refused_start(Ok(false)));
    wait_for("the volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    h.client.close();
    wait_for("no band after the close", || {
        h.client.status().band.is_none()
    })
    .await;

    assert!(joined("re-attach", h.ensure()).await.is_err());
    wait_for("band ①, not the old volume band", || {
        h.client.status().band == BAND_ONE
    })
    .await;
}

// The latest-started attempt wins (ADR-0399), with a close in the same order: a start's search A begins, a close comes, then a
//   newer start is refused and shows its cause; A then passes — its stale clear must not erase the newer cause.
#[tokio::test]
async fn a_newer_starts_refusal_survives_an_older_searchs_stale_clear() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.finds();
    let (entered, release) = search.hold();
    let task = h.start(StartOrigin::Request);
    wait_for("search A started", || entered.try_recv().is_ok()).await;
    h.client.close();
    answer_start(h.start_now(), &refused_start(Ok(false)));
    wait_for("the newer start's volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    release.send(()).expect("search A waits");
    let _ = joined("the start", task).await;
    let_the_actor_run().await;
    assert_eq!(h.client.status().band, Some(UNPROTECTED));
}

// An older attempt's refusal that arrives after a newer attempt's clear is ignored.
#[tokio::test]
async fn an_older_attempts_refusal_after_a_newer_clear_is_ignored() {
    let h = Harness::new(Current::Absent);
    answer_start(h.start_now(), &refused_start(Ok(false)));
    wait_for("the volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    let older = h.start_now();
    let newer = h.start_now();
    answer_start(newer, &Ok(()));
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    answer_start(
        older,
        &refused_start(Err(std::io::ErrorKind::PermissionDenied)),
    );
    let_the_actor_run().await;
    assert_eq!(h.client.status().band, BAND_ONE);
}

// A close while a start's search runs: the search's refusal comes after the close and shows nothing.
#[tokio::test]
async fn a_refusal_from_a_search_a_close_overtook_shows_no_band() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.drive_answers(Ok(false));
    let (entered, release) = search.hold();
    let task = h.start(StartOrigin::Request);
    wait_for("the search started", || entered.try_recv().is_ok()).await;
    h.client.close();
    release.send(()).expect("the search waits");
    assert!(joined("the start", task).await.is_err());
    let_the_actor_run().await;
    assert_eq!(h.client.status().band, None);
    assert!(
        !h.statuses().iter().any(|line| line.contains("volume")),
        "{:?}",
        h.statuses()
    );
}

// A refusal while the link is open cannot describe it — a daemon is up.
#[tokio::test]
async fn a_start_refusal_while_connected_is_not_shown() {
    let h = Harness::new(live());
    let _endpoint = h.connected().await;
    answer_start(h.start_now(), &refused_start(Ok(false)));
    let_the_actor_run().await;
    assert_eq!(h.client.state(), ConnectionState::Connected);
    assert_eq!(h.client.status().band, None);
}

// A connect clears the refusal by itself: no new start here — the attach's background retry finds a daemon and connects.
#[tokio::test]
async fn a_connect_clears_the_drive_cause_without_a_new_attempt() {
    let h = Harness::new(Current::Absent);
    answer_start(h.start_now(), &refused_start(Ok(false)));
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("the volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    h.record.set(live());
    h.advance_until("a dial to the new daemon", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("connected", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    assert_eq!(h.client.status().band, None);
}

// An explicit close hides the volume band like any other.
#[tokio::test]
async fn an_explicit_close_takes_the_volume_band_away() {
    let h = Harness::new(Current::Absent);
    answer_start(h.start_now(), &refused_start(Ok(false)));
    wait_for("the volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    h.client.close();
    wait_for("no band", || h.client.status().band.is_none()).await;
}

// A daemon's refusal is newer than the start refusal and replaces it.
#[tokio::test]
async fn a_daemons_version_refusal_replaces_the_drive_cause() {
    let h = Harness::new(Current::Absent);
    answer_start(h.start_now(), &refused_start(Ok(false)));
    wait_for("the volume band", || {
        h.client.status().band == Some(UNPROTECTED)
    })
    .await;
    h.record.set(Current::VersionMismatch {
        daemon: PROTOCOL_VERSION - 1,
        pid: 9,
        start_time: 0,
    });
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("band ②", || {
        matches!(h.client.status().band, Some(Band::Version { .. }))
    })
    .await;
}

// ADR-0442 — no window ends the cold boot: a window's failed connect or attach keeps the hold; only the launch start does.
#[tokio::test]
async fn a_window_connect_failure_keeps_the_boot_hold() {
    let h = Harness::held(Current::Absent);
    assert!(joined("attach", h.ensure()).await.is_err());
    assert!(joined("connect", h.connect()).await.is_err());
    let_the_actor_run().await;
    assert!(
        h.boot_start_held().await,
        "a window's connect is not the launch start"
    );
    assert_eq!(h.client.status().band, None);
}

// R-h — the first `Connected` of any handle ends the cold boot: a later handle that never connected is not held.
#[tokio::test]
async fn a_link_that_connected_ends_the_boot_hold() {
    let h = Harness::held(live());
    let task = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("attach", task).await.expect("attached");
    assert!(!h.boot_start_held().await, "the cold boot is over");

    h.client.close();
    wait_for("down", || h.client.state() == ConnectionState::Down).await;
    drop(endpoint);
    h.record.set(Current::Absent);
    assert!(joined("a re-add", h.ensure()).await.is_err());
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
}

#[tokio::test]
async fn the_boot_hold_ends_by_itself_60_s_after_construction() {
    let h = Harness::held(Current::Absent);
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("down", || h.states() == ["state:down"]).await;
    h.clock.advance(Duration::from_secs(59));
    let_the_actor_run().await;
    assert_eq!(h.client.status().band, None, "not yet");
    h.clock.advance(Duration::from_secs(1));
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
}

// ADR-0442 — setting `daemon.startOnLaunch` off: no launch start; the hold ends in setup and the link attaches.
#[tokio::test]
async fn with_the_setting_off_the_launch_ends_the_hold_at_once_and_only_attaches() {
    let (h, search) = Harness::held_with_search(Current::Absent);
    h.daemon.attach_at_launch();
    wait_for("band ① without waiting for a start", || {
        h.client.status().band == BAND_ONE
    })
    .await;
    assert!(!h.boot_start_held().await);
    assert_eq!(search.searches(), 0, "no start");
}

// ── the one start (ADR-0442 · ADR-0445) ───────────────────────────────────────────────────────

/// The identity the fake search's launch reports.
const SPAWNED: ProcessIdentity = ProcessIdentity {
    pid: 4242,
    start_time: 777,
};

/// The daemon record the one start's fake search returns, naming [`SPAWNED`] at [`live`]'s address.
fn spawned_info() -> DaemonInfo {
    DaemonInfo {
        pid: SPAWNED.pid,
        host: "127.0.0.1".into(),
        port: 5123,
        protocol_version: PROTOCOL_VERSION,
        start_time: SPAWNED.start_time,
        owner_account: String::new(),
    }
}

/// The one start's search in these tests: a live record is found (no spawn); otherwise it launches through the admission and the
/// launched daemon publishes the record. Counts its searches and launches; can fail, hold, or panic.
struct Search {
    record: Arc<Record>,
    searches: AtomicUsize,
    launches: AtomicUsize,
    fails: Mutex<Option<String>>,
    /// Set: the search first runs the real drive check (ADR-0399) on this fake volume answer.
    drive: Mutex<Option<Result<bool, std::io::ErrorKind>>>,
    /// Set: the next search reports that it started and waits for the release.
    gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    /// Set: the next launch call reports that it began and waits for the release.
    launch_gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    /// Set: the search answers the found daemon whatever the record says.
    finds: AtomicBool,
    panics: AtomicBool,
    /// Cleared: the launched daemon never writes its record within the search.
    publishes: AtomicBool,
    /// Set: the next search, once it launched, reports it and waits for the release before the daemon publishes its record.
    publish_gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl Search {
    fn no_publish(&self) {
        self.publishes.store(false, Ordering::SeqCst);
    }

    fn fail(&self, why: &str) {
        *self.fails.lock().unwrap() = Some(why.to_owned());
    }

    fn drive_answers(&self, answer: Result<bool, std::io::ErrorKind>) {
        *self.drive.lock().unwrap() = Some(answer);
    }

    fn finds(&self) {
        self.finds.store(true, Ordering::SeqCst);
    }

    fn panic_next(&self) {
        self.panics.store(true, Ordering::SeqCst);
    }

    fn hold(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        gate(&self.gate)
    }

    fn hold_launch(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        gate(&self.launch_gate)
    }

    fn hold_publish(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        gate(&self.publish_gate)
    }

    fn searches(&self) -> usize {
        self.searches.load(Ordering::SeqCst)
    }

    fn launches(&self) -> usize {
        self.launches.load(Ordering::SeqCst)
    }
}

fn gate(
    slot: &Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    *slot.lock().unwrap() = Some((entered_tx, release_rx));
    (entered_rx, release_tx)
}

/// Waits at a held gate, if one is set — bounded, so a failing test does not leave a blocked pool thread behind.
fn pass(slot: &Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>) {
    let held = slot.lock().unwrap().take();
    if let Some((entered, release)) = held {
        let _ = entered.send(());
        let _ = release.recv_timeout(Duration::from_secs(10));
    }
}

impl DaemonEnsure for Search {
    fn ensure(
        &self,
        launch: &dyn LaunchGate,
        timeout: Duration,
        _console: bool,
    ) -> Result<DaemonInfo, DiscoveryError> {
        self.searches.fetch_add(1, Ordering::SeqCst);
        pass(&self.gate);
        if self.panics.swap(false, Ordering::SeqCst) {
            panic!("the daemon search panicked (test)");
        }
        if let Some(answer) = *self.drive.lock().unwrap() {
            check_data_dir_volume(std::path::Path::new(DRIVE_ROOT), &FakeVolume::new(answer))?;
        }
        if let Some(why) = self.fails.lock().unwrap().clone() {
            return Err(DiscoveryError::Io(why));
        }
        let published = matches!(*self.record.now.lock().unwrap(), Current::Live(_));
        if published || self.finds.load(Ordering::SeqCst) {
            return Ok(spawned_info());
        }
        launch.launch(&mut || {
            pass(&self.launch_gate);
            self.launches.fetch_add(1, Ordering::SeqCst);
            Ok(Some(SPAWNED))
        })?;
        if !self.publishes.load(Ordering::SeqCst) {
            return Err(DiscoveryError::Timeout(timeout));
        }
        pass(&self.publish_gate);
        self.record.set(live());
        Ok(spawned_info())
    }
}

/// `daemon.json` as the fake search leaves it — the record names [`SPAWNED`] once it is live.
struct RecordFile(Arc<Record>);

impl RecordReader for RecordFile {
    fn read(&self) -> RecordRead {
        if self.0.start_reads_busy.load(Ordering::SeqCst) {
            return RecordRead::Busy;
        }
        match *self.0.now.lock().unwrap() {
            Current::Live(_) => RecordRead::Bytes(spawned_info().to_json_pretty().unwrap()),
            _ => RecordRead::Absent,
        }
    }

    fn read_token(&self) -> Option<Secret> {
        Some(Secret::new(TOKEN))
    }
}

/// Every process is alive.
struct AllAlive;

impl TargetProcess for AllAlive {
    fn presence(&self, _pid: u32, _start_time: u64) -> Presence {
        Presence::Alive
    }

    fn terminate_if_same(&self, _pid: u32, _start_time: u64) -> std::io::Result<bool> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

impl Harness {
    /// A client whose one start searches with [`Search`].
    fn with_search(now: Current) -> (Self, Arc<Search>) {
        let net = MemoryNetwork::new();
        let clock = ManualClock::new();
        let record = Record::new(now);
        let events = Arc::new(RecordingEvents::default());
        let refusals = Arc::new(RecordingRefusals::new());
        let search = Arc::new(Search {
            record: record.clone(),
            searches: AtomicUsize::new(0),
            launches: AtomicUsize::new(0),
            fails: Mutex::new(None),
            drive: Mutex::new(None),
            gate: Mutex::new(None),
            launch_gate: Mutex::new(None),
            finds: AtomicBool::new(false),
            panics: AtomicBool::new(false),
            publishes: AtomicBool::new(true),
            publish_gate: Mutex::new(None),
        });
        let daemon = Arc::new(LocalDaemon::new_on_link(
            Handle::current(),
            net.dialer(),
            record.clone(),
            clock.handle(),
            events.clone(),
            events.clone(),
            refusals.clone(),
            crate::pc::daemon::shutdown::inert_ports(net.dialer()),
            StartPorts {
                ensure: search.clone(),
                reader: Arc::new(RecordFile(record.clone())),
                process: Arc::new(AllAlive),
            },
        ));
        (
            Self {
                net,
                clock,
                record,
                events,
                refusals,
                client: daemon.client().clone(),
                daemon,
            },
            search,
        )
    }

    fn held_with_search(now: Current) -> (Self, Arc<Search>) {
        let (h, search) = Self::with_search(now);
        h.daemon.hold_bands_for_boot_start();
        (h, search)
    }

    /// One start with its token taken here, on the calling thread.
    fn start(&self, origin: StartOrigin) -> JoinHandle<Result<DaemonInfo, DiscoveryError>> {
        let daemon = self.daemon.clone();
        let token = daemon.start_token();
        tokio::spawn(async move { daemon.start(token, origin, SpawnOptions::default()).await })
    }

    fn launch_start(&self) -> JoinHandle<()> {
        let daemon = self.daemon.clone();
        let token = daemon.start_token();
        tokio::spawn(async move { daemon.launch_start(token).await })
    }

    /// Moves the clock through the launch start's retry gaps, one gap once its sleep is armed.
    /// ★Waits for the gap's own sleep, not any sleeper★ — the boot hold's timer sleeps on the same clock, and `searches` counts up
    /// before the gap is armed; advancing then would be lost.
    async fn advance_through_retries(&self, search: &Search) {
        for (n, gap) in LAUNCH_RETRY_GAPS.iter().enumerate() {
            wait_for("the next attempt's gap", || {
                search.searches() == n + 1 && self.clock.sleeper_due_in(*gap)
            })
            .await;
            self.clock.advance(*gap);
        }
    }
}

// ADR-0442 — one start at a time process-wide: the second waits, then finds the daemon the first published and attaches.
#[tokio::test]
async fn two_concurrent_starts_spawn_once_and_the_second_attaches() {
    let (h, search) = Harness::with_search(Current::Absent);
    let (entered, release) = search.hold();
    let first = h.start(StartOrigin::Launch);
    wait_for("the first search started", || entered.try_recv().is_ok()).await;
    let second = h.start(StartOrigin::Tray);
    let_the_actor_run().await;
    assert_eq!(search.searches(), 1, "the second waits for the first");
    release.send(()).unwrap();
    wait_for("the second search found the daemon", || {
        search.searches() == 2 && h.net.open_endpoints() > 0
    })
    .await;
    let_the_actor_run().await;
    assert!(
        !second.is_finished(),
        "the second answers only once its attach answered"
    );
    // ADR-0442: each start attaches, and a second attach before the first connected re-adds the handle — serve every link. The
    //   re-add closes the first supervisor, which may already have dialed: if it closes before writing Auth, that link is skipped (at most one).
    let (_served, skipped) = h
        .serve_links_until("the starts answered", || {
            first.is_finished() && second.is_finished()
        })
        .await;
    assert!(
        skipped <= 1,
        "only the replaced handle's dial is abandoned: {skipped}"
    );
    joined("the first start", first).await.expect("spawned");
    joined("the second start", second).await.expect("attached");
    assert_eq!(
        h.client.state(),
        ConnectionState::Connected,
        "the second start answered with the link up"
    );
    assert_eq!(search.searches(), 2);
    assert_eq!(search.launches(), 1, "one spawn");
}

/// The memory network with its first dial held: that dial opens its link, reports it, then waits for the release — a dial in flight
///   that a re-add can close.
struct GatedDial {
    net: MemoryNetwork,
    gate: Mutex<Option<(mpsc::Sender<()>, oneshot::Receiver<()>)>>,
}

impl Dialer for GatedDial {
    fn dial(
        &self,
        addr: &Address,
    ) -> BoxFuture<'_, Result<(Box<dyn LinkTx>, Box<dyn LinkRx>), DialFailure>> {
        let held = self.gate.lock().unwrap().take();
        let opening = self.net.dial(addr);
        Box::pin(async move {
            let link = opening.await;
            if let Some((entered, release)) = held {
                let _ = entered.send(());
                let _ = release.await;
            }
            link
        })
    }
}

// ADR-0442 — a re-add closes the first supervisor while its dial is in flight: that link never gets Auth, and both connects answer
//   on the new handle's link.
#[tokio::test]
async fn a_re_add_during_the_first_dial_abandons_that_link_and_both_connects_answer_on_the_new_one()
{
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = oneshot::channel();
    let gate = Mutex::new(Some((entered_tx, release_rx)));
    let h = Harness::with_dialer(live(), |net| {
        Arc::new(GatedDial {
            net: net.clone(),
            gate,
        })
    });
    let first = h.connect();
    wait_for("the first dial opened its link", || {
        entered.try_recv().is_ok()
    })
    .await;
    let replaced = h.current_handle().await;
    let second = h.connect();
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.current_handle().await == replaced {
        assert!(
            Instant::now() < deadline,
            "not reached within 10 s: the second connect re-added"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    // The closed supervisor may have dropped the held dial already — the release then has no receiver.
    let _ = release.send(());
    wait_for("the replaced handle ended", || {
        h.link().dialer.registered() == 1
    })
    .await;
    let_the_actor_run().await;
    assert!(
        !first.is_finished() && !second.is_finished(),
        "no connect answers before the new handle's link is up"
    );
    let (served, skipped) = h
        .serve_links_until("both connects answered", || {
            first.is_finished() && second.is_finished()
        })
        .await;
    assert_eq!(skipped, 1, "the replaced handle's link");
    assert_eq!(served.len(), 1, "the new handle's link");
    joined("the first connect", first)
        .await
        .expect("answered by the new handle");
    joined("the second connect", second)
        .await
        .expect("connected");
    assert_eq!(h.client.state(), ConnectionState::Connected);
}

#[tokio::test]
async fn next_live_link_skips_a_link_whose_client_left_without_a_frame_and_serves_the_next() {
    let h = Harness::new(live());
    // What a closed supervisor leaves: a dialed link whose client end drops before any frame.
    drop(h.net.dial(&Address::new("mem")).await.expect("dialed"));
    let task = h.connect();
    assert!(h.next_live_link().await.is_none(), "the abandoned link");
    let (endpoint, auth) = h.next_live_link().await.expect("the connect's link");
    assert!(auth.contains(TOKEN), "the record's credential");
    endpoint.push(hello());
    joined("connect", task).await.expect("connected");
}

// ADR-0442 — a start whose caller stopped waiting keeps the serialization and `Starting` until its search returns: no second start
//   searches beside it, so no second daemon is spawned.
#[tokio::test]
async fn a_dropped_start_keeps_the_serialization_and_starting_until_its_search_returns() {
    let (h, search) = Harness::with_search(Current::Absent);
    let op = h.daemon.daemon_op();
    let (entered, release) = search.hold();
    let first = h.start(StartOrigin::Request);
    wait_for("the first search started", || entered.try_recv().is_ok()).await;
    first.abort();
    wait_for("the first start's future dropped", || first.is_finished()).await;
    assert_eq!(op.borrow().op, DaemonOp::Starting, "its search still runs");
    let second = h.start(StartOrigin::Tray);
    let_the_actor_run().await;
    assert_eq!(
        search.searches(),
        1,
        "the second waits for the dropped start's search"
    );
    release.send(()).unwrap();
    // The first search spawns and publishes; the second finds that daemon and attaches.
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("the second start", second).await.expect("attached");
    assert_eq!(search.searches(), 2);
    assert_eq!(search.launches(), 1, "one spawn");
    assert_eq!(op.borrow().op, DaemonOp::Idle);
}

// ADR-0442 — `Starting` shows from the token, taken on the dispatching thread, and ends with the search, on success and on failure.
#[tokio::test]
async fn starting_shows_from_the_token_and_ends_with_the_search() {
    let (h, search) = Harness::with_search(live());
    let op = h.daemon.daemon_op();
    assert_eq!(op.borrow().op, DaemonOp::Idle);
    let token = h.daemon.start_token();
    assert_eq!(op.borrow().op, DaemonOp::Starting, "before any worker runs");
    let daemon = h.daemon.clone();
    let ok = tokio::spawn(async move {
        daemon
            .start(token, StartOrigin::Tray, SpawnOptions::default())
            .await
    });
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("start", ok).await.expect("found");
    assert_eq!(op.borrow().op, DaemonOp::Idle, "after a success");

    search.fail("cannot write to the data folder");
    let failed = h.start(StartOrigin::Request);
    assert_eq!(op.borrow().op, DaemonOp::Starting);
    assert!(joined("start", failed).await.is_err());
    assert_eq!(op.borrow().op, DaemonOp::Idle, "after a failure");
}

// ADR-0444 — a search that found its daemon publishes it to the op watch (the tray marks it alive before `Starting` ends); a failed
//   one publishes nothing.
#[tokio::test]
async fn a_start_that_found_its_daemon_publishes_it_and_a_failed_one_does_not() {
    let (h, search) = Harness::with_search(live());
    let op = h.daemon.daemon_op();
    assert_eq!(op.borrow().last_found, None);
    let ok = h.start(StartOrigin::Tray);
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("start", ok).await.expect("found");
    let found = op.borrow().last_found;
    assert_eq!(
        found.map(|found| (found.seq, found.daemon)),
        Some((1, SPAWNED))
    );

    search.fail("cannot write to the data folder");
    assert!(joined("start", h.start(StartOrigin::Request))
        .await
        .is_err());
    assert_eq!(
        op.borrow().last_found,
        found,
        "a failed start publishes nothing"
    );
}

// ADR-0442 · ADR-0445 — the launch start makes 4 attempts 150 · 300 · 600 ms apart, each through the admission.
#[tokio::test]
async fn the_launch_start_retries_four_times_150_300_600_ms_apart() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.fail("no daemon exe");
    let launch = h.launch_start();
    for (n, gap) in LAUNCH_RETRY_GAPS.iter().enumerate() {
        wait_for(&format!("attempt {}'s {gap:?} gap", n + 1), || {
            search.searches() == n + 1 && h.clock.sleeper_due_in(*gap)
        })
        .await;
        h.clock.advance(*gap - Duration::from_millis(1));
        let_the_actor_run().await;
        assert_eq!(search.searches(), n + 1, "not before its gap");
        h.clock.advance(Duration::from_millis(1));
    }
    joined("the launch start", launch).await;
    assert_eq!(search.searches(), 4);
    assert_eq!(h.daemon.daemon_op().borrow().op, DaemonOp::Idle);
}

#[tokio::test]
async fn the_launch_start_stops_retrying_once_the_admission_closed() {
    let (h, search) = Harness::with_search(Current::Absent);
    assert_eq!(h.daemon.launch_admission().close(), 0);
    joined("the launch start", h.launch_start()).await;
    assert_eq!(search.searches(), 0, "refused before its first search");
    assert_eq!(search.launches(), 0);
}

// ADR-0445 — an attempt that fails before the launch call (no daemon exe) is not run again once Quit closed the admission in the gap.
#[tokio::test]
async fn the_launch_start_makes_no_attempt_after_the_admission_closed_in_a_gap() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.fail("no daemon exe");
    let launch = h.launch_start();
    wait_for("the first attempt's gap", || {
        search.searches() == 1 && h.clock.sleeper_due_in(LAUNCH_RETRY_GAPS[0])
    })
    .await;
    h.daemon.launch_admission().close();
    h.clock.advance(LAUNCH_RETRY_GAPS[0]);
    joined("the launch start", launch).await;
    assert_eq!(search.searches(), 1, "no attempt after the close");
    assert_eq!(search.launches(), 0);
}

// ADR-0445 — every queue point passes the admission: a start queued behind the serialization when Quit closes it spawns nothing.
#[tokio::test]
async fn a_start_queued_behind_another_spawns_nothing_after_the_admission_closed() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.fail("the first start fails");
    let (entered, release) = search.hold();
    let first = h.start(StartOrigin::Launch);
    wait_for("the first search started", || entered.try_recv().is_ok()).await;
    let queued = h.start(StartOrigin::Tray);
    h.daemon.launch_admission().close();
    *search.fails.lock().unwrap() = None;
    release.send(()).unwrap();
    assert!(joined("the first start", first).await.is_err());
    let err = joined("the queued start", queued)
        .await
        .expect_err("refused");
    assert!(matches!(err, DiscoveryError::LaunchClosed), "{err:?}");
    assert_eq!(search.launches(), 0);
    assert!(h.daemon.launch_admission().unpublished().is_empty());
}

// ADR-0445 — a launch admitted before Quit closes the admission is counted until it returns, then its identity is recorded.
#[tokio::test]
async fn a_launch_admitted_before_the_close_is_waited_for_and_its_identity_recorded() {
    let (h, search) = Harness::with_search(Current::Absent);
    // Not published: the launched daemon has not written its record by the end of the search.
    search.no_publish();
    let (began, release) = search.hold_launch();
    let task = h.start(StartOrigin::Launch);
    wait_for("the launch call began", || began.try_recv().is_ok()).await;
    let admission = h.daemon.launch_admission();
    assert_eq!(admission.close(), 1, "one launch in flight");
    let waiter = {
        let daemon = h.daemon.clone();
        tokio::task::spawn_blocking(move || daemon.launch_admission().wait_launches_ended())
    };
    let_the_actor_run().await;
    assert!(!waiter.is_finished(), "Quit waits for the launch call");
    release.send(()).unwrap();
    joined("Quit's wait", waiter).await;
    assert_eq!(
        h.daemon.launch_admission().unpublished(),
        [SPAWNED],
        "recorded before the count dropped"
    );
    assert!(
        joined("start", task).await.is_err(),
        "the record never came"
    );
    assert_eq!(search.launches(), 1);
}

// ADR-0445 · ADR-0551 — Quit's daemon half on the `LocalDaemon`: it closes the admission, waits for the launch call in flight and only
//   then stops.
#[tokio::test]
async fn quit_waits_for_a_start_in_flight_before_its_stop() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.no_publish();
    let (began, release) = search.hold_launch();
    let start = h.start(StartOrigin::Launch);
    wait_for("the launch call began", || began.try_recv().is_ok()).await;
    let op = h.daemon.daemon_op();
    let quit = {
        let daemon = h.daemon.clone();
        tokio::task::spawn_blocking(move || {
            crate::pc::app_exit::stop_before_exit(Some(daemon.as_ref()))
        })
    };
    wait_for("Quit closed the admission", || {
        matches!(
            h.daemon.launch_admission().launch(&mut || Ok(None)),
            Err(DiscoveryError::LaunchClosed)
        )
    })
    .await;
    let_the_actor_run().await;
    assert!(!quit.is_finished(), "Quit waits for the launch call");
    assert_eq!(op.borrow().last_stop, None, "no stop before it");

    release.send(()).unwrap();
    assert_eq!(
        joined("Quit", quit).await,
        Some(crate::pc::daemon::shutdown::StopOutcome::NoTarget)
    );
    assert!(op.borrow().last_stop.is_some(), "stopped after it");
    assert!(joined("start", start).await.is_err());
}

// ADR-0445 — a spawned identity stays not-published until the record names it.
#[tokio::test]
async fn a_spawned_identity_is_kept_until_the_record_names_it() {
    let (h, search) = Harness::with_search(Current::Absent);
    let (launched, publish) = search.hold_publish();
    let task = h.start(StartOrigin::Launch);
    wait_for("launched, not published yet", || {
        launched.try_recv().is_ok()
    })
    .await;
    assert_eq!(
        h.daemon.launch_admission().unpublished(),
        [SPAWNED],
        "kept while no record names it"
    );
    publish.send(()).unwrap();
    // The start's attach dials only after its search ended — no link has connected yet.
    let (endpoint, _) = h.next_link().await;
    assert!(
        h.daemon.launch_admission().unpublished().is_empty(),
        "the record names the spawned daemon"
    );
    endpoint.push(hello());
    joined("start", task).await.expect("spawned and published");
    assert_eq!(search.launches(), 1);
}

// ADR-0445 — a daemon whose search gave up (timed out) and that published later is settled when the link attaches to it, from the
//   record the dial read — a read of `daemon.json` after the connect (busy here) has no say — before the link shows `Connected`.
#[tokio::test]
async fn a_daemon_published_after_its_search_gave_up_is_settled_when_the_link_attaches() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.no_publish();
    assert!(
        joined("start", h.start(StartOrigin::Request))
            .await
            .is_err(),
        "the search timed out"
    );
    assert_eq!(h.daemon.launch_admission().unpublished(), [SPAWNED]);
    // Read at the moment `Connected` is published — a Quit that sees the link connected must not find the attached daemon in the list.
    let at_connected = Arc::new(Mutex::new(None));
    {
        let daemon = h.daemon.clone();
        let at_connected = at_connected.clone();
        h.events.then_on_connected(move || {
            *at_connected.lock().unwrap() = Some(daemon.launch_admission().unpublished());
        });
    }
    h.record.start_reads_busy.store(true, Ordering::SeqCst);
    h.record.set(live());
    let attach = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    joined("attach", attach).await.expect("attached");
    assert_eq!(
        *at_connected.lock().unwrap(),
        Some(Vec::new()),
        "settled before `Connected` was published"
    );
}

// ADR-0442 · ADR-0445 — the tray's path: `start_blocking` on a blocking worker, its token taken on the dispatching thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tray_start_on_a_blocking_worker_spawns_and_attaches() {
    let (h, search) = Harness::with_search(Current::Absent);
    let tray = tray_start(&h);
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    let info = joined("the tray start", tray).await.expect("spawned");
    assert_eq!(info.pid, SPAWNED.pid);
    assert_eq!(search.launches(), 1);
    assert_eq!(h.client.state(), ConnectionState::Connected);
    assert_eq!(h.daemon.daemon_op().borrow().op, DaemonOp::Idle);
}

// ADR-0445 — a tray start queued on its blocking worker behind another start's search is refused once Quit closed the admission.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tray_start_queued_on_a_blocking_worker_is_refused_after_the_close() {
    let (h, search) = Harness::with_search(Current::Absent);
    search.fail("the first start fails");
    let (entered, release) = search.hold();
    let first = h.start(StartOrigin::Launch);
    wait_for("the first search started", || entered.try_recv().is_ok()).await;
    let queued = tray_start(&h);
    let_the_actor_run().await;
    assert!(!queued.is_finished(), "queued behind the first search");
    h.daemon.launch_admission().close();
    *search.fails.lock().unwrap() = None;
    release.send(()).unwrap();
    assert!(joined("the first start", first).await.is_err());
    let err = joined("the queued tray start", queued)
        .await
        .expect_err("refused");
    assert!(matches!(err, DiscoveryError::LaunchClosed), "{err:?}");
    assert_eq!(search.searches(), 1, "the refused start never searched");
    assert_eq!(search.launches(), 0);
}

/// A tray start as `pc::tray::spawn_daemon_action` runs it: the token on this thread, `start_blocking` on a blocking worker.
fn tray_start(h: &Harness) -> JoinHandle<Result<DaemonInfo, DiscoveryError>> {
    let daemon = h.daemon.clone();
    let token = daemon.start_token();
    tokio::task::spawn_blocking(move || daemon.start_blocking(token, StartOrigin::Tray))
}

// ── the start failure cause (ADR-0442 · ADR-0134 decision 4) ─────────────────────────────────

#[tokio::test]
async fn a_start_failure_cause_reaches_the_status_with_state_and_band_unchanged() {
    let (h, search) = Harness::with_search(Current::Absent);
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    search.fail("cannot write to the data folder");
    assert!(joined("start", h.start(StartOrigin::Request))
        .await
        .is_err());
    wait_for("the cause", || h.client.status().cause.is_some()).await;
    assert_eq!(
        h.client.status(),
        ConnectionStatus {
            state: ConnectionState::Down,
            band: BAND_ONE,
            cause: Some("io: cannot write to the data folder".to_owned()),
        }
    );
    assert_eq!(
        h.statuses(),
        [
            "status:down:not_connected",
            "status:down:not_connected:io: cannot write to the data folder"
        ],
        "a second emit with the same state and band"
    );
}

#[tokio::test]
async fn a_new_start_attempt_clears_the_cause_and_a_connect_clears_it_too() {
    let (h, search) = Harness::with_search(Current::Absent);
    assert!(joined("attach", h.ensure()).await.is_err());
    search.fail("first cause");
    assert!(joined("start", h.start(StartOrigin::Request))
        .await
        .is_err());
    wait_for("the cause", || h.client.status().cause.is_some()).await;
    let (entered, release) = search.hold();
    let next = h.start(StartOrigin::Request);
    wait_for("the next search started", || entered.try_recv().is_ok()).await;
    wait_for("the cause cleared", || h.client.status().cause.is_none()).await;
    release.send(()).unwrap();
    assert!(joined("start", next).await.is_err());
    wait_for("the cause again", || h.client.status().cause.is_some()).await;

    h.record.set(live());
    h.advance_until("a dial to the new daemon", || h.net.open_endpoints() > 0)
        .await;
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("connected", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    assert_eq!(
        h.client.status().cause,
        None,
        "a link that connects clears it"
    );
}

// ADR-0442 — a refusal (here ②) ends a failed start's cause: the plain ① of the re-add that follows carries none.
#[tokio::test]
async fn a_refusal_ends_a_failed_starts_cause_and_a_later_plain_one_carries_none() {
    let (h, search) = Harness::with_search(Current::VersionMismatch {
        daemon: PROTOCOL_VERSION - 1,
        pid: 9,
        start_time: 0,
    });
    search.fail("protocol version mismatch");
    assert!(joined("start", h.start(StartOrigin::Request))
        .await
        .is_err());
    assert!(joined("attach", h.ensure()).await.is_err());
    wait_for("band ②", || {
        matches!(h.client.status().band, Some(Band::Version { .. }))
    })
    .await;
    assert_eq!(h.client.status().cause, None, "② carries no cause");
    h.record.set(Current::Absent);
    assert!(joined("the re-add", h.ensure()).await.is_err());
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    assert_eq!(h.client.status().cause, None, "no stale cause");
}

// The cause is written before the launch start ends the hold, so the first band after the hold carries it.
#[tokio::test]
async fn the_first_band_after_a_failed_launch_start_carries_its_cause() {
    let (h, search) = Harness::held_with_search(Current::Absent);
    search.fail("cannot write to the data folder");
    let launch = h.launch_start();
    h.advance_through_retries(&search).await;
    joined("the launch start", launch).await;
    wait_for("band ①", || h.client.status().band == BAND_ONE).await;
    assert_eq!(
        h.statuses(),
        ["status:down:not_connected:io: cannot write to the data folder"],
        "no band without its cause"
    );
}

// ADR-0442 — no window path spawns: connect, ensure and the link's redials never search.
#[tokio::test]
async fn no_window_path_runs_the_start() {
    let (h, search) = Harness::with_search(Current::Absent);
    assert!(joined("connect", h.connect()).await.is_err());
    assert!(joined("ensure", h.ensure()).await.is_err());
    h.advance_until("five failed redials", || h.record.reads() >= 5)
        .await;
    assert_eq!(search.searches(), 0);
}

// ── launch reply deadlines (ADR-0369) ───────────────────────────────────────────────────────────

/// Moves the manual clock by `by` in steps under the idle limit; the daemon side sends a keepalive after each, as a
/// live daemon answers the shell's pings — so a long wait does not drop the link for silence.
async fn advance_keeping_alive(h: &Harness, endpoint: &MemoryEndpoint, by: Duration) {
    let step = Duration::from_secs(20);
    assert!(step * 2 < link_policy().idle_timeout);
    let mut left = by;
    while !left.is_zero() {
        let now = left.min(step);
        h.clock.advance(now);
        endpoint.push(Frame::Keepalive);
        tokio::time::sleep(Duration::from_millis(20)).await;
        left -= now;
    }
}

impl Harness {
    /// Reads what the shell writes on `endpoint` until a command matches `wanted`, and returns it (the ones before it
    /// are skipped).
    async fn command_until(
        &self,
        endpoint: &MemoryEndpoint,
        wanted: impl Fn(&AgentCommand) -> bool,
    ) -> AgentCommand {
        loop {
            for cmd in self.commands(endpoint, 1).await {
                if wanted(&cmd) {
                    return cmd;
                }
            }
        }
    }
}

/// A shell round trip from one sender, its failure as text.
type Sent = JoinHandle<Result<(), String>>;

/// `Spawn` · `SpawnByCwd` · `SpawnProfile` wait the launch deadline from every sender — the typed `send_command`
/// (`agent_spawn`), the webview/bus spawner (`DaemonSpawner`) and the webview's forward (`forward_to_daemon`) — while
/// every other request keeps the shared 30 s, a bus envelope included even when it names a launch verb (the shell
/// learns only the library file writes' class — the next test). Each expiry reports its own wait.
#[tokio::test]
async fn launch_requests_wait_the_launch_deadline_from_every_sender_and_every_other_request_keeps_30_s(
) {
    use crate::commands::agent::forward_to_daemon;
    use crate::commands::layout::DaemonSpawner;
    use crate::daemon_client::link::errors::reply_timeout_text;
    use crate::layout::AgentSpawner;

    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let forward = |cmd: AgentCommand| -> Sent {
        let client = h.client.clone();
        let cmd = serde_json::to_value(cmd).unwrap();
        tokio::spawn(async move { forward_to_daemon(&client, cmd, None).await.map(|_| ()) })
    };
    let typed_spawn: Sent = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::Spawn {
                    profile_id: uuid::Uuid::new_v4(),
                    request_id: RequestId::new(),
                })
                .await
                .map(|_| ())
        })
    };
    let spawner: Sent = {
        let client = h.client.clone();
        tokio::spawn(async move {
            DaemonSpawner {
                client: &client,
                delivery: engram_dashboard_protocol::SpawnDelivery::PopupAcknowledged,
            }
            .spawn_by_cwd("C:/work".into(), None)
            .await
            .map(|_| ())
            .map_err(|refusal| refusal.message)
        })
    };
    let launches = [
        ("send_command Spawn", typed_spawn),
        ("DaemonSpawner SpawnByCwd", spawner),
        (
            "forward SpawnByCwd",
            forward(AgentCommand::SpawnByCwd {
                cwd: "C:/work".into(),
                launch: None,
                request_id: RequestId::new(),
                delivery: engram_dashboard_protocol::SpawnDelivery::PopupAcknowledged,
            }),
        ),
        (
            "forward SpawnProfile",
            forward(AgentCommand::SpawnProfile {
                profile_id: uuid::Uuid::new_v4(),
                resume: false,
                request_id: RequestId::new(),
            }),
        ),
    ];
    let (_, envelope) = command_request("agent.spawn");
    let envelope = match envelope {
        AgentEvent::CommandRequest { envelope } => envelope,
        other => panic!("{other:?}"),
    };
    let ordinary = [
        ("forward ListAgents", forward(list())),
        (
            "forward Command envelope",
            forward(AgentCommand::Command { envelope }),
        ),
    ];
    let sent = h.commands(&endpoint, launches.len() + ordinary.len()).await;
    assert_eq!(sent.len(), launches.len() + ordinary.len(), "{sent:?}");

    advance_keeping_alive(&h, &endpoint, REQUEST_TIMEOUT + Duration::from_secs(1)).await;
    for (sender, task) in ordinary {
        assert_eq!(
            joined(sender, task).await,
            Err(reply_timeout_text(REQUEST_TIMEOUT)),
            "{sender}"
        );
    }
    for (sender, task) in &launches {
        assert!(
            !task.is_finished(),
            "{sender} waits past the shared timeout"
        );
    }
    assert_eq!(h.peer_state(), Some(PeerState::Live), "the link stays up");

    let elapsed = REQUEST_TIMEOUT + Duration::from_secs(1);
    advance_keeping_alive(
        &h,
        &endpoint,
        LAUNCH_CALLER_WAIT - elapsed - Duration::from_secs(1),
    )
    .await;
    for (sender, task) in &launches {
        assert!(!task.is_finished(), "{sender}: not before its own deadline");
    }
    advance_keeping_alive(&h, &endpoint, Duration::from_secs(1)).await;
    for (sender, task) in launches {
        assert_eq!(
            joined(sender, task).await,
            Err(reply_timeout_text(LAUNCH_CALLER_WAIT)),
            "{sender} — the expiry reports the launch wait, not the shared one"
        );
    }
}

/// [`advance_keeping_alive`] for a current_thread test, acknowledged instead of slept: each step returns once the link
/// supervisor has read the daemon's keepalive and parked again on its one timer on the clock (`h.clock.sleepers() == 1`).
/// The move drops the supervisor's timer if it came due; the supervisor arms the next one only after it has run
/// everything due by the new time — the reply deadlines included — and a timer that did not come due means nothing of
/// its was due. One `yield_now` then lets a request task the step answered finish: on the current_thread runtime a task
/// woken before the yield is polled before the yielding one resumes. No real time passes.
async fn advance_acknowledged(h: &Harness, endpoint: &MemoryEndpoint, by: Duration) {
    use engram_dashboard_transport::testing::settle_until;

    let parked = || h.clock.sleepers() == 1;
    let step = Duration::from_secs(20);
    assert!(step * 2 < link_policy().idle_timeout);
    settle_until("the link supervisor parked", parked).await;
    let mut left = by;
    while !left.is_zero() {
        let now = left.min(step);
        h.clock.advance(now);
        endpoint.push(Frame::Keepalive);
        settle_until("the link supervisor acknowledged the step", || {
            endpoint.unread() == 0 && parked()
        })
        .await;
        tokio::task::yield_now().await;
        left -= now;
    }
}

/// The bus envelopes of the library file writes (`LAUNCH_CLASS_ENVELOPES`) wait the launch deadline from the webview's
/// forward, while a library read (`library.listTrash`) keeps the shared 30 s — a slow cross-volume move is not cut off
/// at 30 s while the daemon still runs it: its reply past 30 s is the answer, and with none the wait ends at the launch
/// deadline.
// ADR-0419
#[tokio::test]
async fn the_library_file_write_envelopes_wait_the_launch_deadline_and_a_library_read_keeps_30_s() {
    use crate::commands::agent::forward_to_daemon;
    use crate::daemon_client::link::errors::reply_timeout_text;
    use crate::daemon_client::LAUNCH_CLASS_ENVELOPES;

    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let forward = |name: &str| {
        let (request_id, request) = command_request(name);
        let AgentEvent::CommandRequest { envelope } = request else {
            panic!("{request:?}");
        };
        let cmd = serde_json::to_value(AgentCommand::Command { envelope }).unwrap();
        let client = h.client.clone();
        let task = tokio::spawn(async move { forward_to_daemon(&client, cmd, None).await });
        (request_id, task)
    };
    let writes: Vec<_> = LAUNCH_CLASS_ENVELOPES
        .iter()
        .map(|name| (*name, forward(name).1))
        .collect();
    let read = forward("library.listTrash").1;
    let (slow_id, slow) = forward("library.move");
    let sent = h.commands(&endpoint, writes.len() + 2).await;
    assert_eq!(sent.len(), writes.len() + 2, "{sent:?}");

    advance_acknowledged(&h, &endpoint, REQUEST_TIMEOUT + Duration::from_secs(1)).await;
    assert_eq!(
        joined("library.listTrash", read).await.map(|_| ()),
        Err(reply_timeout_text(REQUEST_TIMEOUT))
    );
    for (name, task) in &writes {
        assert!(!task.is_finished(), "{name} waits past the shared timeout");
    }
    assert!(
        !slow.is_finished(),
        "the slow move waits past the shared timeout"
    );

    let reply =
        serde_json::to_value(BusReply::ok(slow_id, serde_json::json!({ "moved": 1 }))).unwrap();
    let answer = AgentEvent::CommandReply {
        reply: serde_json::value::RawValue::from_string(reply.to_string()).unwrap(),
    };
    endpoint.push(text(&answer));
    let mut expected = serde_json::to_value(&answer).unwrap();
    expected["CommandReply"]["socket_epoch"] = usage_socket(&h.client).into();
    assert_eq!(
        joined("the slow move", slow).await,
        Ok(Some(expected)),
        "a reply past 30 s is the answer"
    );

    let elapsed = REQUEST_TIMEOUT + Duration::from_secs(1);
    advance_acknowledged(
        &h,
        &endpoint,
        LAUNCH_CALLER_WAIT - elapsed - Duration::from_secs(1),
    )
    .await;
    for (name, task) in &writes {
        assert!(!task.is_finished(), "{name}: not before the launch wait");
    }
    advance_acknowledged(&h, &endpoint, Duration::from_secs(1)).await;
    for (name, task) in writes {
        assert_eq!(
            joined(name, task).await.map(|_| ()),
            Err(reply_timeout_text(LAUNCH_CALLER_WAIT)),
            "{name} — the expiry reports the launch wait"
        );
    }
}

/// A forwarded activation the daemon refuses with block reasons or a created-asleep id goes up to the webview as the
/// daemon's `Error` event with those fields and the request's id, so the webview's reader gets them; a refusal without
/// them stays the invoke failure with the daemon's text.
// ADR-0348
#[tokio::test]
async fn the_forward_passes_a_structured_launch_refusal_up_as_the_error_event() {
    use crate::commands::agent::forward_to_daemon;

    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let forward = || {
        let client = h.client.clone();
        let cmd = serde_json::to_value(AgentCommand::SpawnProfile {
            profile_id: uuid::Uuid::new_v4(),
            resume: false,
            request_id: RequestId::new(),
        })
        .unwrap();
        tokio::spawn(async move { forward_to_daemon(&client, cmd, None).await })
    };
    let request_of = |cmd: AgentCommand| match cmd {
        AgentCommand::SpawnProfile { request_id, .. } => request_id,
        other => panic!("expected SpawnProfile, got {other:?}"),
    };
    let blocked = serde_json::json!({ "reasons": [{ "kind": "broken", "code": "yaml-syntax" }] })
        .as_object()
        .cloned();
    let created = AgentId::new_v4();

    for (launch_blocked, created_agent_id) in [
        (blocked.clone(), None),
        (None, Some(created)),
        (blocked.clone(), Some(created)),
    ] {
        let task = forward();
        let rid = request_of(h.command(&endpoint).await);
        let refusal = AgentEvent::Error {
            request_id: Some(rid),
            message: "launch refused".into(),
            launch_blocked,
            created_agent_id,
        };
        endpoint.push(text(&refusal));
        assert_eq!(
            joined("structured refusal", task).await,
            Ok(Some(serde_json::to_value(&refusal).unwrap()))
        );
    }

    let task = forward();
    let rid = request_of(h.command(&endpoint).await);
    endpoint.push(text(&AgentEvent::Error {
        request_id: Some(rid),
        message: "no such agent".into(),
        launch_blocked: None,
        created_agent_id: None,
    }));
    assert_eq!(
        joined("plain refusal", task).await,
        Err("no such agent".to_owned())
    );
}

/// The webview's forward shows each activation's reply to the block-reason store it is given: a block keeps that agent's
/// rows, a later start of it clears them; a forward given no store (`None`) keeps nothing.
#[tokio::test]
async fn the_forward_keeps_a_screen_launchs_block_reasons_until_that_agent_starts() {
    use crate::commands::agent::forward_to_daemon;
    use crate::launch_block::LaunchBlockedReasons;

    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let store = Arc::new(LaunchBlockedReasons::default());
    let agent = AgentId::new_v4();
    let forward = |store: Option<Arc<LaunchBlockedReasons>>| {
        let client = h.client.clone();
        let cmd = serde_json::to_value(AgentCommand::SpawnProfile {
            profile_id: agent,
            resume: false,
            request_id: RequestId::new(),
        })
        .unwrap();
        tokio::spawn(async move { forward_to_daemon(&client, cmd, store.as_deref()).await })
    };
    let request_of = |cmd: AgentCommand| match cmd {
        AgentCommand::SpawnProfile { request_id, .. } => request_id,
        other => panic!("expected SpawnProfile, got {other:?}"),
    };
    let row = serde_json::json!({ "kind": "broken", "code": "yaml-syntax", "args": {} });
    let refuse = |rid| AgentEvent::Error {
        request_id: Some(rid),
        message: "launch refused".into(),
        launch_blocked: serde_json::json!({ "reasons": [row.clone()] })
            .as_object()
            .cloned(),
        created_agent_id: None,
    };

    let task = forward(None);
    endpoint.push(text(&refuse(request_of(h.command(&endpoint).await))));
    joined("refused, no store", task).await.unwrap();
    assert_eq!(store.held(&agent.to_string()), None);

    let task = forward(Some(Arc::clone(&store)));
    endpoint.push(text(&refuse(request_of(h.command(&endpoint).await))));
    joined("refused", task).await.unwrap();
    assert_eq!(store.held(&agent.to_string()), Some(vec![row.clone()]));

    let task = forward(Some(Arc::clone(&store)));
    let rid = request_of(h.command(&endpoint).await);
    endpoint.push(text(&AgentEvent::Spawned {
        request_id: rid,
        agent: wire_agent(agent, "a"),
        notices: None,
        notice_token: None,
        notices_changed: false,
    }));
    joined("started", task).await.unwrap();
    assert_eq!(store.held(&agent.to_string()), None);
}

/// A refusal that reaches the forward after the daemon's list showed the agent running (a later start by the CLI) is older
/// than that start: the forward's mark, taken before the send, drops it.
#[tokio::test]
async fn a_screen_launchs_refusal_older_than_the_agents_start_is_not_kept() {
    use crate::commands::agent::forward_to_daemon;
    use crate::launch_block::LaunchBlockedReasons;

    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let store = Arc::new(LaunchBlockedReasons::default());
    let agent = AgentId::new_v4();
    let task = {
        let client = h.client.clone();
        let store = Arc::clone(&store);
        let cmd = serde_json::to_value(AgentCommand::SpawnProfile {
            profile_id: agent,
            resume: false,
            request_id: RequestId::new(),
        })
        .unwrap();
        tokio::spawn(async move { forward_to_daemon(&client, cmd, Some(&store)).await })
    };
    let rid = match h.command(&endpoint).await {
        AgentCommand::SpawnProfile { request_id, .. } => request_id,
        other => panic!("expected SpawnProfile, got {other:?}"),
    };
    // The launch is on the wire; the agent is then seen running before its refusal comes back.
    store.forget_started([agent.to_string().as_str()]);
    endpoint.push(text(&AgentEvent::Error {
        request_id: Some(rid),
        message: "launch refused".into(),
        launch_blocked: serde_json::json!({ "reasons": [{ "kind": "broken", "code": "yaml-syntax", "args": {} }] })
            .as_object()
            .cloned(),
        created_agent_id: None,
    }));
    joined("refused", task).await.unwrap();
    assert_eq!(store.held(&agent.to_string()), None);
}

/// A start seen while the screen launch still waited for its connection to open is older than that launch: the mark is taken
/// as the launch goes out, so the refusal that comes back is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_screen_launchs_refusal_is_kept_over_a_start_seen_while_it_waited_to_be_sent() {
    use crate::commands::agent::forward_to_daemon;
    use crate::launch_block::LaunchBlockedReasons;

    let h = Harness::new(live());
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;

    let store = LaunchBlockedReasons::default();
    let agent = AgentId::new_v4();
    let cmd = serde_json::to_value(AgentCommand::SpawnProfile {
        profile_id: agent,
        resume: false,
        request_id: RequestId::new(),
    })
    .unwrap();
    let mut call = Box::pin(forward_to_daemon(&h.client, cmd, Some(&store)));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        call.as_mut().poll(&mut cx).is_pending(),
        "waits for its connection to open"
    );
    // The agent is seen running while the launch has not gone out yet.
    store.forget_started([agent.to_string().as_str()]);
    drop(usage);
    joined("connect", connect).await.expect("connected");

    let row = serde_json::json!({ "kind": "broken", "code": "yaml-syntax", "args": {} });
    let answer = async {
        let rid = match h
            .command_until(&endpoint, |cmd| {
                matches!(cmd, AgentCommand::SpawnProfile { .. })
            })
            .await
        {
            AgentCommand::SpawnProfile { request_id, .. } => request_id,
            other => panic!("expected SpawnProfile, got {other:?}"),
        };
        endpoint.push(text(&AgentEvent::Error {
            request_id: Some(rid),
            message: "launch refused".into(),
            launch_blocked: serde_json::json!({ "reasons": [row.clone()] })
                .as_object()
                .cloned(),
            created_agent_id: None,
        }));
    };
    let (forwarded, ()) = tokio::join!(call, answer);
    forwarded.unwrap();
    assert_eq!(store.held(&agent.to_string()), Some(vec![row]));
}

/// A launch first waits the shared timeout for its connection to open, then its own reply deadline (ADR-0369) — the open
/// wait does not eat into the reply wait, and the total is at most the two summed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_launch_waits_for_the_open_then_its_own_reply_deadline() {
    use crate::daemon_client::link::errors::reply_timeout_text;

    let h = Harness::new(live());
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;

    let launch = {
        let client = h.client.clone();
        tokio::spawn(async move {
            client
                .send_command(AgentCommand::Spawn {
                    profile_id: uuid::Uuid::new_v4(),
                    request_id: RequestId::new(),
                })
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    let open_delay = REQUEST_TIMEOUT - Duration::from_secs(1);
    advance_keeping_alive(&h, &endpoint, open_delay).await;
    assert!(!launch.is_finished(), "still waiting for the open");
    drop(usage);

    h.command_until(&endpoint, |cmd| matches!(cmd, AgentCommand::Spawn { .. }))
        .await;

    advance_keeping_alive(&h, &endpoint, LAUNCH_CALLER_WAIT - Duration::from_secs(1)).await;
    assert!(
        !launch.is_finished(),
        "the open wait is not taken from the reply wait"
    );
    advance_keeping_alive(&h, &endpoint, Duration::from_secs(1)).await;
    assert_eq!(
        joined("the launch", launch).await.map(|_| ()),
        Err(reply_timeout_text(LAUNCH_CALLER_WAIT))
    );
    joined("connect", connect).await.expect("connected");
}

/// A daemon command that runs `OwnedSpawner` — the stand-in for `agent.spawnInto` arriving on the link.
struct SpawnsInto {
    client: Arc<DaemonClient>,
}

impl ViewCommandPort for SpawnsInto {
    fn declarations(&self) -> Vec<CommandDecl> {
        Vec::new()
    }

    fn lookup(&self, name: &str) -> OwnerLookup {
        if name == "agent.spawnInto" {
            OwnerLookup::Available(OwnerToken::new("view"))
        } else {
            OwnerLookup::Unknown
        }
    }

    fn dispatch(
        &self,
        env: CommandEnvelope,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = BusReply> + Send>> {
        use crate::commands::layout::OwnedSpawner;
        use crate::layout::AgentSpawner;
        let client = self.client.clone();
        Box::pin(async move {
            let spawned = OwnedSpawner { client }
                .spawn_by_cwd("C:/work".into(), None)
                .await;
            match spawned {
                Ok(agent) => {
                    BusReply::ok(env.request_id, serde_json::json!({ "agent_id": agent.id }))
                }
                Err(refusal) => {
                    BusReply::err(env.request_id, CommandError::internal(refusal.message))
                }
            }
        })
    }
}

/// On the relay: the link that delivered the `agent.spawnInto` envelope is already open, so `OwnedSpawner`'s
/// `SpawnByCwd` is written with no open wait (no clock advance at all), and its reply wait is the launch deadline —
/// past the shared timeout it still answers the envelope.
#[tokio::test]
async fn the_relayed_spawn_goes_out_with_no_open_wait_and_waits_the_launch_deadline() {
    use crate::daemon_client::test_support::wire_agent;

    let h = Harness::new(live());
    h.client.inbound.set(Arc::new(InboundReceiver::with_view(
        CommandTable::new(&[]),
        Arc::new(CountingSpawner::default()),
        CATALOG_VERSION,
        Arc::new(SpawnsInto {
            client: h.client.clone(),
        }),
    )));
    let endpoint = h.connected().await;

    let (asked, request) = command_request("agent.spawnInto");
    endpoint.push(text(&request));
    let request_id = match h
        .command_until(&endpoint, |cmd| {
            matches!(cmd, AgentCommand::SpawnByCwd { .. })
        })
        .await
    {
        AgentCommand::SpawnByCwd { request_id, .. } => request_id,
        other => unreachable!("{other:?}"),
    };

    advance_keeping_alive(&h, &endpoint, REQUEST_TIMEOUT + Duration::from_secs(1)).await;
    let agent = AgentId::new_v4();
    endpoint.push(text(&AgentEvent::Spawned {
        request_id,
        agent: wire_agent(agent, "a"),
        notices: None,
        notice_token: None,
        notices_changed: false,
    }));
    let outcome = match h
        .command_until(&endpoint, |cmd| {
            matches!(cmd, AgentCommand::CommandOutcome { .. })
        })
        .await
    {
        AgentCommand::CommandOutcome { reply } => reply,
        other => unreachable!("{other:?}"),
    };
    let reply = protocol_state::reply_from_wire(&outcome).unwrap();
    assert_eq!(reply.request_id, asked);
    assert_eq!(
        reply
            .outcome
            .expect("the spawn answered inside its launch wait"),
        serde_json::json!({ "agent_id": agent.to_string() })
    );
}

/// Pinned in the source: `on_link_up` queues the command registration before it publishes the connection as opened, so
/// the on-open writes go out before any caller write (module doc). The relay's zero open wait itself comes from the
/// actor applying `LinkUp` (which publishes `opened`) before it routes any command of that generation — this guard does
/// not pin that.
#[test]
fn on_link_up_registers_the_commands_before_it_publishes_the_connection_as_opened() {
    let source = include_str!("../connection.rs");
    let body = &source[source.find("fn on_link_up(").expect("on_link_up")..];
    let body = &body[..body.find("\n    fn ").expect("the next method")];
    let registered = body
        .find("self.register_commands(")
        .expect("the registration");
    let published = body
        .find("self.opened_tx.send_replace(")
        .expect("the publish");
    let opened = body.find("gate.opened = Some(").expect("the gate's opened");
    assert!(registered < opened && registered < published, "{body}");
}

/// The open wait of a launch is the shared timeout, not its reply deadline (ADR-0369) — a launch whose connection does not
/// open within it gives up unsent, like any other command.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)] // Holding the usage lock is the device: it stops the actor in its `LinkUp` step.
async fn a_launch_whose_connection_does_not_open_within_the_shared_timeout_gives_up_unsent() {
    let h = Harness::new(live());
    let connect = h.connect();
    let (endpoint, _) = h.next_link().await;
    let usage = h.client.usage_interest().lock();
    endpoint.push(hello());
    wait_for("the peer is live", || {
        h.peer_state() == Some(PeerState::Live)
    })
    .await;

    let mut call = Box::pin(h.link().send_command(AgentCommand::Spawn {
        profile_id: uuid::Uuid::new_v4(),
        request_id: RequestId::new(),
    }));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        call.as_mut().poll(&mut cx).is_pending(),
        "waits for the open"
    );
    h.clock.advance(REQUEST_TIMEOUT + Duration::from_secs(1));
    match call.as_mut().poll(&mut cx) {
        Poll::Ready(Err(CommandFailure::Local(text))) => assert_eq!(
            text,
            format!(
                "{SEND_FAILED_PREFIX}: the daemon connection did not finish opening within {}s",
                REQUEST_TIMEOUT.as_secs()
            )
        ),
        other => panic!("expected the open timeout, got {other:?}"),
    }
    drop(usage);
    joined("connect", connect).await.expect("connected");
}

// ── agent.list name feed ──

/// A bus reply to `request_id` with `outcome` as its JSON outcome.
fn bus_reply(
    request_id: engram_dashboard_command::RequestId,
    outcome: serde_json::Value,
) -> AgentEvent {
    let reply = serde_json::json!({ "request_id": request_id, "outcome": outcome });
    AgentEvent::CommandReply {
        reply: serde_json::value::to_raw_value(&reply).unwrap(),
    }
}

/// An `agent.list` answer in the producer's shape (`verb_list` in the agent crate).
fn roster_answer(rows: &[(&str, &str, &str)]) -> serde_json::Value {
    let agents: Vec<serde_json::Value> = rows
        .iter()
        .map(|(id, name, state)| {
            serde_json::json!({ "id": id, "name": name, "state": state, "cwd": "C:/w", "parent": null })
        })
        .collect();
    serde_json::json!({
        "agents": agents,
        "store": { "agents": { "state": "Writable", "reason": null, "file_version": null } },
    })
}

#[test]
fn agent_list_names_reads_the_id_and_name_of_every_row() {
    let rid = engram_dashboard_command::RequestId::new();
    let answer = bus_reply(
        rid,
        serde_json::json!({ "Ok": roster_answer(&[("a1", "live-one", "live"), ("a2", "agentcwd", "sleeping")]) }),
    );
    assert_eq!(
        agent_list_names(Ok(ShellIn::Event(answer))),
        Ok(vec![
            ("a1".to_owned(), "live-one".to_owned()),
            ("a2".to_owned(), "agentcwd".to_owned())
        ])
    );
}

#[test]
fn agent_list_names_refuses_what_is_not_a_roster() {
    let rid = engram_dashboard_command::RequestId::new();
    let refused = bus_reply(
        rid,
        serde_json::json!({ "Err": { "code": "INTERNAL", "message": "no", "retry": null } }),
    );
    let misshapen = bus_reply(rid, serde_json::json!({ "Ok": { "rows": [] } }));
    let daemon_error = AgentEvent::Error {
        request_id: None,
        message: "unknown command".into(),
        launch_blocked: None,
        created_agent_id: None,
    };
    for answer in [refused, misshapen, daemon_error] {
        assert!(agent_list_names(Ok(ShellIn::Event(answer))).is_err());
    }
}

// Every connect asks `agent.list` and hands the answer to the names port; a relayed profile list asks again with a newer number.
#[tokio::test]
async fn a_connect_and_every_profile_list_ask_agent_list_and_the_answer_reaches_the_names_port() {
    let h = Harness::new(live());
    h.events.take_roster();
    let endpoint = h.connected().await;

    let AgentCommand::Command { envelope } = h.command(&endpoint).await else {
        panic!("the connect asks agent.list");
    };
    let envelope = protocol_state::envelope_from_wire(&envelope).expect("a readable envelope");
    assert_eq!(envelope.name, "agent.list");
    endpoint.push(text(&bus_reply(
        envelope.request_id,
        serde_json::json!({ "Ok": roster_answer(&[("a2", "agentcwd", "sleeping")]) }),
    )));
    wait_for("the answer reaches the port", || {
        h.events
            .seen()
            .iter()
            .any(|line| line == "roster:1:a2=agentcwd")
    })
    .await;

    endpoint.push(text(&AgentEvent::ProfileListUpdated { profiles: vec![] }));
    let AgentCommand::Command { envelope } = h.command(&endpoint).await else {
        panic!("a profile list asks agent.list again");
    };
    let envelope = protocol_state::envelope_from_wire(&envelope).expect("a readable envelope");
    assert_eq!(envelope.name, "agent.list");
    endpoint.push(text(&bus_reply(
        envelope.request_id,
        serde_json::json!({ "Ok": roster_answer(&[]) }),
    )));
    wait_for("the second answer reaches the port", || {
        h.events.seen().iter().any(|line| line == "roster:2:")
    })
    .await;
}

// Asks are numbered when sent, so two in flight whose answers come back in reverse order keep their own numbers (the ledger then
//   drops the older one — `ViewManager::update_roster_names`). Only the connect's ask is a new link's.
#[tokio::test]
async fn two_asks_in_flight_keep_their_numbers_when_answered_in_reverse_order() {
    let h = Harness::new(live());
    h.events.take_roster();
    let endpoint = h.connected().await;
    let AgentCommand::Command { envelope: first } = h.command(&endpoint).await else {
        panic!("the connect asks agent.list");
    };
    endpoint.push(text(&AgentEvent::ProfileListUpdated { profiles: vec![] }));
    let AgentCommand::Command { envelope: second } = h.command(&endpoint).await else {
        panic!("a profile list asks agent.list again");
    };
    let first = protocol_state::envelope_from_wire(&first).expect("a readable envelope");
    let second = protocol_state::envelope_from_wire(&second).expect("a readable envelope");

    endpoint.push(text(&bus_reply(
        second.request_id,
        serde_json::json!({ "Ok": roster_answer(&[("a1", "new", "sleeping")]) }),
    )));
    wait_for("the second answer reaches the port", || {
        h.events.seen().iter().any(|line| line == "roster:2:a1=new")
    })
    .await;
    endpoint.push(text(&bus_reply(
        first.request_id,
        serde_json::json!({ "Ok": roster_answer(&[("a1", "old", "sleeping")]) }),
    )));
    wait_for("the first answer reaches the port", || {
        h.events.seen().iter().any(|line| line == "roster:1:a1=old")
    })
    .await;

    let asks: Vec<String> = h
        .events
        .seen()
        .into_iter()
        .filter(|line| line.starts_with("ask:"))
        .collect();
    assert_eq!(asks, ["ask:1:true", "ask:2:false"]);
}

/// Each list goes to every window with the marker of its connection and is what a page reads; one that is overtaken is dropped, and a new
/// connection starts anew.
// ADR-0603
#[tokio::test]
async fn a_terminal_list_reaches_the_windows_unless_a_newer_one_was_here() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");
    let socket = usage_socket(&h.client);
    assert_eq!(h.client.terminals().current(), None);
    let id = uuid::Uuid::new_v4();
    let list = |rev, rows: usize| {
        let row = engram_dashboard_protocol::TerminalInfo {
            id,
            shell: engram_dashboard_protocol::ShellKind::Cmd,
            cwd: "C:/".into(),
            cols: 80,
            rows: 24,
            opened_at: 0,
            state: engram_dashboard_protocol::TerminalState::Stored,
        };
        text(&AgentEvent::TerminalListUpdated {
            rev,
            terminals: vec![row; rows],
        })
    };

    for (rev, rows) in [(4, 1), (3, 0), (4, 2)] {
        endpoint.push(list(rev, rows));
    }
    let seen = || -> Vec<String> {
        let lines = h.events.seen().into_iter();
        lines
            .filter(|line| line.starts_with("terminals:"))
            .collect()
    };
    wait_for("the lists", || seen().len() >= 2).await;

    assert_eq!(seen(), ["terminals:4:1", "terminals:4:2"]);
    let held = h.client.terminals().current().expect("held for a page");
    assert_eq!(
        (held.socket_epoch, held.rev, held.terminals.len()),
        (socket, 4, 2)
    );
    assert!(!h.client.terminals().is_gone(id));
}

/// The terminal port over a real link: what the daemon refused opened nothing, what it never answered may be open, what it answered is in the lists from
/// that revision on; a close is accepted by an `Ack` only.
// ADR-0603
#[tokio::test]
async fn the_terminal_port_tells_a_refusal_from_an_answer_that_never_came() {
    use crate::commands::terminals::DaemonTerminals;
    use crate::layout::apply::{NotOpened, TerminalHost};
    use engram_dashboard_protocol::{ShellKind, TerminalInfo, TerminalState};

    let h = Harness::new(live());
    let endpoint = h.connected().await;
    let host = Arc::new(DaemonTerminals {
        client: h.client.clone(),
        opens: true,
    });
    assert_eq!(host.link(), h.client.opened_generation());
    assert!(host.link().is_some());
    let id = uuid::Uuid::new_v4();
    let open = |start| {
        let host = host.clone();
        let cwd = Some("C:/".into());
        tokio::spawn(async move { host.open(id, ShellKind::Cmd, cwd, start).await })
    };
    let close = || {
        let host = host.clone();
        tokio::spawn(async move { host.close(id).await })
    };

    for refused in [false, true] {
        let task = open(refused);
        let AgentCommand::OpenTerminal {
            id: asked,
            cwd,
            start,
            request_id,
            ..
        } = h.command(&endpoint).await
        else {
            panic!("not an open");
        };
        assert_eq!((asked, cwd.as_deref(), start), (id, Some("C:/"), refused));
        let row = TerminalInfo {
            id,
            shell: ShellKind::Cmd,
            cwd: "C:/".into(),
            cols: 80,
            rows: 24,
            opened_at: 0,
            state: TerminalState::Running { epoch: 1 },
        };
        endpoint.push(text(&if refused {
            AgentEvent::Error {
                request_id: Some(request_id),
                message: "64 terminals are open".into(),
                launch_blocked: None,
                created_agent_id: None,
            }
        } else {
            AgentEvent::TerminalListUpdated {
                rev: 2,
                terminals: vec![],
            }
        }));
        if refused {
            let text = "64 terminals are open".to_string();
            assert_eq!(joined("open", task).await, Err(NotOpened::Refused(text)));
            continue;
        }
        endpoint.push(text(&AgentEvent::TerminalOpened {
            request_id,
            rev: 3,
            terminal: row.clone(),
        }));
        assert_eq!(joined("open", task).await, Ok(row));
        assert!(
            !h.client.terminals().is_gone(id),
            "the list before it does not count against it"
        );
    }

    // A terminal of the list is shown, never opened, and the daemon's refusal of that is passed on.
    let task = {
        let host = host.clone();
        tokio::spawn(async move { host.show(id).await })
    };
    let AgentCommand::ShowTerminal {
        id: asked,
        request_id,
    } = h.command(&endpoint).await
    else {
        panic!("not a show");
    };
    assert_eq!(asked, id);
    endpoint.push(text(&AgentEvent::Error {
        request_id: Some(request_id),
        message: "terminal not found".into(),
        launch_blocked: None,
        created_agent_id: None,
    }));
    let refused = NotOpened::Refused("terminal not found".into());
    assert_eq!(joined("show", task).await, Err(refused));

    for accepted in [true, false] {
        let task = close();
        let AgentCommand::CloseTerminal { request_id, .. } = h.command(&endpoint).await else {
            panic!("not a close");
        };
        endpoint.push(text(&if accepted {
            AgentEvent::Ack { request_id }
        } else {
            AgentEvent::Error {
                request_id: Some(request_id),
                message: "the lane is full".into(),
                launch_blocked: None,
                created_agent_id: None,
            }
        }));
        assert_eq!(joined("close", task).await.is_ok(), accepted);
    }

    let task = open(false);
    let _ = h.command(&endpoint).await;
    endpoint.close();
    let lost = joined("the dropped open", task).await;
    assert!(matches!(lost, Err(NotOpened::NoAnswer(_))), "{lost:?}");
    wait_for("the loss", || host.link().is_none()).await;
    let unsent = host.open(id, ShellKind::Cmd, None, false).await;
    assert!(matches!(unsent, Err(NotOpened::Refused(_))), "{unsent:?}");
}

/// ADR-0475: the runtime push reaches every window as `runtime-changed`, stamped with the marker of the socket it came on — the
/// usage pull's marker for that socket.
#[tokio::test]
async fn a_runtime_push_reaches_the_windows_with_its_socket_marker() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");
    let socket = usage_socket(&h.client);
    assert_ne!(socket, 0);

    endpoint.push(text(&AgentEvent::RuntimeChanged {
        snapshot: engram_dashboard_protocol::RuntimeSnapshot {
            revision: 5,
            node: engram_dashboard_protocol::RuntimeEntry {
                state: engram_dashboard_protocol::RuntimeState::Ready,
                reason: None,
                url: None,
                path: Some("node".into()),
                bytes: None,
                total: None,
            },
            adapters: vec![],
        },
    }));
    wait_for("the runtime notice", || h.events.seen().len() >= 2).await;
    assert_eq!(
        h.events.seen(),
        [
            "status:connected:none".to_owned(),
            format!("runtime_changed:5:{socket}"),
        ]
    );
}

/// ADR-0475: a webview bus reply carries the marker of the socket it came on next to `reply` (`socket_epoch`) — the usage pull's
/// marker for that socket, so a `runtime.status` answer and the runtime push share one revision floor.
#[tokio::test]
async fn a_forwarded_bus_reply_carries_its_socket_marker() {
    let h = Harness::new(live());
    let _ = relayout(h.client.usage_interest(), true, false);
    let endpoint = h.connected().await;
    assert_eq!(label(&h.command(&endpoint).await), "usage[Claude]");
    let socket = usage_socket(&h.client);
    assert_ne!(socket, 0);

    let (request_id, request) = command_request("runtime.status");
    let AgentEvent::CommandRequest { envelope } = request else {
        unreachable!()
    };
    let client = h.client.clone();
    let cmd = serde_json::to_value(AgentCommand::Command { envelope }).unwrap();
    let forward =
        tokio::spawn(
            async move { crate::commands::agent::forward_to_daemon(&client, cmd, None).await },
        );
    assert!(matches!(
        h.command(&endpoint).await,
        AgentCommand::Command { .. }
    ));
    let reply = serde_json::value::to_raw_value(&BusReply::ok(
        request_id,
        serde_json::json!({ "revision": 3 }),
    ))
    .unwrap();
    endpoint.push(text(&AgentEvent::CommandReply { reply }));

    let value = joined("the forward", forward)
        .await
        .expect("the reply")
        .expect("a reply to raise");
    let reply = &value["CommandReply"];
    assert_eq!(reply["socket_epoch"], socket, "{value}");
    assert_eq!(reply["reply"]["outcome"]["Ok"]["revision"], 3, "{value}");
}

// ── refusals that ask again, the front, another daemon ───────────────────────────────────────────
// ADR-0554

const EAGER: Duration = Duration::from_secs(4);
const EAGER_FOR: Duration = Duration::from_secs(60);
const SLOW: Duration = Duration::from_secs(50);

/// Not added: every [`EAGER`], after [`EAGER_FOR`] every [`SLOW`] · version: on a return · a code that is no refusal: goes on · the rest: never.
struct ByCode;

impl RefusalRule for ByCode {
    fn after(&self, refusal: Option<LinkRefusal>, asking_for: Duration) -> AfterRefusal {
        let (band, next) = match refusal {
            Some(LinkRefusal::NotAdded) => (
                Band::NotAdded { removed: false },
                NextTry::After(if asking_for < EAGER_FOR { EAGER } else { SLOW }),
            ),
            Some(LinkRefusal::Version { .. }) => {
                (Band::OtherVersion { older: None }, NextTry::OnReturn)
            }
            None => (Band::NotConnected { refused: false }, NextTry::After(SLOW)),
            Some(_) => (Band::NotConnected { refused: true }, NextTry::Never),
        };
        AfterRefusal { band, next }
    }
}

fn asking_rules() -> LinkRules {
    LinkRules {
        refusals: Arc::new(ByCode),
        policy: link_policy(),
    }
}

impl Harness {
    fn asking() -> Self {
        Self::with(live(), MemoryNetwork::dialer, asking_rules())
    }

    /// Everything sent to the actor before is done, and what it did to the peer had time to land.
    async fn settled(&self) {
        self.boot_start_held().await;
        settle().await;
    }

    async fn dials(&self, n: usize) {
        wait_for(&format!("dial {n}"), || self.net.dials() == n).await;
        self.settled().await;
        assert_eq!(self.net.dials(), n);
    }
}

#[tokio::test]
async fn a_refusal_the_rule_asks_again_is_dialed_after_its_wait_and_slower_later() {
    let h = Harness::asking();
    h.net.refuse(LinkRefusal::NotAdded.close());
    assert!(matches!(
        joined("ensure", h.ensure()).await,
        Err(HandshakeError::AuthRejected(_))
    ));
    let tries = EAGER_FOR.as_secs() / EAGER.as_secs();
    for n in 1..=tries as usize {
        h.dials(n).await;
        wait_for("the next try is armed", || h.clock.sleeper_due_in(EAGER)).await;
        h.clock.advance(EAGER);
    }
    h.dials(tries as usize + 1).await;
    wait_for("the slow step", || h.clock.sleeper_due_in(SLOW)).await;
    assert_eq!(h.statuses(), ["status:down:not_added"], "shown once");

    // Added on the other side: the next try gets through, and nothing is left to ask.
    h.net.allow();
    h.clock.advance(SLOW);
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    wait_for("connected", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    assert_eq!(h.client.status().band, None);
    h.settled().await;
    assert!(!h.clock.sleeper_due_in(SLOW) && !h.clock.sleeper_due_in(EAGER));
}

#[tokio::test]
async fn a_refused_link_is_asked_only_in_front_and_at_once_on_a_return() {
    let h = Harness::asking();
    h.net.refuse(LinkRefusal::NotAdded.close());
    assert!(joined("ensure", h.ensure()).await.is_err());
    wait_for("the next try is armed", || h.clock.sleeper_due_in(EAGER)).await;
    h.client.app_hidden();
    h.client.network_changed();
    h.settled().await;
    for _ in 0..10 {
        h.clock.advance(SLOW);
        settle().await;
    }
    h.dials(1).await;

    h.client.app_in_front(Duration::ZERO);
    h.dials(2).await;
    wait_for("and goes on asking", || h.clock.sleeper_due_in(SLOW)).await;
}

#[tokio::test]
async fn a_refusal_that_waits_for_a_return_gets_one_try_and_a_final_one_none() {
    for (refusal, tries) in [
        (LinkRefusal::Version { number: Some(1) }, 3),
        (LinkRefusal::NotAccepted, 1),
    ] {
        let h = Harness::asking();
        h.net.refuse(refusal.close());
        assert!(joined("ensure", h.ensure()).await.is_err());
        h.dials(1).await;
        assert_eq!(h.clock.sleepers(), 0, "{refusal:?} arms no timer");
        h.client.app_hidden();
        h.client.app_in_front(Duration::ZERO);
        h.dials(if tries == 1 { 1 } else { 2 }).await;
        h.client.network_changed();
        h.dials(tries).await;
    }
}

#[tokio::test]
async fn a_close_code_the_rule_does_not_stop_at_goes_on_with_the_backoff() {
    let h = Harness::asking();
    let task = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.reject(Close::new(CloseCode::PROTOCOL_ERROR, "a bad start"));
    assert!(joined("ensure", task).await.is_err());
    wait_for("the backoff", || h.peer_state() == Some(PeerState::Backoff)).await;
    h.advance_until("the next dial", || h.net.dials() == 2)
        .await;
}

#[tokio::test]
async fn a_changed_network_or_a_return_ends_the_backoff() {
    let h = Harness::asking();
    h.net.fail_forever();
    assert!(joined("ensure", h.ensure()).await.is_err());
    for (n, wake) in [
        (2, DaemonClient::network_changed as fn(&DaemonClient)),
        (3, |client: &DaemonClient| {
            client.app_hidden();
            client.app_in_front(Duration::ZERO);
        }),
    ] {
        wait_for("the backoff", || h.peer_state() == Some(PeerState::Backoff)).await;
        wake(&h.client);
        h.dials(n).await;
    }
}

#[tokio::test]
async fn a_live_link_survives_a_short_absence_and_is_replaced_after_a_long_one() {
    let h = Harness::asking();
    let first = h.connected().await;
    h.client.network_changed();
    h.client.app_hidden();
    h.client.app_in_front(LINK_IDLE_LIMIT);
    h.dials(1).await;
    assert_eq!(h.client.state(), ConnectionState::Connected);

    // The other end is gone without a word, so nobody takes the close of the old link: the new dial does not wait for it.
    first.stall_writes(true);
    h.client.app_hidden();
    h.client
        .app_in_front(LINK_IDLE_LIMIT + Duration::from_millis(1));
    let (second, _) = h.next_link().await;
    second.push(hello());
    wait_for("connected again", || {
        h.states() == ["state:connected", "state:reconnecting", "state:connected"]
    })
    .await;
}

// The return of a phone lets dials go in the same moment, so a link can come up before the driver hears of it.
#[tokio::test]
async fn a_long_absence_cuts_only_the_link_that_was_up_before_the_return() {
    let h = Harness::asking();
    let first = h.connected().await;
    let up_before = h.link().opened_generation_now().map(Generation);
    first.close();
    h.advance_until("the next link", || h.net.open_endpoints() > 0)
        .await;
    let (second, _) = h.next_link().await;
    second.push(hello());
    wait_for("opened", || {
        h.link().opened_generation_now().map(Generation) > up_before
    })
    .await;

    let _ = h
        .link()
        .cmd_tx
        .send(DriverCmd::InFront { stale: up_before });
    h.dials(2).await;
    assert_eq!(h.client.state(), ConnectionState::Connected);
    assert!(!second.client_gone());
}

// The peer has given up and its refusal is still on the way to the driver.
#[tokio::test]
async fn a_return_or_a_new_network_before_the_refusal_is_routed_is_not_lost() {
    for back in [true, false] {
        let mut b = Bench::with(asking_rules());
        b.net
            .refuse(LinkRefusal::Version { number: Some(1) }.close());
        b.add();
        wait_for("refused", || {
            b.peer_state().is_some_and(PeerState::is_terminal)
        })
        .await;
        assert!(b.driver.next_try.is_none(), "not routed");

        b.driver
            .look_again(None, if back { "back" } else { "network" });
        settle().await;
        assert_eq!(b.net.dials(), 1, "the rule has not spoken");
        b.route_until("the refusal", |driver| driver.dials() == 2)
            .await;
        assert_eq!(b.net.dials(), 2);

        // That try was the one the return is for: its own refusal waits for the next.
        b.route_until("the second refusal", |driver| driver.next_try.is_some())
            .await;
        settle().await;
        assert_eq!(b.net.dials(), 2);
    }
}

#[tokio::test]
async fn a_return_does_not_ask_a_final_refusal_that_is_still_on_its_way() {
    let mut b = Bench::with(asking_rules());
    b.net.refuse(LinkRefusal::NotAccepted.close());
    b.add();
    wait_for("refused", || {
        b.peer_state().is_some_and(PeerState::is_terminal)
    })
    .await;
    b.driver.look_again(None, "back");
    b.route_until("the refusal", |driver| driver.refused.is_some())
        .await;
    settle().await;
    assert_eq!(b.net.dials(), 1);
}

#[tokio::test]
async fn ordinary_attaches_neither_knock_nor_move_the_rules_clock() {
    let h = Harness::asking();
    h.net.refuse(LinkRefusal::NotAdded.close());
    assert!(joined("ensure", h.ensure()).await.is_err());
    let tries = (EAGER_FOR.as_secs() / EAGER.as_secs()) as usize;
    // A person's retry in the middle knocks once more, but is no first time either.
    let retry_at = tries / 2;
    for n in 0..tries {
        let knocks = if n > retry_at { n + 2 } else { n + 1 };
        h.dials(knocks).await;
        for _ in 0..3 {
            assert!(matches!(
                joined("ensure", h.ensure()).await,
                Err(HandshakeError::AuthRejected(_))
            ));
        }
        assert_eq!(h.net.dials(), knocks);
        if n == retry_at {
            assert!(joined("connect", h.connect()).await.is_err());
            h.dials(knocks + 1).await;
        }
        wait_for("the next try is armed", || h.clock.sleeper_due_in(EAGER)).await;
        h.clock.advance(EAGER);
    }
    h.dials(tries + 2).await;
    wait_for("the slow step", || h.clock.sleeper_due_in(SLOW)).await;
}

#[tokio::test]
async fn an_ordinary_attach_joins_the_attempt_under_way() {
    let h = Harness::asking();
    let first = h.ensure();
    let (endpoint, _) = h.next_link().await;
    let second = h.ensure();
    h.settled().await;
    assert_eq!(h.net.dials(), 1);
    endpoint.push(hello());
    for task in [first, second] {
        assert_eq!(joined("ensure", task).await, Ok(()));
    }

    // In a backoff it dials at once, on the same handle.
    let handle = h.current_handle().await;
    h.net.fail_next(1);
    endpoint.close();
    h.advance_until("a failed redial", || h.net.dials() == 2)
        .await;
    wait_for("the backoff", || h.peer_state() == Some(PeerState::Backoff)).await;
    let third = h.ensure();
    let (endpoint, _) = h.next_link().await;
    endpoint.push(hello());
    assert_eq!(joined("ensure", third).await, Ok(()));
    assert_eq!(h.current_handle().await, handle);
}

#[tokio::test]
async fn replacing_the_daemon_fails_what_waits_and_dials_the_new_one_in_the_same_step() {
    let h = Harness::asking();
    let endpoint = h.connected().await;
    let client = h.client.clone();
    let waiting = tokio::spawn(async move {
        client
            .send_command(AgentCommand::ListAgents {
                request_id: RequestId::new(),
            })
            .await
    });
    h.written(&endpoint).await;

    // One attach queued before the step, one after it that began before it.
    let old_epoch = h.link().close_epoch();
    let (before, before_answer) = oneshot::channel();
    let _ = h.link().cmd_tx.send(DriverCmd::Add {
        closes: old_epoch,
        found: None,
        joins: false,
        first: before,
    });
    h.settled().await;
    let (events, dials) = (h.events.clone(), h.net.clone());
    let at_the_change = Arc::new(Mutex::new(None));
    let slot = at_the_change.clone();
    let done = h.client.replace_link(
        LinkChange::AnotherDaemon,
        Box::new(move || {
            *slot.lock().unwrap() = Some((events.seen().last().cloned(), dials.dials()));
        }),
    );
    let (late, late_answer) = oneshot::channel();
    let _ = h.link().cmd_tx.send(DriverCmd::Add {
        closes: old_epoch,
        found: None,
        joins: false,
        first: late,
    });
    done.await.expect("the step ran");
    assert_eq!(
        at_the_change.lock().unwrap().take(),
        Some((Some("daemon_replaced".to_string()), 1)),
        "the pages know before the new daemon is named, and nothing was dialed"
    );
    assert_eq!(before_answer.await.unwrap(), Ok(()), "of the old link");
    assert_eq!(
        late_answer.await.unwrap(),
        Err(HandshakeError::TaskGone),
        "it began before the change"
    );
    assert!(joined("the waiting request", waiting).await.is_err());

    let (next, _) = h.next_link().await;
    next.push(hello());
    wait_for("the new daemon", || {
        h.client.state() == ConnectionState::Connected
    })
    .await;
    assert_eq!(joined("ensure", h.ensure()).await, Ok(()));
    assert_eq!(h.net.dials(), 2, "the change dialed, nobody had to ask");
    let list = text(&AgentEvent::AgentListUpdated { agents: vec![] });
    endpoint.push(list.clone());
    next.push(list);
    wait_for("the new daemon's list", || {
        h.events.seen().iter().any(|line| line == "agent_list:0")
    })
    .await;
    h.settled().await;
    let lists = h.events.seen();
    assert_eq!(
        lists.iter().filter(|line| *line == "agent_list:0").count(),
        1
    );
}

#[tokio::test]
async fn asking_anew_starts_the_rules_clock_again_and_keeps_the_pages_copies() {
    let h = Harness::asking();
    h.net.refuse(LinkRefusal::NotAdded.close());
    assert!(joined("ensure", h.ensure()).await.is_err());
    wait_for("the next try is armed", || h.clock.sleeper_due_in(EAGER)).await;
    h.clock.advance(EAGER_FOR);
    h.dials(2).await;
    wait_for("the slow step", || h.clock.sleeper_due_in(SLOW)).await;

    let done = h.client.replace_link(LinkChange::AskAnew, Box::new(|| ()));
    done.await.unwrap();
    h.dials(3).await;
    wait_for("eager again", || h.clock.sleeper_due_in(EAGER)).await;
    assert!(!h.events.seen().iter().any(|line| line == "daemon_replaced"));
}

// The answer is read on a task of its own; it takes effect in the driver's turn, which can come after the change.
#[tokio::test]
async fn an_agent_list_answer_of_a_daemon_that_was_left_names_nobody() {
    for left in [false, true] {
        let mut b = Bench::new();
        b.events.take_roster();
        b.add();
        wait_for("a link", || b.net.open_endpoints() > 0).await;
        let endpoint = b.net.accept().unwrap();
        endpoint.push(hello());
        b.route_until("connected", |driver| driver.open.is_some())
            .await;
        let mut asked = None;
        wait_for("the connect's agent.list", || {
            asked = asked.take().or_else(|| {
                endpoint.frames().into_iter().find_map(|frame| {
                    let Frame::Text(sent) = frame else {
                        return None;
                    };
                    match serde_json::from_str(&sent) {
                        Ok(AgentCommand::Command { envelope }) => Some(envelope),
                        _ => None,
                    }
                })
            });
            asked.is_some()
        })
        .await;
        let asked = protocol_state::envelope_from_wire(&asked.unwrap()).expect("readable");
        assert_eq!(asked.name, "agent.list");
        let rows = roster_answer(&[("a", "of the old daemon", "exited")]);
        endpoint.push(text(&bus_reply(
            asked.request_id,
            serde_json::json!({ "Ok": rows }),
        )));
        let queued = tokio::time::timeout(Duration::from_secs(10), b.cmd_rx.recv())
            .await
            .expect("the answer goes to the driver")
            .expect("the client lives");
        let DriverCmd::Roster {
            ask,
            generation,
            daemons,
            answer,
        } = queued
        else {
            panic!("only the answer is on its way");
        };
        let named = || {
            let seen = b.events.seen();
            seen.iter().any(|line| line.starts_with("roster:"))
        };
        assert!(!named(), "nothing before the driver's turn");

        if left {
            b.driver
                .replace(0, LinkChange::AnotherDaemon, Box::new(|| ()));
        }
        b.driver.roster(ask, generation, daemons, answer);
        assert_eq!(named(), !left);
    }
}

#[tokio::test]
async fn nothing_of_a_daemon_that_was_left_reaches_the_pages_after_they_were_told() {
    let mut b = Bench::new();
    let old = b.add();
    let connected = bench_connected(&b, Generation(1));
    bench_route(&mut b, old, connected);
    let list = || {
        ShellIn::Event(AgentEvent::AgentListUpdated {
            agents: vec![wire_agent(AgentId::new_v4(), "of the old daemon")],
        })
    };
    let agent = AgentId::new_v4();
    b.driver.subs.insert(agent, SubState::default());

    let named = Arc::new(Mutex::new(Vec::new()));
    let (slot, events) = (named.clone(), b.events.clone());
    let change = Box::new(move || *slot.lock().unwrap() = events.seen());
    b.driver.replace(0, LinkChange::AnotherDaemon, change);
    let told = named.lock().unwrap().clone();
    assert_eq!(
        told,
        [
            "status:connected:none",
            "status:down:none",
            "daemon_replaced"
        ]
    );
    assert!(b.driver.open.is_none() && b.driver.subs.is_empty());

    let tail = bench_message(&b, Generation(1), list());
    bench_route(&mut b, old, tail);
    let new = b.driver.current.expect("dialed at once");
    let tail = bench_message(&b, Generation(1), list());
    bench_route(&mut b, old, tail);
    assert_eq!(b.events.seen(), told);
    let connected = bench_connected(&b, Generation(2));
    bench_route(&mut b, new, connected);
    let first = bench_message(&b, Generation(2), list());
    bench_route(&mut b, new, first);
    assert!(
        b.events.seen().len() > told.len(),
        "the new daemon's is shown"
    );
}
