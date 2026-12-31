//! Fakes both kinds of session are tested with.

use std::sync::{Arc, Mutex};

use crate::output_core::OutputCore;
use crate::transport::AgentTransport;
use crate::types::{
    AgentId, AgentStatus, ControlCaps, InputCaps, InputEvent, OutputCaps, OutputSink, PtyError,
    SinkId, TransportCaps,
};

/// An isolation harness for asserting the encoding wiring without a real process (ADR-0012). `fail_from`: writes fail from this
///   ordinal (0-based) on — for the branch where the body
///   succeeds and only the submit fails (`None` = all succeed).
pub(super) struct CapturingTransport {
    pub(super) captured: Arc<Mutex<Vec<Vec<u8>>>>,
    pub(super) fail_from: Option<usize>,
}
impl AgentTransport for CapturingTransport {
    fn start(&self, _core: Arc<OutputCore>) {}
    fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
        let InputEvent::Raw(bytes) = input;
        let mut captured = self.captured.lock().unwrap();
        if self.fail_from.is_some_and(|n| captured.len() >= n) {
            return Err(PtyError::WriteFailed("harness: write refused".into()));
        }
        captured.push(bytes);
        Ok(())
    }
    fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {}
    fn capabilities(&self) -> TransportCaps {
        harness_caps()
    }
}

pub(super) fn harness_caps() -> TransportCaps {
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
            resize: false,
            interrupt: false,
            cancel: false,
            graceful_shutdown: false,
        },
    }
}

pub(super) struct NoopStatusSink;
impl crate::types::StatusSink for NoopStatusSink {
    fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
    fn agent_list_updated(&self, _agents: Vec<crate::types::AgentInfo>) {}
}

/// A harness for asserting the input-time user echo emit (ADR-0044/0045) without a real process.
/// Collected tags: `Structured` as `"structured:<kind>"`, others as the variant name.
pub(super) struct EmitCapturingSink {
    pub(super) id: SinkId,
    pub(super) seen: Arc<Mutex<Vec<String>>>,
}
impl OutputSink for EmitCapturingSink {
    fn send(&self, frame: crate::types::OutputFrame<'_>) -> Result<(), crate::types::SinkError> {
        use crate::types::{OutputEvent, OutputPayload};
        if let OutputPayload::Event(e) = frame.payload {
            let tag = match e {
                OutputEvent::Structured { kind, .. } => format!("structured:{kind}"),
                other => format!("{other:?}"),
            };
            self.seen.lock().unwrap().push(tag);
        }
        Ok(())
    }
    fn sink_id(&self) -> SinkId {
        self.id
    }
}
