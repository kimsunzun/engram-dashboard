//! Real socket ⑤ — the iroh adapter between real endpoints in one process (ADR-0388).
//!
//! ★Only what memory cannot measure lives here★ — the header, dial-address and close-code tables are unit tests in `src/iroh.rs`. Here: does a close code
//! survive a real QUIC `CONNECTION_CLOSE`, does iroh's TLS really bind the dialed key, is the accept gate called before any stream, does a silent or broken peer
//! end where the file header says, does a peer that stops answering end as a read error once QUIC gives up on it, and does a live link name the direct
//! address it runs on (`IrohEndpoint::remote_direct_addrs`, `IrohEndpoint::link_paths` — a relay needs a server, so relay paths are unit-tested only). ★Every endpoint binds 127.0.0.1 with
//! relay, address lookup and mDNS off★ — nothing leaves the machine. Raw-protocol stimuli (a silent dialer, broken frames) are built with `iroh` directly,
//! because our dialer cannot produce them.
#![cfg(all(feature = "iroh", feature = "test-support"))]

// This suite uses only the registry and wait helpers of the shared scaffolding.
#[allow(dead_code)]
mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_transport::iroh::{
    dial_address, public_key, Helper, IrohAcceptPolicy, IrohConfig, IrohEndpoint, IrohListener,
    IrohProtocol, LinkPath, LinkPaths, FIN_CLOSE_GRACE, PREAMBLE, QUIC_IDLE_TIMEOUT,
};
use engram_dashboard_transport::policy::MIN_BACKOFF;
use engram_dashboard_transport::testing::{
    accepted_ends, ImmediateHandshake, ListeningHandshake, TestIn, TestOut,
};
use engram_dashboard_transport::{
    Accepted, Address, Clock, Close, CloseCode, ConnectFailure, DialFailure, Dialer,
    DisconnectCause, Frame, GaveUpReason, Handshake, HandshakeStep, LinkError, LinkRead,
    LinkRefusal, LinkRx, LinkTx, Listener, Pass, PeerId, PeerState, Policy, ReconnectPolicy,
    RejectKind, SystemClock, TransportEvent,
};

const ALPN: &[u8] = b"engram/peer/1";
const SHELL_ALPN: &[u8] = b"engram/shell/1";

/// A 512 KiB frame cap for these suites (a 64 KiB body under worst-case JSON escaping, plus headroom); the peer link itself uses 4 MiB
/// (`MAX_FRAME_BYTES`, ADR-0411).
const MAX_PAYLOAD: usize = 512 << 10;

/// A stream-accept window no test reaches — for suites that do not measure it.
const LONG: Duration = Duration::from_secs(60);

type Ends = (Box<dyn LinkTx>, Box<dyn LinkRx>);

fn peer_protocol() -> IrohProtocol {
    IrohProtocol {
        alpn: ALPN.to_vec(),
        max_payload: MAX_PAYLOAD,
    }
}

/// The second protocol of these suites, with a cap of its own.
fn shell_protocol() -> IrohProtocol {
    IrohProtocol {
        alpn: SHELL_ALPN.to_vec(),
        max_payload: 2 * MAX_PAYLOAD,
    }
}

fn config(seed: u8) -> IrohConfig {
    IrohConfig {
        secret_key: [seed; 32],
        protocols: vec![peer_protocol()],
        listen_port: 0,
        loopback_only: true,
        relay: Helper::Disabled,
        address_lookup: Helper::Disabled,
        lan: None,
    }
}

/// An accept policy that counts its calls and answers `verdict`.
fn gate(
    verdict: bool,
    calls: &Arc<AtomicUsize>,
    timeout: Duration,
    max_pending: usize,
) -> IrohAcceptPolicy {
    let calls = calls.clone();
    IrohAcceptPolicy {
        accept_if: Arc::new(move |_key: &[u8; 32], _protocol: &[u8]| {
            calls.fetch_add(1, Ordering::AcqRel);
            verdict.then_some(None).ok_or(LinkRefusal::NotAccepted)
        }),
        handshake_timeout: common::PATIENCE,
        stream_accept_timeout: timeout,
        max_pending,
    }
}

fn open_gate() -> IrohAcceptPolicy {
    gate(true, &Arc::new(AtomicUsize::new(0)), LONG, 8)
}

async fn node_with(config: IrohConfig, accept: IrohAcceptPolicy) -> (IrohEndpoint, IrohListener) {
    IrohEndpoint::bind(config, accept, Arc::new(SystemClock))
        .await
        .expect("bind")
}

async fn node(seed: u8, accept: IrohAcceptPolicy) -> (IrohEndpoint, IrohListener) {
    node_with(config(seed), accept).await
}

fn address_of(node: &IrohEndpoint) -> Address {
    dial_address(&node.id(), &node.bound_addrs())
}

async fn dial(from: &IrohEndpoint, to: &Address) -> Result<Ends, DialFailure> {
    dial_on(from, to, peer_protocol()).await
}

async fn dial_on(
    from: &IrohEndpoint,
    to: &Address,
    protocol: IrohProtocol,
) -> Result<Ends, DialFailure> {
    tokio::time::timeout(common::PATIENCE, from.dialer(protocol).dial(to))
        .await
        .expect("dial cap")
}

async fn accept(listener: &mut IrohListener) -> Accepted {
    tokio::time::timeout(common::PATIENCE, listener.accept())
        .await
        .expect("accept cap")
        .expect("accept")
}

async fn recv(rx: &mut Box<dyn LinkRx>) -> Result<LinkRead, LinkError> {
    tokio::time::timeout(common::PATIENCE, rx.recv())
        .await
        .expect("read cap")
}

async fn recv_text(rx: &mut Box<dyn LinkRx>) -> String {
    match recv(rx).await {
        Ok(LinkRead::Frame(Frame::Text(text))) => text,
        other => panic!("expected a text frame, got {other:?}"),
    }
}

/// Re-checks briefly until the condition holds — only for counts with no notification (permits · ready queue). Panics: [`common::PATIENCE`] exceeded.
async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(common::PATIENCE, async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(
        waited.is_ok(),
        "{what} did not happen within {:?}",
        common::PATIENCE
    );
}

/// The budget-exhaustion policy of `ws_reject.rs` — classification and budget only; the schedule is measured in memory.
fn spends_budget_without_waiting() -> Policy {
    Policy {
        reconnect: ReconnectPolicy {
            max_attempts: 1,
            base: MIN_BACKOFF,
            cap: MIN_BACKOFF,
            multiplier: 1.0,
            jitter: 0.0,
        },
        ..Policy::default()
    }
}

/// Accepts every link and runs `handle` on its ends, counting links.
fn serve(
    mut listener: IrohListener,
    accepted: &Arc<AtomicUsize>,
    handle: impl Fn(Ends) -> futures_util::future::BoxFuture<'static, ()> + Send + 'static,
) -> tokio::task::JoinHandle<()> {
    let accepted = accepted.clone();
    tokio::spawn(async move {
        while let Ok(link) = listener.accept().await {
            accepted.fetch_add(1, Ordering::AcqRel);
            handle(accepted_ends(link)).await;
        }
    })
}

// ── Raw iroh — stimuli our dialer cannot produce ──

async fn raw_endpoint(seed: u8) -> iroh::Endpoint {
    iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .expect("bind address")
        .secret_key(iroh::SecretKey::from_bytes(&[seed; 32]))
        .bind()
        .await
        .expect("raw bind")
}

async fn raw_connect(raw: &iroh::Endpoint, to: &IrohEndpoint) -> iroh::endpoint::Connection {
    raw_connect_on(raw, to, ALPN).await
}

async fn raw_connect_on(
    raw: &iroh::Endpoint,
    to: &IrohEndpoint,
    alpn: &[u8],
) -> iroh::endpoint::Connection {
    let mut addr = iroh::EndpointAddr::new(iroh::PublicKey::from_bytes(&to.id()).expect("key"));
    for one in to.bound_addrs() {
        addr = addr.with_ip_addr(one);
    }
    tokio::time::timeout(common::PATIENCE, raw.connect(addr, alpn))
        .await
        .expect("raw connect cap")
        .expect("raw connect")
}

/// The application close code that ended `conn`. Panics: no close within [`common::PATIENCE`] · a close that is not an application close.
async fn closed_with(conn: &iroh::endpoint::Connection, what: &str) -> u64 {
    match tokio::time::timeout(common::PATIENCE, conn.closed()).await {
        Ok(iroh::endpoint::ConnectionError::ApplicationClosed(close)) => {
            close.error_code.into_inner()
        }
        Ok(other) => panic!("{what}: ended without an application close: {other}"),
        Err(_) => panic!("{what}: not closed within {:?}", common::PATIENCE),
    }
}

// ── Accept + attach ──

#[tokio::test]
async fn an_accepted_link_attaches_and_frames_cross_both_ways() {
    let (a, _a_listener) = node(1, open_gate()).await;
    let (b, mut b_listener) = node(2, open_gate()).await;

    let a_registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
    let (a_peer, mut a_inbox) = a_registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ImmediateHandshake),
    );
    let b_registry = common::registry(Arc::new(b.dialer(peer_protocol())), Policy::default());
    let (b_peer, mut b_inbox) = b_registry.attach(
        PeerId::new("conn-1"),
        accept(&mut b_listener).await,
        Arc::new(ImmediateHandshake),
    );

    common::wait_state(&a_peer, "dialer live", |s| s == PeerState::Live).await;
    common::wait_state(&b_peer, "acceptor live", |s| s == PeerState::Live).await;
    a_peer
        .notify(TestOut::Notice("from-a".into()))
        .expect("notify a");
    b_peer
        .notify(TestOut::Notice("from-b".into()))
        .expect("notify b");
    let notice = |msg: &engram_dashboard_transport::Incoming<
        engram_dashboard_transport::testing::TestWire,
    >| match msg.as_message() {
        Some(arrival) => match &arrival.msg {
            TestIn::Notice(body) => Some(body.clone()),
            _ => None,
        },
        None => None,
    };
    assert_eq!(
        common::wait_incoming(&mut b_inbox, "a's notice", notice).await,
        "from-a"
    );
    assert_eq!(
        common::wait_incoming(&mut a_inbox, "b's notice", notice).await,
        "from-b"
    );
}

#[tokio::test]
async fn the_public_key_of_a_secret_is_the_id_its_endpoint_binds_with() {
    let (a, _a_listener) = node(7, open_gate()).await;
    assert_eq!(public_key(&[7; 32]), a.id());
    assert_ne!(public_key(&[8; 32]), a.id());
}

