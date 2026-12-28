//! Tests of the daemon's transport adapter.
//!
//! Two harnesses: synthetic inbox items drive the read · dispatch · bypass tasks without a socket (ADR-0129), and a real loopback listener drives the whole connection life (`Server::serve`) with a tokio-tungstenite client.

use super::*;

use std::sync::atomic::AtomicBool;

use engram_dashboard_protocol::handshake::AuthFrame;
use engram_dashboard_protocol::Secret;
use engram_dashboard_transport::Arrival;
use futures_util::SinkExt;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

// ── fakes ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Eq)]
enum SeenFrame {
    Text(String),
    Binary(Vec<u8>),
    Close(String),
}

#[derive(Default)]
struct FakeFrameSink {
    frames: Mutex<Vec<SeenFrame>>,
    /// When on, every `try_send`/`send` fails — makes 「the outbound queue is saturated too」 without a time limit.
    refuse: AtomicBool,
}

impl FakeFrameSink {
    /// An outlet that accepts no frame (a connection whose outbound queue is saturated or closed).
    fn refusing() -> Self {
        Self {
            refuse: AtomicBool::new(true),
            ..Self::default()
        }
    }

    fn frames(&self) -> Vec<String> {
        self.frames
            .lock()
            .unwrap()
            .iter()
            .map(|f| match f {
                SeenFrame::Text(s) => format!("text:{s}"),
                SeenFrame::Binary(b) => format!("bin:{}", b.len()),
                SeenFrame::Close(r) => format!("close:{r}"),
            })
            .collect()
    }
}

impl FrameSink for FakeFrameSink {
    fn try_send(&self, frame: Frame) -> Result<(), FrameError> {
        if self.refuse.load(Ordering::Acquire) {
            return Err(FrameError);
        }
        let seen = match frame {
            Frame::Text(s) => SeenFrame::Text(s),
            Frame::Binary(b) => SeenFrame::Binary(b),
            Frame::Close(r) => SeenFrame::Close(r),
        };
        self.frames.lock().unwrap().push(seen);
        Ok(())
    }

    fn try_send_counted(&self, bytes: Vec<u8>, _permit: Box<dyn Send>) -> Result<(), FrameError> {
        // No queue here — the frame is gone when this returns, and its permit with it.
        self.try_send(Frame::Binary(bytes))
    }

    fn send(&self, frame: Frame) -> BoxFuture<'_, Result<(), FrameError>> {
        Box::pin(async move { self.try_send(frame) })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum HandlerCall {
    Connect(ConnId),
    Text(ConnId, String),
    /// Only the payload length — content is not this seam's concern.
    Binary(ConnId, usize),
    Disconnect(ConnId),
}

struct FakeHandler {
    calls: Mutex<Vec<HandlerCall>>,
    /// On receiving this text it returns `ConnFlow::Close` (for verifying exit from the receive loop).
    close_on: Option<String>,
    /// On receiving this text it puts `Frame::Close` in the queue and then waits on [`Self::slow_gate`] — the link ends on the write side while dispatch is stuck inside the handler.
    close_then_hang_on: Option<String>,
    /// On receiving this text it puts `Text("hi")` · `Binary([1, 2, 3])` · `Close` in that order and returns Continue.
    emit_on: Option<String>,
    /// On receiving this text it puts `Text("ack")` and returns `ConnFlow::Close`.
    ack_close_on: Option<String>,
    /// [`backlog_frame`]s that `emit_on` · `ack_close_on` put before their own frames.
    backlog: usize,
    /// Notified once `emit_on` has put all its frames, the close included.
    emitted: Arc<Notify>,
    /// On receiving this text it `try_send`s this many frames without yielding; records the index of the first refusal.
    flood_on: Option<(String, usize)>,
    flood_refused_at: Mutex<Option<usize>>,
    /// After `on_connect` puts in the greeting frame, it waits here; meanwhile the test feeds commands and checks none is processed (the read task is not started yet).
    connect_gate: Option<Arc<Notify>>,
    /// Signals that 1 `on_text` has started, so the test proceeds regardless of client close timing.
    text_seen: Arc<Notify>,
    /// On receiving this text it waits inside `on_text` until [`Self::slow_gate`] opens.
    /// ★Avoids timing assumptions★: a sleep would close the window on a slow runner and give a false positive. The gate stays closed until the test opens it.
    slow_on: Option<String>,
    slow_gate: Arc<Notify>,
    /// The priority-lane version of [`Self::slow_on`]. Only by locking it separately from the arrival-order lane can 「arrival order is finished but the priority lane is still held by one item」 be created.
    bypass_gate_on: Option<String>,
    bypass_gate: Arc<Notify>,
    /// Weak reference to the frame outlet `on_connect` received. ★This fake must never keep a strong reference★ — one stray `Arc` makes upgrade always succeed and the abort tests always fail on correct code.
    frames_weak: Mutex<Option<std::sync::Weak<dyn FrameSink>>>,
    /// Whether this connection was still in the fan-out registry at `on_disconnect` (cleanup order).
    registry: Option<ConnRegistry>,
    registered_at_disconnect: Mutex<Option<bool>>,
    /// How many times `on_inbound_saturated` was asked.
    saturated_calls: AtomicU64,
}

impl FakeHandler {
    fn new(close_on: Option<&str>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            close_on: close_on.map(|s| s.to_string()),
            close_then_hang_on: None,
            emit_on: None,
            ack_close_on: None,
            backlog: 0,
            emitted: Arc::new(Notify::new()),
            flood_on: None,
            flood_refused_at: Mutex::new(None),
            connect_gate: None,
            text_seen: Arc::new(Notify::new()),
            slow_on: None,
            slow_gate: Arc::new(Notify::new()),
            bypass_gate_on: None,
            bypass_gate: Arc::new(Notify::new()),
            frames_weak: Mutex::new(None),
            registry: None,
            registered_at_disconnect: Mutex::new(None),
            saturated_calls: AtomicU64::new(0),
        }
    }

    /// A variant where `on_text` does not return until `slow_gate` is opened.
    fn blocking_on(slow_on: &str) -> Self {
        Self {
            slow_on: Some(slow_on.to_string()),
            ..Self::new(None)
        }
    }

    /// A variant locking the two lanes each — the arrival-order lane with `slow_on`, the priority lane with `bypass_gate_on`.
    fn blocking_on_both(slow_on: &str, bypass_gate_on: &str) -> Self {
        Self {
            bypass_gate_on: Some(bypass_gate_on.to_string()),
            ..Self::blocking_on(slow_on)
        }
    }

    /// For connection-task order verification — peeks into the registry and catches on_connect with a gate.
    fn probing(registry: ConnRegistry, connect_gate: Arc<Notify>) -> Self {
        Self {
            registry: Some(registry),
            connect_gate: Some(connect_gate),
            ..Self::new(None)
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| match c {
                HandlerCall::Connect(id) => format!("connect:{id}"),
                HandlerCall::Text(id, t) => format!("text:{id}:{t}"),
                HandlerCall::Binary(id, n) => format!("binary:{id}:{n}"),
                HandlerCall::Disconnect(id) => format!("disconnect:{id}"),
            })
            .collect()
    }

    fn registered_at_disconnect(&self) -> Option<bool> {
        *self.registered_at_disconnect.lock().unwrap()
    }

    /// In correct code no frame of this connection is processed before `on_connect` finishes (its read task does not exist yet).
    fn assert_nothing_processed_yet(&self, conn_id: ConnId, at: &str) {
        let calls = self.calls.lock().unwrap();
        let mine = calls.iter().any(|c| match c {
            HandlerCall::Connect(id)
            | HandlerCall::Text(id, _)
            | HandlerCall::Binary(id, _)
            | HandlerCall::Disconnect(id) => *id == conn_id,
        });
        assert!(
            !mine,
            "a frame was processed before on_connect({at}) — read_task was spawned first: {calls:?}"
        );
    }

    fn put_backlog(&self, frames: &Arc<dyn FrameSink>) {
        for i in 0..self.backlog {
            frames
                .try_send(Frame::Text(backlog_frame(i)))
                .expect("the backlog fits the outbound queue");
        }
    }

    fn frames_still_held(&self) -> bool {
        self.frames_weak
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|w| w.upgrade())
            .is_some()
    }
}

impl ConnectionHandler for FakeHandler {
    fn on_connect<'a>(
        &'a self,
        conn_id: ConnId,
        frames: &'a Arc<dyn FrameSink>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            *self.frames_weak.lock().unwrap() = Some(Arc::downgrade(frames));
            self.assert_nothing_processed_yet(conn_id, "before entering the gate");
            let _ = frames.send(Frame::Text("greeting".into())).await;
            if let Some(gate) = &self.connect_gate {
                gate.notified().await;
            }
            // ★Assertion after the gate★: during the window until the gate opens (commands fed in advance), it catches a wrongly spawned read task processing a command.
            self.assert_nothing_processed_yet(conn_id, "after passing the gate");
            self.calls
                .lock()
                .unwrap()
                .push(HandlerCall::Connect(conn_id));
        })
    }

    fn on_text<'a>(
        &'a self,
        conn_id: ConnId,
        text: &'a str,
        frames: &'a Arc<dyn FrameSink>,
    ) -> BoxFuture<'a, ConnFlow> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push(HandlerCall::Text(conn_id, text.to_string()));
            self.text_seen.notify_one();
            if let Some((flood, count)) = &self.flood_on {
                if flood == text {
                    for i in 0..*count {
                        if frames.try_send(Frame::Text(format!("flood-{i}"))).is_err() {
                            *self.flood_refused_at.lock().unwrap() = Some(i);
                            break;
                        }
                    }
                }
            }
            if self.emit_on.as_deref() == Some(text) {
                self.put_backlog(frames);
                let _ = frames.try_send(Frame::Text("hi".into()));
                let _ = frames.try_send(Frame::Binary(vec![1, 2, 3]));
                let _ = frames.try_send(Frame::Close("bye".into()));
                self.emitted.notify_one();
            }
            if self.ack_close_on.as_deref() == Some(text) {
                self.put_backlog(frames);
                let _ = frames.try_send(Frame::Text("ack".into()));
                return ConnFlow::Close;
            }
            if self.close_then_hang_on.as_deref() == Some(text) {
                let _ = frames.try_send(Frame::Close("test: the write side ends first".into()));
                self.slow_gate.notified().await;
            }
            if self.slow_on.as_deref() == Some(text) {
                self.slow_gate.notified().await;
            }
            if self.bypass_gate_on.as_deref() == Some(text) {
                self.bypass_gate.notified().await;
            }
            if self.close_on.as_deref() == Some(text) {
                ConnFlow::Close
            } else {
                ConnFlow::Continue
            }
        })
    }

    fn on_binary<'a>(
        &'a self,
        conn_id: ConnId,
        payload: &'a [u8],
        _frames: &'a Arc<dyn FrameSink>,
    ) -> BoxFuture<'a, ConnFlow> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push(HandlerCall::Binary(conn_id, payload.len()));
            ConnFlow::Continue
        })
    }

    /// This fake skips the lane only for text starting with "bypass:". It refuses the rest and records the refusal (to tell it from silent loss), splitting into [`Saturated::Unanswered`] by reply result like the production handler.
    fn on_inbound_saturated(
        &self,
        _conn_id: ConnId,
        text: &str,
        frames: &Arc<dyn FrameSink>,
    ) -> Saturated {
        self.saturated_calls.fetch_add(1, Ordering::AcqRel);
        if text.starts_with("bypass:") {
            return Saturated::Bypass;
        }
        match frames.try_send(Frame::Text(format!("refused:{text}"))) {
            Ok(()) => Saturated::Refused,
            Err(_) => Saturated::Unanswered,
        }
    }

    fn on_disconnect(&self, conn_id: ConnId) {
        if let Some(registry) = &self.registry {
            *self.registered_at_disconnect.lock().unwrap() = Some(registry.contains(conn_id));
        }
        self.calls
            .lock()
            .unwrap()
            .push(HandlerCall::Disconnect(conn_id));
    }
}

