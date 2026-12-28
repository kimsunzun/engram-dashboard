//! Test doubles of the frame port — an isolation harness where the agent system layer runs without a socket (ADR-0129).
//!
//! Their reason to exist is to keep agent layer tests from even calling the network layer's real objects (`ConnFrameSink` and
//! `ConnRegistry` of `link::server`) by name — those need live transport peers, and only that module can build them.
//! The doubles depend only on the port contract (`conn_port`).
//!
//! ★Network layer policy is not imitated★: things like closing the connection on queue saturation or fan-out target management
//!   are network lifecycle management, and their real contract is guarded by the network layer's own tests. If reproduced
//!   here the test would verify the double instead of the real thing.
// ADR-0129

use std::sync::Mutex;

use futures_util::future::BoxFuture;
use tokio::sync::mpsc;

use crate::conn_port::{Frame, FrameError, FrameFanout, FrameSink};

/// One place in the fake link's queue: the frame, and what its sender counts it by until it is taken out.
pub(crate) struct Queued {
    frame: Frame,
    _permit: Option<Box<dyn Send>>,
}

impl From<Frame> for Queued {
    fn from(frame: Frame) -> Self {
        Self {
            frame,
            _permit: None,
        }
    }
}

pub(crate) type FrameTx = mpsc::Sender<Queued>;

/// The reading end of the fake link's queue — a frame taken out here is a written one, so its permit goes.
pub(crate) struct FrameRx(mpsc::Receiver<Queued>);

impl FrameRx {
    pub(crate) async fn recv(&mut self) -> Option<Frame> {
        self.0.recv().await.map(|queued| queued.frame)
    }

    pub(crate) fn try_recv(&mut self) -> Result<Frame, mpsc::error::TryRecvError> {
        self.0.try_recv().map(|queued| queued.frame)
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

pub(crate) fn frame_channel(capacity: usize) -> (FrameTx, FrameRx) {
    let (tx, rx) = mpsc::channel(capacity);
    (tx, FrameRx(rx))
}

/// The channel capacity is itself the saturation condition, so a small cap can drive the upper layer's drop handling path.
pub(crate) struct FakeFrameSink {
    tx: FrameTx,
}

impl FakeFrameSink {
    pub(crate) fn new(tx: FrameTx) -> Self {
        Self { tx }
    }
}

impl FrameSink for FakeFrameSink {
    fn try_send(&self, frame: Frame) -> Result<(), FrameError> {
        self.tx.try_send(frame.into()).map_err(|_| FrameError)
    }

    fn try_send_counted(&self, bytes: Vec<u8>, permit: Box<dyn Send>) -> Result<(), FrameError> {
        let queued = Queued {
            frame: Frame::Binary(bytes),
            _permit: Some(permit),
        };
        self.tx.try_send(queued).map_err(|_| FrameError)
    }

    fn send(&self, frame: Frame) -> BoxFuture<'_, Result<(), FrameError>> {
        Box::pin(async move { self.tx.send(frame.into()).await.map_err(|_| FrameError) })
    }
}

/// The all-connections fan-out double. It **records calls instead of imitating delivery** — what the upper layer passed to the fan-out and how many times is all
/// that is observable at this layer, and how that text is copied per connection is the contract on the other side of the port
/// (`link::server::ConnRegistry`) and its tests guard it.
#[derive(Default)]
pub(crate) struct RecordingFanout {
    texts: Mutex<Vec<String>>,
}

impl RecordingFanout {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn texts(&self) -> Vec<String> {
        self.texts
            .lock()
            .expect("recording fanout poisoned")
            .clone()
    }

    pub(crate) fn sole_text(&self) -> String {
        let texts = self.texts();
        assert_eq!(
            texts.len(),
            1,
            "the fanout must send exactly once per fact (duplicate/missing send regression): {texts:?}"
        );
        texts
            .into_iter()
            .next()
            .expect("length 1 is established above")
    }
}

impl FrameFanout for RecordingFanout {
    fn broadcast_text(&self, text: String) {
        self.texts
            .lock()
            .expect("recording fanout poisoned")
            .push(text);
    }
}