#[tokio::test]
async fn an_accepted_link_names_the_dialers_authenticated_key() {
    let (a, _a_listener) = node(3, open_gate()).await;
    let (b, mut b_listener) = node(4, open_gate()).await;
    let _ends = dial(&a, &address_of(&b)).await.expect("dial");
    let accepted = accept(&mut b_listener).await;
    assert_eq!(accepted.info().peer_key, Some(a.id().to_vec()));
    assert_ne!(a.id(), b.id());
    let remote = accepted.info().remote.clone().expect("observed address");
    assert!(remote.starts_with("127.0.0.1:"), "{remote}");
}

#[tokio::test]
async fn dialing_a_key_at_another_nodes_address_fails() {
    let (a, _a_listener) = node(5, open_gate()).await;
    let (b, _b_listener) = node(6, open_gate()).await;
    let c_calls = Arc::new(AtomicUsize::new(0));
    let (c, mut c_listener) = node(7, gate(true, &c_calls, LONG, 8)).await;

    let wrong = dial_address(&b.id(), &c.bound_addrs());
    match dial(&a, &wrong).await {
        Err(DialFailure::Unreachable(err)) => {
            assert!(err.message.contains("iroh connect"), "{err}")
        }
        Err(other) => panic!("not unreachable: {other}"),
        Ok(_) => panic!("a link opened to a node that does not hold the dialed key"),
    }
    assert_eq!(
        c_calls.load(Ordering::Acquire),
        0,
        "C's gate saw a connection that should not exist"
    );
    assert_eq!(c_listener.queued(), 0);
    // The right key at the same address opens — the failure above came from the key, not the address.
    let right = dial_address(&c.id(), &c.bound_addrs());
    let _ends = dial(&a, &right).await.expect("the right key dials");
    let _ = accept(&mut c_listener).await;
}

/// A transparent UDP relay on its own thread that counts the datagrams each way — the only way to know a dialer's first packet, or the server's first
/// answer, has left.
struct CountingRelay {
    addr: std::net::SocketAddr,
    from_dialer: Arc<AtomicUsize>,
    /// Server datagrams already sent on toward the dialer.
    from_server: Arc<AtomicUsize>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl CountingRelay {
    fn start(server: std::net::SocketAddr) -> Self {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").expect("relay bind");
        socket
            .set_read_timeout(Some(Duration::from_millis(20)))
            .expect("relay timeout");
        let addr = socket.local_addr().expect("relay addr");
        let from_dialer = Arc::new(AtomicUsize::new(0));
        let from_server = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread = {
            let (from_dialer, from_server, stop) =
                (from_dialer.clone(), from_server.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut dialer = None;
                let mut buf = vec![0u8; 65536];
                while !stop.load(Ordering::Acquire) {
                    let Ok((n, from)) = socket.recv_from(&mut buf) else {
                        continue;
                    };
                    if from == server {
                        if let Some(to) = dialer {
                            if socket.send_to(&buf[..n], to).is_ok() {
                                from_server.fetch_add(1, Ordering::AcqRel);
                            }
                        }
                    } else {
                        dialer = Some(from);
                        from_dialer.fetch_add(1, Ordering::AcqRel);
                        let _ = socket.send_to(&buf[..n], server);
                    }
                }
            })
        };
        Self {
            addr,
            from_dialer,
            from_server,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for CountingRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A [`Clock`] whose handshake-deadline sleep (the one of exactly `timeout`) ends only when the test fires it — virtual time for that one timer; every
/// other sleep is real. ★Keyed by duration★ — `timeout` must differ from the policy's `stream_accept_timeout`.
#[derive(Clone)]
struct HandshakeDeadline(Arc<DeadlineState>);

struct DeadlineState {
    timeout: Duration,
    /// Handshake deadlines the server started (`with_deadline` asked for the sleep).
    armed: AtomicUsize,
    /// Handshake deadlines that won their race — the sleep finished, so `with_deadline` returned `Elapsed`.
    fired: AtomicUsize,
    fire: tokio::sync::watch::Sender<bool>,
}

impl HandshakeDeadline {
    fn new(timeout: Duration) -> Self {
        Self(Arc::new(DeadlineState {
            timeout,
            armed: AtomicUsize::new(0),
            fired: AtomicUsize::new(0),
            fire: tokio::sync::watch::channel(false).0,
        }))
    }

    fn timeout(&self) -> Duration {
        self.0.timeout
    }

    fn fired(&self) -> usize {
        self.0.fired.load(Ordering::Acquire)
    }

    /// Returns once the server has armed the deadline and its first answer has left (`answered` > 0) — with `fire`, after firing it and seeing it win.
    /// ★The answer first★ — a deadline fired before it leaves would make the dialer re-send its first flight, and a fresh handshake would arm again.
    /// ★Blocking★ — it runs inside the frozen dialer's `block_on`, where awaiting would let the dialer's tasks run and end the freeze, so it re-checks
    /// every millisecond. Panics: a step not within [`common::PATIENCE`].
    fn hold(&self, fire: bool, answered: &AtomicUsize) {
        let block_until = |what: &str, ready: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !ready() {
                assert!(
                    started.elapsed() < common::PATIENCE,
                    "{what} did not happen within {:?}",
                    common::PATIENCE
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        block_until(
            "the server arming its handshake deadline and answering",
            &|| self.0.armed.load(Ordering::Acquire) > 0 && answered.load(Ordering::Acquire) > 0,
        );
        if fire {
            self.0.fire.send_replace(true);
            block_until("the handshake deadline winning", &|| self.fired() > 0);
        }
    }
}

impl Clock for HandshakeDeadline {
    fn now(&self) -> Instant {
        SystemClock.now()
    }

    fn sleep(&self, d: Duration) -> futures_util::future::BoxFuture<'static, ()> {
        if d != self.0.timeout {
            return SystemClock.sleep(d);
        }
        self.0.armed.fetch_add(1, Ordering::AcqRel);
        let state = self.0.clone();
        let mut fire = state.fire.subscribe();
        Box::pin(async move {
            fire.wait_for(|fire| *fire)
                .await
                .expect("the sender lives in `state`");
            state.fired.fetch_add(1, Ordering::AcqRel);
        })
    }
}

/// After a fired deadline only: how long a thawed dialer that finished its side waits for the server to admit it before it counts as dropped. ★A
/// negative check over real time★ — nothing signals that a server ignored the dialer's last flight. Under scheduling delay it can only pass falsely (an
/// admission later than the window goes unseen), never fail falsely: it decides only the strict case, which passes on a drop. 2 s = over 10x the
/// slowest admission after a thaw measured under 32 busy loops (179 ms, T-224). The control waits for its admission under the [`common::PATIENCE`]
/// hang guard alone.
const NOT_ADMITTED_WINDOW: Duration = Duration::from_secs(2);

/// What became of a dialer that froze mid-handshake ([`after_a_frozen_handshake`]).
#[derive(Debug, PartialEq, Eq)]
enum FrozenHandshake {
    /// The server finished its side and called `accept_if`.
    Admitted,
    /// Not admitted: the dialer's connect failed, its connection was closed, or — after a fired deadline — the gate stayed uncalled through
    /// [`NOT_ADMITTED_WINDOW`] after the dialer finished its side.
    Dropped(String),
    /// None of those within [`common::PATIENCE`] after the thaw.
    Undecided,
}

/// A raw dialer that freezes right after its first packet left — its runtime's only thread waits in [`HandshakeDeadline::hold`] — then thaws and
/// finishes its side. ★Judged by the server★ (`accept_if` calls): the dialer finishes its own side before the server does, so its `connect` succeeding
/// proves nothing. ★With `fire`, a drop is the window running out unless a close arrives first★ — the server's CONNECTION_CLOSE for an abandoned handshake is one
/// best-effort datagram (RFC 9000 §10.2; noq-proto 1.5.0 repeats it only on a validated path, which a half-open handshake lacks), and under CPU load none
/// was seen to leave at all (T-224), which left the dialer to its 30 s idle timeout.
async fn after_a_frozen_handshake(
    server: &IrohEndpoint,
    server_calls: &Arc<AtomicUsize>,
    deadline: &HandshakeDeadline,
    seed: u8,
    fire: bool,
) -> FrozenHandshake {
    let relay = CountingRelay::start(server.bound_addrs()[0]);
    let (target, relay_addr) = (server.id(), relay.addr);
    let (sent, answered) = (relay.from_dialer.clone(), relay.from_server.clone());
    let calls = server_calls.clone();
    let deadline = deadline.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let raw = raw_endpoint(seed).await;
            let addr = iroh::EndpointAddr::new(iroh::PublicKey::from_bytes(&target).expect("key"))
                .with_ip_addr(relay_addr);
            let connecting = tokio::spawn(async move {
                let connected = raw.connect(addr, ALPN).await;
                (raw, connected)
            });
            let started = Instant::now();
            while sent.load(Ordering::Acquire) == 0 {
                assert!(
                    started.elapsed() < common::PATIENCE,
                    "the first packet never left"
                );
                tokio::task::yield_now().await;
            }
            // ★Blocks this runtime's only thread★ — the dialer neither reads the server's answer nor sends its next flight.
            deadline.hold(fire, &answered);
            let decided = tokio::time::timeout(common::PATIENCE, async {
                // ★Biased★ — when both arms are ready in one poll, the admission wins.
                tokio::select! {
                    biased;
                    () = async {
                        while calls.load(Ordering::Acquire) == 0 {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                    } => FrozenHandshake::Admitted,
                    decided = async {
                        let (_raw, connected) = connecting.await.expect("connect task");
                        let conn = match connected {
                            Ok(conn) => conn,
                            Err(err) => return FrozenHandshake::Dropped(format!("connect: {err}")),
                        };
                        if !fire {
                            return FrozenHandshake::Dropped(format!("closed: {}", conn.closed().await));
                        }
                        match tokio::time::timeout(NOT_ADMITTED_WINDOW, conn.closed()).await {
                            Ok(lost) => FrozenHandshake::Dropped(format!("closed: {lost}")),
                            // The other arm re-reads the gate only every 5 ms — read it once more before the window decides.
                            Err(_) if calls.load(Ordering::Acquire) > 0 => FrozenHandshake::Admitted,
                            Err(_) => FrozenHandshake::Dropped(format!(
                                "not admitted within {NOT_ADMITTED_WINDOW:?}"
                            )),
                        }
                    } => decided,
                }
            })
            .await;
            decided.unwrap_or(FrozenHandshake::Undecided)
        })
    })
    .await
    .expect("frozen dialer thread");
    drop(relay);
    outcome
}

/// ★A dialer that stops mid-handshake is dropped at the handshake deadline★ — QUIC itself would wait as long as packets keep coming. Both servers run a
/// virtual handshake deadline ([`HandshakeDeadline`]), and the dialer stays frozen until the server has armed it and answered. The control's
/// deadline is never fired, and the thawed dialer is admitted. The strict one's is fired while the dialer is frozen, and the thawed dialer's handshake
/// then goes unadmitted; `fired == 1` ties that to the deadline.
#[tokio::test]
async fn a_handshake_that_stalls_past_the_handshake_deadline_is_dropped() {
    // Never elapses in real time — a key that differs from `LONG`, the stream-accept window.
    let key = Duration::from_millis(300);

    let patient_calls = Arc::new(AtomicUsize::new(0));
    let patient_deadline = HandshakeDeadline::new(key);
    let patient_gate = IrohAcceptPolicy {
        handshake_timeout: patient_deadline.timeout(),
        ..gate(true, &patient_calls, LONG, 8)
    };
    let (patient, _patient_listener) =
        IrohEndpoint::bind(config(58), patient_gate, Arc::new(patient_deadline.clone()))
            .await
            .expect("bind");
    assert_eq!(
        after_a_frozen_handshake(&patient, &patient_calls, &patient_deadline, 59, false).await,
        FrozenHandshake::Admitted,
        "the control: a frozen handshake whose deadline does not fire must complete"
    );

    let strict_calls = Arc::new(AtomicUsize::new(0));
    let strict_deadline = HandshakeDeadline::new(key);
    let strict_gate = IrohAcceptPolicy {
        handshake_timeout: strict_deadline.timeout(),
        ..gate(true, &strict_calls, LONG, 8)
    };
    let (strict, strict_listener) =
        IrohEndpoint::bind(config(60), strict_gate, Arc::new(strict_deadline.clone()))
            .await
            .expect("bind");
    let outcome =
        after_a_frozen_handshake(&strict, &strict_calls, &strict_deadline, 61, true).await;
    assert!(
        matches!(outcome, FrozenHandshake::Dropped(_)),
        "a handshake frozen past the deadline was not dropped: {outcome:?}"
    );
    assert_eq!(strict_deadline.fired(), 1);
    assert_eq!(strict_calls.load(Ordering::Acquire), 0);
    assert_eq!(strict_listener.queued(), 0);
}

// ── Accept gate ──

#[tokio::test]
async fn a_refused_key_gives_the_dialer_a_terminal_rejection_and_reaches_no_stream() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (a, _a_listener) = node(8, open_gate()).await;
    let (b, b_listener) = node(9, gate(false, &calls, LONG, 8)).await;