struct FakeFactory {
    handler: Arc<FakeHandler>,
}

impl ConnectionHandlerFactory for FakeFactory {
    fn handler_for(&self, _: ConnId, _: ConnOrigin) -> Arc<dyn ConnectionHandler> {
        self.handler.clone()
    }
    fn handshake_error_frame(&self, message: &str) -> Option<String> {
        Some(message.to_string())
    }
}

// ── synthetic inbox harness ───────────────────────────────────────────────────────────

fn arrival(msg: RawIn) -> Incoming<DaemonWire> {
    Incoming::Message(Arrival {
        peer: PeerId::new("test"),
        generation: Generation(1),
        msg,
    })
}

fn text_item(s: &str) -> Incoming<DaemonWire> {
    arrival(RawIn::Text(s.to_string()))
}

fn binary_item(bytes: Vec<u8>) -> Incoming<DaemonWire> {
    arrival(RawIn::Binary(bytes))
}

fn closed_item(cause: DisconnectCause) -> Incoming<DaemonWire> {
    Incoming::Event(TransportEvent::Closed {
        peer: PeerId::new("test"),
        generation: Generation(1),
        cause,
    })
}

fn new_rx_bytes() -> RxBytes {
    Arc::new(AtomicUsize::new(0))
}

/// Runs the read layer and processing layer together in the actual arrangement (chained through the inbound queue) — a minimal reproduction of the connection task's wiring; returns after both finish.
async fn run_read_and_dispatch<S>(
    incoming: S,
    frames: Arc<dyn FrameSink>,
    handler: Arc<dyn ConnectionHandler>,
    conn_id: ConnId,
) where
    S: Stream<Item = Incoming<DaemonWire>> + Unpin + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<Inbound>(CONN_RX_CAP);
    let rx_bytes = new_rx_bytes();
    let (bypass_tx, bypass_rx) = mpsc::channel::<Inbound>(CONN_BYPASS_CAP);
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let read = tokio::spawn(read_task(
        incoming,
        tx,
        bypass_tx,
        rx_bytes.clone(),
        frames.clone(),
        handler.clone(),
        conn_id,
        async move {
            let _ = stop_rx.await;
        },
    ));
    let bypass = tokio::spawn(bypass_task(
        bypass_rx,
        frames.clone(),
        handler.clone(),
        conn_id,
        ConnOrigin::App,
    ));
    dispatch_task(rx, rx_bytes, frames, handler, conn_id, ConnOrigin::App).await;
    // Same disposition as the connection task's "dispatch finished first" branch.
    let _ = stop_tx.send(());
    let _ = read.await;
    finish_bypass_lane(bypass, conn_id).await;
}

#[tokio::test]
async fn handler_sees_connect_then_frames_then_disconnect() {
    let fake_sink = Arc::new(FakeFrameSink::default());
    let frames: Arc<dyn FrameSink> = fake_sink.clone();
    let fake = Arc::new(FakeHandler::new(None));
    let handler: Arc<dyn ConnectionHandler> = fake.clone();

    handler.on_connect(7, &frames).await;
    run_read_and_dispatch(
        futures_util::stream::iter(vec![
            text_item("cmd"),
            binary_item(vec![1, 2, 3]),
            closed_item(DisconnectCause::PeerClosed),
            text_item("after-close"),
        ]),
        frames.clone(),
        handler.clone(),
        7,
    )
    .await;
    handler.on_disconnect(7);

    assert_eq!(
        fake.calls(),
        vec![
            "connect:7",
            "text:7:cmd",
            "binary:7:3",
            "disconnect:7", // Items after the end are not consumed
        ]
    );
    assert_eq!(
        fake_sink.frames(),
        vec!["text:greeting"],
        "the frame on_connect pushed goes out through the single outlet"
    );
}

/// When the processing layer receives `ConnFlow::Close` it stops on the spot; frames already queued behind it are not processed.
#[tokio::test]
async fn close_flow_from_on_text_stops_the_dispatch_row() {
    let frames: Arc<dyn FrameSink> = Arc::new(FakeFrameSink::default());
    let fake = Arc::new(FakeHandler::new(Some("stop")));
    let handler: Arc<dyn ConnectionHandler> = fake.clone();

    run_read_and_dispatch(
        futures_util::stream::iter(vec![
            text_item("go"),
            text_item("stop"),
            text_item("unreachable"),
        ]),
        frames,
        handler,
        3,
    )
    .await;

    assert_eq!(
        fake.calls(),
        vec!["text:3:go", "text:3:stop"],
        "on ConnFlow::Close processing stops on the spot (later ones do not run even if queued)"
    );
}

