//! Test doubles of the frame port — an isolation harness where the agent system layer runs without a socket (ADR-0129).
//!
//! Their reason to exist is to keep agent layer tests from even calling the network layer's real objects (`ConnFrameSink` and
//! `ConnRegistry` of `link::server`) by name — those need live transport peers, and only that module can build them.
//! The doubles depend only on the port contract (`conn_port`). [`FakeShells`] is the other kind: the programs of plain terminals without a
//!   process, under the real terminal manager.
//!
//! ★Network layer policy is not imitated★: things like closing the connection on queue saturation or fan-out target management
//!   are network lifecycle management, and their real contract is guarded by the network layer's own tests. If reproduced
//!   here the test would verify the double instead of the real thing.
// ADR-0129

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use engram_dashboard_agent::output_core::OutputCore;
use engram_dashboard_agent::profile::{StoreError, StoreStatus};
use engram_dashboard_agent::terminal::{
    LaunchRefused, Launched, ShellKind, StoredTerminal, TerminalLauncher, TerminalManager,
    TerminalStore,
};
use engram_dashboard_agent::transport::AgentTransport;
use engram_dashboard_agent::types::{
    ControlCaps, InputCaps, InputEvent, OutputCaps, OutputEvent, PtyError, TerminalReason,
    TransportCaps,
};
use futures_util::future::BoxFuture;
use tokio::sync::mpsc;

use crate::conn_port::{Frame, FrameError, FrameFanout, FrameSink};
use crate::connection_core::TerminalListFanout;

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

/// The program of one fake terminal: the test prints and ends for it, and reads what was typed.
#[derive(Default)]
pub(crate) struct FakeShell {
    core: OnceLock<Arc<OutputCore>>,
    typed: Mutex<Vec<u8>>,
}

impl FakeShell {
    fn core(&self) -> &Arc<OutputCore> {
        self.core.get().expect("its pump was not started")
    }

    pub(crate) fn prints(&self, text: &str) {
        self.core()
            .emit(OutputEvent::TerminalBytes(text.as_bytes().to_vec()));
    }

    pub(crate) fn exits(&self, code: i32) {
        self.core()
            .finish(TerminalReason::Exited { code: Some(code) });
    }

    pub(crate) fn typed(&self) -> String {
        String::from_utf8(self.typed.lock().unwrap().clone()).unwrap()
    }

    pub(crate) fn is_over(&self) -> bool {
        use engram_dashboard_agent::types::AgentStatus;
        matches!(
            self.core().status(),
            AgentStatus::Killed | AgentStatus::Exited { .. }
        )
    }
}

struct FakeShellTransport(Arc<FakeShell>);

impl AgentTransport for FakeShellTransport {
    fn start(&self, core: Arc<OutputCore>) {
        let _ = self.0.core.set(core);
    }
    fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
        let InputEvent::Raw(bytes) = input;
        self.0.typed.lock().unwrap().extend(bytes);
        Ok(())
    }
    fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {
        if let Some(core) = self.0.core.get() {
            core.finish(TerminalReason::Killed);
        }
    }
    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: true,
                structured: false,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: true,
                interrupt: false,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

/// A start that waits: it says that it began, and goes on when it is let.
type Gate = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);

/// Starts fake shells, and keeps what a daemon would find in the file after a restart.
#[derive(Default)]
pub(crate) struct FakeShells {
    started: Mutex<Vec<Arc<FakeShell>>>,
    sizes: Mutex<Vec<(u16, u16)>>,
    gate: Mutex<Option<Gate>>,
    pub(crate) busy: AtomicBool,
    kept: Mutex<Vec<StoredTerminal>>,
}

impl FakeShells {
    /// The `n`th that was started.
    pub(crate) fn shell(&self, n: usize) -> Arc<FakeShell> {
        self.started.lock().unwrap()[n].clone()
    }

    pub(crate) fn count(&self) -> usize {
        self.started.lock().unwrap().len()
    }

    /// Columns and rows each was started with.
    pub(crate) fn start_sizes(&self) -> Vec<(u16, u16)> {
        self.sizes.lock().unwrap().clone()
    }

    pub(crate) fn kept(&self) -> Vec<StoredTerminal> {
        self.kept.lock().unwrap().clone()
    }

    /// The next start waits. The returned ends: it began, let it go on.
    pub(crate) fn hold_the_next(
        &self,
    ) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (begin, began) = std::sync::mpsc::channel();
        let (let_on, held) = std::sync::mpsc::channel();
        *self.gate.lock().unwrap() = Some((begin, held));
        (began, let_on)
    }
}

/// The two ports of the terminal manager, over the same [`FakeShells`].
struct OverFakeShells(Arc<FakeShells>);

impl TerminalLauncher for OverFakeShells {
    fn has(&self, _shell: ShellKind) -> bool {
        true
    }

    fn launch(
        &self,
        _shell: ShellKind,
        _cwd: &Path,
        cols: u16,
        rows: u16,
    ) -> Result<Launched, LaunchRefused> {
        self.0.sizes.lock().unwrap().push((cols, rows));
        let gate = self.0.gate.lock().unwrap().take();
        if let Some((begin, held)) = gate {
            let _ = begin.send(());
            let _ = held.recv();
        }
        let shell = Arc::new(FakeShell::default());
        self.0.started.lock().unwrap().push(shell.clone());
        let shells = self.0.clone();
        Ok(Launched {
            transport: Box::new(FakeShellTransport(shell)),
            busy: Box::new(move || shells.busy.load(Ordering::SeqCst)),
        })
    }
}

impl TerminalStore for OverFakeShells {
    fn save(&self, terminals: &[StoredTerminal]) -> Result<(), StoreError> {
        *self.0.kept.lock().unwrap() = terminals.to_vec();
        Ok(())
    }
    fn load(&self) -> Vec<StoredTerminal> {
        self.0.kept()
    }
    fn status(&self) -> StoreStatus {
        StoreStatus::Writable
    }
}

/// The real terminal manager over `shells`, its list told to `fanout` as the daemon's is.
pub(crate) fn fake_terminals(
    shells: &Arc<FakeShells>,
    fanout: Arc<dyn FrameFanout>,
) -> Arc<TerminalManager> {
    Arc::new(TerminalManager::with_launcher(
        Arc::new(OverFakeShells(shells.clone())),
        Arc::new(TerminalListFanout(fanout)),
        Arc::new(OverFakeShells(shells.clone())),
    ))
}