    // ★The default budget★ — a refusal that spent it would dial again after 500 ms and call the gate twice.
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ListeningHandshake),
    );
    let code = common::wait_incoming(&mut inbox, "Rejected event", |msg| match msg.as_event() {
        Some(TransportEvent::Rejected { code, .. }) => Some(*code),
        _ => None,
    })
    .await;
    assert_eq!(code, CloseCode::HANDSHAKE_REJECTED);
    assert_eq!(
        common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
        PeerState::GaveUp(GaveUpReason::Rejected)
    );
    assert_eq!(
        calls.load(Ordering::Acquire),
        1,
        "the refusal spent budget and dialed again"
    );
    assert_eq!(b_listener.queued(), 0);
    assert_eq!(
        b_listener.permits_in_use(),
        0,
        "a refused key took an accept permit"
    );
}

// ★The gate is before any stream★ — this dialer never opens one, yet it is closed with the refusal code long before the stream-accept window.
#[tokio::test]
async fn a_refused_key_is_closed_without_waiting_for_a_stream() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (b, b_listener) = node(10, gate(false, &calls, LONG, 8)).await;
    let raw = raw_endpoint(11).await;
    let conn = raw_connect(&raw, &b).await;
    let started = Instant::now();
    assert_eq!(
        closed_with(&conn, "refused silent dialer").await,
        u64::from(CloseCode::HANDSHAKE_REJECTED.0)
    );
    assert!(
        started.elapsed() < LONG / 2,
        "closed only at {:?}",
        started.elapsed()
    );
    assert_eq!(calls.load(Ordering::Acquire), 1);
    assert_eq!(b_listener.permits_in_use(), 0);
}

#[tokio::test]
async fn a_silent_dialer_is_cut_at_the_stream_accept_deadline_and_frees_its_permit() {
    let window = Duration::from_millis(300);
    let (b, mut b_listener) = node(12, gate(true, &Arc::new(AtomicUsize::new(0)), window, 1)).await;
    let raw = raw_endpoint(13).await;
    // ★The acceptor's window starts after the handshake this call begins★, so the cut cannot come earlier than `window` from here.
    let dialed = Instant::now();
    let silent = raw_connect(&raw, &b).await;
    wait_until("the silent dialer takes the only permit", || {
        b_listener.permits_in_use() == 1
    })
    .await;
    assert_eq!(
        closed_with(&silent, "silent dialer").await,
        u64::from(CloseCode::PROTOCOL_ERROR.0)
    );
    assert!(
        dialed.elapsed() >= window,
        "cut after {:?}, before the window",
        dialed.elapsed()
    );
    wait_until("the permit returns", || b_listener.permits_in_use() == 0).await;
    assert_eq!(b_listener.queued(), 0);

    // ★The freed permit is the only one★ — a real dial now goes through.
    let (a, _a_listener) = node(14, open_gate()).await;
    let _ends = dial(&a, &address_of(&b)).await.expect("dial");
    let accepted = accept(&mut b_listener).await;
    assert_eq!(accepted.info().peer_key, Some(a.id().to_vec()));
}

// ── Close codes across a real QUIC close ──

#[tokio::test]
async fn a_terminal_reject_code_crosses_and_spends_no_budget() {
    let (a, _a_listener) = node(15, open_gate()).await;
    let (b, b_listener) = node(16, open_gate()).await;
    let accepted = Arc::new(AtomicUsize::new(0));
    let server = serve(b_listener, &accepted, |(mut tx, rx)| {
        Box::pin(async move {
            tx.close(Close::new(CloseCode::HANDSHAKE_REJECTED, "version 1 != 2"))
                .await;
            drop((tx, rx));
        })
    });
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ListeningHandshake),
    );
    let (code, reason) =
        common::wait_incoming(&mut inbox, "Rejected event", |msg| match msg.as_event() {
            Some(TransportEvent::Rejected { code, reason, .. }) => Some((*code, reason.clone())),
            _ => None,
        })
        .await;
    assert_eq!(
        (code, reason.as_str()),
        (CloseCode::HANDSHAKE_REJECTED, "version 1 != 2")
    );
    assert_eq!(
        common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
        PeerState::GaveUp(GaveUpReason::Rejected)
    );
    assert_eq!(accepted.load(Ordering::Acquire), 1);
    server.abort();
}

#[tokio::test]
async fn a_retryable_reject_code_crosses_and_spends_budget() {
    let (a, _a_listener) = node(17, open_gate()).await;
    let (b, b_listener) = node(18, open_gate()).await;
    let accepted = Arc::new(AtomicUsize::new(0));
    let server = serve(b_listener, &accepted, |(mut tx, rx)| {
        Box::pin(async move {
            tx.close(Close::new(CloseCode::HANDSHAKE_RETRYABLE, "stale"))
                .await;
            drop((tx, rx));
        })
    });
    let registry = common::registry(
        Arc::new(a.dialer(peer_protocol())),
        spends_budget_without_waiting(),
    );
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ListeningHandshake),
    );
    let cause = common::wait_incoming(&mut inbox, "ConnectFailed event", |msg| {
        match msg.as_event() {
            Some(TransportEvent::ConnectFailed { cause, .. }) => Some(cause.clone()),
            Some(TransportEvent::Rejected { code, .. }) => {
                panic!("a retryable code read as terminal: {code:?}")
            }
            _ => None,
        }
    })
    .await;
    assert_eq!(
        cause,
        ConnectFailure::Rejected {
            kind: RejectKind::Retryable,
            code: CloseCode::HANDSHAKE_RETRYABLE,
            reason: "stale".into(),
        }
    );
    assert_eq!(
        common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
        PeerState::GaveUp(GaveUpReason::BudgetExhausted)
    );
    assert!(accepted.load(Ordering::Acquire) > 1, "no retry");
    server.abort();
}

// ★The implicit close★ — an acceptor that just drops the link sends QUIC code 0 (the last handle closing); the dialer must read it as "could not connect".
#[tokio::test]
async fn an_implicit_close_is_not_a_rejection() {
    let (a, _a_listener) = node(19, open_gate()).await;
    let (b, b_listener) = node(20, open_gate()).await;
    let accepted = Arc::new(AtomicUsize::new(0));
    let server = serve(b_listener, &accepted, |ends| {
        Box::pin(async move {
            drop(ends);
        })
    });
    let registry = common::registry(
        Arc::new(a.dialer(peer_protocol())),
        spends_budget_without_waiting(),
    );
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ListeningHandshake),
    );
    let cause = common::wait_incoming(&mut inbox, "ConnectFailed event", |msg| {
        match msg.as_event() {
            Some(TransportEvent::ConnectFailed { cause, .. }) => Some(cause.clone()),
            Some(TransportEvent::Rejected { code, .. }) => {
                panic!("an implicit close read as a rejection: {code:?}")
            }
            _ => None,
        }
    })
    .await;
    // ★This message is the `LinkRead::Closed(None)` arm of `handshake_once`★ — a read error would carry the adapter's own text.
    assert_eq!(
        cause,
        ConnectFailure::Unreachable(LinkError::new("peer closed during handshake"))
    );
    assert_eq!(
        common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
        PeerState::GaveUp(GaveUpReason::BudgetExhausted)
    );
    server.abort();
}

#[tokio::test]
async fn a_peer_sent_code_zero_reads_as_a_close_without_a_code() {
    let (a, _a_listener) = node(21, open_gate()).await;
    let (b, mut b_listener) = node(22, open_gate()).await;
    let (_tx, mut rx) = dial(&a, &address_of(&b)).await.expect("dial");
    let (mut b_tx, _b_rx) = accepted_ends(accept(&mut b_listener).await);
    b_tx.close(Close::new(CloseCode(0), "bye")).await;
    assert!(matches!(recv(&mut rx).await, Ok(LinkRead::Closed(None))));
}