/// ★Regression net for socket head-of-line blocking★ — while one handler call runs, input · kill · another activation for other agents sent by the same client must still be taken out.
///
/// ★Measures two things at once★: ① while the handler is held by one command, the rest of the items are all read ② processing is still one at a time in arrival order. ① alone misses a regression that "got faster by dropping order"; ② alone stays green with the original defect.
#[tokio::test]
async fn the_read_loop_runs_ahead_while_a_handler_call_is_still_running() {
    let frames: Arc<dyn FrameSink> = Arc::new(FakeFrameSink::default());
    let fake = Arc::new(FakeHandler::blocking_on("slow"));
    let handler: Arc<dyn ConnectionHandler> = fake.clone();

    let yielded = Arc::new(AtomicU64::new(0));
    let counter = yielded.clone();
    let incoming = futures_util::stream::iter(vec![
        text_item("slow"),
        text_item("other-agent-input"),
        text_item("kill"),
        binary_item(vec![9, 9]),
        text_item("tail"),
    ])
    .inspect(move |_| {
        counter.fetch_add(1, Ordering::Release);
    });

    let (tx, rx) = mpsc::channel::<Inbound>(CONN_RX_CAP);
    let rx_bytes = new_rx_bytes();
    let (bypass_tx, _bypass_rx) = mpsc::channel::<Inbound>(CONN_BYPASS_CAP);
    let read = tokio::spawn(read_task(
        incoming,
        tx,
        bypass_tx,
        rx_bytes.clone(),
        frames.clone(),
        handler.clone(),
        5,
        std::future::pending::<()>(),
    ));
    let dispatch = tokio::spawn(dispatch_task(
        rx,
        rx_bytes,
        frames,
        handler,
        5,
        ConnOrigin::App,
    ));

    tokio::time::timeout(Duration::from_secs(5), fake.text_seen.notified())
        .await
        .expect("the first command must reach the handler");

    let mut all_read = false;
    for _ in 0..500 {
        if yielded.load(Ordering::Acquire) == 5 {
            all_read = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        all_read,
        "the remaining frames were not taken out while the handler was held by the first command — head-of-line blocking regression"
    );
    assert_eq!(
        fake.calls(),
        vec!["text:5:slow"],
        "even if reading runs ahead, processing is one at a time — the next must not start before the previous call returns"
    );

    fake.slow_gate.notify_one();
    tokio::time::timeout(Duration::from_secs(10), dispatch)
        .await
        .expect("once the gate opens, the processing row must end")
        .unwrap();
    let _ = read.await;

    assert_eq!(
        fake.calls(),
        vec![
            "text:5:slow",
            "text:5:other-agent-input",
            "text:5:kill",
            "binary:5:2",
            "text:5:tail",
        ],
        "even through the queue, the processing order stays the arrival order"
    );
}

/// ★If the inbound lane has no room for cancellation, a `Kill` starves behind it the moment the lane fills★.
///
/// ★The point is not 「there is a priority lane」 but 「reading does not stop」★: `Kill` is placed as a frame arriving after the lane is full, with one more ordinary command before it to check that the loop disposed of that one and kept reading.
#[tokio::test]
async fn a_cancel_still_gets_through_a_saturated_inbound_queue() {
    let sink = Arc::new(FakeFrameSink::default());
    let frames: Arc<dyn FrameSink> = sink.clone();
    let fake = Arc::new(FakeHandler::blocking_on("slow"));
    let handler: Arc<dyn ConnectionHandler> = fake.clone();

    // Fill the lane completely: 1 frame held at the gate + CONN_RX_CAP frames to fill the lane.
    let mut items = vec![text_item("slow")];
    for i in 0..CONN_RX_CAP {
        items.push(text_item(&format!("filler-{i}")));
    }
    // ★Main point★ — two frames arriving while the lane has no room.
    items.push(text_item("overflow-ordered"));
    items.push(text_item("bypass:kill"));

    let (tx, rx) = mpsc::channel::<Inbound>(CONN_RX_CAP);
    let rx_bytes = new_rx_bytes();
    let (bypass_tx, bypass_rx) = mpsc::channel::<Inbound>(CONN_BYPASS_CAP);
    let read = tokio::spawn(read_task(
        futures_util::stream::iter(items),
        tx,
        bypass_tx,
        rx_bytes.clone(),
        frames.clone(),
        handler.clone(),
        11,
        std::future::pending::<()>(),
    ));
    let bypass = tokio::spawn(bypass_task(
        bypass_rx,
        frames.clone(),
        handler.clone(),
        11,
        ConnOrigin::App,
    ));
    let dispatch = tokio::spawn(dispatch_task(
        rx,
        rx_bytes,
        frames,
        handler,
        11,
        ConnOrigin::App,
    ));

    let mut cancelled = false;
    for _ in 0..500 {
        if fake.calls().iter().any(|c| c == "text:11:bypass:kill") {
            cancelled = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        cancelled,
        "the cancel did not pass while the lane was full — no-cancel-room regression: {:?}",
        fake.calls()
    );
    // ★Measures the set, not the order★ — the two lanes are different tasks.
    let ran: Vec<String> = fake.calls();
    assert!(
        ran.iter()
            .all(|c| c == "text:11:slow" || c == "text:11:bypass:kill"),
        "something other than the cancel skipped the lane (or the blocked lane ran): {ran:?}"
    );
    // ★The overflowed ordinary command does not vanish silently★ — this fake's refusal reply is the evidence.
    assert!(
        sink.frames()
            .iter()
            .any(|f| f == "text:refused:overflow-ordered"),
        "the overflowing command was discarded without a reply: {:?}",
        sink.frames()
    );

    fake.slow_gate.notify_one();
    let _ = tokio::time::timeout(Duration::from_secs(10), dispatch).await;
    read.abort();
    bypass.abort();
}

/// ★Entries remain but the bytes fill first★ — regression net for [`CONN_RX_MAX_BYTES`].
///
/// ★Why two large frames★: the decision uses the fill level before adding, so one frame arriving at an empty lane always goes in. What exceeds the budget is from the next frame on.
#[tokio::test]
async fn the_inbound_row_is_bounded_by_bytes_not_only_by_slots() {
    let sink = Arc::new(FakeFrameSink::default());
    let frames: Arc<dyn FrameSink> = sink.clone();
    let fake = Arc::new(FakeHandler::blocking_on("slow"));
    let handler: Arc<dyn ConnectionHandler> = fake.clone();

    // Two frames each one byte over half the budget — two exceed it, using only three of the 64 entries.
    let big = "x".repeat(CONN_RX_MAX_BYTES / 2 + 1);
    let items = vec![
        text_item("slow"),
        text_item(&big),
        text_item(&big),
        text_item("after-budget"),
    ];

    let (tx, rx) = mpsc::channel::<Inbound>(CONN_RX_CAP);
    let rx_bytes = new_rx_bytes();
    let (bypass_tx, _bypass_rx) = mpsc::channel::<Inbound>(CONN_BYPASS_CAP);
    let read = tokio::spawn(read_task(
        futures_util::stream::iter(items),
        tx,
        bypass_tx,
        rx_bytes.clone(),
        frames.clone(),
        handler.clone(),
        21,
        std::future::pending::<()>(),
    ));
    let dispatch = tokio::spawn(dispatch_task(
        rx,
        rx_bytes,
        frames,
        handler,
        21,
        ConnOrigin::App,
    ));

    // The read loop finishes after scanning all items (it does not stop on exceeding the budget).
    tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .expect("the read loop must not stop at a budget overrun")
        .unwrap();

    assert!(
        sink.frames()
            .iter()
            .any(|f| f == "text:refused:after-budget"),
        "let it through because entries were left — the byte budget did not apply: {:?}",
        sink.frames()
    );
    tokio::time::timeout(Duration::from_secs(5), fake.text_seen.notified())
        .await
        .expect("the consumer must pick up the first frame");
    assert_eq!(
        fake.calls(),
        vec!["text:21:slow"],
        "the consumer must still be held by the first frame (if the lane empties, this test's premise collapses)"
    );

    fake.slow_gate.notify_one();
    let _ = tokio::time::timeout(Duration::from_secs(10), dispatch).await;
}

/// ★If the refusal cannot be sent as a reply, feeding ends — and the inbox is still drained to its end★ — regression net for [`Saturated::Unanswered`].
///
/// ★Catches★: the read layer treating `Unanswered` like `Refused` and continuing to ask for dispositions. Observation = how many times the upper layer was asked: once if feeding stopped, three times (trigger + two tails) if not.
/// ★The inbox is not left undrained★ — every item is still taken out (and discarded), so the transport's cleanup is not held by this connection (transport receiver invariant 5).
/// ★Do not start the consumer★: with only the receiving end kept alive, the lane fills at exactly `CONN_RX_CAP` frames, so the decision is deterministic.
#[tokio::test]
async fn a_refusal_that_could_not_be_sent_stops_feeding_but_drains_the_inbox() {
    // An outlet accepting no frame = the outbound queue is saturated too.
    let frames: Arc<dyn FrameSink> = Arc::new(FakeFrameSink::refusing());
    let fake = Arc::new(FakeHandler::new(None));
    let handler: Arc<dyn ConnectionHandler> = fake.clone();

    let mut items = Vec::new();
    for i in 0..CONN_RX_CAP {
        items.push(text_item(&format!("filler-{i}")));
    }
    items.push(text_item("unanswerable")); // That one frame where the lane is full and no reply can be sent either
    items.push(text_item("tail-1"));
    items.push(text_item("tail-2"));
    let total = items.len();

    let pulled = Arc::new(AtomicU64::new(0));
    let counter = pulled.clone();
    let incoming = futures_util::stream::iter(items).inspect(move |_| {
        counter.fetch_add(1, Ordering::Release);
    });

    // ★Keep the receiving end alive★ — dropped, the first `try_send` is cut by Closed and the test would measure "no consumer" rather than saturation.
    let (tx, _rx) = mpsc::channel::<Inbound>(CONN_RX_CAP);
    let (bypass_tx, _bypass_rx) = mpsc::channel::<Inbound>(CONN_BYPASS_CAP);
    read_task(
        incoming,
        tx,
        bypass_tx,
        new_rx_bytes(),
        frames,
        handler,
        23,
        std::future::pending::<()>(),
    )
    .await;

    assert_eq!(
        fake.saturated_calls.load(Ordering::Acquire),
        1,
        "read a refusal it could not reply to as 'refused' and kept pushing to the queue"
    );
    assert_eq!(
        pulled.load(Ordering::Acquire) as usize,
        total,
        "even after it stops pushing to the queue, the inbox must be drained to the end"
    );
}

/// The read task reports how the link ended — the connection task splits its teardown on it (read end = drain · write end = abort). Items after the end are not consumed.
#[tokio::test]
async fn the_link_end_tells_the_read_side_from_the_write_side() {
    async fn end_of(items: Vec<Incoming<DaemonWire>>) -> (LinkEnd, Vec<String>) {
        let fake = Arc::new(FakeHandler::new(None));
        let handler: Arc<dyn ConnectionHandler> = fake.clone();
        let frames: Arc<dyn FrameSink> = Arc::new(FakeFrameSink::default());
        let (tx, mut rx) = mpsc::channel::<Inbound>(CONN_RX_CAP);
        let (bypass_tx, _bypass_rx) = mpsc::channel::<Inbound>(CONN_BYPASS_CAP);
        let end = read_task(
            futures_util::stream::iter(items),
            tx,
            bypass_tx,
            new_rx_bytes(),
            frames,
            handler,
            1,
            std::future::pending::<()>(),
        )
        .await;
        let mut fed = Vec::new();
        while let Ok(item) = rx.try_recv() {
            if let Inbound::Text(t) = item {
                fed.push(t);
            }
        }
        (end, fed)
    }

    for cause in [DisconnectCause::PeerClosed, DisconnectCause::ReadFailed] {
        let (end, fed) = end_of(vec![text_item("a"), closed_item(cause), text_item("after")]).await;
        assert_eq!(end.cause, Some(cause));
        assert!(end.read_side(), "{cause:?}");
        assert_eq!(fed, vec!["a"], "{cause:?}");
    }
    for cause in [
        DisconnectCause::WriteFailed,
        DisconnectCause::WriteDeadline,
        DisconnectCause::Idle,
        DisconnectCause::Explicit,
        DisconnectCause::QueueFull,
    ] {
        let (end, _) = end_of(vec![closed_item(cause)]).await;
        assert!(!end.read_side(), "{cause:?}");
    }
    // An inbox ending without `Closed` = abnormal supervisor end — handled as a write end (abort).
    let (end, _) = end_of(vec![text_item("a")]).await;
    assert_eq!(end.cause, None);
    assert!(!end.read_side());
}

// ── real-socket harness ────────────────────────────────────────────────────────────────

pub(crate) type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// An arbitrary protocol version. ★Deliberately not the production version★ — if the server read the constant back, the test would break (proof the injection path exists).
const TEST_WIRE_VERSION: u32 = 4242;

fn auth_message(version: u32) -> Message {
    let auth = serde_json::to_string(&AuthFrame::Auth {
        token: Secret::new("tok"),
        protocol_version: version,
    })
    .unwrap();
    Message::Text(auth.into())
}

fn test_server(
    fake: Arc<FakeHandler>,
    version: u32,
    keepalive: KeepaliveConfig,
) -> (Listening, Arc<Server>, ConnRegistry) {
    test_server_with_gate(fake, version, keepalive, own_account_gate())
}

/// The account check passes every client — these tests measure what follows it (the check itself: the `account` tests below).
fn own_account_gate() -> AccountGate {
    crate::account_gate::fakes::gate(Some(crate::account_gate::fakes::OWN))
}

fn test_server_with_gate(
    fake: Arc<FakeHandler>,
    version: u32,
    keepalive: KeepaliveConfig,
    gate: AccountGate,
) -> (Listening, Arc<Server>, ConnRegistry) {
    let listening = Listening::bind_loopback().expect("bind");
    let conns = ConnRegistry::new();
    let factory: Arc<dyn ConnectionHandlerFactory> = Arc::new(FakeFactory { handler: fake });
    let server = Server::new(
        listening.clock(),
        conns.clone(),
        factory,
        "tok",
        version,
        keepalive,
        gate,
        AdmissionBook::new(),
    );
    (listening, server, conns)
}

async fn connect(port: u16) -> Client {
    let (client, _) = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/")),
    )
    .await
    .expect("connect timeout")
    .expect("connect");
    client
}

/// Serves exactly one connection and returns a client that has sent its auth frame. The join handle ends when that connection's cleanup is done.
async fn serve_one_with_versions(
    fake: Arc<FakeHandler>,
    keepalive: KeepaliveConfig,
    server_expects: u32,
    client_sends: u32,
) -> (Client, tokio::task::JoinHandle<()>, ConnRegistry) {
    let (listening, server, conns) = test_server(fake, server_expects, keepalive);
    let port = listening.port();
    let Listening {
        mut listener,
        refusals,
        clock: _,
    } = listening;
    let task = tokio::spawn(async move {
        let _refusals = refusals;
        let accepted = listener.accept().await.expect("accept");
        server.serve(accepted).await;
    });
    let mut client = connect(port).await;
    client.send(auth_message(client_sends)).await.unwrap();
    (client, task, conns)
}

async fn serve_one(
    fake: Arc<FakeHandler>,
    keepalive: KeepaliveConfig,
) -> (Client, tokio::task::JoinHandle<()>, ConnRegistry) {
    serve_one_with_versions(fake, keepalive, TEST_WIRE_VERSION, TEST_WIRE_VERSION).await
}

/// The next data message, skipping pings — `None` = the connection closed.
pub(crate) async fn next_data(client: &mut Client, within: Duration) -> Option<Message> {
    loop {
        match tokio::time::timeout(within, client.next())
            .await
            .expect("no message in time")
        {
            Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => continue,
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return None,
            Some(Ok(other)) => return Some(other),
        }
    }
}

fn text_of(msg: Option<Message>) -> String {
    match msg {
        Some(Message::Text(t)) => t.to_string(),
        other => panic!("expected a text frame, got {other:?}"),
    }
}

async fn wait_released(fake: &FakeHandler) -> bool {
    // An abort is a request, so the future drop is not synchronous with the return — poll generously.
    for _ in 0..200 {
        if !fake.frames_still_held() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// Frames that stay queued while the client does not read: 32 × 256 KiB = 8 MiB, more than the loopback socket buffers hold, so the writer stalls with frames still queued. ★A close that does not wait for the queue (`Peer::close` — the control channel overtakes the data queue) drops them★ — what the two close-order tests below catch.
const BACKLOG_FRAMES: usize = 32;
const BACKLOG_FRAME_BYTES: usize = 256 * 1024;

fn backlog_frame(i: usize) -> String {
    let mut text = format!("backlog-{i}:");
    text.extend(std::iter::repeat_n('x', BACKLOG_FRAME_BYTES));
    text
}

/// Reads the backlog in order — each frame must arrive whole.
async fn read_backlog(client: &mut Client, within: Duration) {
    for i in 0..BACKLOG_FRAMES {
        let text = text_of(next_data(client, within).await);
        assert!(
            text == backlog_frame(i),
            "backlog frame {i} arrived wrong ({} bytes, starts {:?})",
            text.len(),
            &text[..text.len().min(16)]
        );
    }
}

/// Waits until the connection's cleanup ran — every close of the connection task is issued before `on_disconnect`.
async fn wait_disconnected(fake: &FakeHandler) {
    for _ in 0..1000 {
        if fake.calls().iter().any(|c| c.starts_with("disconnect:")) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("on_disconnect did not run: {:?}", fake.calls());
}

/// A client of another OS account (lookup faked) and a client whose account cannot be read are refused before their first frame is
///   read — each with its own `Error` text, then a close; the handler is never attached and nothing is registered (ADR-0395).
#[tokio::test]
async fn a_client_of_another_account_or_an_unverifiable_one_is_refused_before_auth() {
    use crate::account_gate::fakes::{gate, OTHER};
    use crate::account_gate::{OTHER_ACCOUNT, UNVERIFIED};

    for (client_account, want) in [(Some(OTHER), OTHER_ACCOUNT), (None, UNVERIFIED)] {
        let fake = Arc::new(FakeHandler::new(None));
        let (listening, server, conns) = test_server_with_gate(
            fake.clone(),
            TEST_WIRE_VERSION,
            KeepaliveConfig::default(),
            gate(client_account),
        );
        let port = listening.port();
        let Listening {
            mut listener,
            refusals,
            clock: _,
        } = listening;
        let task = tokio::spawn(async move {
            let _refusals = refusals;
            let accepted = listener.accept().await.expect("accept");
            server.serve(accepted).await;
        });
        // No auth frame is sent: the refusal must come without reading one.
        let mut client = connect(port).await;
        let refusal = text_of(next_data(&mut client, Duration::from_secs(5)).await);
        assert_eq!(refusal, want, "{client_account:?}");
        assert!(
            next_data(&mut client, Duration::from_secs(5))
                .await
                .is_none(),
            "must close after the refusal"
        );
        tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .expect("the refused connection's life must end")
            .unwrap();
        assert!(!conns.contains(1), "a refused connection is not registered");
        assert_eq!(
            fake.calls(),
            Vec::<String>::new(),
            "no handler for a refused client"
        );
    }
}

#[tokio::test]
async fn auth_rejects_version_mismatch_using_the_injected_expectation() {
    let fake = Arc::new(FakeHandler::new(None));
    let (mut client, server, conns) = serve_one_with_versions(
        fake.clone(),
        KeepaliveConfig::default(),
        TEST_WIRE_VERSION,
        TEST_WIRE_VERSION + 1,
    )
    .await;

    assert_eq!(
        text_of(next_data(&mut client, Duration::from_secs(5)).await),
        format!(
            "protocol_version mismatch: client {} != server {}",
            TEST_WIRE_VERSION + 1,
            TEST_WIRE_VERSION
        ),
        "both numbers must be based on the injected value (a hardcoded constant would diverge)"
    );
    assert!(
        next_data(&mut client, Duration::from_secs(5))
            .await
            .is_none(),
        "must close after the refusal notice"
    );

    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("on a version mismatch the connection lifetime must end")
        .unwrap();
    assert!(
        !conns.contains(1),
        "a connection that failed auth is not registered"
    );
    assert_eq!(
        fake.calls(),
        Vec::<String>::new(),
        "on auth failure the upper-layer handler is never attached"
    );
}

/// Pins down the orders the connection task keeps:
///   ① `on_connect` comes before starting the read task (a command cannot overtake the greeting)
///   ② `on_disconnect` comes before registry removal
///
/// ★Detection power★: ① is probabilistic (a wrongly early task leaves a trace only if polled inside the gate window — assertions sit before and after the gate to widen it); ② looks directly at the registry inside `on_disconnect`, so it is deterministic. False positives 0.
/// ★No third order (no writer during `on_connect`)★ — the transport's writer runs from the moment the link is live, so the greeting may go out while `on_connect` still runs.
#[tokio::test]
async fn connect_comes_before_the_tasks_and_cleanup_before_unregister() {
    let gate = Arc::new(Notify::new());
    let listening = Listening::bind_loopback().expect("bind");
    // The probe looks at the server's own registry.
    let conns = ConnRegistry::new();
    let fake = Arc::new(FakeHandler::probing(conns.clone(), gate.clone()));
    let factory: Arc<dyn ConnectionHandlerFactory> = Arc::new(FakeFactory {
        handler: fake.clone(),
    });
    let server = Server::new(
        listening.clock(),
        conns.clone(),
        factory,
        "tok",
        TEST_WIRE_VERSION,
        KeepaliveConfig::default(),
        own_account_gate(),
        AdmissionBook::new(),
    );
    let port = listening.port();
    let Listening {
        mut listener,
        refusals,
        clock: _,
    } = listening;
    let server_task = tokio::spawn(async move {
        let _refusals = refusals;
        let accepted = listener.accept().await.expect("accept");
        server.serve(accepted).await;
    });
    let mut client = connect(port).await;
    client.send(auth_message(TEST_WIRE_VERSION)).await.unwrap();

    // Feed a command in advance so it waits while the gate is closed.
    client
        .send(Message::Text("cmd".to_string().into()))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    gate.notify_one();

    tokio::time::timeout(Duration::from_secs(5), fake.text_seen.notified())
        .await
        .expect("the command must be processed");
    client.close(None).await.unwrap();

    tokio::time::timeout(Duration::from_secs(10), server_task)
        .await
        .expect("the connection lifetime must end")
        .unwrap();

    assert_eq!(
        fake.calls(),
        vec!["connect:1", "text:1:cmd", "disconnect:1"],
        "connect → frame → disconnect order"
    );
    assert_eq!(
        fake.registered_at_disconnect(),
        Some(true),
        "at on_disconnect it is still in the fanout registry"
    );
    assert!(
        !conns.contains(1),
        "when the connection lifetime ends it is unregistered"
    );
}

/// ★Teardown does not discard an accepted priority frame★ — regression net for [`finish_bypass_lane`].
///
/// ★Stage★: lock the two lanes separately. The arrival-order lane is held at a gate to fill the inbound queue (so later frames go to the priority lane), and the priority lane is locked at the first item so the second stays queued. Releasing the arrival-order lane and closing the socket starts teardown with one priority frame accepted and not yet run.
/// ★Detection range★: the 300ms window only checks whether the buggy version finishes cleanup within it (correct code waits for the priority lane — no false positives). The assertion after opening the gate is deterministic in both branches.
#[tokio::test]
async fn an_accepted_bypass_frame_survives_the_ordered_row_finishing_first() {
    let fake = Arc::new(FakeHandler::blocking_on_both("slow", "bypass:first"));
    let (mut client, mut server, _conns) =
        serve_one(fake.clone(), KeepaliveConfig::default()).await;

    client
        .send(Message::Text("slow".to_string().into()))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), fake.text_seen.notified())
        .await
        .expect("the first command must reach the handler");

    for i in 0..CONN_RX_CAP {
        client
            .send(Message::Text(format!("filler-{i}").into()))
            .await
            .unwrap();
    }
    client
        .send(Message::Text("bypass:first".to_string().into()))
        .await
        .unwrap();
    client
        .send(Message::Text("bypass:second".to_string().into()))
        .await
        .unwrap();

    let mut first_running = false;
    for _ in 0..500 {
        if fake.calls().iter().any(|c| c == "text:1:bypass:first") {
            first_running = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        first_running,
        "the priority lane did not pick up the first frame — this test's stage was not set: {:?}",
        fake.calls()
    );

    fake.slow_gate.notify_one();
    client.close(None).await.unwrap();

    let finished_before_the_gate = tokio::time::timeout(Duration::from_millis(300), &mut server)
        .await
        .is_ok();

    fake.bypass_gate.notify_one();
    if !finished_before_the_gate {
        tokio::time::timeout(Duration::from_secs(15), &mut server)
            .await
            .expect("once the priority lane is empty, cleanup must end")
            .unwrap();
    }

    assert!(
        fake.calls().iter().any(|c| c == "text:1:bypass:second"),
        "a held priority frame vanished with teardown's abort (ended inside the window = {finished_before_the_gate}): {:?}",
        fake.calls()
    );
    drop(client);
}

/// ★A write end aborts a dispatch stuck inside a handler★ — not detached. The handler puts `Frame::Close` and then hangs: the link ends on the write side while dispatch holds the frame outlet. Only an abort releases it.
///
/// ★Observation★: the fake holds the outlet weakly and the tasks strongly; a detached (not aborted) stuck dispatch would leave the weak reference upgradable forever.
#[tokio::test]
async fn a_write_end_aborts_a_dispatch_stuck_in_a_handler() {
    let fake = Arc::new(FakeHandler {
        close_then_hang_on: Some("die".into()),
        ..FakeHandler::new(None)
    });
    let (mut client, server, _conns) = serve_one(fake.clone(), KeepaliveConfig::default()).await;

    client
        .send(Message::Text("die".to_string().into()))
        .await
        .unwrap();

    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("once the write side ends, the connection lifetime must end too")
        .unwrap();
    assert!(
        wait_released(&fake).await,
        "the stalled dispatch was not aborted (detach) — it survives holding the frame outlet"
    );
    drop(client);
}

/// ★A read end does not wait forever on a handler that never returns★ — dispatch is aborted after one ping interval.
#[tokio::test]
async fn a_read_end_aborts_a_stuck_dispatch_after_one_ping_interval() {
    let keepalive = KeepaliveConfig {
        ping_interval: Duration::from_millis(500),
        idle_timeout: Duration::from_secs(5),
    };
    let fake = Arc::new(FakeHandler::blocking_on("slow"));
    let (mut client, server, _conns) = serve_one(fake.clone(), keepalive).await;

    client
        .send(Message::Text("slow".to_string().into()))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), fake.text_seen.notified())
        .await
        .expect("the command must reach the handler");
    client.close(None).await.unwrap();

    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("cleanup must end within one ping period after the read end")
        .unwrap();
    assert_eq!(
        fake.calls().last().map(String::as_str),
        Some("disconnect:1")
    );
    assert!(
        wait_released(&fake).await,
        "the stalled dispatch was not aborted"
    );
}

/// The three frame kinds ride the single writer queue in FIFO — the close goes out after earlier frames.
///
/// ★The close is issued while frames are still queued★: the client reads nothing until the handler has put the close, and the backlog before it exceeds the socket buffers — a `Frame::Close` that closed at once would drop the tail.
#[tokio::test]
async fn frames_go_out_in_order_and_the_close_comes_last() {
    let fake = Arc::new(FakeHandler {
        emit_on: Some("emit".into()),
        backlog: BACKLOG_FRAMES,
        ..FakeHandler::new(None)
    });
    let (mut client, server, _conns) = serve_one(fake.clone(), KeepaliveConfig::default()).await;
    client
        .send(Message::Text("emit".to_string().into()))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), fake.emitted.notified())
        .await
        .expect("the handler did not emit");

    let within = Duration::from_secs(5);
    assert_eq!(text_of(next_data(&mut client, within).await), "greeting");
    read_backlog(&mut client, within).await;
    assert_eq!(text_of(next_data(&mut client, within).await), "hi");
    match next_data(&mut client, within).await {
        Some(Message::Binary(b)) => assert_eq!(b.as_ref(), &[1, 2, 3]),
        other => panic!("must be binary: {other:?}"),
    }
    assert!(
        next_data(&mut client, within).await.is_none(),
        "close must be last"
    );
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("the closed connection's lifetime must end")
        .unwrap();
}

