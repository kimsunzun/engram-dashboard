use engram_dashboard_agent::commands::{
    create_and_start, created_but_not_started, CreateRefused, Created, NewAgent, NewAgentAttach,
    NewLaunch, MISSING_HARNESS,
};
use engram_dashboard_agent::manager::{launch_budget, Activated, LaunchOrigin, NoticeDelivery};
use engram_dashboard_agent::profile::SpawnMode;
use engram_dashboard_agent::types::{AgentId, PtyError};
use engram_dashboard_command::CommandError;
use engram_dashboard_protocol::{
    AgentEvent, AgentSpawnCommand as WireSpawnCommand, RequestId, SpawnDelivery,
};

use super::fanout::{broadcast_profile_list, RosterFanout};
use super::replies::{error_event, profile_error_text, reply, unknown_harness_text};
use super::session::{may_start, ConnectionSession};
use super::wire::{agent_info_to_wire, notices_to_wire, output_format_from_wire};
use super::{ConnectionCore, Outbound, OutboundSink};
use crate::conn_port::ConnId;

/// The failure reply of a wire activation (`Spawn` · `SpawnByCwd` · `SpawnProfile`) — [`profile_error_text`] as the
/// message, plus a launch block's reasons as `launch_blocked` (the `LaunchBlocked::to_args` object — what the bus
/// `agent.spawn` wake refusal carries as `args`; the bus after-create refusal adds `agent_id`).
// TRD S25 §1-8 · §5-2 16
fn activation_error(
    conn_id: ConnId,
    verb: &'static str,
    what: &str,
    request_id: engram_dashboard_protocol::RequestId,
    e: PtyError,
) -> AgentEvent {
    AgentEvent::Error {
        request_id: Some(request_id),
        launch_blocked: launch_blocked_args(&e),
        message: profile_error_text(conn_id, verb, what, e),
        // Only the `SpawnByCwd` created-asleep arm names an agent — every activation failure here created nothing.
        // ADR-0348
        created_agent_id: None,
    }
}

/// A launch block's reasons as the `Error.launch_blocked` object (`LaunchBlocked::to_args`); `None` for any other
/// failure.
fn launch_blocked_args(e: &PtyError) -> Option<serde_json::Map<String, serde_json::Value>> {
    match e {
        PtyError::LaunchBlocked(blocked) => Some(blocked.to_args()),
        _ => None,
    }
}

/// `SpawnByCwd.delivery` → the creation body's notice delivery. No wildcard: a new wire mode must stop the build here.
// ADR-0348
// ADR-0491
pub(super) fn delivery_for(delivery: SpawnDelivery) -> NoticeDelivery {
    match delivery {
        SpawnDelivery::ReplyRecorded => NoticeDelivery::Delivered,
        SpawnDelivery::PopupAcknowledged => NoticeDelivery::OnAcknowledgement,
        SpawnDelivery::Withheld => NoticeDelivery::Withheld,
    }
}

/// An activation's success as its `Spawned` reply — the notices, and the acknowledgement token and changed flag.
// ADR-0491
pub(super) fn spawned_event(
    request_id: engram_dashboard_protocol::RequestId,
    activated: &Activated,
) -> AgentEvent {
    AgentEvent::Spawned {
        request_id,
        agent: agent_info_to_wire(&activated.info),
        notices: notices_to_wire(&activated.notices),
        notice_token: activated.notice_token.clone(),
        notices_changed: activated.notices_changed,
    }
}

