//! A session seam that drives the delivery boundary without a CLI: `AgentManager::insert_test_session` plants a session that
//! imitates a structured carrier whose write succeeds or fails as the test decides, capturing what was written. Shared by
//! `tests/control_send.rs` and `tests/acp_chat_live.rs` (by `#[path]`).
// ADR-0088

use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::backend::InputEncoder;
use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::output_core::{OutputCore, TurnWiring};
use engram_dashboard_agent::session::AgentSession;
use engram_dashboard_agent::transport::AgentTransport;
use engram_dashboard_agent::types::{
    AgentId, AgentStatus, BackendCaps, ControlCaps, InputCaps, InputEvent, ModelCaps, OutputCaps,
    PtyError, SessionCaps, StatusSink, TransportCaps,
};

struct NoopStatus;
impl StatusSink for NoopStatus {
    fn status_changed(&self, _id: AgentId, _s: AgentStatus, _e: u32) {}
    fn agent_list_updated(&self, _a: Vec<engram_dashboard_agent::types::AgentInfo>) {}
}

/// `structured`: does this carrier emit structured output (= a turn signal). Default true (a json claude stand-in); false is a terminal claude stand-in — whether that class stays on the list is the regression axis of ADR-0116 decisions 1·7.
struct SeamTransport {
    fail: bool,
    structured: bool,
    captured: Arc<Mutex<Vec<Vec<u8>>>>,
}
impl AgentTransport for SeamTransport {
    fn start(&self, _core: Arc<OutputCore>) {}
    fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
        if self.fail {
            return Err(PtyError::WriteFailed("seam: recipient stdin closed".into()));
        }
        let InputEvent::Raw(bytes) = input;
        self.captured.lock().unwrap().push(bytes);
        Ok(())
    }
    fn resize(&self, _c: u16, _r: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {}
    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: false,
                structured: self.structured,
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
}

fn backend_caps() -> BackendCaps {
    BackendCaps {
        session: SessionCaps {
            resume: true,
            snapshot: false,
            cwd_env: true,
        },
        model: ModelCaps {
            select: false,
            temperature: false,
            max_tokens: false,
        },
    }
}

pub fn insert_seam_recipient(
    manager: &Arc<AgentManager>,
    fail: bool,
) -> (AgentId, Arc<Mutex<Vec<Vec<u8>>>>) {
    let id = AgentId::new_v4();
    let name = id.to_string()[..8].to_string();
    insert_seam_recipient_named(manager, fail, id, &name)
}

/// Not made by a real termination: the reaper removes the session from the map at once, so "in list_agents yet status terminal" cannot be reproduced with a real session.
pub fn insert_terminal_seam_recipient(manager: &Arc<AgentManager>, name: &str) -> AgentId {
    let id = AgentId::new_v4();
    let core = Arc::new(OutputCore::new(
        id,
        0,
        Arc::new(NoopStatus),
        TurnWiring::detached(),
    ));
    // Calls the terminal transition (pump's sole ownership — ADR-0005) directly: this session has no pump, so no finalize competitor. Result = it stays in the map with only the status terminal (Killed).
    core.finish(engram_dashboard_agent::types::TerminalReason::Killed);
    let session = Arc::new(AgentSession::new(
        id,
        std::path::PathBuf::from(format!("seam-root/{name}")),
        0,
        80,
        24,
        Arc::new(AtomicU8::new(0)),
        backend_caps(),
        InputEncoder::ClaudeStreamJson,
        true,
        core,
        Box::new(SeamTransport {
            fail: false,
            structured: true,
            captured: Arc::new(Mutex::new(Vec::new())),
        }),
    ));
    manager.insert_test_session(session);
    id
}

/// For the many-same-names scenario (D review B1) — specifies the AgentId and the visible name separately; two sessions with one name show two same-name roster entries, and the sender can point at one only by the exact AgentId.
pub fn insert_seam_recipient_named(
    manager: &Arc<AgentManager>,
    fail: bool,
    id: AgentId,
    name: &str,
) -> (AgentId, Arc<Mutex<Vec<Vec<u8>>>>) {
    // A core with no observation wiring — most tests must not ride the idle gate (the injection's user echo would turn the recipient mid-turn and park the next send).
    let core = Arc::new(OutputCore::new(
        id,
        0,
        Arc::new(NoopStatus),
        TurnWiring::detached(),
    ));
    let (agent, captured, _core) = insert_seam_with_core(
        manager,
        fail,
        id,
        name,
        core,
        InputEncoder::ClaudeStreamJson,
        true,
    );
    (agent, captured)
}