/// ★Per-connection saturation closes that connection★ (`conn_port::FrameSink::try_send`) — on the current-thread runtime the writer cannot drain while the handler pushes, so the outbound queue fills deterministically.
#[tokio::test]
async fn outbound_saturation_closes_the_connection() {
    let fake = Arc::new(FakeHandler {
        flood_on: Some(("flood".into(), CONN_TX_CAP + 100)),
        ..FakeHandler::new(None)
    });
    let (mut client, server, _conns) = serve_one(fake.clone(), KeepaliveConfig::default()).await;
    client
        .send(Message::Text("flood".to_string().into()))
        .await
        .unwrap();

    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("the saturated connection's lifetime must end")
        .unwrap();
    assert!(
        fake.flood_refused_at.lock().unwrap().is_some(),
        "the send queue did not saturate — this test's stage was not set"
    );
    let mut closed = false;
    for _ in 0..(CONN_TX_CAP + 200) {
        if next_data(&mut client, Duration::from_secs(5))
            .await
            .is_none()
        {
            closed = true;
            break;
        }
    }
    assert!(closed, "a saturated connection must close");
}

// ── counted frames (ADR-0562) ────────────────────────────────────────────────────────

/// The frame outlet of connection 1, as the upper layer holds it.
fn outlet_of_conn_1(conns: &ConnRegistry) -> ConnFrameSink {
    ConnFrameSink::new(conns.outlet(1).expect("conn 1"), Arc::new(Notify::new()))
}