impl ConnectionCore {
    pub(super) async fn handle_spawn(
        &self,
        profile_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // ★Do not call `spawn_agent` directly — the activation entrance must be one★: it neither records nor clears the "last failure"
        // (ADR-0172) and has no reactivation guard. Only difference from `SpawnProfile`: no mode derivation (always Fresh).
        // ADR-0172
        // A person's launch from the screen: the success is `Spawned` with the notices and, for a changed set,
        //   the token the screen's popup acknowledges (`agent.noticesShown`) — only that records the set. A
        //   launch block still answers with its reasons, and a person's launch keeps them.
        // ADR-0491
        // TRD S25 §5-2 16
        match self.manager.agent_snapshot(profile_id) {
            Some(profile) => {
                // Hand this to the blocking pool, never call it here: `activate_profile` blocks until an outcome on a connection-declaring transport
                // (agent `LINK_RESOLUTION_BACKSTOP`) and, on a failure verdict, runs the teardown `session.kill` (pump join bounded by 5 s) with no yield point,
                // tying up an async worker (N stuck activations take N workers and stall other connections). `Kill` and `StopDaemon` do the same;
                // the bus sibling is covered by `blocking_handler` (`agent::commands::make_table`).
                let mgr = self.manager.clone();
                let origin = session.origin.clone();
                let started = tokio::task::spawn_blocking(move || {
                    may_start(&origin)?;
                    mgr.activate_profile_reporting(
                        &profile,
                        SpawnMode::Fresh,
                        NoticeDelivery::OnAcknowledgement,
                        LaunchOrigin::Screen,
                    )
                })
                .await
                .unwrap_or_else(|e| {
                    Err(PtyError::SpawnFailed(format!(
                        "activation task failed: {e}"
                    )))
                });
                // ★Push regardless of the outcome, even a store refusal★: an activation failure records that entry's "last failure" (ADR-0172 · ADR-0291 E2),
                //   and after a launch block that records none the pages read the roster summary again on this list (ADR-0582).
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
                match started {
                    Ok(activated) => {
                        let _ =
                            sink.enqueue(Outbound::event(spawned_event(request_id, &activated)));
                    }
                    Err(e) => {
                        let _ = sink.enqueue(Outbound::event(activation_error(
                            session.conn_id,
                            "Spawn",
                            &format!("agent {profile_id} was not started"),
                            request_id,
                            e,
                        )));
                    }
                }
            }
            None => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
        }
    }

    // ── profile CRUD + ad-hoc spawn (phase4 stage 1) ───────────────────────────────
    // An unchosen launch is refused, not defaulted: a quiet default would bring up an agent other than the one requested. The wording
    // names the field to fill.
    pub(super) async fn handle_spawn_by_cwd(
        &self,
        cwd: String,
        launch: Option<WireSpawnCommand>,
        request_id: RequestId,
        delivery: SpawnDelivery,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ADR-0441: the launch shape is carried as sent — a harness with its mode and extra arguments, or a program
        //   (resolved by its kind, never through the registry).
        let launch = match launch {
            None => {
                reply(sink, request_id, Err(MISSING_HARNESS.to_string()));
                return;
            }
            Some(WireSpawnCommand::Program { program, args }) => {
                NewLaunch::Program { program, args }
            }
            Some(WireSpawnCommand::Harness {
                harness,
                mode,
                extra_args,
            }) => {
                // ADR-0441: the daemon is the one authority on ids — an id the registry does not accept now is
                //   refused here, without waiting, with the unknown-harness wording (the shell's old unknown-backend text, reworded — ADR-0448).
                if self.harnesses.known(&harness).is_err() {
                    reply(
                        sink,
                        request_id,
                        Err(unknown_harness_text(
                            self.harnesses.as_ref(),
                            &harness,
                            "Not spawned.",
                        )),
                    );
                    return;
                }
                NewLaunch::Harness {
                    harness,
                    mode: mode.map(output_format_from_wire),
                    extra_args,
                }
            }
        };
        // The body checks the launch (the id and the mode, or a blank program) before anything is registered, so
        //   a refusal leaves no profile and writes no last failure (ADR-0172).
        // ADR-0270
        let harnesses = self.harnesses.clone();
        let roster = RosterFanout::new(self.fanout.clone(), self.manager.clone());
        // ★Hand it to the blocking pool★ — this verb also runs the launch-material check (it can wait on the library lock) and the real
        //   process creation synchronously with no yield. The canonical reason is the same comment on the `Spawn` arm above.
        // TRD S25 §5-2 4
        let mgr = self.manager.clone();
        let origin = session.origin.clone();
        // ADR-0348
        let joined = tokio::task::spawn_blocking(move || {
            may_start(&origin).map_err(CreateRefused::NotCreated)?;
            create_and_start(
                mgr.as_ref(),
                &roster,
                NewAgent {
                    cwd,
                    name: None,
                    launch,
                    harnesses: harnesses.as_ref(),
                    delivery: delivery_for(delivery),
                    origin: LaunchOrigin::Screen,
                    attach: NewAgentAttach::Setting,
                },
            )
        })
        .await;
        let event = match joined {
            Ok(Ok(Created { activated, .. })) => spawned_event(request_id, &activated),
            // The door check above already refused an id the registry does not accept; a change in between (a
            //   plugin switched off) is refused here with the same wording.
            Ok(Err(CreateRefused::UnknownHarness { word, .. })) => error_event(
                Some(request_id),
                unknown_harness_text(self.harnesses.as_ref(), &word, "Not spawned."),
            ),
            Ok(Err(CreateRefused::BlankProgram { text })) => {
                error_event(Some(request_id), format!("{text} Not spawned."))
            }
            Ok(Err(CreateRefused::Mode { reason })) => {
                error_event(Some(request_id), format!("{reason}. Not spawned."))
            }
            // Not reached: this door attaches the setting and judges no list.
            Ok(Err(CreateRefused::Presets(refusal))) => error_event(
                Some(request_id),
                format!("the presets were refused: {refusal:?}"),
            ),
            Ok(Err(CreateRefused::NotCreated(e))) => activation_error(
                conn_id,
                "SpawnByCwd",
                "the agent was not created or started",
                request_id,
                e,
            ),
            // The agent stays registered and asleep — `INTERNAL` (the bus `agent.spawn` code for the same
            //   end) and its id, so the caller wakes it instead of creating another.
            // ADR-0348 · TRD S25 step 20 (U3)
            Ok(Err(CreateRefused::CreatedAsleep { id, name, error })) => AgentEvent::Error {
                request_id: Some(request_id),
                launch_blocked: launch_blocked_args(&error),
                message: CommandError::internal(created_but_not_started(&name, id, &error))
                    .to_string(),
                created_agent_id: Some(id),
            },
            Err(e) => activation_error(
                conn_id,
                "SpawnByCwd",
                "the agent was not created or started",
                request_id,
                PtyError::SpawnFailed(format!("spawn task failed: {e}")),
            ),
        };
        let _ = sink.enqueue(Outbound::event(event));
    }