#[tokio::test]
async fn a_spoken_close_carries_its_code_and_reason_to_the_dialer() {
    let (a, _a_listener) = node(23, open_gate()).await;
    let (b, mut b_listener) = node(24, open_gate()).await;
    let (_tx, mut rx) = dial(&a, &address_of(&b)).await.expect("dial");
    let (mut b_tx, _b_rx) = accepted_ends(accept(&mut b_listener).await);
    b_tx.close(Close::new(CloseCode::GOING_AWAY, "shutting down"))
        .await;
    match recv(&mut rx).await {
        Ok(LinkRead::Closed(Some(close))) => {
            assert_eq!(close.code, CloseCode::GOING_AWAY);
            assert_eq!(close.reason, "shutting down");
        }
        other => panic!("{other:?}"),
    }
}

// ── Liveness ──

/// ★A peer that stops answering★: its endpoint runs on its own runtime, whose only thread is then blocked — the process is alive, its QUIC stack silent.
/// ★The window is QUIC's connection idle timeout★ (`QUIC_IDLE_TIMEOUT`, measured 30.0 s — `src/iroh.rs` 「link properties」), so this waits that long. The supervisor's
/// own ping / silence cut are off with values `Policy::check` refuses while they are on (write deadline over the ping interval) and a silence cut far shorter
/// than iroh's — had they still armed, the link would end as `Idle` within 2 s.
#[tokio::test]
async fn a_peer_that_stops_answering_ends_the_link_as_a_read_error_at_the_connection_idle_timeout()
{
    let (a, mut a_listener) = node(25, open_gate()).await;
    let a_address = address_of(&a);

    let (dialed_tx, dialed_rx) = std::sync::mpsc::channel::<()>();
    let (frozen_tx, frozen_rx) = std::sync::mpsc::channel::<()>();
    let (thaw_tx, thaw_rx) = std::sync::mpsc::channel::<()>();
    let frozen = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let (b, _b_listener) = node(26, open_gate()).await;
            let (tx, mut rx) = dial(&b, &a_address).await.expect("dial");
            dialed_tx.send(()).expect("signal");
            // ★Freeze only after A's first frame arrived★ — a dial returns once the preamble is buffered, not sent; frozen earlier, A never sees the stream.
            assert!(matches!(recv(&mut rx).await, Ok(LinkRead::Frame(_))));
            frozen_tx.send(()).expect("signal");
            // ★Blocks this runtime's only thread★ — B's QUIC stack stops reading and sending.
            thaw_rx.recv().expect("thaw");
            drop((tx, rx));
            b.close().await;
        });
    });
    tokio::task::spawn_blocking(move || dialed_rx.recv().expect("dialed"))
        .await
        .expect("join");

    let policy = Policy {
        supervisor_keepalive: false,
        ping_interval: Duration::from_secs(1),
        idle_timeout: Duration::from_secs(2),
        write_deadline: Duration::from_secs(5),
        ..Policy::default()
    };
    assert_eq!(policy.check(), Ok(()));
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), policy);
    let (peer, mut inbox) = registry.attach(
        PeerId::new("conn-1"),
        accept(&mut a_listener).await,
        Arc::new(ImmediateHandshake),
    );
    common::wait_state(&peer, "live", |s| s == PeerState::Live).await;
    peer.notify(TestOut::Notice("freeze".into()))
        .expect("notify");
    tokio::task::spawn_blocking(move || frozen_rx.recv().expect("frozen"))
        .await
        .expect("join");
    let started = Instant::now();
    let cause = tokio::time::timeout(Duration::from_secs(90), async {
        while let Some(msg) = inbox.recv().await {
            if let Some(TransportEvent::Disconnected { cause, .. }) = msg.as_event() {
                return Some(*cause);
            }
        }
        None
    })
    .await
    .expect("the link did not end within 90 s")
    .expect("the inbox ended without a disconnect");
    let waited = started.elapsed();

    thaw_tx.send(()).expect("thaw");
    frozen.join().expect("frozen peer thread");

    assert_eq!(
        cause,
        DisconnectCause::ReadFailed,
        "not a read error (after {waited:?})"
    );
    // ★Above iroh's 15 s path idle and near the 30 s connection idle timeout★ — tells the two apart.
    assert!(
        waited >= QUIC_IDLE_TIMEOUT * 3 / 4,
        "ended at {waited:?} — before the connection idle timeout, so not the idle-out"
    );
    assert!(
        waited <= QUIC_IDLE_TIMEOUT + common::PATIENCE,
        "ended at {waited:?} — long after the connection idle timeout"
    );
}

/// ★The supervisor's ping is still on by default★ (only the peer link turns it off), and over this adapter it arrives as a real keepalive frame.
#[tokio::test]
async fn the_supervisor_ping_stays_on_by_default_and_arrives_as_a_keepalive_frame() {
    let (a, _a_listener) = node(27, open_gate()).await;
    let (b, mut b_listener) = node(28, open_gate()).await;
    let policy = Policy {
        ping_interval: Duration::from_millis(200),
        idle_timeout: Duration::from_secs(30),
        write_deadline: Duration::from_millis(100),
        ..Policy::default()
    };
    assert!(policy.supervisor_keepalive);
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), policy);
    let (_peer, _inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ImmediateHandshake),
    );
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    assert!(matches!(
        recv(&mut b_rx).await,
        Ok(LinkRead::Frame(Frame::Keepalive))
    ));
}

// ── Links ──

#[tokio::test]
async fn concurrent_links_between_one_pair_stay_distinct() {
    let (a, mut a_listener) = node(29, open_gate()).await;
    let (b, mut b_listener) = node(30, open_gate()).await;
    // Two links A → B and one B → A, all open at once.
    let (mut l1_tx, mut l1_rx) = dial(&a, &address_of(&b)).await.expect("dial 1");
    let (mut l1b_tx, mut l1b_rx) = accepted_ends(accept(&mut b_listener).await);
    let (mut l2_tx, mut l2_rx) = dial(&a, &address_of(&b)).await.expect("dial 2");
    let (mut l2b_tx, mut l2b_rx) = accepted_ends(accept(&mut b_listener).await);
    let (mut l3_tx, mut l3_rx) = dial(&b, &address_of(&a)).await.expect("dial 3");
    let l3a = accept(&mut a_listener).await;
    assert_eq!(l3a.info().peer_key, Some(b.id().to_vec()));
    let (mut l3a_tx, mut l3a_rx) = accepted_ends(l3a);

    for (tx, text) in [
        (&mut l2_tx, "l2 a->b"),
        (&mut l3_tx, "l3 b->a"),
        (&mut l1_tx, "l1 a->b"),
        (&mut l2b_tx, "l2 b->a"),
        (&mut l1b_tx, "l1 b->a"),
        (&mut l3a_tx, "l3 a->b"),
    ] {
        tx.send(Frame::Text(text.into())).await.expect("send");
    }
    assert_eq!(recv_text(&mut l1b_rx).await, "l1 a->b");
    assert_eq!(recv_text(&mut l2b_rx).await, "l2 a->b");
    assert_eq!(recv_text(&mut l3a_rx).await, "l3 b->a");
    assert_eq!(recv_text(&mut l1_rx).await, "l1 b->a");
    assert_eq!(recv_text(&mut l2_rx).await, "l2 b->a");
    assert_eq!(recv_text(&mut l3_rx).await, "l3 a->b");
}

#[tokio::test]
async fn a_frame_at_the_cap_crosses_and_one_over_it_fails_as_a_value() {
    let (a, _a_listener) = node(31, open_gate()).await;
    let (b, mut b_listener) = node(32, open_gate()).await;
    let (mut tx, _rx) = dial(&a, &address_of(&b)).await.expect("dial");
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);

    let err = tx
        .send(Frame::Binary(vec![1; MAX_PAYLOAD + 1]))
        .await
        .expect_err("over the cap");
    assert!(err.message.contains("cap"), "{err}");
    tx.send(Frame::Binary(vec![7; MAX_PAYLOAD]))
        .await
        .expect("at the cap");
    match recv(&mut b_rx).await {
        Ok(LinkRead::Frame(Frame::Binary(bytes))) => {
            assert_eq!(bytes.len(), MAX_PAYLOAD);
            assert!(bytes.iter().all(|b| *b == 7));
        }
        other => panic!("{other:?}"),
    }
}

/// Each stimulus on a fresh raw connection after a correct preamble: the acceptor's read fails and the dialer is closed with `PROTOCOL_ERROR`.
#[tokio::test]
async fn malformed_and_oversized_frames_close_with_protocol_error() {
    let (b, mut b_listener) = node(33, open_gate()).await;
    let raw = raw_endpoint(34).await;
    let over = u32::try_from(MAX_PAYLOAD + 1).expect("fits");
    let mut oversized = vec![2u8];
    oversized.extend_from_slice(&over.to_be_bytes());
    let cases: Vec<(&str, Vec<u8>, Ending)> = vec![
        ("unknown kind", vec![0xff, 0, 0, 0, 0], Ending::Open),
        (
            "keepalive with a payload",
            vec![3, 0, 0, 0, 1, 0],
            Ending::Open,
        ),
        (
            "text that is not UTF-8",
            vec![1, 0, 0, 0, 2, 0xff, 0xfe],
            Ending::Open,
        ),
        ("over the 512 KiB cap", oversized, Ending::Open),
        ("stream ended inside a frame", vec![1, 0], Ending::Finish),
        ("stream reset", vec![1, 0, 0, 0, 2], Ending::Reset),
    ];
    for (what, bytes, ending) in cases {
        let conn = raw_connect(&raw, &b).await;
        let (mut send, _recv) = conn.open_bi().await.expect("open");
        send.write_all(&[PREAMBLE]).await.expect("preamble");
        // ★Accepted before the stimulus★ — a reset discards unsent data, so a preamble still buffered would be lost with it.
        let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
        send.write_all(&bytes).await.expect("stimulus");
        ending.apply(&mut send);
        assert!(
            recv(&mut b_rx).await.is_err(),
            "{what}: the acceptor read did not fail"
        );
        assert_eq!(
            closed_with(&conn, what).await,
            u64::from(CloseCode::PROTOCOL_ERROR.0),
            "{what}"
        );
    }
}

/// How a raw stimulus leaves its stream.
#[derive(Clone, Copy)]
enum Ending {
    Open,
    Finish,
    Reset,
}

impl Ending {
    fn apply(self, send: &mut iroh::endpoint::SendStream) {
        match self {
            Ending::Open => {}
            Ending::Finish => send.finish().expect("finish"),
            Ending::Reset => send
                .reset(iroh::endpoint::VarInt::from_u32(7))
                .expect("reset"),
        }
    }
}