/// A live link over a real socket for a test of the upper layer: the client past the greeting, the production outlet, and the
///   connection's life, which ends once the client has gone.
pub(crate) async fn live_link() -> (Client, Arc<dyn FrameSink>, tokio::task::JoinHandle<()>) {
    let fake = Arc::new(FakeHandler::new(None));
    let (mut client, server, conns) = serve_one(fake, KeepaliveConfig::default()).await;
    let greeting = next_data(&mut client, Duration::from_secs(10)).await;
    assert_eq!(text_of(greeting), "greeting");
    (client, Arc::new(outlet_of_conn_1(&conns)), server)
}

/// How many permits made from `probe` still live.
fn held(probe: &Arc<()>) -> usize {
    Arc::strong_count(probe) - 1
}

async fn wait_all_dropped(probe: &Arc<()>) -> bool {
    for _ in 0..1000 {
        if held(probe) == 0 {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// Waits until bytes the client has not read are there — a write has begun.
async fn wait_a_write_has_begun(client: &mut Client) {
    let MaybeTlsStream::Plain(socket) = client.get_ref() else {
        panic!("a loopback client is plain TCP");
    };
    tokio::time::timeout(Duration::from_secs(5), socket.peek(&mut [0; 1]))
        .await
        .expect("nothing was written")
        .expect("peek");
}

/// ★The queue item lives until its write has finished★ ([`RawOut`]) — the count of a terminal's backlog rests on it.
///
/// The client does not read, so the writer ends up standing in one write. That frame has left the queue — the free slots show it — and is
///   still held.
#[tokio::test]
async fn a_counted_frame_keeps_its_permit_until_its_write_has_finished() {
    const FRAMES: usize = 8;
    const FRAME_BYTES: usize = 4 << 20;
    let fake = Arc::new(FakeHandler::new(None));
    let (mut client, server, conns) = serve_one(fake, KeepaliveConfig::default()).await;
    let within = Duration::from_secs(10);
    assert_eq!(text_of(next_data(&mut client, within).await), "greeting");

    let sink = outlet_of_conn_1(&conns);
    let probe = Arc::new(());
    for _ in 0..FRAMES {
        sink.try_send_counted(vec![7; FRAME_BYTES], Box::new(probe.clone()))
            .expect("queued");
    }
    wait_a_write_has_begun(&mut client).await;
    let (mut still_held, mut same) = (held(&probe), 0);
    while same < 20 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        let now = held(&probe);
        same = if now == still_held { same + 1 } else { 0 };
        still_held = now;
    }
    assert!(still_held > 0, "premise: the socket took every frame");

    // No await while the slots are counted, so the writer stands where it stood.
    let mut free = 0;
    while sink
        .outlet
        .peer
        .notify_in(sink.outlet.generation, RawOut::Text(String::new()))
        .is_ok()
    {
        free += 1;
    }
    let queued = CONN_TX_CAP - free;
    assert_eq!(
        still_held,
        queued + 1,
        "the frame being written is let go before its write has finished"
    );

    for _ in 0..FRAMES {
        match next_data(&mut client, within).await {
            Some(Message::Binary(b)) => assert_eq!(b.len(), FRAME_BYTES),
            other => panic!("must be binary: {other:?}"),
        }
    }
    assert!(wait_all_dropped(&probe).await, "written and still counted");
    drop(client);
    server.await.unwrap();
}

/// Both refusals — a full queue, then a link that has ended — let the permit go before the call returns.
#[tokio::test]
async fn a_refused_counted_frame_lets_its_permit_go_at_once() {
    let fake = Arc::new(FakeHandler::new(None));
    let (mut client, server, conns) = serve_one(fake, KeepaliveConfig::default()).await;
    let within = Duration::from_secs(5);
    assert_eq!(text_of(next_data(&mut client, within).await), "greeting");
    let sink = outlet_of_conn_1(&conns);
    let probe = Arc::new(());
    let offer = || sink.try_send_counted(vec![1], Box::new(probe.clone()));

    // No await until the refusal, so the writer takes nothing out meanwhile.
    let mut queued = 0;
    while offer().is_ok() {
        queued += 1;
    }
    assert_eq!(
        queued, CONN_TX_CAP,
        "premise: the queue was empty and is full"
    );
    assert_eq!(held(&probe), queued, "the refused one is still held");

    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("a full queue closes the link")
        .unwrap();
    assert!(wait_all_dropped(&probe).await, "the queue was thrown away");
    assert!(offer().is_err(), "premise: the link has ended");
    assert_eq!(held(&probe), 0);
}

/// ★A link that ends frees what it held at once★ — before its close is through and though the upper layer still holds the outlet; else a
///   client that is gone would keep its agents paused.
#[tokio::test]
async fn a_link_that_ends_lets_every_queued_permit_go() {
    let fake = Arc::new(FakeHandler::new(None));
    let (mut client, server, conns) = serve_one(fake, KeepaliveConfig::default()).await;
    let within = Duration::from_secs(5);
    assert_eq!(text_of(next_data(&mut client, within).await), "greeting");
    let sink = outlet_of_conn_1(&conns);
    let probe = Arc::new(());
    for _ in 0..BACKLOG_FRAMES {
        sink.try_send_counted(vec![7; BACKLOG_FRAME_BYTES], Box::new(probe.clone()))
            .expect("queued");
    }
    wait_a_write_has_begun(&mut client).await;
    assert!(
        held(&probe) > 1,
        "premise: frames are queued behind a write"
    );

    // The client goes on not reading, so the close itself is stuck — for up to the write deadline of 20 s, longer than the wait below.
    sink.outlet.peer.close();
    assert!(
        wait_all_dropped(&probe).await,
        "{} still held",
        held(&probe)
    );
    drop((sink, client));
    server.await.unwrap();
}

/// ★A command does not wait for what is queued the other way★ — below and past half of the queue the transport lets it in between two
///   bounded runs of writes. Prints how long it took.
#[tokio::test]
async fn a_command_is_taken_long_before_a_deep_queue_is_out() {
    // A whole replay ring holds 4,096 frames of this size.
    const FRAME_BYTES: usize = 512;
    let within = Duration::from_secs(10);
    for frames in [CONN_TX_CAP / 2 - 1_000, CONN_TX_CAP / 2 + 4_000] {
        let fake = Arc::new(FakeHandler::new(None));
        let (mut client, server, conns) = serve_one(fake.clone(), KeepaliveConfig::default()).await;
        assert_eq!(text_of(next_data(&mut client, within).await), "greeting");
        let outlet = conns.outlet(1).expect("conn 1");
        // No await in between, so the queue really holds them all at once.
        for _ in 0..frames {
            outlet
                .peer
                .notify_in(outlet.generation, RawOut::Binary(vec![7; FRAME_BYTES]))
                .expect("queued");
        }

        let sent = std::time::Instant::now();
        client
            .send(Message::Text("cmd".to_string().into()))
            .await
            .unwrap();
        let (mut read, mut taken) = (0, None);
        while read < frames || taken.is_none() {
            tokio::select! {
                () = fake.text_seen.notified(), if taken.is_none() => taken = Some((sent.elapsed(), read)),
                msg = next_data(&mut client, within) => {
                    assert!(msg.is_some(), "the link ended after {read} of {frames} frames");
                    read += 1;
                }
            }
        }
        let (after, already_read) = taken.expect("the loop ends with it");
        assert!(
            already_read < frames / 10,
            "the command waited for {already_read} of {frames} frames"
        );
        eprintln!(
            "{frames} frames queued: the command was taken after {after:?} ({already_read} frames read), all of them read after {:?}",
            sent.elapsed()
        );
        drop(client);
        server.await.unwrap();
    }
}

/// ★The all-connection fan-out skips a saturated connection and neither stops at it nor closes it★ (`conn_port::FrameFanout` duties 2 · 3 and the asymmetry with `try_send`).
///
/// ★Deterministic★: the registry visits connections in id order and the saturated one is id 1 — a fan-out stopping at the first failure would starve the other two every run. The queue is filled on the current-thread runtime with no await in between, so no writer drains it before the broadcast.
#[tokio::test]
async fn the_fanout_skips_a_saturated_connection_without_closing_it() {
    const PAYLOAD: &str = "opaque-fanout-payload";
    let fake = Arc::new(FakeHandler::new(None));
    let (listening, server, conns) =
        test_server(fake, TEST_WIRE_VERSION, KeepaliveConfig::default());
    let port = listening.port();
    let run = tokio::spawn(server.run(listening, std::future::pending::<()>()));

    let mut clients = Vec::new();
    for _ in 0..3 {
        let mut client = connect(port).await;
        client.send(auth_message(TEST_WIRE_VERSION)).await.unwrap();
        assert_eq!(
            text_of(next_data(&mut client, Duration::from_secs(5)).await),
            "greeting"
        );
        clients.push(client);
    }
    for id in 1..=3 {
        assert!(conns.contains(id), "conn {id} must be registered");
    }

    let saturated = conns.outlet(1).expect("conn 1");
    let mut filled = 0;
    while saturated
        .peer
        .notify_in(saturated.generation, RawOut::Text("filler".into()))
        .is_ok()
    {
        filled += 1;
    }
    conns.broadcast_text(PAYLOAD.to_string());

    for (n, client) in clients.iter_mut().enumerate().skip(1) {
        assert_eq!(
            text_of(next_data(client, Duration::from_secs(5)).await),
            PAYLOAD,
            "ok{n}: a healthy connection did not get the frame (regression where fanout stops at the first failure)"
        );
    }
    let slow = &mut clients[0];
    for _ in 0..filled {
        assert_eq!(
            text_of(next_data(slow, Duration::from_secs(5)).await),
            "filler"
        );
    }
    match tokio::time::timeout(Duration::from_millis(300), slow.next()).await {
        Err(_) => {}
        Ok(other) => {
            panic!("the saturated connection must neither get this one nor be closed: {other:?}")
        }
    }
    run.abort();
}

/// A handler's `ConnFlow::Close` closes the connection after what it queued went out — the stop `Ack` reaches the client.
///
/// ★The close is issued while frames are still queued★: the client reads nothing until cleanup ran (the close comes before it), and the backlog before the `ack` exceeds the socket buffers — a close that did not wait for the queue would drop the tail and the `ack`.
#[tokio::test]
async fn a_close_from_dispatch_flushes_the_last_reply_first() {
    let fake = Arc::new(FakeHandler {
        ack_close_on: Some("stop".into()),
        backlog: BACKLOG_FRAMES,
        ..FakeHandler::new(None)
    });
    let (mut client, server, _conns) = serve_one(fake.clone(), KeepaliveConfig::default()).await;
    client
        .send(Message::Text("stop".to_string().into()))
        .await
        .unwrap();
    wait_disconnected(&fake).await;

    let within = Duration::from_secs(5);
    assert_eq!(text_of(next_data(&mut client, within).await), "greeting");
    read_backlog(&mut client, within).await;
    assert_eq!(text_of(next_data(&mut client, within).await), "ack");
    assert!(
        next_data(&mut client, within).await.is_none(),
        "must close after the reply"
    );
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("the connection lifetime must end")
        .unwrap();
}

/// The listener applies the Origin allowlist ([`ALLOWED_ORIGINS`]): a listed Origin and no Origin pass, any other gets 403.
#[tokio::test]
async fn the_listener_applies_the_net_origin_list() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::HeaderValue;

    let listening = Listening::bind_loopback().expect("bind");
    let port = listening.port();
    let Listening {
        mut listener,
        refusals,
        clock: _,
    } = listening;
    let accepting = tokio::spawn(async move {
        let _refusals = refusals;
        let mut kept = Vec::new();
        while let Ok(accepted) = listener.accept().await {
            kept.push(accepted);
        }
    });

    let upgrade = |origin: Option<&'static str>| async move {
        let mut request = format!("ws://127.0.0.1:{port}/")
            .into_client_request()
            .unwrap();
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", HeaderValue::from_static(origin));
        }
        tokio_tungstenite::connect_async(request).await.map(|_| ())
    };
    for origin in ALLOWED_ORIGINS {
        assert!(upgrade(Some(origin)).await.is_ok(), "{origin}");
    }
    assert!(upgrade(None).await.is_ok(), "no Origin is allowed");
    assert!(
        upgrade(Some("http://evil.example.com")).await.is_err(),
        "an Origin outside the list is refused"
    );
    accepting.abort();
}