/// Specifies the recipient's carrier kind — contrasts a terminal claude stand-in (`Raw` + no turn signal) with a json claude stand-in (`ClaudeStreamJson` + a turn signal) in one test (other helpers are fixed to json).
/// The two axes are tied in one encoder because they move together in reality; taking them separately could create a nonexistent combination.
pub fn insert_seam_recipient_with_encoder(
    manager: &Arc<AgentManager>,
    encoder: InputEncoder,
) -> (AgentId, Arc<Mutex<Vec<Vec<u8>>>>) {
    let id = AgentId::new_v4();
    let name = id.to_string()[..8].to_string();
    let core = Arc::new(OutputCore::new(
        id,
        0,
        Arc::new(NoopStatus),
        TurnWiring::detached(),
    ));
    let structured = encoder == InputEncoder::ClaudeStreamJson;
    let (agent, captured, _core) =
        insert_seam_with_core(manager, false, id, &name, core, encoder, structured);
    (agent, captured)
}

pub fn insert_observed_seam_recipient(
    manager: &Arc<AgentManager>,
    fail: bool,
) -> (AgentId, Arc<Mutex<Vec<Vec<u8>>>>, Arc<OutputCore>) {
    let id = AgentId::new_v4();
    let name = id.to_string()[..8].to_string();
    // Pull the classifier via the same dispatch as production spawn — the seam session imitates a json-mode claude carrier.
    let core = manager.wired_test_core(
        id,
        0,
        engram_dashboard_agent::backend::turn_classifier(
            engram_dashboard_agent::backend::native::native_harness(
                &engram_dashboard_agent::profile::AgentLaunch::harness(
                    "claude",
                    engram_dashboard_agent::profile::AgentOutputFormat::StreamJson,
                    vec![],
                ),
            )
            .expect("a native launch"),
        ),
    );
    insert_seam_with_core(
        manager,
        fail,
        id,
        &name,
        core,
        InputEncoder::ClaudeStreamJson,
        true,
    )
}

fn insert_seam_with_core(
    manager: &Arc<AgentManager>,
    fail: bool,
    id: AgentId,
    name: &str,
    core: Arc<OutputCore>,
    encoder: InputEncoder,
    structured: bool,
) -> (AgentId, Arc<Mutex<Vec<Vec<u8>>>>, Arc<OutputCore>) {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let core_out = core.clone();
    // ADR-0101 (WYSIWYA): canonical name = display_name ?? basename(session.cwd), and a seam session has no profile, so the cwd basename is its addressable name. The test targets by fallback_name(id)=id[:8], so the cwd basename is matched to id[:8] (the old cwd="." had basename "." — untargetable, same-name collisions).
    let cwd = std::path::PathBuf::from(format!("seam-root/{name}"));
    let session = Arc::new(AgentSession::new(
        id,
        cwd,
        0,
        80,
        24,
        Arc::new(AtomicU8::new(0)),
        backend_caps(),
        encoder,
        // The seam recipient is a claude stand-in so mail eligibility is true — the shell axis is covered by the real spawn test (`messaging_host::tests::a_live_shell_is_excluded_from_the_mail_roster_but_still_counts_as_live`).
        true,
        core,
        Box::new(SeamTransport {
            fail,
            structured,
            captured: captured.clone(),
        }),
    ));
    manager.insert_test_session(session);
    (id, captured, core_out)
}

pub fn last_written(captured: &Arc<Mutex<Vec<Vec<u8>>>>) -> Vec<u8> {
    captured.lock().unwrap().last().cloned().unwrap_or_default()
}

pub fn all_written(captured: &Arc<Mutex<Vec<Vec<u8>>>>) -> Vec<Vec<u8>> {
    captured.lock().unwrap().clone()
}

pub fn fallback_name(id: AgentId) -> String {
    id.to_string()[..8].to_string()
}

/// Rebuilding the expected envelope (ADR-0103 — production default = xml): the test rebuilds the daemon's default-format envelope to account byte-exactly — plain `<message from="{sender}">{body}</message>` (no attributes — current-scope increment A).
/// This helper does no XML escaping, so it matches only fixtures whose sender/body have no `<`/`>`/`&`/`"` (all current call sites).
pub fn expected_default_envelope(sender: &str, body: &str) -> String {
    format!("<message from=\"{sender}\">{body}</message>")
}