/// ★A FIN at a frame boundary means "closing" — but only with a close after it★; a peer that ends its stream and never closes is cut after the grace.
#[tokio::test]
async fn a_stream_end_at_a_frame_boundary_without_a_close_is_cut_after_the_grace() {
    let (b, mut b_listener) = node(43, open_gate()).await;
    let raw = raw_endpoint(44).await;
    let conn = raw_connect(&raw, &b).await;
    let (mut send, _recv) = conn.open_bi().await.expect("open");
    send.write_all(&[PREAMBLE, 1, 0, 0, 0, 2, b'h', b'i'])
        .await
        .expect("preamble and one frame");
    Ending::Finish.apply(&mut send);
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    assert_eq!(recv_text(&mut b_rx).await, "hi");
    // ★The grace starts inside this read★ (when it meets the FIN), so the cut cannot come earlier than the grace from here.
    let reading = Instant::now();
    let read = tokio::time::timeout(FIN_CLOSE_GRACE + common::PATIENCE, b_rx.recv())
        .await
        .expect("read cap");
    assert!(read.is_err(), "{read:?}");
    assert!(
        reading.elapsed() >= FIN_CLOSE_GRACE,
        "cut after {:?}",
        reading.elapsed()
    );
    assert_eq!(
        closed_with(&conn, "FIN without a close").await,
        u64::from(CloseCode::PROTOCOL_ERROR.0)
    );
}

#[tokio::test]
async fn a_stream_that_ends_or_resets_before_the_preamble_is_closed_with_protocol_error() {
    let (b, b_listener) = node(45, open_gate()).await;
    let raw = raw_endpoint(46).await;
    for (what, ending) in [("FIN", Ending::Finish), ("RESET", Ending::Reset)] {
        let conn = raw_connect(&raw, &b).await;
        let (mut send, _recv) = conn.open_bi().await.expect("open");
        ending.apply(&mut send);
        assert_eq!(
            closed_with(&conn, what).await,
            u64::from(CloseCode::PROTOCOL_ERROR.0),
            "{what}"
        );
        assert_eq!(b_listener.queued(), 0, "{what}");
    }
    wait_until("the permits return", || b_listener.permits_in_use() == 0).await;
}

// ── Closing delivers the tail ──

/// ★QUIC drops unsent stream data at `CONNECTION_CLOSE`★ — a burst still in the send buffer when the close is asked for must arrive whole, then the code.
#[tokio::test]
async fn close_after_flush_delivers_every_frame_and_then_the_close_code() {
    const FRAMES: usize = 64;
    let (a, _a_listener) = node(47, open_gate()).await;
    let (b, mut b_listener) = node(48, open_gate()).await;
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ImmediateHandshake),
    );
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    common::wait_state(&peer, "live", |s| s == PeerState::Live).await;
    let drain = tokio::spawn(async move { while inbox.recv().await.is_some() {} });

    let pad = "x".repeat(16 << 10);
    for i in 0..FRAMES {
        peer.notify(TestOut::Notice(format!("{i}|{pad}")))
            .expect("notify");
    }
    let flushed = peer.close_after_flush(CloseCode(CloseCode::CONSUMER_BASE), "bye");
    for i in 0..FRAMES {
        let text = recv_text(&mut b_rx).await;
        assert!(text.starts_with(&format!("not|{i}|")), "frame {i} missing");
    }
    match recv(&mut b_rx).await {
        Ok(LinkRead::Closed(Some(close))) => {
            assert_eq!(close.code, CloseCode(CloseCode::CONSUMER_BASE));
            assert_eq!(close.reason, "bye");
        }
        other => panic!("{other:?}"),
    }
    tokio::time::timeout(common::PATIENCE, flushed)
        .await
        .expect("flush cap");
    drain.await.expect("drain");
}

// ── Aborting cuts at once ──

/// Reads until the close, skipping frames still in flight; the close code. Panics: no close within [`common::PATIENCE`].
async fn close_code_after_frames(rx: &mut Box<dyn LinkRx>) -> CloseCode {
    loop {
        match recv(rx).await {
            Ok(LinkRead::Frame(_)) => continue,
            Ok(LinkRead::Closed(Some(close))) => return close.code,
            other => panic!("{other:?}"),
        }
    }
}

/// ★The peer stops reading★: once QUIC flow control holds our writes, `close` would wait for acknowledgements that never come (bounded
/// only by the caller's deadline); `abort` closes the connection at once and the code still reaches the peer.
#[tokio::test]
async fn abort_closes_at_once_while_the_peer_does_not_read() {
    let (a, _a_listener) = node(61, open_gate()).await;
    let (b, mut b_listener) = node(62, open_gate()).await;
    let (mut tx, _rx) = dial(&a, &address_of(&b)).await.expect("dial");
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    let big = "x".repeat(MAX_PAYLOAD);
    let mut stalled = false;
    for _ in 0..1000 {
        if tokio::time::timeout(
            Duration::from_millis(300),
            tx.send(Frame::Text(big.clone())),
        )
        .await
        .is_err()
        {
            stalled = true;
            break;
        }
    }
    assert!(stalled, "flow control never held the writes");
    let started = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(1),
        tx.abort(Close::new(CloseCode::HANDSHAKE_REJECTED, "cut")),
    )
    .await
    .expect("abort returns at once");
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(
        close_code_after_frames(&mut b_rx).await,
        CloseCode::HANDSHAKE_REJECTED
    );
}

/// A live attached peer whose other end's QUIC stack stopped answering (its runtime's only thread blocked, as in the idle-out test
/// above), with a tail written that it never acknowledges — a flushing close waits out the flush deadline (2 s by default) for that
/// acknowledgement.
struct FrozenLink {
    /// Held for the test — a dropped endpoint stalls its own links.
    _endpoint: (IrohEndpoint, IrohListener),
    peer: engram_dashboard_transport::Peer<engram_dashboard_transport::testing::TestWire>,
    /// When the supervisor ended — its inbox's `None` (its state reads `Closed` before the link is dropped).
    ended: tokio::sync::oneshot::Receiver<Instant>,
    drain: tokio::task::JoinHandle<()>,
    thaw: std::sync::mpsc::Sender<()>,
    frozen: std::thread::JoinHandle<()>,
}

async fn frozen_link(seed_a: u8, seed_b: u8) -> FrozenLink {
    let (a, mut a_listener) = node(seed_a, open_gate()).await;
    let a_address = address_of(&a);
    let (dialed_tx, dialed_rx) = std::sync::mpsc::channel::<()>();
    let (frozen_tx, frozen_rx) = std::sync::mpsc::channel::<()>();
    let (thaw, thaw_rx) = std::sync::mpsc::channel::<()>();
    let frozen = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let (b, _b_listener) = node(seed_b, open_gate()).await;
            let (tx, mut rx) = dial(&b, &a_address).await.expect("dial");
            dialed_tx.send(()).expect("signal");
            assert!(matches!(recv(&mut rx).await, Ok(LinkRead::Frame(_))));
            frozen_tx.send(()).expect("signal");
            thaw_rx.recv().expect("thaw");
            drop((tx, rx));
            b.close().await;
        });
    });
    tokio::task::spawn_blocking(move || dialed_rx.recv().expect("dialed"))
        .await
        .expect("join");
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
    let (peer, mut inbox) = registry.attach(
        PeerId::new("conn-1"),
        accept(&mut a_listener).await,
        Arc::new(ImmediateHandshake),
    );
    common::wait_state(&peer, "live", |s| s == PeerState::Live).await;
    let (ended_tx, ended) = tokio::sync::oneshot::channel::<Instant>();
    let drain = tokio::spawn(async move {
        while inbox.recv().await.is_some() {}
        let _ = ended_tx.send(Instant::now());
    });
    peer.notify(TestOut::Notice("freeze".into()))
        .expect("notify");
    tokio::task::spawn_blocking(move || frozen_rx.recv().expect("frozen"))
        .await
        .expect("join");
    // A tail the frozen peer never acknowledges.
    peer.notify(TestOut::Notice("unacknowledged".into()))
        .expect("notify");
    tokio::task::yield_now().await;
    FrozenLink {
        _endpoint: (a, a_listener),
        peer,
        ended,
        drain,
        thaw,
        frozen,
    }
}

impl FrozenLink {
    /// How long after `from` the supervisor ended; thaws and joins the frozen peer.
    async fn ended_after(self, from: Instant) -> Duration {
        let ended = tokio::time::timeout(common::PATIENCE, self.ended)
            .await
            .expect("the supervisor did not end")
            .expect("ended");
        self.thaw.send(()).expect("thaw");
        self.frozen.join().expect("frozen peer thread");
        self.drain.await.expect("drain");
        ended.duration_since(from)
    }
}

/// [`engram_dashboard_transport::Peer::abort`] ends the handle at once although its peer acknowledges nothing.
#[tokio::test]
async fn a_peer_abort_ends_the_link_at_once_while_the_peer_does_not_answer() {
    let link = frozen_link(63, 64).await;
    let started = Instant::now();
    link.peer.abort(CloseCode::HANDSHAKE_REJECTED, "cut");
    let took = link.ended_after(started).await;
    assert!(took < Duration::from_secs(1), "ended after {took:?}");
}

/// ★An abort preempts a graceful close already waiting for delivery★ — the consumer cut the peer, so the flush deadline is not waited out.
#[tokio::test]
async fn an_abort_cuts_a_graceful_close_that_is_waiting_for_delivery() {
    let link = frozen_link(65, 66).await;
    drop(link.peer.close_after_flush(CloseCode::GOING_AWAY, "bye"));
    // The close is in its wait for the frozen peer's acknowledgement once the supervisor left the operating phase.
    common::wait_state(&link.peer, "closing", |s| s == PeerState::Closed).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    link.peer.abort(CloseCode::HANDSHAKE_REJECTED, "cut");
    let took = link.ended_after(started).await;
    // Without the preemption it ends at the flush deadline, about 1.8 s after this abort.
    assert!(took < Duration::from_secs(1), "ended after {took:?}");
}

/// Rejects at once, with a last frame for the dialer to read.
struct RejectWithLast;

impl Handshake for RejectWithLast {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Reject {
            kind: RejectKind::Terminal,
            last: Some(Frame::Text("why: version 1 != 2".into())),
            reason: "version mismatch".into(),
        }
    }

    fn on_frame(&self, _frame: &Frame) -> HandshakeStep {
        self.start()
    }
}