// ── the phones' door (ADR-0552) — over the in-memory network ─────────────────────────────────────

mod phones {
    use super::*;

    use engram_dashboard_transport::testing::{
        settle, settle_until, ClientMsg, MemoryEndpoint, MemoryNetwork,
    };
    use engram_dashboard_transport::{
        Close, Frame as LinkFrame, LinkInfo, LinkRefusal, PermitPool,
    };

    use crate::link::peer::id::PeerId as PhoneId;
    use crate::phone::admission::PhoneCut;

    const HANG_GUARD: Duration = Duration::from_secs(10);

    fn phone_id() -> PhoneId {
        PhoneId::from_bytes([9; 32])
    }

    /// Says yes, and optionally cuts the phone while it is asked.
    #[derive(Default)]
    struct Gate {
        refuse: Option<PhoneCut>,
        cut_while_asked: Option<AdmissionBook>,
        /// Cuts the phone as "going away" once the door let it in, right before it is greeted.
        cut_before_greeting: Option<AdmissionBook>,
        asked: AtomicUsize,
        /// Held once more by every phone that counts as connected.
        linked: Arc<()>,
    }

    impl PhoneGate for Gate {
        fn may_link(&self, phone: &PhoneId) -> Result<(), PhoneCut> {
            assert_eq!(*phone, phone_id());
            self.asked.fetch_add(1, Ordering::SeqCst);
            if let Some(book) = &self.cut_while_asked {
                book.cut(phone, PhoneCut::NotAdded);
            }
            self.refuse.map_or(Ok(()), Err)
        }

        fn linked(self: Arc<Self>, admission: &Admission) -> Box<dyn std::any::Any + Send> {
            assert_eq!(*admission.phone(), phone_id());
            Box::new(self.linked.clone())
        }
    }

    /// Where [`Gate::cut_before_greeting`] bites: the handler is made after the door's last look.
    struct CuttingFactory {
        handler: FakeFactory,
        book: Option<AdmissionBook>,
    }

    impl ConnectionHandlerFactory for CuttingFactory {
        fn handler_for(&self, conn: ConnId, origin: ConnOrigin) -> Arc<dyn ConnectionHandler> {
            if let Some(book) = &self.book {
                assert_eq!(book.cut(&phone_id(), PhoneCut::GoingAway), 1);
            }
            self.handler.handler_for(conn, origin)
        }
        fn handshake_error_frame(&self, message: &str) -> Option<String> {
            self.handler.handshake_error_frame(message)
        }
    }