    pub(super) async fn handle_spawn_profile(
        &self,
        profile_id: AgentId,
        resume: bool,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // Mode derives from whether a session exists (ADR-0076): "agent activation = resume the existing session; for fresh, make a new
        // agent". A stored session means Resume regardless of the wire `resume` flag (the frontend sends false); resume=true is respected even
        // without a session.
        // Without a handle that request does not resume (ADR-0226): for backends resuming by stored handle (claude·codex)
        // `AgentManager::resume_no_fallback` hands it to the new-conversation path and reports `RestoreOutcome::Started` (canonical:
        // `opens_a_new_conversation`).
        match self.manager.agent_snapshot(profile_id) {
            Some(profile) => {
                // Blocking pool — reason as in the `Spawn` branch. Fresh falls here too: a connection-declaring path waits for the outcome regardless of mode (ADR-0201).
                // The screen shows the notices in its popup, and only its acknowledgement (`agent.noticesShown`)
                //   records the set — a reply lost with its window records nothing.
                // ADR-0341
                // ADR-0491
                // TRD S25 §5-2 16
                // The mode is decided inside the pool task, not on the async worker: asking the harness may wait
                //   for a loading one (ADR-0441). The sid branch asks the harness (ADR-0185) whether the stored sid is
                //   resumable by that launch; an explicit `resume` does not ride that predicate. An unavailable
                //   harness fails this wake with its reason (recorded — ADR-0082).
                let mgr = self.manager.clone();
                let profile_for_task = profile.clone();
                let origin = session.origin.clone();
                // ADR-0441: one launch budget for this wake — the mode decision and the activation answer within
                //   the same deadline.
                let started = tokio::task::spawn_blocking(move || {
                    may_start(&origin)?;
                    let call = launch_budget();
                    let mode = mgr.activation_mode(&profile_for_task, resume, &call)?;
                    mgr.activate_profile_within(
                        &profile_for_task,
                        mode,
                        NoticeDelivery::OnAcknowledgement,
                        LaunchOrigin::Screen,
                        &call,
                    )
                })
                .await
                .unwrap_or_else(|e| {
                    Err(engram_dashboard_agent::types::PtyError::SpawnFailed(
                        format!("activation task failed: {e}"),
                    ))
                });
                // ★Push the profile list whichever way the outcome goes★ (ADR-0172/0162): activation clears the entry's "last failure" on success and
                //   records it on failure (a store refusal too — ADR-0291 E2), and that axis flows only through the profile list. After a launch
                //   block that records none the pages read the roster summary again on it (ADR-0582). The bus `agent.spawn`
                //   must do the same (CLAUDE.md 「LLM-우선 제어」). // hangul-ok
                //   Its pair is `core::agent::commands::{wake_existing, create_and_start}`.
                match started {
                    Ok(activated) => {
                        let _ =
                            sink.enqueue(Outbound::event(spawned_event(request_id, &activated)));
                    }
                    Err(e) => {
                        let _ = sink.enqueue(Outbound::event(activation_error(
                            session.conn_id,
                            "SpawnProfile",
                            &format!("agent {profile_id} was not started"),
                            request_id,
                            e,
                        )));
                    }
                }
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            None => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
        }
    }
}