#[tokio::test]
async fn a_rejections_last_frame_reaches_the_dialer_before_the_close() {
    let (a, _a_listener) = node(49, open_gate()).await;
    let (b, mut b_listener) = node(50, open_gate()).await;
    let (_tx, mut rx) = dial(&a, &address_of(&b)).await.expect("dial");
    let b_registry = common::registry(Arc::new(b.dialer(peer_protocol())), Policy::default());
    let (_peer, mut b_inbox) = b_registry.attach(
        PeerId::new("conn-1"),
        accept(&mut b_listener).await,
        Arc::new(RejectWithLast),
    );
    assert_eq!(recv_text(&mut rx).await, "why: version 1 != 2");
    match recv(&mut rx).await {
        Ok(LinkRead::Closed(Some(close))) => {
            assert_eq!(close.code, CloseCode::HANDSHAKE_REJECTED);
            assert_eq!(close.reason, "version mismatch");
        }
        other => panic!("{other:?}"),
    }
    while b_inbox.recv().await.is_some() {}
}

// ── Other endings ──

#[tokio::test]
async fn a_full_permit_pool_closes_with_going_away_and_the_dialer_spends_budget() {
    let (a, _a_listener) = node(51, open_gate()).await;
    let (b, b_listener) = node(52, gate(true, &Arc::new(AtomicUsize::new(0)), LONG, 1)).await;
    // The only permit stays held by a link left in the ready queue.
    let _held = dial(&a, &address_of(&b)).await.expect("dial");
    wait_until("the queued link holds the permit", || {
        b_listener.queued() == 1
    })
    .await;

    let raw = raw_endpoint(53).await;
    let conn = raw_connect(&raw, &b).await;
    assert_eq!(
        closed_with(&conn, "no permit").await,
        u64::from(CloseCode::GOING_AWAY.0)
    );

    let registry = common::registry(
        Arc::new(a.dialer(peer_protocol())),
        spends_budget_without_waiting(),
    );
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ListeningHandshake),
    );
    common::wait_incoming(&mut inbox, "GaveUp event", |msg| match msg.as_event() {
        Some(TransportEvent::GaveUp { .. }) => Some(()),
        Some(TransportEvent::Rejected { code, .. }) => {
            panic!("a full permit pool read as a rejection: {code:?}")
        }
        _ => None,
    })
    .await;
    assert_eq!(
        peer.peer_state(),
        PeerState::GaveUp(GaveUpReason::BudgetExhausted)
    );
}

#[tokio::test]
async fn closing_the_endpoint_closes_its_links_and_ends_the_listener_after_its_queue() {
    let (a, _a_listener) = node(54, open_gate()).await;
    let (b, mut b_listener) = node(55, open_gate()).await;
    let (_l1_tx, mut l1_rx) = dial(&a, &address_of(&b)).await.expect("dial 1");
    let (_l1b_tx, mut l1b_rx) = accepted_ends(accept(&mut b_listener).await);
    let _l2 = dial(&a, &address_of(&b)).await.expect("dial 2");
    wait_until("the second link waits in the queue", || {
        b_listener.queued() == 1
    })
    .await;

    tokio::time::timeout(common::PATIENCE, b.close())
        .await
        .expect("close cap");
    assert!(matches!(recv(&mut l1_rx).await, Ok(LinkRead::Closed(None))));
    assert!(
        recv(&mut l1b_rx).await.is_err(),
        "our own end must fail, not read a close"
    );
    let _queued = accept(&mut b_listener).await;
    let ended = tokio::time::timeout(common::PATIENCE, b_listener.accept())
        .await
        .expect("accept cap");
    assert!(
        ended.is_err(),
        "the listener accepted after its endpoint closed"
    );
}

/// ★A write after the peer closed with a code is `Ok`★ — the code reaches the supervisor through the read side (`src/iroh.rs` 「close mapping」).
#[tokio::test]
async fn a_write_after_the_peers_close_succeeds_and_the_reader_keeps_the_code() {
    let (a, _a_listener) = node(56, open_gate()).await;
    let (b, mut b_listener) = node(57, open_gate()).await;
    let (mut tx, mut rx) = dial(&a, &address_of(&b)).await.expect("dial");
    let (mut b_tx, _b_rx) = accepted_ends(accept(&mut b_listener).await);
    b_tx.close(Close::new(CloseCode::HANDSHAKE_REJECTED, "not paired"))
        .await;
    let code = |read: Result<LinkRead, LinkError>| match read {
        Ok(LinkRead::Closed(Some(close))) => close.code,
        other => panic!("{other:?}"),
    };
    // The close has landed once the reader sees it.
    assert_eq!(code(recv(&mut rx).await), CloseCode::HANDSHAKE_REJECTED);
    tx.send(Frame::Text("late".into()))
        .await
        .expect("a write into a peer-closed link");
    assert_eq!(code(recv(&mut rx).await), CloseCode::HANDSHAKE_REJECTED);
}

#[tokio::test]
async fn a_wrong_preamble_is_closed_before_the_link_is_queued() {
    let (b, b_listener) = node(35, open_gate()).await;
    let raw = raw_endpoint(36).await;
    let conn = raw_connect(&raw, &b).await;
    let (mut send, _recv) = conn.open_bi().await.expect("open");
    send.write_all(&[PREAMBLE.wrapping_add(1)])
        .await
        .expect("preamble");
    assert_eq!(
        closed_with(&conn, "wrong preamble").await,
        u64::from(CloseCode::PROTOCOL_ERROR.0)
    );
    assert_eq!(b_listener.queued(), 0);
    wait_until("the permit returns", || b_listener.permits_in_use() == 0).await;
}

#[tokio::test]
async fn an_alpn_mismatch_is_refused_by_the_quic_handshake() {
    let (a, _a_listener) = node(37, open_gate()).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let (b, b_listener) = node(38, gate(true, &calls, LONG, 8)).await;
    match dial_on(&a, &address_of(&b), shell_protocol()).await {
        Err(DialFailure::Unreachable(err)) => {
            assert!(err.message.contains("iroh connect"), "{err}")
        }
        Err(other) => panic!("not unreachable: {other}"),
        Ok(_) => panic!("a link opened across two ALPNs"),
    }
    assert_eq!(
        calls.load(Ordering::Acquire),
        0,
        "the gate saw a connection the handshake should have refused"
    );
    assert_eq!(b_listener.queued(), 0);
}

/// The dialer's first frame names a version; the acceptor rejects another as terminal.
struct Hello(&'static str);

impl Handshake for Hello {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Send(Frame::Text(self.0.into()))
    }

    fn on_frame(&self, _frame: &Frame) -> HandshakeStep {
        HandshakeStep::Done
    }
}

struct VersionGate(&'static str);

impl Handshake for VersionGate {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Await
    }

    fn on_frame(&self, frame: &Frame) -> HandshakeStep {
        match frame {
            Frame::Text(text) if text == self.0 => HandshakeStep::Done,
            _ => HandshakeStep::Reject {
                kind: RejectKind::Terminal,
                last: None,
                reason: "version mismatch".into(),
            },
        }
    }
}

#[tokio::test]
async fn a_hello_version_mismatch_is_terminal() {
    let (a, _a_listener) = node(39, open_gate()).await;
    let (b, b_listener) = node(40, open_gate()).await;
    let accepted = Arc::new(AtomicUsize::new(0));
    let b_registry = Arc::new(common::registry(
        Arc::new(b.dialer(peer_protocol())),
        Policy::default(),
    ));
    let server = {
        let accepted = accepted.clone();
        let b_registry = b_registry.clone();
        let mut listener = b_listener;
        tokio::spawn(async move {
            let mut inboxes = Vec::new();
            while let Ok(link) = listener.accept().await {
                let n = accepted.fetch_add(1, Ordering::AcqRel);
                let (_peer, inbox) = b_registry.attach(
                    PeerId::new(format!("conn-{n}")),
                    link,
                    Arc::new(VersionGate("hello v2")),
                );
                inboxes.push(inbox);
            }
        })
    };
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(Hello("hello v1")),
    );
    let (code, reason) =
        common::wait_incoming(&mut inbox, "Rejected event", |msg| match msg.as_event() {
            Some(TransportEvent::Rejected { code, reason, .. }) => Some((*code, reason.clone())),
            _ => None,
        })
        .await;
    assert_eq!(
        (code, reason.as_str()),
        (CloseCode::HANDSHAKE_REJECTED, "version mismatch")
    );
    assert_eq!(
        common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
        PeerState::GaveUp(GaveUpReason::Rejected)
    );
    assert_eq!(accepted.load(Ordering::Acquire), 1);
    server.abort();
}