    struct Rig {
        server: Arc<Server>,
        listening: Option<Listening>,
        conns: ConnRegistry,
        book: AdmissionBook,
        fake: Arc<FakeHandler>,
        gate: Arc<Gate>,
    }

    fn rig(fake: FakeHandler) -> Rig {
        rig_with_gate(fake, Gate::default())
    }

    fn rig_with_gate(fake: FakeHandler, gate: Gate) -> Rig {
        rig_with(fake, gate, KeepaliveConfig::default())
    }

    fn rig_with(fake: FakeHandler, gate: Gate, keepalive: KeepaliveConfig) -> Rig {
        let fake = Arc::new(fake);
        let listening = Listening::bind_loopback().expect("bind");
        let conns = ConnRegistry::new();
        let cutting = gate.cut_before_greeting.clone();
        let book = gate
            .cut_while_asked
            .clone()
            .or(cutting.clone())
            .unwrap_or_default();
        let server = Server::new(
            listening.clock(),
            conns.clone(),
            Arc::new(CuttingFactory {
                handler: FakeFactory {
                    handler: fake.clone(),
                },
                book: cutting,
            }),
            "tok",
            TEST_WIRE_VERSION,
            keepalive,
            own_account_gate(),
            book.clone(),
        );
        Rig {
            server,
            listening: Some(listening),
            conns,
            book,
            fake,
            gate: Arc::new(gate),
        }
    }

    /// An accepted link without socket ends, as iroh's, and its far end.
    async fn link() -> (Accepted, Arc<MemoryEndpoint>) {
        let net = MemoryNetwork::new();
        let (tx, rx) = net
            .dialer()
            .dial(&Address::new("memory"))
            .await
            .expect("dial");
        let permit = PermitPool::new(1).try_take().expect("permit");
        let accepted = Accepted::new(
            tx,
            rx,
            LinkInfo::default(),
            std::time::Instant::now(),
            permit,
        );
        (accepted, net.latest().expect("the far end"))
    }

    struct Phone {
        far: Arc<MemoryEndpoint>,
        life: tokio::task::JoinHandle<()>,
        seen: Vec<ClientMsg>,
    }

    impl Phone {
        fn say(&self, text: &str) {
            self.far.push(LinkFrame::Text(text.to_string()));
        }

        fn auth(&self, token: &str, version: u32) {
            self.say(
                &serde_json::to_string(&AuthFrame::Auth {
                    token: Secret::new(token),
                    protocol_version: version,
                })
                .unwrap(),
            );
        }

        fn drain(&mut self) {
            self.seen.extend(self.far.drain());
        }

        fn heard(&mut self, text: &str) -> bool {
            self.drain();
            self.seen
                .contains(&ClientMsg::Frame(LinkFrame::Text(text.to_string())))
        }

        fn closed_with(&mut self) -> Option<Close> {
            self.drain();
            self.seen.iter().find_map(|msg| match msg {
                ClientMsg::Close(close) => Some(close.clone()),
                _ => None,
            })
        }

        async fn close(&mut self) -> Close {
            settle_until("the daemon closes the phone's link", || {
                self.closed_with().is_some()
            })
            .await;
            self.closed_with().unwrap()
        }

        async fn end(self) {
            tokio::time::timeout(HANG_GUARD, self.life)
                .await
                .expect("the connection's life ends")
                .unwrap();
        }
    }

    impl Rig {
        async fn dial_in(&self) -> Phone {
            let (accepted, far) = link().await;
            let admission = self.book.admit(phone_id());
            Phone {
                far,
                life: tokio::spawn(
                    self.server
                        .serve_phone(accepted, admission, self.gate.clone()),
                ),
                seen: Vec::new(),
            }
        }

        /// A phone that said its first frame (empty token) and was greeted.
        async fn greeted(&self) -> Phone {
            let mut phone = self.dial_in().await;
            phone.auth("", TEST_WIRE_VERSION);
            settle_until("the greeting", || phone.heard("greeting")).await;
            phone
        }
    }

    fn texts(fake: &FakeHandler) -> Vec<String> {
        fake.calls()
            .into_iter()
            .filter(|call| call.starts_with("text:"))
            .collect()
    }

    #[tokio::test]
    async fn a_phone_with_an_empty_token_is_asked_about_again_and_greeted() {
        let rig = rig(FakeHandler::new(None));
        let phone = rig.greeted().await;
        assert_eq!(rig.gate.asked.load(Ordering::SeqCst), 1);
        assert!(rig.conns.contains(1), "it is in the daemon's one registry");
        assert_eq!(Arc::strong_count(&rig.gate.linked), 2, "connected");

        phone.say("cmd");
        settle_until("the command runs", || {
            texts(&rig.fake) == ["text:1:cmd".to_string()]
        })
        .await;
        phone.far.close();
        phone.end().await;
        assert_eq!(
            rig.fake.calls(),
            ["connect:1", "text:1:cmd", "disconnect:1"]
        );
        assert_eq!(
            rig.book.open_of(&phone_id()),
            0,
            "nothing holds it any more"
        );
        assert_eq!(
            Arc::strong_count(&rig.gate.linked),
            1,
            "not connected any more"
        );
    }

    #[tokio::test]
    async fn a_phone_of_another_version_is_refused_before_the_gate() {
        let rig = rig(FakeHandler::new(None));
        let mut phone = rig.dial_in().await;
        phone.auth("tok", TEST_WIRE_VERSION + 1);
        assert_eq!(
            phone.close().await,
            LinkRefusal::Version {
                number: Some(TEST_WIRE_VERSION)
            }
            .close()
        );
        assert!(phone.heard(&format!(
            "protocol_version mismatch: client {} != server {TEST_WIRE_VERSION}",
            TEST_WIRE_VERSION + 1
        )));
        phone.end().await;
        assert_eq!(rig.gate.asked.load(Ordering::SeqCst), 0);
        assert!(rig.fake.calls().is_empty());
    }

    #[tokio::test]
    async fn a_phone_the_gate_refuses_is_closed_with_its_reason_and_never_greeted() {
        for (why, code, reason) in [
            (PhoneCut::NotAdded, CloseCode::NOT_ADDED, "not added"),
            (PhoneCut::AccessOff, CloseCode::ACCESS_OFF, "access off"),
            (PhoneCut::GoingAway, CloseCode::GOING_AWAY, "going away"),
        ] {
            let rig = rig_with_gate(
                FakeHandler::new(None),
                Gate {
                    refuse: Some(why),
                    ..Gate::default()
                },
            );
            let mut phone = rig.dial_in().await;
            phone.auth("", TEST_WIRE_VERSION);
            assert_eq!(phone.close().await, Close::new(code, reason));
            assert!(!phone.heard("greeting"));
            phone.end().await;
            assert!(rig.fake.calls().is_empty(), "{why:?}");
            assert!(!rig.conns.contains(1), "{why:?}");
        }
    }

    /// A removal between entry and greeting: before the first frame, and while the gate is asked and still says yes.
    #[tokio::test]
    async fn a_cut_between_entry_and_greeting_closes_the_link_ungreeted() {
        let early = rig(FakeHandler::new(None));
        let mut phone = early.dial_in().await;
        settle().await;
        assert_eq!(early.book.cut(&phone_id(), PhoneCut::NotAdded), 1);
        phone.end_ungreeted(&early).await;

        let book = AdmissionBook::new();
        let late = rig_with_gate(
            FakeHandler::new(None),
            Gate {
                cut_while_asked: Some(book),
                ..Gate::default()
            },
        );
        let mut phone = late.dial_in().await;
        phone.auth("", TEST_WIRE_VERSION);
        assert_eq!(phone.close().await, LinkRefusal::NotAdded.close());
        phone.end_ungreeted(&late).await;
        assert_eq!(late.gate.asked.load(Ordering::SeqCst), 1);
    }

    /// ADR-0554: a phone cut before its link got to the door is told why, also when the link's own task runs before the door goes on: the door's first
    ///   poll has no budget left, so it stops at its first wait.
    #[tokio::test]
    async fn a_phone_cut_before_the_door_is_told_why() {
        for why in [PhoneCut::NotAdded, PhoneCut::AccessOff, PhoneCut::GoingAway] {
            let rig = rig(FakeHandler::new(None));
            let (accepted, far) = link().await;
            let admission = rig.book.admit(phone_id());
            assert_eq!(rig.book.cut(&phone_id(), why), 1);
            let door = rig
                .server
                .serve_phone(accepted, admission, rig.gate.clone());
            let mut phone = Phone {
                far,
                life: tokio::spawn(async move {
                    std::future::poll_fn(|cx| {
                        while std::pin::pin!(tokio::task::consume_budget())
                            .poll(cx)
                            .is_ready()
                        {}
                        std::task::Poll::Ready(())
                    })
                    .await;
                    door.await
                }),
                seen: Vec::new(),
            };
            phone.end_ungreeted(&rig).await;
            assert_eq!(
                phone.closed_with(),
                Some(crate::link::client::refusal::of(why).close())
            );
            assert_eq!(rig.gate.asked.load(Ordering::SeqCst), 0);
            assert_eq!(rig.book.open_of(&phone_id()), 0);
        }
    }

    /// A cut after the door's last look: the greeting is not queued any more, although "going away" lets what is queued go out first.
    #[tokio::test]
    async fn a_cut_after_the_last_look_is_not_followed_by_the_greeting() {
        let rig = rig_with_gate(
            FakeHandler::new(None),
            Gate {
                cut_before_greeting: Some(AdmissionBook::new()),
                ..Gate::default()
            },
        );
        let mut phone = rig.dial_in().await;
        phone.auth("", TEST_WIRE_VERSION);
        assert_eq!(phone.close().await, LinkRefusal::GoingAway.close());
        assert!(!phone.heard("greeting"));
        phone.end().await;
        assert_eq!(rig.fake.calls(), ["connect:1", "disconnect:1"]);
        assert!(!rig.conns.contains(1));
    }