/// ★`accept` keeps losing races★ — a timer arm cancels it again and again while three links land; a version that lost a link on cancel never reaches three.
#[tokio::test]
async fn accept_is_cancel_safe() {
    let (a, _a_listener) = node(41, open_gate()).await;
    let (b, mut b_listener) = node(42, open_gate()).await;
    let target = address_of(&b);
    let dialer = a.dialer(peer_protocol());
    let dials = tokio::spawn(async move {
        let mut held = Vec::new();
        for _ in 0..3 {
            held.push(
                dialer
                    .dial(&target)
                    .await
                    .map_err(|e| e.to_string())
                    .expect("dial"),
            );
        }
        held
    });
    let mut got = 0;
    let mut cancelled = 0usize;
    tokio::time::timeout(common::PATIENCE, async {
        while got < 3 {
            tokio::select! {
                link = b_listener.accept() => {
                    link.expect("accept");
                    got += 1;
                }
                () = tokio::time::sleep(Duration::from_micros(200)) => cancelled += 1,
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("accepted {got} of 3 links after {cancelled} cancelled accepts"));
    assert!(
        cancelled > 0,
        "no accept was ever cancelled — the test measured nothing"
    );
    let _held = dials.await.expect("dials");
}

/// Polls `remote_direct_addrs` until it names one of `expected` — iroh fills it in as the path comes up.
async fn reports_one_of(
    from: &IrohEndpoint,
    peer: &IrohEndpoint,
    expected: &[std::net::SocketAddr],
) {
    let found = tokio::time::timeout(common::PATIENCE, async {
        loop {
            let seen = from.remote_direct_addrs(&peer.id()).await;
            if seen.iter().any(|addr| expected.contains(addr)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(
        found.is_ok(),
        "no direct address among {expected:?} within {:?}",
        common::PATIENCE
    );
}

#[tokio::test]
async fn a_live_link_names_the_direct_address_it_runs_on_from_both_sides() {
    let (a, _a_listener) = node(67, open_gate()).await;
    let (b, mut b_listener) = node(68, open_gate()).await;
    let _ends = dial(&a, &address_of(&b)).await.expect("dial");
    let _accepted = accept(&mut b_listener).await;
    reports_one_of(&a, &b, &b.bound_addrs()).await;
    reports_one_of(&b, &a, &a.bound_addrs()).await;
    assert!(
        a.remote_direct_addrs(&public_key(&[69; 32]))
            .await
            .is_empty(),
        "a key never reached has none"
    );
}

/// Waits on the change signal until `ready` holds for the peer's path.
async fn path_until(
    paths: &mut LinkPaths,
    peer: &IrohEndpoint,
    what: &str,
    ready: impl Fn(Option<LinkPath>) -> bool,
) {
    let found = tokio::time::timeout(common::PATIENCE, async {
        while !ready(paths.now().get(&peer.id()).copied()) {
            paths.changed().await;
        }
    })
    .await;
    assert!(found.is_ok(), "{what} within {:?}", common::PATIENCE);
}

/// Both sides of a loopback link report it as direct at the other's socket through the change signal, and a closed link leaves no path.
#[tokio::test]
async fn a_live_link_reports_its_path_from_both_sides_until_it_closes() {
    let (a, _a_listener) = node(74, open_gate()).await;
    let (b, mut b_listener) = node(75, open_gate()).await;
    let (mut a_paths, mut b_paths) = (a.link_paths(), b.link_paths());
    assert!(a_paths.now().is_empty());
    let ends = dial(&a, &address_of(&b)).await.expect("dial");
    let accepted = accept(&mut b_listener).await;
    let runs_on = |addrs: Vec<std::net::SocketAddr>| move |path| matches!(path, Some(LinkPath::Direct(addr)) if addrs.contains(&addr));
    path_until(&mut a_paths, &b, "a names b", runs_on(b.bound_addrs())).await;
    path_until(&mut b_paths, &a, "b names a", runs_on(a.bound_addrs())).await;
    drop(ends);
    path_until(&mut a_paths, &b, "a forgot b", |path| path.is_none()).await;
    path_until(&mut b_paths, &a, "b forgot a", |path| path.is_none()).await;
    drop(accepted);
}

#[tokio::test]
async fn local_address_changes_end_when_the_endpoint_closes() {
    let (a, _a_listener) = node(70, open_gate()).await;
    let mut changes = a.local_addr_changes();
    a.close().await;
    let ended = tokio::time::timeout(common::PATIENCE, async {
        // A change may still be reported before the close is seen; the stream must end after it.
        while changes.next().await.is_some() {}
    })
    .await;
    assert!(
        ended.is_ok(),
        "the change stream outlived the closed endpoint"
    );
}

#[tokio::test]
async fn an_endpoint_without_the_same_network_has_no_lan_events() {
    let (a, _a_listener) = node(71, open_gate()).await;
    assert!(a.lan_events().await.is_none());
    a.set_lan_name("office");
    a.close().await;
}

// ── Several protocols on one endpoint (ADR-0552) ──

fn offering(seed: u8, protocols: Vec<IrohProtocol>) -> IrohConfig {
    IrohConfig {
        protocols,
        ..config(seed)
    }
}

/// Reads one binary frame and gives its length.
async fn recv_len(rx: &mut Box<dyn LinkRx>) -> usize {
    match recv(rx).await {
        Ok(LinkRead::Frame(Frame::Binary(bytes))) => bytes.len(),
        other => panic!("expected a binary frame, got {other:?}"),
    }
}

/// Both links are dialed by an endpoint that offers nothing itself; each says its protocol and holds both ends to that protocol's cap.
#[tokio::test]
async fn two_protocols_share_one_endpoint_each_with_its_own_cap() {
    let (a, _a_listener) = node_with(offering(80, Vec::new()), open_gate()).await;
    let (b, mut b_listener) = node_with(
        offering(81, vec![peer_protocol(), shell_protocol()]),
        open_gate(),
    )
    .await;
    for protocol in [peer_protocol(), shell_protocol()] {
        let cap = protocol.max_payload;
        let (mut tx, mut rx) = dial_on(&a, &address_of(&b), protocol.clone())
            .await
            .expect("dial");
        let accepted = accept(&mut b_listener).await;
        assert_eq!(accepted.info().protocol, Some(protocol.alpn.clone()));
        let (mut b_tx, mut b_rx) = accepted_ends(accepted);
        for (tx, rx) in [(&mut tx, &mut b_rx), (&mut b_tx, &mut rx)] {
            tx.send(Frame::Binary(vec![1; cap + 1]))
                .await
                .expect_err("over this protocol's cap");
            // Sent and read side by side — a frame larger than QUIC's window needs a reader.
            let (sent, len) = tokio::join!(tx.send(Frame::Binary(vec![1; cap])), recv_len(rx));
            sent.expect("at this protocol's cap");
            assert_eq!(len, cap);
        }
    }
}

/// A frame only the larger protocol allows is refused by the receiving end of the smaller one, whatever the sender's own cap says.
#[tokio::test]
async fn the_receive_cap_is_that_of_the_links_protocol() {
    let (b, mut b_listener) = node_with(
        offering(82, vec![peer_protocol(), shell_protocol()]),
        open_gate(),
    )
    .await;
    let raw = raw_endpoint(83).await;
    let len = u32::try_from(MAX_PAYLOAD + 1).expect("fits");
    let mut frame = vec![PREAMBLE, 2];
    frame.extend_from_slice(&len.to_be_bytes());
    frame.resize(frame.len() + MAX_PAYLOAD + 1, 7);

    let conn = raw_connect_on(&raw, &b, SHELL_ALPN).await;
    let (mut send, _recv) = conn.open_bi().await.expect("open");
    send.write_all(&frame[..1]).await.expect("preamble");
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    let (sent, len) = tokio::join!(send.write_all(&frame[1..]), recv_len(&mut b_rx));
    sent.expect("written");
    assert_eq!(len, MAX_PAYLOAD + 1);

    let conn = raw_connect_on(&raw, &b, ALPN).await;
    let (mut send, _recv) = conn.open_bi().await.expect("open");
    // The header alone — the receiver decides by it.
    send.write_all(&frame[..6]).await.expect("written");
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    assert!(recv(&mut b_rx).await.is_err());
    assert_eq!(
        closed_with(&conn, "over the smaller cap").await,
        u64::from(CloseCode::PROTOCOL_ERROR.0)
    );
}

#[tokio::test]
async fn an_endpoint_that_offers_nothing_is_not_dialed_and_can_start_to_offer() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (a, _a_listener) = node(84, open_gate()).await;
    let (b, mut b_listener) =
        node_with(offering(85, Vec::new()), gate(true, &calls, LONG, 8)).await;
    assert!(matches!(
        dial(&a, &address_of(&b)).await,
        Err(DialFailure::Unreachable(_))
    ));
    assert_eq!(calls.load(Ordering::Acquire), 0, "the gate was asked");

    b.set_protocols(vec![peer_protocol()]).expect("set");
    let _ends = dial(&a, &address_of(&b)).await.expect("dial");
    let _ = accept(&mut b_listener).await;
}

/// The list changes while a link of each kind is live: new dials follow it at once, the live links keep their protocol and cap.
#[tokio::test]
async fn a_changed_protocol_list_applies_to_new_connections_only() {
    let (a, _a_listener) = node(86, open_gate()).await;
    let (b, mut b_listener) = node(87, open_gate()).await;
    let to = address_of(&b);
    let (mut old_tx, _old_rx) = dial(&a, &to).await.expect("dial");
    let (_b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    assert!(dial_on(&a, &to, shell_protocol()).await.is_err());

    b.set_protocols(vec![shell_protocol()]).expect("set");
    let _shell = dial_on(&a, &to, shell_protocol())
        .await
        .expect("offered now");
    assert_eq!(
        accept(&mut b_listener).await.info().protocol.as_deref(),
        Some(SHELL_ALPN)
    );
    match dial(&a, &to).await {
        Err(DialFailure::Unreachable(_)) => {}
        Err(other) => panic!("not unreachable: {other}"),
        Ok(_) => panic!("a protocol taken off the list was accepted"),
    }
    let (sent, len) = tokio::join!(
        old_tx.send(Frame::Binary(vec![1; MAX_PAYLOAD])),
        recv_len(&mut b_rx)
    );
    sent.expect("the live link of the protocol taken off");
    assert_eq!(len, MAX_PAYLOAD);
}

#[tokio::test]
async fn a_protocol_that_cannot_be_offered_leaves_the_list_as_it_was() {
    let (a, _a_listener) = node(88, open_gate()).await;
    let (b, mut b_listener) = node(89, open_gate()).await;
    let nameless = IrohProtocol {
        alpn: Vec::new(),
        max_payload: 8,
    };
    b.set_protocols(vec![shell_protocol(), nameless.clone()])
        .expect_err("a protocol without a name");
    let _ends = dial(&a, &address_of(&b)).await.expect("still offered");
    let _ = accept(&mut b_listener).await;
    assert!(matches!(
        dial_on(&a, &address_of(&b), nameless.clone()).await,
        Err(DialFailure::Unreachable(_))
    ));
    IrohEndpoint::bind(
        offering(90, vec![nameless]),
        open_gate(),
        Arc::new(SystemClock),
    )
    .await
    .expect_err("bind refuses it too");
}

/// What the gate was asked: the dialer's key and the protocol.
type Asked = Arc<std::sync::Mutex<Vec<([u8; 32], Vec<u8>)>>>;

/// ★Decided before any stream★ — neither dialer opens one. One key is accepted on one protocol and refused on the other, ★before a permit is looked for★: the pool is
/// full when the refused one comes, and it is still told why.
#[tokio::test]
async fn the_gate_decides_by_key_and_protocol_before_any_stream() {
    let asked: Asked = Arc::default();
    let policy = IrohAcceptPolicy {
        accept_if: {
            let asked = asked.clone();
            Arc::new(move |key: &[u8; 32], protocol: &[u8]| {
                asked.lock().unwrap().push((*key, protocol.to_vec()));
                if protocol == SHELL_ALPN {
                    Err(LinkRefusal::NotAdded)
                } else {
                    Ok(None)
                }
            })
        },
        max_pending: 1,
        ..open_gate()
    };
    let (b, b_listener) = node_with(
        offering(91, vec![peer_protocol(), shell_protocol()]),
        policy,
    )
    .await;
    let raw = raw_endpoint(92).await;
    let key = *raw.id().as_bytes();
    let _accepted = raw_connect_on(&raw, &b, ALPN).await;
    wait_until("the accepted key takes the only permit", || {
        b_listener.permits_in_use() == 1
    })
    .await;
    let refused = raw_connect_on(&raw, &b, SHELL_ALPN).await;
    assert_eq!(
        closed_with(&refused, "refused").await,
        u64::from(CloseCode::NOT_ADDED.0)
    );
    assert_eq!(
        *asked.lock().unwrap(),
        [(key, ALPN.to_vec()), (key, SHELL_ALPN.to_vec())]
    );
}

/// Two links of one key at once: each brings the pass of its own yes, and a link that never opens its stream takes its pass with it.
#[tokio::test]
async fn what_the_gate_attached_arrives_with_that_link_and_goes_with_a_link_that_does_not() {
    let handed_out = Arc::new(AtomicUsize::new(0));
    let alive = Arc::new(());
    let policy = IrohAcceptPolicy {
        accept_if: {
            let (handed_out, alive) = (handed_out.clone(), alive.clone());
            Arc::new(move |_: &[u8; 32], _: &[u8]| {
                let number = handed_out.fetch_add(1, Ordering::AcqRel) + 1;
                let pass: Pass = Box::new((number, alive.clone()));
                Ok(Some(pass))
            })
        },
        ..open_gate()
    };
    let (b, mut b_listener) = node(93, policy).await;
    let (a, _a_listener) = node(94, open_gate()).await;
    let number = |accepted: &mut Accepted| {
        let pass = accepted.take_pass().expect("a pass");
        assert!(accepted.take_pass().is_none(), "once");
        pass.downcast::<(usize, Arc<()>)>()
            .expect("what the gate gave")
            .0
    };
    let _first = dial(&a, &address_of(&b)).await.expect("dial");
    let mut first = accept(&mut b_listener).await;
    let _second = dial(&a, &address_of(&b)).await.expect("dial");
    let mut second = accept(&mut b_listener).await;
    assert_eq!((number(&mut first), number(&mut second)), (1, 2));

    let raw = raw_endpoint(95).await;
    let silent = raw_connect_on(&raw, &b, ALPN).await;
    wait_until("the third yes", || handed_out.load(Ordering::Acquire) == 3).await;
    wait_until("its pass is held", || Arc::strong_count(&alive) == 3).await;
    silent.close(0u32.into(), b"");
    wait_until("the pass went with the link", || {
        Arc::strong_count(&alive) == 2
    })
    .await;
}

// ── Typed refusals (ADR-0554) ──

fn refusing(why: LinkRefusal, calls: &Arc<AtomicUsize>) -> IrohAcceptPolicy {
    let calls = calls.clone();
    IrohAcceptPolicy {
        accept_if: Arc::new(move |_: &[u8; 32], _: &[u8]| {
            calls.fetch_add(1, Ordering::AcqRel);
            Err(why)
        }),
        ..open_gate()
    }
}

/// The refusal of the first event that carries one.
async fn first_refusal(
    inbox: &mut engram_dashboard_transport::Inbox<engram_dashboard_transport::testing::TestWire>,
) -> LinkRefusal {
    common::wait_incoming(inbox, "a refusal", |msg| {
        msg.as_event().and_then(|event| event.refusal())
    })
    .await
}

#[tokio::test]
async fn each_terminal_refusal_of_the_gate_reaches_the_dialer_as_itself_and_is_not_retried() {
    let (a, _a_listener) = node(93, open_gate()).await;
    for (seed, why) in [
        (94, LinkRefusal::NotAccepted),
        (95, LinkRefusal::NotAdded),
        (96, LinkRefusal::AccessOff),
        (
            97,
            LinkRefusal::Version {
                number: Some(4_000_000_000),
            },
        ),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let (b, _b_listener) = node(seed, refusing(why, &calls)).await;
        let registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
        let (peer, mut inbox) = registry.add(
            PeerId::new("b"),
            address_of(&b),
            Arc::new(ListeningHandshake),
        );
        assert_eq!(first_refusal(&mut inbox).await, why);
        assert_eq!(
            common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
            PeerState::GaveUp(GaveUpReason::Rejected),
            "{why:?}"
        );
        assert_eq!(calls.load(Ordering::Acquire), 1, "{why:?} was retried");
    }
}

#[tokio::test]
async fn going_away_at_the_gate_is_typed_and_retried() {
    let (a, _a_listener) = node(98, open_gate()).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let (b, _b_listener) = node(99, refusing(LinkRefusal::GoingAway, &calls)).await;
    let registry = common::registry(
        Arc::new(a.dialer(peer_protocol())),
        spends_budget_without_waiting(),
    );
    let (peer, mut inbox) = registry.add(
        PeerId::new("b"),
        address_of(&b),
        Arc::new(ListeningHandshake),
    );
    assert_eq!(first_refusal(&mut inbox).await, LinkRefusal::GoingAway);
    assert_eq!(
        common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
        PeerState::GaveUp(GaveUpReason::BudgetExhausted)
    );
    assert_eq!(
        calls.load(Ordering::Acquire),
        2,
        "the first try and one more"
    );
}

/// The dialer waits for the close and does not decide on the frame before it.
struct WaitsForTheClose;

impl Handshake for WaitsForTheClose {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Send(Frame::Text("hello v1".into()))
    }

    fn on_frame(&self, _frame: &Frame) -> HandshakeStep {
        HandshakeStep::Await
    }
}

struct RefusesVersion;

impl Handshake for RefusesVersion {
    fn start(&self) -> HandshakeStep {
        HandshakeStep::Await
    }

    fn on_frame(&self, _frame: &Frame) -> HandshakeStep {
        HandshakeStep::Refuse {
            why: LinkRefusal::Version { number: Some(41) },
            last: Some(Frame::Text("why: version 1 != 41".into())),
        }
    }
}

#[tokio::test]
async fn a_version_refused_in_the_handshake_reaches_the_dialer_with_its_number() {
    let (a, _a_listener) = node(100, open_gate()).await;
    let (b, mut b_listener) = node(101, open_gate()).await;
    let registry = common::registry(Arc::new(a.dialer(peer_protocol())), Policy::default());
    let (peer, mut inbox) =
        registry.add(PeerId::new("b"), address_of(&b), Arc::new(WaitsForTheClose));
    let b_registry = common::registry(Arc::new(b.dialer(peer_protocol())), Policy::default());
    let (_b_peer, _b_inbox) = b_registry.attach(
        PeerId::new("conn-1"),
        accept(&mut b_listener).await,
        Arc::new(RefusesVersion),
    );
    assert_eq!(
        first_refusal(&mut inbox).await,
        LinkRefusal::Version { number: Some(41) }
    );
    assert_eq!(
        common::wait_state(&peer, "give up", |s| matches!(s, PeerState::GaveUp(_))).await,
        PeerState::GaveUp(GaveUpReason::Rejected)
    );
}

// ── The network changed ──

#[tokio::test]
async fn a_live_link_survives_a_reported_network_change() {
    let (a, _a_listener) = node(102, open_gate()).await;
    let (b, mut b_listener) = node(103, open_gate()).await;
    let (mut tx, mut rx) = dial(&a, &address_of(&b)).await.expect("dial");
    let (mut b_tx, mut b_rx) = accepted_ends(accept(&mut b_listener).await);
    tokio::time::timeout(common::PATIENCE, a.network_change())
        .await
        .expect("the call returns");
    tx.send(Frame::Text("after".into())).await.expect("send");
    assert_eq!(recv_text(&mut b_rx).await, "after");
    b_tx.send(Frame::Text("back".into())).await.expect("send");
    assert_eq!(recv_text(&mut rx).await, "back");
}

/// Counts the dials it passes on.
struct CountedDialer {
    inner: engram_dashboard_transport::iroh::IrohDialer,
    dials: Arc<AtomicUsize>,
}

impl Dialer for CountedDialer {
    fn dial(
        &self,
        addr: &Address,
    ) -> futures_util::future::BoxFuture<'_, Result<Ends, DialFailure>> {
        self.dials.fetch_add(1, Ordering::AcqRel);
        self.inner.dial(addr)
    }
}

/// What a consumer does when it comes back and its link is presumed dead: `drop_link_in`, and `reconnect_if_waiting` once the peer backs off. The other end does
/// not answer, so the drop costs the write deadline (its close waits for the tail) and not QUIC's idle timeout; the backoff (a minute here) is skipped.
#[tokio::test]
async fn a_link_dropped_as_lost_is_dialed_again_without_the_idle_timeout_or_the_backoff() {
    let (address_tx, address_rx) = tokio::sync::oneshot::channel::<Address>();
    let (frozen_tx, frozen_rx) = tokio::sync::oneshot::channel::<()>();
    let (thaw_tx, thaw_rx) = std::sync::mpsc::channel::<()>();
    let frozen = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let (b, mut b_listener) = node(104, open_gate()).await;
            address_tx.send(address_of(&b)).expect("signal");
            let (tx, mut rx) = accepted_ends(accept(&mut b_listener).await);
            assert!(matches!(recv(&mut rx).await, Ok(LinkRead::Frame(_))));
            frozen_tx.send(()).expect("signal");
            // ★Blocks this runtime's only thread★ — B's QUIC stack stops reading and sending.
            thaw_rx.recv().expect("thaw");
            drop((tx, rx));
            b.close().await;
        });
    });
    let (a, _a_listener) = node(105, open_gate()).await;
    let dials = Arc::new(AtomicUsize::new(0));
    let policy = Policy {
        supervisor_keepalive: false,
        write_deadline: Duration::from_millis(300),
        reconnect: ReconnectPolicy {
            base: LONG,
            cap: LONG,
            ..ReconnectPolicy::default()
        },
        ..Policy::default()
    };
    let registry = common::registry(
        Arc::new(CountedDialer {
            inner: a.dialer(peer_protocol()),
            dials: dials.clone(),
        }),
        policy,
    );
    let (peer, _inbox) = registry.add(
        PeerId::new("b"),
        address_rx.await.expect("address"),
        Arc::new(ImmediateHandshake),
    );
    common::wait_state(&peer, "live", |s| s == PeerState::Live).await;
    peer.notify(TestOut::Notice("freeze".into()))
        .expect("notify");
    frozen_rx.await.expect("frozen");
    peer.notify(TestOut::Notice("unacknowledged".into()))
        .expect("notify");

    let started = Instant::now();
    peer.drop_link_in(peer.generation(), DisconnectCause::Idle);
    common::wait_state(&peer, "backoff", |s| s == PeerState::Backoff).await;
    // Published before the old link is closed; the wait below covers that close.
    peer.reconnect_if_waiting();
    wait_until("the second dial", || dials.load(Ordering::Acquire) == 2).await;
    let took = started.elapsed();

    thaw_tx.send(()).expect("thaw");
    frozen.join().expect("frozen peer thread");
    assert!(took < QUIC_IDLE_TIMEOUT / 2, "took {took:?}");
}