    /// Whoever sends — the connection's own sink or the frame for everyone — queues nothing for a phone after its cut; the PC's app is not asked.
    #[tokio::test]
    async fn nothing_is_queued_for_a_phone_after_its_cut() {
        let rig = rig(FakeHandler::new(None));
        let mut phone = rig.greeted().await;
        rig.conns.broadcast_text("before".to_string());
        let outlet = rig.conns.outlet(1).expect("registered");
        let sink = ConnFrameSink::new(outlet, Arc::new(Notify::new()));

        assert_eq!(rig.book.cut(&phone_id(), PhoneCut::GoingAway), 1);
        rig.conns.broadcast_text("after, to all".to_string());
        assert!(sink.try_send(Frame::Text("after".to_string())).is_err());
        // ADR-0562: a permit kept by a refused frame would leave the agent paused.
        let permit = Arc::new(());
        assert!(sink
            .try_send_counted(vec![1], Box::new(permit.clone()))
            .is_err());
        assert_eq!(Arc::strong_count(&permit), 1);

        assert_eq!(phone.close().await, LinkRefusal::GoingAway.close());
        assert!(phone.heard("before"), "what was queued goes out first");
        assert!(!phone.heard("after") && !phone.heard("after, to all"));
        phone.end().await;
    }

    /// A cut while the greeting is under way: the link closes and the connection is cleaned up without the greeting coming to its end.
    #[tokio::test]
    async fn a_cut_during_the_greeting_closes_the_link_and_cleans_up() {
        let rig = rig(FakeHandler {
            connect_gate: Some(Arc::new(Notify::new())),
            ..FakeHandler::new(None)
        });
        let mut phone = rig.greeted().await;
        phone.say("start");
        assert!(rig.conns.contains(1));

        rig.book.cut(&phone_id(), PhoneCut::NotAdded);

        assert_eq!(phone.close().await, LinkRefusal::NotAdded.close());
        phone.end().await;
        assert_eq!(rig.fake.calls(), ["disconnect:1"], "no frame was read");
        assert!(!rig.conns.contains(1));
        assert_eq!(rig.book.open_of(&phone_id()), 0);
    }

    /// The frame in progress never ends: the connection is cleaned up all the same, one ping interval after the cut.
    #[tokio::test]
    async fn a_cut_does_not_wait_forever_for_a_stuck_frame() {
        let rig = rig_with(
            FakeHandler::blocking_on("slow"),
            Gate::default(),
            KeepaliveConfig {
                ping_interval: Duration::from_millis(500),
                idle_timeout: Duration::from_secs(5),
            },
        );
        let phone = rig.greeted().await;
        phone.say("slow");
        phone.say("start");
        settle_until("the frame runs", || !texts(&rig.fake).is_empty()).await;

        rig.book.cut(&phone_id(), PhoneCut::NotAdded);

        phone.end().await;
        assert_eq!(
            rig.fake.calls(),
            ["connect:1", "text:1:slow", "disconnect:1"]
        );
        assert!(
            wait_released(&rig.fake).await,
            "the stuck frame was not aborted"
        );
    }

    impl Phone {
        async fn end_ungreeted(&mut self, rig: &Rig) {
            tokio::time::timeout(HANG_GUARD, &mut self.life)
                .await
                .expect("the connection's life ends")
                .unwrap();
            assert!(!self.heard("greeting"));
            assert!(rig.fake.calls().is_empty(), "no handler for a cut phone");
        }
    }

    /// The lane is full behind a frame in progress: the link closes at once, the frame in progress finishes, nothing queued runs.
    #[tokio::test]
    async fn a_cut_drops_the_queue_and_lets_the_frame_in_progress_finish() {
        let rig = rig(FakeHandler::blocking_on("slow"));
        let mut phone = rig.greeted().await;
        phone.say("slow");
        for i in 0..CONN_RX_CAP {
            phone.say(&format!("start-{i}"));
        }
        settle_until("the lane is read", || phone.far.unread() == 0).await;
        assert_eq!(texts(&rig.fake), ["text:1:slow"]);

        rig.book.cut(&phone_id(), PhoneCut::NotAdded);

        assert_eq!(
            phone.close().await,
            LinkRefusal::NotAdded.close(),
            "the link does not wait for the frame in progress"
        );
        assert!(
            !phone.life.is_finished(),
            "the frame in progress is not aborted"
        );
        assert!(!rig.fake.calls().iter().any(|c| c.starts_with("disconnect")));
        rig.fake.slow_gate.notify_one();
        phone.end().await;
        assert_eq!(
            rig.fake.calls(),
            ["connect:1", "text:1:slow", "disconnect:1"]
        );
    }

    /// The phone fills the queue and hangs up; the daemon drains what it sent — until the phone is removed.
    #[tokio::test]
    async fn a_cut_after_the_phone_hung_up_still_stops_what_it_queued() {
        for cut in [false, true] {
            let rig = rig(FakeHandler::blocking_on("slow"));
            let phone = rig.greeted().await;
            phone.say("slow");
            phone.say("start-1");
            phone.say("start-2");
            phone.far.close();
            settle_until("the link is gone", || {
                phone.far.drain();
                phone.far.client_gone()
            })
            .await;
            assert_eq!(texts(&rig.fake), ["text:1:slow"]);

            if cut {
                assert_eq!(
                    rig.book.cut(&phone_id(), PhoneCut::NotAdded),
                    1,
                    "the admission outlives the link"
                );
            }
            rig.fake.slow_gate.notify_one();
            phone.end().await;
            let ran = texts(&rig.fake).len();
            assert_eq!(ran, if cut { 1 } else { 3 }, "cut: {cut}");
        }
    }

    #[tokio::test]
    async fn a_cut_stops_the_priority_lane_too() {
        let rig = rig(FakeHandler::blocking_on_both("slow", "bypass:first"));
        let phone = rig.greeted().await;
        phone.say("slow");
        for i in 0..CONN_RX_CAP {
            phone.say(&format!("filler-{i}"));
        }
        phone.say("bypass:first");
        phone.say("bypass:second");
        settle_until("the first priority frame runs", || {
            texts(&rig.fake).contains(&"text:1:bypass:first".to_string()) && phone.far.unread() == 0
        })
        .await;

        rig.book.cut(&phone_id(), PhoneCut::AccessOff);
        settle().await;
        rig.fake.bypass_gate.notify_one();
        rig.fake.slow_gate.notify_one();
        phone.end().await;
        let ran = texts(&rig.fake);
        assert!(
            !ran.contains(&"text:1:bypass:second".to_string()),
            "{ran:?}"
        );
        assert_eq!(ran.len(), 2, "{ran:?}");
    }

    /// Added again while the old link still finishes: the new link works, the old one's queue stays dead.
    #[tokio::test]
    async fn adding_the_phone_again_does_not_revive_the_old_link() {
        let rig = rig(FakeHandler::blocking_on("slow"));
        let old = rig.greeted().await;
        old.say("slow");
        old.say("old-start");
        settle_until("the old frame runs", || !texts(&rig.fake).is_empty()).await;
        rig.book.cut(&phone_id(), PhoneCut::NotAdded);

        let new = rig.greeted().await;
        new.say("new-start");
        settle_until("the new link works", || {
            texts(&rig.fake).contains(&"text:2:new-start".to_string())
        })
        .await;
        rig.fake.slow_gate.notify_one();
        old.end().await;
        new.far.close();
        new.end().await;
        assert_eq!(texts(&rig.fake), ["text:1:slow", "text:2:new-start"]);
    }

    /// The server stops: a linked phone is told "going away" and its queue is dropped; one that arrives later is closed before any frame.
    #[tokio::test]
    async fn after_the_stop_a_phones_link_is_closed_with_going_away() {
        let mut rig = rig(FakeHandler::blocking_on("slow"));
        let mut linked = rig.greeted().await;
        linked.say("slow");
        linked.say("start");
        settle_until("the frame runs", || !texts(&rig.fake).is_empty()).await;

        let listening = rig.listening.take().unwrap();
        rig.server.clone().run(listening, async {}).await;

        assert_eq!(linked.close().await.code, CloseCode::GOING_AWAY);
        rig.fake.slow_gate.notify_one();
        linked.end().await;
        assert_eq!(texts(&rig.fake), ["text:1:slow"]);

        let mut late = rig.dial_in().await;
        late.auth("", TEST_WIRE_VERSION);
        assert_eq!(late.close().await.code, CloseCode::GOING_AWAY);
        late.end().await;
        assert!(!rig.conns.contains(2));
        assert_eq!(rig.gate.asked.load(Ordering::SeqCst), 1, "only the first");
    }

    // ── neither door is reached through the other ──

    /// A link without socket ends — every iroh link — does not pass the local account check, whatever token it says.
    #[tokio::test]
    async fn a_link_without_socket_ends_does_not_pass_the_local_door() {
        let rig = rig(FakeHandler::new(None));
        let (accepted, far) = link().await;
        let mut stranger = Phone {
            far,
            life: tokio::spawn(rig.server.serve(accepted)),
            seen: Vec::new(),
        };
        stranger.auth("tok", TEST_WIRE_VERSION);
        assert_eq!(stranger.close().await.code, CloseCode::HANDSHAKE_REJECTED);
        assert!(stranger.heard(crate::account_gate::UNVERIFIED));
        stranger.end().await;
        assert!(rig.fake.calls().is_empty());
    }
}

/// The local door over the real socket: an empty token — a phone's first frame — is a wrong token (ADR-0552).
#[tokio::test]
async fn an_empty_token_is_refused_on_the_local_door() {
    let fake = Arc::new(FakeHandler::new(None));
    let (listening, server, conns) =
        test_server(fake.clone(), TEST_WIRE_VERSION, KeepaliveConfig::default());
    let port = listening.port();
    let Listening {
        mut listener,
        refusals,
        clock: _,
    } = listening;
    let task = tokio::spawn(async move {
        let _refusals = refusals;
        let accepted = listener.accept().await.expect("accept");
        server.serve(accepted).await;
    });
    let mut client = connect(port).await;
    let phones_first_frame = serde_json::to_string(&AuthFrame::Auth {
        token: Secret::new(""),
        protocol_version: TEST_WIRE_VERSION,
    })
    .unwrap();
    client
        .send(Message::Text(phones_first_frame.into()))
        .await
        .unwrap();
    assert_eq!(
        text_of(next_data(&mut client, Duration::from_secs(5)).await),
        "auth failed"
    );
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .expect("the refused connection's life must end")
        .unwrap();
    assert!(!conns.contains(1));
    assert!(fake.calls().is_empty());
}
